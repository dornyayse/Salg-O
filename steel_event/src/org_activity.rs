//! What was done in an organisation's name, for its admins. `docs/ACTING_AS.md`, *The history*.
//!
//! Two kinds of line:
//! - **On a race**, one per act — an operation, however many writes it took — done by somebody
//!   acting as the organisation: who, in which role, on which race, what (the operation's label,
//!   else the route). Written by the journal's layer as the request completes.
//! - **On the organisation itself**: members, roles, invitations, details, its logo.
//!
//! Kept [`KEEP_DAYS`] days. On a machine hosting a race the race's lines are the machine's; the
//! race's own history, which carries the acting organisation on every change, reaches the cloud
//! with the race.
//!
//! `GET {ORGS_PATH}/{id}/activity` — the organisation's admins and the deployment's.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::Result;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::auth::{AuthUser, FirebaseClaims};
use crate::http_error::{ApiError, ApiResult};
use crate::org::OrgRole;
use crate::services::Services;

const NAMESPACE: &str = "org_activity";
pub const KEEP_DAYS: i64 = 90;
const PAGE_MAX: usize = 200;

/// One line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityLine {
    pub at: String,
    pub uid: String,
    /// Their role in the organisation when they did it; `None` for an administrator of the
    /// deployment acting from outside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<OrgRole>,
    /// `race` or `organisation`.
    pub kind: String,
    /// What: an operation's label, a route, or an organisation action (`member_role_changed`).
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    /// The race's name as it is now — filled when read, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_name: Option<String>,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub detail: serde_json::Value,
}

fn key(org_id: &str, at: &str) -> String {
    use rand::RngExt;
    format!("{org_id}|{at}|{:08x}", rand::rng().random::<u32>())
}

async fn append(core: &Core, org_id: &str, line: &ActivityLine) -> Result<()> {
    core.set_untracked(NAMESPACE, &key(org_id, &line.at), line).await
}

/// An act on the organisation itself, by the caller. Never fails the request it describes.
pub async fn record_admin(services: &Services, org_id: &str, claims: &FirebaseClaims, action: &str, detail: serde_json::Value) {
    let role = match services.orgs.get(org_id).await {
        Ok(Some(org)) => org.role_of(&claims.sub),
        _ => None,
    };
    let line = ActivityLine {
        at: chrono::Utc::now().to_rfc3339(),
        uid: claims.sub.clone(),
        role,
        kind: "organisation".into(),
        action: action.into(),
        event_id: None,
        event_name: None,
        detail,
    };
    if let Err(e) = append(&services.core, org_id, &line).await {
        tracing::warn!("could not record an organisation's activity: {e:#}");
    }
}

/// Operations already written, so an act of several requests is one line. Bounded: forgotten
/// wholesale past a size, at the cost of perhaps a second line for one act.
fn seen() -> &'static Mutex<HashSet<String>> {
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SEEN.get_or_init(Default::default)
}

/// An act on a race by somebody acting as `org_id`, from the journal's layer.
#[allow(clippy::too_many_arguments)]
pub async fn record_race_act(
    core: &Core,
    org_id: &str,
    uid: &str,
    role: Option<OrgRole>,
    event_id: &str,
    operation: Option<&str>,
    action: &str,
) {
    if let Some(op) = operation {
        let Ok(mut seen) = seen().lock() else { return };
        if seen.len() > 10_000 {
            seen.clear();
        }
        if !seen.insert(format!("{org_id}|{op}")) {
            return;
        }
    }
    let line = ActivityLine {
        at: chrono::Utc::now().to_rfc3339(),
        uid: uid.into(),
        role,
        kind: "race".into(),
        action: action.chars().take(120).collect(),
        event_id: Some(event_id.into()),
        event_name: None,
        detail: serde_json::Value::Null,
    };
    if let Err(e) = append(core, org_id, &line).await {
        tracing::warn!("could not record an organisation's activity: {e:#}");
    }
}

/// One race act waiting to be written: (org, uid, role, event, operation, action).
type Pending = (String, String, Option<OrgRole>, String, Option<String>, String);

fn pending() -> &'static Mutex<Vec<Pending>> {
    static PENDING: OnceLock<Mutex<Vec<Pending>>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

/// A race act from the journal's layer, which has no database: written by [`flush`].
pub fn queue(org_id: &str, uid: &str, role: Option<OrgRole>, event_id: &str, operation: Option<&str>, action: &str) {
    if let Ok(mut p) = pending().lock()
        && p.len() < 50_000
    {
        p.push((org_id.into(), uid.into(), role, event_id.into(), operation.map(str::to_owned), action.into()));
    }
}

