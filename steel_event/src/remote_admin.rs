//! Asking the cloud whether somebody is a global administrator.
//!
//! Administrator status is server configuration read once at start-up
//! ([`crate::super_admin`]), which is right for a deployment and nearly useless on a
//! **steel_app**: the app is on somebody's laptop, its environment is whatever the installer
//! left, and setting a variable there means quitting the app and, on Windows, the system
//! settings dialog. In practice no steel_app ever had an administrator, so every
//! administrator-only control was invisible on the machine that actually runs races.
//!
//! So the app **asks the cloud about the caller**, with the caller's own token, and treats the
//! answer as a grant. The cloud already answers at `/api/me` — the route the frontend calls on
//! every page load — so there is no new surface and no second definition of what an
//! administrator is. Nobody is being told "this person is an administrator" *by* that person:
//! the app presents their bearer token to a deployment it was configured to trust, over TLS.
//!
//! **A union with the local list, not a replacement.** A machine with
//! `STEEL_SUPER_ADMIN_UIDS` set keeps working, including with no internet — and the setting
//! that chooses which cloud to ask is itself administrator-only, so an answer from the cloud
//! alone would let pointing a machine at a deployment you do not administer lock you out of the
//! control that would point it back.
//!
//! **Offline is the normal case at a venue**, which outranks freshness: a **short timeout**
//! (`/api/me` is on the path of every page load), a successful answer **cached per uid**, and a
//! stale answer used **at any age** when the cloud cannot be reached — the alternative is
//! somebody who was an administrator at nine losing the controls at ten because the uplink
//! dropped, which is precisely when they are needed.
//!
//! The cost: a revoked administrator keeps access on a machine that already asked, until the
//! cache expires or the app restarts. The right trade for a race — the grant is to this
//! deployment's own administrators, the machine is somebody's laptop rather than a shared
//! server, and the other choice fails by losing control of a race in progress.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a fresh answer is reused before the cloud is asked again.
const CACHE_FOR: Duration = Duration::from_secs(300);

/// How long to wait for the cloud before falling back. Short on purpose: this sits on the
/// path of `/api/me`, which the frontend calls on every page load.
const TIMEOUT: Duration = Duration::from_secs(3);

/// One remembered answer.
#[derive(Debug, Clone, Copy)]
struct Cached {
    is_admin: bool,
    at: Instant,
}

/// Asks a steel_online whether the bearer of a token is one of its administrators.
#[derive(Debug, Default)]
pub struct RemoteAdmins {
    seen: Mutex<HashMap<String, Cached>>,
}

impl RemoteAdmins {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the cloud says this caller is a global administrator.
    ///
    /// `uid` is only the cache key — the *question* is asked with `token`, and the cloud
    /// answers about whoever that token belongs to. Any failure is `false`, so a machine
    /// with no cloud configured, no uplink and nothing cached simply has no remote
    /// administrators, which is where this started.
    pub async fn is_admin(&self, uid: &str, token: &str) -> bool {
        if let Some(fresh) = self.cached(uid, CACHE_FOR) {
            return fresh;
        }

        let mut reached_one = false;
        for cloud in Self::whom_to_ask() {
            match self.ask(&cloud, token).await {
                Ok(true) => {
                    if let Ok(mut seen) = self.seen.lock() {
                        seen.insert(uid.to_owned(), Cached { is_admin: true, at: Instant::now() });
                    }
                    return true;
                }
                Ok(false) => reached_one = true,
                Err(e) => {
                    // Debug, not warn: at a venue this fails on every page load by
                    // design, and a warning per page load is how a log stops being read.
                    tracing::debug!("could not ask {cloud} about {uid}: {e:#}");
                }
            }
        }

        if reached_one {
            // A deployment answered, and the answer was no. That is a fact worth
            // remembering, so the next page load does not ask again.
            if let Ok(mut seen) = self.seen.lock() {
                seen.insert(uid.to_owned(), Cached { is_admin: false, at: Instant::now() });
            }
            return false;
        }
        // Nothing could be reached — the usual state at a venue. A stale answer at any age
        // beats taking the controls away from somebody mid-race because the uplink dropped.
        self.cached(uid, Duration::MAX).unwrap_or(false)
    }

    /// The deployments worth asking, in order.
    ///
    /// The one this machine syncs with, and then — when they differ — the one its
    /// **environment** names. That second one is not belt and braces: the control that
    /// chooses a deployment is administrator-only, so if only the chosen cloud were asked,
    /// pointing a machine at a deployment you do not administer would take away the
    /// control that would point it back, and the only way out would be an environment
    /// variable on the laptop — which is the problem this module exists to solve.
    ///
    /// `STEEL_CLOUD_URL` is set by whoever installed the app, the same authority that sets
    /// `STEEL_SUPER_ADMIN_UIDS`, so trusting its administrators is exactly as much trust
    /// as the local list already represents.
    fn whom_to_ask() -> Vec<String> {
        // Switched off the network means off it, including for this. Nothing is asked,
        // and the fall-through below uses a remembered answer at any age — which is what
        // stops an administrator losing their controls the moment they go offline, and
        // there is nobody to ask for a fresh answer anyway.
        if crate::cloud_choice::is_offline() {
            return Vec::new();
        }
        let mut clouds = Vec::new();
        if let Some(chosen) = crate::cloud_choice::resolved() {
            clouds.push(chosen);
        }
        if let Some(home) = crate::cloud_choice::from_environment() {
            if !clouds.contains(&home) {
                clouds.push(home);
            }
        }
        clouds
    }

