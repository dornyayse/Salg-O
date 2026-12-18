//! A person's own API keys: `GET`/`POST {ME_API_KEYS_PATH}`, `DELETE {ME_API_KEY_PATH}`.
//!
//! Any signed-in person may make keys for themselves, because a key can never do more than
//! they can (see [`crate::api_keys`]). Mounted with the user routes, so steel_online and every
//! machine serve it — over their own databases: a key made on the cloud opens nothing on a
//! laptop, and the other way round.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};

use crate::api::{ApiKeySummary, CreateApiKeyRequest, CreatedApiKey, ME_API_KEYS_PATH, ME_API_KEY_PATH};
use crate::auth::{AuthUser, FirebaseClaims};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

pub fn attach_api_keys(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(ME_API_KEYS_PATH, get(list_mine).post(create_mine))
            .route(ME_API_KEY_PATH, delete(revoke_mine))
            .with_state(services),
    )
}

async fn list_mine(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<Vec<ApiKeySummary>>> {
    let keys = crate::api_keys::list_for(services.events.core_handle_ref(), &claims.sub).await?;
    Ok(Json(keys.into_iter().map(ApiKeySummary::of).collect()))
}

async fn create_mine(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(body): Json<CreateApiKeyRequest>,
) -> ApiResult<(StatusCode, Json<CreatedApiKey>)> {
    issue(&services, &claims, body).await
}

/// Makes a key acting as `claims`. Shared with the administrators' screen, which makes one for
/// the administrator in the same way.
///
/// **The response is the only time the secret exists.** Nothing stores it.
pub(crate) async fn issue(
    services: &Services,
    claims: &FirebaseClaims,
    body: CreateApiKeyRequest,
) -> ApiResult<(StatusCode, Json<CreatedApiKey>)> {
    // Stored by id, which never changes, and only for an event the person can reach today: a
    // key for a race they cannot open would be a key that silently opens nothing.
    let event_id = match body.event_id.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
        None => None,
        Some(handle) => {
            let cache = crate::event_handle::HandleCache::default();
            let id = crate::event_handle::resolve(services, &cache, handle)
                .await
                .ok_or_else(|| ApiError::BadRequest("no such event".into()))?;
            crate::events_http::authorize(services, &id, claims)
                .await
                .map_err(|_| ApiError::BadRequest("no such event".into()))?;
            Some(id)
        }
    };
    let minted = crate::api_keys::create(
        services.events.core_handle_ref(),
        crate::api_keys::NewKey {
            name: &body.name,
            owner: &claims.sub,
            role: body.role,
            event_id,
            expires_at: body.expires_at,
        },
    )
    .await
    .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    // Named, not the secret: a log line is the one place a credential must never reach.
    tracing::info!(key = %minted.key.id, name = %minted.key.name, "API key issued");
    Ok((
        StatusCode::CREATED,
        Json(CreatedApiKey { secret: minted.secret, key: ApiKeySummary::of(minted.key) }),
    ))
}

