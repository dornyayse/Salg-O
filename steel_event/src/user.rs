//! Stored user profiles.
//!
//! Firebase remains the source of truth for identity — steel never authenticates anyone
//! itself. What this adds is a **local cache of the identity claims steel has already
//! seen**, so a uid can be shown as a name.
//!
//! Why it is needed at all: membership everywhere is keyed by uid, and the Firebase
//! *client* SDK cannot look a uid up. Resolving one to a display name would otherwise
//! require the Admin SDK and a service-account key. Instead every verified token is
//! recorded as it arrives, which needs no extra credentials and no extra network call.
//!
//! The consequence, stated plainly: a user exists here only **after they have signed in
//! at least once**. Invite somebody who has never used steel and their uid is unknown
//! until they do — which is exactly why invitations are addressed by email instead.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use steel_core::Core;

use crate::auth::FirebaseClaims;

/// Namespace under which every [`UserProfile`] is stored, keyed by uid.
pub const USERS_NAMESPACE: &str = "users";

/// Uids whose owners deleted their account, each with when (`crate::account_deletion`).
///
/// An ID token stays valid for up to an hour after the account behind it is gone, and every
/// verified token is recorded — so without this, a request already on its way would write the
/// profile straight back. Read only where a profile is about to be *created*, so it costs
/// nothing on the ordinary path. Holds a uid and a date, nothing that names anybody.
const DELETED_NAMESPACE: &str = "deleted_accounts";

/// What steel remembers about a person, all of it copied from a verified ID token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserProfile {
    /// Firebase uid; also the storage key.
    pub uid: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: bool,
    /// Display name, when the provider supplied one. Google sign-in fills this in;
    /// email/password accounts only have it if `updateProfile` was called at sign-up.
    #[serde(default)]
    pub name: Option<String>,
    /// Avatar URL from the provider, if any.
    #[serde(default)]
    pub picture: Option<String>,
    /// RFC3339, first time steel saw a token for this uid.
    pub first_seen: String,
    /// RFC3339, last time the stored claims were refreshed.
    pub last_seen: String,
    /// Whether this profile came from an administrator creating the account rather than
    /// from a token arriving.
    ///
    /// The list on the administration page was "everybody steel has seen a token for",
    /// which made an account created two minutes ago invisible until its owner signed in —
    /// so creating one looked like it had failed. It appears immediately now, and this is
    /// what lets the page say the honest thing about it rather than showing a first-seen
    /// time that is really a made-at time.
    ///
    /// `default` false: every profile written before this existed came from a token, which
    /// is exactly what false means.
    #[serde(default)]
    pub never_signed_in: bool,
}

impl UserProfile {
    /// The best human label available: name, else email, else the bare uid.
    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .or(self.email.as_deref())
            .unwrap_or(&self.uid)
    }

    /// Whether the identity fields differ from `claims` — i.e. whether a write is
    /// actually needed.
    fn differs_from(&self, claims: &FirebaseClaims) -> bool {
        // The flag counts as a difference, or the first sign-in of a created account would
        // be skipped by the "nothing changed" short-circuit and the row would say "not
        // signed in yet" for ever.
        self.never_signed_in
            || self.email != claims.email
            || self.email_verified != claims.email_verified.unwrap_or(false)
            || self.name != claims.name
            || self.picture != claims.picture
    }
}

/// A store for [`UserProfile`] documents.
pub struct UserStore {
    core: Core,
}

