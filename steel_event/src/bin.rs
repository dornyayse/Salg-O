//! The bin: a deleted race kept for [`KEEP_DAYS`] days, restorable by its owners, then deleted for
//! good — `docs/ARCHIVING.md`, *The bin*.
//!
//! Deleting moves the event document out of the events into the bin, so every route, list and
//! sync loop sees the race as gone exactly as before; on a server that archives, its data follows
//! into a file and out of Redis. A demo skips the bin: deleted is deleted.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::event::{Archived, Event};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Days a deleted race can be restored.
pub const KEEP_DAYS: i64 = 90;
const BIN: &str = "event_bin";

/// A deleted race, as the bin keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Binned {
    pub event: Event,
    pub deleted_at: String,
    pub deleted_by: String,
    /// Where its data went, once it was copied out of Redis. A race deleted while archived
    /// carries its file on `event.archived` instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<Archived>,
    /// When the bin took it in, where that is later than its deletion — a race deleted before
    /// the bin existed ([`adopt_orphans`]) gets its ninety days from then, not from a deletion
    /// nobody was told would one day be final.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_since: Option<String>,
}

impl Binned {
    /// The file holding its data, wherever it was recorded.
    fn file(&self) -> Option<&Archived> {
        self.archived.as_ref().or(self.event.archived.as_ref())
    }

    fn purge_at(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        let at = chrono::DateTime::parse_from_rfc3339(self.kept_since.as_deref().unwrap_or(&self.deleted_at)).ok()?;
        Some(at.with_timezone(&chrono::Utc) + chrono::Duration::days(KEEP_DAYS))
    }
}

async fn entry(services: &Services, id: &str) -> Result<Option<Binned>> {
    services.events.core().get(BIN, id).await
}

/// Deletes `event`: a demo for good, anything else into the bin — its document out of the events
/// at once, its data into a file a moment later where this server archives.
pub async fn throw_away(services: &Arc<Services>, event: &Event, by: &str, actor: &Actor) -> Result<()> {
    if event.demo {
        return delete_for_good(services, event, actor).await;
    }
    let binned = Binned {
        event: event.clone(),
        deleted_at: chrono::Utc::now().to_rfc3339(),
        deleted_by: by.to_owned(),
        archived: None,
        kept_since: None,
    };
    services.events.core().set_untracked(BIN, &event.id, &binned).await?;
    services.events.delete(&event.id, actor).await?;
    let _ = crate::archive::mark(services, &event.id, None).await;
    if crate::archive::enabled() && event.archived.is_none() {
        let (services, event) = (services.clone(), event.clone());
        tokio::spawn(async move {
            if let Err(e) = crate::archive::locked(&services, &event.id, || copy_into_bin(&services, &event)).await {
                tracing::warn!(event = %event.slug, "a deleted race's data stayed in the store: {e:#}");
            }
        });
    }
    Ok(())
}

/// Deletes `event` and everything of it at once, with no bin — a demo, by hand or expired.
pub async fn delete_for_good(services: &Services, event: &Event, actor: &Actor) -> Result<()> {
    services.events.delete(&event.id, actor).await?;
    crate::archive::locked(services, &event.id, || purge_data(services, event, event.archived.as_ref())).await?;
    services.events.core().delete_untracked(crate::archive::LOCKS, &event.id).await
}

/// A binned race's data into a file and out of the store, under its lock — unless it was restored
/// first.
async fn copy_into_bin(services: &Services, event: &Event) -> Result<()> {
    let Some(mut binned) = entry(services, &event.id).await? else { return Ok(()) };
    if binned.file().is_some() {
        return Ok(());
    }
    let (record, keys) = crate::archive::copy_out(services, event, "system").await?;
    let size = record.bytes;
    binned.archived = Some(record);
    services.events.core().set_untracked(BIN, &event.id, &binned).await?;
    services.events.core().delete_keys(&keys).await?;
    tracing::info!(event = %event.slug, keys = keys.len(), bytes = size, "a deleted race's data went to the archive");
    Ok(())
}

