//! Taking an event onto this machine.
//!
//! A steel_app arrives at a venue knowing nothing. The event was created in the cloud,
//! and everything that makes this machine useful for it — running it, copying it,
//! applying changes on the spot — starts from the machine having the event *locally*:
//! [`crate::sync`] works through the events in this machine's own database, and a machine
//! whose database is empty syncs nothing however well it is configured.
//!
//! So there has to be one call that says "this machine works on that event", and this is
//! it. It fetches the event from the cloud with the caller's own token, stores it, and
//! from the next pass the sync loop treats it like any other: following the machine that
//! is running it, or running it once somebody claims it here.
//!
//! # Authorised by the cloud, not by this machine
//!
//! The check is the fetch. A local server has no membership records for an event it has
//! never seen — nothing to authorise against — so it asks the cloud *as the caller*, and
//! the cloud answers with the event only if that person has a role on it. Somebody who
//! cannot read the event in the cloud cannot pull it onto a laptop either, and this
//! machine did not have to be told the rules to enforce them.
//!
//! # It brings the event and its format, not the race
//!
//! The event document, and the code the event needs to be opened at all: a machine that
//! has the record of a race but not the plugin that race runs can show nothing, and the
//! only moment this is certain to have the internet is *now*, while the cloud is being
//! asked for the event. So the formats are fetched here too, and vouched for while there
//! is something to vouch — see [`crate::plugin_fetch`]. A format that could not be got is
//! reported rather than fatal: the event is on the machine either way, and the interface
//! can say which format is missing.
//!
//! Of the race's own records, only the event document is fetched. The competitors, the punches and the results
//! arrive afterwards through replication — a snapshot from the master, or from the cloud
//! copy — because that is the path that keeps a cursor and can resume. Downloading a
//! race's data here as well would be a second way to get the same documents, differing in
//! exactly the places nobody would think to test.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::Serialize;

use crate::api::EVENTS_PATH;
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::event::Event;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Suffix on an event's path: `POST {EVENTS_PATH}/{id}/join`.
pub const JOIN_SUFFIX: &str = "join";

/// Suffix on an event's path: `POST {EVENTS_PATH}/{id}/take`.
pub const TAKE_SUFFIX: &str = "take";

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_join(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(&format!("{EVENTS_PATH}/{{eid}}/{JOIN_SUFFIX}"), post(join_event))
        .route(&format!("{EVENTS_PATH}/{{eid}}/{TAKE_SUFFIX}"), post(take_event))
        .with_state(services);
    router.merge(routes)
}

/// What joining produced.
#[derive(Debug, Serialize)]
pub struct Joined {
    pub id: String,
    pub slug: String,
    pub name: String,
    /// False when this machine already had the event, so the interface can say "already
    /// here" rather than claiming to have fetched something.
    pub fetched: bool,
    /// What happened to the formats the event runs.
    pub plugins: crate::format_check::EnsureReport,
}

/// `POST {EVENTS_PATH}/{eid}/join` — put a cloud event onto this machine.
///
/// Only useful on a machine with a cloud configured, which is to say on steel_app. The
/// cloud itself answers "there is nowhere to fetch this from", because it is where events
/// come from.
async fn join_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    headers: axum::http::HeaderMap,
) -> ApiResult<(StatusCode, Json<Joined>)> {
    // Which clubs this person is in, while the cloud is there to say: a race that gives a
    // club's members a role is otherwise closed to them here. Before the early return, so a
    // second join refreshes it, and never fatal — the race is worth having without it.
    if let (Some(cloud), Some(token)) = (cloud_url(), bearer(&headers)) {
        match fetch_org_roles(&cloud, &token).await {
            Ok(roles) => {
                crate::cloud_org_roles::remember(services.events.core(), &claims.sub, &roles).await?;
            }
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "could not ask the cloud for club roles"),
        }
    }

    // Already here: joining twice is what a second person pressing the button looks like,
    // and re-fetching would overwrite a local copy that may be ahead of the cloud's.
    if let Some(event) = services.events.get(&eid).await? {
        // Still worth asking: the event may have gained a format since it was taken on, and
        // this machine may have been updated since it last looked.
        let plugins = crate::format_check::check_event(&event);
        return Ok((
            StatusCode::OK,
            Json(Joined {
                id: event.id,
                slug: event.slug,
                name: event.name,
                fetched: false,
                plugins,
            }),
        ));
    }

    let cloud = cloud_url().ok_or_else(|| {
        ApiError::BadRequest(
            "this machine has no cloud configured, so there is nowhere to take an event from"
                .into(),
        )
    })?;

    // The caller's own token, taken back off the request: the verifier proved it, and
    // forwarding it is what makes the cloud decide whether this person may have the
    // event. Minting a token of this machine's own would put every join under one
    // identity and lose exactly the check that matters.
    let token = bearer(&headers).ok_or(ApiError::Forbidden)?;
    let token = token.as_str();

    let event = fetch_event(&cloud, &eid, token)
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;

    let event = services.events.put(event, Actor::from_claims(&claims).context("event_join")).await?;

    tracing::info!(event = %event.slug, by = %claims.sub, "took an event onto this machine");

    // Whether this machine can actually open what it has just taken on. The event is here
    // either way — refusing to store it would leave somebody at a venue with nothing at all —
    // but the answer says plainly that the machine needs updating.
    let plugins = crate::format_check::check_event(&event);
    if !plugins.ready {
        tracing::warn!(
            event = %event.slug,
            "the event is here but this build does not carry a format it runs"
        );
    }

    Ok((
        StatusCode::CREATED,
        Json(Joined {
            id: event.id,
            slug: event.slug,
            name: event.name,
            fetched: true,
            plugins,
        }),
    ))
}

