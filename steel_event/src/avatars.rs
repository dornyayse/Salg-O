//! Pictures: a person's, and an organisation's logo. `docs/ACTING_AS.md`.
//!
//! Small — the page resizes before sending, and anything over [`MAX_BYTES`] is refused — so they
//! are kept in the database rather than a file store a machine may not have.
//!
//! **A person without one shows their Gravatar**, fetched by this server and kept a week
//! ([`GRAVATAR_FOR`]), so a visitor's browser never contacts Gravatar and learns nothing of the
//! address behind it. Gravatar is asked with the SHA-256 of the address, which it accepts; with
//! none there either, the answer is 404 and the page draws initials.
//!
//! Served without signing in (`GET {AVATARS_PATH}/user/{uid}`, `…/org/{id}`, `…/event/{id}`): an
//! `<img>` cannot present a token, and a picture is what a person or club chose to show. A race's
//! logo is found by its id alone — never its slug, which can be guessed — so a private race's
//! logo is no easier to reach than the race (`docs/RACE_PAGE.md`).

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

pub const AVATARS_PATH: &str = "/api/avatars";
/// The most a picture may be.
pub const MAX_BYTES: usize = 256 * 1024;
const NAMESPACE: &str = "avatars";
const GRAVATARS: &str = "gravatars";
const GRAVATAR_FOR: chrono::Duration = chrono::Duration::days(7);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Picture {
    content_type: String,
    data: String,
    updated_at: String,
}

/// A Gravatar as last asked: the picture, or `None` for "has none".
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Fetched {
    fetched_at: String,
    picture: Option<Picture>,
}

/// When a picture was last changed, for the page to put in its address.
#[derive(Debug, Serialize)]
pub struct PictureVersion {
    pub version: Option<String>,
}

fn user_key(uid: &str) -> String {
    format!("user:{uid}")
}

fn org_key(id: &str) -> String {
    format!("org:{id}")
}

fn event_key(id: &str) -> String {
    format!("event:{id}")
}

/// When a race's logo last changed, for its page to put in the address — or none uploaded.
pub async fn event_logo_version(core: &steel_core::Core, event_id: &str) -> Result<Option<String>> {
    Ok(core.get::<Picture>(NAMESPACE, &event_key(event_id)).await?.map(|p| p.updated_at.replace(['+', ':'], "")))
}

/// Forgets a race's logo — with the race.
pub async fn forget_event(core: &steel_core::Core, event_id: &str) -> Result<()> {
    core.delete_untracked(NAMESPACE, &event_key(event_id)).await
}

/// What may be stored: an image of a kind every browser shows, small enough.
fn checked(content_type: &str, bytes: &[u8]) -> ApiResult<String> {
    let kind = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    if !matches!(kind.as_str(), "image/jpeg" | "image/png" | "image/webp") {
        return Err(ApiError::BadRequest("a picture is a JPEG, PNG or WebP image".into()));
    }
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(ApiError::BadRequest(format!("a picture is at most {} KB", MAX_BYTES / 1024)));
    }
    Ok(kind)
}

async fn store(services: &Services, key: &str, content_type: &str, bytes: &[u8]) -> ApiResult<PictureVersion> {
    let kind = checked(content_type, bytes)?;
    let picture = Picture {
        content_type: kind,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
        updated_at: chrono::Utc::now().to_rfc3339(),
    };
    services.core.set_untracked(NAMESPACE, key, &picture).await?;
    Ok(PictureVersion { version: Some(picture.updated_at) })
}

/// Forgets a person's picture and their Gravatar copy — part of deleting the account.
pub async fn forget_user(core: &steel_core::Core, uid: &str) -> Result<()> {
    core.delete_untracked(NAMESPACE, &user_key(uid)).await?;
    core.delete_untracked(GRAVATARS, uid).await
}

fn serve(picture: &Picture) -> Response {
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&picture.data) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, picture.content_type.clone()),
            // Short, because a changed picture keeps its address unless the page adds a
            // version; the page does, so this only matters for what it did not.
            (header::CACHE_CONTROL, "public, max-age=300".to_owned()),
        ],
        bytes,
    )
        .into_response()
}

