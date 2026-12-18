//! Machines' own logs, sent to the cloud so a race day can be read afterwards from here.
//!
//! A desktop app or an APK writes `logs/steel_app.log` beside its database; a laptop that had a
//! bad evening at a finish tent is usually miles away by the time anybody asks what happened.
//! So each one sends what its log gained since the last time (`steel_app::log_upload`), every few
//! minutes while it is signed in and has a cloud — **on by default, switched off in the app** —
//! and the deployment's administrators read it on the super-admin pages. The privacy notice says
//! so.
//!
//! - **What is kept**: each upload as its own file in the deployment's file store
//!   (`machine-logs/{machine}/{day}/{time}.log`, the same store as organisations' files), and per
//!   machine an index — its name, version, platform, who it was signed in as, and the day's
//!   files and bytes. The store cannot list, so the index is what finds and prunes them.
//! - **What is not**: anything that looks like a credential is masked before it is stored
//!   ([`scrub`]) — bearer tokens, ID tokens, API keys, refresh tokens — on the machine and again
//!   here.
//! - **How much**: an upload is at most [`CHUNK_MAX`]; a machine at most [`DAY_MAX`] a day, past
//!   which uploads are refused until tomorrow and the machine keeps its place.
//! - **How long**: [`KEEP_DAYS`] days, pruned hourly by steel_online.
//!
//! Routes: `POST {MACHINE_LOGS_PATH}` (a signed-in machine; not an API key);
//! `GET {SUPER_ADMIN_MACHINE_LOGS_PATH}` and `…/{machine}/{day}` (administrators). Mounted by
//! steel_online alone, and only where a file store is configured.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::org_files::FileStore;
use crate::services::Services;

pub const MACHINE_LOGS_PATH: &str = "/api/machine-logs";
pub const SUPER_ADMIN_MACHINE_LOGS_PATH: &str = "/api/super-admin/machine-logs";

/// The most one upload may carry.
pub const CHUNK_MAX: usize = 256 * 1024;
/// The most one machine may send in a day.
pub const DAY_MAX: u64 = 20 * 1024 * 1024;
/// How long uploads are kept.
pub const KEEP_DAYS: i64 = 30;
/// One document per machine, keyed by its instance id.
const NAMESPACE: &str = "machine_logs";
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

/// What a machine sends.
#[derive(Debug, Deserialize)]
pub struct LogUpload {
    pub instance_id: String,
    #[serde(default)]
    pub instance_name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub platform: String,
    pub text: String,
}

/// One day of one machine's uploads.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LogDay {
    pub files: Vec<String>,
    pub bytes: u64,
}

/// What is known of one machine's logs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MachineLogIndex {
    pub instance_id: String,
    pub instance_name: String,
    pub version: String,
    pub platform: String,
    /// Who the machine was signed in as at its last upload.
    pub uid: String,
    pub last_upload: String,
    /// By day, `YYYY-MM-DD` (UTC).
    pub days: BTreeMap<String, LogDay>,
}

/// The list an administrator sees: no file names.
#[derive(Debug, Serialize)]
pub struct MachineLogSummary {
    pub instance_id: String,
    pub instance_name: String,
    pub version: String,
    pub platform: String,
    pub uid: String,
    pub last_upload: String,
    /// Day → bytes.
    pub days: BTreeMap<String, u64>,
}