/// Takes a race out of the bin: its document back among the events, its data back in the store.
pub async fn restore(services: &Services, id: &str, by: &str) -> Result<Event> {
    crate::archive::locked(services, id, || async {
        let binned = entry(services, id).await?.context("not in the bin")?;
        if services.events.get(id).await?.is_some() {
            anyhow::bail!("a race with this id exists");
        }
        let mut event = binned.event.clone();
        event.archived = None;
        if let Some(file) = binned.file() {
            crate::archive::put_back(services, &event.slug, file).await?;
        }
        let event = services.events.put(event, Actor::user(by).context("restore_event")).await?;
        services.events.core().delete_untracked(BIN, id).await?;
        if let Some(file) = binned.file()
            && let Ok(store) = crate::archive::store()
        {
            let _ = store.delete(&file.blob).await;
        }
        let _ = crate::activity::force_touch(services.events.core_handle_ref(), id).await;
        tracing::info!(event = %event.slug, by, "restored a race from the bin");
        Ok(event)
    })
    .await
}

/// Everything of a race but its event document, for good: its keys, its file, its logo, its
/// activity, its marks. Called holding its lock.
async fn purge_data(services: &Services, event: &Event, file: Option<&Archived>) -> Result<()> {
    let core = services.events.core();
    let keys: Vec<String> =
        core.export_prefix(&crate::archive::prefix(&event.slug)).await?.into_iter().map(|(k, _)| k).collect();
    core.delete_keys(&keys).await?;
    if let Some(file) = file
        && let Ok(store) = crate::archive::store()
    {
        store.delete(&file.blob).await?;
    }
    if let Err(e) = crate::avatars::forget_event(services.events.core_handle_ref(), &event.id).await {
        tracing::warn!(event = %event.id, "a deleted race's logo stayed: {e:#}");
    }
    core.delete_untracked("event_activity", &event.id).await?;
    let _ = crate::archive::mark(services, &event.id, None).await;
    Ok(())
}

/// Deletes one binned race for good.
async fn purge(services: &Services, id: &str) -> Result<()> {
    crate::archive::locked(services, id, || async {
        let Some(binned) = entry(services, id).await? else { return Ok(()) };
        purge_data(services, &binned.event, binned.file()).await?;
        services.events.core().delete_untracked(BIN, id).await?;
        tracing::info!(event = %binned.event.slug, "deleted a race for good");
        Ok(())
    })
    .await?;
    services.events.core().delete_untracked(crate::archive::LOCKS, id).await
}

/// Races deleted before the bin existed: their document went, their data stayed. Each is found
/// by its keys' hash tag, recognised by the deletion its document's history records — the
/// document, when, and by whom — and put in the bin, its [`KEEP_DAYS`] counted from now. A hash
/// tag no deletion explains is left alone. Once per deployment.
pub async fn adopt_orphans(services: &Services) -> Result<usize> {
    // Every replica starts this; one does it, the others wait and find it done.
    crate::archive::locked(services, "_adopt_orphans", || adopt_orphans_once(services)).await
}

