//! Demo competitions delete themselves: **seven days after their last change**, unless somebody
//! extended them or switched it off. A demo is for practising and showing the software, and a
//! deployment collects them — every training session leaves one behind.
//!
//! The rule, one event at a time ([`deadline`]): the later of its newest change (the history's,
//! not merely somebody opening it), the moment the cleanup first noticed it as a demo, and its
//! creation, plus [`LIFETIME_DAYS`] — or an extension's date, if later. `forever` never expires.
//! Never deleted: anything not a demo, and a race a machine holds the lease on
//! (`master_http::require_writable`, as the delete route refuses it).
//!
//! The sweep ([`spawn_sweeper`]) runs on steel_online alone, hourly: a machine's own copy of a
//! race is its operator's, and nothing deletes it behind their back. The first pass that sees a
//! demo writes `noticed_at`, so a demo older than this feature has its full days of notice
//! after the deploy, and the settings page shows the date from then on.
//!
//! Managers see and change it at `GET`/`PUT {EVENTS_PATH}/{id}/demo-expiry`.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::event::{DemoKeep, EVENTS_NAMESPACE, Event};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Days a demo lives after its last change.
pub const LIFETIME_DAYS: i64 = 7;
/// The most one extension may add.
const MAX_EXTENSION_DAYS: u32 = 365;
/// How often the sweep looks.
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

pub const DEMO_EXPIRY_SUFFIX: &str = "demo-expiry";

fn parse(ts: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(ts).ok().map(|t| t.with_timezone(&Utc))
}

/// When this event deletes itself, or `None` if it never will (not a demo, or kept for ever).
pub async fn deadline(services: &Services, event: &Event) -> Result<Option<DateTime<Utc>>> {
    if !event.demo || event.demo_keep.forever {
        return Ok(None);
    }
    let newest = crate::audit::event_changes(
        services,
        event,
        crate::rbac::Role::Owner,
        crate::audit::Page { limit: 1, offset: 0 },
        &crate::audit::ChangeFilter::default(),
    )
    .await?
    .entries
    .first()
    .and_then(|change| parse(&change.timestamp));
    let base = [newest, event.demo_keep.noticed_at.as_deref().and_then(parse), parse(&event.created_at)]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or_else(Utc::now);
    let by_rule = base + chrono::Duration::days(LIFETIME_DAYS);
    let extended = event.demo_keep.until.as_deref().and_then(parse);
    Ok(Some(extended.map_or(by_rule, |until| until.max(by_rule))))
}

async fn write_keep(services: &Services, id: &str, keep: &DemoKeep, actor: &Actor) -> Result<()> {
    services
        .events
        .core_handle_ref()
        .set_path(EVENTS_NAMESPACE, id, "$.demo_keep", keep, actor.context("set_demo_keep"))
        .await?;
    Ok(())
}

/// One pass: notice demos not yet noticed, delete those past their deadline.
pub async fn sweep(services: &Services) -> Result<usize> {
    sweep_at(services, Utc::now()).await
}

/// [`sweep`] as at `now` — the tests pass a day the history cannot be back-dated to.
pub(crate) async fn sweep_at(services: &Services, now: DateTime<Utc>) -> Result<usize> {
    let mut deleted = 0;
    for event in services.events.list().await? {
        if !event.demo || event.demo_keep.forever {
            continue;
        }
        if event.demo_keep.noticed_at.is_none() {
            let keep = DemoKeep { noticed_at: Some(steel_core::now_ts()), ..event.demo_keep.clone() };
            write_keep(services, &event.id, &keep, &Actor::system()).await?;
            continue;
        }
        let Some(when) = deadline(services, &event).await? else { continue };
        if now < when {
            continue;
        }
        // A race a machine is running is never pulled from under it.
        if crate::master_http::require_writable(services, &event).await.is_err() {
            continue;
        }
        crate::bin::delete_for_good(services, &event, &Actor::system()).await?;
        tracing::info!(event = %event.id, name = %event.name, "deleted a demo competition untouched for {LIFETIME_DAYS} days");
        deleted += 1;
    }
    Ok(deleted)
}

/// The hourly sweep, for steel_online.
pub fn spawn_sweeper(services: Arc<Services>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = sweep(&services).await {
                tracing::warn!("the demo cleanup failed: {e:#}");
            }
        }
    });
}

/// What the settings page shows.
#[derive(Debug, Serialize)]
pub struct DemoExpiry {
    pub demo: bool,
    /// When it deletes itself; absent when it never will.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletes_at: Option<String>,
    pub forever: bool,
    pub lifetime_days: i64,
}

/// A manager's change: keep it for ever (or not), or keep it at least `extend_days` from now.
#[derive(Debug, Deserialize)]
pub struct DemoExpiryChange {
    #[serde(default)]
    pub forever: Option<bool>,
    #[serde(default)]
    pub extend_days: Option<u32>,
}

