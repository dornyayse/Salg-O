//! Routes reserved for global administrators (`/api/super-admin/*`).
//!
//! Every handler here re-checks [`SuperAdmins::contains`] against the verified token.
//! There is no middleware doing it once for the group: a route added later that forgot
//! to opt in would otherwise expose every private organisation in the deployment, and
//! the cost of repeating one call per handler is nothing next to that.
//!
//! Non-admins get 404 rather than 403, so the existence of this surface is not
//! advertised to people who cannot use it.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, put};
use axum::{Json, Router};

use crate::admin_grants::{AdminGrantStore, AdminSource};
use crate::api::{
    AdminAnswer, AdminListParams, AdminPage, AdminEventSummary, AdminOrgSummary, AdminOverview, AdminUserSummary, ApiKeySummary,
    CreateApiKeyRequest, CreatedApiKey, SetAdmin, SUPER_ADMIN_API_KEYS_PATH,
    SUPER_ADMIN_API_KEY_PATH, SUPER_ADMIN_EVENTS_PATH, SUPER_ADMIN_ORGS_PATH,
    SUPER_ADMIN_OVERVIEW_PATH, SUPER_ADMIN_USER_ADMIN_PATH, SUPER_ADMIN_USERS_PATH,
    SUPER_ADMIN_EVENT_STATS_PATH, SUPER_ADMIN_STATS_PATH,
};
use crate::auth::{AuthUser, FirebaseClaims};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Adds the administrator routes. Mount **before**
/// [`attach_auth`](crate::http::attach_auth), like the others.
pub fn attach_super_admin(router: Router, services: Arc<Services>) -> Router {
    let admin = Router::new()
        .route(SUPER_ADMIN_OVERVIEW_PATH, get(overview))
        .route(SUPER_ADMIN_STATS_PATH, get(global_stats))
        .route(SUPER_ADMIN_EVENT_STATS_PATH, get(event_stats))
        // Here rather than with the event's own routes: the counters are steel_online's,
        // and these routes are mounted there alone.
        .route(crate::api::EVENT_STATS_PATH, get(own_event_stats))
        .route(crate::api::EVENT_MACHINE_STATS_PATH, axum::routing::post(machine_event_stats))
        .route(crate::api::PERF_PATH, axum::routing::post(perf).layer(axum::extract::DefaultBodyLimit::max(PERF_BODY_LIMIT)))
        .route(
            crate::api::EVENT_PERF_PATH,
            axum::routing::post(event_perf).layer(axum::extract::DefaultBodyLimit::max(PERF_BODY_LIMIT)),
        )
        .route(SUPER_ADMIN_ORGS_PATH, get(list_all_orgs))
        .route(SUPER_ADMIN_EVENTS_PATH, get(list_all_events))
        .route(SUPER_ADMIN_USERS_PATH, get(list_all_users))
        .route(SUPER_ADMIN_USER_ADMIN_PATH, put(set_admin))
        .route(&format!("{SUPER_ADMIN_USERS_PATH}/{{uid}}/view"), get(view_as))
        .route(SUPER_ADMIN_API_KEYS_PATH, get(list_api_keys).post(create_api_key))
        .route(SUPER_ADMIN_API_KEY_PATH, delete(revoke_api_key))
        .route(&format!("{}/{{id}}", crate::api::SUPER_ADMIN_PRESETS_PATH), put(save_preset).delete(delete_preset))
        .route(crate::api::SUPER_ADMIN_REGISTRY_PATH, get(registry_sources))
        .route(
            crate::api::SUPER_ADMIN_REGISTRY_IMPORT_PATH,
            axum::routing::post(registry_import)
                .layer(axum::extract::DefaultBodyLimit::max(REGISTRY_BODY_LIMIT)),
        )
        .route(crate::api::SUPER_ADMIN_REGISTRY_SOURCE_PATH, delete(registry_reset))
        .route(crate::api::SUPER_ADMIN_REGISTRY_QUERY_PATH, axum::routing::post(registry_query))
        .route(crate::api::SUPER_ADMIN_REGISTRY_VALUES_PATH, axum::routing::post(registry_values))
        .route(crate::api::SUPER_ADMIN_GRID_QUERY_PATH, axum::routing::post(admin_grid_query))
        .route(crate::api::SUPER_ADMIN_GRID_VALUES_PATH, axum::routing::post(admin_grid_values))
        .with_state(services);

    router.merge(admin)
}

