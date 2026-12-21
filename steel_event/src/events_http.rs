//! HTTP routes for events and their membership (behind `http` + `auth`).
//!
//! Every route here requires a verified Firebase token, and every one re-derives the
//! caller's role from the stored event before acting. The role the client was told
//! about is never trusted: it is a hint for rendering, not an input to the decision.
//!
//! Authorization is deliberately expressed as three predicates on [`Role`] rather than
//! per-route ad-hoc checks, so "who may do this" is decided in one place
//! ([`crate::rbac`]) and cannot drift between endpoints.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};

use crate::api::{
    CreateEventRequest, EventMember, EventSummary, EventsAnswer, EventsPage, ListEventsParams,
    PublicEventsAnswer, PublicEventsPage, RemoveOrgGrantRequest, RenameEventRequest,
    SetEventVisibilityRequest, SetMemberRequest, SetOrgGrantRequest, EVENTS_PATH,
};
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::access::{effective_role, Caller, OrgMemberships};
use crate::event::Event;
use crate::services::Services;
use crate::rbac::Role;


/// Adds the event routes to `router`, backed by `store`.
///
/// **Call this _before_ [`attach_auth`](crate::http::attach_auth).** These handlers use
/// the [`AuthUser`] extractor, which reads the verifier from the router's extensions,
/// and `attach_auth` installs that extension as a `layer`. A layer only applies to
/// routes already present when it is added, so routes merged in afterwards would not
/// see the verifier and every request would fail with 500 "auth not configured"
/// instead of authenticating.
pub fn attach_events(router: Router, services: Arc<Services>) -> Router {
    // Built as its own `Router<Arc<EventStore>>` and collapsed back to `Router<()>` by
    // `with_state`, so the store stays private to these routes instead of becoming
    // state the whole application has to carry.
    let events = Router::new()
        .route(EVENTS_PATH, get(list_events).post(create_event))
        // Before `{id}`, and a static segment either way: the directory of published
        // races, which is the one event route somebody with no account can start from.
        .route(crate::api::PUBLIC_EVENTS_PATH, get(list_public_events))
        // Likewise static, and likewise ahead of `{id}`.
        .route(crate::api::FAVOURITE_EVENTS_PATH, get(list_favourites))
        .route(
            &format!("{EVENTS_PATH}/{{id}}"),
            get(get_event).patch(rename_event).delete(delete_event),
        )
        // The published face of one event, for the results page.
        .route(&format!("{EVENTS_PATH}/{{id}}/public"), get(get_public_event))
        // The stored document rather than the summary: what another machine needs to
        // hold this event itself. See `get_event_document`.
        .route(&format!("{EVENTS_PATH}/{{id}}/document"), get(get_event_document))
        .route(
            &format!("{EVENTS_PATH}/{{id}}/invitations"),
            post(invite_to_event),
        )
        .route(
            &format!("{EVENTS_PATH}/{{id}}/invitations/{{email}}"),
            delete(revoke_invitation),
        )
        .route(
            &format!("{EVENTS_PATH}/{{id}}/members/{{uid}}"),
            put(set_member).delete(remove_member),
        )
        .route(
            &format!("{EVENTS_PATH}/{{id}}/org_grants"),
            put(set_org_grant).delete(remove_org_grant),
        )
        .route(&format!("{EVENTS_PATH}/{{id}}/visibility"), put(set_visibility))
        .route(&format!("{EVENTS_PATH}/{{id}}/public_password"), put(set_public_password))
        .route(&format!("{EVENTS_PATH}/{{id}}/demo"), put(set_demo))
        .route(&format!("{EVENTS_PATH}/{{id}}/links"), put(set_links))
        .route(&format!("{EVENTS_PATH}/{{id}}/organisers"), put(set_organisers))
        .route(&format!("{EVENTS_PATH}/{{id}}/settings"), put(save_settings))
        .route(&format!("{EVENTS_PATH}/{{id}}/print-template"), put(set_print_template).delete(clear_print_template))
        .route(&format!("{EVENTS_PATH}/{{id}}/demo-cards"), put(set_demo_cards))
        .route(&format!("{EVENTS_PATH}/{{id}}/settings/check"), post(check_settings))
        .route(crate::api::PRESETS_PATH, get(list_presets).post(save_org_preset))
        .route(crate::api::PRESET_PATH, delete(delete_org_preset))
        .route(crate::api::PUBLIC_PRESETS_PATH, get(list_public_presets))
        .route(crate::api::EVENT_REGISTRY_SEARCH_PATH, get(search_registry))
        .route(crate::api::EVENT_REGISTRY_MATCH_PATH, post(match_registry))
        .route(
            &format!("{EVENTS_PATH}/{{id}}/{}", crate::api::FAVOURITE_SUFFIX),
            put(set_favourite),
        )
        .route(
            &format!("{EVENTS_PATH}/{{id}}/readouts_into"),
            put(set_readout_routing),
        )
        .with_state(services.clone());

    // The bin, static ahead of `{id}` as the lists above are.
    router.merge(events).merge(crate::bin::routes(services))
}

#[derive(Debug, serde::Deserialize)]
struct RegistrySearch {
    q: Option<String>,
    limit: Option<usize>,
}

