//! A person's public profile — **opt-in**, off until its owner switches it on.
//!
//! A name and what somebody organises are personal data, so nothing is published by default:
//! with it off, the page answers its owner alone (to show them what it would say) and
//! everybody else the 404 an unknown address gets. Switched on, anybody may read it, search
//! engines included — `steel_online/src/seo.rs` gives it a head, a picture and a sitemap line.
//!
//! What it shows: the name (never the email address — an account without a name shows what
//! its address says before the `@`), the provider's picture, a few words of the owner's own,
//! the public organisations they are a member of, and the public competitions (not demos, none
//! behind a password) they organise as an owner or manager.
//!
//! Kept beside the profile rather than in it: `UserProfile` is rewritten from every sign-in
//! token, and a setting the owner chose must not be at the mercy of that. Written untracked,
//! as favourites are, so the change log keeps no copies of somebody's words; forgotten with
//! the account (`account_deletion`).
//!
//! Routes: `GET`/`PUT {ME_PATH}/public-profile` for the owner, `GET {USERS_PATH}/{handle}/public`
//! for everybody. Mounted by steel_online alone — a profile is the deployment's, not a machine's.

use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::api::{ME_PATH, PublicEvent, USERS_PATH};
use crate::auth::{AuthUser, MaybeAuthUser};
use crate::http_error::{ApiError, ApiResult};
use crate::rbac::Role;
use crate::services::Services;

/// One document per account, keyed by uid.
const NAMESPACE: &str = "public_profiles";
/// The address to the account: handle → uid.
const HANDLES: &str = "public_profile_handles";
/// The longest an owner's own words may be.
pub const BIO_LIMIT: usize = 500;
/// The most competitions a profile lists.
const COMPETITIONS_SHOWN: usize = 100;

pub const PUBLIC_PROFILE_SUFFIX: &str = "public-profile";

/// What the owner chose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSettings {
    #[serde(default)]
    pub enabled: bool,
    /// The address, `/users/{handle}` — made once, from the name at the time, and kept, so a
    /// link that was shared keeps working after a change of name.
    #[serde(default)]
    pub handle: String,
    #[serde(default)]
    pub bio: String,
}

/// The owner's change.
#[derive(Debug, Deserialize)]
pub struct ProfileChange {
    pub enabled: bool,
    #[serde(default)]
    pub bio: String,
}