/// A machine's id as it may appear in a file name: what instance ids are made of.
fn valid_instance(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_day(day: &str) -> bool {
    day.len() == 10 && chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok()
}

/// `text` with anything that looks like a credential masked.
///
/// Word by word, on characters a token is made of: a bearer token, a JWT (an ID token, `eyJ…`
/// with two dots), an API key (`steel_ak_…`), and any unbroken run of 80 or more token
/// characters — refresh tokens and the like are long, and nothing a log line means to say is.
pub fn scrub(text: &str) -> String {
    // `=` separates — `key=value` is two words, so the value is judged on its own.
    let token_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut bearer_next = false;
    while !rest.is_empty() {
        let start = rest.find(token_char).unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if rest.is_empty() {
            break;
        }
        let end = rest.find(|c: char| !token_char(c)).unwrap_or(rest.len());
        let word = &rest[..end];
        let masked = if bearer_next {
            Some("[token]")
        } else if word.contains("steel_ak_") {
            Some("steel_ak_[key]")
        } else if word.starts_with("eyJ") && word.matches('.').count() >= 2 && word.len() >= 40 {
            Some("[id-token]")
        } else if word.len() >= 80 {
            Some("[secret]")
        } else {
            None
        };
        out.push_str(masked.unwrap_or(word));
        bearer_next = word.eq_ignore_ascii_case("bearer");
        rest = &rest[end..];
    }
    out
}

async fn index_of(services: &Services, instance: &str) -> Result<Option<MachineLogIndex>> {
    services.core.get(NAMESPACE, instance).await
}

/// Keeps one upload: masked, stored as its own file, counted in the machine's index.
pub async fn keep(services: &Services, store: &FileStore, uid: &str, upload: LogUpload) -> ApiResult<()> {
    if !valid_instance(&upload.instance_id) {
        return Err(ApiError::BadRequest("not a machine's id".into()));
    }
    if upload.text.len() > CHUNK_MAX {
        return Err(ApiError::BadRequest(format!("at most {CHUNK_MAX} bytes at once")));
    }
    let now = chrono::Utc::now();
    let day = now.format("%Y-%m-%d").to_string();
    let mut index = index_of(services, &upload.instance_id).await?.unwrap_or_else(|| MachineLogIndex {
        instance_id: upload.instance_id.clone(),
        ..Default::default()
    });
    let today = index.days.entry(day.clone()).or_default();
    if today.bytes + upload.text.len() as u64 > DAY_MAX {
        return Err(ApiError::TooManyRequests("this machine has sent its day's worth of log".into()));
    }
    let text = scrub(&upload.text);
    let key = format!("machine-logs/{}/{day}/{}-{:03}.log", upload.instance_id, now.format("%H%M%S%3f"), today.files.len() % 1000);
    store.put(&key, Bytes::from(text.into_bytes())).await?;
    today.files.push(key);
    today.bytes += upload.text.len() as u64;

    let cut = |s: String, n: usize| s.chars().take(n).collect::<String>();
    if !upload.instance_name.is_empty() {
        index.instance_name = cut(upload.instance_name, 80);
    }
    if !upload.version.is_empty() {
        index.version = cut(upload.version, 40);
    }
    if !upload.platform.is_empty() {
        index.platform = cut(upload.platform, 20);
    }
    index.uid = uid.to_owned();
    index.last_upload = now.to_rfc3339();
    services.core.set_untracked(NAMESPACE, &index.instance_id.clone(), &index).await?;
    Ok(())
}

/// Every machine's index.
async fn all(services: &Services) -> Result<Vec<MachineLogIndex>> {
    let pairs = services.core.get_by_prefix::<MachineLogIndex>(NAMESPACE, "", "$").await?;
    Ok(pairs.into_iter().map(|(_, index)| index).collect())
}

/// Deletes days older than [`KEEP_DAYS`], their files and their index entries.
pub async fn sweep(services: &Services, store: &FileStore) -> Result<usize> {
    let oldest = (chrono::Utc::now() - chrono::Duration::days(KEEP_DAYS)).format("%Y-%m-%d").to_string();
    let mut removed = 0;
    for mut index in all(services).await? {
        let stale: Vec<String> = index.days.keys().filter(|day| **day < oldest).cloned().collect();
        if stale.is_empty() {
            continue;
        }
        for day in &stale {
            if let Some(log) = index.days.remove(day) {
                for file in log.files {
                    store.delete(&file).await?;
                    removed += 1;
                }
            }
        }
        if index.days.is_empty() {
            services.core.delete_untracked(NAMESPACE, &index.instance_id).await?;
        } else {
            services.core.set_untracked(NAMESPACE, &index.instance_id.clone(), &index).await?;
        }
    }
    Ok(removed)
}

/// The hourly prune, for steel_online.
pub fn spawn_sweeper(services: Arc<Services>, store: FileStore) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = sweep(&services, &store).await {
                tracing::warn!("could not prune machines' logs: {e:#}");
            }
        }
    });
}

#[derive(Clone)]
struct LogState {
    services: Arc<Services>,
    store: FileStore,
}

/// Mounted by steel_online alone, and only with a file store to keep the logs in.
pub fn attach_machine_logs(router: Router, services: Arc<Services>, store: Option<FileStore>) -> Router {
    let Some(store) = store else { return router };
    router.merge(
        Router::new()
            .route(MACHINE_LOGS_PATH, post(upload))
            .route(SUPER_ADMIN_MACHINE_LOGS_PATH, get(list))
            .route(&format!("{SUPER_ADMIN_MACHINE_LOGS_PATH}/{{machine}}/{{day}}"), get(read_day))
            .with_state(LogState { services, store }),
    )
}