/// Writes what [`queue`] collected — run by the journal's flush.
pub async fn flush(core: &Core) {
    let taken: Vec<Pending> = pending().lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default();
    for (org, uid, role, event, operation, action) in taken {
        record_race_act(core, &org, &uid, role, &event, operation.as_deref(), &action).await;
    }
}

/// The organisation's lines, newest first, at most `limit`, before `before` if given.
pub async fn lines(core: &Core, org_id: &str, limit: usize, before: Option<&str>) -> Result<Vec<ActivityLine>> {
    let prefix = format!("{org_id}|");
    let mut keys = core.keys_by_prefix(NAMESPACE, &prefix).await?;
    keys.sort_unstable_by(|a, b| b.cmp(a));
    let keys: Vec<String> = keys
        .into_iter()
        .filter(|k| before.is_none_or(|b| k.as_str() < format!("{prefix}{b}").as_str()))
        .take(limit)
        .collect();
    let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    Ok(core.mget::<ActivityLine>(NAMESPACE, &refs, "$").await?.into_iter().flatten().collect())
}

/// Drops lines older than [`KEEP_DAYS`].
pub async fn prune(core: &Core) -> Result<usize> {
    let oldest = (chrono::Utc::now() - chrono::Duration::days(KEEP_DAYS)).to_rfc3339();
    let mut dropped = 0;
    for key in core.keys_by_prefix(NAMESPACE, "").await? {
        if key.split('|').nth(1).is_some_and(|at| at < oldest.as_str()) {
            core.delete_untracked(NAMESPACE, &key).await?;
            dropped += 1;
        }
    }
    Ok(dropped)
}

/// Forgets every line of an organisation — with the organisation.
pub async fn forget_org(core: &Core, org_id: &str) -> Result<()> {
    for key in core.keys_by_prefix(NAMESPACE, &format!("{org_id}|")).await? {
        core.delete_untracked(NAMESPACE, &key).await?;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct Paging {
    limit: Option<usize>,
    before: Option<String>,
}

pub fn attach_org_activity(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{}/{{id}}/activity", crate::api::ORGS_PATH), get(read))
            .with_state(services),
    )
}

async fn read(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Query(paging): Query<Paging>,
) -> ApiResult<Json<Vec<ActivityLine>>> {
    let org = services.orgs.find(&id).await?.ok_or(ApiError::NotFound)?;
    let admin = services.super_admins.contains(&claims);
    if !admin && !org.role_of(&claims.sub).is_some_and(|r| r.can_manage_members()) {
        return Err(ApiError::Forbidden);
    }
    let limit = paging.limit.unwrap_or(100).clamp(1, PAGE_MAX);
    let mut found = lines(&services.core, &org.id, limit, paging.before.as_deref()).await?;
    let mut names: std::collections::HashMap<String, Option<String>> = Default::default();
    for line in &mut found {
        if let Some(id) = line.event_id.clone() {
            if !names.contains_key(&id) {
                let name = services.events.get(&id).await?.map(|e| e.name);
                names.insert(id.clone(), name);
            }
            line.event_name = names.get(&id).cloned().flatten();
        }
    }
    Ok(Json(found))
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_line_per_act_newest_first_and_old_ones_go() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        // Three requests of one operation are one line; another operation is another.
        for _ in 0..3 {
            record_race_act(&core, "club", "anna", Some(OrgRole::Staff), "race-1", Some("op-a-test"), "Kiolvasás").await;
        }
        record_race_act(&core, "club", "bela", Some(OrgRole::Admin), "race-1", Some("op-b-test"), "Rajtlista").await;
        record_race_act(&core, "other", "anna", Some(OrgRole::Member), "race-2", Some("op-c-test"), "x").await;
        let got = lines(&core, "club", 10, None).await.unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0].action, "Rajtlista", "newest first");
        assert_eq!(got[1].role, Some(OrgRole::Staff));

        let old = ActivityLine { at: "2020-01-01T00:00:00+00:00".into(), ..got[0].clone() };
        append(&core, "club", &old).await.unwrap();
        assert_eq!(prune(&core).await.unwrap(), 1);
        assert_eq!(lines(&core, "club", 10, None).await.unwrap().len(), 2);
        forget_org(&core, "club").await.unwrap();
        assert!(lines(&core, "club", 10, None).await.unwrap().is_empty());
    }
}
