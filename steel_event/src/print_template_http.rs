//! The print templates over HTTP.
//!
//! Split between two audiences on purpose, which is why this is not under
//! `/api/super-admin` even though editing one is an administrator's job:
//!
//! * **Reading** is for anybody signed in. Whoever is at the finish printing slips is
//!   usually the person with the fewest rights on the event, and a template they could not
//!   fetch is a printer that does not work for exactly them.
//! * **Writing** is for a global administrator, checked here against the verified token
//!   like every other administrator route — deployment-wide HTML changes the paper handed
//!   out at every race on this server.
//!
//! A non-admin trying to write gets 404 rather than 403, matching the rest of the
//! administrator surface: what they cannot use is not advertised to them.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::PRINT_TEMPLATES_PATH;
use crate::audit::Actor;
use crate::auth::{AuthUser, FirebaseClaims};
use crate::http_error::{ApiError, ApiResult};
use crate::print_template::PrintTemplate;
use crate::services::Services;

/// One event type and the slip it prints, as the editor lists them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateSummary {
    pub schema_id: String,
    /// What the event type is called on the create-an-event screen.
    pub schema_name: String,
    /// The format that declares it, so two similarly named types are told apart.
    pub format_id: String,
    pub format_name: String,
    pub html: String,
    /// The document the HTML was compiled from, where the template is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<serde_json::Value>,
    /// Whether somebody has saved this, or it is still the built-in default.
    pub customised: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct SaveTemplate {
    pub html: String,
    /// The document, where the editor drew one. Optional, so a client that only knows how
    /// to send HTML still can.
    #[serde(default)]
    pub doc: Option<serde_json::Value>,
}

pub fn attach_print_templates(router: Router, services: Arc<Services>) -> Router {
    let templates = Router::new()
        .route(PRINT_TEMPLATES_PATH, get(list_templates))
        .route(
            &format!("{PRINT_TEMPLATES_PATH}/{{schema_id}}"),
            get(get_template).put(save_template).delete(reset_template),
        )
        .with_state(services);
    router.merge(templates)
}

fn require_admin(services: &Services, claims: &FirebaseClaims) -> ApiResult<()> {
    if services.super_admins.contains(claims) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// Every event type this build carries, with its slip.
///
/// Driven by the formats rather than by what is stored, so an event type nobody has
/// customised still appears — with the default in it, ready to edit. A list of *stored*
/// templates would start empty and look broken.
async fn list_templates(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
) -> ApiResult<Json<Vec<TemplateSummary>>> {
    let mut out = Vec::new();
    for format in crate::format_host::all() {
        for schema in format.event_schemas() {
            let held = services.print_templates.get(&schema.id).await?;
            out.push(TemplateSummary {
                schema_id: schema.id.clone(),
                schema_name: schema.name.clone(),
                format_id: format.id().to_owned(),
                format_name: format.name().to_owned(),
                customised: held.customised,
                html: held.html,
                doc: held.doc,
                updated_at: held.updated_at,
            });
        }
    }
    Ok(Json(out))
}

/// One event type's slip, falling back to the built-in default.
async fn get_template(
    State(services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
    Path(schema_id): Path<String>,
) -> ApiResult<Json<PrintTemplate>> {
    // **Deliberately not checked against the schemas this build offers**, unlike writing.
    //
    // A schema that has been renamed or folded into another — four of them were, when a
    // competition became individual-or-team — is still named by every event created on it
    // until a migration has run. Refusing here would mean a finish that cannot print, which
    // is a race stopped by a word in a list. Nothing is stored on this path, so an unknown
    // id costs one lookup that misses and gets the built-in slip, which is the right answer
    // for an event type nobody has customised anyway.
    Ok(Json(services.print_templates.get(&schema_id).await?))
}

async fn save_template(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(schema_id): Path<String>,
    Json(body): Json<SaveTemplate>,
) -> ApiResult<Json<PrintTemplate>> {
    require_admin(&services, &claims)?;
    if crate::format_host::by_schema(&schema_id).is_none() {
        return Err(ApiError::NotFound);
    }
    // Generous, because a slip with a club's logo inlined as a data URI is a real thing
    // somebody will do, and mean enough that a paste of the wrong buffer is refused rather
    // than stored for ever.
    let drawn = body.doc.as_ref().map(|d| d.to_string().len()).unwrap_or(0);
    if body.html.len() + drawn > 256 * 1024 {
        return Err(ApiError::BadRequest("that template is too large".into()));
    }
    let actor = Actor::from_claims(&claims);
    Ok(Json(services.print_templates.save(&schema_id, &body.html, body.doc, &actor).await?))
}

/// Puts an event type back on the built-in default.
async fn reset_template(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(schema_id): Path<String>,
) -> ApiResult<StatusCode> {
    require_admin(&services, &claims)?;
    services.print_templates.reset(&schema_id, &Actor::from_claims(&claims)).await?;
    Ok(StatusCode::NO_CONTENT)
}
