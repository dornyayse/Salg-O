//! A person deleting their own account: `GET` and `DELETE {ME_ACCOUNT_PATH}`.
//!
//! Required by both stores (Google Play and the App Store want deletion startable inside the
//! app) and by the privacy notice. The public page saying what happens is `/delete-account`;
//! this is the act. Mounted by **steel_online only**, beside account creation, because the last
//! step deletes the Firebase account and that takes the service-account key
//! ([`crate::firebase_accounts`]). A machine has no route and the page asks the cloud.
//!
//! **Refused rather than half-done** where deleting would leave something nobody can reach:
//! the only owner of a race or a club (hand it over first), an administrator set in the
//! server's configuration, or the deployment's last administrator. `GET` lists those, so the
//! page can say so before anybody presses anything.
//!
//! **Erased:** memberships of every race and club, an administrator grant, API keys,
//! favourites, what the cloud remembers of club roles, and the profile with every earlier
//! version of it. **Kept:** what a race recorded — entries, results, card reads and the history
//! of who changed what, where the uid stays as a meaningless string once nobody holds it.
//!
//! **Order matters.** steel's records first and Firebase last: if Google fails, the person is
//! still signed in and can press again; the other way round would leave records behind an
//! account nobody can sign in to ask about.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::api::ME_ACCOUNT_PATH;
use crate::audit::Actor;
use crate::auth::{AuthUser, FirebaseClaims};
use crate::firebase_accounts::{AccountError, FirebaseAccounts};
use crate::http_error::{ApiError, ApiResult};
use crate::org::OrgRole;
use crate::rbac::Role;
use crate::services::Services;

/// Something that has to be settled before the account can go.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Blocker {
    /// The only owner of a race: it would be left with nobody able to run it.
    OnlyOwnerOfEvent { id: String, slug: String, name: String },
    /// The only owner of a club.
    OnlyOwnerOfOrganisation { id: String, slug: String, name: String },
    /// An administrator named in the server's configuration, which no request can change.
    ConfiguredAdministrator,
    /// Nobody would be left to administer the deployment.
    LastAdministrator,
}

/// `GET {ME_ACCOUNT_PATH}`: whether the account can be deleted now, and if not, why.
#[derive(Debug, Serialize)]
pub struct DeletionCheck {
    pub blockers: Vec<Blocker>,
}

/// What a deletion took away, so the page can say it.
#[derive(Debug, Default, Serialize)]
pub struct Deleted {
    pub events: usize,
    pub organisations: usize,
    pub api_keys: usize,
}

/// What stands in the way of deleting `claims`'s account.
pub async fn blockers(services: &Services, claims: &FirebaseClaims) -> anyhow::Result<Vec<Blocker>> {
    let uid = claims.sub.as_str();
    let mut found = Vec::new();

    for event in services.events.list().await? {
        if event.role_of(uid) == Some(Role::Owner) && event.owner_count() == 1 {
            found.push(Blocker::OnlyOwnerOfEvent { id: event.id, slug: event.slug, name: event.name });
        }
    }
    for org in services.orgs.all().await? {
        if org.role_of(uid) == Some(OrgRole::Owner) && org.owner_count() == 1 {
            found.push(Blocker::OnlyOwnerOfOrganisation { id: org.id, slug: org.slug, name: org.name });
        }
    }

    let admins = &services.super_admins;
    let verified = claims.email_verified.unwrap_or(false);
    if admins.is_configured_uid(uid) || admins.is_configured_email(claims.email.as_deref(), verified) {
        found.push(Blocker::ConfiguredAdministrator);
    } else if admins.covers(uid, claims.email.as_deref(), verified)
        && crate::super_admin_http::administrators_without(services, uid).await?.is_empty()
    {
        found.push(Blocker::LastAdministrator);
    }
    Ok(found)
}

/// Removes everything steel holds about `uid` that is the person's rather than a race's.
pub async fn erase(services: &Services, uid: &str) -> anyhow::Result<Deleted> {
    let mut deleted = Deleted::default();
    let actor = Actor::user(uid);

    for event in services.events.list().await? {
        if event.role_of(uid).is_some() {
            services.events.remove_member(&event.id, uid, &actor).await?;
            deleted.events += 1;
        }
    }
    for org in services.orgs.all().await? {
        if org.role_of(uid).is_some() {
            services.orgs.remove_member(&org.id, uid).await?;
            deleted.organisations += 1;
        }
    }

    let grants = crate::admin_grants::AdminGrantStore::new(services.core.clone());
    if grants.load().await?.granted.contains_key(uid) {
        grants.revoke(uid).await?;
        grants.apply_to(&services.super_admins).await?;
    }

    for key in crate::api_keys::list_for(&services.core, uid).await? {
        crate::api_keys::revoke(&services.core, &key.id).await?;
        deleted.api_keys += 1;
    }
    crate::favourites::forget(&services.core, uid).await?;
    crate::public_profile::forget(&services.core, uid).await?;
    crate::person::forget(&services.core, uid).await?;
    crate::preferences::forget(&services.core, uid).await?;
    crate::avatars::forget_user(&services.core, uid).await?;
    crate::acting::forget(&services.core, uid).await?;
    crate::cloud_org_roles::forget(&services.core, uid).await?;
    services.users.erase(uid).await?;
    Ok(deleted)
}