/// A person's Gravatar, from the week's copy or asked now.
async fn gravatar(services: &Services, uid: &str) -> Result<Option<Picture>> {
    if let Some(held) = services.core.get::<Fetched>(GRAVATARS, uid).await?
        && chrono::DateTime::parse_from_rfc3339(&held.fetched_at)
            .is_ok_and(|at| chrono::Utc::now() - at.with_timezone(&chrono::Utc) < GRAVATAR_FOR)
    {
        return Ok(held.picture);
    }
    let Some(email) = services.users.get(uid).await?.and_then(|u| u.email) else { return Ok(None) };
    let hash = hex(&sha2::Sha256::digest(email.trim().to_lowercase().as_bytes()));
    let response = crate::http_client::client()
        .get(format!("https://gravatar.com/avatar/{hash}?s=160&d=404"))
        .timeout(Duration::from_secs(8))
        .send()
        .await;
    let picture = match response {
        Ok(r) if r.status().is_success() => {
            let content_type = r.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("image/jpeg").to_owned();
            let bytes = r.bytes().await?;
            (bytes.len() <= MAX_BYTES).then(|| Picture {
                content_type,
                data: base64::engine::general_purpose::STANDARD.encode(&bytes),
                updated_at: chrono::Utc::now().to_rfc3339(),
            })
        }
        Ok(_) => None,
        // Unreachable: not remembered, so the next request asks again.
        Err(_) => return Ok(None),
    };
    let fetched = Fetched { fetched_at: chrono::Utc::now().to_rfc3339(), picture: picture.clone() };
    services.core.set_untracked(GRAVATARS, uid, &fetched).await?;
    Ok(picture)
}

/// Where a person's picture is served — their own, else their Gravatar — or `None` with
/// neither, so a page can fall back without asking for a picture that is not there. The own
/// picture's address carries when it changed, so a new one is not hidden by a cached old one.
pub async fn shown(services: &Services, uid: &str) -> Result<Option<String>> {
    let path = format!("{AVATARS_PATH}/user/{uid}");
    if let Some(own) = services.core.get::<Picture>(NAMESPACE, &user_key(uid)).await? {
        return Ok(Some(format!("{path}?v={}", own.updated_at.replace(['+', ':'], ""))));
    }
    Ok(gravatar(services, uid).await?.map(|_| path))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn attach_avatars(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{AVATARS_PATH}/user/{{uid}}"), get(user_picture))
            .route(&format!("{AVATARS_PATH}/org/{{id}}"), get(org_picture))
            .route(&format!("{}/avatar", crate::api::ME_PATH), put(put_mine).delete(delete_mine).get(my_version))
            .route(&format!("{}/{{id}}/logo", crate::api::ORGS_PATH), put(put_logo).delete(delete_logo))
            .route(&format!("{AVATARS_PATH}/event/{{id}}"), get(event_picture))
            .route(&format!("{}/{{id}}/logo", crate::api::EVENTS_PATH), put(put_event_logo).delete(delete_event_logo))
            .with_state(services),
    )
}

async fn user_picture(State(services): State<Arc<Services>>, Path(uid): Path<String>) -> ApiResult<Response> {
    if uid.len() > 128 {
        return Err(ApiError::NotFound);
    }
    if let Some(picture) = services.core.get::<Picture>(NAMESPACE, &user_key(&uid)).await? {
        return Ok(serve(&picture));
    }
    match gravatar(&services, &uid).await? {
        Some(picture) => Ok(serve(&picture)),
        None => Err(ApiError::NotFound),
    }
}

async fn org_picture(State(services): State<Arc<Services>>, Path(id): Path<String>) -> ApiResult<Response> {
    let org = services.orgs.find(&id).await?.ok_or(ApiError::NotFound)?;
    match services.core.get::<Picture>(NAMESPACE, &org_key(&org.id)).await? {
        Some(picture) => Ok(serve(&picture)),
        None => Err(ApiError::NotFound),
    }
}

/// A race's logo, by the race's id (32 hex digits) and nothing else.
async fn event_picture(State(services): State<Arc<Services>>, Path(id): Path<String>) -> ApiResult<Response> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::NotFound);
    }
    match services.core.get::<Picture>(NAMESPACE, &event_key(&id)).await? {
        Some(picture) => Ok(serve(&picture)),
        None => Err(ApiError::NotFound),
    }
}

