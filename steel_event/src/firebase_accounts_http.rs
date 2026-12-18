//! `POST /api/super-admin/accounts` — an administrator makes somebody an account.
//!
//! Mounted **only** where the service-account key is, which is steel_online (see
//! [`crate::firebase_accounts`] for what that key can do and why it travels nowhere). A
//! deployment without one has no route here at all, and the dialog in the frontend reads
//! the resulting 404 as "not configured on this deployment" rather than as an error.
//!
//! The administrator check is the same one every other `/api/super-admin/*` handler makes,
//! against the same accessor, and it is repeated here rather than inherited: this is the
//! single route in steel that can create an identity, and it is not going to depend on a
//! router being assembled in the right order.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};

use crate::api::SUPER_ADMIN_ACCOUNTS_PATH;
use crate::auth::AuthUser;
use crate::firebase_accounts::{AccountError, CreatedAccount, FirebaseAccounts, NewAccount};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// What the handler needs: who is asking, and the key to act with.
#[derive(Clone)]
struct AccountsState {
    services: Arc<Services>,
    accounts: Arc<FirebaseAccounts>,
}

/// Adds the account-creation route. Mount **before**
/// [`attach_auth`](crate::http::attach_auth), like the other administrator routes.
pub fn attach_admin_accounts(
    router: Router,
    services: Arc<Services>,
    accounts: Arc<FirebaseAccounts>,
) -> Router {
    let route = Router::new()
        .route(SUPER_ADMIN_ACCOUNTS_PATH, post(create_account))
        .with_state(AccountsState { services, accounts });

    router.merge(route)
}

/// `POST /api/super-admin/accounts` — create an email-and-password account.
///
/// Answers 404 to everybody who is not a global administrator, like the rest of that
/// surface: a route that can make accounts should not confirm its own existence to somebody
/// who cannot use it.
async fn create_account(
    State(state): State<AccountsState>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Json(request): Json<NewAccount>,
) -> ApiResult<Json<CreatedAccount>> {
    if !state.services.is_super_admin(&claims, crate::auth::bearer(&headers)).await {
        return Err(ApiError::NotFound);
    }

    match state.accounts.create(&request).await {
        Ok(made) => {
            // On the list straight away, marked as not signed in yet. Without this the
            // account is invisible until its owner first opens the application, and an
            // administrator who has just made one reads that as a failure.
            //
            // A failure to record is *not* a failure to create: the account exists at
            // Google either way, and answering with an error would invite the
            // administrator to make a second one.
            if let Err(e) = state
                .services
                .users
                .record_created(
                    &made.uid,
                    Some(made.email.clone()),
                    made.display_name.clone(),
                    request.email_verified,
                )
                .await
            {
                tracing::warn!(uid = %made.uid, "created the account but could not cache its profile: {e:#}");
            }
            // Who made it, for whom, and nothing else. Deliberately a log line: this is the
            // one operation here that the audit trail does not cover, because that trail is
            // a record of a *race* and an account belongs to no event.
            tracing::info!(
                by = %claims.sub,
                uid = %made.uid,
                email = %made.email,
                "an administrator created an account"
            );
            Ok(Json(made))
        }
        Err(AccountError::Refused(why)) => Err(ApiError::BadRequest(why)),
        Err(AccountError::Failed(e)) => Err(ApiError::Internal(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::custom_token::tests_support::a_key;
    use crate::{attach_orgs, http, Services, SuperAdmins};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";
    const ROOT: &str = "root-uid";

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = SuperAdmins::new([ROOT.to_owned()], []);
        (Arc::new(Services::with_super_admins(core, admins)), dir)
    }

    /// A router whose Google is a hostname that does not resolve.
    ///
    /// Which is the point: every test here asserts that the answer is decided *before*
    /// anything is sent, so a test that accidentally reaches the network fails rather than
    /// passing slowly. The one path that would go out — an administrator with a valid
    /// request — is not tested, for the reason the certificate issuer is not: a mock of
    /// Google's identity service would only prove the mock agrees with itself.
    fn app(services: Arc<Services>) -> Router {
        let accounts = Arc::new(
            crate::firebase_accounts::FirebaseAccounts::new(a_key(), PROJECT.to_owned())
                .against("http://127.0.0.1:1"),
        );
        let router = attach_orgs(http::router(), services.clone());
        let router = attach_admin_accounts(router, services.clone(), accounts);
        http::attach_auth(
            router,
            Arc::new(crate::auth::tests::verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        )
    }

    fn token_for(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        crate::auth::tests::mint(&json!({
            "sub": uid,
            "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10,
            "exp": now + 3600,
        }))
    }

    async fn post_account(services: &Arc<Services>, uid: &str, body: serde_json::Value) -> (StatusCode, String) {
        let response = app(services.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(SUPER_ADMIN_ACCOUNTS_PATH)
                    .header("authorization", format!("Bearer {}", token_for(uid)))
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    #[tokio::test]
    async fn somebody_who_is_not_an_administrator_is_told_nothing() {
        let (services, _dir) = services();
        let (status, _) = post_account(
            &services,
            "somebody-else",
            json!({ "email": "anna@club.hu", "password": "a-good-password" }),
        )
        .await;
        // Not 403: the existence of a route that creates accounts is not something to
        // confirm to a caller who may not use it.
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_request_that_cannot_work_is_refused_before_google_is_asked() {
        let (services, _dir) = services();

        let (status, body) = post_account(
            &services,
            ROOT,
            json!({ "email": "anna@club.hu", "password": "short" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("8"), "{body}");

        let (status, body) =
            post_account(&services, ROOT, json!({ "email": "anna", "password": "a-good-password" }))
                .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("email address"), "{body}");
    }

    #[tokio::test]
    async fn a_deployment_without_the_key_has_no_route() {
        // What a checkout and a small deployment look like: `attach_admin_accounts` is
        // never called, so the path is not routed at all.
        let (services, _dir) = services();
        let router = http::attach_auth(
            attach_orgs(http::router(), services.clone()),
            Arc::new(crate::auth::tests::verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        );
        let response = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(SUPER_ADMIN_ACCOUNTS_PATH)
                    .header("authorization", format!("Bearer {}", token_for(ROOT)))
                    .header("content-type", "application/json")
                    .body(Body::from(json!({}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