/// The cloud this machine syncs with, from the same place [`crate::sync`] reads it.
fn cloud_url() -> Option<String> {
    crate::cloud_choice::resolved()
}

/// The caller's own bearer token, taken back off the request.
fn bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_owned)
}

/// What `POST take` may say beyond "run it here".
#[derive(Debug, Default, serde::Deserialize)]
struct TakeBody {
    /// Take it off a machine that has gone quiet — `ClaimRequest::take_over`.
    #[serde(default)]
    take_over: bool,
}

/// `POST {EVENTS_PATH}/{eid}/take` — this machine starts running the race.
///
/// The other half of [`join_event`]. Joining puts the event on this machine; taking it
/// says this machine is the one everybody's changes go to from now on. They are separate
/// because a machine can perfectly well hold a copy of a race it is not running — that is
/// what every follower is — and because taking is the act with consequences for other
/// people.
///
/// # Why the machine claims for itself
///
/// The lease names an **instance**, and only this process knows which instance it is: a
/// page that made an id up would put the lease in the name of a machine that does not
/// exist, and this one would go on believing nobody had taken the race. So the identity
/// comes from here, and the page's part is only to ask.
///
/// The claim is made **at the cloud**, because that is where the lease everyone reads
/// lives, and with the *caller's* token rather than any credential of this machine's —
/// exactly as joining does. The cloud then decides whether this person may run this race,
/// which is the check that matters and the one a machine cannot make on its own behalf.
///
/// Nothing else has to happen here: the sync loop asks the cloud who holds the lease every
/// few seconds, sees its own name on it, and from that moment seeds this machine's copy,
/// replicates and heartbeats. That heartbeat also carries the machine's address on the
/// venue network, which is why this claim does not have to work it out.
async fn take_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult<Json<serde_json::Value>> {
    // Optional: a bare press of *Run it here* sends nothing.
    let body: TakeBody = if body.is_empty() {
        TakeBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::BadRequest(format!("bad request body: {e}")))?
    };
    // Held here first. A machine cannot run a race it does not have a copy of, and the
    // answer says which button to press rather than what is missing.
    let (event, role) = crate::events_http::authorize(&services, &eid, &claims)
        .await
        .map_err(|e| match e {
            ApiError::NotFound => ApiError::BadRequest(
                "this machine does not have that event yet — take it on first".into(),
            ),
            other => other,
        })?;
    // The same level the cloud's own claim route asks for: running the race redirects
    // everyone else's writes to one machine.
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    if event.local_only {
        return Err(ApiError::BadRequest(
            "this race lives only on this machine, so this machine is already the only \
             thing writing to it"
                .into(),
        ));
    }

    let cloud = cloud_url().ok_or_else(|| {
        ApiError::BadRequest(
            "this machine has no cloud configured, so there is no lease to take".into(),
        )
    })?;
    let token = bearer(&headers).ok_or(ApiError::Forbidden)?;

    let request = crate::master::ClaimRequest {
        instance_id: services.instance_id.clone(),
        // The same name the heartbeat that follows carries (`machine_name`), so the claim
        // never shows the machine's id for the seconds in between.
        instance_name: Some(crate::machine_name::machine_name(&services.instance_id)),
        lan_url: std::env::var("STEEL_LAN_URL").ok().filter(|u| !u.trim().is_empty()),
        ttl_seconds: Some(crate::master::BORROW_TTL_SECONDS),
        // A fresh claim takes the default; a person decides this one, from wherever they
        // are, and it is not this machine's to assert.
        accepts_cloud_changes: None,
        take_over: body.take_over,
    };

    let response = crate::http_client::client()
        .put(format!("{cloud}/api/events/{eid}/master"))
        .bearer_auth(&token)
        .json(&request)
        .send()
        .await
        .map_err(|e| ApiError::BadRequest(format!("could not reach the cloud: {e}")))?;

    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(match status.as_u16() {
            // Passed on rather than reworded: this one is "another machine is already
            // running this event", and it names which.
            409 => ApiError::Conflict(
                serde_json::from_str(&body)
                    .unwrap_or_else(|_| serde_json::json!({ "error": body })),
            ),
            403 => ApiError::Forbidden,
            // The cloud has never heard of this race. Said in those words because the
            // situation is real and the bare "not found" sends somebody looking for a
            // fault in the machine in front of them: an event created *on* a machine
            // lives in that machine's own database, and there is nothing at the cloud to
            // take a lease on. Nothing is wrong with the race — it is simply not a cloud
            // race, and this machine is already the only thing writing to it.
            404 => ApiError::BadRequest(
                "the cloud has never seen this race — it was created on a machine rather \
                 than in the cloud, so there is no lease to take and this machine is \
                 already the only one writing to it"
                    .into(),
            ),
            _ => ApiError::BadRequest(format!("the cloud would not hand over the race: {body}")),
        });
    }

    let granted: serde_json::Value =
        serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);

    // **Written into this machine's own store now, rather than on the next tick.**
    //
    // The claim is the cloud's to grant and it has just granted it, so waiting to be told
    // again by the sync loop is waiting to be told something already known. Until then this
    // machine answers *no* to "are you running this race" — which is what `adopt` exists to
    // prevent, and what left a machine that had just taken a race unable to write to it for
    // the length of a sync interval: its own screens read that no, sent their writes to the
    // deployment instead, and the deployment refused them because a machine held the lease.
    //
    // Best effort. The claim is granted either way, and the next tick adopts it again; a
    // machine that could not write this down is a machine a few seconds behind, not one
    // holding a race it does not know about.
    if let Some(info) = granted
        .get("master")
        .cloned()
        .and_then(|m| serde_json::from_value::<crate::api::MasterInfo>(m).ok())
        .filter(|info| info.instance_id == services.instance_id)
        && let Err(e) = services
            .master
            .adopt(&event.slug, &info, &Actor::from_claims(&claims))
            .await
    {
        tracing::warn!(
            event = %event.slug,
            "took the race but could not record the claim here; the next sync will: {e:#}"
        );
    }

    // **The copy, inside this request.** A fresh claim is `Lending`: nobody may write until
    // this machine has the race, and leaving that to the next sync pass left up to a sync
    // interval of empty screens and refused forms. Best effort: the loop retries it.
    let mut granted = granted;
    if let Some(epoch) = granted["master"]["epoch"].as_u64()
        && granted["master"]["phase"] == "lending"
    {
        let token_for_agent = token.clone();
        let mut agent = crate::master_agent::MasterAgent::new(
            crate::master_agent::HttpCloud::new(cloud.clone(), move || Some(token_for_agent.clone())),
            crate::master_agent::AgentIdentity {
                instance_id: services.instance_id.clone(),
                instance_name: request.instance_name.clone().unwrap_or_else(|| services.instance_id.clone()),
                lan_url: request.lan_url.clone(),
            },
        );
        match agent.finish_lending(&services, &event, epoch).await {
            Ok(_) => {
                if let Some(lease) = services.master.live(&event.slug).await.ok().flatten() {
                    granted["master"] = serde_json::to_value(crate::master_http::master_info(&lease))
                        .unwrap_or(serde_json::Value::Null);
                }
            }
            Err(e) => tracing::warn!(
                event = %event.slug,
                "took the race but could not copy it down yet; the next sync will: {e:#}"
            ),
        }
    }

    tracing::info!(
        event = %event.slug,
        instance = %services.instance_id,
        "this machine is now running the race"
    );
    Ok(Json(granted))
}

