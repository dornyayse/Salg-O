//! The routes behind venue sign-in.
//!
//! Mounted by **steel_app only**. That is the whole security boundary of this feature and
//! it is a mounting decision rather than a check inside a handler, because a check can be
//! got wrong by a later edit and an unmounted route cannot be reached at all. A phrase
//! said across a car park is a credential on the venue's network; putting the same route
//! on the public internet would make it a credential there too.
//!
//! See [`crate::venue`] for what the phrase can and cannot do.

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
use crate::services::Services;
use crate::venue::{IssuedSession, VenueAccessView, VenueRole, VenueSession};

/// Suffix on an event's path: `{EVENTS_PATH}/{id}/venue`.
pub const VENUE_PATH_SUFFIX: &str = "venue";

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_venue(router: Router, services: Arc<Services>) -> Router {
    let ev = EVENTS_PATH;
    let routes = Router::new()
        .route(
            &format!("{ev}/{{eid}}/{VENUE_PATH_SUFFIX}"),
            get(read_access).put(set_access).delete(disable_access),
        )
        .route(
            &format!("{ev}/{{eid}}/{VENUE_PATH_SUFFIX}/people"),
            axum::routing::put(set_person),
        )
        .route(
            &format!("{ev}/{{eid}}/{VENUE_PATH_SUFFIX}/sessions"),
            axum::routing::put(set_session_role),
        )
        // The two routes here that take no token: what somebody with nothing can ask,
        // and how they get something.
        .route(&format!("{ev}/{{eid}}/{VENUE_PATH_SUFFIX}/sign-in"), post(sign_in))
        .route("/api/venue/events", get(open_events))
        .with_state(services);
    router.merge(routes)
}

/// What the master sees about venue access, plus who is signed in.
#[derive(Debug, Serialize)]
pub struct VenueState {
    #[serde(flatten)]
    pub access: Option<VenueAccessView>,
    pub sessions: Vec<VenueSession>,
    /// So the interface can say what it will refuse before somebody types it.
    pub min_passphrase: usize,
}

/// `GET {EVENTS_PATH}/{eid}/venue` — how this event lets people in, and who is in.
async fn read_access(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<VenueState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let access = services.venue.get(&event.slug).await?;
    Ok(Json(VenueState {
        access: access.as_ref().map(VenueAccessView::from),
        sessions: services.venue.sessions(&event.slug).await?,
        min_passphrase: crate::venue::MIN_PASSPHRASE,
    }))
}

/// Body of `PUT {EVENTS_PATH}/{eid}/venue`.
#[derive(Debug, Deserialize)]
pub struct SetAccessRequest {
    pub passphrase: String,
    /// What somebody gets whose name the master has not listed.
    pub default_role: VenueRole,
    /// How long a session lasts. Clamped to a day.
    #[serde(default)]
    pub session_hours: Option<u32>,
}

/// `PUT {EVENTS_PATH}/{eid}/venue` — set or change the phrase.
///
/// Manager and above. Changing it ends every session issued under the old one, which is
/// the only way to put somebody out who should not be in.
async fn set_access(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<SetAccessRequest>,
) -> ApiResult<Json<VenueState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    // A venue session must not be able to mint the terms of its own access — including
    // handing itself a better role than the one it was given.
    if crate::venue::is_venue_uid(&claims.sub) {
        return Err(ApiError::Forbidden);
    }

    services
        .venue
        .set_passphrase(
            &event.slug,
            &body.passphrase,
            body.default_role,
            body.session_hours,
            &claims.sub,
            &Actor::from_claims(&claims),
        )
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    read_access(State(services), AuthUser(claims), Path(eid)).await
}

/// `DELETE {EVENTS_PATH}/{eid}/venue` — stop letting people in this way.
async fn disable_access(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<VenueState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() || crate::venue::is_venue_uid(&claims.sub) {
        return Err(ApiError::Forbidden);
    }
    services.venue.disable(&event.slug, &Actor::from_claims(&claims)).await?;
    read_access(State(services), AuthUser(claims), Path(eid)).await
}

/// Body of `PUT {EVENTS_PATH}/{eid}/venue/people`.
#[derive(Debug, Deserialize)]
pub struct SetPersonRequest {
    pub name: String,
    /// `None` removes them from the list, so they take the default next time.
    #[serde(default)]
    pub role: Option<VenueRole>,
}