impl UserStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    pub async fn get(&self, uid: &str) -> Result<Option<UserProfile>> {
        self.core.get(USERS_NAMESPACE, uid).await
    }

    /// Resolves several uids at once. Unknown uids are simply absent from the result.
    pub async fn get_many(&self, uids: &[&str]) -> Result<Vec<UserProfile>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let found = self.core.mget::<UserProfile>(USERS_NAMESPACE, uids, "$").await?;
        Ok(found.into_iter().flatten().collect())
    }

    /// Every stored profile.
    pub async fn all(&self) -> Result<Vec<UserProfile>> {
        let pairs = self.core.get_by_prefix::<UserProfile>(USERS_NAMESPACE, "", "$").await?;
        Ok(pairs.into_iter().map(|(_, u)| u).collect())
    }

    /// Records what a verified token says about its bearer.
    ///
    /// Writes **only when something changed**, because every write also appends a
    /// change-log entry — refreshing on each request would bury the audit trail under
    /// one entry per page load for no information gained.
    pub async fn record(&self, claims: &FirebaseClaims) -> Result<UserProfile> {
        let now = chrono::Utc::now().to_rfc3339();
        // A key's claims carry no email or picture by design; recording them would erase the
        // owner's real ones. The profile is the person's, written when they sign in.
        if claims.key.is_some() {
            if let Some(existing) = self.get(&claims.sub).await? {
                return Ok(existing);
            }
            anyhow::bail!("an API key's owner has no profile here");
        }

        if let Some(existing) = self.get(&claims.sub).await? {
            if !existing.differs_from(claims) {
                return Ok(existing);
            }
            let updated = UserProfile {
                email: claims.email.clone(),
                email_verified: claims.email_verified.unwrap_or(false),
                name: claims.name.clone(),
                picture: claims.picture.clone(),
                last_seen: now,
                // They have now signed in, whatever this profile was created by.
                never_signed_in: false,
                // first_seen is never rewritten.
                ..existing
            };
            self.core
                .set(
                    USERS_NAMESPACE,
                    &updated.uid,
                    &updated,
                    json!({ "op": "update_user_profile" }),
                )
                .await?;
            return Ok(updated);
        }

        if self.core.get::<String>(DELETED_NAMESPACE, &claims.sub).await?.is_some() {
            anyhow::bail!("that account was deleted");
        }

        let profile = UserProfile {
            uid: claims.sub.clone(),
            email: claims.email.clone(),
            email_verified: claims.email_verified.unwrap_or(false),
            name: claims.name.clone(),
            picture: claims.picture.clone(),
            first_seen: now.clone(),
            last_seen: now,
            never_signed_in: false,
        };
        self.core
            .set(
                USERS_NAMESPACE,
                &profile.uid,
                &profile,
                json!({ "op": "create_user_profile" }),
            )
            .await?;
        Ok(profile)
    }

    /// Forgets `uid` for good: the profile, every earlier version of it in the change log
    /// (each one a copy of the name and address), and a marker that keeps it from coming back.
    ///
    /// Untracked, because a change entry recording the deletion would be one more copy of what
    /// is being deleted.
    pub async fn erase(&self, uid: &str) -> Result<()> {
        self.core
            .set_untracked(DELETED_NAMESPACE, uid, &chrono::Utc::now().to_rfc3339())
            .await?;
        for key in self.core.keys_by_prefix(USERS_NAMESPACE, &format!("_change:{uid}:")).await? {
            self.core.delete_untracked(USERS_NAMESPACE, &key).await?;
        }
        self.core.delete_untracked(USERS_NAMESPACE, uid).await
    }

    /// Records an account an administrator has just created, so it is on the list before
    /// its owner has ever opened the application.
    ///
    /// Everything else here is written from a *verified token*, which is the right rule:
    /// steel does not invent identities. This is the one exception and barely one — the
    /// account was created through [`crate::firebase_accounts`] a moment ago, and these are
    /// the values Firebase confirmed storing.
    ///
    /// Why it exists: the list was "everybody steel has seen a token for", so an account
    /// created two minutes ago was invisible until its owner first signed in, and creating
    /// one looked like it had silently failed.
    ///
    /// Refuses to overwrite an existing profile. That would mean Firebase reissued a uid,
    /// which does not happen — and if it somehow did, the token-derived profile is the one
    /// worth keeping.
    pub async fn record_created(
        &self,
        uid: &str,
        email: Option<String>,
        name: Option<String>,
        email_verified: bool,
    ) -> Result<UserProfile> {
        if let Some(existing) = self.get(uid).await? {
            return Ok(existing);
        }
        let now = chrono::Utc::now().to_rfc3339();
        let profile = UserProfile {
            uid: uid.to_owned(),
            email,
            email_verified,
            name,
            picture: None,
            first_seen: now.clone(),
            last_seen: now,
            never_signed_in: true,
        };
        self.core
            .set(
                USERS_NAMESPACE,
                &profile.uid,
                &profile,
                json!({ "op": "create_user_profile", "by": "administrator" }),
            )
            .await?;
        Ok(profile)
    }
}

// ---- HTTP -------------------------------------------------------------------

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};

use crate::api::{PublicUser, USERS_PATH};
use crate::auth::AuthUser;
use crate::http_error::ApiResult;
use crate::services::Services;

/// Adds `GET /api/users?uids=a,b,c`. Mount **before**
/// [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_users(router: Router, services: Arc<Services>) -> Router {
    let router = crate::api_keys_http::attach_api_keys(router, services.clone());
    router.merge(Router::new().route(USERS_PATH, get(resolve_users)).with_state(services))
}

