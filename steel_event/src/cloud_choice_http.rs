//! Choosing which steel_online this machine syncs with: `/api/cloud`.
//!
//! **Mounted by steel_app only.** Not by `attach_venue_machine_api`, so `steel_venue` does
//! not get it either — the two normally serve exactly the same routes for the good reason
//! that a difference between them shows up at a race, and this is the deliberate
//! exception. A headless venue box is configured by whoever installed it and has an
//! environment variable to edit; the thing this exists for is the *developer's* machine,
//! where the deployment changes between a Tuesday and a Saturday and the app has no
//! terminal in front of it.
//!
//! **Any caller the machine accepts**, since 0.3.15. It used to be global administrators
//! only, which was circular: a machine learns who its administrators are by asking its
//! cloud, so a machine with no cloud had none and nobody could give it one. What keeps the
//! route safe is not who is asking but what it can do — only the deployments this build
//! already offers, granting nothing on any of them. See the comment above `choose`.
//!
//! **The choice is written to this machine's own database.** Untracked, because the audit
//! trail is a record of the race and this is a fact about the laptop.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};

use crate::api::{
    CloudChoiceState, SetCloudRequest, SetOfflineRequest, CLOUD_OFFLINE_PATH, CLOUD_PATH,
};
use crate::auth::AuthUser;
use crate::cloud_choice;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Namespace the chosen deployment is stored under, on the machine that chose it.
pub const SETTINGS_NAMESPACE: &str = "settings";
/// Key within it.
pub const CLOUD_KEY: &str = "cloud_url";

/// What is stored. A struct rather than a bare string so a later setting can join it
/// without a migration, and so a cleared choice is a document that says so rather than an
/// absent one that could equally mean "never set".
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StoredCloud {
    /// The chosen deployment, or `None` to defer to `STEEL_CLOUD_URL`.
    #[serde(default)]
    pub url: Option<String>,
    /// Whether this machine has been switched off the network.
    ///
    /// Stored, so it survives a restart. A machine taken offline because the venue has no
    /// uplink should still be offline after somebody closes the lid and opens it again —
    /// the alternative is an app that quietly starts reaching for a network that is not
    /// there every time it is launched.
    #[serde(default)]
    pub offline: bool,
}