/// `PUT {EVENTS_PATH}/{eid}/venue/people` — give one person a role of their own.
///
/// Applies to their *next* sign-in and to the membership they already have, so promoting
/// somebody mid-race does not mean asking them to sign in again.
async fn set_person(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<SetPersonRequest>,
) -> ApiResult<Json<VenueState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() || crate::venue::is_venue_uid(&claims.sub) {
        return Err(ApiError::Forbidden);
    }

    services
        .venue
        .set_person(&event.slug, &body.name, body.role, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    // Somebody already signed in under that name keeps their session but takes the new
    // role at once: the alternative is telling a helper to sign in again in the middle of
    // a race because the organiser changed their mind about what they are doing. Roles go
    // by name, so this reaches *every* tag signed in under it — if two people are both
    // helping as "Anna", the organiser's decision was about the name they both gave.
    let mut uids = vec![crate::venue::venue_uid(&event.id, &body.name, "")];
    let wanted = crate::venue::venue_uid(&event.id, &body.name, "");
    for session in services.venue.sessions(&event.slug).await.unwrap_or_default() {
        if session.uid.starts_with(&format!("{wanted}#")) {
            uids.push(session.uid);
        }
    }
    let mut event = event;
    for uid in uids {
        match body.role {
            Some(role) => {
                event.members.insert(uid, role.as_role());
            }
            None => {
                event.members.remove(&uid);
            }
        }
    }
    services.events.put(event, Actor::from_claims(&claims).context("venue_person_role")).await?;

    read_access(State(services), AuthUser(claims), Path(eid)).await
}

/// Body of `PUT {EVENTS_PATH}/{eid}/venue/sessions`.
#[derive(Debug, Deserialize)]
pub struct SetSessionRoleRequest {
    /// The uid of the signed-in helper — `venue:{event}:{name}#{tag}`.
    pub uid: String,
    pub role: VenueRole,
}

/// `PUT {EVENTS_PATH}/{eid}/venue/sessions` — change what one signed-in helper may do.
///
/// By handle rather than by name, so `Anna#546` can be given the race without `Anna#213`
/// getting it too. Lasts for that sign-in; the roster is what outlives it.
async fn set_session_role(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<SetSessionRoleRequest>,
) -> ApiResult<Json<VenueState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() || crate::venue::is_venue_uid(&claims.sub) {
        return Err(ApiError::Forbidden);
    }
    // A uid carries the event it belongs to, so this cannot reach into another race even
    // if somebody sends one from a different event.
    if !body.uid.starts_with(&format!("venue:{}:", event.id)) {
        return Err(ApiError::BadRequest("that helper is not on this event".into()));
    }

    services
        .venue
        .set_session_role(&event.slug, &body.uid, body.role, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let mut event = event;
    event.members.insert(body.uid, body.role.as_role());
    services.events.put(event, Actor::from_claims(&claims).context("venue_session_role")).await?;

    read_access(State(services), AuthUser(claims), Path(eid)).await
}

/// One event somebody at the venue may sign in to.
#[derive(Debug, Serialize)]
pub struct OpenEvent {
    pub id: String,
    pub name: String,
}