/// Resolves a batch of uids to display names.
///
/// Open to any authenticated caller by design — you cannot review a member list without
/// being able to name the members — which is why [`PublicUser`] carries no email. Uids
/// that steel has never seen are simply absent from the response rather than an error;
/// a member who has not signed in since profiles existed is a normal state, not a fault.
async fn resolve_users(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult<Json<Vec<PublicUser>>> {
    let raw = params.get("uids").cloned().unwrap_or_default();
    let uids: Vec<&str> = raw.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();

    let admin = services.super_admins.contains(&claims);
    let typed: HashMap<String, crate::person::PersonDetails> =
        crate::person::details_of(&services.core, &uids).await?.into_iter().collect();
    Ok(Json(
        services
            .users
            .get_many(&uids)
            .await?
            .into_iter()
            .map(|u| {
                let details = typed.get(&u.uid).cloned();
                let mut public = public_user(u, admin);
                if let Some(details) = details {
                    if let Some(name) = details.full_name() {
                        public.name = Some(name);
                        public.email_name = None;
                    }
                    let view = details.view();
                    if let Some(tag) = view.tag {
                        public.nickname = Some(format!("{}#{tag}", view.nickname));
                    }
                }
                public
            })
            .collect(),
    ))
}

/// A profile as another signed-in person may see it: the name, or — with none — what the
/// address says before the `@`; the whole address only for an administrator.
fn public_user(u: UserProfile, admin: bool) -> PublicUser {
    let email_name = match (&u.name, &u.email) {
        (None, Some(email)) => email.split('@').next().filter(|s| !s.is_empty()).map(str::to_owned),
        _ => None,
    };
    PublicUser { uid: u.uid, name: u.name, picture: u.picture, email_name, email: if admin { u.email } else { None }, nickname: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(sub: &str, name: Option<&str>, email: Option<&str>) -> FirebaseClaims {
        FirebaseClaims {
            sub: sub.to_owned(),
            email: email.map(str::to_owned),
            email_verified: Some(true),
            name: name.map(str::to_owned),
            picture: None,
            exp: 0,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        }
    }

    fn store() -> (UserStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (UserStore::new(core), dir)
    }

    /// Nameless accounts are named by their address's local part; the address is an
    /// administrator's to see.
    #[tokio::test]
    async fn a_nameless_account_is_shown_by_its_address_not_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = UserStore::new(steel_core::Core::open(dir.path().join("u.redb")).unwrap());
        let nameless = store.record(&claims("u1", None, Some("test.play@example.com"))).await.unwrap();
        let named = store.record(&claims("u2", Some("Gábor"), Some("g@example.com"))).await.unwrap();
        let seen = public_user(nameless.clone(), false);
        assert_eq!(seen.email_name.as_deref(), Some("test.play"));
        assert_eq!(seen.email, None, "not the address, for anybody signed in");
        assert_eq!(public_user(nameless, true).email.as_deref(), Some("test.play@example.com"));
        assert_eq!(public_user(named, false).email_name, None, "a name is a name");
    }

    #[tokio::test]
    async fn records_and_resolves_a_profile() {
        let (store, _dir) = store();
        assert!(store.get("u1").await.unwrap().is_none());

        let saved = store.record(&claims("u1", Some("Gábor"), Some("g@example.com"))).await.unwrap();
        assert_eq!(saved.name.as_deref(), Some("Gábor"));

        let reread = store.get("u1").await.unwrap().unwrap();
        assert_eq!(reread, saved);
    }

    #[tokio::test]
    async fn an_account_an_administrator_made_is_listed_before_its_first_sign_in() {
        let (store, _dir) = store();
        let made = store
            .record_created("new-uid", Some("anna@club.hu".into()), Some("Anna".into()), true)
            .await
            .unwrap();
        assert!(made.never_signed_in);
        // The whole point: on the list straight away, with what Firebase stored.
        assert_eq!(store.all().await.unwrap().len(), 1);
        assert_eq!(made.name.as_deref(), Some("Anna"));
        assert!(made.email_verified);

        // And the flag clears the moment they actually turn up — even though nothing else
        // about the claims differs, which is what the short-circuit in `record` would
        // otherwise skip.
        let claims = FirebaseClaims {
            sub: "new-uid".into(),
            email: Some("anna@club.hu".into()),
            email_verified: Some(true),
            name: Some("Anna".into()),
            picture: None,
            exp: 0,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        };
        let after = store.record(&claims).await.unwrap();
        assert!(!after.never_signed_in, "signing in is what clears it");
        assert_eq!(after.first_seen, made.first_seen, "first_seen is still when it was made");
    }

    #[tokio::test]
    async fn a_profile_from_a_token_is_never_marked_as_unvisited() {
        let (store, _dir) = store();
        let claims = FirebaseClaims {
            sub: "u1".into(),
            email: Some("g@example.com".into()),
            email_verified: Some(true),
            name: None,
            picture: None,
            exp: 0,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        };
        assert!(!store.record(&claims).await.unwrap().never_signed_in);
    }

    #[tokio::test]
    async fn creating_over_an_existing_profile_leaves_it_alone() {
        // A token-derived profile knows more than a creation does — a picture, a name the
        // person set themselves — and must not be overwritten by one.
        let (store, _dir) = store();
        let claims = FirebaseClaims {
            sub: "u1".into(),
            email: Some("g@example.com".into()),
            email_verified: Some(true),
            name: Some("Gábor".into()),
            picture: Some("https://example.com/g.png".into()),
            exp: 0,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        };
        store.record(&claims).await.unwrap();
        let kept = store
            .record_created("u1", Some("other@example.com".into()), Some("Other".into()), false)
            .await
            .unwrap();
        assert_eq!(kept.name.as_deref(), Some("Gábor"));
        assert!(!kept.never_signed_in);
    }

    #[tokio::test]
    async fn display_name_falls_back_through_email_to_uid() {
        let named = UserProfile {
            uid: "u1".into(),
            email: Some("g@example.com".into()),
            email_verified: true,
            name: Some("Gábor".into()),
            picture: None,
            first_seen: "t".into(),
            last_seen: "t".into(),
            never_signed_in: false,
        };
        assert_eq!(named.display_name(), "Gábor");

        let anonymous = UserProfile { name: None, ..named.clone() };
        assert_eq!(anonymous.display_name(), "g@example.com");

        let bare = UserProfile { name: None, email: None, ..named };
        assert_eq!(bare.display_name(), "u1");
    }

    #[tokio::test]
    async fn unchanged_claims_do_not_write_again() {
        let (store, _dir) = store();
        let c = claims("u1", Some("Gábor"), Some("g@example.com"));
        let first = store.record(&c).await.unwrap();
        let second = store.record(&c).await.unwrap();

        // Same document, and crucially `last_seen` was not bumped — no write happened,
        // so no change-log entry was appended either.
        assert_eq!(first, second);
    }

    #[tokio::test]
    async fn changed_claims_update_but_keep_first_seen() {
        let (store, _dir) = store();
        let first = store.record(&claims("u1", Some("Old"), Some("g@example.com"))).await.unwrap();
        let updated = store.record(&claims("u1", Some("New"), Some("g@example.com"))).await.unwrap();

        assert_eq!(updated.name.as_deref(), Some("New"));
        assert_eq!(updated.first_seen, first.first_seen);
    }

    #[tokio::test]
    async fn get_many_skips_unknown_uids() {
        let (store, _dir) = store();
        store.record(&claims("u1", Some("One"), None)).await.unwrap();
        store.record(&claims("u2", Some("Two"), None)).await.unwrap();

        let found = store.get_many(&["u1", "nobody", "u2"]).await.unwrap();
        assert_eq!(found.len(), 2);
        assert!(store.get_many(&[]).await.unwrap().is_empty());
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::{attach_users, http, Services};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";

    fn app(services: Arc<Services>) -> Router {
        let router = attach_users(http::router(), services.clone());
        http::attach_auth(
            router,
            Arc::new(verifier_with_test_key()),
            crate::SuperAdmins::default(),
            Some(services),
        )
    }

    fn token(uid: &str, name: Option<&str>, email: Option<&str>) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        let mut c = json!({
            "sub": uid,
            "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10,
            "exp": now + 3600,
        });
        if let Some(name) = name {
            c["name"] = json!(name);
        }
        if let Some(email) = email {
            c["email"] = json!(email);
            c["email_verified"] = json!(true);
        }
        mint(&c)
    }

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (Arc::new(Services::new(core)), dir)
    }

    async fn call(
        services: &Arc<Services>,
        uri: &str,
        auth: Option<String>,
    ) -> (StatusCode, serde_json::Value) {
        let mut req = Request::builder().method("GET").uri(uri);
        if let Some(token) = auth {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let res = app(services.clone()).oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    #[tokio::test]
    async fn signing_in_records_the_profile_and_it_becomes_resolvable() {
        let (services, _dir) = services();

        // Nobody is known until a token has been seen.
        let (_, found) = call(
            &services,
            &format!("{USERS_PATH}?uids=alice"),
            Some(token("bob", None, None)),
        )
        .await;
        assert_eq!(found.as_array().unwrap().len(), 0);

        // Hitting /api/me is what records it.
        let (status, me) = call(
            &services,
            crate::api::ME_PATH,
            Some(token("alice", Some("Alice Example"), Some("alice@example.com"))),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(me["uid"], "alice");

        // Now another user can resolve that uid to a name.
        let (status, found) = call(
            &services,
            &format!("{USERS_PATH}?uids=alice,nobody"),
            Some(token("bob", None, None)),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["name"], "Alice Example");
        // No email: any signed-in caller can resolve any uid.
        assert!(found[0].get("email").is_none());
    }

    #[tokio::test]
    async fn lookup_requires_authentication() {
        let (services, _dir) = services();
        let (status, _) = call(&services, &format!("{USERS_PATH}?uids=alice"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}