/// Fetches one event from the cloud, as the caller.
///
/// The caller's own token, deliberately: the cloud then applies its own membership rules,
/// so this route cannot be used to pull down an event the person asking has no role on.
/// The caller's clubs and their role in each, as the cloud has them.
async fn fetch_org_roles(
    cloud: &str,
    token: &str,
) -> anyhow::Result<std::collections::BTreeMap<String, crate::org::OrgRole>> {
    #[derive(serde::Deserialize)]
    struct Membership {
        id: String,
        role: crate::org::OrgRole,
    }
    let response = crate::http_client::client()
        .get(format!("{cloud}{}", crate::api::ORGS_PATH))
        .bearer_auth(token)
        .send()
        .await?;
    if !response.status().is_success() {
        anyhow::bail!("the cloud would not list our clubs ({})", response.status());
    }
    let clubs: Vec<Membership> = response.json().await?;
    Ok(clubs.into_iter().map(|club| (club.id, club.role)).collect())
}

async fn fetch_event(cloud: &str, event_id: &str, token: &str) -> anyhow::Result<Event> {
    let response = crate::http_client::client()
        .get(format!("{cloud}/api/events/{event_id}/document"))
        .bearer_auth(token)
        .send()
        .await?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        anyhow::bail!("the cloud would not give us that event ({status}): {body}");
    }
    Ok(response.json().await?)
}