/// What the page shows.
#[derive(Debug, Clone, Serialize)]
pub struct ProfilePage {
    pub handle: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    pub bio: String,
    /// Whether anybody else can see it.
    pub enabled: bool,
    /// Whether the caller is its owner.
    pub is_self: bool,
    /// Public organisations they belong to: name and slug.
    pub organisations: Vec<ProfileOrganisation>,
    /// Public competitions they organise, newest day first.
    pub competitions: Vec<PublicEvent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileOrganisation {
    pub name: String,
    pub slug: String,
}

pub async fn settings(core: &Core, uid: &str) -> Result<ProfileSettings> {
    Ok(core.get(NAMESPACE, uid).await?.unwrap_or_default())
}

/// The owner of `handle`, if it is anybody's.
async fn owner_of(core: &Core, handle: &str) -> Result<Option<String>> {
    core.get(HANDLES, handle).await
}

/// Forgets `uid`'s profile and its address — part of deleting the account.
pub async fn forget(core: &Core, uid: &str) -> Result<()> {
    let held = settings(core, uid).await?;
    if !held.handle.is_empty() {
        core.delete_untracked(HANDLES, &held.handle).await?;
    }
    core.delete_untracked(NAMESPACE, uid).await
}

/// The name a profile shows: the provider's, else what the address says before the `@`.
fn shown_name(profile: &crate::user::UserProfile) -> String {
    profile
        .name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .or_else(|| profile.email.as_deref().and_then(|e| e.split('@').next()).map(str::to_owned))
        .unwrap_or_else(|| "Salg-O".to_owned())
}

/// A new, unused address for `uid`, from its name.
async fn new_handle(core: &Core, uid: &str, name: &str) -> Result<String> {
    let mut base = crate::event::slugify(name);
    if base.is_empty() {
        base = "felhasznalo".to_owned();
    }
    let tail: String = uid.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_lowercase();
    let mut handle = format!("{base}-{tail}");
    let mut n = 2;
    while let Some(other) = owner_of(core, &handle).await?
        && other != uid
    {
        handle = format!("{base}-{tail}-{n}");
        n += 1;
    }
    Ok(handle)
}

/// The page behind `handle`, as `viewer` may see it — `None` when it is nobody's, or switched
/// off and `viewer` is not its owner.
pub async fn page(services: &Services, handle: &str, viewer: Option<&str>) -> Result<Option<ProfilePage>> {
    let Some(uid) = owner_of(&services.core, handle).await? else { return Ok(None) };
    let held = settings(&services.core, &uid).await?;
    let is_self = viewer == Some(uid.as_str());
    if !held.enabled && !is_self {
        return Ok(None);
    }
    let Some(profile) = services.users.get(&uid).await? else { return Ok(None) };

    let organisations = services
        .orgs
        .list_public()
        .await?
        .into_iter()
        .filter(|o| o.role_of(&uid).is_some())
        .map(|o| ProfileOrganisation { name: o.name, slug: o.slug })
        .collect();
    let testers = crate::testers::Testers::load(&services.orgs).await?;
    let mut competitions: Vec<PublicEvent> = services
        .events
        .list_public()
        .await?
        .into_iter()
        .filter(|e| {
            !e.demo && e.passwords().is_empty() && e.members.get(&uid).is_some_and(|role| *role >= Role::Manager) && !testers.hides(e, viewer)
        })
        .map(|e| PublicEvent::of(&e))
        .collect();
    competitions.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.created_at.cmp(&a.created_at)));
    competitions.truncate(COMPETITIONS_SHOWN);

    // Their own picture or Gravatar (`crate::avatars`), else what their sign-in provider has;
    // the name they typed, else the provider's.
    let picture = match crate::avatars::shown(services, &uid).await {
        Ok(Some(ours)) => Some(ours),
        _ => profile.picture.clone(),
    };
    let typed = crate::person::details(&services.core, &uid).await.ok().flatten().and_then(|d| d.full_name());
    Ok(Some(ProfilePage {
        handle: held.handle,
        name: typed.unwrap_or_else(|| shown_name(&profile)),
        picture,
        bio: held.bio,
        enabled: held.enabled,
        is_self,
        organisations,
        competitions,
    }))
}

/// Every switched-on profile's address, for the sitemap.
pub async fn published_handles(core: &Core) -> Result<Vec<String>> {
    let all = core.get_by_prefix::<ProfileSettings>(NAMESPACE, "", "$").await?;
    Ok(all.into_iter().filter(|(_, s)| s.enabled && !s.handle.is_empty()).map(|(_, s)| s.handle).collect())
}

pub fn attach_public_profiles(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{ME_PATH}/{PUBLIC_PROFILE_SUFFIX}"), get(read_mine).put(write_mine))
            .route(&format!("{USERS_PATH}/{{handle}}/public"), get(read_page))
            .with_state(services),
    )
}

async fn read_mine(State(services): State<Arc<Services>>, AuthUser(claims): AuthUser) -> ApiResult<Json<ProfileSettings>> {
    Ok(Json(settings(&services.core, &claims.sub).await?))
}

async fn write_mine(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(change): Json<ProfileChange>,
) -> ApiResult<Json<ProfileSettings>> {
    // An API key acts for its owner on races; it does not publish them as a person.
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    let bio = change.bio.trim();
    if bio.chars().count() > BIO_LIMIT {
        return Err(ApiError::BadRequest(format!("at most {BIO_LIMIT} characters")));
    }
    let mut held = settings(&services.core, &claims.sub).await?;
    if held.handle.is_empty() {
        let name = match services.users.get(&claims.sub).await? {
            Some(profile) => shown_name(&profile),
            None => claims.name.clone().unwrap_or_default(),
        };
        held.handle = new_handle(&services.core, &claims.sub, &name).await?;
        services.core.set_untracked(HANDLES, &held.handle, &claims.sub).await?;
    }
    held.enabled = change.enabled;
    held.bio = bio.to_owned();
    services.core.set_untracked(NAMESPACE, &claims.sub, &held).await?;
    Ok(Json(held))
}