/// `PUT {SUPER_ADMIN_PRESETS_PATH}/{id}` — creates or replaces a preset.
async fn save_preset(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
    Json(mut preset): Json<crate::presets::Preset>,
) -> ApiResult<Json<crate::presets::Preset>> {
    require_admin(&services, &claims, &headers).await?;
    preset.id = id;
    let saved = crate::presets::save(services.events.core_handle_ref(), preset, &crate::audit::Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    Ok(Json(saved))
}

/// `DELETE {SUPER_ADMIN_PRESETS_PATH}/{id}` — events made from it keep its name.
async fn delete_preset(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    require_admin(&services, &claims, &headers).await?;
    crate::presets::delete(services.events.core_handle_ref(), &id, &crate::audit::Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Fails unless the caller is a global administrator.
///
/// Through `Services` rather than the configured list directly, so this is the same
/// question `/api/me` answers. On steel_online — which is the only place these routes are
/// mounted — the two are identical, because the cloud *is* the deployment and has nobody
/// to ask; going through one accessor is what stops that from quietly diverging if they
/// are ever mounted somewhere that does.
async fn require_admin(
    services: &Services,
    claims: &FirebaseClaims,
    headers: &axum::http::HeaderMap,
) -> ApiResult<()> {
    if services.is_super_admin(claims, crate::auth::bearer(headers)).await {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// Who would still administer this deployment once `uid` no longer does.
///
/// Counted over everybody steel knows, because a configured *address* is only an
/// administrator once somebody holds it — see `administrator_uids`. Asked before removing an
/// administrator and before deleting an account ([`crate::account_deletion`]).
pub(crate) async fn administrators_without(
    services: &Services,
    uid: &str,
) -> anyhow::Result<std::collections::BTreeSet<String>> {
    let admins = &services.super_admins;
    let by_email: Vec<String> = services
        .users
        .all()
        .await?
        .into_iter()
        .filter(|u| admins.is_configured_email(u.email.as_deref(), u.email_verified))
        .map(|u| u.uid)
        .collect();
    let mut remaining = admins.administrator_uids(by_email);
    remaining.remove(uid);
    Ok(remaining)
}

/// `GET /api/super-admin/overview` — deployment-wide counts.
async fn overview(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<AdminOverview>> {
    require_admin(&services, &claims, &headers).await?;

    let orgs = services.orgs.all().await?;
    let events = services.events.list().await?;

    Ok(Json(AdminOverview {
        organisations: orgs.len(),
        public_organisations: orgs
            .iter()
            .filter(|o| o.visibility == crate::org::Visibility::Public)
            .count(),
        events: events.len(),
        public_events: events
            .iter()
            .filter(|e| e.visibility == crate::org::Visibility::Public)
            .count(),
        pending_invitations: orgs.iter().map(|o| o.invitations.len()).sum(),
        pending_join_requests: orgs.iter().map(|o| o.join_requests.len()).sum(),
    }))
}

/// How far back a statistics page looks.
#[derive(Debug, serde::Deserialize)]
struct StatsQuery {
    days: Option<i64>,
}

impl StatsQuery {
    fn days(&self) -> i64 {
        self.days.unwrap_or(7).clamp(1, crate::stats::RETENTION_DAYS)
    }
}

/// Names the uids a report saw, busiest first.
async fn named_users(
    services: &Services,
    seen: Vec<(String, usize)>,
    limit: usize,
) -> ApiResult<Vec<crate::api::StatsUser>> {
    let seen: Vec<(String, usize)> = seen.into_iter().take(limit).collect();
    let uids: Vec<&str> = seen.iter().map(|(uid, _)| uid.as_str()).collect();
    let profiles = services.users.get_many(&uids).await?;
    Ok(seen
        .into_iter()
        .map(|(uid, hours)| {
            let profile = profiles.iter().find(|p| p.uid == uid);
            crate::api::StatsUser {
                name: profile.and_then(|p| p.name.clone()),
                email: profile.and_then(|p| p.email.clone()),
                uid,
                hours,
            }
        })
        .collect())
}

/// `GET /api/super-admin/stats` — usage and load across the deployment.
async fn global_stats(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Query(query): Query<StatsQuery>,
) -> ApiResult<Json<crate::api::GlobalStats>> {
    require_admin(&services, &claims, &headers).await?;
    let core = services.events.core();
    // This replica's last half minute, so the page is not behind what it just did.
    crate::stats::flush(core).await?;

    let now = chrono::Utc::now();
    let since = crate::stats::since(now, query.days());
    let hours = crate::stats::global_hours(core, &since).await?;
    let (mut report, seen) = crate::stats::report(&hours, &since, now);
    report.users = named_users(&services, seen, 20).await?;
    report.machine = machine_report(&services, None, &since, now).await?;

    let events = services.events.list().await?;
    let orgs = services.orgs.all().await?;
    let touched = crate::activity::all(core).await?;
    let within = |days: i64| {
        let cutoff = now - chrono::Duration::days(days);
        touched
            .values()
            .filter(|at| {
                chrono::DateTime::parse_from_rfc3339(at).is_ok_and(|t| t.with_timezone(&chrono::Utc) >= cutoff)
            })
            .count()
    };
    let mut by_format = std::collections::BTreeMap::new();
    for event in &events {
        let format = event.schema.as_ref().map_or("none", |s| s.plugin_id.as_str());
        *by_format.entry(format.to_owned()).or_insert(0) += 1;
    }
    let snapshot = crate::api::DeploymentSnapshot {
        events: events.len(),
        public_events: events.iter().filter(|e| e.visibility == crate::org::Visibility::Public).count(),
        demo_events: events.iter().filter(|e| e.demo).count(),
        organisations: orgs.len(),
        users_known: services.users.all().await?.len(),
        active_day: within(1),
        active_week: within(7),
        active_month: within(30),
        by_format,
    };

    // Only races that still exist: a deleted one's hours stay for thirty days, and would
    // otherwise take a place in the list from a race somebody can open.
    let mut rows: Vec<crate::api::StatsEventRow> = crate::stats::per_event(core, &since)
        .await?
        .into_iter()
        .filter(|(id, _)| events.iter().any(|e| &e.id == id))
        .map(|(id, b)| crate::api::StatsEventRow {
            name: events.iter().find(|e| e.id == id).map(|e| e.name.clone()).unwrap_or_default(),
            requests: b.requests,
            writes: b.writes,
            card_reads: b.card_reads,
            users: b.users.len(),
            server_errors: b.server_errors,
            ms_sum: b.latency_ms_sum,
            id,
        })
        .collect();
    rows.sort_by(|a, b| b.requests.cmp(&a.requests).then_with(|| a.name.cmp(&b.name)));
    rows.truncate(50);

    Ok(Json(crate::api::GlobalStats { snapshot, report, events: rows }))
}

/// `GET /api/super-admin/events/{id}/stats` — the same for one event, and its history.
async fn event_stats(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<StatsQuery>,
) -> ApiResult<Json<crate::api::EventStats>> {
    require_admin(&services, &claims, &headers).await?;
    let event = services.events.get(&id).await?.ok_or(ApiError::NotFound)?;
    Ok(Json(stats_of(&services, &event, query.days()).await?))
}

/// `GET /api/events/{id}/stats` — the same page for the event's own managers and owners,
/// under the event rather than the administrators' area. The numbers are about their own
/// race, including who worked on it; anybody below manager is refused.
async fn own_event_stats(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Query(query): Query<StatsQuery>,
) -> ApiResult<Json<crate::api::EventStats>> {
    let (event, role) = crate::events_http::authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(stats_of(&services, &event, query.days()).await?))
}

/// A minute of one tab's timings is a few kilobytes; anything near this is not one.
const PERF_BODY_LIMIT: usize = 64 * 1024;

/// `POST /api/perf` — timings from a page that is about no event. Anybody may send them,
/// signed in or not: the public results page is the one most people load.
async fn perf(Json(report): Json<crate::api::PerfReport>) -> StatusCode {
    crate::stats::client_timings(None, &report.metrics);
    StatusCode::NO_CONTENT
}

/// `POST /api/events/{id}/perf` — the same, about a page of one event, from anybody who may
/// see that event at all (its public face included).
async fn event_perf(
    State(services): State<Arc<Services>>,
    crate::auth::MaybeAuthUser(claims): crate::auth::MaybeAuthUser,
    Path(id): Path<String>,
    Json(report): Json<crate::api::PerfReport>,
) -> ApiResult<StatusCode> {
    let (event, _access) = crate::events_http::authorize_public(&services, &id, claims.as_ref()).await?;
    crate::stats::client_timings(Some(&event.id), &report.metrics);
    Ok(StatusCode::NO_CONTENT)
}

/// What the machines counted and sent up, as a report of its own; `None` when none has.
async fn machine_report(
    services: &Services,
    event_id: Option<&str>,
    since: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> ApiResult<Option<Box<crate::api::StatsReport>>> {
    let hours = crate::stats::machine_hours(services.events.core(), event_id, since).await?;
    if hours.values().all(|b| b.requests == 0 && b.background.is_empty() && b.measures.is_empty() && b.sync.is_empty()) {
        return Ok(None);
    }
    let (mut report, seen) = crate::stats::report(&hours, since, now);
    report.users = named_users(services, seen, 20).await?;
    Ok(Some(Box::new(report)))
}

/// `POST /api/events/{id}/stats/machine` — a machine running the race sends what it counted.
/// Manager and up, as running the race is; the hours are its own and replace what it sent
/// for them before.
async fn machine_event_stats(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::MachineStatsUpload>,
) -> ApiResult<Json<serde_json::Value>> {
    let (event, role) = crate::events_http::authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let kept = crate::stats::store_machine_hours(services.events.core(), &event.id, &body.instance_id, &body.hours).await?;
    Ok(Json(serde_json::json!({ "kept": kept })))
}

/// One event's snapshot, usage over the last `days`, and its history by day.
async fn stats_of(
    services: &Services,
    event: &crate::event::Event,
    days: i64,
) -> ApiResult<crate::api::EventStats> {
    let core = services.events.core();
    crate::stats::flush(core).await?;

    let now = chrono::Utc::now();
    let since = crate::stats::since(now, days);
    let hours = crate::stats::event_hours(core, &event.id, &since).await?;
    let (mut report, seen) = crate::stats::report(&hours, &since, now);
    report.users = named_users(services, seen, 100).await?;
    report.machine = machine_report(services, Some(&event.id), &since, now).await?;

    let format = crate::format_host::of_event(event);
    let mut collections = Vec::new();
    if let Some(format) = format {
        for spec in format.collections() {
            let namespace = crate::format_host::data_namespace(&event.slug, format.id(), &spec.name);
            collections.push(crate::api::CollectionCount {
                collection: spec.name.clone(),
                documents: core.count(&namespace, "").await?,
            });
        }
    }
    let last_touched = Some(crate::activity::of(core, &event.id).await?).filter(|t| !t.is_empty());
    let snapshot = crate::api::EventSnapshot {
        format: event.schema.as_ref().map(|s| s.plugin_id.clone()),
        schema: event.schema.as_ref().map(|s| s.schema_id.clone()),
        demo: event.demo,
        visibility: event.visibility,
        members: event.members.len(),
        collections,
        card_reads: core.count(&crate::readout::SiReadoutStore::namespace(&event.slug), "").await?,
        last_touched,
        id: event.id.clone(),
        name: event.name.clone(),
        slug: event.slug.clone(),
    };
    let history = crate::audit::daily_changes(services, event).await?;

    Ok(crate::api::EventStats { snapshot, report, history })
}

/// `GET /api/super-admin/organisations` — every organisation, private included.
async fn list_all_orgs(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Query(params): Query<AdminListParams>,
) -> ApiResult<Json<AdminAnswer<AdminOrgSummary>>> {
    require_admin(&services, &claims, &headers).await?;

    let needle = params.needle();
    let mut orgs: Vec<AdminOrgSummary> = services
        .orgs
        .all()
        .await?
        .into_iter()
        .filter(|o| needle.is_empty() || o.name.to_lowercase().contains(&needle) || o.slug.contains(&needle))
        .filter(|o| params.visibility.is_none_or(|v| o.visibility == v))
        .filter(|o| params.only.as_deref() != Some("mine") || o.role_of(&claims.sub).is_some())
        .map(|o| AdminOrgSummary {
            member_count: o.members.len(),
            invitation_count: o.invitations.len(),
            join_request_count: o.join_requests.len(),
            // A super admin is not necessarily a member; report what they hold, if
            // anything, so the UI can distinguish "mine" from "everyone else's".
            own_role: o.role_of(&claims.sub),
            short_name: o.short(),
            id: o.id,
            name: o.name,
            slug: o.slug,
            visibility: o.visibility,
        })
        .collect();
    match params.sort.as_deref() {
        Some("members") => orgs.sort_by(|a, b| b.member_count.cmp(&a.member_count).then_with(|| a.name.cmp(&b.name))),
        _ => orgs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
    }
    Ok(Json(AdminAnswer::of(&params, orgs)))
}

/// `GET /api/super-admin/events` — every event, private included.
///
/// Off the events index (`event_index`), whose entries carry everything a row shows: no event
/// document is read, however many races the deployment holds.
async fn list_all_events(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Query(params): Query<AdminListParams>,
) -> ApiResult<Json<AdminAnswer<AdminEventSummary>>> {
    require_admin(&services, &claims, &headers).await?;
    crate::events_http::ensure_event_index(&services).await;

    let sort = match params.sort.as_deref() {
        Some("date") => crate::event_index::EventSort::Date,
        Some("date_asc") => crate::event_index::EventSort::DateAsc,
        _ => crate::event_index::EventSort::Recent,
    };
    let query = crate::event_index::EventQuery {
        q: params.q.as_deref().unwrap_or_default().trim().to_owned(),
        visibility: params.visibility,
        sort,
        offset: 0,
        limit: usize::MAX,
        ..Default::default()
    };
    let mine = params.only.as_deref() == Some("mine");
    let uid = claims.sub.clone();
    let page = crate::event_index::page(services.events.core_handle_ref(), &query, |entry| {
        // An administrator sees every race; "mine" narrows to those they hold a role on.
        (!mine || entry.members.contains_key(&uid)).then_some(crate::rbac::Role::Owner)
    })
    .await?;
    let mut events: Vec<AdminEventSummary> = page
        .entries
        .into_iter()
        .map(|(e, _)| AdminEventSummary {
            member_count: e.members.len(),
            org_grant_count: e.org_grants.len(),
            own_role: e.members.get(&claims.sub).copied(),
            id: e.id,
            name: e.name,
            slug: e.slug,
            visibility: e.visibility,
            date: e.date,
            touched_at: e.touched_at,
        })
        .collect();
    // The old answer was by name; a page asks for an order, and by name is one of them.
    if !params.paged() || params.sort.as_deref() == Some("name") {
        events.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }
    Ok(Json(AdminAnswer::of(&params, events)))
}

/// `GET /api/super-admin/users/{uid}/view` — **what one person sees**: their organisations, and
/// every race they can open with their role on it and why — read-only, worked out by the same
/// rules every request is decided by (`access::effective_role`), asked as them. A
/// password-protected race counts as closed unless something else lets them in, since this
/// request presents no password. Nothing here acts as them.
async fn view_as(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(uid): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    require_admin(&services, &claims, &headers).await?;
    let profile = services.users.get(&uid).await?;
    let memberships = crate::access::OrgMemberships::load(&services.orgs, &uid).await?;
    let orgs = services.orgs.all().await?;
    let org_name = |id: &str| orgs.iter().find(|o| o.id == id).map(|o| o.name.clone()).unwrap_or_default();

    let organisations: Vec<serde_json::Value> = orgs
        .iter()
        .filter_map(|o| {
            o.role_of(&uid)
                .map(|role| serde_json::json!({ "id": o.id, "name": o.name, "slug": o.slug, "role": role }))
        })
        .collect();

    let mut events = services.events.list().await?;
    events.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = Vec::new();
    for event in events {
        let role = crate::access::effective_role(&event, crate::access::Caller::user(&uid), &memberships);
        let mut via = Vec::new();
        if let Some(direct) = event.members.get(&uid) {
            via.push(serde_json::json!({ "kind": "member", "role": direct }));
        }
        for grant in &event.org_grants {
            if memberships.role_in(&grant.org_id).is_some_and(|held| held >= grant.min_org_role) {
                via.push(serde_json::json!({
                    "kind": "organisation", "organisation": org_name(&grant.org_id),
                    "org_role": grant.min_org_role, "role": grant.event_role,
                }));
            }
        }
        let public = event.visibility == crate::org::Visibility::Public;
        let protected = public && !event.passwords().is_empty();
        if public && !protected {
            via.push(serde_json::json!({ "kind": "public", "role": crate::rbac::Role::Viewer }));
        }
        // Locked rather than absent: they can still open it, with the password.
        let locked = protected && role.is_none();
        if role.is_none() && !locked {
            continue;
        }
        out.push(serde_json::json!({
            "id": event.id, "name": event.name, "slug": event.slug,
            "role": role, "via": via, "locked": locked,
            "visibility": event.visibility, "demo": event.demo,
            "date": crate::api::event_date(&event),
        }));
    }
    Ok(Json(serde_json::json!({
        "user": {
            "uid": uid,
            "email": profile.as_ref().and_then(|p| p.email.clone()),
            "name": profile.as_ref().and_then(|p| p.name.clone()),
        },
        "organisations": organisations,
        "events": out,
    })))
}

/// `GET /api/super-admin/users` — everybody steel has ever seen a token for.
///
/// **That last part is the whole caveat, and the page says so too.** Firebase is the
/// source of truth for identity and steel never asks it anything; what it has is the
/// cache in [`crate::user`], written by the `/api/me` handler and by nothing else. The
/// frontend calls that on every page load, so in practice this is everybody who has
/// opened the application — but somebody invited last week who has not signed in yet is
/// not here, and this list is "who has used this deployment" rather than "who has an
/// account". Making it the second thing would mean the Admin SDK and a service-account
/// key that can mint identities, which is a much larger thing to hold than a list of
/// names is worth.
///
/// Newest first, by when steel last learned anything about them: an administrator opening
/// this is far more often asking "who has turned up" than reading the alphabet.
async fn list_all_users(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Query(params): Query<AdminListParams>,
) -> ApiResult<Json<AdminAnswer<AdminUserSummary>>> {
    require_admin(&services, &claims, &headers).await?;

    let needle = params.needle();
    let mut users: Vec<crate::user::UserProfile> = services
        .users
        .all()
        .await?
        .into_iter()
        .filter(|u| {
            needle.is_empty()
                || [u.name.as_deref(), u.email.as_deref(), Some(u.uid.as_str())]
                    .into_iter()
                    .flatten()
                    .any(|field| field.to_lowercase().contains(&needle))
        })
        .filter(|u| match params.only.as_deref() {
            Some("admins") => services.super_admins.covers(&u.uid, u.email.as_deref(), u.email_verified),
            Some("never_signed_in") => u.never_signed_in,
            _ => true,
        })
        .collect();
    match params.sort.as_deref() {
        Some("first_seen") => users.sort_by(|a, b| b.first_seen.cmp(&a.first_seen)),
        Some("name") => users.sort_by_key(|u| u.name.clone().or_else(|| u.email.clone()).unwrap_or_default().to_lowercase()),
        _ => users.sort_by(|a, b| b.last_seen.cmp(&a.last_seen)),
    }
    // Memberships are counted for the rows shown only, from the organisations and the events
    // index — never by reading every event document, which this did once for every person.
    let (total, shown) = if params.paged() {
        let (offset, limit) = params.window();
        let total = users.len();
        (Some(total), users.into_iter().skip(offset).take(limit).collect::<Vec<_>>())
    } else {
        (None, users)
    };
    let orgs = services.orgs.all().await?;
    crate::events_http::ensure_event_index(&services).await;
    let index = crate::event_index::page(
        services.events.core_handle_ref(),
        &crate::event_index::EventQuery { limit: usize::MAX, ..Default::default() },
        |_| Some(crate::rbac::Role::Owner),
    )
    .await?;
    let summaries: Vec<AdminUserSummary> = shown
        .into_iter()
        .map(|u| AdminUserSummary {
            organisation_count: orgs.iter().filter(|o| o.role_of(&u.uid).is_some()).count(),
            event_count: index.entries.iter().filter(|(e, _)| e.members.contains_key(&u.uid)).count(),
            super_admin: services.super_admins.covers(&u.uid, u.email.as_deref(), u.email_verified),
            admin_source: admin_source(&services.super_admins, &u),
            never_signed_in: u.never_signed_in,
            uid: u.uid,
            email: u.email,
            email_verified: u.email_verified,
            name: u.name,
            picture: u.picture,
            first_seen: u.first_seen,
            last_seen: u.last_seen,
        })
        .collect();
    Ok(Json(match total {
        Some(total) => AdminAnswer::Page(AdminPage { items: summaries, total }),
        None => AdminAnswer::Everything(summaries),
    }))
}

/// Where an administrator's authority comes from, or `None` if they have none.
///
/// Configuration wins when both apply: it is the half that cannot be removed here, so
/// reporting a grant on top of it would offer a button that changes nothing anybody can see.
fn admin_source(
    admins: &crate::super_admin::SuperAdmins,
    user: &crate::user::UserProfile,
) -> Option<AdminSource> {
    if admins.is_configured_uid(&user.uid)
        || admins.is_configured_email(user.email.as_deref(), user.email_verified)
    {
        return Some(AdminSource::Configured);
    }
    admins.is_granted(&user.uid).then_some(AdminSource::Granted)
}

/// `PUT /api/super-admin/users/{uid}/admin` — make somebody an administrator, or stop.
///
/// `GET /api/super-admin/api-keys` — the keys this deployment holds.
///
/// Never the hash: see [`ApiKeySummary`]. What comes back is what identifies a row to the
/// person deciding which one to withdraw.
async fn list_api_keys(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Vec<ApiKeySummary>>> {
    require_admin(&services, &claims, &headers).await?;
    let keys = crate::api_keys::list(services.events.core_handle_ref()).await?;
    Ok(Json(keys.into_iter().map(ApiKeySummary::of).collect()))
}

/// `POST /api/super-admin/api-keys` — issue one, acting as the administrator, exactly as
/// `POST /api/me/api-keys` would. A key acts as a person; there is no deployment key.
async fn create_api_key(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Json(body): Json<CreateApiKeyRequest>,
) -> ApiResult<(StatusCode, Json<CreatedApiKey>)> {
    require_admin(&services, &claims, &headers).await?;
    crate::api_keys_http::issue(&services, &claims, body).await
}

/// `DELETE /api/super-admin/api-keys/{id}` — withdraw one.
///
/// Withdrawing a key that is already gone answers 204 as well. Two administrators pressing
/// the same button, or one pressing it twice, is not a failure worth a red banner — and the
/// state they wanted is the state they get.
async fn revoke_api_key(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    require_admin(&services, &claims, &headers).await?;
    crate::api_keys::revoke(services.events.core_handle_ref(), &id).await?;
    tracing::info!(key = %id, "API key revoked");
    Ok(StatusCode::NO_CONTENT)
}

/// The largest competitor list an import takes. MTFSZ's is about 7 MB for six thousand people.
const REGISTRY_BODY_LIMIT: usize = 64 * 1024 * 1024;

/// `GET /api/super-admin/registry` — the sources imported so far, and how many each holds.
async fn registry_sources(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Vec<crate::registry::RegistryMeta>>> {
    require_admin(&services, &claims, &headers).await?;
    Ok(Json(crate::registry::sources(services.events.core_handle_ref()).await?))
}

/// `POST /api/super-admin/registry/{source}/import` — replace one source with the file in the
/// body. A refusal (unknown source, not a competitor list, nobody in it) replaces nothing.
async fn registry_import(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(source): Path<String>,
    // Bytes, not a string: OE's archive is not UTF-8, and is decoded by its reader.
    body: axum::body::Bytes,
) -> ApiResult<Json<crate::registry::RegistryMeta>> {
    require_admin(&services, &claims, &headers).await?;
    let meta = crate::registry::import(services.events.core_handle_ref(), &source, &body, &claims.sub)
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    tracing::info!(source = %meta.source, count = meta.count, "competitor register imported");
    Ok(Json(meta))
}

/// `DELETE /api/super-admin/registry/{source}` — empty one source, both its files. Entries
/// that were filled from it keep what was written; their register ids point at nobody until
/// the source is imported again and the entries re-linked ("Fill from the register").
async fn registry_reset(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(source): Path<String>,
) -> ApiResult<StatusCode> {
    require_admin(&services, &claims, &headers).await?;
    let removed = crate::registry::reset(services.events.core_handle_ref(), &source)
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    tracing::info!(source = %source, removed, by = %claims.sub, "competitor register source reset");
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/super-admin/registry/query` — one page of the register.
async fn registry_query(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Json(query): Json<crate::grid_query::GridQuery>,
) -> ApiResult<Json<crate::grid_query::GridPage>> {
    require_admin(&services, &claims, &headers).await?;
    let rows = crate::registry::rows(services.events.core_handle_ref()).await?;
    Ok(Json(crate::grid_query::run(rows.to_vec(), &crate::registry::columns(), &query)?))
}

/// Which administrators' list the shared grid asks for, by its place in the address.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum AdminList {
    Users,
    Organisations,
    Events,
}

/// Every row of one administrators' list, as its own endpoint answers when no page is asked for
/// — the same rows, the same rules — flattened to what the grid's columns show.
async fn admin_grid_rows(
    services: &Arc<Services>,
    claims: &crate::auth::FirebaseClaims,
    headers: &axum::http::HeaderMap,
    list: AdminList,
) -> ApiResult<Vec<serde_json::Value>> {
    fn everything<T>(answer: AdminAnswer<T>) -> Vec<T> {
        match answer {
            AdminAnswer::Everything(rows) => rows,
            AdminAnswer::Page(page) => page.items,
        }
    }
    let as_row = |value: Result<serde_json::Value, serde_json::Error>| value.map_err(|e| ApiError::Internal(e.into()));
    let state = || State(services.clone());
    let who = || AuthUser(claims.clone());
    let all = || Query(AdminListParams::default());
    let mut rows = Vec::new();
    match list {
        AdminList::Users => {
            for user in everything(list_all_users(state(), who(), headers.clone(), all()).await?.0) {
                let mut row = as_row(serde_json::to_value(&user))?;
                row["id"] = serde_json::json!(user.uid);
                // Who they are on one line: the name, else the address, else the id.
                row["display_name"] = serde_json::json!(user.name.clone().or(user.email.clone()).unwrap_or(user.uid.clone()));
                row["admin"] = serde_json::json!(match user.admin_source {
                    Some(AdminSource::Configured) => "configured",
                    Some(AdminSource::Granted) => "granted",
                    None => "none",
                });
                rows.push(row);
            }
        }
        AdminList::Organisations => {
            for org in everything(list_all_orgs(state(), who(), headers.clone(), all()).await?.0) {
                let mut row = as_row(serde_json::to_value(&org))?;
                if org.own_role.is_none() {
                    row["own_role"] = serde_json::json!("none");
                }
                rows.push(row);
            }
        }
        AdminList::Events => {
            for event in everything(list_all_events(state(), who(), headers.clone(), all()).await?.0) {
                let mut row = as_row(serde_json::to_value(&event))?;
                if event.own_role.is_none() {
                    row["own_role"] = serde_json::json!("none");
                }
                rows.push(row);
            }
        }
    }
    Ok(rows)
}

/// The columns of one administrators' list. Labels in English, translated by the page — as the
/// register's are.
fn admin_grid_columns(list: AdminList) -> Vec<steel_formats::ColumnSpec> {
    let columns = match list {
        AdminList::Users => serde_json::json!([
            { "field": "display_name", "label": "Person", "kind": "text", "sortable": true, "searchable": true, "sticky": true, "priority": 0 },
            { "field": "email", "label": "Email", "kind": "text", "sortable": true, "searchable": true, "priority": 1 },
            { "field": "organisation_count", "label": "Organisations", "kind": "number", "sortable": true, "priority": 2 },
            { "field": "event_count", "label": "Events", "kind": "number", "sortable": true, "priority": 2 },
            { "field": "first_seen", "label": "First seen", "kind": "text", "sortable": true, "priority": 3 },
            { "field": "last_seen", "label": "Last change", "kind": "text", "sortable": true, "priority": 2 },
            { "field": "admin", "label": "Administrator", "kind": "select", "sortable": true, "filterable": true, "groupable": true, "priority": 1,
              "options": [
                { "value": "configured", "label": "From configuration" },
                { "value": "granted", "label": "Granted here" },
                { "value": "none", "label": "No" },
              ] },
            { "field": "never_signed_in", "label": "Not signed in yet", "kind": "boolean", "filterable": true, "default_hidden": true, "priority": 4 },
            { "field": "uid", "label": "UID", "kind": "text", "searchable": true, "default_hidden": true, "priority": 4 },
        ]),
        AdminList::Organisations => serde_json::json!([
            { "field": "name", "label": "Name", "kind": "text", "sortable": true, "searchable": true, "sticky": true, "priority": 0 },
            { "field": "short_name", "label": "Short name", "kind": "text", "sortable": true, "searchable": true, "priority": 2 },
            { "field": "slug", "label": "Address", "kind": "text", "searchable": true, "default_hidden": true, "priority": 4 },
            { "field": "visibility", "label": "Visibility", "kind": "select", "sortable": true, "filterable": true, "groupable": true, "priority": 1,
              "options": [ { "value": "public", "label": "Public" }, { "value": "private", "label": "Private" } ] },
            { "field": "member_count", "label": "Members", "kind": "number", "sortable": true, "priority": 1 },
            { "field": "invitation_count", "label": "Invited", "kind": "number", "sortable": true, "priority": 3 },
            { "field": "join_request_count", "label": "Requests to join", "kind": "number", "sortable": true, "priority": 2 },
            { "field": "own_role", "label": "My role", "kind": "select", "sortable": true, "filterable": true, "groupable": true, "priority": 2,
              "options": [
                { "value": "owner", "label": "Owner" }, { "value": "admin", "label": "Admin" },
                { "value": "staff", "label": "Staff" }, { "value": "member", "label": "Member" },
                { "value": "none", "label": "Not a member" },
              ] },
        ]),
        AdminList::Events => serde_json::json!([
            { "field": "name", "label": "Name", "kind": "text", "sortable": true, "searchable": true, "sticky": true, "priority": 0 },
            { "field": "date", "label": "Race day", "kind": "date", "sortable": true, "priority": 1 },
            { "field": "slug", "label": "Address", "kind": "text", "searchable": true, "default_hidden": true, "priority": 4 },
            { "field": "visibility", "label": "Visibility", "kind": "select", "sortable": true, "filterable": true, "groupable": true, "priority": 1,
              "options": [ { "value": "public", "label": "Public" }, { "value": "private", "label": "Private" } ] },
            { "field": "member_count", "label": "Members", "kind": "number", "sortable": true, "priority": 2 },
            { "field": "org_grant_count", "label": "Club grants", "kind": "number", "sortable": true, "priority": 3 },
            { "field": "own_role", "label": "My role", "kind": "select", "sortable": true, "filterable": true, "groupable": true, "priority": 2,
              "options": [
                { "value": "owner", "label": "Owner" }, { "value": "manager", "label": "Manager" },
                { "value": "timekeeper", "label": "Timekeeper" }, { "value": "viewer", "label": "Viewer" },
                { "value": "none", "label": "Not a member" },
              ] },
            { "field": "touched_at", "label": "Last worked on", "kind": "text", "sortable": true, "priority": 2 },
        ]),
    };
    serde_json::from_value(columns).expect("the administrators' columns are well formed")
}

/// `POST /api/super-admin/grid/{list}/query` — one page of an administrators' list, searched,
/// filtered, ordered and cut by the grid's own rules (`grid_query`), as every other grid is.
async fn admin_grid_query(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(list): Path<AdminList>,
    Json(query): Json<crate::grid_query::GridQuery>,
) -> ApiResult<Json<crate::grid_query::GridPage>> {
    require_admin(&services, &claims, &headers).await?;
    let rows = admin_grid_rows(&services, &claims, &headers, list).await?;
    Ok(Json(crate::grid_query::run(rows, &admin_grid_columns(list), &query)?))
}

/// `POST /api/super-admin/grid/{list}/values` — what one column of an administrators' list holds.
async fn admin_grid_values(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(list): Path<AdminList>,
    Json(query): Json<crate::plugin_http::ValuesQuery>,
) -> ApiResult<Json<crate::plugin_http::ValuesResponse>> {
    require_admin(&services, &claims, &headers).await?;
    let columns = admin_grid_columns(list);
    let column = columns.iter().find(|c| c.field == query.field).ok_or(ApiError::NotFound)?;
    if !column.filterable {
        return Err(ApiError::BadRequest(format!("{} does not offer its values", column.label)));
    }
    let rows = admin_grid_rows(&services, &claims, &headers, list).await?;
    Ok(Json(crate::plugin_http::ValuesResponse {
        values: crate::grid_query::distinct_values(&rows, &query.field, crate::grid_query::MAX_VALUES),
    }))
}

/// `POST /api/super-admin/registry/values` — what one column of the register holds.
async fn registry_values(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Json(query): Json<crate::plugin_http::ValuesQuery>,
) -> ApiResult<Json<crate::plugin_http::ValuesResponse>> {
    require_admin(&services, &claims, &headers).await?;
    let columns = crate::registry::columns();
    let column = columns.iter().find(|c| c.field == query.field).ok_or(ApiError::NotFound)?;
    if !column.filterable {
        return Err(ApiError::BadRequest(format!("{} does not offer its values", column.label)));
    }
    let rows = crate::registry::rows(services.events.core_handle_ref()).await?;
    Ok(Json(crate::plugin_http::ValuesResponse {
        values: crate::grid_query::distinct_values(&rows, &query.field, crate::grid_query::MAX_VALUES),
    }))
}

/// The guards are in [`crate::admin_grants`] and are the whole reason this is safe enough to
/// exist: the environment's administrators cannot be removed here, the last administrator
/// cannot be removed at all, and somebody steel has never seen cannot be promoted.
async fn set_admin(
    State(services): State<Arc<Services>>,
    Path(uid): Path<String>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Json(body): Json<SetAdmin>,
) -> ApiResult<Json<AdminUserSummary>> {
    require_admin(&services, &claims, &headers).await?;

    // A uid nobody has ever presented is a typo or somebody else's deployment. The page
    // only offers this per row, so the guard costs nothing anyone will meet by accident.
    let Some(user) = services.users.get(&uid).await? else {
        return Err(ApiError::BadRequest(
            "steel has never seen that uid — they have to sign in once first".to_owned(),
        ));
    };

    let admins = &services.super_admins;
    let configured = admins.is_configured_uid(&user.uid)
        || admins.is_configured_email(user.email.as_deref(), user.email_verified);

    let store = AdminGrantStore::new(services.core.clone());
    if body.admin {
        if configured {
            // Nothing to do, and saying so beats storing a grant that changes nothing.
            return Err(ApiError::BadRequest(
                "they are already an administrator in this server's configuration".to_owned(),
            ));
        }
        store.grant(&user.uid, &claims.sub).await?;
    } else {
        if configured {
            return Err(ApiError::BadRequest(
                "that administrator is set in this server's configuration, so it cannot be \
                 changed here — edit STEEL_SUPER_ADMIN_UIDS or STEEL_SUPER_ADMIN_EMAILS and \
                 restart the server"
                    .to_owned(),
            ));
        }
        if administrators_without(&services, &user.uid).await?.is_empty() {
            // With nobody left, the only way back is an environment variable and a restart
            // — which on a deployment somebody else operates is a support ticket.
            return Err(ApiError::BadRequest(
                "that is the last administrator — promote somebody else first".to_owned(),
            ));
        }
        store.revoke(&user.uid).await?;
    }

    // This replica, now; the others within `admin_grants::REFRESH`.
    store.apply_to(admins).await?;
    tracing::info!(
        by = %claims.sub,
        uid = %user.uid,
        admin = body.admin,
        "an administrator changed who administers this deployment"
    );

    let orgs = services.orgs.all().await?;
    let events = services.events.list().await?;
    Ok(Json(AdminUserSummary {
        organisation_count: orgs.iter().filter(|o| o.role_of(&user.uid).is_some()).count(),
        event_count: events.iter().filter(|e| e.role_of(&user.uid).is_some()).count(),
        super_admin: admins.covers(&user.uid, user.email.as_deref(), user.email_verified),
        admin_source: admin_source(admins, &user),
        never_signed_in: user.never_signed_in,
        uid: user.uid,
        email: user.email,
        email_verified: user.email_verified,
        name: user.name,
        picture: user.picture,
        first_seen: user.first_seen,
        last_seen: user.last_seen,
    }))
}

#[cfg(test)]
mod tests {

    /// A create-event body, carrying the schema every event must name.
    ///
    /// An event cannot exist without a format, and with the formats compiled in there is
    /// always one on offer — so choosing one is no longer optional. These tests are about
    /// membership, visibility and roles rather than about racing, so the choice is the same
    /// one every time and is made here.
    fn new_event(name: &str) -> serde_json::Value {
        let mut body = serde_json::json!({ "name": name });
        body["schema"] = serde_json::json!({
            "plugin_id": "multiday",
            "schema_id": "individual",
            "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
        });
        body
    }

    /// As [`new_event`], with extra fields on top.
    fn new_event_with(name: &str, extra: serde_json::Value) -> serde_json::Value {
        let mut body = new_event(name);
        if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                body.insert(key.clone(), value.clone());
            }
        }
        body
    }
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::org::Visibility;
    use crate::{attach_events, attach_orgs, http, Services, SuperAdmins};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";
    const ROOT: &str = "root-uid";

    fn app(services: Arc<Services>) -> Router {
        let router = attach_orgs(http::router(), services.clone());
        let router = attach_events(router, services.clone());
        let router = attach_super_admin(router, services.clone());
        http::attach_auth(
            router,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        )
    }

    fn token_for(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid,
            "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10,
            "exp": now + 3600,
        }))
    }

    /// `ROOT` is a configured administrator; everyone else is not.
    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = SuperAdmins::new([ROOT.to_owned()], []);
        (Arc::new(Services::with_super_admins(core, admins)), dir)
    }

    async fn call(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(uid) = uid {
            req = req.header("authorization", format!("Bearer {}", token_for(uid)));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    /// The administrators' lists answer one page when asked, searched, filtered and ordered on
    /// the server, with the length of the whole filtered list — and everything, as before, to
    /// a caller that asks for no page.
    #[tokio::test]
    async fn the_administrators_lists_are_paged_on_the_server() {
        let (services, _dir) = services();
        for uid in ["alice", "bob", ROOT] {
            call(&services, "GET", crate::api::ME_PATH, Some(uid), None).await;
        }
        for name in ["Gamma Cup", "Alpha Cup", "Beta Race"] {
            let (status, _) = call(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(new_event(name))).await;
            assert!(status.is_success());
        }
        services.orgs.create("Dornyay SE", crate::org::Visibility::Public, "alice").await.unwrap();
        services.orgs.create("Another club", crate::org::Visibility::Private, "bob").await.unwrap();

        // Events, off the index.
        let (status, page) = call(&services, "GET", &format!("{SUPER_ADMIN_EVENTS_PATH}?limit=2"), Some(ROOT), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!((page["total"].as_u64(), page["items"].as_array().unwrap().len()), (Some(3), 2));
        let (_, page) = call(&services, "GET", &format!("{SUPER_ADMIN_EVENTS_PATH}?q=cup&sort=name"), Some(ROOT), None).await;
        let names: Vec<&str> = page["items"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Alpha Cup", "Gamma Cup"]);
        assert_eq!(page["items"][0]["member_count"], 1);
        let (_, page) = call(&services, "GET", &format!("{SUPER_ADMIN_EVENTS_PATH}?only=mine"), Some(ROOT), None).await;
        assert_eq!(page["total"], 0, "the administrator holds no role on alice's races");
        let (_, everything) = call(&services, "GET", SUPER_ADMIN_EVENTS_PATH, Some(ROOT), None).await;
        assert_eq!(everything.as_array().unwrap().len(), 3, "no page asked, everything as before");

        // Organisations.
        let (_, page) = call(&services, "GET", &format!("{SUPER_ADMIN_ORGS_PATH}?visibility=private"), Some(ROOT), None).await;
        assert_eq!(page["total"], 1);
        assert_eq!(page["items"][0]["name"], "Another club");
        let (_, page) = call(&services, "GET", &format!("{SUPER_ADMIN_ORGS_PATH}?q=dornyay&limit=10"), Some(ROOT), None).await;
        assert_eq!(page["items"][0]["member_count"], 1);

        // Users, with their memberships counted.
        let (_, page) = call(&services, "GET", &format!("{SUPER_ADMIN_USERS_PATH}?q=alice"), Some(ROOT), None).await;
        assert_eq!(page["total"], 1);
        assert_eq!(page["items"][0]["event_count"], 3);
        assert_eq!(page["items"][0]["organisation_count"], 1);
        let (_, page) = call(&services, "GET", &format!("{SUPER_ADMIN_USERS_PATH}?only=admins"), Some(ROOT), None).await;
        assert_eq!(page["total"], 1);
        assert_eq!(page["items"][0]["uid"], ROOT);
        let (_, everything) = call(&services, "GET", SUPER_ADMIN_USERS_PATH, Some(ROOT), None).await;
        assert_eq!(everything.as_array().unwrap().len(), 3);

        // Nobody else gets any of it.
        let (status, _) = call(&services, "GET", &format!("{SUPER_ADMIN_USERS_PATH}?limit=5"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// **The administrators' lists in the shared grid** (`/api/super-admin/grid/{list}/query`):
    /// the same rows the lists give, searched, filtered, ordered and paged by the grid's rules,
    /// with the flattened columns a row shows — and nothing for anybody else.
    #[tokio::test]
    async fn the_administrators_lists_are_grids() {
        let (services, _dir) = services();
        for uid in ["alice", "bob", ROOT] {
            call(&services, "GET", crate::api::ME_PATH, Some(uid), None).await;
        }
        for name in ["Gamma Cup", "Alpha Cup", "Beta Race"] {
            let (status, _) = call(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(new_event(name))).await;
            assert!(status.is_success());
        }
        services.orgs.create("Dornyay SE", crate::org::Visibility::Public, "alice").await.unwrap();
        services.orgs.create("Another club", crate::org::Visibility::Private, "bob").await.unwrap();
        let grid = |list: &str| format!("/api/super-admin/grid/{list}/query");

        let (status, page) = call(&services, "POST", &grid("events"), Some(ROOT), Some(json!({ "size": 2, "sort": [{ "field": "name", "dir": "asc" }] }))).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], 3);
        let names: Vec<&str> = page["rows"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Alpha Cup", "Beta Race"], "the first page of two, by name");
        assert_eq!(page["rows"][0]["own_role"], "none", "the administrator holds no role on alice's races");
        let (_, page) = call(&services, "POST", &grid("events"), Some(ROOT), Some(json!({ "q": "cup" }))).await;
        assert_eq!(page["total"], 2);

        let (_, page) = call(&services, "POST", &grid("organisations"), Some(ROOT), Some(json!({ "filters": [{ "field": "visibility", "op": "eq", "value": "private" }] }))).await;
        assert_eq!(page["total"], 1);
        assert_eq!(page["rows"][0]["name"], "Another club");

        let (_, page) = call(&services, "POST", &grid("users"), Some(ROOT), Some(json!({ "filters": [{ "field": "admin", "op": "eq", "value": "none" }] }))).await;
        assert_eq!(page["total"], 2, "alice and bob administer nothing: {page}");
        let alice = page["rows"].as_array().unwrap().iter().find(|u| u["uid"] == "alice").unwrap();
        assert_eq!((alice["id"].as_str(), alice["event_count"].as_u64(), alice["organisation_count"].as_u64()), (Some("alice"), Some(3), Some(1)));
        let (status, values) = call(&services, "POST", "/api/super-admin/grid/users/values", Some(ROOT), Some(json!({ "field": "admin" }))).await;
        assert_eq!(status, StatusCode::OK, "{values}");

        // Nobody else gets any of it, and a list that does not exist is not one.
        let (status, _) = call(&services, "POST", &grid("users"), Some("alice"), Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&services, "POST", &grid("readouts"), Some(ROOT), Some(json!({}))).await;
        assert!(status.is_client_error());
    }

    /// The same as [`call`], for the routes that answer in plain text.
    ///
    /// A refusal here is a sentence written for the administrator reading it — "that is the
    /// last administrator", not a code — so the tests assert on the words rather than only
    /// on the status.
    async fn call_text(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: &str,
        body: serde_json::Value,
    ) -> (StatusCode, String) {
        let res = app(services.clone())
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("authorization", format!("Bearer {}", token_for(uid)))
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Somebody steel has seen, which is what a grant can be made against.
    async fn seen(services: &Arc<Services>, uid: &str, email: Option<&str>, verified: bool) {
        services
            .users
            .record(&crate::auth::FirebaseClaims {
                sub: uid.to_owned(),
                email: email.map(str::to_owned),
                email_verified: Some(verified),
                name: None,
                picture: None,
                exp: 0,
                iat: 0,
                auth_time: None,
                key: None,
                acting: None,
            })
            .await
            .unwrap();
    }

    fn admin_path(uid: &str) -> String {
        format!("/api/super-admin/users/{uid}/admin")
    }

    #[tokio::test]
    async fn an_administrator_can_promote_somebody_and_demote_them_again() {
        let (services, _dir) = services();
        seen(&services, "anna", Some("anna@club.hu"), true).await;

        // Before: an ordinary user, and the admin surface is not there for her.
        let (status, _) = call(&services, "GET", SUPER_ADMIN_OVERVIEW_PATH, Some("anna"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, body) =
            call(&services, "PUT", &admin_path("anna"), Some(ROOT), Some(json!({ "admin": true })))
                .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["super_admin"], true);
        assert_eq!(body["admin_source"], "granted");

        // The grant is live on this process immediately, not at the next refresh: the
        // administrator who pressed the button is going to look straight away.
        let (status, _) = call(&services, "GET", SUPER_ADMIN_OVERVIEW_PATH, Some("anna"), None).await;
        assert_eq!(status, StatusCode::OK);

        let (status, body) =
            call(&services, "PUT", &admin_path("anna"), Some(ROOT), Some(json!({ "admin": false })))
                .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["super_admin"], false);
        assert_eq!(body["admin_source"], serde_json::Value::Null);

        let (status, _) = call(&services, "GET", SUPER_ADMIN_OVERVIEW_PATH, Some("anna"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_grant_outlives_the_process_that_made_it() {
        // The whole point of storing it: a deployment restarts and its administrators are
        // still its administrators.
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();

        let first = Arc::new(Services::with_super_admins(
            core.clone(),
            SuperAdmins::new([ROOT.to_owned()], []),
        ));
        seen(&first, "anna", None, false).await;
        let (status, _) =
            call(&first, "PUT", &admin_path("anna"), Some(ROOT), Some(json!({ "admin": true })))
                .await;
        assert_eq!(status, StatusCode::OK);

        // A second process over the same database, as a restart or a second replica is.
        let restarted = Arc::new(Services::with_super_admins(
            core,
            SuperAdmins::new([ROOT.to_owned()], []),
        ));
        assert!(!restarted.super_admins.covers("anna", None, false), "not before it reads them");
        crate::admin_grants::AdminGrantStore::new(restarted.events.core_handle())
            .apply_to(&restarted.super_admins)
            .await
            .unwrap();
        assert!(restarted.super_admins.covers("anna", None, false));
    }

    /// **What somebody sees**: a race they are on with their role, a public one read-only, a
    /// password-protected one as locked, a private one not at all — and only for an administrator.
    #[tokio::test]
    async fn an_administrator_sees_what_somebody_else_sees() {
        let (services, _dir) = services();
        let make = |name: &'static str| {
            let services = services.clone();
            async move {
                let (status, made) = call(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(new_event(name))).await;
                assert_eq!(status, StatusCode::CREATED, "{made}");
                made["id"].as_str().unwrap().to_owned()
            }
        };
        let theirs = make("Theirs").await;
        let public = make("Public").await;
        let locked = make("Locked").await;
        let _private = make("Private").await;
        let ev = |id: &str, tail: &str| format!("{}/{id}/{tail}", crate::api::EVENTS_PATH);
        call(&services, "PUT", &ev(&theirs, "members/bob"), Some("alice"), Some(json!({ "role": "timekeeper" }))).await;
        for id in [&public, &locked] {
            call(&services, "PUT", &ev(id, "visibility"), Some("alice"), Some(json!({ "visibility": "public" }))).await;
        }
        call(&services, "PUT", &ev(&locked, "public_password"), Some("alice"), Some(json!({ "passwords": ["titok"] }))).await;

        let path = format!("{SUPER_ADMIN_USERS_PATH}/bob/view");
        let (status, _) = call(&services, "GET", &path, Some("alice"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "not for anybody else");
        let (status, view) = call(&services, "GET", &path, Some(ROOT), None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        let row = |name: &str| view["events"].as_array().unwrap().iter().find(|e| e["name"] == name).cloned();
        assert_eq!(row("Theirs").unwrap()["role"], "timekeeper");
        assert_eq!(row("Theirs").unwrap()["via"][0]["kind"], "member");
        assert_eq!(row("Public").unwrap()["role"], "viewer");
        assert_eq!(row("Locked").unwrap()["locked"], true);
        assert!(row("Locked").unwrap()["role"].is_null());
        assert!(row("Private").is_none(), "{view}");
    }

    #[tokio::test]
    async fn a_configured_administrator_cannot_be_demoted_from_the_application() {
        let (services, _dir) = services();
        seen(&services, ROOT, None, false).await;

        let (status, body) =
            call_text(&services, "PUT", &admin_path(ROOT), ROOT, json!({ "admin": false })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // Says what to do instead, because the alternative is somebody pressing it twice
        // and concluding the button is broken.
        assert!(body.contains("STEEL_SUPER_ADMIN_UIDS"), "{body}");
        assert!(services.super_admins.covers(ROOT, None, false));
    }

    #[tokio::test]
    async fn the_last_administrator_cannot_remove_themselves() {
        // A deployment with nothing configured, administered only by a grant — which is
        // what one looks like after somebody moves the list out of the environment.
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let services = Arc::new(Services::with_super_admins(core, SuperAdmins::new([], [])));
        seen(&services, "anna", None, false).await;
        let store = crate::admin_grants::AdminGrantStore::new(services.events.core_handle());
        store.grant("anna", "somebody").await.unwrap();
        store.apply_to(&services.super_admins).await.unwrap();

        let (status, body) =
            call_text(&services, "PUT", &admin_path("anna"), "anna", json!({ "admin": false }))
                .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("last administrator"), "{body}");
        assert!(services.super_admins.covers("anna", None, false), "still an administrator");
    }

    #[tokio::test]
    async fn stepping_down_is_allowed_while_somebody_else_can_still_administer() {
        // The guard above is about the deployment losing its last administrator, not about
        // forbidding somebody from giving up authority they no longer want.
        let (services, _dir) = services();
        seen(&services, "anna", None, false).await;
        call(&services, "PUT", &admin_path("anna"), Some(ROOT), Some(json!({ "admin": true })))
            .await;

        let (status, body) =
            call(&services, "PUT", &admin_path("anna"), Some("anna"), Some(json!({ "admin": false })))
                .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["super_admin"], false);
    }

    #[tokio::test]
    async fn somebody_steel_has_never_seen_cannot_be_promoted() {
        let (services, _dir) = services();
        let (status, body) =
            call_text(&services, "PUT", &admin_path("a-typo"), ROOT, json!({ "admin": true })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("sign in"), "{body}");
    }

    #[tokio::test]
    async fn an_ordinary_user_cannot_promote_anybody_including_themselves() {
        let (services, _dir) = services();
        seen(&services, "anna", None, false).await;

        let (status, _) =
            call(&services, "PUT", &admin_path("anna"), Some("anna"), Some(json!({ "admin": true })))
                .await;
        // The escalation this whole surface has to refuse, answered like the rest of it:
        // 404, so the route does not confirm its own existence.
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!services.super_admins.covers("anna", None, false));
    }

    #[tokio::test]
    async fn admin_surface_is_invisible_to_ordinary_users() {
        let (services, _dir) = services();
        for path in [
            SUPER_ADMIN_OVERVIEW_PATH,
            SUPER_ADMIN_ORGS_PATH,
            SUPER_ADMIN_EVENTS_PATH,
            SUPER_ADMIN_USERS_PATH,
        ] {
            // 404, not 403: the surface's existence is not advertised.
            let (status, _) = call(&services, "GET", path, Some("nobody"), None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            let (status, _) = call(&services, "GET", path, None, None).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        }
    }

    #[tokio::test]
    async fn me_reports_administrator_status() {
        let (services, _dir) = services();
        let (_, me) = call(&services, "GET", crate::api::ME_PATH, Some(ROOT), None).await;
        assert_eq!(me["super_admin"], true);

        let (_, me) = call(&services, "GET", crate::api::ME_PATH, Some("nobody"), None).await;
        assert_eq!(me["super_admin"], false);
    }

    #[tokio::test]
    async fn admin_sees_private_organisations_and_events() {
        let (services, _dir) = services();
        // Alice's private org and private event; the admin is a member of neither.
        let (_, org) = call(
            &services,
            "POST",
            crate::api::ORGS_PATH,
            Some("alice"),
            Some(new_event_with("Secret Club", json!({ "visibility": "private" }))),
        )
        .await;
        let org_id = org["id"].as_str().unwrap().to_owned();
        let (_, event) = call(
            &services,
            "POST",
            crate::api::EVENTS_PATH,
            Some("alice"),
            Some(new_event("Secret Cup")),
        )
        .await;
        let event_id = event["id"].as_str().unwrap().to_owned();

        // A stranger sees nothing.
        let (_, listed) =
            call(&services, "GET", crate::api::ORGS_PATH, Some("mallory"), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);

        // The administrator sees both, without holding any role on them.
        let (status, orgs) =
            call(&services, "GET", SUPER_ADMIN_ORGS_PATH, Some(ROOT), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(orgs.as_array().unwrap().len(), 1);
        assert_eq!(orgs[0]["visibility"], "private");
        assert_eq!(orgs[0]["own_role"], serde_json::Value::Null);

        let (_, events) = call(&services, "GET", SUPER_ADMIN_EVENTS_PATH, Some(ROOT), None).await;
        assert_eq!(events.as_array().unwrap().len(), 1);

        // ...and can act on them through the ordinary routes.
        let (status, fetched) = call(
            &services,
            "GET",
            &format!("{}/{org_id}", crate::api::ORGS_PATH),
            Some(ROOT),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(fetched["role"], "owner");

        let (status, fetched) = call(
            &services,
            "GET",
            &format!("{}/{event_id}", crate::api::EVENTS_PATH),
            Some(ROOT),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(fetched["role"], "owner");

        // The same requests from a stranger stay refused.
        let (status, _) = call(
            &services,
            "GET",
            &format!("{}/{event_id}", crate::api::EVENTS_PATH),
            Some("mallory"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn public_events_are_readable_by_any_signed_in_user() {
        let (services, _dir) = services();
        let (_, event) = call(
            &services,
            "POST",
            crate::api::EVENTS_PATH,
            Some("alice"),
            Some(new_event("Open Cup")),
        )
        .await;
        let event_id = event["id"].as_str().unwrap().to_owned();
        // New events are private.
        assert_eq!(event["visibility"], "private");

        let (_, listed) =
            call(&services, "GET", crate::api::EVENTS_PATH, Some("stranger"), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);

        let (status, updated) = call(
            &services,
            "PUT",
            &format!("{}/{event_id}/visibility", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(json!({ "visibility": "public" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(updated["visibility"], "public");
        // Making it public does not demote its owner.
        assert_eq!(updated["role"], "owner");

        // A stranger can now read it, as a viewer, but not write.
        let (_, listed) =
            call(&services, "GET", crate::api::EVENTS_PATH, Some("stranger"), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["role"], "viewer");

        let (status, _) = call(
            &services,
            "PATCH",
            &format!("{}/{event_id}", crate::api::EVENTS_PATH),
            Some("stranger"),
            Some(new_event("Hijacked")),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Only an owner may flip visibility.
        let (status, _) = call(
            &services,
            "PUT",
            &format!("{}/{event_id}/visibility", crate::api::EVENTS_PATH),
            Some("stranger"),
            Some(json!({ "visibility": "private" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let _ = Visibility::Public;
    }

    #[tokio::test]
    async fn the_user_list_is_who_has_signed_in_with_what_they_belong_to() {
        let (services, _dir) = services();

        // Empty, though the administrator asking is plainly a user of the deployment:
        // profiles are written by `/api/me` and by nothing else, so a token that has only
        // ever been used on other routes leaves no trace. Worth pinning, because it is
        // the exact shape of what this page can honestly claim to list.
        let (status, users) = call(&services, "GET", SUPER_ADMIN_USERS_PATH, Some(ROOT), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(users.as_array().unwrap().len(), 0);

        // The frontend calls `/api/me` on every page load, so in practice this is
        // everybody who has opened the application.
        call(&services, "GET", crate::api::ME_PATH, Some(ROOT), None).await;
        let (_, users) = call(&services, "GET", SUPER_ADMIN_USERS_PATH, Some(ROOT), None).await;
        assert_eq!(users.as_array().unwrap().len(), 1);
        assert_eq!(users[0]["uid"], ROOT);
        // Configured by uid, and reported as such rather than recomputed differently here.
        assert_eq!(users[0]["super_admin"], true);

        // Alice signs in and makes an org and an event; Bob only signs in.
        call(
            &services,
            "POST",
            crate::api::ORGS_PATH,
            Some("alice"),
            Some(new_event_with("Club", json!({ "visibility": "private" }))),
        )
        .await;
        call(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(new_event("Cup")))
            .await;
        call(&services, "GET", crate::api::ME_PATH, Some("alice"), None).await;
        call(&services, "GET", crate::api::ME_PATH, Some("bob"), None).await;

        let (_, users) = call(&services, "GET", SUPER_ADMIN_USERS_PATH, Some(ROOT), None).await;
        let by_uid = |uid: &str| {
            users
                .as_array()
                .unwrap()
                .iter()
                .find(|u| u["uid"] == uid)
                .cloned()
                .unwrap_or_else(|| panic!("{uid} is not in the list"))
        };
        assert_eq!(users.as_array().unwrap().len(), 3);

        let alice = by_uid("alice");
        assert_eq!(alice["organisation_count"], 1);
        assert_eq!(alice["event_count"], 1);
        assert_eq!(alice["super_admin"], false);

        let bob = by_uid("bob");
        assert_eq!(bob["organisation_count"], 0);
        assert_eq!(bob["event_count"], 0);

        // Alice's private org is counted for her but is nobody else's membership.
        assert_eq!(by_uid(ROOT)["organisation_count"], 0);
    }

    #[tokio::test]
    async fn overview_counts_the_whole_deployment() {
        let (services, _dir) = services();
        call(
            &services,
            "POST",
            crate::api::ORGS_PATH,
            Some("alice"),
            Some(new_event_with("A", json!({ "visibility": "public" }))),
        )
        .await;
        call(
            &services,
            "POST",
            crate::api::ORGS_PATH,
            Some("bob"),
            Some(new_event_with("B", json!({ "visibility": "private" }))),
        )
        .await;
        call(
            &services,
            "POST",
            crate::api::EVENTS_PATH,
            Some("alice"),
            Some(new_event("Cup")),
        )
        .await;

        let (status, overview) =
            call(&services, "GET", SUPER_ADMIN_OVERVIEW_PATH, Some(ROOT), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(overview["organisations"], 2);
        assert_eq!(overview["public_organisations"], 1);
        assert_eq!(overview["events"], 1);
        assert_eq!(overview["public_events"], 0);
    }

    /// A machine's own figures arrive as a report of their own under the event's — its hour
    /// replaced, not added, when it sends it again — and a stranger cannot send any.
    #[tokio::test]
    async fn a_machines_figures_are_the_events_and_kept_apart() {
        let _recorder = crate::stats::TEST_LOCK.lock().await;
        let (services, _dir) = services();
        let app = app(services.clone());
        let send = |uri: String, method: &'static str, uid: &'static str, body: Option<serde_json::Value>| {
            let app = app.clone();
            async move {
                let mut req = Request::builder().method(method).uri(uri).header("authorization", format!("Bearer {}", token_for(uid)));
                if body.is_some() {
                    req = req.header("content-type", "application/json");
                }
                let response = app.oneshot(req.body(Body::from(body.map(|b| b.to_string()).unwrap_or_default())).unwrap()).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
                (status, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default())
            }
        };
        let (_, event) = send(crate::api::EVENTS_PATH.to_owned(), "POST", "alice", Some(new_event("Cup"))).await;
        let id = event["id"].as_str().unwrap().to_owned();
        let hour = crate::stats::upload_hours().pop().unwrap();
        let upload = |requests: u64| {
            json!({ "instance_id": "laptop-1", "hours": { hour.clone(): { "requests": requests, "measures": { "queue.batch": { "count": 1, "sum": 3.0, "max": 3.0 } } } } })
        };
        let path = crate::api::EVENT_MACHINE_STATS_PATH.replace("{id}", &id);
        let (status, _) = send(path.clone(), "POST", "alice", Some(upload(5))).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(path.clone(), "POST", "alice", Some(upload(7))).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(path, "POST", "bob", Some(upload(100))).await;
        assert!(status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND, "a stranger: {status}");

        let own = crate::api::EVENT_STATS_PATH.replace("{id}", &id);
        let (_, mine) = send(own, "GET", "alice", None).await;
        let machine = &mine["report"]["machine"];
        assert_eq!(machine["totals"]["requests"], 7, "the hour as last sent: {machine}");
        assert_eq!(machine["measures"][0]["name"], "queue.batch");
    }

    #[tokio::test]
    async fn statistics_count_requests_users_and_an_events_history() {
        let _recorder = crate::stats::TEST_LOCK.lock().await;
        let (services, _dir) = services();
        let counted = crate::stats::attach(app(services.clone()), services.events.core_handle());
        let send = |uri: String, method: &'static str, uid: &'static str, body: Option<serde_json::Value>| {
            let counted = counted.clone();
            async move {
                let mut req = Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("authorization", format!("Bearer {}", token_for(uid)));
                if body.is_some() {
                    req = req.header("content-type", "application/json");
                }
                let req = req
                    .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
                    .unwrap();
                let response = counted.oneshot(req).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
                (status, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default())
            }
        };

        let (_, event) =
            send(crate::api::EVENTS_PATH.to_owned(), "POST", "alice", Some(new_event("Cup"))).await;
        let id = event["id"].as_str().unwrap().to_owned();
        let (status, _) = send(format!("{}/{id}", crate::api::EVENTS_PATH), "GET", "alice", None).await;
        assert_eq!(status, StatusCode::OK);

        let (status, global) = send(format!("{SUPER_ADMIN_STATS_PATH}?days=1"), "GET", ROOT, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(global["report"]["hours"].as_array().unwrap().len(), 24);
        assert!(global["report"]["totals"]["requests"].as_u64().unwrap() >= 2);
        assert!(
            global["report"]["users"].as_array().unwrap().iter().any(|u| u["uid"] == "alice"),
            "a verified caller is a user of the hour: {global}"
        );
        let row = global["events"].as_array().unwrap().iter().find(|e| e["id"] == id.as_str()).cloned();
        assert_eq!(row.expect("the event is in the busiest list")["name"], "Cup");
        assert_eq!(global["snapshot"]["events"], 1);

        let path = SUPER_ADMIN_EVENT_STATS_PATH.replace("{id}", &id);
        let (status, one) = send(path.clone(), "GET", ROOT, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(one["snapshot"]["name"], "Cup");
        assert!(one["report"]["totals"]["requests"].as_u64().unwrap() >= 1);
        assert!(
            one["history"].as_array().unwrap().iter().any(|d| d["source"] == "event"),
            "creating the event is in its history: {one}"
        );

        let (status, _) = send(path, "GET", "alice", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "the event's own owner is not an administrator");

        // Under the event, the same numbers are the owner's — and nobody else's.
        let own = crate::api::EVENT_STATS_PATH.replace("{id}", &id);
        let (status, mine) = send(own.clone(), "GET", "alice", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(mine["snapshot"]["name"], "Cup");

        // What a page measured is the event's, and its delivery is not a request.
        let before = mine["report"]["totals"]["requests"].as_u64().unwrap();
        let perf = crate::api::EVENT_PERF_PATH.replace("{id}", &id);
        let timings = json!({ "metrics": { "load.lcp": [900.0, 1500.0] } });
        let (status, _) = send(perf.clone(), "POST", "alice", Some(timings.clone())).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = send(perf, "POST", "bob", Some(timings)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "a private event takes no timings from a stranger");
        let (_, mine) = send(own.clone(), "GET", "alice", None).await;
        let lcp = mine["report"]["client"].as_array().unwrap().iter().find(|m| m["name"] == "load.lcp").cloned();
        let lcp = lcp.expect("the timing is in the event's report");
        assert_eq!(lcp["count"], 2);
        assert_eq!(lcp["ms_p75"], 2000.0);
        assert_eq!(
            mine["report"]["totals"]["requests"].as_u64().unwrap(),
            before + 1,
            "the stats read itself counts, the timings do not"
        );

        // A write is counted by the command the page named; untold, by what it did.
        let visibility = format!("{}/{id}/visibility", crate::api::EVENTS_PATH);
        let req = Request::builder()
            .method("PUT")
            .uri(&visibility)
            .header("authorization", format!("Bearer {}", token_for("alice")))
            .header("content-type", "application/json")
            .header(crate::stats::COMMAND_HEADER, "event.publish")
            .body(Body::from(json!({ "visibility": "public" }).to_string()))
            .unwrap();
        assert_eq!(counted.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
        send(visibility, "PUT", "alice", Some(json!({ "visibility": "private" }))).await;
        let (_, mine) = send(own.clone(), "GET", "alice", None).await;
        let commands = mine["report"]["commands"].as_array().unwrap();
        let named = |n: &str| commands.iter().find(|c| c["name"] == n).cloned();
        assert_eq!(named("event.publish").expect("the named write")["users"], 1);
        assert_eq!(named("PUT visibility").expect("the unnamed one")["count"], 1);

        let (status, _) = send(own, "GET", "bob", None).await;
        // 404 rather than 403: a private event does not admit it exists to a stranger.
        assert_eq!(status, StatusCode::NOT_FOUND, "somebody with no role on the event");
    }

    #[tokio::test]
    async fn the_journal_keeps_each_tab_its_writes_and_what_the_page_saw() {
        let (services, _dir) = services();
        // The routes before `attach_auth`, as both servers mount them; the layer outside.
        let routes = attach_events(http::router(), services.clone());
        let routes = crate::journal::attach_journal(routes, services.clone());
        let routes = http::attach_auth(
            routes,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        );
        let journalled = crate::journal::attach(routes, services.events.core_handle());
        let send = |uri: String, method: &'static str, uid: &'static str, body: Option<serde_json::Value>| {
            let journalled = journalled.clone();
            async move {
                let body = body.map(|b| b.to_string()).unwrap_or_default();
                let req = Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("authorization", format!("Bearer {}", token_for(uid)))
                    .header(crate::journal::CLIENT_HEADER, "tab0phone1")
                    .header("content-type", "application/json")
                    .header("content-length", body.len())
                    .body(Body::from(body))
                    .unwrap();
                let response = journalled.oneshot(req).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
                (status, String::from_utf8_lossy(&bytes).into_owned())
            }
        };

        let (_, event) = send(crate::api::EVENTS_PATH.to_owned(), "POST", "alice", Some(new_event("Cup"))).await;
        let id = serde_json::from_str::<serde_json::Value>(&event).unwrap()["id"].as_str().unwrap().to_owned();
        let (status, _) = send(
            format!("{}/{id}/visibility", crate::api::EVENTS_PATH),
            "PUT",
            "alice",
            Some(json!({ "visibility": "public" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        send(format!("{}/{id}", crate::api::EVENTS_PATH), "GET", "alice", None).await;
        let journal = crate::api::EVENT_JOURNAL_PATH.replace("{id}", &id);
        let report = json!({ "client": "tab0phone1", "entries": [
            { "kind": "nav", "t": 1, "path": "/events/cup/stage/start_check" },
            { "kind": "station", "t": 2, "mode": "start", "card": "8001234", "outcome": "early" },
            { "kind": "telemetry", "t": 3 },
        ]});
        let (status, said) = send(journal.clone(), "POST", "alice", Some(report.clone())).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{said}");
        let (status, _) = send(journal.clone(), "POST", "bob", Some(report)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "a public event takes a stranger's journal, like timings");

        let (status, _) = send(journal.clone(), "GET", "bob", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "only a manager reads it back");
        let (status, lines) = send(journal, "GET", "alice", None).await;
        assert_eq!(status, StatusCode::OK);
        let lines: Vec<serde_json::Value> = lines.lines().map(|l| serde_json::from_str(l).unwrap()).collect();

        let write = lines.iter().find(|l| l["kind"] == "request").expect("the write is a line of its own");
        assert_eq!(write["method"], "PUT");
        assert_eq!(write["client"], "tab0phone1");
        assert_eq!(write["uid"], "alice");
        assert_eq!(write["status"], 200);
        assert_eq!(write["body"]["visibility"], "public");
        assert!(write["op_id"].is_null(), "nobody named an operation");
        let reads = lines.iter().find(|l| l["kind"] == "reads");
        assert!(reads.is_none(), "this minute's reads are written once it is over");
        assert!(lines.iter().any(|l| l["kind"] == "station" && l["card"] == "8001234" && l["uid"] == "alice"));
        assert!(lines.iter().any(|l| l["kind"] == "station" && l["uid"] == "bob"));
        assert!(!lines.iter().any(|l| l["kind"] == "telemetry"), "a kind nobody declared is dropped");
        assert!(
            lines.iter().any(|l| l["kind"] == "change" && l["uid"] == "alice"),
            "the change trail is merged in"
        );
        let times: Vec<&str> = lines.iter().map(|l| l["at"].as_str().unwrap()).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "in order: {times:?}");
    }

    // ---- the register of competitors -------------------------------------------------

    async fn import_raw(services: &Arc<Services>, uid: &str, source: &str, xml: &str) -> (StatusCode, serde_json::Value) {
        let res = app(services.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/super-admin/registry/{source}/import"))
                    .header("authorization", format!("Bearer {}", token_for(uid)))
                    .header("content-type", "application/xml")
                    .body(Body::from(xml.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    #[tokio::test]
    async fn the_register_is_imported_by_source_and_paged_for_administrators_only() {
        let (services, _dir) = services();
        let xml = r#"<CompetitorList xmlns="http://www.orienteering.org/datastandard/3.0">
            <Competitor><Person><Id type="HOFPersonId">1</Id><Name><Family>Kiss</Family><Given>Anna</Given></Name></Person>
              <Organisation><Name>Dornyay SE</Name></Organisation><ControlCard punchingSystem="SI">123</ControlCard></Competitor>
            <Competitor><Person><Id type="HOFPersonId">2</Id><Name><Family>Nagy</Family><Given>Béla</Given></Name></Person></Competitor>
        </CompetitorList>"#;

        let (status, _) = import_raw(&services, "someone", "MTFSZ", xml).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "invisible to everybody else");
        let (status, refused) = import_raw(&services, ROOT, "MTFSZ", "<EntryList/>").await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");

        let (status, meta) = import_raw(&services, ROOT, "MTFSZ", xml).await;
        assert_eq!(status, StatusCode::OK, "{meta}");
        assert_eq!(meta["count"], 2);

        let (_, sources) = call(&services, "GET", "/api/super-admin/registry", Some(ROOT), None).await;
        assert_eq!(sources[0]["source"], "MTFSZ");
        let (status, page) = call(
            &services,
            "POST",
            "/api/super-admin/registry/query",
            Some(ROOT),
            Some(json!({ "q": "dornyay" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], 1);
        assert_eq!(page["rows"][0]["name"], "Kiss Anna");
        assert_eq!(page["rows"][0]["si_card"], "123");
        let (status, _) =
            call(&services, "POST", "/api/super-admin/registry/query", Some("someone"), Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn an_entry_form_finds_people_in_the_register_for_its_own_race_only() {
        let (services, _dir) = services();
        let xml = r#"<CompetitorList xmlns="http://www.orienteering.org/datastandard/3.0">
            <Competitor><Person><Id type="HOFPersonId">1</Id><Name><Family>Kiss</Family><Given>Anna</Given></Name>
              <BirthDate>2001-03-04</BirthDate></Person>
              <Organisation><Name>Dornyay SE</Name></Organisation><ControlCard punchingSystem="SI">123</ControlCard></Competitor>
        </CompetitorList>"#;
        assert_eq!(import_raw(&services, ROOT, "MTFSZ", xml).await.0, StatusCode::OK);
        let (_, event) = call(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        let search = |q: &str| {
            crate::api::EVENT_REGISTRY_SEARCH_PATH.replace("{id}", event["id"].as_str().unwrap()) + "?q=" + q
        };

        let (status, hits) = call(&services, "GET", &search("kiss"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK, "{hits}");
        assert_eq!(hits[0]["family"], "Kiss");
        assert_eq!(hits[0]["birth_year"], 2001);
        assert!(hits[0].get("birth_date").is_none(), "a year is all an entry needs");
        let (_, short) = call(&services, "GET", &search("k"), Some("alice"), None).await;
        assert_eq!(short, json!([]), "one letter is the whole federation");
        let (status, _) = call(&services, "GET", &search("kiss"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "nobody on the race");
    }

    // ---- API keys ------------------------------------------------------------------

    /// The whole surface, in the order somebody uses it: nothing, issue one, see it listed,
    /// withdraw it, nothing again.
    #[tokio::test]
    async fn api_keys_are_issued_listed_and_withdrawn() {
        let (services, _dir) = services();
        let path = crate::api::SUPER_ADMIN_API_KEYS_PATH;

        let (status, listed) = call(&services, "GET", path, Some(ROOT), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed.as_array().unwrap().len(), 0);

        let (status, made) = call(
            &services,
            "POST",
            path,
            Some(ROOT),
            Some(json!({ "name": "club website" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let secret = made["secret"].as_str().unwrap().to_owned();
        assert!(secret.starts_with("steel_ak_"), "recognisable on sight: {secret}");
        assert_eq!(made["name"], "club website");
        let id = made["id"].as_str().unwrap().to_owned();

        let (_, listed) = call(&services, "GET", path, Some(ROOT), None).await;
        let rows = listed.as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "club website");
        assert_eq!(rows[0]["created_by"], ROOT);

        let (status, _) = call(
            &services,
            "DELETE",
            &format!("/api/super-admin/api-keys/{id}"),
            Some(ROOT),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, listed) = call(&services, "GET", path, Some(ROOT), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);
    }

    /// **The secret is shown once and the list never carries it**, nor the hash it is kept
    /// as. If this fails, an administrator's browser cache is a set of working credentials
    /// and so is anything that logs a response.
    #[tokio::test]
    async fn the_list_never_carries_a_secret_or_a_hash() {
        let (services, _dir) = services();
        let path = crate::api::SUPER_ADMIN_API_KEYS_PATH;
        let (_, made) = call(
            &services,
            "POST",
            path,
            Some(ROOT),
            Some(json!({ "name": "scoreboard" })),
        )
        .await;
        let secret = made["secret"].as_str().unwrap().to_owned();

        let (_, listed) = call(&services, "GET", path, Some(ROOT), None).await;
        let body = listed.to_string();
        assert!(!body.contains(&secret), "the secret came back in the list: {body}");
        assert!(!body.contains("hash"), "the hash came back in the list: {body}");
        assert!(body.contains("steel_ak_"), "but the prefix does, to tell rows apart");

        // Not even the row it was created from carries the hash.
        assert!(made.get("hash").is_none(), "{made}");
    }

    /// Only administrators, and everybody else gets 404 rather than 403 — the same rule the
    /// rest of this surface follows, so its existence is not advertised.
    ///
    /// Checked on **all three** routes, because a key surface where one verb was left open
    /// is a key surface anybody can use.
    #[tokio::test]
    async fn nobody_but_an_administrator_can_touch_api_keys() {
        let (services, _dir) = services();
        let path = crate::api::SUPER_ADMIN_API_KEYS_PATH;
        let (_, made) = call(
            &services,
            "POST",
            path,
            Some(ROOT),
            Some(json!({ "name": "club website" })),
        )
        .await;
        let id = made["id"].as_str().unwrap().to_owned();
        let one = format!("/api/super-admin/api-keys/{id}");

        for (method, uri, body) in [
            ("GET", path, None),
            ("POST", path, Some(json!({ "name": "mine" }))),
            ("DELETE", one.as_str(), None),
        ] {
            let (status, _) = call(&services, method, uri, Some("mallory"), body.clone()).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri} was not refused");

            // And signed out, which is a different path through the extractor.
            let (status, _) = call(&services, method, uri, None, body).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri} signed out");
        }

        // The key an administrator made is still there: none of that went through.
        let (_, listed) = call(&services, "GET", path, Some(ROOT), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 1);
    }

    /// A key needs a name, and the refusal says so in words an administrator can act on.
    #[tokio::test]
    async fn an_api_key_needs_a_name() {
        let (services, _dir) = services();
        let (status, _) = call(
            &services,
            "POST",
            crate::api::SUPER_ADMIN_API_KEYS_PATH,
            Some(ROOT),
            Some(json!({ "name": "   " })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// Two keys are two keys, and withdrawing one leaves the other working.
    #[tokio::test]
    async fn withdrawing_one_key_leaves_the_others() {
        let (services, _dir) = services();
        let path = crate::api::SUPER_ADMIN_API_KEYS_PATH;
        let mut ids = Vec::new();
        for name in ["first", "second"] {
            let (_, made) =
                call(&services, "POST", path, Some(ROOT), Some(json!({ "name": name }))).await;
            ids.push(made["id"].as_str().unwrap().to_owned());
        }
        assert_ne!(ids[0], ids[1]);

        call(
            &services,
            "DELETE",
            &format!("/api/super-admin/api-keys/{}", ids[0]),
            Some(ROOT),
            None,
        )
        .await;
        let (_, listed) = call(&services, "GET", path, Some(ROOT), None).await;
        let rows = listed.as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "second");
    }
}