async fn upload(
    State(state): State<LogState>,
    AuthUser(claims): AuthUser,
    Json(body): Json<LogUpload>,
) -> ApiResult<StatusCode> {
    // A machine sends as the person signed in on it; a key is somebody's script.
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    keep(&state.services, &state.store, &claims.sub, body).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn require_admin(services: &Services, claims: &crate::auth::FirebaseClaims) -> ApiResult<()> {
    if services.super_admins.contains(claims) { Ok(()) } else { Err(ApiError::Forbidden) }
}

async fn list(State(state): State<LogState>, AuthUser(claims): AuthUser) -> ApiResult<Json<Vec<MachineLogSummary>>> {
    require_admin(&state.services, &claims)?;
    let mut out: Vec<MachineLogSummary> = all(&state.services)
        .await?
        .into_iter()
        .map(|index| MachineLogSummary {
            days: index.days.iter().map(|(day, log)| (day.clone(), log.bytes)).collect(),
            instance_id: index.instance_id,
            instance_name: index.instance_name,
            version: index.version,
            platform: index.platform,
            uid: index.uid,
            last_upload: index.last_upload,
        })
        .collect();
    out.sort_by(|a, b| b.last_upload.cmp(&a.last_upload));
    Ok(Json(out))
}

async fn read_day(
    State(state): State<LogState>,
    AuthUser(claims): AuthUser,
    Path((machine, day)): Path<(String, String)>,
) -> ApiResult<impl IntoResponse> {
    require_admin(&state.services, &claims)?;
    if !valid_instance(&machine) || !valid_day(&day) {
        return Err(ApiError::NotFound);
    }
    let index = index_of(&state.services, &machine).await?.ok_or(ApiError::NotFound)?;
    let log = index.days.get(&day).ok_or(ApiError::NotFound)?;
    let mut text = Vec::with_capacity(log.bytes as usize);
    for file in &log.files {
        // A file the prune took in between is a gap, not a failure.
        if let Ok(bytes) = state.store.get(file).await {
            text.extend_from_slice(&bytes);
        }
    }
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text))
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_masked_and_the_rest_is_kept() {
        let jwt = format!("eyJhbGciOiJSUzI1NiJ9.{}.{}", "a".repeat(40), "b".repeat(30));
        let line = format!(
            "GET /api/events/x/master authorization: Bearer abc.def.ghi key=steel_ak_92b29d9b refresh={} token {jwt} took 12 ms",
            "A".repeat(120)
        );
        let clean = scrub(&line);
        assert!(clean.contains("GET /api/events/x/master"));
        assert!(clean.contains("Bearer [token]"), "{clean}");
        assert!(clean.contains("steel_ak_[key]"), "{clean}");
        assert!(clean.contains("refresh=[secret]"), "{clean}");
        assert!(clean.contains("token [id-token] took 12 ms"), "{clean}");
        assert!(!clean.contains("92b29d9b") && !clean.contains("AAAAAAAA") && !clean.contains("eyJ"), "{clean}");
        // Ordinary words, numbers and paths stay as they were.
        assert_eq!(scrub("synced 3 changes for gal-gepszer-kupa-2026-3818b0bc in 40 ms"), "synced 3 changes for gal-gepszer-kupa-2026-3818b0bc in 40 ms");
    }

    #[tokio::test]
    async fn uploads_are_kept_per_day_capped_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(steel_core::Core::open(dir.path().join("db.redb")).unwrap());
        let store = FileStore::Dir(dir.path().join("files"));
        let machine = "0123456789abcdef";
        let up = |text: &str| LogUpload {
            instance_id: machine.into(),
            instance_name: "finish-laptop".into(),
            version: "0.9.3".into(),
            platform: "windows".into(),
            text: text.into(),
        };
        keep(&services, &store, "anna", up("first line\n")).await.unwrap();
        keep(&services, &store, "anna", up("second line Bearer secret-token\n")).await.unwrap();
        let index = index_of(&services, machine).await.unwrap().unwrap();
        assert_eq!(index.instance_name, "finish-laptop");
        let (day, log) = index.days.iter().next().unwrap();
        assert_eq!(log.files.len(), 2);
        let mut text = String::new();
        for file in &log.files {
            text.push_str(std::str::from_utf8(&store.get(file).await.unwrap()).unwrap());
        }
        assert_eq!(text, "first line\nsecond line Bearer [token]\n");

        // Not a machine id, too big at once, past the day's allowance.
        assert!(keep(&services, &store, "anna", LogUpload { instance_id: "../x".into(), ..up("x") }).await.is_err());
        assert!(keep(&services, &store, "anna", up(&"x".repeat(CHUNK_MAX + 1))).await.is_err());
        let mut index = index_of(&services, machine).await.unwrap().unwrap();
        index.days.get_mut(day).unwrap().bytes = DAY_MAX;
        services.core.set_untracked(NAMESPACE, machine, &index).await.unwrap();
        assert!(keep(&services, &store, "anna", up("one more\n")).await.is_err());

        // Pruning: a day older than the keep is deleted, files and all.
        let mut index = index_of(&services, machine).await.unwrap().unwrap();
        let old = index.days.remove(day).unwrap();
        index.days.insert("2020-01-01".into(), old.clone());
        services.core.set_untracked(NAMESPACE, machine, &index).await.unwrap();
        assert_eq!(sweep(&services, &store).await.unwrap(), 2);
        assert!(index_of(&services, machine).await.unwrap().is_none());
        assert!(store.get(&old.files[0]).await.is_err());
    }
}