#[derive(Clone)]
struct DeletionState {
    services: Arc<Services>,
    accounts: Arc<FirebaseAccounts>,
}

/// Adds the two routes. Mount **before** [`attach_auth`](crate::http::attach_auth), and only
/// where the service-account key is.
pub fn attach_account_deletion(
    router: Router,
    services: Arc<Services>,
    accounts: Arc<FirebaseAccounts>,
) -> Router {
    router.merge(
        Router::new()
            .route(ME_ACCOUNT_PATH, get(check).delete(delete_account))
            .with_state(DeletionState { services, accounts }),
    )
}

/// A person's own session only. An API key acts as its maker but is not them, and deleting
/// somebody is not a thing a key does (`api_keys::gate` refuses the `DELETE` before this).
fn the_person(claims: &FirebaseClaims) -> ApiResult<()> {
    if claims.key.is_some() {
        return Err(ApiError::BadRequest("an API key cannot delete an account".to_owned()));
    }
    Ok(())
}

async fn check(
    State(state): State<DeletionState>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<DeletionCheck>> {
    the_person(&claims)?;
    Ok(Json(DeletionCheck { blockers: blockers(&state.services, &claims).await? }))
}

async fn delete_account(
    State(state): State<DeletionState>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<Deleted>> {
    the_person(&claims)?;
    if !blockers(&state.services, &claims).await?.is_empty() {
        return Err(ApiError::BadRequest(
            "this account cannot be deleted yet — see what is listed on the page".to_owned(),
        ));
    }

    let deleted = erase(&state.services, &claims.sub).await?;
    match state.accounts.delete(&claims.sub).await {
        Ok(()) => {}
        Err(AccountError::Refused(message)) => return Err(ApiError::BadRequest(message)),
        Err(AccountError::Failed(e)) => return Err(ApiError::Internal(e)),
    }
    tracing::info!(uid = %claims.sub, "an account was deleted by its owner");
    Ok(Json(deleted))
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::auth::FirebaseClaims;

    fn claims(uid: &str) -> FirebaseClaims {
        FirebaseClaims {
            sub: uid.to_owned(),
            email: Some(format!("{uid}@club.hu")),
            email_verified: Some(true),
            name: Some(uid.to_owned()),
            picture: None,
            exp: 0,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        }
    }

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = steel_core::Core::open(dir.path().join("db.redb")).unwrap();
        (Services::shared(core), dir)
    }

    #[tokio::test]
    async fn the_only_owner_of_a_race_is_asked_to_hand_it_over_first() {
        let (services, _dir) = services();
        services.users.record(&claims("anna")).await.unwrap();
        let race = services
            .events
            .create_owned_by("Tavaszi kupa", "anna", &Actor::user("anna"))
            .await
            .unwrap()
            .id;

        let found = blockers(&services, &claims("anna")).await.unwrap();
        assert!(
            matches!(&found[..], [Blocker::OnlyOwnerOfEvent { id, .. }] if *id == race),
            "{found:?}"
        );

        // A second owner settles it, and deleting then leaves the race with that owner.
        services.events.set_member(&race, "bela", Role::Owner, &Actor::user("anna")).await.unwrap();
        assert!(blockers(&services, &claims("anna")).await.unwrap().is_empty());
        let deleted = erase(&services, "anna").await.unwrap();
        assert_eq!(deleted.events, 1);
        let after = services.events.get(&race).await.unwrap().unwrap();
        assert_eq!(after.role_of("anna"), None);
        assert_eq!(after.role_of("bela"), Some(Role::Owner));
    }

    #[tokio::test]
    async fn the_profile_and_its_history_go_and_do_not_come_back() {
        let (services, _dir) = services();
        services.users.record(&claims("anna")).await.unwrap();
        let mut renamed = claims("anna");
        renamed.name = Some("Anna Kovács".to_owned());
        services.users.record(&renamed).await.unwrap();
        let history = |core: steel_core::Core| async move {
            core.keys_by_prefix(crate::user::USERS_NAMESPACE, "_change:anna:").await.unwrap().len()
        };
        assert!(history(services.core.clone()).await > 0);

        erase(&services, "anna").await.unwrap();
        assert!(services.users.get("anna").await.unwrap().is_none());
        assert_eq!(history(services.core.clone()).await, 0, "earlier versions are copies of the name");

        // A token issued before the deletion is still valid for up to an hour.
        assert!(services.users.record(&claims("anna")).await.is_err());
        assert!(services.users.get("anna").await.unwrap().is_none());
        // Somebody else is unaffected.
        services.users.record(&claims("bela")).await.unwrap();
    }

    #[tokio::test]
    async fn keys_and_favourites_go_with_it() {
        let (services, _dir) = services();
        services.users.record(&claims("anna")).await.unwrap();
        crate::api_keys::create(
            &services.core,
            crate::api_keys::NewKey {
                name: "script",
                owner: "anna",
                role: Role::Viewer,
                event_id: None,
                expires_at: None,
            },
        )
        .await
        .unwrap();
        crate::favourites::set(&services.core, "anna", "some-race", true).await.unwrap();

        let deleted = erase(&services, "anna").await.unwrap();
        assert_eq!(deleted.api_keys, 1);
        assert!(crate::api_keys::list_for(&services.core, "anna").await.unwrap().is_empty());
        assert!(crate::favourites::of(&services.core, "anna").await.unwrap().is_empty());
    }

    mod routes {
        use super::*;
        use crate::custom_token::tests_support::a_key;
        use crate::{http, SuperAdmins};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use serde_json::json;
        use tower::ServiceExt;

        const PROJECT: &str = "steel-test-project";
        const ROOT: &str = "root-uid";

        fn services() -> (Arc<Services>, tempfile::TempDir) {
            let dir = tempfile::tempdir().unwrap();
            let core = steel_core::Core::open(dir.path().join("db.redb")).unwrap();
            let admins = SuperAdmins::new([ROOT.to_owned()], []);
            (Arc::new(Services::with_super_admins(core, admins)), dir)
        }

        /// Google is an address nothing answers on: every refusal tested here has to be
        /// decided before anything is sent.
        fn app(services: Arc<Services>) -> Router {
            let accounts = Arc::new(
                FirebaseAccounts::new(a_key(), PROJECT.to_owned()).against("http://127.0.0.1:1"),
            );
            let router = attach_account_deletion(http::router(), services.clone(), accounts);
            http::attach_auth(
                router,
                Arc::new(crate::auth::tests::verifier_with_test_key()),
                services.super_admins.clone(),
                Some(services.clone()),
            )
        }

        async fn ask(services: &Arc<Services>, method: &str, uid: &str) -> (StatusCode, String) {
            let now = jsonwebtoken::get_current_timestamp();
            let token = crate::auth::tests::mint(&json!({
                "sub": uid, "aud": PROJECT,
                "iss": format!("https://securetoken.google.com/{PROJECT}"),
                "iat": now - 10, "exp": now + 3600,
            }));
            let response = app(services.clone())
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(ME_ACCOUNT_PATH)
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (status, String::from_utf8_lossy(&body).into_owned())
        }

        #[tokio::test]
        async fn a_configured_administrator_is_told_and_refused() {
            let (services, _dir) = services();
            services.users.record(&claims(ROOT)).await.unwrap();
            let (status, body) = ask(&services, "GET", ROOT).await;
            assert_eq!(status, StatusCode::OK);
            assert!(body.contains("configured_administrator"), "{body}");

            let (status, _) = ask(&services, "DELETE", ROOT).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert!(services.users.get(ROOT).await.unwrap().is_some(), "nothing was erased");
        }

        #[tokio::test]
        async fn the_only_owner_of_a_race_keeps_everything_until_it_is_handed_over() {
            let (services, _dir) = services();
            services
                .events
                .create_owned_by("Tavaszi kupa", "anna", &Actor::user("anna"))
                .await
                .unwrap();
            let (_, body) = ask(&services, "GET", "anna").await;
            assert!(body.contains("only_owner_of_event") && body.contains("Tavaszi kupa"), "{body}");

            let (status, _) = ask(&services, "DELETE", "anna").await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            let race = services.events.list().await.unwrap().remove(0);
            assert_eq!(race.role_of("anna"), Some(Role::Owner));
        }

        #[tokio::test]
        async fn nobody_with_nothing_in_the_way_gets_an_empty_list() {
            let (services, _dir) = services();
            let (status, body) = ask(&services, "GET", "bela").await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, r#"{"blockers":[]}"#);
        }
    }
}