    /// A remembered answer no older than `max_age`.
    fn cached(&self, uid: &str, max_age: Duration) -> Option<bool> {
        let seen = self.seen.lock().ok()?;
        let entry = seen.get(uid)?;
        (entry.at.elapsed() <= max_age).then_some(entry.is_admin)
    }

    /// One `GET {cloud}/api/me` with the caller's token.
    async fn ask(&self, cloud: &str, token: &str) -> anyhow::Result<bool> {
        let response = crate::http_client::builder()
            .timeout(TIMEOUT)
            .build()?
            .get(format!("{cloud}{}", crate::api::ME_PATH))
            .bearer_auth(token)
            .send()
            .await?;
        // A 401 is a real answer — this token means nothing to that deployment — and not
        // something to retry or cache as an error. It is simply not an administrator.
        if !response.status().is_success() {
            return Ok(false);
        }
        let info: crate::api::UserInfo = response.json().await?;
        Ok(info.super_admin)
    }

    /// Forgets everything, so the next question reaches the cloud.
    ///
    /// Called when the machine is pointed at a different deployment: the answers it holds
    /// are answers from the *previous* one, and an administrator of the test deployment is
    /// not thereby an administrator of production.
    pub fn forget_all(&self) {
        if let Ok(mut seen) = self.seen.lock() {
            seen.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cloud choice is one process-wide value, so every test that sets it holds
    /// `cloud_choice::SERIALISE` — these two did not, and one of them pointing it at
    /// `127.0.0.1:1` mid-way through `the_environment_is_asked…` failed that test in CI.
    /// Held across the awaits on purpose: a tokio test runs on one thread, and releasing it
    /// there would let another test change the choice under this one.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn with_no_cloud_and_nothing_cached_nobody_is_an_administrator() {
        let _guard = crate::cloud_choice::SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        crate::cloud_choice::choose(None);
        // SAFETY: this test does not run concurrently with the cloud_choice ones, which
        // hold their own lock; here the variable is only being cleared.
        let admins = RemoteAdmins::new();
        // Whatever the environment holds, an unreachable or absent cloud is `false`
        // rather than an error that would break signing in.
        assert!(!admins.is_admin("someone", "a-token").await);
    }

    #[tokio::test]
    async fn a_remembered_answer_is_reused_and_can_be_forgotten() {
        let admins = RemoteAdmins::new();
        if let Ok(mut seen) = admins.seen.lock() {
            seen.insert("boss".into(), Cached { is_admin: true, at: Instant::now() });
        }
        // No HTTP happens: the answer is fresh.
        assert!(admins.is_admin("boss", "irrelevant").await);

        admins.forget_all();
        // And now there is nothing to fall back on, with no cloud configured.
        assert!(!admins.is_admin("boss", "irrelevant").await);
    }

    #[test]
    fn the_environment_is_asked_as_well_as_the_chosen_deployment() {
        // This test is the other half of `cloud_choice`'s state, so it takes that module's
        // lock. It used to take none, on the reasoning that the tests over there held one
        // of their own — which left this `set_var`/`remove_var` pair free to run in the
        // middle of them, and did, in CI.
        let _guard = crate::cloud_choice::SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the guard above is what keeps this the only thread touching the
        // environment.
        unsafe { std::env::set_var("STEEL_CLOUD_URL", "https://home.example") };

        crate::cloud_choice::choose(Some("https://chosen.example".to_owned()));
        // Chosen first — it is the one the race is being synced to — and the machine's
        // own default after it, so an administrator there can always point it back.
        assert_eq!(
            RemoteAdmins::whom_to_ask(),
            vec!["https://chosen.example".to_owned(), "https://home.example".to_owned()]
        );

        // Not asked twice when they are the same deployment.
        crate::cloud_choice::choose(Some("https://home.example".to_owned()));
        assert_eq!(RemoteAdmins::whom_to_ask(), vec!["https://home.example".to_owned()]);

        crate::cloud_choice::choose(None);
        unsafe { std::env::remove_var("STEEL_CLOUD_URL") };
        assert!(RemoteAdmins::whom_to_ask().is_empty());
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn a_stale_answer_survives_the_cloud_being_unreachable() {
        let _guard = crate::cloud_choice::SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        let admins = RemoteAdmins::new();
        if let Ok(mut seen) = admins.seen.lock() {
            // Older than CACHE_FOR, so it is not "fresh" — but it is all there is.
            seen.insert(
                "boss".into(),
                Cached { is_admin: true, at: Instant::now() - CACHE_FOR * 2 },
            );
        }
        // Pointed at somewhere that will not answer inside the timeout.
        crate::cloud_choice::choose(Some("http://127.0.0.1:1".to_owned()));
        assert!(admins.is_admin("boss", "irrelevant").await);
        crate::cloud_choice::choose(None);
    }
}