/// The race, when the caller may change what its page shows: a manager or owner.
async fn managed_event(services: &Services, id: &str, claims: &crate::auth::FirebaseClaims) -> ApiResult<crate::event::Event> {
    let (event, role) = crate::events_http::authorize(services, id, claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(event)
}

async fn put_event_logo(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<PictureVersion>> {
    let event = managed_event(&services, &id, &claims).await?;
    crate::rate_limit::UPLOADS.spend(&claims.sub)?;
    Ok(Json(store(&services, &event_key(&event.id), &content_type(&headers), &body).await?))
}

async fn delete_event_logo(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let event = managed_event(&services, &id, &claims).await?;
    forget_event(&services.core, &event.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn content_type(headers: &HeaderMap) -> String {
    headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned()
}

async fn my_version(State(services): State<Arc<Services>>, AuthUser(claims): AuthUser) -> ApiResult<Json<PictureVersion>> {
    let held = services.core.get::<Picture>(NAMESPACE, &user_key(&claims.sub)).await?;
    Ok(Json(PictureVersion { version: held.map(|p| p.updated_at) }))
}

async fn put_mine(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<PictureVersion>> {
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    crate::rate_limit::UPLOADS.spend(&claims.sub)?;
    Ok(Json(store(&services, &user_key(&claims.sub), &content_type(&headers), &body).await?))
}

async fn delete_mine(State(services): State<Arc<Services>>, AuthUser(claims): AuthUser) -> ApiResult<StatusCode> {
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    services.core.delete_untracked(NAMESPACE, &user_key(&claims.sub)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The organisation, when the caller may change its details: its admins and owners.
async fn editable_org(services: &Services, claims: &crate::auth::FirebaseClaims, id: &str) -> ApiResult<crate::org::Organisation> {
    let org = services.orgs.find(id).await?.ok_or(ApiError::NotFound)?;
    let admin = services.super_admins.contains(claims);
    if !admin && !org.role_of(&claims.sub).is_some_and(|r| r.can_manage_members()) {
        return Err(ApiError::Forbidden);
    }
    Ok(org)
}

async fn put_logo(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<PictureVersion>> {
    let org = editable_org(&services, &claims, &id).await?;
    crate::rate_limit::UPLOADS.spend(&claims.sub)?;
    let version = store(&services, &org_key(&org.id), &content_type(&headers), &body).await?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "logo_changed", serde_json::Value::Null).await;
    Ok(Json(version))
}

async fn delete_logo(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let org = editable_org(&services, &claims, &id).await?;
    services.core.delete_untracked(NAMESPACE, &org_key(&org.id)).await?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "logo_removed", serde_json::Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    #[test]
    fn only_small_browser_images_are_kept() {
        assert_eq!(checked("image/png", &[1, 2, 3]).unwrap(), "image/png");
        assert_eq!(checked("IMAGE/JPEG; charset=x", &[1]).unwrap(), "image/jpeg");
        assert!(checked("image/svg+xml", &[1]).is_err(), "an SVG can carry script");
        assert!(checked("image/png", &[]).is_err());
        assert!(checked("image/png", &vec![0; MAX_BYTES + 1]).is_err());
    }

    #[test]
    fn gravatar_is_asked_with_the_sha256_of_the_address() {
        // Gravatar's own example address and hash.
        let hash = hex(&sha2::Sha256::digest(" MyEmailAddress@example.com ".trim().to_lowercase().as_bytes()));
        assert_eq!(hash, "84059b07d4be67b806386c0aad8070a23f18836bbaae342275dc0a83414c32ee");
    }

    #[tokio::test]
    async fn a_race_logo_has_a_version_until_it_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(steel_core::Core::open(dir.path().join("db.redb")).unwrap());
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(event_logo_version(&services.core, id).await.unwrap(), None);
        store(&services, &event_key(id), "image/webp", &[1, 2, 3]).await.unwrap();
        assert!(event_logo_version(&services.core, id).await.unwrap().is_some_and(|v| !v.contains(':')), "usable in an address");
        forget_event(&services.core, id).await.unwrap();
        assert_eq!(event_logo_version(&services.core, id).await.unwrap(), None);
    }
}