async fn adopt_orphans_once(services: &Services) -> Result<usize> {
    const DONE: (&str, &str) = ("bin_meta", "orphans_adopted");
    let core = services.events.core();
    if core.get::<serde_json::Value>(DONE.0, DONE.1).await?.is_some() {
        return Ok(0);
    }
    let live: std::collections::HashSet<String> = services.events.list().await?.into_iter().map(|e| e.slug).collect();
    let binned: std::collections::HashSet<String> =
        core.get_by_prefix::<Binned>(BIN, "", "$").await?.into_iter().map(|(_, b)| b.event.slug).collect();
    let mut tags = std::collections::BTreeSet::new();
    for key in core.key_names("{").await? {
        if let Some(tag) = key.strip_prefix('{').and_then(|k| k.split_once('}')).map(|(tag, _)| tag)
            && let Some((slug, _)) = tag.split_once(':')
        {
            tags.insert(slug.to_owned());
        }
    }
    let now = chrono::Utc::now();
    let mut adopted = 0;
    for slug in tags {
        let Some(short) = slug.rsplit('-').next().filter(|s| s.len() == 8 && s.chars().all(|c| c.is_ascii_hexdigit())) else {
            continue;
        };
        if live.contains(&slug) || binned.contains(&slug) {
            continue;
        }
        let changes = core.get_by_prefix::<serde_json::Value>(crate::event::EVENTS_NAMESPACE, &format!("_change:{short}"), "$").await?;
        let deletion = changes
            .into_iter()
            .map(|(_, change)| change)
            .filter(|c| c["method"] == "delete" && c["prev_value"]["slug"] == slug.as_str())
            .max_by(|a, b| a["timestamp"].as_str().cmp(&b["timestamp"].as_str()));
        let Some(deletion) = deletion else { continue };
        let Ok(event) = serde_json::from_value::<Event>(deletion["prev_value"].clone()) else { continue };
        let entry = Binned {
            event,
            deleted_at: deletion["timestamp"].as_str().unwrap_or_default().to_owned(),
            deleted_by: deletion["context"]["actor"].as_str().unwrap_or("unknown").to_owned(),
            archived: None,
            kept_since: Some(now.to_rfc3339()),
        };
        core.set_untracked(BIN, &entry.event.id, &entry).await?;
        if crate::archive::enabled() {
            let event = entry.event.clone();
            if let Err(e) = crate::archive::locked(services, &event.id, || copy_into_bin(services, &event)).await {
                tracing::warn!(event = %slug, "a race deleted before the bin keeps its data in the store: {e:#}");
            }
        }
        adopted += 1;
    }
    core.set_untracked(DONE.0, DONE.1, &serde_json::json!({ "at": now.to_rfc3339(), "adopted": adopted })).await?;
    Ok(adopted)
}

/// One pass: every race in the bin longer than [`KEEP_DAYS`] is deleted for good.
pub async fn sweep(services: &Services) -> Result<usize> {
    let now = chrono::Utc::now();
    let mut done = 0;
    for (id, binned) in services.events.core().get_by_prefix::<Binned>(BIN, "", "$").await? {
        if binned.purge_at().is_some_and(|at| now >= at) {
            purge(services, &id).await?;
            done += 1;
        }
    }
    Ok(done)
}

// ---- routes --------------------------------------------------------------------------------

/// A race in the bin, as its owners see it.
#[derive(Debug, Serialize)]
pub struct BinnedSummary {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub deleted_at: String,
    pub deleted_by: String,
    /// When it is deleted for good.
    pub purge_at: String,
}

/// Whether `claims` may restore or finally delete `binned`: whoever could have deleted it — an
/// owner, directly or through a club, or an administrator — decided by the rule every route asks
/// (`access::role_from_parts`), so an API key's cap and race limit hold here too. A key is
/// never an owner, so a key never empties or restores the bin.
async fn may_handle(services: &Services, binned: &Binned, claims: &crate::auth::FirebaseClaims) -> Result<bool> {
    let caller = crate::access::Caller::new(claims, &services.super_admins);
    let memberships = crate::access::OrgMemberships::for_event(&services.orgs, caller.uid, &binned.event).await?;
    let role = crate::access::role_from_parts(
        &binned.event.id,
        &binned.event.members,
        &binned.event.org_grants,
        crate::org::Visibility::Private,
        caller,
        &memberships,
    );
    Ok(role.is_some_and(|role| role.can_administer()))
}

