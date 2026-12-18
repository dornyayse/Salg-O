//! This machine signed in to the race's master with the race's phrase, so it keeps copying
//! with no internet. `docs/OFFLINE_TAKEOVER.md`, *How a machine signs in*.
//!
//! A follower otherwise reaches the master with its operator's account token, which lapses
//! within the hour once the uplink is gone. The pass is an ordinary venue session issued by
//! the master (`venue.rs`), held here and sent only to the master's LAN address.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::api::EVENTS_PATH;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// This machine's own bookkeeping, beside its operator identity and its connections.
const NAMESPACE: &str = "machine";

fn key(event_slug: &str) -> String {
    format!("venue_pass:{event_slug}")
}

/// A venue session this machine holds on one race's master.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VenuePass {
    pub token: String,
    pub handle: String,
    pub role: crate::venue::VenueRole,
    /// The machine that issued it, as this one knew it then.
    pub issued_by: String,
    pub expires_at: String,
}

impl VenuePass {
    fn is_live(&self) -> bool {
        chrono::DateTime::parse_from_rfc3339(&self.expires_at).is_ok_and(|at| at > chrono::Utc::now())
    }
}

/// The pass this machine holds for a race, if it is still live.
pub async fn held(core: &Core, event_slug: &str) -> Option<VenuePass> {
    core.get::<VenuePass>(NAMESPACE, &key(event_slug)).await.ok().flatten().filter(VenuePass::is_live)
}

/// What the screen is told: never the token.
#[derive(Debug, Clone, Serialize)]
pub struct PassView {
    pub handle: String,
    pub role: crate::venue::VenueRole,
    pub issued_by: String,
    pub expires_at: String,
}

impl From<VenuePass> for PassView {
    fn from(pass: VenuePass) -> Self {
        Self { handle: pass.handle, role: pass.role, issued_by: pass.issued_by, expires_at: pass.expires_at }
    }
}

/// Mount on venue machines only, beside `attach_venue`.
pub fn attach_venue_pass(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/{}/this-machine", crate::VENUE_PATH_SUFFIX),
            get(read_pass).post(sign_in).delete(forget),
        )
        .with_state(services);
    router.merge(routes)
}

/// The keyboard of this machine, and nobody on its wifi: the pass is the machine's, so
/// signing it in or out is done standing at it, like `local_operator`.
fn from_this_machine(request: &axum::http::Extensions) -> ApiResult<()> {
    request
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|info| info.0.ip().is_loopback())
        .then_some(())
        .ok_or(ApiError::Forbidden)
}

/// `GET {EVENTS_PATH}/{eid}/venue/this-machine` — whether this machine holds a pass.
async fn read_pass(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Option<PassView>>> {
    let (event, _) = authorize(&services, &eid, &claims).await?;
    Ok(Json(held(services.events.core(), &event.slug).await.map(PassView::from)))
}

#[derive(Debug, Deserialize)]
struct SignInBody {
    passphrase: String,
    #[serde(default)]
    name: Option<String>,
}

/// `POST {EVENTS_PATH}/{eid}/venue/this-machine` — sign this machine in to the machine it
/// copies the race from, with the race's phrase.
async fn sign_in(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    request: axum::extract::Request,
) -> ApiResult<Json<PassView>> {
    from_this_machine(request.extensions())?;
    let bytes = axum::body::to_bytes(request.into_body(), 64 * 1024)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let body: SignInBody = serde_json::from_slice(&bytes).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let (event, _) = authorize(&services, &eid, &claims).await?;

    let Some(followed) = crate::sync::followed(&services, &event.slug).await else {
        return Err(ApiError::BadRequest("this machine is not copying the race from another machine".into()));
    };
    let Some(lan_url) = followed.lan_url.clone().filter(|u| !u.trim().is_empty()) else {
        return Err(ApiError::BadRequest(format!(
            "{} has not said where it can be reached on this network",
            followed.instance_name
        )));
    };
    let name = body
        .name
        .filter(|n| !n.trim().is_empty())
        .or_else(|| std::env::var("STEEL_INSTANCE_NAME").ok().filter(|n| !n.trim().is_empty()))
        .unwrap_or_else(|| "laptop".to_owned());

    let response = crate::http_client::client()
        .post(format!(
            "{}/api/events/{}/{}/sign-in",
            lan_url.trim_end_matches('/'),
            event.id,
            crate::VENUE_PATH_SUFFIX
        ))
        .json(&serde_json::json!({ "name": name, "passphrase": body.passphrase }))
        .send()
        .await
        .map_err(|e| ApiError::BadRequest(format!("{} did not answer: {e}", followed.instance_name)))?;
    if !response.status().is_success() {
        return Err(ApiError::BadRequest(response.text().await.unwrap_or_default()));
    }
    #[derive(Deserialize)]
    struct Issued {
        token: String,
        handle: String,
        role: crate::venue::VenueRole,
        expires_at: String,
    }
    let issued: Issued = response
        .json()
        .await
        .map_err(|e| ApiError::BadRequest(format!("{} answered with something unreadable: {e}", followed.instance_name)))?;

    let pass = VenuePass {
        token: issued.token,
        handle: issued.handle,
        role: issued.role,
        issued_by: followed.instance_name,
        expires_at: issued.expires_at,
    };
    // Untracked: a fact about this laptop, not about the race, like its connections.
    services.events.core().set_untracked(NAMESPACE, &key(&event.slug), &pass).await?;
    tracing::info!(event = %event.slug, handle = %pass.handle, "this machine signed in to the race's master with its phrase");
    Ok(Json(pass.into()))
}

/// `DELETE {EVENTS_PATH}/{eid}/venue/this-machine` — forget the pass.
async fn forget(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    request: axum::extract::Request,
) -> ApiResult<Json<serde_json::Value>> {
    from_this_machine(request.extensions())?;
    let (event, _) = authorize(&services, &eid, &claims).await?;
    services.events.core().delete_untracked(NAMESPACE, &key(&event.slug)).await?;
    Ok(Json(serde_json::json!({ "forgotten": true })))
}
