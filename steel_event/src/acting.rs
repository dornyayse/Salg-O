//! Which organisation a signed-in person acts as. `docs/ACTING_AS.md`.
//!
//! Resolved once per request in the sign-in extractor ([`resolve`]) and carried on the verified
//! claims (`FirebaseClaims::acting`), where the access rule and the history read it:
//!
//! 1. **The page's word** — `X-Steel-Acting-Org`, if the person belongs to that organisation.
//!    Then *only* that organisation's grants count for them (`explicit`).
//! 2. Else **their remembered choice** (`GET`/`PUT {ME_PATH}/acting-org`), if they still belong.
//! 3. Else their **only** organisation.
//!
//! (2) and (3) are recorded in the history but narrow nothing: a request that did not say is a
//! machine's loop, a key or a script, not somebody pressing a button in a club's name.
//!
//! **An administrator of the deployment acts as [`ADMINISTRATOR`] or as a club.** Acting
//! explicitly as a club, they are that club's member and nothing more — no administrator's
//! powers anywhere (`SuperAdmins::contains`); acting as the administrator they have them. A
//! request that says nothing keeps them, as it keeps every membership.
//!
//! Membership is the organisation's own record, and on a machine also what the cloud told it —
//! the person's own clubs when they joined a race (`cloud_org_roles`), and the qualifying members
//! of a race it hosts (`hosted_roles`).

use std::sync::Arc;

use anyhow::Result;
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::api::ME_PATH;
use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::org::OrgRole;
use crate::services::Services;

pub const ACTING_HEADER: &str = "x-steel-acting-org";
/// Not an organisation: the deployment's administrator, as the header and the choice name it.
/// An organisation's id is 32 hex digits, so it can never be one.
pub const ADMINISTRATOR: &str = "administrator";
pub const ACTING_SUFFIX: &str = "acting-org";
/// uid → the organisation id they last chose.
const NAMESPACE: &str = "acting_orgs";

/// The organisation a request acts as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acting {
    pub org_id: String,
    pub role: OrgRole,
    /// The page said so: only this organisation's grants count.
    pub explicit: bool,
}

impl Acting {
    /// The administrator of the deployment, as an administrator chose to act.
    fn administrator() -> Self {
        Self { org_id: ADMINISTRATOR.into(), role: OrgRole::Owner, explicit: true }
    }

    /// Acting as the deployment's administrator.
    pub fn is_administrator(&self) -> bool {
        self.org_id == ADMINISTRATOR
    }

    /// The club the page said it acts as — whose grants alone count, and in whose name an
    /// act is recorded for the club. `None` when nothing was said, or for the administrator.
    pub fn club(&self) -> Option<&str> {
        (self.explicit && !self.is_administrator()).then_some(self.org_id.as_str())
    }
}

/// `uid`'s role in `org_id`, from every record this server has of it.
pub async fn role_in(services: &Services, uid: &str, org_id: &str) -> Result<Option<OrgRole>> {
    let own = services.orgs.get(org_id).await?.and_then(|org| org.role_of(uid));
    let reported = crate::cloud_org_roles::recall(&services.core, uid).await?.get(org_id).copied();
    let hosted = crate::hosted_roles::role_of(&services.core, uid, org_id).await?;
    Ok([own, reported, hosted].into_iter().flatten().max())
}

pub async fn remembered(core: &Core, uid: &str) -> Result<Option<String>> {
    core.get(NAMESPACE, uid).await
}

/// Which organisation the request acts as, if any. `administrator` says whether the caller is
/// an administrator of the deployment, which only they may act as.
pub async fn resolve(services: &Services, uid: &str, header: Option<&str>, administrator: bool) -> Result<Option<Acting>> {
    if administrator && header.map(str::trim) == Some(ADMINISTRATOR) {
        return Ok(Some(Acting::administrator()));
    }
    if let Some(org_id) = header.map(str::trim).filter(|h| !h.is_empty() && h.len() <= 64)
        && let Some(role) = role_in(services, uid, org_id).await?
    {
        return Ok(Some(Acting { org_id: org_id.to_owned(), role, explicit: true }));
    }
    // Not said: a machine's loop or a key, asking every few seconds — so the answer is kept a
    // minute rather than worked out, with a scan of the organisations, on every request.
    if let Some(held) = defaults().lock().ok().and_then(|d| d.get(uid).cloned())
        && held.0.elapsed() < DEFAULT_FOR
    {
        return Ok(held.1);
    }
    let found = implied(services, uid).await?;
    if let Ok(mut d) = defaults().lock() {
        if d.len() > 10_000 {
            d.clear();
        }
        d.insert(uid.to_owned(), (std::time::Instant::now(), found.clone()));
    }
    Ok(found)
}

const DEFAULT_FOR: std::time::Duration = std::time::Duration::from_secs(60);

type Defaults = std::collections::HashMap<String, (std::time::Instant, Option<Acting>)>;