/// Mounted by steel_online alone, where the sweep runs.
pub fn attach_demo_expiry(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(&format!("{}/{{id}}/{DEMO_EXPIRY_SUFFIX}", crate::api::EVENTS_PATH), get(read).put(write))
        .with_state(services);
    router.merge(routes)
}

async fn answer(services: &Services, event: &Event) -> ApiResult<Json<DemoExpiry>> {
    Ok(Json(DemoExpiry {
        demo: event.demo,
        deletes_at: deadline(services, event).await?.map(|t| t.to_rfc3339()),
        forever: event.demo_keep.forever,
        lifetime_days: LIFETIME_DAYS,
    }))
}

async fn read(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<DemoExpiry>> {
    let (event, _) = crate::events_http::authorize(&services, &id, &claims).await?;
    answer(&services, &event).await
}

async fn write(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(change): Json<DemoExpiryChange>,
) -> ApiResult<Json<DemoExpiry>> {
    let (event, role) = crate::events_http::authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    if !event.demo {
        return Err(ApiError::BadRequest("only a demo competition deletes itself".into()));
    }
    crate::master_http::require_writable(&services, &event).await?;
    let mut keep = event.demo_keep.clone();
    if let Some(forever) = change.forever {
        keep.forever = forever;
    }
    if let Some(days) = change.extend_days {
        if days == 0 || days > MAX_EXTENSION_DAYS {
            return Err(ApiError::BadRequest(format!("an extension is 1 to {MAX_EXTENSION_DAYS} days")));
        }
        let until = Utc::now() + chrono::Duration::days(i64::from(days));
        // Never shortens: an extension that ends sooner than the present one is no extension.
        let current = keep.until.as_deref().and_then(parse);
        keep.until = Some(current.map_or(until, |c| c.max(until)).to_rfc3339());
    }
    write_keep(&services, &event.id, &keep, &Actor::from_claims(&claims)).await?;
    let event = services.events.get(&event.id).await?.ok_or(ApiError::NotFound)?;
    answer(&services, &event).await
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use steel_core::Core;

    async fn demo(services: &Services, name: &str) -> Event {
        let event = services.events.create_owned_by(name, "anna", &Actor::user("anna")).await.unwrap();
        services
            .events
            .core_handle_ref()
            .set_path(EVENTS_NAMESPACE, &event.id, "$.demo", &true, Actor::user("anna").context("t"))
            .await
            .unwrap();
        services.events.get(&event.id).await.unwrap().unwrap()
    }

    async fn keep(services: &Services, event: &Event, keep: DemoKeep) {
        let mut keep = keep;
        keep.noticed_at = services.events.get(&event.id).await.unwrap().unwrap().demo_keep.noticed_at;
        write_keep(services, &event.id, &keep, &Actor::user("anna")).await.unwrap();
    }

    #[tokio::test]
    async fn a_demo_is_noticed_first_then_deleted_a_week_after_its_last_change() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(Core::open(dir.path().join("db.redb")).unwrap());
        let plain = services.events.create_owned_by("Real race", "anna", &Actor::user("anna")).await.unwrap();
        let stale = demo(&services, "Stale demo").await;
        let forever = demo(&services, "Kept for ever").await;
        let extended = demo(&services, "Extended").await;

        // The first pass only notices, even a week on: nothing is deleted without notice.
        assert_eq!(sweep_at(&services, Utc::now() + chrono::Duration::days(8)).await.unwrap(), 0);
        let noticed = services.events.get(&stale.id).await.unwrap().unwrap();
        assert!(noticed.demo_keep.noticed_at.is_some());
        let due = deadline(&services, &noticed).await.unwrap().unwrap();
        assert!(due > Utc::now() + chrono::Duration::days(LIFETIME_DAYS - 1), "a week on: {due}");

        keep(&services, &forever, DemoKeep { forever: true, ..Default::default() }).await;
        let until = (Utc::now() + chrono::Duration::days(30)).to_rfc3339();
        keep(&services, &extended, DemoKeep { until: Some(until), ..Default::default() }).await;

        // Today nothing is due.
        assert_eq!(sweep(&services).await.unwrap(), 0);

        // Eight days on: the stale demo goes, the rest stay.
        assert_eq!(sweep_at(&services, Utc::now() + chrono::Duration::days(8)).await.unwrap(), 1);
        assert!(services.events.get(&stale.id).await.unwrap().is_none());
        for event in [&plain, &forever, &extended] {
            assert!(services.events.get(&event.id).await.unwrap().is_some(), "{} kept", event.name);
        }
        // A month on the extension has run out too; the real race and the kept demo stay.
        assert_eq!(sweep_at(&services, Utc::now() + chrono::Duration::days(31)).await.unwrap(), 1);
        assert!(services.events.get(&extended.id).await.unwrap().is_none());
        assert!(services.events.get(&plain.id).await.unwrap().is_some());
        assert!(services.events.get(&forever.id).await.unwrap().is_some());
    }
}
