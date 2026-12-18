//! Offering and running a migration over HTTP.
//!
//! Two routes, and the split between them is the whole of the interface: one says what would
//! happen, the other does it, and they are the same code — see [`crate::migrate`].
//!
//! **Manager and above, and only on a machine that may write to this race.** A migration
//! rewrites the shape of somebody's event, so it is not something a helper at the finish can
//! reach; and it goes through `require_writable`, which means a race a laptop is mastering is
//! migrated *by that laptop* rather than from the cloud behind its back. That last part is the
//! whole reason this exists instead of a script.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::EVENTS_PATH;
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::master_http::require_writable;
use crate::migrate;
use crate::services::Services;

/// Suffix on an event's path: `GET {EVENTS_PATH}/{id}/{MIGRATIONS_SUFFIX}`.
pub const MIGRATIONS_SUFFIX: &str = "migrations";

/// One migration, as the screen offering it needs to describe it.
#[derive(Debug, Clone, Serialize)]
pub struct MigrationSummary {
    pub id: &'static str,
    pub label: &'static str,
    pub describe: &'static str,
    pub to_format: &'static str,
    pub to_schema: &'static str,
    /// The version it brings the event to; absent on a move between formats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<&'static str>,
}

#[derive(Debug, Default, Deserialize)]
pub struct RunMigration {
    /// Answer what would happen, and write nothing. **The default**, so a request that forgot
    /// to say cannot be the one that rewrites a race.
    #[serde(default = "yes")]
    pub dry_run: bool,
}

fn yes() -> bool {
    true
}

/// A dry run's answer, or a real one's.
#[derive(Debug, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RunOutcome {
    Planned(migrate::Plan),
    Applied(migrate::Applied),
}

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_migrations(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/{MIGRATIONS_SUFFIX}"),
            get(list_migrations),
        )
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/{MIGRATIONS_SUFFIX}/{{mid}}"),
            post(run_migration),
        )
        .with_state(services);
    router.merge(routes)
}

/// What this event could be moved onto, which is usually nothing.
async fn list_migrations(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Vec<MigrationSummary>>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(
        migrate::offered_for(&event)
            .into_iter()
            .map(|m| {
                let (to_format, to_schema) = m.to();
                MigrationSummary {
                    id: m.id(),
                    label: m.label(),
                    describe: m.describe(),
                    to_format,
                    to_schema,
                    version: m.version(),
                }
            })
            .collect(),
    ))
}

/// Say what would happen, or make it happen.
async fn run_migration(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, mid)): Path<(String, String)>,
    body: Option<Json<RunMigration>>,
) -> ApiResult<Json<RunOutcome>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    // Offered rather than merely known: a migration whose `from` this event does not match
    // would be planned against documents that are not there and would write a shape nobody
    // asked for.
    let migration = migrate::offered_for(&event)
        .into_iter()
        .find(|m| m.id() == mid)
        .ok_or(ApiError::NotFound)?;

    let dry_run = body.map(|Json(b)| b.dry_run).unwrap_or(true);
    if dry_run {
        return Ok(Json(RunOutcome::Planned(
            migrate::plan_for(&services, &event, migration).await?,
        )));
    }

    // Only the machine running the race may change its shape. Checked here rather than
    // inside `apply`, so a dry run still answers from anywhere — reading what *would*
    // happen is not a write, and refusing it would send somebody to the master to find out
    // whether it is worth walking to the master.
    require_writable(&services, &event).await?;
    let actor = Actor::from_claims(&claims);
    Ok(Json(RunOutcome::Applied(
        migrate::apply(&services, &event, migration, &actor).await?,
    )))
}