fn defaults() -> &'static std::sync::Mutex<Defaults> {
    static DEFAULTS: std::sync::OnceLock<std::sync::Mutex<Defaults>> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(Default::default)
}

/// The remembered choice, else the only organisation.
async fn implied(services: &Services, uid: &str) -> Result<Option<Acting>> {
    if let Some(org_id) = remembered(&services.core, uid).await?
        && let Some(role) = role_in(services, uid, &org_id).await?
    {
        return Ok(Some(Acting { org_id, role, explicit: false }));
    }
    let mine = services.orgs.list_for_user(uid).await?;
    Ok(match mine.as_slice() {
        [(org, role)] => Some(Acting { org_id: org.id.clone(), role: *role, explicit: false }),
        _ => None,
    })
}

/// Forgets `uid`'s choice — part of deleting the account.
pub async fn forget(core: &Core, uid: &str) -> Result<()> {
    core.delete_untracked(NAMESPACE, uid).await
}

/// The choice as the menu reads it.
#[derive(Debug, Serialize)]
pub struct ActingChoice {
    /// The organisation in force for this person now, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub org_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<OrgRole>,
}

#[derive(Debug, Deserialize)]
pub struct ActingChange {
    pub org_id: String,
}

pub fn attach_acting(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{ME_PATH}/{ACTING_SUFFIX}"), get(read).put(write))
            .with_state(services),
    )
}

async fn read(State(services): State<Arc<Services>>, AuthUser(claims): AuthUser) -> ApiResult<Json<ActingChoice>> {
    if services.super_admins.could(&claims) && remembered(&services.core, &claims.sub).await?.as_deref() == Some(ADMINISTRATOR) {
        return Ok(Json(ActingChoice { org_id: Some(ADMINISTRATOR.into()), role: None }));
    }
    let acting = implied(&services, &claims.sub).await?;
    Ok(Json(ActingChoice { org_id: acting.as_ref().map(|a| a.org_id.clone()), role: acting.map(|a| a.role) }))
}

