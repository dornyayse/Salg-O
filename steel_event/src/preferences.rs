//! How a person likes the interface to show things, kept with their account so another device
//! starts the same way. `GET`/`PUT {ME_PATH}/preferences`.
//!
//! Signed out there is no account to keep them with, and the page holds them in memory for
//! that visit only — nothing is written to the browser.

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
use crate::services::Services;

pub const PREFERENCES_SUFFIX: &str = "preferences";
/// uid → their [`Preferences`].
const NAMESPACE: &str = "preferences";

/// Every setting, each off or empty until chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    /// The events list shows practice events (`Event::demo`). Off for everybody until they
    /// turn it on.
    #[serde(default)]
    pub events_show_demo: bool,
}

pub async fn of(core: &Core, uid: &str) -> Result<Preferences> {
    Ok(core.get(NAMESPACE, uid).await?.unwrap_or_default())
}

/// Forgets them — part of deleting the account.
pub async fn forget(core: &Core, uid: &str) -> Result<()> {
    core.delete_untracked(NAMESPACE, uid).await
}

pub fn attach_preferences(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{ME_PATH}/{PREFERENCES_SUFFIX}"), get(read).put(write))
            .with_state(services),
    )
}

async fn read(State(services): State<Arc<Services>>, AuthUser(claims): AuthUser) -> ApiResult<Json<Preferences>> {
    Ok(Json(of(&services.core, &claims.sub).await?))
}

async fn write(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(preferences): Json<Preferences>,
) -> ApiResult<Json<Preferences>> {
    // A key acts as its maker on races; how their screens look is theirs to set.
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    services.core.set_untracked(NAMESPACE, &claims.sub, &preferences).await?;
    Ok(Json(preferences))
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn off_until_chosen_kept_per_person_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        assert!(!of(&core, "anna").await.unwrap().events_show_demo, "off for everybody at first");
        core.set_untracked(NAMESPACE, "anna", &Preferences { events_show_demo: true }).await.unwrap();
        assert!(of(&core, "anna").await.unwrap().events_show_demo);
        assert!(!of(&core, "bela").await.unwrap().events_show_demo, "one person's, not everybody's");
        forget(&core, "anna").await.unwrap();
        assert!(!of(&core, "anna").await.unwrap().events_show_demo);
    }
}