async fn read_page(
    State(services): State<Arc<Services>>,
    MaybeAuthUser(claims): MaybeAuthUser,
    Path(handle): Path<String>,
) -> ApiResult<Json<ProfilePage>> {
    let viewer = claims.as_ref().map(|c| c.sub.as_str());
    page(&services, &handle, viewer).await?.map(Json).ok_or(ApiError::NotFound)
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::audit::Actor;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::http;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";

    fn token(uid: &str, name: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "name": name, "email": format!("{uid}@example.com"), "email_verified": true,
            "aud": PROJECT, "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10, "exp": now + 3600, "auth_time": now - 10,
        }))
    }

    async fn call(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        who: Option<(&str, &str)>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let app = http::attach_auth(
            attach_public_profiles(http::router(), services.clone()),
            Arc::new(verifier_with_test_key()),
            crate::SuperAdmins::default(),
            None,
        );
        let mut req = Request::builder().method(method).uri(uri);
        if let Some((uid, name)) = who {
            req = req.header("authorization", format!("Bearer {}", token(uid, name)));
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    #[tokio::test]
    async fn a_profile_is_its_owners_alone_until_switched_on_and_never_shows_the_address() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(steel_core::Core::open(dir.path().join("db.redb")).unwrap());
        let anna = Some(("anna", "Kovács Anna"));
        let claims: crate::auth::FirebaseClaims = serde_json::from_value(json!({
            "sub": "anna", "name": "Kovács Anna", "email": "anna@example.com", "email_verified": true,
            "aud": PROJECT, "iss": "x", "iat": 0, "exp": 0, "auth_time": 0,
        }))
        .unwrap();
        services.users.record(&claims).await.unwrap();
        let mine = format!("{ME_PATH}/{PUBLIC_PROFILE_SUFFIX}");

        // Off by default, and an address is made the first time it is saved.
        let (_, before) = call(&services, "GET", &mine, anna, None).await;
        assert_eq!(before["enabled"], false);
        let (status, saved) = call(&services, "PUT", &mine, anna, Some(json!({ "enabled": false, "bio": "Tájfutó." }))).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        let handle = saved["handle"].as_str().unwrap().to_owned();
        assert!(handle.starts_with("kovacs-anna-"), "{handle}");
        let page = format!("{USERS_PATH}/{handle}/public");

        // Off: her own preview, nobody else's.
        let (status, own) = call(&services, "GET", &page, anna, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(own["is_self"], true);
        assert_eq!(call(&services, "GET", &page, None, None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&services, "GET", &page, Some(("bob", "Bob")), None).await.0, StatusCode::NOT_FOUND);

        // On: anybody, with what she organises in public and nothing else.
        let actor = Actor::user("anna");
        let shown = services.events.create_owned_by("Nyílt verseny", "anna", &actor).await.unwrap();
        services.events.set_visibility(&shown.id, crate::org::Visibility::Public, &actor).await.unwrap();
        services.events.create_owned_by("Zárt verseny", "anna", &actor).await.unwrap();
        call(&services, "PUT", &mine, anna, Some(json!({ "enabled": true, "bio": "Tájfutó." }))).await;
        let (status, public) = call(&services, "GET", &page, None, None).await;
        assert_eq!(status, StatusCode::OK, "{public}");
        assert_eq!(public["name"], "Kovács Anna");
        assert_eq!(public["bio"], "Tájfutó.");
        assert_eq!(public["is_self"], false);
        let names: Vec<&str> = public["competitions"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Nyílt verseny"]);
        assert!(!public.to_string().contains("@example.com"), "no address: {public}");

        // Too many words are refused; deleting the account takes the page and its address.
        let long = "x".repeat(BIO_LIMIT + 1);
        assert_eq!(call(&services, "PUT", &mine, anna, Some(json!({ "enabled": true, "bio": long }))).await.0, StatusCode::BAD_REQUEST);
        forget(&services.core, "anna").await.unwrap();
        assert_eq!(call(&services, "GET", &page, None, None).await.0, StatusCode::NOT_FOUND);
    }
}