/// `GET {EVENT_REGISTRY_SEARCH_PATH}?q=` — people in the competitor register, for an entry
/// form. Anybody who may enter or correct a runner (timekeeper and up), because the register
/// carries years of birth for a whole federation and the results page is not a way to read
/// it. Two characters at least. On a machine, whatever register it holds — usually none.
async fn search_registry(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Query(query): Query<RegistrySearch>,
) -> ApiResult<Json<Vec<crate::registry::RegistryHit>>> {
    let (event, role) = authorize(&services, &id, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    let sources = crate::format_host::registers_of(&event);
    let q = query.q.unwrap_or_default();
    if q.trim().chars().count() < 2 {
        return Ok(Json(Vec::new()));
    }
    let limit = query.limit.unwrap_or(crate::registry::SEARCH_LIMIT).clamp(1, crate::registry::SEARCH_LIMIT);
    Ok(Json(crate::registry::search_in(services.events.core_handle_ref(), Some(&sources), &q, limit).await?))
}

#[derive(Debug, serde::Deserialize)]
struct RegistryMatch {
    people: Vec<crate::registry::MatchQuery>,
}

/// `POST {EVENT_REGISTRY_MATCH_PATH}` — the register's one person for each entry asked about,
/// where there is exactly one, keyed as asked. Who may ask is who may search.
async fn match_registry(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<RegistryMatch>,
) -> ApiResult<Json<std::collections::HashMap<String, crate::registry::RegistryHit>>> {
    let (event, role) = authorize(&services, &id, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    let sources = crate::format_host::registers_of(&event);
    if body.people.len() > crate::registry::MATCH_LIMIT {
        return Err(ApiError::BadRequest(format!(
            "at most {} entries at a time",
            crate::registry::MATCH_LIMIT
        )));
    }
    Ok(Json(crate::registry::match_people_in(services.events.core_handle_ref(), Some(&sources), &body.people).await?))
}

/// Loads an event and the caller's *effective* role, or fails if they have none.
///
/// The single choke point for "can this caller see this event at all". It resolves
/// through [`crate::access`] rather than reading `event.members`, so access granted via
/// an organisation is honoured on every route instead of only where someone remembered
/// to check for it.
/// Turns a pending invitation into membership, if this caller holds one for this event.
///
/// Called wherever an event has just been loaded and a role is about to be worked out, so
/// it costs nothing when there is nothing to claim: the document is already in hand and the
/// check is a map lookup. Only a match writes.
///
/// This is what makes an invitation work for somebody who had no account when it was
/// issued. They sign up, open the link an organiser sent them, and the role is there —
/// no acceptance screen, because being handed a job on a race is not a commitment anybody
/// needs to consent to, and the alternative is a helper standing at a finish tent unable to
/// find the button that lets them in.
pub(crate) async fn claim_invitation(
    services: &Services,
    event: Event,
    claims: &crate::auth::FirebaseClaims,
) -> Event {
    match services
        .events
        .claim_invitation(
            &event,
            &claims.sub,
            claims.email.as_deref(),
            claims.email_verified == Some(true),
        )
        .await
    {
        Ok(Some(claimed)) => {
            tracing::info!(event = %event.id, uid = %claims.sub, "an invitation was claimed");
            claimed
        }
        Ok(None) => event,
        // Not fatal: the caller keeps whatever role they already had, and the invitation
        // stays pending for the next request. Refusing to answer because a write failed
        // would turn "the invitation could not be recorded" into "the race is gone".
        Err(e) => {
            tracing::warn!(event = %event.id, "could not claim an invitation: {e:#}");
            event
        }
    }
}

pub(crate) async fn authorize(
    services: &Services,
    id: &str,
    claims: &crate::auth::FirebaseClaims,
) -> ApiResult<(Event, Role)> {
    let (event, role, holder) = authorize_inner(services, id, claims).await?;
    // Somebody holding a role keeps a race out of the archive by organising it, and brings it
    // back by asking for what only the archive holds (`archive::admit`).
    if holder && crate::archive::organising() {
        crate::archive::used(services, &event.id);
    }
    let event = crate::archive::admit(services, event, holder.then_some(claims.sub.as_str())).await?;
    Ok((event, role))
}

/// [`authorize`], leaving an archived race where it is — for the acts that do not need its data:
/// deleting it into the bin, archiving it.
pub(crate) async fn authorize_as_it_is(
    services: &Services,
    id: &str,
    claims: &crate::auth::FirebaseClaims,
) -> ApiResult<(Event, Role)> {
    let (event, role, _) = authorize_inner(services, id, claims).await?;
    Ok((event, role))
}

/// The event, the caller's role, and whether they *hold* one — as a member, through an
/// organisation, as an administrator — rather than reading a public race as any signed-in
/// visitor does.
async fn authorize_inner(
    services: &Services,
    id: &str,
    claims: &crate::auth::FirebaseClaims,
) -> ApiResult<(Event, Role, bool)> {
    let caller = Caller::new(claims, &services.super_admins);
    let event = services.events.get(id).await?.ok_or(ApiError::NotFound)?;
    // Before the role is decided, so an invited person's first request is the one that
    // lets them in rather than the one that tells them the race is not theirs.
    let event = claim_invitation(services, event, claims).await;
    let memberships = OrgMemberships::for_event(&services.orgs, caller.uid, &event).await?;
    let role = effective_role(&event, caller, &memberships).ok_or(ApiError::Forbidden)?;
    let holder = holds_a_role(&event, caller, &memberships);
    Ok((event, role, holder))
}

/// Whether `caller` holds a role on `event` of their own, not merely the reading a public race
/// gives every signed-in visitor.
fn holds_a_role(event: &Event, caller: Caller<'_>, memberships: &OrgMemberships) -> bool {
    crate::access::role_from_parts(
        &event.id,
        &event.members,
        &event.org_grants,
        crate::org::Visibility::Private,
        caller,
        memberships,
    )
    .is_some()
}

/// The role somebody holds on this copy of an event, from their uid alone — for a change
/// that waited and is asked again whether its submitter may still make it. An administrator
/// by email is recognised through the stored profile, as the user list does.
pub(crate) async fn role_of_uid(services: &Services, event: &Event, uid: &str) -> ApiResult<Option<Role>> {
    let profile = services.users.get(uid).await?;
    let super_admin = services.super_admins.covers(
        uid,
        profile.as_ref().and_then(|p| p.email.as_deref()),
        profile.as_ref().is_some_and(|p| p.email_verified),
    );
    let memberships = OrgMemberships::for_event(&services.orgs, uid, event).await?;
    Ok(effective_role(event, Caller { super_admin, ..Caller::user(uid) }, &memberships))
}

/// [`authorize`], for a route the public may also reach.
///
/// `claims` is `None` when nobody is signed in, and the answer is then [`Access::Public`]
/// on a published event and a **404** on anything else. 404 rather than 403 for that
/// case, and only that case: a 403 tells an anonymous caller the event exists, which is
/// how somebody walks the id space of a server and learns what races are being run on it.
/// A signed-in caller with no role keeps the 403 they have always had — they are already
/// known to the server, and telling them the difference between "not yours" and "not
/// there" is what lets them ask an organiser for access to the right thing.
pub(crate) async fn authorize_public(
    services: &Services,
    id: &str,
    claims: Option<&crate::auth::FirebaseClaims>,
) -> ApiResult<(Event, crate::access::Access)> {
    let event = services.events.get(id).await?.ok_or(ApiError::NotFound)?;
    let caller = claims.map(|c| Caller::new(c, &services.super_admins));
    let memberships = match caller {
        Some(caller) => OrgMemberships::for_event(&services.orgs, caller.uid, &event).await?,
        // Nobody signed in belongs to no organisation, and asking the store for the
        // memberships of nobody is a read that can only return nothing.
        None => OrgMemberships::from_pairs([]),
    };
    let access = crate::access::effective_role_or_public(&event, caller, &memberships).ok_or_else(|| {
        if crate::event_password::locked(&event) {
            ApiError::PasswordRequired { wrong: crate::event_password::presented().is_some() }
        } else if claims.is_some() {
            ApiError::Forbidden
        } else {
            ApiError::NotFound
        }
    })?;
    let holder = match (access, caller, claims) {
        (crate::access::Access::Role(_), Some(caller), Some(claims)) if holds_a_role(&event, caller, &memberships) => {
            if crate::archive::organising() {
                crate::archive::used(services, &event.id);
            }
            Some(claims.sub.as_str())
        }
        _ => None,
    };
    let event = crate::archive::admit(services, event, holder).await?;
    Ok((event, access))
}

pub(crate) fn summarise(event: Event, role: Role) -> EventSummary {
    let passwords = event.passwords();
    let organisers = event.organiser_ids();
    let date = crate::api::event_date(&event);
    let registers = crate::format_host::registers_of(&event);
    EventSummary {
        date,
        id: event.id,
        name: event.name,
        slug: event.slug,
        role,
        members: event
            .members
            .into_iter()
            .map(|(uid, role)| EventMember { uid, role })
            .collect(),
        // Only for somebody who could act on them. A pending invitation names an address
        // that has nothing to do with a viewer or a timekeeper, and a list of people's
        // email addresses is not something to hand to everybody with a role on the race.
        invitations: if role.can_administer() {
            event.invitations.into_values().collect()
        } else {
            Vec::new()
        },
        organisers,
        org_grants: event.org_grants,
        visibility: event.visibility,
        password_protected: !passwords.is_empty(),
        as_super_admin: false,
        slip_password: passwords.first().cloned(),
        public_passwords: if role.can_administer() { passwords } else { Vec::new() },
        demo: event.demo,
        archived: event.archived.clone(),
        local_only: event.local_only,
        active_stage: event.active_stage.clone(),
        accepting_readouts: event.accepting_readouts,
        created_at: event.created_at.clone(),
        // Filled in by the list route, which reads every activity record in one scan. A
        // single event fetched on its own leaves it empty rather than paying for a lookup
        // nothing on that page uses.
        touched_at: String::new(),
        schema: event.schema,
        links: event.links,
        days: event.days,
        created_version: event.created_version,
        migrated_version: event.migrated_version,
        migrations: event.migrations,
        migration_blocked: Vec::new(),
        registers,
        // By the id it has now: an event keeps the one it was made with.
        preset: event.preset.map(|p| crate::event::PresetRef { id: crate::presets::canonical(&p.id).to_owned(), name: p.name }),
        print_template: event.print_template,
        demo_cards: event.demo_cards,
    }
}

/// `PUT /api/events/{id}/readouts_into` — where card reads land, and whether they land.
///
/// A race-day decision rather than a setting: "we are on the final now" is said once at
/// the desk, and every card read afterwards is stamped with it. Manager and above, the
/// same people who may correct a result — and tracked, because when the finish switched
/// rounds is exactly the sort of thing somebody reconstructs afterwards.
#[cfg(feature = "auth")]
async fn set_readout_routing(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path(id): Path<String>,
    Json(body): Json<crate::api::SetReadoutRoutingRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (event, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    crate::master_http::require_writable(&services, &event).await?;

    let actor = Actor::from_claims(&claims).during(operation);
    let event = services
        .events
        .set_readout_routing(&id, body.active_stage, body.accepting_readouts, &actor)
        .await?;
    Ok(Json(summarise(event, role)))
}

/// `PUT /api/events/{id}/visibility` — make an event public or private. Owners only.
///
/// Public means any signed-in user can *read* it, and that the race has a public face
/// anybody can open with no account at all — its results and start lists, as far as its
/// format publishes them. It never grants write access, and it cannot demote anyone who
/// already holds a role. Making an event private again closes both at once: the same
/// results URL 404s to the public from the next request.
async fn set_visibility(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<SetEventVisibilityRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (event, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    // A demo event may be published, and used not to be. The reason it could not is still
    // true — its entries are invented people, and a directory listing a race that never
    // happened is one somebody might turn up to — so the protection moved rather than
    // vanished: `PublicEvent` carries `demo`, every public listing marks it, and the
    // confirmation says what publishing one means. That leaves the judgement with the
    // organiser, who may well be demonstrating the software to a club on purpose.
    //
    // An event that never leaves this machine cannot be listed in a directory the cloud
    // serves. Refused here rather than silently accepted, because "published" that
    // published nothing is worse than a refusal somebody can read.
    if event.local_only && body.visibility == crate::org::Visibility::Public {
        return Err(ApiError::BadRequest(
            "an event kept on this machine cannot be published: the cloud does not have it"
                .into(),
        ));
    }
    let event = services
        .events
        .set_visibility(&id, body.visibility, &Actor::from_claims(&claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// `PUT /api/events/{id}/public_password` — put a public event's results behind a password,
/// change it, or (null) take it away. Owners only, like the visibility it qualifies.
async fn set_public_password(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::SetEventPasswordRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    // Trimmed, blanks dropped, each once, in the order given.
    let mut passwords: Vec<String> = Vec::new();
    for password in body.passwords.unwrap_or_else(|| body.password.into_iter().collect()) {
        let password = password.trim().to_owned();
        if !password.is_empty() && !passwords.contains(&password) {
            passwords.push(password);
        }
    }
    if passwords.iter().any(|p| p.chars().count() > 100) {
        return Err(ApiError::BadRequest("a password is at most 100 characters".into()));
    }
    if passwords.len() > 50 {
        return Err(ApiError::BadRequest("at most 50 passwords".into()));
    }
    let event = services
        .events
        .set_public_passwords(&id, passwords, &Actor::from_claims(&claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// `PUT /api/events/{id}/demo` — make an event a demo, or a demo a real race. Owners only.
///
/// Either way is a real change, which is why it is the owner's and confirmed in the
/// interface: into a demo hands the invented-data tools to everybody with a role and lets the
/// race be deleted from the events list; out of one makes whatever was invented in it part of a
/// real race's results. **Refused while a machine is running the race** — mid-race is exactly
/// when neither should happen by a slip.
async fn set_demo(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::SetEventDemoRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (event, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    if let Some(lease) = services.master.live(&event.slug).await? {
        return Err(ApiError::BadRequest(format!(
            "{} is running this race; switch it once the race is handed back to the cloud",
            lease.instance_name
        )));
    }
    let event = services
        .events
        .set_demo(&id, body.demo, &Actor::from_claims(&claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// `PUT /api/events/{id}/org_grants` — grant an event role to an organisation role.
///
/// Owner-only, like direct membership: this hands access to a whole group at once, so
/// it is at least as consequential as adding one person.
async fn set_org_grant(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<SetOrgGrantRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    // You may only lend out access you actually have: granting from an organisation
    // you are not in would let anyone attach any group to their event.
    let org = services
        .orgs
        .get(&body.org_id)
        .await?
        .ok_or_else(|| ApiError::BadRequest("no such organisation".into()))?;
    if org.role_of(&claims.sub).is_none() {
        return Err(ApiError::BadRequest(
            "you must belong to an organisation to grant from it".into(),
        ));
    }

    let event = services
        .events
        .set_org_grant(
            &id,
            &body.org_id,
            body.min_org_role,
            body.event_role,
            &Actor::from_claims(&claims),
        )
        .await?;
    Ok(Json(summarise(event, role)))
}

/// `DELETE /api/events/{id}/org_grants` — withdraw a grant. Owner-only.
async fn remove_org_grant(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<RemoveOrgGrantRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let event = services
        .events
        .remove_org_grant(&id, &body.org_id, &Actor::from_claims(&claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// Builds the events index if this deployment has never had one — on the first listing,
/// whichever list asks first (the events list, the administrators' list).
pub(crate) async fn ensure_event_index(services: &Arc<Services>) {
    let core = services.events.core_handle_ref();
    // A deployment that has never listed since this shipped has no index. It builds one
    // here, out of the documents, and says so once — the same self-migrating arrangement
    // `steel_db` uses for its own keyspace index, and for the same reason: a migration
    // step to run is a migration step somebody's deployment will not have run.
    if !crate::event_index::is_built(core).await.unwrap_or(false) {
        tracing::info!("building the events index for the first time");
        // **Detached, so giving up on the request does not throw the work away.**
        //
        // A dropped future is cancelled at its next await point, and this one is a loop of
        // awaits. So a browser that closed the tab — or a reload, or a proxy timeout —
        // half-way through left the entries written and the *sentinel* unwritten, which is
        // the one thing that says the scan finished. Nothing afterwards knew a build had
        // ever been attempted, so the next listing started again, and the next: a
        // deployment can sit indefinitely with no index while every request pays for one.
        //
        // Observed exactly that way here — thirty minutes and one abandoned request, with
        // the sentinel still absent. Spawning gives the build a life of its own: the task
        // runs to the end and marks it built whatever the caller does, and awaiting the
        // handle means a caller that *does* wait still gets a complete index to read.
        let building = tokio::spawn({
            let services = Arc::clone(&services);
            async move {
                let all = services.events.list().await?;
                crate::event_index::rebuild(services.events.core_handle_ref(), &all).await
            }
        });
        match building.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!("could not build the events index: {e:#}"),
            Err(e) => tracing::warn!("the events index build did not finish: {e}"),
        }
    }
}

/// `GET /api/events` — one page of the events the caller may see, with their role.
///
/// Narrowed, ordered and paged **here**, off [`crate::event_index`], rather than by
/// sending every event the deployment holds and letting the interface slice twenty rows
/// out of it. The module note on the index explains why it is one index and not one per
/// user; the short version is that a public event is visible to everybody, so "which
/// events may this uid see" is very nearly "all of them".
///
/// What that costs the answer: a page is a page, so the caller is also told the `total`,
/// which is the only way it can say "showing 1–20 of 137" or offer a page four.
///
/// **A client that predates paging is answered in the shape it expects** — a bare array,
/// every event it may see. The two ends of this API are not deployed together, so a machine
/// in a field can be a release behind the cloud it is talking to; see [`EventsAnswer`].
async fn list_events(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    axum::extract::Query(params): axum::extract::Query<ListEventsParams>,
) -> ApiResult<Json<EventsAnswer>> {
    let core = services.events.core_handle_ref();
    ensure_event_index(&services).await;

    // Anything this person was invited to becomes theirs here, which is the other half of
    // the deep-link case `authorize` covers: somebody who was invited before they had an
    // account signs in, opens the list, and the race is on it. Asked of the index, so the
    // usual answer — nobody has invited this person to anything — reads no documents.
    //
    // A verified address only. Firebase does not check one for an email-and-password
    // sign-up, and an unverified claim would hand a race to whoever typed an organiser's
    // address.
    let addresses: Vec<String> = match (claims.email_verified, claims.email.as_deref()) {
        (Some(true), Some(email)) => vec![crate::org::normalise_email(email)],
        _ => Vec::new(),
    };
    for id in crate::event_index::invited_to(core, &addresses).await.unwrap_or_default() {
        if let Some(event) = services.events.get(&id).await? {
            claim_invitation(&services, event, &claims).await;
        }
    }

    // Every event, not just those with a direct grant: an org grant can make an event
    // visible to someone who is not in its members map at all.
    let caller = Caller::new(&claims, &services.super_admins);
    let memberships = OrgMemberships::load(&services.orgs, caller.uid).await?;
    // Starred races are not lifted to the top for now: the list has no star, and a race
    // rising for a reason the reader can no longer see or undo is a list in the wrong
    // order. The stars themselves are still stored (`favourites.rs`), and passing
    // `crate::favourites::of(core, caller.uid)` here brings the behaviour back.
    let favourites = std::collections::HashSet::new();

    // A client from before paging asked for everything, so it is given everything — one
    // page as wide as the list. The narrowing below is all absent by construction, so this
    // is the old answer exactly, at the old cost.
    let asked_for_a_page = params.asks_for_a_page();
    let involved = params.involved == Some(true);
    let mut query = params.into_query(favourites);
    query.q_orgs = orgs_named(&services, &query.q, Some(caller.uid)).await?;
    if !asked_for_a_page {
        query.limit = usize::MAX;
    }
    // A testers' race is listed as a private one would be: for who has a part in it, and for
    // the testers (`crate::testers`).
    let testers = crate::testers::Testers::load(&services.orgs).await?;
    let page = crate::event_index::page(core, &query, |entry| {
        // **Theirs**, where that is what was asked: a role of their own, one through an
        // organisation they are in, or a race such an organisation organises. Not "may
        // see" — an administrator may see everything and a signed-in person every public
        // race, and neither is what "my races" means.
        if involved
            && !(entry.members.contains_key(caller.uid)
                || entry.org_grants.iter().any(|grant| memberships.role_in(&grant.org_id).is_some())
                || entry.organisers.iter().any(|org| memberships.role_in(org).is_some()))
        {
            return None;
        }
        let unlisted = testers.hides_parts(&entry.members, &entry.org_grants, &entry.organisers, Some(caller.uid));
        crate::access::role_from_parts(
            &entry.id,
            &entry.members,
            &entry.org_grants,
            if unlisted { crate::org::Visibility::Private } else { entry.visibility },
            caller,
            &memberships,
        )
    })
    .await?;

    // Only now are documents opened, and only the ones being returned. The summary carries
    // the membership roll and the format's config, neither of which the index holds and
    // neither of which is worth keeping a second copy of for every race ever run.
    let ids: Vec<&str> = page.entries.iter().map(|(entry, _)| entry.id.as_str()).collect();
    let documents: Vec<Option<Event>> =
        core.mget(crate::event::EVENTS_NAMESPACE, &ids, "$").await?;

    let mut items = Vec::with_capacity(page.entries.len());
    for ((entry, role), document) in page.entries.into_iter().zip(documents) {
        // An entry whose document has gone is a race deleted between the two reads. Left
        // out rather than half-rendered; the index catches up on the next write.
        let Some(event) = document else { continue };
        let mut summary = summarise(event, role);
        summary.touched_at = entry.touched_at;
        items.push(summary);
    }
    Ok(Json(if asked_for_a_page {
        EventsAnswer::Page(EventsPage { items, total: page.total })
    } else {
        EventsAnswer::Everything(items)
    }))
}

/// `GET /api/events/favourites` — the ids this account has starred.
///
/// Ids rather than events, deliberately. The star is already applied by the list route,
/// which lifts these to the top of whatever page it returns; this exists so the interface
/// can draw a filled star on a row without a second copy of the list.
async fn list_favourites(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<Vec<String>>> {
    let held = crate::favourites::of(services.events.core_handle_ref(), &claims.sub).await?;
    let mut ids: Vec<String> = held.into_iter().collect();
    ids.sort();
    Ok(Json(ids))
}

/// `PUT /api/events/{id}/favourite` — star or unstar a race.
///
/// **No role check, on purpose.** A star is a bookmark on the caller's own account: it
/// grants nothing, reveals nothing about an event they cannot already see, and the listing
/// still decides visibility per event the ordinary way. Requiring a role would only mean
/// that losing access to a race left an un-unstarrable row behind.
async fn set_favourite(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::SetFavouriteRequest>,
) -> ApiResult<Json<Vec<String>>> {
    let held =
        crate::favourites::set(services.events.core_handle_ref(), &claims.sub, &id, body.starred)
            .await
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let mut ids: Vec<String> = held.into_iter().collect();
    ids.sort();
    Ok(Json(ids))
}

/// `POST /api/events` — any signed-in user may create one, and owns what they create.
///
/// An event must name the format it runs. Everything an event *is* — its collections,
/// its rules, its screens — comes from a plugin schema, so creating one without a schema
/// would produce an event nothing can operate on. The schema is resolved and its config
/// validated here, before anything is stored, so a rejected config never leaves a
/// half-configured event behind.
async fn create_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(body): Json<CreateEventRequest>,
) -> ApiResult<(StatusCode, Json<EventSummary>)> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("event name must not be empty".into()));
    }
    crate::rate_limit::RACES_MADE.spend(&claims.sub)?;

    // A preset fills in the settings the form did not answer; the form's own answers win.
    // Every event has one: the empty preset where nobody chose.
    let preset = match body.schema {
        Some(_) => {
            let id = body.preset_id.as_deref().filter(|p| !p.is_empty()).map_or(crate::presets::EMPTY, crate::presets::canonical);
            Some(
                crate::presets::list_for(services.events.core_handle_ref(), &services.orgs, &claims.sub)
                    .await?
                    .into_iter()
                    .find(|p| p.id == id)
                    .ok_or_else(|| ApiError::BadRequest(format!("no preset {id:?}")))?,
            )
        }
        None => None,
    };
    let mut selection = body.schema;
    if let (Some(preset), Some(selection)) = (&preset, selection.as_mut()) {
        if !crate::presets::fits(preset, &selection.plugin_id, &selection.schema_id) {
            return Err(ApiError::BadRequest(format!("the preset {:?} is for another format", preset.name)));
        }
        let mut config = preset.config.clone();
        if let Some(given) = selection.config.as_object() {
            config.extend(given.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        // And the rulebook it is run by, what neither answered: the page sends every answer, a script
        // only the template's name.
        if let Some(sets) = steel_formats::format(&selection.plugin_id).and_then(|f| f.schema(&selection.schema_id)?.rule_sets.clone())
            && let Some(rules) = config.get(&sets.key).and_then(|r| r.as_str()).and_then(|r| sets.sets.get(r))
        {
            for (key, value) in rules {
                config.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
        selection.config = serde_json::Value::Object(config);
    }
    let mut binding = match selection {
        Some(selection) => Some(resolve_schema(&services, &selection).await?),
        // Refused only when this deployment actually offers a format to choose. A server
        // with no schema-bearing plugin — the local single-event app, or a bare test
        // server — would otherwise be unable to create an event at all, which is a worse
        // failure than an unbound one. Anywhere plugins are installed, the choice is
        // mandatory.
        None if offers_a_schema() => {
            return Err(ApiError::BadRequest(
                "an event must be created with an event schema".into(),
            ));
        }
        None => None,
    };

    // Refused in the cloud rather than quietly stored: an event marked to stay on one
    // machine, created on the machine that is not one, is an event every venue's sync loop
    // will step over and nobody will ever reach.
    if body.local_only && services.cloud {
        return Err(ApiError::BadRequest(
            "an event kept on one machine has to be created on that machine, in the app".into(),
        ));
    }

    // Every answer seeds the starting documents; the creation-only ones are not kept.
    let answers = binding.as_ref().and_then(|b| b.config.as_object().cloned()).unwrap_or_default();
    if let Some(binding) = binding.as_mut() {
        strip_creation_only(binding);
    }

    let actor = Actor::from_claims(&claims);
    let mut event = services
        .events
        .create_owned_by_with_schema_demo_local(
            name,
            &claims.sub,
            binding,
            body.demo,
            body.local_only,
            preset.as_ref().map(|p| crate::event::PresetRef { id: p.id.clone(), name: p.name.clone() }),
            // The preset's slip, copied: from here on it is this competition's own.
            preset.as_ref().and_then(|p| p.print_template.clone()),
            &actor,
        )
        .await?;

    // The clubs it is organised by: those named, else the one its creator acts as
    // (`docs/ACTING_AS.md`) — a race made while acting as a club is that club's race. Each
    // the creator belongs to is seated; a co-organiser they are not in is named only.
    let mut named: Vec<String> = body.organisation_ids.clone();
    if let Some(one) = body.organisation_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        named.insert(0, one.to_owned());
    }
    if named.is_empty()
        && let Some(club) = claims.acting.as_ref().and_then(|a| a.club())
    {
        named.push(club.to_owned());
    }
    let organisers = match organisers_named(&services, &claims, &named).await {
        Ok(organisers) => organisers,
        // The race exists by now; a name that cannot be used is left off rather than the
        // creation failing after the fact.
        Err(e) => {
            tracing::warn!(event = %event.id, "organisers not named: {e:?}");
            Vec::new()
        }
    };
    for org_id in &organisers {
        if let Some(granted) = seat_the_organising_club(&services, &event, org_id, &claims, &actor).await {
            event = granted;
        }
    }
    if !organisers.is_empty() {
        event = services.events.set_organisers(&event.id, organisers, &actor).await?;
    }

    let planned = match body.stages.is_empty() {
        false => body.stages,
        true => preset_rounds(preset.as_ref(), &answers),
    };
    let championship = preset.as_ref().and_then(|p| p.championship.as_deref());
    let championship = championship.map(|which| (which, body.side_categories.unwrap_or(true)));
    seed_starting_documents(&services, &event, &answers, planned, championship, &actor).await;
    // The starting rounds have set the event's days.
    if let Some(seeded) = services.events.get(&event.id).await? {
        event = seeded;
    }

    // Forced rather than coalesced: a brand-new event has to lead the list this instant,
    // and nothing else has touched it to hide behind.
    if let Err(e) =
        crate::activity::force_touch(services.events.core_handle_ref(), &event.id).await
    {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    Ok((StatusCode::CREATED, Json(summarise(event, Role::Owner))))
}

/// The preset's rounds on the days they fall, counted from the event's first.
fn preset_rounds(
    preset: Option<&crate::presets::Preset>,
    answers: &serde_json::Map<String, serde_json::Value>,
) -> Vec<serde_json::Map<String, serde_json::Value>> {
    let first = answers
        .get("start_date")
        .and_then(|d| d.as_str())
        .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let (Some(stages), Some(first)) = (preset.and_then(|p| p.stages.as_ref()), first) else { return Vec::new() };
    stages
        .iter()
        .map(|stage| {
            let mut doc = stage.settings.clone();
            doc.insert("name".into(), serde_json::json!(stage.name));
            doc.insert("date".into(), serde_json::json!((first + chrono::Duration::days(stage.day)).to_string()));
            if !stage.zero_time.is_empty() {
                doc.insert("zero_time".into(), serde_json::json!(stage.zero_time));
            }
            doc
        })
        .collect()
}

/// Writes what the event's format says a new event starts with (`Format::starting_documents`).
///
/// Swallowed like the club grant: the event exists either way, and the creator can add a
/// stage by hand.
async fn seed_starting_documents(
    services: &Services,
    event: &Event,
    answers: &serde_json::Map<String, serde_json::Value>,
    rounds: Vec<serde_json::Map<String, serde_json::Value>>,
    championship: Option<(&str, bool)>,
    actor: &Actor,
) {
    let Some(binding) = event.schema.as_ref() else { return };
    let Some(format) = crate::format_host::native(&binding.plugin_id) else { return };
    let mut documents = format.starting_documents(answers);
    if let (Some(collection), false) = (format.rounds_collection(), rounds.is_empty()) {
        documents.retain(|(into, _)| *into != collection);
        documents.extend(rounds.into_iter().map(|round| (collection, serde_json::Value::Object(round))));
    }
    let write = async |collection: &'static str, doc: serde_json::Value| {
        let id = doc.get("id").and_then(|id| id.as_str()).map(str::to_owned);
        match crate::plugin_http::write_doc(services, event, &binding.plugin_id, collection, id, doc, None, actor).await {
            Ok(written) => Some(written.doc),
            Err(e) => {
                tracing::warn!(event = %event.id, collection, "a starting document was not written: {e:?}");
                None
            }
        }
    };
    let mut written_rounds = Vec::new();
    for (collection, doc) in documents {
        let written = write(collection, doc).await;
        if Some(collection) == format.rounds_collection() {
            written_rounds.extend(written);
        }
    }
    // After the rounds, which some of them name.
    for (collection, doc) in championship.map(|(which, side)| format.championship_documents(which, &written_rounds, side)).unwrap_or_default() {
        write(collection, doc).await;
    }
}

/// Drops the answers the schema asks only at creation (`ConfigField::creation_only`).
fn strip_creation_only(binding: &mut crate::event::EventSchemaBinding) {
    let Some(format) = crate::format_host::native(&binding.plugin_id) else { return };
    let Some(schema) = format.schema(&binding.schema_id) else { return };
    if let Some(config) = binding.config.as_object_mut() {
        for field in schema.config.iter().filter(|f| f.creation_only) {
            config.remove(&field.key);
        }
    }
}

/// Seats the organising club on a new event: **every member, as owner**.
///
/// # Deliberately blunt, and deliberately temporary
///
/// This used to ask the event's format what to grant, and cap the answer at manager on the
/// grounds that ownership — deleting the event, rewriting its membership — should not come
/// from a JSON file in a bundle. That cap is gone, and the format is no longer asked at all:
/// a club that puts on a race wants the people in it to be able to run the race, and being
/// told "ask whoever pressed New event to add you" on the morning is the failure that
/// matters more than the one the cap prevented.
///
/// It is the **host's** rule now rather than a manifest's, which is the part that makes it
/// defensible: one policy, visible here, applied to every format the same way.
///
/// It is also a placeholder for a real mapping of organisation roles to event roles — a
/// club's ordinary member probably should not be able to delete the race — and is written
/// to be replaced. What should survive the replacement is the guard below.
///
/// # The one thing that must not be relaxed
///
/// **The creator must belong to the organisation they named.** Without it, creating an event
/// is a way to hand ownership of it to any club in the system, chosen by id, by anybody with
/// an account.
///
/// Failure is logged and swallowed rather than propagated: the event exists and is usable,
/// and losing it because a convenience grant did not apply would be the worse outcome. The
/// creator is already its owner and can add the club by hand.
async fn seat_the_organising_club(
    services: &Services,
    event: &crate::event::Event,
    org_id: &str,
    claims: &crate::auth::FirebaseClaims,
    actor: &Actor,
) -> Option<crate::event::Event> {
    match services.orgs.get(org_id).await {
        Ok(Some(org)) if org.role_of(&claims.sub).is_some() => {}
        Ok(_) => {
            tracing::warn!(
                event = %event.id,
                org = %org_id,
                "the organising club was not seated: the creator does not belong to it"
            );
            return None;
        }
        Err(e) => {
            tracing::warn!(event = %event.id, org = %org_id, "the club was not seated: {e:#}");
            return None;
        }
    }

    // Every member, not "staff and above": a club that has bothered to name itself as the
    // organiser is saying its people are running this race.
    match services
        .events
        .set_org_grant(&event.id, org_id, crate::org::OrgRole::Member, Role::Owner, actor)
        .await
    {
        Ok(updated) => {
            tracing::info!(
                event = %event.id, org = %org_id,
                "organising club seated: every member is an owner of this event"
            );
            Some(updated)
        }
        Err(e) => {
            tracing::warn!(event = %event.id, org = %org_id, "the club was not seated: {e:#}");
            None
        }
    }
}

/// Whether this build carries any format that can start an event.
///
/// Always true in practice — the formats are compiled in — but the check stays because the
/// answer it guards is a sentence worth keeping honest: an event cannot exist without a
/// schema, and a build with none should say so rather than fail at creation.
fn offers_a_schema() -> bool {
    crate::format_host::all().iter().any(|f| f.is_format())
}

/// Turns a client's schema choice into a stored binding, or explains why it cannot.
async fn resolve_schema(
    _services: &Services,
    selection: &crate::api::EventSchemaSelection,
) -> ApiResult<crate::event::EventSchemaBinding> {
    let format = crate::format_host::native(&selection.plugin_id).ok_or_else(|| {
        ApiError::BadRequest(format!(
            "this build has no {:?} format",
            selection.plugin_id
        ))
    })?;

    let schema = format.schema(&selection.schema_id).ok_or_else(|| {
        ApiError::BadRequest(format!(
            "the {:?} format offers no event schema {:?}",
            selection.plugin_id, selection.schema_id
        ))
    })?;

    let config = schema
        .coerce_config(&selection.config)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    Ok(crate::event::EventSchemaBinding::new(
        format.id(),
        &schema.id,
        serde_json::Value::Object(config),
    ))
}

/// `GET /api/events/{id}` — any role can read.
async fn get_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<GetEventQuery>,
) -> ApiResult<Json<EventSummary>> {
    let (event, role) = authorize(&services, &id, &claims).await?;

    // Opening one counts as using it. Somebody who looks at a race, changes nothing and
    // comes back tomorrow should still find it at the top — a list that only notices
    // writes puts the event they read yesterday below one they typed a name into a month
    // ago. Always recorded, unlike a data write; see `activity::opened`.
    //
    // **Not on a refresh.** The open event's shell asks for it again on the refresh clock
    // and after every write, and each of those was two writes of its own — a thousand a
    // day from one open tab. A client that says so is only refreshing; one that says
    // nothing (an older app) is opening, as before.
    if !query.refresh
        && let Err(e) = crate::activity::opened(services.events.core_handle_ref(), &event.id).await
    {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    // Opening it brings its data up to this version, where this machine may write to it.
    let (event, blocked) = crate::migrate::auto(&services, event).await?;
    let as_super_admin = reached_only_as_admin(&services, &event, &claims).await?;
    let mut summary = summarise(event, role);
    summary.migration_blocked = blocked;
    summary.as_super_admin = as_super_admin;
    Ok(Json(summary))
}

/// Whether the caller reaches `event` **only** as a deployment administrator — asked as the
/// same person without that — so the interface can mark every page it opens for them
/// (`EventSummary::as_super_admin`). One rule for the event and for its sync, which both
/// hand the interface the summary.
pub(crate) async fn reached_only_as_admin(
    services: &Services,
    event: &Event,
    claims: &crate::auth::FirebaseClaims,
) -> ApiResult<bool> {
    let caller = Caller::new(claims, &services.super_admins);
    if !caller.super_admin {
        return Ok(false);
    }
    let memberships = OrgMemberships::for_event(&services.orgs, caller.uid, event).await?;
    Ok(effective_role(event, Caller { super_admin: false, ..caller }, &memberships).is_none())
}

/// `?refresh=true`: the caller already has this event open and is asking again.
#[derive(Debug, Default, serde::Deserialize)]
struct GetEventQuery {
    #[serde(default)]
    refresh: bool,
}

/// `GET /api/events/public` — every event published to the world.
///
/// The organisations whose name contains `needle` (already lowercased), among those `uid` may
/// see — the public ones and their own — so searching the list finds a race by who runs it. A
/// private club's name finds nothing for an outsider: matching on it would say which races it
/// runs.
async fn orgs_named(
    services: &Services,
    needle: &str,
    uid: Option<&str>,
) -> ApiResult<std::collections::HashSet<String>> {
    if needle.is_empty() {
        return Ok(Default::default());
    }
    Ok(services
        .orgs
        .all()
        .await?
        .into_iter()
        .filter(|org| {
            org.visibility == crate::org::Visibility::Public || uid.is_some_and(|uid| org.role_of(uid).is_some())
        })
        .filter(|org| org.name.to_lowercase().contains(needle))
        .map(|org| org.id)
        .collect())
}

/// No token needed and none consulted: the answer is the same for everybody, which is
/// what makes it a directory. Private events are not in it. A demo event can be, if its
/// organiser published it on purpose — each one carries `demo` so a listing can say so,
/// which is what replaced refusing to publish them at all.
async fn list_public_events(
    State(services): State<Arc<Services>>,
    axum::extract::Query(params): axum::extract::Query<ListEventsParams>,
) -> ApiResult<Json<PublicEventsAnswer>> {
    let core = services.events.core_handle_ref();
    let asked_for_a_page = params.asks_for_a_page();

    // The same index the signed-in list is answered from, narrowed and ordered the same way
    // — see `crate::event_index`. A published race is exactly an entry whose visibility is
    // public, and the entry already carries the name, the slug and the day, so a directory
    // costs a range over small documents rather than every event the deployment holds.
    //
    // **Not built yet is answered the old way, deliberately.** The index builds itself on the
    // first signed-in listing, and letting an anonymous request trigger that build would make
    // an unauthenticated caller the thing that decides to write. It self-heals the moment
    // anybody signs in and opens their events; until then this is what it always was.
    // Never a testers' race: a directory is read by people outside them (`crate::testers`).
    let testers = crate::testers::Testers::load(&services.orgs).await?;
    if !crate::event_index::is_built(core).await.unwrap_or(false) {
        let mut events = services.events.list_public().await?;
        events.retain(|e| !testers.hides(e, None));
        if params.demo == Some(false) {
            events.retain(|e| !e.demo);
        }
        events.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let items: Vec<crate::api::PublicEvent> =
            events.iter().map(crate::api::PublicEvent::of).collect();
        return Ok(Json(answer_publicly(items, asked_for_a_page)));
    }

    let mut query = params.into_query(Default::default());
    query.q_orgs = orgs_named(&services, &query.q, None).await?;
    if !asked_for_a_page {
        query.limit = usize::MAX;
    }
    let page = crate::event_index::page(core, &query, |entry| {
        // No caller and no roles here: the only question a directory asks is whether the
        // organiser published it. `Role::Viewer` is what "may read this" is spelled as.
        (entry.visibility == crate::org::Visibility::Public && !testers.hides_parts(&entry.members, &entry.org_grants, &entry.organisers, None))
            .then_some(Role::Viewer)
    })
    .await?;

    // Only the documents being returned are opened, and `PublicEvent` is the smaller shape:
    // no membership roll, no role. See `api::PublicEvent`.
    let ids: Vec<&str> = page.entries.iter().map(|(entry, _)| entry.id.as_str()).collect();
    let documents: Vec<Option<Event>> =
        core.mget(crate::event::EVENTS_NAMESPACE, &ids, "$").await?;
    // Who runs each, as its page says it: its public organisers. One
    // read of the public organisations for the whole page, not one per race.
    let public_orgs: std::collections::HashMap<String, crate::api::PublicOrganiser> = services
        .orgs
        .list_public()
        .await?
        .into_iter()
        .map(|o| (o.id.clone(), crate::api::PublicOrganiser { id: o.id, name: o.name, slug: o.slug }))
        .collect();
    let items: Vec<crate::api::PublicEvent> = documents
        .into_iter()
        .flatten()
        .map(|event| {
            let mut public = crate::api::PublicEvent::of(&event);
            for org_id in event.organiser_ids() {
                if let Some(org) = public_orgs.get(&org_id)
                    && !public.organisers.iter().any(|o| o.id == org.id)
                {
                    public.organisers.push(org.clone());
                }
            }
            public
        })
        .collect();

    let total = page.total;
    Ok(Json(match asked_for_a_page {
        true => PublicEventsAnswer::Page(PublicEventsPage { items, total }),
        false => PublicEventsAnswer::Everything(items),
    }))
}

/// The old shape when nothing was asked for, the paged one when something was.
///
/// The same hinge as [`EventsAnswer`], for the same reason: this route is read by clients
/// that are not deployed with the server — a venue machine's page, an app a release behind —
/// and a bare request must keep getting the array it has always got.
fn answer_publicly(
    items: Vec<crate::api::PublicEvent>,
    asked_for_a_page: bool,
) -> PublicEventsAnswer {
    match asked_for_a_page {
        true => {
            let total = items.len();
            PublicEventsAnswer::Page(PublicEventsPage { items, total })
        }
        false => PublicEventsAnswer::Everything(items),
    }
}

/// `GET /api/events/{id}/public` — one event's published face.
///
/// Anonymous on a public event; a signed-in member gets it for a private one too, so the
/// results page an organiser opens before publishing is the page everybody else will see
/// afterwards. Anything else is a 404 — see [`authorize_public`].
async fn get_public_event(
    State(services): State<Arc<Services>>,
    crate::auth::MaybeAuthUser(claims): crate::auth::MaybeAuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::api::PublicEvent>> {
    let (event, access) = authorize_public(&services, &id, claims.as_ref()).await?;
    // A race nobody has organised since this build came out is brought up to it by whoever looks
    // first: its results page would otherwise ask a format that is gone.
    let (event, _) = crate::migrate::auto(&services, event).await?;
    let mut public = crate::api::PublicEvent::of(&event);
    // A role the caller *holds* — as a member, through an organisation, as an administrator —
    // not the reading every signed-in visitor has of a public race: that is what the page's
    // way into the organiser view is for.
    if let (crate::access::Access::Role(_), Some(claims)) = (access, claims.as_ref()) {
        let caller = Caller::new(claims, &services.super_admins);
        let memberships = OrgMemberships::for_event(&services.orgs, caller.uid, &event).await?;
        public.role = crate::access::role_from_parts(
            &event.id,
            &event.members,
            &event.org_grants,
            crate::org::Visibility::Private,
            caller,
            &memberships,
        );
    }
    // Who runs it, for its page: its organisers, public ones only — a private club's name is
    // not this race's to publish.
    for org_id in event.organiser_ids() {
        if let Some(org) = services.orgs.get(&org_id).await?
            && org.visibility == crate::org::Visibility::Public
            && !public.organisers.iter().any(|o| o.id == org.id)
        {
            public.organisers.push(crate::api::PublicOrganiser { id: org.id, name: org.name, slug: org.slug });
        }
    }
    // What its page shows beyond the summary: what its organisers wrote and put up, and its
    // rounds, from its format, to list with their results.
    public.info = event.info.clone();
    public.documents = event.documents.clone();
    public.logo = crate::avatars::event_logo_version(services.events.core_handle_ref(), &event.id).await.unwrap_or(None);
    public.rounds = crate::event_info::rounds_of(&services, &event).await.unwrap_or_else(|e| {
        tracing::warn!(event = %event.id, "the rounds were not read: {e:#}");
        Vec::new()
    });
    public.venue_quiet_seconds = services
        .master
        .live(&event.slug)
        .await?
        .map(|lease| lease.heard_seconds_ago())
        .filter(|quiet| *quiet >= crate::api::VENUE_QUIET_SECONDS);
    Ok(Json(public))
}

/// `GET /api/events/{id}/document` — the stored event, for a machine taking it on.
///
/// The summary is what an interface needs; this is what a *server* needs — the slug its
/// data namespaces are built from, the schema its plugin runs, and the membership its own
/// authorisation will be decided by. A machine given only the summary could show the
/// event and refuse every request about it.
///
/// Manager and above, which is the same bar as claiming the event: putting a race on a
/// machine is running it, and the membership map travels with it.
async fn get_event_document(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Event>> {
    let (event, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(event))
}

/// `PATCH /api/events/{id}` — rename; managers and owners.
async fn rename_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<RenameEventRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("event name must not be empty".into()));
    }
    let event = services
        .events
        .rename(&id, name, &Actor::from_claims(&claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// `PUT /api/events/{id}/links` — the race's pages elsewhere; managers and owners, like the
/// name. Not replicated, so a machine running the race is no reason to refuse.
async fn set_links(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::SetEventLinksRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    crate::event::clean_links(body.links.clone()).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let event = services
        .events
        .set_links(&id, body.links, &Actor::from_claims(&claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// The most organisations a race may name as its organisers.
const MAX_ORGANISERS: usize = 10;

/// Organisation ids as somebody named them: trimmed, without repeats, each one that exists
/// and that they may name — a public one, or one they are in (a private club's name is not
/// theirs to attach to a race otherwise). Refuses rather than drops, so nothing named
/// vanishes without a word.
async fn organisers_named(
    services: &Services,
    claims: &crate::auth::FirebaseClaims,
    asked: &[String],
) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for id in asked.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let org = services.orgs.find(id).await?.ok_or_else(|| ApiError::BadRequest(format!("no such organisation: {id}")))?;
        let may = org.visibility == crate::org::Visibility::Public
            || org.role_of(&claims.sub).is_some()
            || services.super_admins.contains(claims);
        if !may {
            return Err(ApiError::BadRequest(format!("no such organisation: {id}")));
        }
        if !out.contains(&org.id) {
            out.push(org.id);
        }
    }
    if out.len() > MAX_ORGANISERS {
        return Err(ApiError::BadRequest(format!("at most {MAX_ORGANISERS} organisers")));
    }
    Ok(out)
}

/// `PUT /api/events/{id}/organisers` — who puts the race on; managers and owners, like its
/// name. Names only: who may do what is on its own tab (`org_grants`). Not replicated, so a
/// machine running the race is no reason to refuse.
async fn set_organisers(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::SetEventOrganisersRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let organisers = organisers_named(&services, &claims, &body.organisers).await?;
    let event = services
        .events
        .set_organisers(&id, organisers, &Actor::from_claims(&claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// What a settings save would store, and what it would do — managers, and only where the
/// event may be written: the event document is not replicated, so a change made beside the
/// machine running the race would never reach it.
async fn settings_of(
    services: &Services,
    id: &str,
    claims: &crate::auth::FirebaseClaims,
    body: &crate::api::EventSettingsRequest,
) -> ApiResult<(Event, Role, crate::api::EventSettingsCheck)> {
    let (event, role) = authorize(services, id, claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    crate::master_http::require_writable(services, &event).await?;
    let binding = event
        .schema
        .as_ref()
        .ok_or_else(|| ApiError::BadRequest("this event runs no format".into()))?;
    let format = crate::format_host::native(&binding.plugin_id)
        .ok_or_else(|| ApiError::BadRequest(format!("this build has no {:?} format", binding.plugin_id)))?;
    let schema = format
        .schema(&binding.schema_id)
        .ok_or_else(|| ApiError::BadRequest(format!("no event schema {:?}", binding.schema_id)))?;
    // What was asked only at creation is not a setting: not required, not stored.
    let settable = steel_formats::EventSchema {
        config: schema.config.iter().filter(|f| !f.creation_only).cloned().collect(),
        ..schema.clone()
    };
    let mut answers =
        settable.coerce_config(&body.config).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    // Only what was sent changes: a setting left out keeps its stored value rather than taking a
    // default — or, for a generated one like the draw seed, a fresh random number.
    let sent = body.config.as_object();
    answers.retain(|key, _| sent.is_some_and(|sent| sent.contains_key(key)));
    // Over what is stored, never instead of it: a key the schema stopped declaring keeps its
    // value, so nothing a settings page does not show is lost by saving it.
    let mut config = binding.config.as_object().cloned().unwrap_or_default();
    // A setting emptied is no answer again: dropped, not left at what it was.
    for (key, value) in sent.into_iter().flatten() {
        if !answers.contains_key(key) && value.as_str().is_some_and(|v| v.trim().is_empty()) {
            config.remove(key);
        }
    }
    config.extend(answers);
    let consequences =
        crate::format_host::setting_consequences(services, format, &event, &config, &body.rounds).await?;
    Ok((event, role, crate::api::EventSettingsCheck { config, consequences }))
}

/// `POST {EVENTS_PATH}/{id}/settings/check` — what saving these settings would do.
async fn check_settings(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::EventSettingsRequest>,
) -> ApiResult<Json<crate::api::EventSettingsCheck>> {
    let (_, _, check) = settings_of(&services, &id, &claims, &body).await?;
    Ok(Json(check))
}

/// `PUT {EVENTS_PATH}/{id}/settings` — saves them; refused (409) while there are consequences
/// nobody confirmed.
async fn save_settings(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::EventSettingsRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (event, role, check) = settings_of(&services, &id, &claims, &body).await?;
    if !check.consequences.is_empty() && !body.confirmed {
        return Err(ApiError::Conflict(serde_json::json!({ "consequences": check.consequences })));
    }
    let actor = Actor::from_claims(&claims);
    // A new base, where one was chosen: the settings themselves came with the request.
    let preset = match body.preset_id.as_deref().filter(|p| !p.is_empty()) {
        Some(id) if event.preset.as_ref().is_none_or(|p| crate::presets::canonical(&p.id) != crate::presets::canonical(id)) => {
            let preset = crate::presets::get(services.events.core_handle_ref(), id)
                .await?
                .ok_or_else(|| ApiError::BadRequest(format!("no preset {id:?}")))?;
            let binding = event.schema.as_ref().ok_or(ApiError::NotFound)?;
            if !crate::presets::fits(&preset, &binding.plugin_id, &binding.schema_id) {
                return Err(ApiError::BadRequest(format!("the preset {:?} is for another format", preset.name)));
            }
            Some(preset)
        }
        _ => None,
    };
    // A slip still as the old preset had it follows the new one; one edited stays.
    let old_slip = match event.preset.as_ref() {
        Some(old) => crate::presets::get(services.events.core_handle_ref(), &old.id)
            .await?
            .and_then(|p| p.print_template),
        None => None,
    };
    let slip_was_the_presets = event.print_template == old_slip;
    let mut event = services.events.set_schema_config(&event.id, check.config, &actor).await?;
    if let Some(preset) = preset {
        if slip_was_the_presets && event.print_template != preset.print_template {
            event = services.events.set_print_template(&event.id, preset.print_template.clone(), &actor).await?;
        }
        event = services
            .events
            .set_preset(&event.id, crate::event::PresetRef { id: preset.id, name: preset.name }, &actor)
            .await?;
    }
    Ok(Json(summarise(event, role)))
}

/// `GET {PRESETS_PATH}` — the deployment's presets and the caller's organisations' templates, for
/// anybody about to create an event.
async fn list_presets(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<Vec<crate::presets::Preset>>> {
    Ok(Json(crate::presets::list_for(services.events.core_handle_ref(), &services.orgs, &claims.sub).await?))
}

/// Staff of the organisation, or nothing doing: its templates are offered to all of it.
async fn require_staff(services: &Services, org: &str, uid: &str) -> ApiResult<()> {
    let role = services.orgs.get(org).await?.and_then(|o| o.role_of(uid));
    if role.is_some_and(|r| r >= crate::org::OrgRole::Staff) { Ok(()) } else { Err(ApiError::Forbidden) }
}

/// `POST {PRESETS_PATH}` — a competition's settings and rounds, as the template of an organisation
/// (`org`). One of the same name there is replaced.
async fn save_org_preset(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(preset): Json<crate::presets::Preset>,
) -> ApiResult<(StatusCode, Json<crate::presets::Preset>)> {
    let org = preset.org.clone().ok_or_else(|| ApiError::BadRequest("say whose template it is".into()))?;
    require_staff(&services, &org, &claims.sub).await?;
    let saved = crate::presets::save_for_org(services.events.core_handle_ref(), &org, preset, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    Ok((StatusCode::CREATED, Json(saved)))
}

/// `DELETE {PRESET_PATH}` — competitions made from it keep what they are.
async fn delete_org_preset(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let core = services.events.core_handle_ref();
    let org = crate::presets::get(core, &id).await?.and_then(|p| p.org).ok_or(ApiError::NotFound)?;
    require_staff(&services, &org, &claims.sub).await?;
    crate::presets::delete(core, &id, &Actor::from_claims(&claims)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET {PUBLIC_PRESETS_PATH}` — what kinds of competition there are, for anybody: the front
/// page lists them. Names and descriptions only — a preset's settings and slip are for
/// somebody making an event, signed in. The empty preset is not one to show.
async fn list_public_presets(
    State(services): State<Arc<Services>>,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    Ok(Json(
        crate::presets::list(services.events.core_handle_ref())
            .await?
            .into_iter()
            // The championships are races of these kinds, twice as many as all of them.
            .filter(|p| p.id != crate::presets::EMPTY && p.org.is_none() && p.championship.is_none())
            .map(|p| serde_json::json!({ "id": p.id, "name": p.name, "description": p.description, "updated_at": p.updated_at }))
            .collect(),
    ))
}

/// `PUT {EVENTS_PATH}/{id}/print-template` — the competition's own slip, or `null` for the
/// format's template; `DELETE` is the same as `null`. Managers, where the event may be
/// written: the machine running the race prints from its copy of the event, and a slip changed
/// beside it would never reach it.
async fn set_print_template(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(template): Json<Option<crate::event::SlipTemplate>>,
) -> ApiResult<Json<EventSummary>> {
    put_print_template(&services, &id, &claims, template).await
}

async fn clear_print_template(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<EventSummary>> {
    put_print_template(&services, &id, &claims, None).await
}

async fn put_print_template(
    services: &Services,
    id: &str,
    claims: &crate::auth::FirebaseClaims,
    template: Option<crate::event::SlipTemplate>,
) -> ApiResult<Json<EventSummary>> {
    let (event, role) = authorize(services, id, claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    crate::master_http::require_writable(services, &event).await?;
    if template.as_ref().is_some_and(|t| t.html.trim().is_empty()) {
        return Err(ApiError::BadRequest("a slip needs its HTML".into()));
    }
    let event = services
        .events
        .set_print_template(&event.id, template, &Actor::from_claims(claims))
        .await?;
    Ok(Json(summarise(event, role)))
}

/// `PUT {EVENTS_PATH}/{id}/demo-cards` — the cards the invented station hands round, for
/// anybody who may record. Rehearsal data, so not refused while a machine holds the race: each
/// server keeps its own list, the way each keeps its own copy of the event.
async fn set_demo_cards(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(cards): Json<Vec<String>>,
) -> ApiResult<Json<EventSummary>> {
    let (event, role) = authorize(&services, &id, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    let mut kept: Vec<String> = Vec::new();
    for card in cards.into_iter().map(|c| c.trim().to_owned()) {
        if card.is_empty() || card.len() > 10 || !card.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ApiError::BadRequest(format!("not a card number: {card:?}")));
        }
        if !kept.contains(&card) {
            kept.push(card);
        }
    }
    if kept.len() > 1000 {
        return Err(ApiError::BadRequest("that is too many cards".into()));
    }
    let event = services.events.set_demo_cards(&event.id, kept, &Actor::from_claims(&claims)).await?;
    Ok(Json(summarise(event, role)))
}

/// `DELETE /api/events/{id}` — owners only.
async fn delete_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let (event, role) = authorize_as_it_is(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    // The one act of administration a running race is protected from. Renaming or
    // regranting a mastered event is harmless — none of that is replicated, so there is
    // nothing for the master to overwrite — but deleting it destroys the race a machine is
    // in the middle of running, and the machine would find out by its next push failing.
    crate::master_http::require_writable(&services, &event).await?;
    // Into the bin for ninety days, its logo and data with it; a demo for good (`crate::bin`).
    crate::bin::throw_away(&services, &event, &claims.sub, &Actor::from_claims(&claims)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/events/{id}/members/{uid}` — grant or change a role; owners only.
async fn set_member(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, uid)): Path<(String, String)>,
    Json(body): Json<SetMemberRequest>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    // The store refuses to demote the last owner, which is also what stops an owner
    // from accidentally locking everyone out by demoting themselves.
    let event = services
        .events
        .set_member(&id, &uid, body.role, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let caller_role = event.role_of(&claims.sub).unwrap_or(role);
    Ok(Json(summarise(event, caller_role)))
}

/// `POST /api/events/{id}/invitations` — invite an address; owners only.
///
/// The address is not checked beyond being non-empty, deliberately: every cleverer rule is
/// a guess about what an email may look like, and the guesses are wrong somewhere — a
/// national domain, a plus-tag, a club's internal host. A wrong address costs one revoke; a
/// correct one refused costs a phone call.
///
/// The answer says whether steel already knows an account for it, which is the difference
/// between "she will have it when she next opens steel" and "nobody has signed in with that
/// address yet". Both keep the invitation.
async fn invite_to_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<crate::api::InviteToEvent>,
) -> ApiResult<Json<crate::api::InvitationCreated>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let event = services
        .events
        .invite(&id, &body.email, body.role, &claims.sub, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    // What steel knows about the address, which is its cache of people who have signed in
    // — not a view of Firebase. So "no account" here means "nobody has used this
    // deployment with that address", which is the honest thing to tell an organiser and is
    // what the page says.
    let key = crate::org::normalise_email(&body.email);
    let known = services
        .users
        .all()
        .await?
        .into_iter()
        .find(|u| u.email.as_deref().map(crate::org::normalise_email) == Some(key.clone()));

    let caller_role = event.role_of(&claims.sub).unwrap_or(role);
    Ok(Json(crate::api::InvitationCreated {
        existing_user: known.as_ref().map(|u| u.display_name().to_owned()),
        account_exists: known.is_some(),
        email_verified: known.as_ref().is_some_and(|u| u.email_verified),
        event: summarise(event, caller_role),
    }))
}

/// `DELETE /api/events/{id}/invitations/{email}` — withdraw one; owners only.
async fn revoke_invitation(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, email)): Path<(String, String)>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let event = services
        .events
        .revoke_invitation(&id, &email, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let caller_role = event.role_of(&claims.sub).unwrap_or(role);
    Ok(Json(summarise(event, caller_role)))
}

/// `DELETE /api/events/{id}/members/{uid}` — revoke a role; owners only.
async fn remove_member(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, uid)): Path<(String, String)>,
) -> ApiResult<Json<EventSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let event = services
        .events
        .remove_member(&id, &uid, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    // Removing yourself is allowed (unless you are the last owner), so the caller may
    // no longer have a role — report the one they acted with.
    let caller_role = event.role_of(&claims.sub).unwrap_or(role);
    Ok(Json(summarise(event, caller_role)))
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
    use crate::http;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt; // oneshot

    const PROJECT: &str = "steel-test-project";

    /// The whole application as steel_online assembles it, so the test exercises the
    /// real router — including the layer ordering that decides whether the AuthUser
    /// extractor can find its verifier.
    fn app(services: Arc<Services>) -> Router {
        let router = attach_events(http::router(), services);
        http::attach_auth(
            router,
            Arc::new(verifier_with_test_key()),
            crate::SuperAdmins::default(),
            None,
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
            "auth_time": now - 10,
        }))
    }

    fn store() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("events.redb")).unwrap();
        (Services::shared(core), dir)
    }

    async fn call(
        store: &Arc<Services>,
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

        let res = app(store.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, value)
    }

    /// The front page's list of presets needs nobody signed in, and leaves the empty one and
    /// every preset's settings out.
    #[tokio::test]
    async fn the_presets_are_listed_for_anybody_without_their_settings() {
        let (store, _dir) = store();
        let (status, list) = call(&store, "GET", crate::api::PUBLIC_PRESETS_PATH, None, None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let list = list.as_array().unwrap();
        assert!(!list.is_empty(), "the starting presets");
        assert!(list.iter().all(|p| p["id"] != crate::presets::EMPTY), "{list:?}");
        assert!(list.iter().all(|p| p.get("config").is_none() && p.get("print_template").is_none()), "{list:?}");
        assert!(list.iter().all(|p| p["name"].as_str().is_some_and(|n| !n.is_empty())));
    }

    /// **Reached only as an administrator** says so, so the interface can mark it; a member,
    /// or an administrator who is also a member, is not.
    #[tokio::test]
    async fn an_event_reached_only_as_an_administrator_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("events.redb")).unwrap();
        let store = Arc::new(Services::with_super_admins(core, crate::SuperAdmins::new(["root".to_owned()], [])));
        let id = an_event(&store).await;
        let (status, as_root) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("root"), None).await;
        assert_eq!(status, StatusCode::OK, "{as_root}");
        assert_eq!(as_root["as_super_admin"], true, "{as_root}");
        let (_, as_alice) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("alice"), None).await;
        assert!(as_alice.get("as_super_admin").is_none(), "a member: {as_alice}");
        call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/members/root"), Some("alice"), Some(json!({ "role": "viewer" }))).await;
        let (_, member_root) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("root"), None).await;
        assert!(member_root.get("as_super_admin").is_none(), "an administrator who is a member too: {member_root}");
    }

    /// **Public behind a password**: the public face answers "password required" — not a 404 —
    /// to anybody without it, signed in or not; the right password opens it, a wrong one says
    /// so; members never need it; only an owner reads it back.
    #[tokio::test]
    async fn a_password_protected_event_is_read_only_with_its_password() {
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/visibility"), Some("alice"), Some(json!({ "visibility": "public" }))).await;
        let public = format!("{EVENTS_PATH}/{id}/public");
        assert_eq!(call(&store, "GET", &public, None, None).await.0, StatusCode::OK, "public, no password yet");

        let (status, summary) = call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/public_password"), Some("alice"), Some(json!({ "password": " titok " }))).await;
        assert_eq!(status, StatusCode::OK, "{summary}");
        assert_eq!(summary["password_protected"], true);
        assert_eq!(summary["public_passwords"], json!(["titok"]), "trimmed, and shown to the owner");
        call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/members/tk"), Some("alice"), Some(json!({ "role": "timekeeper" }))).await;
        let (_, as_tk) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("tk"), None).await;
        assert_eq!(as_tk["slip_password"], "titok", "the finish prints it: {as_tk}");
        assert!(as_tk.get("public_passwords").is_none(), "but does not manage them: {as_tk}");
        let (status, _) = call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/public_password"), Some("bob"), Some(json!({ "password": null }))).await;
        assert_ne!(status, StatusCode::OK, "not somebody else's to change");

        let (status, body) = call(&store, "GET", &public, None, None).await;
        assert_eq!((status, body["password_required"].clone(), body["wrong"].clone()), (StatusCode::UNAUTHORIZED, json!(true), json!(false)));
        let (status, _) = call(&store, "GET", &public, Some("bob"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "signed in is not a member");
        let (status, _) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "and gets no viewer's role from it being public");

        let (status, body) = crate::event_password::with_presented(Some("nem".into()), call(&store, "GET", &public, None, None)).await;
        assert_eq!((status, body["wrong"].clone()), (StatusCode::UNAUTHORIZED, json!(true)));
        let (status, body) = crate::event_password::with_presented(Some("titok".into()), call(&store, "GET", &public, None, None)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.get("public_passwords").is_none() && body.get("public_password").is_none(), "never in the public face: {body}");

        assert_eq!(call(&store, "GET", &public, Some("alice"), None).await.0, StatusCode::OK, "a member is never asked");

        // Several: each opens it, and taking one back leaves the others working.
        let (_, summary) = call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/public_password"), Some("alice"),
            Some(json!({ "passwords": ["titok", " masik ", "", "titok"] }))).await;
        assert_eq!(summary["public_passwords"], json!(["titok", "masik"]), "trimmed, blanks and repeats dropped");
        for given in ["titok", "masik"] {
            let (status, _) = crate::event_password::with_presented(Some(given.into()), call(&store, "GET", &public, None, None)).await;
            assert_eq!(status, StatusCode::OK, "{given}");
        }
        call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/public_password"), Some("alice"), Some(json!({ "passwords": ["masik"] }))).await;
        let (status, _) = crate::event_password::with_presented(Some("titok".into()), call(&store, "GET", &public, None, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "taken back");
        let (status, _) = crate::event_password::with_presented(Some("masik".into()), call(&store, "GET", &public, None, None)).await;
        assert_eq!(status, StatusCode::OK, "the other still opens it");

        call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/public_password"), Some("alice"), Some(json!({ "password": null }))).await;
        assert_eq!(call(&store, "GET", &public, None, None).await.0, StatusCode::OK, "taken away: public again");
    }

    /// Searching the list finds a race by the club that runs it — a public club's name for
    /// anybody, a private one's only for its own members.
    #[tokio::test]
    async fn the_search_finds_a_race_by_its_organisations_name_where_that_name_may_be_seen() {
        let (store, _dir) = store();
        let open = store.orgs.create("Dornyay SE", crate::org::Visibility::Public, "carol").await.unwrap();
        let hidden = store.orgs.create("Titkos Klub", crate::org::Visibility::Private, "carol").await.unwrap();
        let actor = crate::audit::Actor::user("alice");
        for (name, org) in [("Kupa A", &open.id), ("Kupa B", &hidden.id)] {
            let (_, event) = call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event(name))).await;
            let id = event["id"].as_str().unwrap();
            call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/visibility"), Some("alice"), Some(json!({ "visibility": "public" }))).await;
            store
                .events
                .set_org_grant(id, org, crate::org::OrgRole::Member, Role::Viewer, &actor)
                .await
                .unwrap();
        }
        let names = |body: serde_json::Value| -> Vec<String> {
            body["items"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect()
        };
        let (status, body) = call(&store, "GET", &format!("{EVENTS_PATH}?q=dornyay"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(names(body), ["Kupa A"]);
        let (_, body) = call(&store, "GET", &format!("{EVENTS_PATH}?q=titkos"), Some("bob"), None).await;
        assert!(names(body).is_empty(), "a private club's name finds nothing for an outsider");
        let (_, body) = call(&store, "GET", &format!("{EVENTS_PATH}?q=titkos"), Some("carol"), None).await;
        assert_eq!(names(body), ["Kupa B"]);
        // The name still finds it, as it always did.
        let (_, body) = call(&store, "GET", &format!("{EVENTS_PATH}?q=kupa%20b"), Some("bob"), None).await;
        assert_eq!(names(body), ["Kupa B"]);
    }

    /// A competition's public page answers what it is to anybody who may read it, and says the
    /// caller's role only where they hold one — not the reading every signed-in visitor has of a
    /// public race. A private one is nobody else's business.
    #[tokio::test]
    async fn a_competitions_page_names_a_held_role_only() {
        let (store, _dir) = store();
        let (_, event) = call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        let id = event["id"].as_str().unwrap().to_owned();
        let page = format!("{EVENTS_PATH}/{id}/public");

        // Private: the owner sees it with her role; a stranger and nobody do not.
        let (status, mine) = call(&store, "GET", &page, Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(mine["role"], "owner");
        assert_eq!(mine["visibility"], "private");
        assert_eq!(call(&store, "GET", &page, Some("bob"), None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&store, "GET", &page, None, None).await.0, StatusCode::NOT_FOUND);

        // Public: anybody reads it, and only the owner is offered the organiser view.
        call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/visibility"), Some("alice"), Some(json!({ "visibility": "public" }))).await;
        let (status, theirs) = call(&store, "GET", &page, Some("bob"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(theirs.get("role").is_none(), "reading a public race is not a role: {theirs}");
        let (status, anyone) = call(&store, "GET", &page, None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(anyone.get("role").is_none());
        assert_eq!(call(&store, "GET", &page, Some("alice"), None).await.1["role"], "owner");
    }

    /// Opening a race is recorded; the open tab asking again is not, because the shell asks
    /// on the refresh clock and every one of those used to be two writes.
    #[tokio::test]
    async fn opening_a_race_is_recorded_and_refreshing_it_is_not() {
        let (store, _dir) = store();
        let (_, event) = call(&store, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        let id = event["id"].as_str().unwrap().to_owned();
        let core = store.events.core_handle_ref();
        let path = format!("{}/{id}", crate::api::EVENTS_PATH);

        let (status, _) = call(&store, "GET", &path, Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        let opened = crate::activity::of(core, &id).await.unwrap();

        let (status, _) = call(&store, "GET", &format!("{path}?refresh=true"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(crate::activity::of(core, &id).await.unwrap(), opened, "a refresh is not an opening");

        call(&store, "GET", &path, Some("alice"), None).await;
        assert!(crate::activity::of(core, &id).await.unwrap() > opened, "opening it again is");
    }

    /// A token that carries an address, which invitations are addressed to.
    fn token_for_email(uid: &str, email: &str, verified: bool) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid,
            "email": email,
            "email_verified": verified,
            "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10,
            "exp": now + 3600,
            "auth_time": now - 10,
        }))
    }

    async fn call_as(
        store: &Arc<Services>,
        method: &str,
        uri: &str,
        token: &str,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {token}"));
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = app(store.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    /// Creates an event owned by `alice` and returns its id.
    async fn an_event(store: &Arc<Services>) -> String {
        let (status, body) =
            call(store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Race"))).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn naming_the_organising_club_seats_every_member_of_it_as_an_owner() {
        // What a club expects: it puts the race on, so its people can run the race —
        // rather than each of them asking whoever pressed New event to add them, on the
        // morning. Blunt on purpose and meant to be replaced by a real role mapping; see
        // `seat_the_organising_club`.
        let (store, _dir) = store();
        let org = store
            .orgs
            .create("Salgótarjáni Dornyay SE", crate::org::Visibility::Private, "alice")
            .await
            .unwrap();
        // Bob is an ordinary member — the lowest rung, which is the point.
        store.orgs.set_member(&org.id, "bob", crate::org::OrgRole::Member).await.unwrap();

        let (status, event) = call(
            &store,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(new_event_with("Club night", json!({ "organisation_id": org.id }))),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{event}");

        let grants = event["org_grants"].as_array().unwrap();
        assert_eq!(grants.len(), 1, "{event}");
        assert_eq!(grants[0]["org_id"], org.id);
        assert_eq!(grants[0]["min_org_role"], "member");
        assert_eq!(grants[0]["event_role"], "owner");

        // And it is real access, not a row in a document: Bob, who was never added to the
        // event, administers it.
        let id = event["id"].as_str().unwrap();
        let (status, as_bob) =
            call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::OK, "{as_bob}");
        assert_eq!(as_bob["role"], "owner");
    }

    #[tokio::test]
    async fn a_club_the_creator_does_not_belong_to_is_not_seated() {
        // The guard that must survive whatever replaces the rule above: without it,
        // creating an event is a way to hand ownership of it to any club in the system,
        // chosen by id, by anybody with an account.
        let (store, _dir) = store();
        let org = store
            .orgs
            .create("Somebody Else SE", crate::org::Visibility::Private, "carol")
            .await
            .unwrap();

        let (status, event) = call(
            &store,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(new_event_with("Not their race", json!({ "organisation_id": org.id }))),
        )
        .await;
        // The event is still created — losing it over a convenience grant would be worse —
        // but the club gets nothing.
        assert_eq!(status, StatusCode::CREATED, "{event}");
        assert_eq!(event["org_grants"].as_array().unwrap().len(), 0);

        let id = event["id"].as_str().unwrap();
        let (status, _) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("carol"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "carol has no way in");
    }

    /// Several clubs put a race on: each is named; the creator's own is seated, a co-organiser
    /// they are not in is named only. Naming them again later changes no access.
    #[tokio::test]
    async fn a_race_names_several_organisers_and_naming_them_changes_no_access() {
        let (store, _dir) = store();
        let own = store.orgs.create("Own Club", crate::org::Visibility::Private, "alice").await.unwrap();
        let other = store.orgs.create("Other Club", crate::org::Visibility::Public, "carol").await.unwrap();
        let hidden = store.orgs.create("Hidden Club", crate::org::Visibility::Private, "carol").await.unwrap();

        let (status, event) = call(
            &store,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(new_event_with("Joint Cup", json!({ "organisation_ids": [own.id, other.id] }))),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{event}");
        assert_eq!(event["organisers"], json!([own.id, other.id]), "both named, in order");
        let grants = event["org_grants"].as_array().unwrap();
        assert_eq!(grants.len(), 1, "only the creator's own club is seated: {event}");
        assert_eq!(grants[0]["org_id"], own.id);

        let id = event["id"].as_str().unwrap();
        let path = format!("{EVENTS_PATH}/{id}/organisers");
        let (status, renamed) = call(&store, "PUT", &path, Some("alice"), Some(json!({ "organisers": [other.id] }))).await;
        assert_eq!(status, StatusCode::OK, "{renamed}");
        assert_eq!(renamed["organisers"], json!([other.id]));
        assert_eq!(renamed["org_grants"], event["org_grants"], "access untouched");

        let (status, _) = call(&store, "PUT", &path, Some("alice"), Some(json!({ "organisers": [hidden.id] }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "a private club one is not in is not ours to name");

        // A race from before organisers could be named is organised by its granting clubs.
        let mut old = store.events.get(id).await.unwrap().unwrap();
        old.organisers.clear();
        assert_eq!(old.organiser_ids(), vec![own.id.clone()]);
    }

    #[tokio::test]
    async fn an_invitation_waits_for_somebody_who_has_no_account_yet() {
        // The case the whole feature exists for: an organiser has an address and nothing
        // else, because a uid does not exist until its owner has signed in once.
        let (store, _dir) = store();
        let id = an_event(&store).await;

        let (status, body) = call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "Anna@Club.HU", "role": "timekeeper" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["account_exists"], false);
        // Lowercased, so two spellings cannot both be pending.
        assert_eq!(body["event"]["invitations"][0]["email"], "anna@club.hu");
        assert_eq!(body["event"]["invitations"][0]["role"], "timekeeper");
    }

    #[tokio::test]
    async fn signing_in_with_the_invited_address_is_what_claims_it() {
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "anna@club.hu", "role": "timekeeper" })),
        )
        .await;

        // Anna, arriving for the first time with an account nobody knew about.
        let anna = token_for_email("anna-uid", "anna@club.hu", true);
        let (status, list) = call_as(&store, "GET", EVENTS_PATH, &anna, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list.as_array().unwrap().len(), 1, "the race she was invited to");
        assert_eq!(list[0]["role"], "timekeeper");

        // And it is spent: the invitation is gone, the membership is real.
        let (_, seen) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("alice"), None).await;
        assert_eq!(seen["invitations"].as_array().unwrap().len(), 0);
        assert!(seen["members"].as_array().unwrap().iter().any(|m| m["uid"] == "anna-uid"));
    }

    #[tokio::test]
    async fn a_deep_link_claims_it_too() {
        // Somebody who was sent the address of the race itself, rather than told to go and
        // look at their list. `authorize` is where that is caught.
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "anna@club.hu", "role": "manager" })),
        )
        .await;

        let anna = token_for_email("anna-uid", "anna@club.hu", true);
        let (status, body) =
            call_as(&store, "GET", &format!("{EVENTS_PATH}/{id}"), &anna, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["role"], "manager");
    }

    #[tokio::test]
    async fn an_address_nobody_has_proven_claims_nothing() {
        // Anyone can put any address on an account — Firebase does not check one for an
        // email-and-password sign-up — so an unverified claim would hand somebody's race
        // to whoever typed their address. The invitation stays pending for when they do
        // verify, rather than being spent or refused.
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "anna@club.hu", "role": "owner" })),
        )
        .await;

        let impostor = token_for_email("someone-else", "anna@club.hu", false);
        let (status, list) = call_as(&store, "GET", EVENTS_PATH, &impostor, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list.as_array().unwrap().len(), 0, "no race for an unproven address");

        let (_, seen) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("alice"), None).await;
        assert_eq!(seen["invitations"].as_array().unwrap().len(), 1, "still waiting");
    }

    #[tokio::test]
    async fn an_invitation_never_lowers_a_role_that_is_already_held() {
        // An owner invited as a viewer months ago must not be demoted by opening the page.
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "alice@club.hu", "role": "viewer" })),
        )
        .await;

        let alice = token_for_email("alice", "alice@club.hu", true);
        let (_, body) = call_as(&store, "GET", &format!("{EVENTS_PATH}/{id}"), &alice, None).await;
        assert_eq!(body["role"], "owner", "the role she already had");
        assert_eq!(body["invitations"].as_array().unwrap().len(), 0, "and it is spent");
    }

    #[tokio::test]
    async fn inviting_somebody_steel_has_seen_says_so() {
        let (store, _dir) = store();
        // Anna has used this deployment before, so there is something to report.
        store
            .users
            .record(&crate::auth::FirebaseClaims {
                sub: "anna-uid".into(),
                email: Some("anna@club.hu".into()),
                email_verified: Some(true),
                name: Some("Anna Kovács".into()),
                picture: None,
                exp: 0,
                iat: 0,
                auth_time: None,
                key: None,
                acting: None,
            })
            .await
            .unwrap();
        let id = an_event(&store).await;

        let (status, body) = call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "anna@club.hu", "role": "viewer" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["account_exists"], true);
        assert_eq!(body["existing_user"], "Anna Kovács");
        assert_eq!(body["email_verified"], true);
    }

    #[tokio::test]
    async fn only_an_administrator_invites_or_withdraws() {
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;

        // 404 rather than 403 throughout this API: `ApiError::Forbidden` and `NotFound`
        // answer identically on purpose, so a caller who may not act on a race cannot use
        // the difference to learn that it exists.
        let (status, _) = call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("bob"),
            Some(json!({ "email": "anna@club.hu", "role": "owner" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, _) = call(
            &store,
            "DELETE",
            &format!("{EVENTS_PATH}/{id}/invitations/anna@club.hu"),
            Some("bob"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // And nothing was invited by the attempt.
        let (_, seen) =
            call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("alice"), None).await;
        assert_eq!(seen["invitations"].as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_pending_invitation_is_shown_to_administrators_only() {
        // It is somebody's email address, and a viewer on the race has no business with it.
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;
        call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "anna@club.hu", "role": "viewer" })),
        )
        .await;

        let (_, as_owner) =
            call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("alice"), None).await;
        assert_eq!(as_owner["invitations"].as_array().unwrap().len(), 1);

        let (_, as_manager) =
            call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("bob"), None).await;
        assert_eq!(as_manager["invitations"].as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn withdrawing_one_takes_it_off_the_list() {
        let (store, _dir) = store();
        let id = an_event(&store).await;
        call(
            &store,
            "POST",
            &format!("{EVENTS_PATH}/{id}/invitations"),
            Some("alice"),
            Some(json!({ "email": "anna@club.hu", "role": "viewer" })),
        )
        .await;

        let (status, body) = call(
            &store,
            "DELETE",
            &format!("{EVENTS_PATH}/{id}/invitations/anna@club.hu"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["invitations"].as_array().unwrap().len(), 0);

        // And the address no longer claims anything.
        let anna = token_for_email("anna-uid", "anna@club.hu", true);
        let (_, list) = call_as(&store, "GET", EVENTS_PATH, &anna, None).await;
        assert_eq!(list.as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn requires_authentication() {
        let (store, _dir) = store();
        // Regression guard: this returned 500 "auth not configured" when the event
        // routes were merged in after attach_auth had already applied its layer.
        let (status, _) = call(&store, "GET", EVENTS_PATH, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _) =
            call(&store, "POST", EVENTS_PATH, None, Some(new_event("X"))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    /// The point of the whole change: the answer is one page, and it says how long the
    /// list is so an interface can offer a page four.
    #[tokio::test]
    async fn the_list_is_paged_by_the_server() {
        let (store, _dir) = store();
        for n in 0..7 {
            let (status, body) = call(
                &store,
                "POST",
                EVENTS_PATH,
                Some("alice"),
                Some(new_event(&format!("Race {n}"))),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{body}");
        }

        let (status, page) =
            call(&store, "GET", &format!("{EVENTS_PATH}?limit=3"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["items"].as_array().unwrap().len(), 3, "one page");
        assert_eq!(page["total"], 7, "of a longer list");

        let (_, second) =
            call(&store, "GET", &format!("{EVENTS_PATH}?limit=3&offset=3"), Some("alice"), None)
                .await;
        assert_eq!(second["items"].as_array().unwrap().len(), 3);
        // No overlap: an offset that returned the same rows would be a page button that
        // does nothing, which is how a client-side slice fails when it is moved here.
        let first_names: Vec<&str> =
            page["items"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        for row in second["items"].as_array().unwrap() {
            assert!(!first_names.contains(&row["name"].as_str().unwrap()), "{row}");
        }

        // A caller who asks for the lot gets the ceiling, not the lot.
        let (_, capped) =
            call(&store, "GET", &format!("{EVENTS_PATH}?limit=100000"), Some("alice"), None).await;
        assert_eq!(capped["items"].as_array().unwrap().len(), 7);

        // `all`: every match, past the default page and whatever limit came with it — what a
        // calendar asks for one stretch of dates.
        let (_, every) =
            call(&store, "GET", &format!("{EVENTS_PATH}?all=true&limit=2&offset=5"), Some("alice"), None).await;
        assert_eq!(every["items"].as_array().unwrap().len(), 7);
        assert_eq!(every["total"], 7);
    }

    /// The calendar order: earliest first — what a federation's event list shows, and what
    /// the events page opens on. (Undated last is the index's own test.)
    #[tokio::test]
    async fn date_asc_reads_like_a_calendar() {
        let (store, _dir) = store();
        for (name, day) in [("Late", "2026-09-20"), ("Early", "2026-09-01"), ("Middle", "2026-09-10")] {
            let mut body = new_event(name);
            body["schema"]["config"]["start_date"] = json!(day);
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(body)).await;
        }

        let (_, page) =
            call(&store, "GET", &format!("{EVENTS_PATH}?sort=date_asc"), Some("alice"), None).await;
        let names: Vec<_> = page["items"].as_array().unwrap().iter().map(|e| e["name"].clone()).collect();
        assert_eq!(names, vec![json!("Early"), json!("Middle"), json!("Late")]);
    }

    /// Narrowed by who organises it and by what kind of competition it is, on the server,
    /// so a page of "this club's races" is a page of them rather than a page of everything
    /// with this club's rows picked out.
    #[tokio::test]
    async fn the_list_narrows_by_organiser_and_format() {
        let (store, _dir) = store();
        let club = store.orgs.create("Club", crate::Visibility::Private, "alice").await.unwrap();
        let mut ours = String::new();
        for name in ["Ours", "Theirs"] {
            let (_, event) = call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event(name))).await;
            if name == "Ours" {
                ours = event["id"].as_str().unwrap().to_owned();
            }
        }
        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{ours}/org_grants"),
            Some("alice"),
            Some(json!({ "org_id": club.id, "min_org_role": "member", "event_role": "viewer" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (_, by_org) = call(
            &store,
            "GET",
            &format!("{EVENTS_PATH}?orgs={},somebody-else", club.id),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(by_org["total"], 1);
        assert_eq!(by_org["items"][0]["name"], "Ours");

        let (_, individual) =
            call(&store, "GET", &format!("{EVENTS_PATH}?formats=multiday"), Some("alice"), None).await;
        assert_eq!(individual["total"], 2);
        let (_, another) =
            call(&store, "GET", &format!("{EVENTS_PATH}?formats=another"), Some("alice"), None).await;
        assert_eq!(another["total"], 0);
    }

    /// Narrowing happens on the server too, or paging would page the wrong list — the
    /// second page of "everything" is not the second page of "March".
    #[tokio::test]
    async fn the_list_is_narrowed_by_the_server() {
        let (store, _dir) = store();
        for name in ["Spring Cup", "Autumn Cup", "Night League"] {
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event(name))).await;
        }

        let (_, matching) =
            call(&store, "GET", &format!("{EVENTS_PATH}?q=cup"), Some("alice"), None).await;
        assert_eq!(matching["total"], 2, "case-insensitive, over the name");

        // The slug as well, which is what somebody was sent in a link.
        let (_, by_slug) =
            call(&store, "GET", &format!("{EVENTS_PATH}?q=night-league"), Some("alice"), None).await;
        assert_eq!(by_slug["total"], 1);

        let (_, none) =
            call(&store, "GET", &format!("{EVENTS_PATH}?q=marathon"), Some("alice"), None).await;
        assert_eq!(none["total"], 0);
        assert_eq!(none["items"].as_array().unwrap().len(), 0);

        // Every event here is dated 2026-08-15 by `new_event`.
        let (_, in_range) = call(
            &store,
            "GET",
            &format!("{EVENTS_PATH}?from=2026-08-01&to=2026-08-31"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(in_range["total"], 3);
        let (_, out_of_range) = call(
            &store,
            "GET",
            &format!("{EVENTS_PATH}?from=2026-09-01"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(out_of_range["total"], 0, "a race outside the window is outside it");
    }

    /// The public directory answers the same questions the signed-in list does, off the same
    /// index — and still answers a bare request with a bare array.
    #[tokio::test]
    async fn the_public_directory_can_be_narrowed_and_paged() {
        let (store, _dir) = store();
        let mut published = Vec::new();
        for name in ["Spring Cup", "Autumn Cup", "Night League"] {
            let (_, made) =
                call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event(name))).await;
            let id = made["id"].as_str().unwrap().to_owned();
            call(
                &store,
                "PUT",
                &format!("{EVENTS_PATH}/{id}/visibility"),
                Some("alice"),
                Some(json!({ "visibility": "public" })),
            )
            .await;
            published.push(id);
        }
        // One left private, which a directory must never show.
        call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Secret"))).await;
        // Builds the index, which the public route uses only once it exists.
        call(&store, "GET", &format!("{EVENTS_PATH}?limit=50"), Some("alice"), None).await;

        let path = crate::api::PUBLIC_EVENTS_PATH;

        // Signed out, and the old shape for a caller that asks for nothing.
        let (status, listed) = call(&store, "GET", path, None, None).await;
        assert_eq!(status, StatusCode::OK, "no account needed");
        let rows = listed.as_array().unwrap_or_else(|| panic!("not an array: {listed}"));
        assert_eq!(rows.len(), 3, "the three published ones, and not the private one");

        // And the paged shape, narrowed, for a caller that does.
        let (_, page) = call(&store, "GET", &format!("{path}?q=cup"), None, None).await;
        assert_eq!(page["total"], 2, "narrowed the same way the signed-in list is");
        let (_, first) = call(&store, "GET", &format!("{path}?limit=1"), None, None).await;
        assert_eq!(first["items"].as_array().unwrap().len(), 1);
        assert_eq!(first["total"], 3);

        // The smaller shape: a directory carries no membership roll.
        assert!(rows[0].get("members").is_none(), "{}", rows[0]);
    }

    /// **"My races" is the races somebody has a part in**, not every one they may see: their
    /// own, and their organisations' — a public race of strangers is in the calendar and not
    /// in this list.
    #[tokio::test]
    async fn involved_narrows_the_list_to_ones_own_and_ones_organisations() {
        let (store, _dir) = store();
        let public = async |who: &str, name: &str| {
            let (_, made) = call(&store, "POST", EVENTS_PATH, Some(who), Some(new_event(name))).await;
            let id = made["id"].as_str().unwrap().to_owned();
            call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/visibility"), Some(who), Some(json!({ "visibility": "public" }))).await;
            id
        };
        public("alice", "Alice's Cup").await;
        let clubs = public("carol", "The club's race").await;
        public("dave", "A stranger's race").await;
        // Bob is in Carol's club, which holds a grant on her race.
        let club = store.orgs.create("Carol's club", crate::org::Visibility::Public, "carol").await.unwrap();
        store.orgs.set_member(&club.id, "bob", crate::org::OrgRole::Member).await.unwrap();
        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{clubs}/org_grants"),
            Some("carol"),
            Some(json!({ "org_id": club.id, "min_org_role": "member", "event_role": "viewer" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "the grant");
        let names = async |who: &str, path: &str| -> Vec<String> {
            let (_, listed) = call(&store, "GET", path, Some(who), None).await;
            let mut names: Vec<String> = listed["items"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect();
            names.sort();
            names
        };
        let all = format!("{EVENTS_PATH}?limit=50");
        let mine = format!("{EVENTS_PATH}?limit=50&involved=true");
        assert_eq!(names("bob", &all).await.len(), 3, "every public race is his to see");
        assert_eq!(names("bob", &mine).await, ["The club's race"], "his club's alone is his");
        assert_eq!(names("alice", &mine).await, ["Alice's Cup"]);
        assert_eq!(names("erin", &mine).await, Vec::<String>::new(), "somebody with no part in any");
    }

    /// **A testers' race is in no list but theirs** (`crate::testers`), whatever its visibility,
    /// and opens by its link as it did.
    #[tokio::test]
    async fn a_testers_race_is_listed_for_the_testers_alone() {
        let (store, _dir) = store();
        let public = async |who: &str, name: &str| {
            let (_, made) = call(&store, "POST", EVENTS_PATH, Some(who), Some(new_event(name))).await;
            let id = made["id"].as_str().unwrap().to_owned();
            call(&store, "PUT", &format!("{EVENTS_PATH}/{id}/visibility"), Some(who), Some(json!({ "visibility": "public" }))).await;
            id
        };
        public("alice", "Spring Cup").await;
        let theirs = public("tina", "Trying things").await;
        let mut club = store.orgs.create("Play testers", crate::org::Visibility::Public, "tina").await.unwrap();
        store.orgs.set_member(&club.id, "tom", crate::org::OrgRole::Member).await.unwrap();
        let names = async |who: Option<&str>, path: &str| -> Vec<String> {
            let (_, listed) = call(&store, "GET", path, who, None).await;
            let rows = listed.get("items").cloned().unwrap_or(listed);
            let mut names: Vec<String> = rows.as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect();
            names.sort();
            names
        };
        let mine = format!("{EVENTS_PATH}?limit=50");
        let directory = crate::api::PUBLIC_EVENTS_PATH;
        assert_eq!(names(Some("alice"), &mine).await.len(), 2, "until it is marked, a public race is everybody's to see");

        club = store.orgs.set_testers(&club.id, true).await.unwrap();
        assert!(club.testers);
        assert_eq!(names(None, directory).await, ["Spring Cup"]);
        assert_eq!(names(None, &format!("{directory}?limit=10")).await, ["Spring Cup"]);
        assert_eq!(names(Some("alice"), &mine).await, ["Spring Cup"]);
        assert_eq!(names(Some("tina"), &mine).await, ["Spring Cup", "Trying things"]);
        assert_eq!(names(Some("tom"), &mine).await, ["Spring Cup", "Trying things"], "another tester sees it");
        assert!(store.orgs.list_public().await.unwrap().is_empty(), "nor is the organisation in a directory");
        // By its link it is the public race it was.
        let (status, _) = call(&store, "GET", &format!("{EVENTS_PATH}/{theirs}/public"), None, None).await;
        assert_eq!(status, StatusCode::OK);

        // **What they make after the mark deletes itself**, seven days after its last change;
        // what was there before is only hidden, and nobody else's race is touched.
        let (_, made) = call(&store, "POST", EVENTS_PATH, Some("tom"), Some(new_event("Made as a tester"))).await;
        let later = made["id"].as_str().unwrap().to_owned();
        let in_days = |n: i64| chrono::Utc::now() + chrono::Duration::days(n);
        assert_eq!(crate::testers::sweep_at(&store, in_days(6)).await.unwrap(), 0, "not before its seven days");
        assert_eq!(crate::testers::sweep_at(&store, in_days(8)).await.unwrap(), 1);
        assert!(store.events.get(&later).await.unwrap().is_none(), "gone from the races");
        assert!(store.events.get(&theirs).await.unwrap().is_some(), "one from before the mark stays");
        assert_eq!(crate::bin::restore(&store, &later, "tom").await.unwrap().name, "Made as a tester", "and it is in the bin, to take back");

        store.orgs.set_testers(&club.id, false).await.unwrap();
        assert_eq!(names(None, directory).await, ["Spring Cup", "Trying things"]);
        assert_eq!(crate::testers::sweep_at(&store, in_days(30)).await.unwrap(), 0, "unmarked, nothing deletes itself");
    }

    /// A client built before paging asks with a bare query string, and must get back what
    /// it always got: an array, not an object with the array inside it.
    ///
    /// The two ends of this API are not deployed together — a laptop in a field runs the
    /// release it last took — so this is not a transitional nicety. Without it, upgrading
    /// the cloud breaks the events list of every machine that has not updated yet, which is
    /// the screen somebody reaches for the race they are about to run.
    #[tokio::test]
    async fn a_client_from_before_paging_still_gets_an_array() {
        let (store, _dir) = store();
        for n in 0..3 {
            call(
                &store,
                "POST",
                EVENTS_PATH,
                Some("alice"),
                Some(new_event(&format!("Race {n}"))),
            )
            .await;
        }

        let (status, answer) = call(&store, "GET", EVENTS_PATH, Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        let listed = answer.as_array().unwrap_or_else(|| panic!("not an array: {answer}"));
        assert_eq!(listed.len(), 3, "everything it may see, unpaged");
        assert!(listed[0]["name"].is_string(), "and the rows it expects: {answer}");

        // Any parameter at all is a caller that has understood the new route, and gets the
        // new shape — including one that only narrows, which must not be answered with the
        // whole unfiltered list.
        for query in ["limit=2", "q=race", "sort=date", "offset=0"] {
            let (_, page) =
                call(&store, "GET", &format!("{EVENTS_PATH}?{query}"), Some("alice"), None).await;
            assert!(page["items"].is_array(), "{query} should be paged: {page}");
            assert_eq!(page["total"], 3, "{query}");
        }
    }

    /// The two parameters that are **enums on the wire**, which is a different code path
    /// through the query-string extractor than the strings and numbers beside them: a
    /// value it cannot deserialise rejects the whole request, so the list would 400 rather
    /// than ignore one filter. Both chips on the page send these.
    #[tokio::test]
    async fn the_enum_parameters_survive_the_query_string() {
        let (store, _dir) = store();
        call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Private race"))).await;
        let (_, created) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Open race"))).await;
        let open_id = created["id"].as_str().unwrap().to_owned();
        let (status, open) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{open_id}/visibility"),
            Some("alice"),
            Some(json!({ "visibility": "public" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{open}");
        assert_eq!(open["visibility"], "public", "{open}");

        for (query, expected) in [("visibility=public", 1), ("visibility=private", 1)] {
            let (status, page) =
                call(&store, "GET", &format!("{EVENTS_PATH}?{query}"), Some("alice"), None).await;
            assert_eq!(status, StatusCode::OK, "{query} was refused: {page}");
            assert_eq!(page["total"], expected, "{query}");
        }

        for sort in ["recent", "date"] {
            let (status, page) =
                call(&store, "GET", &format!("{EVENTS_PATH}?sort={sort}"), Some("alice"), None)
                    .await;
            assert_eq!(status, StatusCode::OK, "sort={sort} was refused: {page}");
            assert_eq!(page["total"], 2, "sort={sort}");
        }

        // Every control on the page at once, which is what a shared link carries.
        let (status, page) = call(
            &store,
            "GET",
            &format!("{EVENTS_PATH}?q=race&visibility=public&sort=date&from=2026-01-01&to=2026-12-31&limit=5"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], 1);
    }

    /// A star lifts a race out of a page nobody would have reached. This is the thing a
    /// browser-side favourite stopped being able to do the moment the server paged.
    #[tokio::test]
    #[ignore = "favourites are switched off in the list for now — see list_events"]
    async fn a_starred_race_leads_the_first_page() {
        let (store, _dir) = store();
        let mut ids = Vec::new();
        for n in 0..6 {
            let (_, body) = call(
                &store,
                "POST",
                EVENTS_PATH,
                Some("alice"),
                Some(new_event(&format!("Race {n}"))),
            )
            .await;
            ids.push(body["id"].as_str().unwrap().to_owned());
        }
        let oldest = ids[0].clone();

        let (status, held) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{oldest}/favourite"),
            Some("alice"),
            Some(json!({ "starred": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(held.as_array().unwrap().len(), 1);

        let (_, page) =
            call(&store, "GET", &format!("{EVENTS_PATH}?limit=2"), Some("alice"), None).await;
        assert_eq!(page["items"][0]["id"], oldest, "starred first despite being the oldest");
        assert_eq!(page["total"], 6, "a star is not a filter");

        // And it is the account's, not the browser's — the whole reason it moved here.
        let (_, listed) =
            call(&store, "GET", crate::api::FAVOURITE_EVENTS_PATH, Some("alice"), None).await;
        assert_eq!(listed.as_array().unwrap(), &[serde_json::Value::from(oldest.clone())]);
        let (_, others) =
            call(&store, "GET", crate::api::FAVOURITE_EVENTS_PATH, Some("bob"), None).await;
        assert_eq!(others.as_array().unwrap().len(), 0, "and nobody else's");

        // Unstarring puts it back where it belongs.
        call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{oldest}/favourite"),
            Some("alice"),
            Some(json!({ "starred": false })),
        )
        .await;
        let (_, page) =
            call(&store, "GET", &format!("{EVENTS_PATH}?limit=2"), Some("alice"), None).await;
        assert_ne!(page["items"][0]["id"], oldest);
    }

    /// A deployment whose events predate the index gets one built on the first listing —
    /// no migration to run, and nothing missing while it has not been run.
    ///
    /// Written straight into the store, which is exactly the situation: documents that
    /// exist without ever having gone through a write path that indexes them.
    #[tokio::test]
    async fn a_deployment_with_no_index_builds_one_and_lists_everything() {
        let (store, _dir) = store();
        let core = store.events.core_handle_ref();
        for n in 0..3 {
            let event = crate::event::Event::new_owned_by(format!("Old {n}"), "alice");
            core.set_untracked(crate::event::EVENTS_NAMESPACE, &event.id, &event).await.unwrap();
        }
        assert!(!crate::event_index::is_built(core).await.unwrap(), "nothing has indexed them");

        // Asked as a page, so `total` is the assertion — the index is what answers it.
        let (status, page) =
            call(&store, "GET", &format!("{EVENTS_PATH}?limit=50"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 3, "every one of them, on the first listing");
        assert!(crate::event_index::is_built(core).await.unwrap(), "and it says so");

        // The sentinel is what makes that claim safe. A later write must not be able to
        // leave a one-entry index that reads as complete.
        let (_, created) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("New"))).await;
        assert!(created["id"].is_string());
        let (_, page) =
            call(&store, "GET", &format!("{EVENTS_PATH}?limit=50"), Some("alice"), None).await;
        assert_eq!(page["total"], 4);
    }

    #[tokio::test]
    async fn create_then_list_shows_owner_role() {
        let (store, _dir) = store();
        let (status, created) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created["role"], "owner");
        assert_eq!(created["name"], "Cup");

        let (status, listed) = call(&store, "GET", EVENTS_PATH, Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["role"], "owner");
    }

    #[tokio::test]
    async fn events_are_not_visible_to_non_members() {
        let (store, _dir) = store();
        let (_, created) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        let id = created["id"].as_str().unwrap().to_owned();

        // Bob's list is empty, and fetching Alice's event reads as "not found" rather
        // than "forbidden" so its existence is not disclosed.
        let (_, listed) = call(&store, "GET", EVENTS_PATH, Some("bob"), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);

        let (status, _) =
            call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn viewer_cannot_rename_but_manager_can() {
        let (store, _dir) = store();
        let (_, created) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        let id = created["id"].as_str().unwrap().to_owned();

        // Alice grants Bob a viewer role.
        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "viewer" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // A viewer can read but not rename.
        let (status, _) =
            call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call(
            &store,
            "PATCH",
            &format!("{EVENTS_PATH}/{id}"),
            Some("bob"),
            Some(new_event("Hijacked")),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Promoted to manager, the same request succeeds.
        call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;
        let (status, renamed) = call(
            &store,
            "PATCH",
            &format!("{EVENTS_PATH}/{id}"),
            Some("bob"),
            Some(new_event("Renamed")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(renamed["name"], "Renamed");
    }

    #[tokio::test]
    async fn only_owners_administer_membership_and_deletion() {
        let (store, _dir) = store();
        let (_, created) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        let id = created["id"].as_str().unwrap().to_owned();

        call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;

        // A manager may run the event but not grant roles or delete it.
        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/carol"),
            Some("bob"),
            Some(json!({ "role": "owner" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, _) =
            call(&store, "DELETE", &format!("{EVENTS_PATH}/{id}"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // The owner can.
        let (status, _) =
            call(&store, "DELETE", &format!("{EVENTS_PATH}/{id}"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, listed) = call(&store, "GET", EVENTS_PATH, Some("alice"), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);
    }

    /// The machine's own identity, as a venue machine installs it.
    async fn with_operator(store: &Arc<Services>) -> Arc<crate::LocalOperator> {
        Arc::new(
            crate::LocalOperator::load_or_create(&store.events.core_handle())
                .await
                .unwrap(),
        )
    }

    /// As `call`, with no token and a stated peer address — which is the whole question
    /// for the machine's own identity.
    async fn call_from(
        store: &Arc<Services>,
        operator: Arc<crate::LocalOperator>,
        peer: &str,
        method: &str,
        uri: &str,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        call_from_with(store, operator, peer, None, method, uri, body).await
    }

    async fn call_from_with(
        store: &Arc<Services>,
        operator: Arc<crate::LocalOperator>,
        peer: &str,
        token: Option<&str>,
        method: &str,
        uri: &str,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let router = attach_events(http::router(), store.clone());
        let app = http::attach_auth_with_operator(
            router,
            Arc::new(verifier_with_test_key()),
            crate::SuperAdmins::default(),
            Some(store.clone()),
            Some(operator),
        );

        let mut req = Request::builder().method(method).uri(uri);
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        if let Some(token) = token {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let mut req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        // What axum's `into_make_service_with_connect_info` puts there for a real
        // connection, which is the only thing the check may read: a header would be the
        // client telling us where it is, and any client can say "loopback".
        req.extensions_mut().insert(axum::extract::ConnectInfo(
            peer.parse::<std::net::SocketAddr>().unwrap(),
        ));

        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, value)
    }

    /// The point of the whole thing: a laptop in a wood, nobody signed in, an event to
    /// run anyway.
    #[tokio::test]
    async fn this_machine_can_create_an_event_with_nobody_signed_in() {
        let (store, _dir) = store();
        let operator = with_operator(&store).await;

        let (status, body) = call_from(
            &store,
            operator.clone(),
            "127.0.0.1:51000",
            "POST",
            EVENTS_PATH,
            Some(new_event_with("Club night", json!({ "local_only": true }))),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["local_only"], true);
        // Owned by the machine, so RBAC treats it like any other owner from here on.
        assert_eq!(body["role"], "owner");
        assert!(
            operator.uid.starts_with(crate::local_operator::UID_PREFIX),
            "the uid says what kind of identity it is: {}",
            operator.uid
        );
    }

    /// The line that makes the above safe. steel_app binds every interface so helpers can
    /// reach it, and an unauthenticated request from the venue's wifi must never be the
    /// machine's operator — that would hand an owner to everybody on the network.
    #[tokio::test]
    async fn somebody_else_on_the_network_is_still_nobody() {
        let (store, _dir) = store();
        let operator = with_operator(&store).await;

        let (status, _) = call_from(
            &store,
            operator,
            "192.168.1.44:51000",
            "POST",
            EVENTS_PATH,
            Some(new_event_with("Not yours", json!({ "local_only": true }))),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    /// The finish laptop hours into a forest: its operator's account token lapsed and cannot
    /// be renewed. From the machine's own keyboard it is still that person; from the venue's
    /// wifi, and on the cloud, it is a lapsed token.
    #[tokio::test]
    async fn a_lapsed_account_token_still_works_at_the_machines_own_keyboard() {
        let (store, _dir) = store();
        let operator = with_operator(&store).await;
        let now = jsonwebtoken::get_current_timestamp();
        let lapsed = mint(&json!({
            "sub": "alice", "aud": PROJECT, "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 4 * 3600, "exp": now - 3 * 3600, "auth_time": now - 4 * 3600,
        }));
        let (status, body) = call_from_with(
            &store, operator.clone(), "127.0.0.1:51000", Some(&lapsed), "POST", EVENTS_PATH, Some(new_event("Forest")),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["role"], "owner", "as alice, not as the machine");

        let (status, _) =
            call_from_with(&store, operator, "192.168.1.44:51000", Some(&lapsed), "GET", EVENTS_PATH, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // The cloud installs no machine identity, so it has no keyboard to trust.
        let app = http::attach_auth_with_operator(
            attach_events(http::router(), store.clone()),
            Arc::new(verifier_with_test_key()),
            crate::SuperAdmins::default(),
            Some(store.clone()),
            None,
        );
        let mut req = Request::builder()
            .uri(EVENTS_PATH)
            .header("authorization", format!("Bearer {lapsed}"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(axum::extract::ConnectInfo("127.0.0.1:51000".parse::<std::net::SocketAddr>().unwrap()));
        assert_eq!(app.oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    /// And a server that never installed one — the cloud — is unchanged: no token is
    /// still no entry, wherever the request came from.
    #[tokio::test]
    async fn a_server_with_no_machine_identity_still_requires_a_token() {
        let (store, _dir) = store();
        let (status, _) = call(&store, "POST", EVENTS_PATH, None, Some(new_event("x"))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    /// The list is ordered by what somebody last worked on, not by name — which is the
    /// whole point: the race being run should be at the top, and it is rarely the one
    /// whose name sorts first.
    #[tokio::test]
    async fn events_are_listed_most_recently_worked_on_first() {
        let (store, _dir) = store();
        for name in ["Alpha", "Bravo", "Charlie"] {
            let (status, _) = call(
                &store,
                "POST",
                EVENTS_PATH,
                Some("owner"),
                Some(new_event(name)),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED);
        }

        // Created newest-last, so by creation alone the order is Charlie, Bravo, Alpha —
        // which is already not alphabetical, and is what the list should show.
        let (_, listed) = call(&store, "GET", EVENTS_PATH, Some("owner"), None).await;
        let names: Vec<&str> =
            listed.as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Charlie", "Bravo", "Alpha"], "newest first");

        // Opening one counts. The oldest event, merely *read*, goes to the top — which is
        // the half a write-only record could never see.
        let alpha_id = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "Alpha")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _) =
            call(&store, "GET", &format!("{EVENTS_PATH}/{alpha_id}"), Some("owner"), None).await;
        assert_eq!(status, StatusCode::OK);

        let (_, listed_after_open) = call(&store, "GET", EVENTS_PATH, Some("owner"), None).await;
        let names: Vec<&str> = listed_after_open
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Alpha", "Charlie", "Bravo"], "opening it is enough");

        // Now work on the oldest one. It goes to the top, which nothing about its name or
        // its creation would have done.
        let alpha = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "Alpha")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        crate::activity::touch(store.events.core_handle_ref(), &alpha).await.unwrap();

        let (_, listed) = call(&store, "GET", EVENTS_PATH, Some("owner"), None).await;
        let names: Vec<&str> =
            listed.as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Alpha", "Charlie", "Bravo"], "the one just worked on leads");

        // And the list says when, so an interface can show it.
        let alpha_row = listed.as_array().unwrap().first().unwrap();
        assert!(!alpha_row["touched_at"].as_str().unwrap().is_empty());
        assert!(!alpha_row["created_at"].as_str().unwrap().is_empty());
    }

    /// Which round the finish is feeding is a decision, said once, and every card read
    /// afterwards carries it. The alternative — working it out from timestamps later — is
    /// guessing at a fact somebody already knew.
    #[tokio::test]
    async fn card_reads_are_stamped_with_the_round_the_finish_is_on() {
        let (store, _dir) = store();
        let (_, event) = call(
            &store,
            "POST",
            EVENTS_PATH,
            Some("owner"),
            Some(new_event("Micro")),
        )
        .await;
        let id = event["id"].as_str().unwrap().to_owned();
        // Open by default: a new event is not one nobody can read a card into.
        assert_eq!(event["accepting_readouts"], true);
        assert!(event["active_stage"].is_null());

        let (status, body) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/readouts_into"),
            Some("owner"),
            Some(json!({ "active_stage": "qualification", "accepting_readouts": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["active_stage"], "qualification");
    }

    /// Closing the finish is refused rather than silently dropped: the machine at the
    /// finish has to be able to tell "we are not taking cards" from "the card did not
    /// read".
    #[tokio::test]
    async fn a_closed_finish_refuses_card_reads() {
        let (store, _dir) = store();
        let (_, event) = call(
            &store,
            "POST",
            EVENTS_PATH,
            Some("owner"),
            Some(new_event("Micro")),
        )
        .await;
        let id = event["id"].as_str().unwrap().to_owned();

        // The readouts route lives in its own module, so this one is assembled with both
        // — the point being tested is that closing the finish through one route is
        // honoured by the other.
        let with_readouts = |services: Arc<Services>| {
            let router = crate::readout_http::attach_readouts(
                attach_events(http::router(), services.clone()),
                services.clone(),
            );
            http::attach_auth(
                router,
                Arc::new(verifier_with_test_key()),
                crate::SuperAdmins::default(),
                Some(services),
            )
        };
        let post_card = async |services: Arc<Services>| {
            let body = json!({
                "readouts": [{
                    "id": "a".repeat(32),
                    "card_number": "1001",
                    "punches": [{ "control": "START", "timestamp": 36000 }]
                }]
            });
            let req = Request::builder()
                .method("POST")
                .uri(format!("{EVENTS_PATH}/{id}/readouts"))
                .header("authorization", format!("Bearer {}", token_for("owner")))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            with_readouts(services).oneshot(req).await.unwrap().status()
        };

        assert_eq!(post_card(store.clone()).await, StatusCode::OK, "open by default");

        call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/readouts_into"),
            Some("owner"),
            Some(json!({ "accepting_readouts": false })),
        )
        .await;

        assert_eq!(
            post_card(store.clone()).await,
            StatusCode::BAD_REQUEST,
            "and refused when closed"
        );
    }

    #[tokio::test]
    async fn an_event_can_be_kept_on_this_machine() {
        let (store, _dir) = store();
        let (status, body) = call(
            &store,
            "POST",
            EVENTS_PATH,
            Some("owner"),
            Some(new_event_with("Club night", json!({ "local_only": true }))),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["local_only"], true);
        // Private on creation, not merely refused later: the flag and the visibility are
        // one decision, and an event that was briefly public before somebody noticed is
        // an event that was in a directory.
        assert_eq!(body["visibility"], "private");
    }

    /// A manager sets the race's pages elsewhere; an empty one is removed, an unknown kind or
    /// an address that is not a web one is refused, and a viewer may not.
    #[tokio::test]
    async fn a_manager_links_the_race_to_its_pages_elsewhere() {
        let (store, _dir) = store();
        let (_, event) =
            call(&store, "POST", EVENTS_PATH, Some("owner"), Some(new_event("Salgó Kupa"))).await;
        let id = event["id"].as_str().unwrap();
        assert!(event.get("links").is_none(), "none until somebody sets one");
        let path = format!("{EVENTS_PATH}/{id}/links");

        let links = json!({ "links": {
            "livelox": " https://www.livelox.com/Events/Show/12345 ",
            "e_nevezes": "https://e-nevezes.hu/versenyek/2026/salgo",
            "mtfsz_admin": "",
        } });
        let (status, body) = call(&store, "PUT", &path, Some("owner"), Some(links)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["links"],
            json!({ "e_nevezes": "https://e-nevezes.hu/versenyek/2026/salgo",
                    "livelox": "https://www.livelox.com/Events/Show/12345" })
        );
        let (_, again) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("owner"), None).await;
        assert_eq!(again["links"], body["links"], "stored, not only answered");

        for bad in [json!({ "livelox": "javascript:alert(1)" }), json!({ "facebook": "https://x.hu" })] {
            let (status, body) = call(&store, "PUT", &path, Some("owner"), Some(json!({ "links": bad }))).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }

        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/manager"),
            Some("owner"),
            Some(json!({ "role": "viewer" })),
        )
        .await;
        assert!(status.is_success());
        let (status, _) = call(&store, "PUT", &path, Some("manager"), Some(json!({ "links": {} }))).await;
        // Refused as everywhere in this API: a 404, which says nothing about the race.
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (_, seen) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("manager"), None).await;
        assert_eq!(seen["links"]["livelox"], "https://www.livelox.com/Events/Show/12345");
    }

    /// An owner may turn a race into a demo and back; a manager may not.
    #[tokio::test]
    async fn an_owner_switches_a_race_to_a_demo_and_back() {
        let (store, _dir) = store();
        let (_, event) =
            call(&store, "POST", EVENTS_PATH, Some("owner"), Some(new_event("Sunday race"))).await;
        let id = event["id"].as_str().unwrap();
        assert_eq!(event["demo"], false);

        let (status, body) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/demo"),
            Some("owner"),
            Some(json!({ "demo": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["demo"], true);
        let (_, again) = call(&store, "GET", &format!("{EVENTS_PATH}/{id}"), Some("owner"), None).await;
        assert_eq!(again["demo"], true, "stored, not only answered");

        let (status, body) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/demo"),
            Some("owner"),
            Some(json!({ "demo": false })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["demo"], false);

        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/manager"),
            Some("owner"),
            Some(json!({ "role": "manager" })),
        )
        .await;
        assert!(status.is_success());
        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/demo"),
            Some("manager"),
            Some(json!({ "demo": true })),
        )
        .await;
        // Refused as everywhere in this API: a 404, which says nothing about the race.
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// A local event cannot be published. Visibility is a claim about a directory only
    /// the cloud serves, and this event is not going to the cloud.
    #[tokio::test]
    async fn a_local_event_cannot_be_published() {
        let (store, _dir) = store();
        let (_, event) = call(
            &store,
            "POST",
            EVENTS_PATH,
            Some("owner"),
            Some(new_event_with("Club night", json!({ "local_only": true }))),
        )
        .await;
        let id = event["id"].as_str().unwrap();

        let (status, body) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/visibility"),
            Some("owner"),
            Some(json!({ "visibility": "public" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }

    /// The cloud refuses to create one at all: an event marked to stay on one machine,
    /// created on the machine that is not one, is an event every venue's sync loop steps
    /// over and nobody ever reaches.
    #[tokio::test]
    async fn the_cloud_will_not_create_an_event_that_stays_on_one_machine() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("events.redb")).unwrap();
        let cloud = Services::shared_cloud(core);

        let (status, body) = call(
            &cloud,
            "POST",
            EVENTS_PATH,
            Some("owner"),
            Some(new_event_with("Club night", json!({ "local_only": true }))),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

        // The same event without the flag is ordinary and allowed, so the refusal is
        // about the flag rather than about the cloud refusing to create events.
        let (status, _) = call(
            &cloud,
            "POST",
            EVENTS_PATH,
            Some("owner"),
            Some(new_event("Club night")),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn last_owner_cannot_demote_themselves() {
        let (store, _dir) = store();
        let (_, created) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("Cup"))).await;
        let id = created["id"].as_str().unwrap().to_owned();

        let (status, _) = call(
            &store,
            "PUT",
            &format!("{EVENTS_PATH}/{id}/members/alice"),
            Some("alice"),
            Some(json!({ "role": "viewer" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Still an owner, so the event remains administrable.
        let (_, listed) = call(&store, "GET", EVENTS_PATH, Some("alice"), None).await;
        assert_eq!(listed[0]["role"], "owner");
    }

    #[tokio::test]
    async fn empty_event_name_is_rejected() {
        let (store, _dir) = store();
        let (status, _) =
            call(&store, "POST", EVENTS_PATH, Some("alice"), Some(new_event("   "))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
