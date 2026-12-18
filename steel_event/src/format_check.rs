//! Whether this machine can open an event at all.
//!
//! A format used to be code that could be fetched: a laptop that joined a race whose format
//! it had never seen downloaded the bundle from whoever was serving it, hashed it against a
//! digest the cloud vouched for, and compiled it. That machinery is gone with the plugin
//! system — replication carries documents, and the code is in the binary.
//!
//! **That is a loss, and this module is where it is admitted.** A machine running an older
//! release cannot open an event created on a newer format, and there is now nothing it can
//! download to fix that. So the answer has to be a sentence somebody at a venue can act on —
//! "this machine is running an older version of steel; update it" — rather than a 404 on a
//! URL, which is what a missing format looked like before anyone thought about it.
//!
//! The shape of the answer is unchanged from `plugin_fetch`'s, because the frontend awaits it
//! inside the format's lazy factory and shows whatever it says.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::{Json, Router};
use axum::routing::post;
use serde::{Deserialize, Serialize};

use crate::api::EVENTS_PATH;
use crate::auth::AuthUser;
use crate::event::Event;
use crate::events_http::authorize;
use crate::http_error::ApiResult;
use crate::services::Services;

/// The URL segment the check is served under, under an event.
pub const ENSURE_SUFFIX: &str = "plugins/ensure";

/// What this machine can do about one format the event runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FormatOutcome {
    /// This build carries it.
    Present { id: String },
    /// It is not here, and there is nothing to fetch. `why` is meant to be read by a person
    /// at a venue, standing in front of a race they cannot open.
    Missing { id: String, why: String },
}

impl FormatOutcome {
    pub fn id(&self) -> &str {
        match self {
            Self::Present { id } | Self::Missing { id, .. } => id,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }
}

/// What one check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnsureReport {
    pub event_id: String,
    /// Named `plugins` on the wire because that is what the frontend and every joined
    /// machine already read. The word is the only thing left of them.
    pub plugins: Vec<FormatOutcome>,
    /// True when every format the event needs is in this build.
    pub ready: bool,
}

impl EnsureReport {
    fn of(event_id: &str, formats: Vec<FormatOutcome>) -> Self {
        let ready = !formats.iter().any(FormatOutcome::is_missing);
        Self { event_id: event_id.to_owned(), plugins: formats, ready }
    }
}

/// Whether this build can open `event`, and what to say if it cannot.
pub fn check_event(event: &Event) -> EnsureReport {
    let wanted: Vec<String> = event
        .schema
        .as_ref()
        .map(|s| s.plugin_id.clone())
        .into_iter()
        .chain(event.plugins.iter().cloned())
        .collect();

    let mut seen: Vec<String> = Vec::new();
    let mut outcomes = Vec::new();
    for id in wanted {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id.clone());
        outcomes.push(match crate::format_host::native(&id) {
            Some(_) => FormatOutcome::Present { id },
            None => FormatOutcome::Missing {
                why: format!(
                    "This machine is running steel {}, which does not have the {id} format. \
                     Update it to open this race — there is nothing to download for it.",
                    env!("CARGO_PKG_VERSION"),
                ),
                id,
            },
        });
    }
    EnsureReport::of(&event.id, outcomes)
}

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_format_check(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(&format!("{EVENTS_PATH}/{{eid}}/{ENSURE_SUFFIX}"), post(ensure_route))
        .with_state(services);
    router.merge(routes)
}

/// `POST {EVENTS_PATH}/{id}/plugins/ensure` — can this machine open the event?
///
/// Any member may ask, deliberately: the person who needs the format is whoever is looking at
/// the race, and a helper at download waiting for a manager to press something first would be
/// a worse race day. It answers from the binary, so it is instant and cannot fail for a
/// network reason.
async fn ensure_route(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<EnsureReport>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    Ok(Json(check_event(&event)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_this_build_has_is_present() {
        let mut event = Event::new("Cup");
        event.schema = Some(crate::event::EventSchemaBinding {
            plugin_id: "multiday".into(),
            schema_id: "individual".into(),
            config: serde_json::json!({}),
        });
        let report = check_event(&event);
        assert!(report.ready);
        assert_eq!(report.plugins, vec![FormatOutcome::Present { id: "multiday".into() }]);
    }

    /// The loss, said out loud. A venue laptop on last year's build meets a race created on a
    /// format it has never heard of, and there is no longer a bundle to fetch — so the answer
    /// has to name the machine's own version and the thing to do about it.
    #[test]
    fn a_format_this_build_does_not_have_says_to_update_the_machine() {
        let mut event = Event::new("Cup");
        event.schema = Some(crate::event::EventSchemaBinding {
            plugin_id: "trail_o".into(),
            schema_id: "trail_o".into(),
            config: serde_json::json!({}),
        });
        let report = check_event(&event);
        assert!(!report.ready);
        let FormatOutcome::Missing { why, .. } = &report.plugins[0] else {
            panic!("expected the format to be missing, got {:?}", report.plugins[0]);
        };
        assert!(why.contains("Update it"), "{why}");
        assert!(why.contains(env!("CARGO_PKG_VERSION")), "{why}");
        assert!(why.contains("nothing to download"), "{why}");
    }
}