/// `GET {EVENTS_PATH}/bin`, `POST {EVENTS_PATH}/bin/{id}/restore`, `DELETE {EVENTS_PATH}/bin/{id}`.
pub fn routes(services: Arc<Services>) -> Router {
    let bin = format!("{}/bin", crate::api::EVENTS_PATH);
    Router::new()
        .route(&bin, get(list))
        .route(&format!("{bin}/{{id}}/restore"), post(restore_route))
        .route(&format!("{bin}/{{id}}"), delete(purge_route))
        .with_state(services)
}

async fn list(State(services): State<Arc<Services>>, AuthUser(claims): AuthUser) -> ApiResult<Json<Vec<BinnedSummary>>> {
    let mut items = Vec::new();
    for (id, binned) in services.events.core().get_by_prefix::<Binned>(BIN, "", "$").await? {
        if !may_handle(&services, &binned, &claims).await? {
            continue;
        }
        items.push(BinnedSummary {
            purge_at: binned.purge_at().map(|t| t.to_rfc3339()).unwrap_or_default(),
            id,
            name: binned.event.name,
            slug: binned.event.slug,
            deleted_at: binned.deleted_at,
            deleted_by: binned.deleted_by,
        });
    }
    items.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    Ok(Json(items))
}

async fn handled(services: &Services, id: &str, claims: &crate::auth::FirebaseClaims) -> ApiResult<()> {
    let binned = entry(services, id).await?.ok_or(ApiError::NotFound)?;
    if !may_handle(services, &binned, claims).await? {
        return Err(ApiError::NotFound);
    }
    Ok(())
}

async fn restore_route(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::api::EventSummary>> {
    handled(&services, &id, &claims).await?;
    let event = restore(&services, &id, &claims.sub).await.map_err(ApiError::Internal)?;
    let role = event.role_of(&claims.sub).unwrap_or(crate::rbac::Role::Owner);
    Ok(Json(crate::events_http::summarise(event, role)))
}

async fn purge_route(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    handled(&services, &id, &claims).await?;
    purge(&services, &id).await.map_err(ApiError::Internal)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A race deleted the old way — its document gone, its data left — is found, put in the bin
    /// with the document its history kept, and restored whole.
    #[tokio::test]
    async fn a_race_deleted_before_the_bin_is_taken_in_and_can_be_restored() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(steel_core::Core::open(dir.path().join("db.redb")).unwrap());
        let race = services.events.create_owned_by("Spring Cup", "anna", &Actor::user("anna")).await.unwrap();
        let other = services.events.create_owned_by("Kept Cup", "anna", &Actor::user("anna")).await.unwrap();
        let core = services.events.core();
        for (slug, n) in [(&race.slug, 3), (&other.slug, 1)] {
            for i in 0..n {
                core.set_untracked(&format!("{slug}:plugin:multiday:competitors"), &format!("c{i}"), &serde_json::json!({ "id": i })).await.unwrap();
            }
        }
        let held = core.export_prefix(&crate::archive::prefix(&race.slug)).await.unwrap();
        services.events.delete(&race.id, &Actor::user("anna")).await.unwrap();

        assert_eq!(adopt_orphans(&services).await.unwrap(), 1, "the deleted race, not the kept one");
        let binned = entry(&services, &race.id).await.unwrap().expect("in the bin");
        assert_eq!((binned.event.name.as_str(), binned.deleted_by.as_str()), ("Spring Cup", "anna"));
        assert!(binned.purge_at().unwrap() > chrono::Utc::now() + chrono::Duration::days(KEEP_DAYS - 1), "ninety days from now");
        assert_eq!(adopt_orphans(&services).await.unwrap(), 0, "once");

        let back = restore(&services, &race.id, "anna").await.unwrap();
        assert_eq!(back.slug, race.slug);
        assert_eq!(core.export_prefix(&crate::archive::prefix(&race.slug)).await.unwrap(), held);
        assert!(entry(&services, &race.id).await.unwrap().is_none());
    }
}