/// `GET /api/venue/events` — the events on this machine that are letting people in.
///
/// Unauthenticated, and a deliberate disclosure: it names events whose organiser has
/// explicitly turned venue sign-in on, on a machine reachable only from the venue's own
/// network. The alternative is asking a helper to type a thirty-two character id read
/// aloud across a car park, which is the kind of step that ends with the phrase being
/// written on a whiteboard instead.
///
/// An event with no phrase set is not listed, so this says nothing about a machine whose
/// organiser has not opted in.
async fn open_events(State(services): State<Arc<Services>>) -> ApiResult<Json<Vec<OpenEvent>>> {
    let mut out = Vec::new();
    for event in services.events.list().await? {
        if services.venue.get(&event.slug).await?.is_some() {
            out.push(OpenEvent { id: event.id, name: event.name });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(out))
}

/// Body of `POST {EVENTS_PATH}/{eid}/venue/sign-in`.
#[derive(Debug, Deserialize)]
pub struct SignInRequest {
    /// What to call this person in the race's own history.
    pub name: String,
    pub passphrase: String,
}

/// `POST {EVENTS_PATH}/{eid}/venue/sign-in` — a name and the phrase, no account.
///
/// Unauthenticated, necessarily: this is how somebody with nothing gets something. The
/// event is addressed by id, so it tells nobody which events exist — a wrong id and a
/// wrong phrase are the same answer.
async fn sign_in(
    State(services): State<Arc<Services>>,
    Path(eid): Path<String>,
    parts: axum::http::request::Parts,
    Json(body): Json<SignInRequest>,
) -> ApiResult<Json<IssuedSession>> {
    // Ten wrong phrases from one device and it is out for ten minutes, whatever it then says.
    let who = crate::rate_limit::address_of(&parts.headers, &parts.extensions);
    crate::rate_limit::VENUE_PASSPHRASE.admit(&who)?;
    // Deliberately not `authorize`: there is no caller yet. The event is looked up
    // directly, and a missing one is answered exactly like a wrong phrase.
    let Some(event) = services.events.get(&eid).await? else {
        return Err(ApiError::BadRequest(
            "that passphrase is not right for this event".into(),
        ));
    };

    let issued = services
        .venue
        .sign_in(
            &event.slug,
            &event.id,
            &body.name,
            &body.passphrase,
            &Actor::system(),
        )
        .await
        .map_err(|e| {
            crate::rate_limit::VENUE_PASSPHRASE.strike(&who, &format!("{eid}|{}", body.passphrase));
            ApiError::BadRequest(e.to_string())
        })?;
    crate::rate_limit::VENUE_PASSPHRASE.cleared(&who);

    // The role is carried by ordinary event membership, so every check downstream — who
    // may write, who may see a collection, what the audit trail records — works on a
    // venue helper without knowing there is such a thing.
    let mut event = event;
    event.members.insert(issued.uid.clone(), issued.role.as_role());
    services.events.put(event, Actor::system().context("venue_sign_in")).await?;

    Ok(Json(issued))
}

#[cfg(test)]
mod tests {
    use crate::api::EVENTS_PATH;
    use crate::master_http::tests::{req, ready_event, services_named};
    use axum::http::StatusCode;
    use serde_json::json;

    /// An event whose master has opened venue sign-in, and the phrase.
    async fn opened() -> (std::sync::Arc<crate::Services>, String, tempfile::TempDir) {
        let (services, dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        let (status, state) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/venue"),
            Some("alice"),
            Some(json!({ "passphrase": "green field cup", "default_role": "timekeeper" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {state}");
        (services, eid, dir)
    }

    #[tokio::test]
    async fn a_helper_signs_in_with_a_name_and_the_phrase_and_can_work() {
        let (services, eid, _dir) = opened().await;

        let (status, session) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/venue/sign-in"),
            None,
            Some(json!({ "name": "Béla", "passphrase": "green field cup" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {session}");
        assert_eq!(session["role"], "timekeeper");
        let token = session["token"].as_str().unwrap().to_owned();

        // That token is an ordinary caller everywhere else: the event reads, and the
        // writes a timekeeper is allowed.
        let (status, event) = req_with_token(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}"),
            &token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {event}");
        assert_eq!(event["role"], "timekeeper");

        let (status, _) = req_with_token(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            &token,
            Some(json!({ "readouts": [
                { "id": "r-venue", "card_number": "123456", "punches": [] }
            ] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "recording is what a helper is for");
    }

    #[tokio::test]
    async fn the_master_can_give_one_person_a_role_and_it_takes_effect_at_once() {
        let (services, eid, _dir) = opened().await;
        let (_, session) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/venue/sign-in"),
            None,
            Some(json!({ "name": "Anna", "passphrase": "green field cup" })),
        )
        .await;
        let token = session["token"].as_str().unwrap().to_owned();

        // A timekeeper may not draw a start list.
        let (before, _) = req_with_token(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/venue"),
            &token,
            None,
        )
        .await;
        assert_eq!(before, StatusCode::NOT_FOUND, "not a manager yet");

        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/venue/people"),
            Some("alice"),
            Some(json!({ "name": "anna", "role": "manager" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Promoted mid-race without being asked to sign in again.
        let (after, _) = req_with_token(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/venue"),
            &token,
            None,
        )
        .await;
        assert_eq!(after, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_venue_session_cannot_change_the_terms_of_its_own_access() {
        let (services, eid, _dir) = opened().await;
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/venue/people"),
            Some("alice"),
            Some(json!({ "name": "Anna", "role": "manager" })),
        )
        .await;
        let (_, session) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/venue/sign-in"),
            None,
            Some(json!({ "name": "Anna", "passphrase": "green field cup" })),
        )
        .await;
        let token = session["token"].as_str().unwrap().to_owned();
        assert_eq!(session["role"], "manager");

        // A manager by every other measure — but the phrase, the roster and turning the
        // whole thing off stay with an account somebody is answerable for. Otherwise a
        // phrase overheard in a car park promotes itself.
        for (method, body) in [
            ("PUT", Some(json!({ "passphrase": "my own phrase", "default_role": "manager" }))),
            ("DELETE", None),
        ] {
            let (status, _) = req_with_token(
                &services,
                method,
                &format!("{EVENTS_PATH}/{eid}/venue"),
                &token,
                body,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} was allowed");
        }
        let (status, _) = req_with_token(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/venue/people"),
            &token,
            Some(json!({ "name": "Anna", "role": "manager" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_wrong_phrase_and_a_wrong_event_look_the_same() {
        let (services, eid, _dir) = opened().await;
        let (wrong_phrase, a) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/venue/sign-in"),
            None,
            Some(json!({ "name": "Béla", "passphrase": "not the phrase" })),
        )
        .await;
        let (wrong_event, b) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/no-such-event/venue/sign-in"),
            None,
            Some(json!({ "name": "Béla", "passphrase": "green field cup" })),
        )
        .await;
        // Telling the two apart would say which events exist to anybody who asks.
        assert_eq!(wrong_phrase, StatusCode::BAD_REQUEST);
        assert_eq!(wrong_event, StatusCode::BAD_REQUEST);
        assert_eq!(a, b);
    }

    #[tokio::test]
    async fn changing_the_phrase_puts_everybody_out() {
        let (services, eid, _dir) = opened().await;
        let (_, session) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/venue/sign-in"),
            None,
            Some(json!({ "name": "Béla", "passphrase": "green field cup" })),
        )
        .await;
        let token = session["token"].as_str().unwrap().to_owned();
        let (before, _) =
            req_with_token(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), &token, None).await;
        assert_eq!(before, StatusCode::OK);

        // The phrase got out. Changing it is the only way to put somebody out, and it
        // has to work on everybody at once.
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/venue"),
            Some("alice"),
            Some(json!({ "passphrase": "amber gate cup", "default_role": "timekeeper" })),
        )
        .await;
        let (after, _) =
            req_with_token(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), &token, None).await;
        assert_eq!(after, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn only_events_that_opted_in_are_offered_to_a_stranger() {
        let (services, eid, _dir) = opened().await;
        // A second event on the same machine, with no phrase set.
        let other = ready_event(&services).await;

        let (status, events) = req(&services, "GET", "/api/venue/events", None, None).await;
        assert_eq!(status, StatusCode::OK, "asked with no token at all");
        let ids: Vec<&str> = events
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, [eid.as_str()]);
        assert!(!ids.contains(&other.as_str()), "an event nobody opened is not named");
    }

    #[tokio::test]
    async fn the_master_sees_who_is_signed_in() {
        let (services, eid, _dir) = opened().await;
        for name in ["Béla", "Csaba"] {
            req(
                &services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/venue/sign-in"),
                None,
                Some(json!({ "name": name, "passphrase": "green field cup" })),
            )
            .await;
        }

        let (status, state) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/venue"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        let names: Vec<&str> = state["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Béla", "Csaba"]);
        // And never the phrase, in any form.
        let dump = state.to_string();
        assert!(!dump.contains("argon2") && !dump.contains("green field"), "got {dump}");
    }

    /// `req`, but with a bearer token that is not a minted Firebase one.
    async fn req_with_token(
        services: &std::sync::Arc<crate::Services>,
        method: &str,
        uri: &str,
        token: &str,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {token}"));
        let request = match body {
            Some(json) => builder
                .header("content-type", "application/json")
                .body(Body::from(json.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = crate::master_http::tests::app(services.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, value)
    }
}