/// Reads the stored choice and applies it to this process.
///
/// Called once at start-up, **before the sync loop is built**, so the loop's first pass
/// already uses the chosen deployment rather than syncing once with the environment's and
/// then switching. A failure to read is logged and ignored: a machine that cannot read its
/// preference should run on the environment's value, not refuse to start.
pub async fn load(services: &Services) {
    match services.core.get::<StoredCloud>(SETTINGS_NAMESPACE, CLOUD_KEY).await {
        Ok(Some(stored)) => {
            if let Some(url) = stored.url.as_deref().and_then(cloud_choice::normalise) {
                tracing::info!(cloud = %url, "using the deployment chosen on this machine");
                cloud_choice::choose(Some(url));
            }
            if stored.offline {
                tracing::info!("this machine was switched offline; it will not reach for a cloud");
                cloud_choice::set_offline(true);
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!("could not read the chosen cloud: {e:#}"),
    }
}

/// Adds `GET`/`PUT /api/cloud`. Mount **before** [`crate::http::attach_auth`].
pub fn attach_cloud_choice(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(CLOUD_PATH, get(current).put(choose))
            .route(CLOUD_OFFLINE_PATH, axum::routing::put(set_offline))
            .with_state(services),
    )
}

// Choosing a deployment was an administrator's alone until 0.3.15, and the check that used
// to live here is gone rather than loosened. What it turned on was `Services::is_super_admin`,
// which a machine answers by **asking its cloud** — `STEEL_SUPER_ADMIN_UIDS` is empty on
// every laptop that has ever run a race. That made it circular in exactly the situation the
// route exists for: a machine with no cloud has no administrators, including the person
// holding it who administers the deployment they cannot yet reach, so nobody could point it
// anywhere. A desktop escaped through `--cloud`; the Android app has no command line and met
// this on first launch.
//
// It is now what `set_offline` below already was, for the same reasons and one more:
//
// * It grants nothing and reaches nothing new. Pointing a machine at a deployment does not
//   make the caller anybody there — their roles are whatever that deployment says they are,
//   and every route on it still checks.
// * It cannot be pointed anywhere arbitrary: `choose` accepts only a URL already in
//   `cloud_choice::choices()`, so the reachable set is what this build was configured with.
// * The person who needs it is at the machine, not on the internet — and is often signed in
//   with an event's passphrase, which is never a global administrator.
//
// What is genuinely given up: somebody at a venue machine can move it between the
// deployments it offers, and a machine mid-race would stop syncing to the one it was on.
// That was already true of the offline switch beside it, and of a shortcut carrying
// `--cloud`, so the gate was buying less than it appeared to.

fn state_now() -> CloudChoiceState {
    CloudChoiceState {
        current: cloud_choice::resolved(),
        offline: cloud_choice::is_offline(),
        configured: cloud_choice::configured(),
        source: cloud_choice::source(),
        environment: cloud_choice::from_environment(),
        current_kind: cloud_choice::resolved().as_deref().and_then(cloud_choice::kind_of),
        choices: cloud_choice::choices(),
    }
}

/// Reads and writes the stored settings document, preserving the field not being changed.
async fn stored(services: &Services) -> StoredCloud {
    services
        .core
        .get::<StoredCloud>(SETTINGS_NAMESPACE, CLOUD_KEY)
        .await
        .ok()
        .flatten()
        .unwrap_or(StoredCloud { url: None, offline: false })
}

async fn store(services: &Services, value: &StoredCloud) -> ApiResult<()> {
    services
        .core
        .set_untracked(SETTINGS_NAMESPACE, CLOUD_KEY, value)
        .await
        .map_err(|e| ApiError::Internal(e.context("could not store the cloud settings")))
}

/// `PUT /api/cloud/offline` — take this machine off the network, or put it back on.
///
/// **Any caller the app accepts**, as choosing a deployment now also is. Three reasons, and
/// the last is the one that decided both. It is an operating switch rather than an authority:
/// it grants nothing and reaches nothing new, it only stops this machine reaching out.
/// The person who knows the uplink has gone is the person at the finish, who is often
/// signed in with the event's passphrase and is never a global administrator. And gating
/// it on the cloud's administrators would be circular — being offline is exactly the state
/// in which the cloud cannot be asked who they are, so the switch would be unusable in
/// the situation it exists for, and could not be turned back off.
async fn set_offline(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
    Json(body): Json<SetOfflineRequest>,
) -> ApiResult<Json<CloudChoiceState>> {
    let mut settings = stored(&services).await;
    settings.offline = body.offline;
    store(&services, &settings).await?;
    cloud_choice::set_offline(body.offline);

    // Whatever the cloud said about who administers this machine was said by a cloud this
    // machine is no longer talking to. Kept rather than cleared when going *offline*,
    // deliberately: the cached answer is what stops an administrator losing their
    // controls the moment they switch off, and there is nobody to ask for a new one.
    if !body.offline {
        if let Some(remote) = services.remote_admins.as_ref() {
            remote.forget_all();
        }
    }

    tracing::info!(offline = body.offline, "this machine's network state was changed");
    Ok(Json(state_now()))
}

/// `GET /api/cloud` — where this machine syncs, where that came from, and what else it
/// could be pointed at.
///
/// Readable by **anybody this machine accepts**, though only an administrator may change
/// it. Two reasons: the address is not a secret — `/api/version` reports it to
/// unauthenticated callers already — and whether the machine is offline is exactly what a
/// helper at the finish needs to see, since they are the one who can put it back.
async fn current(
    AuthUser(_claims): AuthUser,
) -> ApiResult<Json<CloudChoiceState>> {
    Ok(Json(state_now()))
}

/// `PUT /api/cloud` — point this machine at a deployment, or clear back to the environment.
///
/// The URL must be one this machine already offers: one of [`cloud_choice::choices`], or
/// whatever `STEEL_CLOUD_URL` holds. That is not about trusting the administrator — they
/// could edit the environment — but about what this route is *for*. A free-text field
/// here would be a signed-in administrator's browser able to name any host, and a machine
/// that pushes a race to a typo is a machine whose results are somewhere nobody will look.
async fn choose(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
    Json(body): Json<SetCloudRequest>,
) -> ApiResult<Json<CloudChoiceState>> {
    let wanted = body.url.as_deref().and_then(cloud_choice::normalise);
    if let Some(url) = wanted.as_deref() {
        let offered = cloud_choice::choices()
            .into_iter()
            .map(|c| c.url)
            .chain(cloud_choice::from_environment())
            .any(|c| c == url);
        if !offered {
            return Err(ApiError::BadRequest(format!(
                "{url} is not one of the deployments this machine offers"
            )));
        }
    }

    let mut settings = stored(&services).await;
    settings.url = wanted.clone();
    store(&services, &settings).await?;
    cloud_choice::choose(wanted);
    // The answers held about who administers *the previous* deployment are not answers
    // about this one. An administrator of the test cloud is not thereby an administrator
    // of production, and the next question should reach the new one.
    if let Some(remote) = services.remote_admins.as_ref() {
        remote.forget_all();
    }

    // Not restarted here. The sync loop compares the resolved address on every pass and
    // rebuilds its agents when it has changed, so this takes effect on the next tick —
    // ten seconds by default — without the race on this machine being interrupted.
    let now = state_now();
    tracing::info!(cloud = now.current.as_deref().unwrap_or("(none)"), "the cloud was changed");
    Ok(Json(now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::{http, Services, SuperAdmins};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";
    const ROOT: &str = "root-uid";

    /// `choose` and `STEEL_CLOUD_URL` are process-wide; two of these at once would read
    /// each other's setting. The lock is `cloud_choice`'s, so every test in the crate that
    /// touches that state queues behind the same one.
    use crate::cloud_choice::SERIALISE;

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = SuperAdmins::new([ROOT.to_owned()], []);
        (Arc::new(Services::with_super_admins(core, admins)), dir)
    }

    fn app(services: Arc<Services>) -> Router {
        let router = attach_cloud_choice(http::router(), services.clone());
        http::attach_auth(
            router,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services),
        )
    }

    fn token_for(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid,
            "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10,
            "exp": now + 3600,
        }))
    }

    async fn call(
        services: &Arc<Services>,
        method: &str,
        uid: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut req = Request::builder().method(method).uri(CLOUD_PATH);
        if let Some(uid) = uid {
            req = req.header("authorization", format!("Bearer {}", token_for(uid)));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    #[tokio::test]
    async fn anybody_the_machine_accepts_can_read_and_change_it() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        cloud_choice::choose(None);
        let (services, _dir) = services();

        // Reading is open — the address is not a secret and the offline state is what a
        // helper at the finish has to be able to see.
        let (status, _) = call(&services, "GET", Some("nobody"), None).await;
        assert_eq!(status, StatusCode::OK);

        // And so is changing it, since 0.3.15. It used to be administrators only, which a
        // machine answers by asking its cloud — so a machine with no cloud had none, and
        // the one route that could have given it one refused everybody. What bounds this
        // now is the offered list, not the caller; see the comment above the handler.
        let (status, _) = call(
            &services,
            "PUT",
            Some("nobody"),
            Some(json!({ "url": "https://steel.meshons.hu" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cloud_choice::chosen().as_deref(), Some("https://steel.meshons.hu"));

        // Somebody the machine does not accept at all is still nobody.
        let (status, _) = call(&services, "GET", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

    }

    /// The offered list is what bounds this route, now that the caller is not.
    ///
    /// Worth its own test precisely because the administrator check is gone: with nothing
    /// gating who asks, the only thing between a venue machine and an address somebody
    /// typed is that `choose` will not accept one. A machine pushing a race at a host
    /// nobody owns is a machine whose results are somewhere nobody will look.
    #[tokio::test]
    async fn nothing_outside_the_offered_list_is_accepted_from_anybody() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        cloud_choice::choose(None);
        let (services, _dir) = services();

        let (status, _) = call(
            &services,
            "PUT",
            Some("nobody"),
            Some(json!({ "url": "https://steel.example.invalid" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(cloud_choice::chosen(), None);
    }

    #[tokio::test]
    async fn choosing_is_stored_read_back_and_can_be_cleared() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        cloud_choice::choose(None);
        // SAFETY: serialised against the other tests here that read the environment.
        unsafe { std::env::set_var("STEEL_CLOUD_URL", "https://from-env.example") };
        let (services, _dir) = services();

        let (status, state) = call(&services, "GET", Some(ROOT), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["current"], "https://from-env.example");
        assert_eq!(state["source"], "environment");
        assert_eq!(state["choices"].as_array().unwrap().len(), 2);

        let (status, state) = call(
            &services,
            "PUT",
            Some(ROOT),
            Some(json!({ "url": "https://steel.meshons.hu/" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // The trailing slash is gone: everything downstream appends a path.
        assert_eq!(state["current"], "https://steel.meshons.hu");
        assert_eq!(state["source"], "stored");
        assert_eq!(cloud_choice::resolved().as_deref(), Some("https://steel.meshons.hu"));

        // Survives a restart: a fresh process loads it before the sync loop is built.
        cloud_choice::choose(None);
        assert_eq!(cloud_choice::resolved().as_deref(), Some("https://from-env.example"));
        load(&services).await;
        assert_eq!(cloud_choice::resolved().as_deref(), Some("https://steel.meshons.hu"));

        // Cleared, and the environment comes back rather than nothing.
        let (status, state) = call(&services, "PUT", Some(ROOT), Some(json!({ "url": null }))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["current"], "https://from-env.example");
        assert_eq!(state["source"], "environment");

        unsafe { std::env::remove_var("STEEL_CLOUD_URL") };
        cloud_choice::choose(None);
    }

    #[tokio::test]
    async fn going_offline_is_stored_needs_no_administrator_and_hides_the_cloud() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        cloud_choice::choose(None);
        cloud_choice::set_offline(false);
        // SAFETY: serialised against the other tests here that read the environment.
        unsafe { std::env::set_var("STEEL_CLOUD_URL", "https://from-env.example") };
        let (services, _dir) = services();

        let offline = |uid: &'static str, value: bool| {
            let services = services.clone();
            async move {
                let mut req = Request::builder().method("PUT").uri(CLOUD_OFFLINE_PATH);
                req = req.header("authorization", format!("Bearer {}", token_for(uid)));
                let req = req
                    .header("content-type", "application/json")
                    .body(Body::from(json!({ "offline": value }).to_string()))
                    .unwrap();
                let res = app(services).oneshot(req).await.unwrap();
                let status = res.status();
                let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
                (status, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default())
            }
        };

        // Not an administrator, and that is the point: the person who knows the uplink has
        // gone is at the finish, not in the deployment's admin list.
        let (status, state) = offline("nobody", true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["offline"], true);
        // Offline is "no cloud" to everything downstream, so the sync loop stands down...
        assert_eq!(cloud_choice::resolved(), None);
        assert_eq!(state["current"], serde_json::Value::Null);
        // ...while the machine still knows what it would go back to.
        assert_eq!(state["configured"], "https://from-env.example");

        // It survives a restart, which a machine at a venue with no uplink depends on.
        cloud_choice::set_offline(false);
        assert_eq!(cloud_choice::resolved().as_deref(), Some("https://from-env.example"));
        load(&services).await;
        assert!(cloud_choice::is_offline());
        assert_eq!(cloud_choice::resolved(), None);

        let (_, state) = offline("nobody", false).await;
        assert_eq!(state["offline"], false);
        assert_eq!(state["current"], "https://from-env.example");

        unsafe { std::env::remove_var("STEEL_CLOUD_URL") };
        cloud_choice::choose(None);
        cloud_choice::set_offline(false);
    }

    #[tokio::test]
    async fn a_deployment_this_machine_does_not_offer_is_refused() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        cloud_choice::choose(None);
        let (services, _dir) = services();

        let (status, _) = call(
            &services,
            "PUT",
            Some(ROOT),
            Some(json!({ "url": "https://somewhere-else.example" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(cloud_choice::chosen(), None);
    }
}