/// Withdraws one of the caller's keys. Somebody else's is answered as missing, and a key
/// already gone answers 204 like the administrators' route.
async fn revoke_mine(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let core = services.events.core_handle_ref();
    match crate::api_keys::get(core, &id).await? {
        Some(key) if key.created_by != claims.sub => return Err(ApiError::NotFound),
        Some(_) => crate::api_keys::revoke(core, &id).await?,
        None => {}
    }
    tracing::info!(key = %id, "API key revoked by its owner");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::{attach_events, attach_plugins, http};
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::{json, Value};
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (Services::shared(core), dir)
    }

    fn app(services: &Arc<Services>) -> Router {
        let r = attach_events(http::router(), services.clone());
        let r = attach_plugins(r, services.clone());
        let r = crate::attach_users(r, services.clone());
        let r = http::attach_auth(
            r,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        );
        // The archive's gate, at the edge as in a server.
        crate::archive::guard(r, services.clone())
    }

    fn token(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "aud": PROJECT, "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now, "exp": now + 3600,
        }))
    }

    async fn call(services: &Arc<Services>, method: &str, uri: &str, bearer: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(bearer) = bearer {
            req = req.header("authorization", format!("Bearer {bearer}"));
        }
        let req = match body {
            Some(body) => req.header("content-type", "application/json").body(Body::from(body.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = app(services).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn cup() -> Value {
        json!({
            "name": "Cup",
            "schema": {
                "plugin_id": "multiday",
                "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
            },
        })
    }

    async fn event_owned_by(services: &Arc<Services>, uid: &str) -> String {
        let (status, made) =
            call(services, "POST", crate::api::EVENTS_PATH, Some(&token(uid)), Some(cup())).await;
        assert!(status.is_success(), "{made}");
        made["id"].as_str().unwrap().to_owned()
    }

    async fn key(services: &Arc<Services>, uid: &str, body: Value) -> String {
        let (status, made) = call(services, "POST", ME_API_KEYS_PATH, Some(&token(uid)), Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        made["secret"].as_str().unwrap().to_owned()
    }

    /// A key brings an archived race back as its owner would, by asking for it — but the bin is an
    /// owner's, and a key is never an owner: it neither sees, restores nor empties it.
    #[tokio::test]
    async fn a_key_brings_an_archived_race_back_and_leaves_the_bin_alone() {
        let (services, _dir) = services();
        crate::archive::test_store();
        let race = event_owned_by(&services, "anna").await;
        let (status, _) = call(
            &services,
            "POST",
            &format!("/api/events/{race}/plugins/multiday/data/categories"),
            Some(&token("anna")),
            Some(json!({ "name": "M21" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let event = services.events.get(&race).await.unwrap().unwrap();
        crate::archive::archive(&services, &event, "test").await.unwrap();

        let secret = key(&services, "anna", json!({ "name": "Claude", "role": "manager" })).await;
        let (status, body) = call(&services, "GET", &format!("/api/events/{race}"), Some(&secret), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["archived"].is_object(), "reading the race is not organising it: {body}");
        let (status, classes) =
            call(&services, "GET", &format!("/api/events/{race}/plugins/multiday/data/categories"), Some(&secret), None).await;
        assert_eq!((status, classes.as_array().map(Vec::len)), (StatusCode::OK, Some(1)), "brought back by the key: {classes}");
        assert!(services.events.get(&race).await.unwrap().unwrap().archived.is_none());

        let (status, _) = call(&services, "DELETE", &format!("/api/events/{race}"), Some(&token("anna")), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, bin) = call(&services, "GET", "/api/events/bin", Some(&secret), None).await;
        assert_eq!(bin, json!([]), "a key sees no bin");
        let (status, _) = call(&services, "POST", &format!("/api/events/bin/{race}/restore"), Some(&secret), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&services, "DELETE", &format!("/api/events/bin/{race}"), Some(&secret), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "a key cannot delete a race for good");
        let (status, back) = call(&services, "POST", &format!("/api/events/bin/{race}/restore"), Some(&token("anna")), None).await;
        assert_eq!(status, StatusCode::OK, "{back}");
    }

    /// A key reads what its owner can read, as its owner, and nothing they cannot.
    #[tokio::test]
    async fn a_key_reads_as_its_owner() {
        let (services, _dir) = services();
        let mine = event_owned_by(&services, "anna").await;
        let theirs = event_owned_by(&services, "bela").await;
        let secret = key(&services, "anna", json!({ "name": "Claude" })).await;

        let (status, _) = call(&services, "GET", &format!("/api/events/{mine}"), Some(&secret), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call(&services, "GET", &format!("/api/events/{theirs}"), Some(&secret), None).await;
        assert_ne!(status, StatusCode::OK, "a key opened somebody else's race");

        let (status, _) = call(&services, "GET", &format!("/api/events/{mine}"), Some("steel_ak_nonsense"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    /// A key for every event opens races that did not exist when it was made, and races its
    /// owner was given a role on afterwards — "every event" is a rule, not a list.
    #[tokio::test]
    async fn a_key_for_every_event_opens_races_made_after_it() {
        let (services, _dir) = services();
        let secret = key(&services, "anna", json!({ "name": "Claude", "role": "manager" })).await;

        let later = event_owned_by(&services, "anna").await;
        let (status, body) = call(&services, "GET", &format!("/api/events/{later}"), Some(&secret), None).await;
        assert_eq!(status, StatusCode::OK, "a race made after the key: {body}");
        assert_eq!(body["role"], "manager", "capped at the key's role");

        // Somebody else's race, on which she is made a manager only now.
        let theirs = event_owned_by(&services, "bela").await;
        let (status, _) = call(&services, "GET", &format!("/api/events/{theirs}"), Some(&secret), None).await;
        assert_ne!(status, StatusCode::OK, "not hers yet");
        let (status, body) = call(
            &services,
            "PUT",
            &format!("/api/events/{theirs}/members/anna"),
            Some(&token("bela")),
            Some(json!({ "role": "manager" })),
        )
        .await;
        assert!(status.is_success(), "{body}");
        let (status, _) = call(&services, "GET", &format!("/api/events/{theirs}"), Some(&secret), None).await;
        assert_eq!(status, StatusCode::OK, "a role given after the key was made");

        // And the list, which is how an assistant finds them.
        let (status, listed) = call(&services, "GET", "/api/events?limit=50", Some(&secret), None).await;
        assert_eq!(status, StatusCode::OK, "{listed}");
        let ids: Vec<&str> = listed["items"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap()).collect();
        assert!(ids.contains(&later.as_str()) && ids.contains(&theirs.as_str()), "{ids:?}");
    }

    /// A read-only key cannot write even where its owner is the owner.
    #[tokio::test]
    async fn a_read_only_key_cannot_write() {
        let (services, _dir) = services();
        let mine = event_owned_by(&services, "anna").await;
        let secret = key(&services, "anna", json!({ "name": "reader" })).await;
        let (status, body) =
            call(&services, "PATCH", &format!("/api/events/{mine}"), Some(&secret), Some(json!({ "name": "Renamed" }))).await;
        // Refused the way every role check refuses: as not found.
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

        let writer = key(&services, "anna", json!({ "name": "writer", "role": "manager" })).await;
        let (status, body) =
            call(&services, "PATCH", &format!("/api/events/{mine}"), Some(&writer), Some(json!({ "name": "Renamed" }))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    /// What no event role governs is closed to every key: making events, making more keys.
    #[tokio::test]
    async fn a_key_cannot_make_events_or_keys() {
        let (services, _dir) = services();
        let secret = key(&services, "anna", json!({ "name": "writer", "role": "manager" })).await;
        let (status, _) =
            call(&services, "POST", crate::api::EVENTS_PATH, Some(&secret), Some(cup())).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = call(&services, "POST", ME_API_KEYS_PATH, Some(&secret), Some(json!({ "name": "x" }))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = call(&services, "GET", ME_API_KEYS_PATH, Some(&secret), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn a_key_for_one_event_opens_only_that_one() {
        let (services, _dir) = services();
        let first = event_owned_by(&services, "anna").await;
        let second = event_owned_by(&services, "anna").await;
        let secret = key(&services, "anna", json!({ "name": "Saturday", "event_id": first })).await;
        let (status, _) = call(&services, "GET", &format!("/api/events/{first}"), Some(&secret), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call(&services, "GET", &format!("/api/events/{second}"), Some(&secret), None).await;
        assert_ne!(status, StatusCode::OK);

        // Nor for a race its maker cannot open.
        let theirs = event_owned_by(&services, "bela").await;
        let (status, _) = call(
            &services, "POST", ME_API_KEYS_PATH, Some(&token("anna")),
            Some(json!({ "name": "x", "event_id": theirs })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// Each person lists and withdraws their own, and nobody else's.
    #[tokio::test]
    async fn people_see_and_withdraw_only_their_own_keys() {
        let (services, _dir) = services();
        let secret = key(&services, "anna", json!({ "name": "anna's" })).await;
        key(&services, "bela", json!({ "name": "bela's" })).await;

        let (_, listed) = call(&services, "GET", ME_API_KEYS_PATH, Some(&token("anna")), None).await;
        let rows = listed.as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "anna's");
        assert!(!listed.to_string().contains(&secret));
        let id = rows[0]["id"].as_str().unwrap().to_owned();

        let (status, _) = call(&services, "DELETE", &format!("{ME_API_KEYS_PATH}/{id}"), Some(&token("bela")), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&services, "DELETE", &format!("{ME_API_KEYS_PATH}/{id}"), Some(&token("anna")), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = call(&services, "GET", "/api/me", Some(&secret), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "a withdrawn key still worked");
    }

    /// Using a key leaves its owner's profile as their own sign-in left it. A key's claims
    /// carry no email, and recording them once erased the owner's.
    #[tokio::test]
    async fn using_a_key_does_not_rewrite_its_owners_profile() {
        let (services, _dir) = services();
        let now = jsonwebtoken::get_current_timestamp();
        let signed_in = mint(&json!({
            "sub": "anna", "email": "anna@example.org", "email_verified": true, "name": "Anna",
            "aud": PROJECT, "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now, "exp": now + 3600,
        }));
        let (status, _) = call(&services, "GET", "/api/me", Some(&signed_in), None).await;
        assert_eq!(status, StatusCode::OK);
        let secret = key(&services, "anna", json!({ "name": "Claude" })).await;
        let (status, me) = call(&services, "GET", "/api/me", Some(&secret), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(me["name"], "Anna", "the history names the person");
        let profile = services.users.get("anna").await.unwrap().unwrap();
        assert_eq!(profile.email.as_deref(), Some("anna@example.org"));
        assert!(profile.email_verified);
    }

    /// An administrator's key is a key, not an administrator.
    #[tokio::test]
    async fn an_administrators_key_is_not_an_administrator() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = crate::SuperAdmins::new(["root".to_owned()], []);
        let services = Arc::new(Services::with_super_admins(core, admins));
        let theirs = event_owned_by(&services, "bela").await;
        let secret = key(&services, "root", json!({ "name": "root's" })).await;
        let (status, _) = call(&services, "GET", &format!("/api/events/{theirs}"), Some(&token("root")), None).await;
        assert_eq!(status, StatusCode::OK, "the administrator themselves can");
        let (status, _) = call(&services, "GET", &format!("/api/events/{theirs}"), Some(&secret), None).await;
        assert_ne!(status, StatusCode::OK, "the administrator's key opened a race they are not on");
        let (_, me) = call(&services, "GET", "/api/me", Some(&secret), None).await;
        assert_eq!(me["super_admin"], false);
    }
}
