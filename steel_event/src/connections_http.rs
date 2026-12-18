//! The routes one machine asks another to be let in with, and the gate that refuses it
//! until somebody says yes. See [`crate::connections`] for the shape of the exchange.
//!
//! # Which requests the gate looks at
//!
//! A request that names a machine in `X-Steel-Instance`. Those are steel's own
//! machine-to-machine calls and nothing else sends them, so the rule is: **say you are a
//! machine and you had better have been let in.** A request that names none is an ordinary
//! client — a browser at the venue, a helper's phone — and is answered by the rules that
//! have always applied to it, which is every existing check about who the caller is and what
//! role they hold.
//!
//! It is worth being exact about what that buys, because it is easy to over-claim. It is not
//! a way to stop a determined stranger reaching this server: somebody who omits the header
//! is a client, and a client still has to present a verified token and hold a role. What it
//! stops is the thing that actually happens on a venue network — another steel, belonging to
//! a neighbouring club or to somebody's laptop that was here last week, quietly talking to
//! this one because they can see each other.
//!
//! The three ways in are deliberately left open to an unadmitted machine: asking, collecting
//! what it was granted, and reading the version. Everything else is refused with a `403`
//! that says which machine was refused and how to ask.

use std::sync::Arc;

use axum::extract::{Path, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::auth::AuthUser;
use crate::connections::{ConnectionRequest, Connections};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Mirrors the frontend's `api/connections.ts`.
pub const CONNECTIONS_PATH: &str = "/api/connections";

/// Which machine is calling, and what it was given when it was let in.
pub const INSTANCE_HEADER: &str = "X-Steel-Instance";
pub const CONNECTION_HEADER: &str = "X-Steel-Connection";

/// What a machine sends to ask.
#[derive(Debug, Deserialize)]
pub struct AskRequest {
    pub instance_id: String,
    pub name: String,
    pub address: String,
    /// SHA-256 of the verifier it kept. See [`crate::connections`].
    pub verifier_hash: String,
    /// What the person at the asking machine typed, when there was no account to speak for
    /// them. Ignored when a verified token came with the request — an account outranks a
    /// claim, and showing both would be offering a choice nobody should have to make.
    #[serde(default)]
    pub called_itself: Option<String>,
}

/// What it gets back while it waits, and what it is waiting for.
#[derive(Debug, Serialize)]
pub struct CollectResponse {
    /// `None` until somebody has said yes — which is also the answer when they said no.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

fn store(services: &Services) -> Connections {
    Connections::new(services.events.core().clone())
}

/// `POST /api/connections/ask` — a machine asks to be let in.
///
/// # Why an account is not required
///
/// A machine with nobody signed in is not an edge case here, it is the case steel exists
/// for: a laptop switched on in a wood, with no uplink and therefore no way to sign anybody
/// in. Requiring an account to *ask* would mean the machines that most need to find each
/// other are the ones that cannot.
///
/// It is safe to leave open because **asking grants nothing**. This route writes a line on
/// somebody's screen; the authority is entirely in the person at that screen pressing "Let
/// it in". Verifying the caller does not decide anything — it improves the quality of what
/// that person is shown, which is why the two are recorded differently rather than one being
/// refused.
///
/// So: a verified token records the person, and a request without one records what the
/// machine **called itself**, which is a claim and is labelled as one everywhere it appears.
/// Somebody deciding is told which of the two they are looking at, and the ceiling in
/// [`Connections::ask`] keeps anonymous asking from being worth doing at scale.
///
/// [`Connections::ask`]: crate::connections::Connections::ask
async fn ask(
    State(services): State<Arc<Services>>,
    crate::auth::MaybeAuthUser(claims): crate::auth::MaybeAuthUser,
    Json(body): Json<AskRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let instance_id = body.instance_id.trim();
    if instance_id.is_empty() || body.verifier_hash.trim().is_empty() {
        return Err(ApiError::BadRequest("a machine must say who it is".into()));
    }
    // Asking about yourself is a machine that has found its own advert, which the search
    // already filters — but a request is cheaper to refuse than to explain.
    if instance_id == services.instance_id {
        return Err(ApiError::BadRequest("that is this machine".into()));
    }

    // Trimmed and bounded, because it is drawn on a screen and arrived from anybody: a
    // thousand characters of it would be a card nobody can read past.
    let called_itself = body
        .called_itself
        .as_deref()
        .map(str::trim)
        .filter(|typed| !typed.is_empty())
        .map(|typed| typed.chars().take(60).collect::<String>());

    // **This machine's own operator identity cannot vouch for another machine.**
    //
    // A request with no token that arrives on loopback resolves to `machine:{uuid}` — the
    // person at *this* keyboard (`local_operator`). That is right for every other route and
    // wrong here, because the caller is by definition a different machine: it happens when
    // two copies run on one host, which is an ordinary way to set a venue up and the way
    // this gets tested. Believing it would label an anonymous request "signed in", which is
    // the one thing the screen must not get wrong.
    let vouched = claims
        .as_ref()
        .filter(|claims| !claims.sub.starts_with(crate::local_operator::UID_PREFIX));

    let request = ConnectionRequest {
        instance_id: instance_id.to_owned(),
        name: body.name.trim().chars().take(60).collect(),
        address: body.address.trim().to_owned(),
        verifier_hash: body.verifier_hash.trim().to_owned(),
        asked_by_uid: vouched.map(|claims| claims.sub.clone()),
        asked_by_name: vouched.and_then(|claims| claims.name.clone()),
        called_itself,
        asked_at: chrono::Utc::now().to_rfc3339(),
    };
    let verified = request.is_verified();
    let who = request.who().to_owned();

    // The ceiling is the one thing here that can refuse, and its reason is written for the
    // machine on the other end to show somebody.
    store(&services).ask(request).await.map_err(|e| ApiError::BadRequest(e.to_string()))?;

    tracing::info!(
        instance = %instance_id,
        %verified,
        asked_by = %who,
        "a machine asked to connect"
    );
    Ok(Json(serde_json::json!({ "asked": true })))
}

/// `POST /api/connections/collect` — the asking machine presents its verifier.
///
/// Deliberately says nothing about *why* there is no token: not accepted yet, refused, and
/// never asked are one answer. The machine polls this and the difference is not its business.
async fn collect(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Json<CollectResponse>> {
    let instance_id = body.get("instance_id").and_then(|v| v.as_str()).unwrap_or_default();
    let verifier = body.get("verifier").and_then(|v| v.as_str()).unwrap_or_default();
    if instance_id.is_empty() || verifier.is_empty() {
        return Err(ApiError::BadRequest("a machine must say who it is".into()));
    }
    let token =
        store(&services).collect(instance_id, verifier).await.map_err(ApiError::Internal)?;
    Ok(Json(CollectResponse { token }))
}

/// `GET /api/connections/requests` — what is waiting for somebody here to answer.
async fn pending(State(services): State<Arc<Services>>, AuthUser(_): AuthUser) -> ApiResult<Json<Vec<ConnectionRequest>>> {
    Ok(Json(store(&services).pending().await.map_err(ApiError::Internal)?))
}

/// `POST /api/connections/requests/{instance_id}` — say yes.
async fn accept(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(instance_id): Path<String>,
) -> ApiResult<Json<crate::connections::ConnectionView>> {
    let connection = store(&services)
        .accept(&instance_id, &claims.sub)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    tracing::info!(instance = %instance_id, by = %claims.sub, "a machine was let in");
    // Never the token, not even to the person who just granted it: the only thing that may
    // ever hold it is the machine that collects it with its verifier.
    Ok(Json((&connection).into()))
}

/// `DELETE /api/connections/requests/{instance_id}` — say no, and say nothing to them.
async fn refuse(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(instance_id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    store(&services).refuse(&instance_id).await.map_err(ApiError::Internal)?;
    tracing::info!(instance = %instance_id, by = %claims.sub, "a machine was refused");
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `GET /api/connections` — the machines this one has let in.
async fn granted(
    State(services): State<Arc<Services>>,
    AuthUser(_): AuthUser,
) -> ApiResult<Json<Vec<crate::connections::ConnectionView>>> {
    let granted = store(&services).granted().await.map_err(ApiError::Internal)?;
    Ok(Json(granted.iter().map(Into::into).collect()))
}

/// `DELETE /api/connections/{instance_id}` — take it back.
async fn remove(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(instance_id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    store(&services).remove(&instance_id).await.map_err(ApiError::Internal)?;
    tracing::info!(instance = %instance_id, by = %claims.sub, "a machine's connection was removed");
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `POST /api/connections/connect` — this machine asks another one to let it in.
///
/// Done here rather than by the page, because the verifier belongs to the machine: a browser
/// holding it would mean the secret is in whatever browser pressed the button, and a machine
/// that restarted could never collect what it had been granted.
///
/// The caller's own bearer is forwarded, so the machine on the other end records a *person*
/// asking rather than an address. That is also why this needs somebody signed in — the
/// no-account path is a separate design and deliberately not attempted here.
async fn connect(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
    headers: axum::http::HeaderMap,
    Json(body): Json<ConnectRequest>,
) -> ApiResult<Json<crate::connections::OutgoingView>> {
    let address = body.address.trim().trim_end_matches('/');
    if address.is_empty() || body.instance_id.trim().is_empty() {
        return Err(ApiError::BadRequest("which machine, and where".into()));
    }
    // A bearer if there is one, and no complaint if there is not. This route is reached by
    // the person at this machine's own keyboard, who may have no account at all — a laptop
    // in a wood cannot sign anybody in. Whoever is asked is told which of the two it was.
    let bearer = crate::auth::bearer(&headers);
    let called_itself = body
        .called_itself
        .as_deref()
        .map(str::trim)
        .filter(|typed| !typed.is_empty());
    if bearer.is_none() && called_itself.is_none() {
        return Err(ApiError::BadRequest(
            "with nobody signed in, say what to call this machine".into(),
        ));
    }

    // Made here, kept here, and sent only as a hash until it is collected.
    let verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let outgoing = crate::connections::Outgoing {
        instance_id: body.instance_id.trim().to_owned(),
        name: body.name.trim().to_owned(),
        address: address.to_owned(),
        verifier: verifier.clone(),
        token: None,
        asked_at: chrono::Utc::now().to_rfc3339(),
        accepted_at: None,
    };

    let asking = http_client()?
        .post(format!("{address}{CONNECTIONS_PATH}/ask"))
        .json(&serde_json::json!({
            "instance_id": services.instance_id,
            "name": crate::connections_http::this_machines_name(),
            "address": crate::http::published_lan_url(),
            "verifier_hash": crate::connections::hash_of(&verifier),
            "called_itself": called_itself,
        }));
    // Forwarded when there is one, so the other end records a person rather than a claim.
    let asking = match bearer {
        Some(bearer) => asking.bearer_auth(bearer),
        None => asking,
    };
    let response = asking
        .send()
        .await
        .map_err(|e| ApiError::BadRequest(format!("could not reach that machine: {e}")))?;
    if !response.status().is_success() {
        return Err(ApiError::BadRequest(format!(
            "that machine refused the request ({})",
            response.status()
        )));
    }

    store(&services).asked(&outgoing).await.map_err(ApiError::Internal)?;
    tracing::info!(instance = %outgoing.instance_id, address = %address, "asked a machine to connect");
    Ok(Json((&outgoing).into()))
}

/// `GET /api/connections/outgoing` — who this machine has asked, and whether they said yes.
///
/// Collecting happens here, on the read: the alternative is a background loop asking every
/// machine every few seconds for an answer that arrives when a person presses a button. A
/// screen that is open is exactly when somebody cares.
async fn outgoing(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Vec<crate::connections::OutgoingView>>> {
    let store = store(&services);
    let mut out = Vec::new();
    for mut asked in store.outgoing().await.map_err(ApiError::Internal)? {
        if asked.token.is_none()
            && let Some(token) =
                try_collect(&asked, crate::auth::bearer(&headers), &services.instance_id).await
        {
            asked.token = Some(token);
            asked.accepted_at = Some(chrono::Utc::now().to_rfc3339());
            // Best effort: a collected token that could not be written is asked for again
            // on the next read, which costs one request and loses nothing.
            let _ = store.asked(&asked).await;
        }
        out.push((&asked).into());
    }
    Ok(Json(out))
}

/// `DELETE /api/connections/outgoing/{instance_id}` — stop asking, forget what was granted.
async fn forget_outgoing(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
    Path(instance_id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    store(&services).forget_outgoing(&instance_id).await.map_err(ApiError::Internal)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Present the verifier and see whether a token comes back. Every failure is "not yet".
///
/// **The id sent is this machine's own, not the one being asked.** The other end keyed the
/// grant by whoever asked it — which is us — so collecting under the peer's id looks up a
/// grant that cannot exist, and the token is never handed over however many times it is
/// asked for. `Outgoing.instance_id` is the *peer*, because that is what a screen matches
/// against a discovered machine; the two are different questions and were briefly the same
/// field.
async fn try_collect(
    asked: &crate::connections::Outgoing,
    bearer: Option<&str>,
    my_instance_id: &str,
) -> Option<String> {
    let collecting = http_client()
        .ok()?
        .post(format!("{}{CONNECTIONS_PATH}/collect", asked.address))
        .json(&serde_json::json!({
            "instance_id": my_instance_id,
            "verifier": asked.verifier,
        }));
    // No account needed, and that is not a relaxation. What proves the right to collect is
    // the verifier, which only the machine that asked has ever held; an account would be a
    // second and weaker answer to a question already settled. A machine with nobody signed
    // in must be able to pick up what it was granted, or the whole no-account path stops
    // one step from the end.
    let collecting = match bearer {
        Some(bearer) => collecting.bearer_auth(bearer),
        None => collecting,
    };
    let response = collecting.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json::<serde_json::Value>().await.ok()?.get("token")?.as_str().map(str::to_owned)
}

/// What this machine calls itself, which is what the other end shows a person.
pub fn this_machines_name() -> String {
    crate::machine_name::configured()
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().split('.').next().unwrap_or("steel").to_owned())
}

/// Short timeouts: a machine that is not there should be a message, not a spinner.
fn http_client() -> ApiResult<reqwest::Client> {
    crate::http_client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("{e}")))
}

/// Which machine to ask, and where it is.
#[derive(Debug, Deserialize)]
pub struct ConnectRequest {
    pub instance_id: String,
    pub name: String,
    pub address: String,
    /// What to call this machine when nobody is signed in here. Required in that case,
    /// ignored when there is an account to speak instead.
    #[serde(default)]
    pub called_itself: Option<String>,
}

/// Adds the connection routes. Venue machines only — a deployment has no venue network and
/// nothing on it to let in.
pub fn attach_connections(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{CONNECTIONS_PATH}/ask"), post(ask))
            .route(&format!("{CONNECTIONS_PATH}/collect"), post(collect))
            .route(&format!("{CONNECTIONS_PATH}/requests"), get(pending))
            .route(
                &format!("{CONNECTIONS_PATH}/requests/{{instance_id}}"),
                post(accept).delete(refuse),
            )
            .route(&format!("{CONNECTIONS_PATH}/connect"), post(connect))
            .route(&format!("{CONNECTIONS_PATH}/outgoing"), get(outgoing))
            .route(
                &format!("{CONNECTIONS_PATH}/outgoing/{{instance_id}}"),
                delete(forget_outgoing),
            )
            .route(CONNECTIONS_PATH, get(granted))
            .route(&format!("{CONNECTIONS_PATH}/{{instance_id}}"), delete(remove))
            .with_state(services),
    )
}

/// The paths an unadmitted machine may still reach.
///
/// Asking and collecting, because refusing them would make the gate impossible to get
/// through; and the version, because it is how a machine works out whether there is a steel
/// at an address at all, and it is already answered to anybody.
fn always_open(path: &str) -> bool {
    path == format!("{CONNECTIONS_PATH}/ask")
        || path == format!("{CONNECTIONS_PATH}/collect")
        || path == crate::api::API_VERSION_PATH
}

/// Refuse a machine that has not been let in.
///
/// Applied to the whole venue API. A request with no `X-Steel-Instance` passes straight
/// through — it is a client, and the checks that answer for clients are unchanged.
pub async fn gate(
    State(services): State<Arc<Services>>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let Some(instance) = headers.get(INSTANCE_HEADER).and_then(|v| v.to_str().ok()) else {
        return next.run(request).await;
    };
    let instance = instance.trim().to_owned();
    // A machine asking about itself is this machine's own loopback traffic, which is not a
    // connection and must never need one — it is how the app talks to its own server.
    if instance == services.instance_id || instance.is_empty() {
        return next.run(request).await;
    }
    if always_open(request.uri().path()) {
        return next.run(request).await;
    }

    let token = headers.get(CONNECTION_HEADER).and_then(|v| v.to_str().ok()).unwrap_or_default();
    match store(&services).admitted(&instance, token).await {
        Ok(Some(connection)) => {
            // Best effort: knowing a grant is in use is worth a write, and failing to record
            // it is not worth refusing a request that is otherwise fine.
            let seen = store(&services);
            tokio::spawn(async move {
                let _ = seen.seen(&connection).await;
            });
            next.run(request).await
        }
        Ok(None) => {
            tracing::debug!(
                instance = %instance,
                path = %request.uri().path(),
                "refused a machine that has not been let in"
            );
            // A body rather than a bare status, because the machine on the other end is a
            // program: it has to be able to tell "you were refused" from "that route is
            // gone", and to find the door without a human reading the message.
            (
                axum::http::StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "this machine has not been allowed to connect here",
                    "instance_id": instance,
                    "ask_at": format!("{CONNECTIONS_PATH}/ask"),
                    "needs_connection": true,
                })),
            )
                .into_response()
        }
        Err(e) => {
            tracing::error!("could not check a machine's connection: {e:#}");
            ApiError::Internal(e).into_response()
        }
    }
}