async fn write(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(change): Json<ActingChange>,
) -> ApiResult<Json<ActingChoice>> {
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    let role = if change.org_id == ADMINISTRATOR {
        if !services.super_admins.could(&claims) {
            return Err(ApiError::NotFound);
        }
        None
    } else {
        Some(role_in(&services, &claims.sub, &change.org_id).await?.ok_or(ApiError::NotFound)?)
    };
    services.core.set_untracked(NAMESPACE, &claims.sub, &change.org_id).await?;
    if let Ok(mut d) = defaults().lock() {
        d.remove(&claims.sub);
    }
    Ok(Json(ActingChoice { org_id: Some(change.org_id), role }))
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::http;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";

    fn token(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "aud": PROJECT, "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10, "exp": now + 3600, "auth_time": now - 10,
        }))
    }

    async fn call(services: &Arc<Services>, method: &str, uri: &str, uid: &str, acting: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
        let router = crate::attach_events(http::router(), services.clone());
        let router = crate::attach_audit(router, services.clone());
        let router = attach_acting(router, services.clone());
        let app = http::attach_auth(router, Arc::new(verifier_with_test_key()), services.super_admins.clone(), Some(services.clone()));
        let mut req = Request::builder().method(method).uri(uri).header("authorization", format!("Bearer {}", token(uid)));
        if let Some(org) = acting {
            req = req.header(ACTING_HEADER, org);
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// A member of two clubs is one of them at a time: as the club a race is granted to they
    /// manage it, as the other they cannot touch it — and what they did is recorded as the club
    /// and role they did it as.
    #[tokio::test]
    async fn a_person_in_two_clubs_acts_as_one_and_the_history_says_which() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(Core::open(dir.path().join("db.redb")).unwrap());
        let a = services.orgs.create("Club A", crate::org::Visibility::Private, "olga").await.unwrap();
        let b = services.orgs.create("Club B", crate::org::Visibility::Private, "olga").await.unwrap();
        services.orgs.set_member(&a.id, "anna", OrgRole::Staff).await.unwrap();
        services.orgs.set_member(&b.id, "anna", OrgRole::Staff).await.unwrap();

        // Olga makes a race acting as Club B: it is Club B's, staff manage it.
        let body = json!({ "name": "B Cup", "schema": { "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15", "zero_time": "10:00" } } });
        let (status, race) = call(&services, "POST", crate::api::EVENTS_PATH, "olga", Some(&b.id), Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{race}");
        let id = race["id"].as_str().unwrap().to_owned();
        let stored = services.events.get(&id).await.unwrap().unwrap();
        assert!(stored.org_grants.iter().any(|g| g.org_id == b.id), "granted to the creator's club");
        services.events.set_org_grant(&id, &b.id, OrgRole::Staff, crate::rbac::Role::Manager, &crate::audit::Actor::user("olga")).await.unwrap();

        let rename = |name: &str| json!({ "name": name });
        let path = format!("{}/{id}", crate::api::EVENTS_PATH);
        let (as_a, _) = call(&services, "PATCH", &path, "anna", Some(&a.id), Some(rename("as A"))).await;
        assert_ne!(as_a, StatusCode::OK, "acting as the other club, no role here");
        let (as_b, body) = call(&services, "PATCH", &path, "anna", Some(&b.id), Some(rename("as B"))).await;
        assert_eq!(as_b, StatusCode::OK, "{body}");
        // Saying nothing: every club counts, as before.
        let (unsaid, _) = call(&services, "GET", &path, "anna", None, None).await;
        assert_eq!(unsaid, StatusCode::OK);
        // A club she is not in is not believed.
        let (pretend, _) = call(&services, "PATCH", &path, "mia", Some(&b.id), Some(rename("nope"))).await;
        assert_ne!(pretend, StatusCode::OK);

        let (_, changes) = call(&services, "GET", &format!("{path}/changes?actor=anna"), "olga", Some(&b.id), None).await;
        let first = &changes["entries"][0];
        assert_eq!(first["acting_org"], json!(b.id), "{changes}");
        assert_eq!(first["acting_org_role"], "staff");
        let (_, by_org) = call(&services, "GET", &format!("{path}/changes?org={}", a.id), "olga", Some(&b.id), None).await;
        assert_eq!(by_org["entries"].as_array().map(Vec::len), Some(0), "nothing was done as Club A");
    }

    #[tokio::test]
    async fn the_choice_is_remembered_and_only_for_a_club_one_belongs_to() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(Core::open(dir.path().join("db.redb")).unwrap());
        let a = services.orgs.create("Club A", crate::org::Visibility::Private, "olga").await.unwrap();
        let b = services.orgs.create("Club B", crate::org::Visibility::Private, "olga").await.unwrap();
        let mine = format!("{ME_PATH}/{ACTING_SUFFIX}");
        let (_, none) = call(&services, "GET", &mine, "olga", None, None).await;
        assert!(none.get("org_id").is_none(), "two clubs and no choice: none implied");
        let (status, chose) = call(&services, "PUT", &mine, "olga", None, Some(json!({ "org_id": b.id }))).await;
        assert_eq!(status, StatusCode::OK, "{chose}");
        let (_, now) = call(&services, "GET", &mine, "olga", None, None).await;
        assert_eq!(now["org_id"], json!(b.id));
        assert_eq!(now["role"], "owner");
        let (status, _) = call(&services, "PUT", &mine, "anna", None, Some(json!({ "org_id": a.id }))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "not a member");
    }

    /// An administrator who chose a club is that club's member and nothing more; as the
    /// administrator, or saying nothing, they are the administrator. Nobody else can say it.
    #[tokio::test]
    async fn an_administrator_acting_as_a_club_is_only_its_member() {
        let dir = tempfile::tempdir().unwrap();
        let admins = crate::super_admin::SuperAdmins::new(["root".to_owned()], Vec::<String>::new());
        let services = Arc::new(Services::with_super_admins(Core::open(dir.path().join("db.redb")).unwrap(), admins));
        let a = services.orgs.create("Club A", crate::org::Visibility::Private, "root").await.unwrap();
        let b = services.orgs.create("Club B", crate::org::Visibility::Private, "olga").await.unwrap();
        let race = services.events.create_owned_by("B Cup", "olga", &crate::audit::Actor::user("olga")).await.unwrap();
        services.events.set_org_grant(&race.id, &b.id, OrgRole::Member, crate::rbac::Role::Owner, &crate::audit::Actor::user("olga")).await.unwrap();
        let path = format!("{}/{}", crate::api::EVENTS_PATH, race.id);

        let (as_club, _) = call(&services, "GET", &path, "root", Some(&a.id), None).await;
        assert_ne!(as_club, StatusCode::OK, "acting as Club A, Club B's private race is out of reach");
        let (as_admin, _) = call(&services, "GET", &path, "root", Some(ADMINISTRATOR), None).await;
        assert_eq!(as_admin, StatusCode::OK);
        let (unsaid, _) = call(&services, "GET", &path, "root", None, None).await;
        assert_eq!(unsaid, StatusCode::OK, "a script says nothing and keeps the powers");
        let (pretend, _) = call(&services, "GET", &path, "anna", Some(ADMINISTRATOR), None).await;
        assert_ne!(pretend, StatusCode::OK);

        // The menu: offered to the administrator whatever they act as, and remembered.
        let mine = format!("{ME_PATH}/{ACTING_SUFFIX}");
        let (status, _) = call(&services, "PUT", &mine, "root", Some(&a.id), Some(json!({ "org_id": ADMINISTRATOR }))).await;
        assert_eq!(status, StatusCode::OK);
        let (_, now) = call(&services, "GET", &mine, "root", Some(&a.id), None).await;
        assert_eq!(now["org_id"], ADMINISTRATOR);
        let (status, _) = call(&services, "PUT", &mine, "anna", None, Some(json!({ "org_id": ADMINISTRATOR }))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

