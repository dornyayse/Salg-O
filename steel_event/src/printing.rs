//! Printing settings below the deployment's: an **organisation's** and a **user's** — the
//! printers each has registered (by name and/or Bluetooth address, with the encoding, code
//! page and cutter each needs) and the slip each prints per event type, and which organisation
//! a user prints for.
//!
//! Four levels in all, one order everywhere: **the competition's own slip, then the active
//! organisation's, then the user's, then the deployment's** (`print_template`,
//! `printer_profiles`); for a printer, a match by Bluetooth address beats one by name at any
//! level. The browser resolves them (`steel_ui/src/print/printingLevels.ts`); this keeps them.
//! `docs/PRINTING.md`.
//!
//! Kept by the cloud alone, like the organisations themselves, and mounted by steel_online:
//! a machine's page asks the cloud and keeps the answer, so a venue offline prints with the
//! last copy.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Result, bail};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::event::SlipTemplate;
use crate::http_error::{ApiError, ApiResult};
use crate::org::OrgRole;
use crate::printer_profiles::{PrinterProfile, checked};
use crate::services::Services;

/// `GET`/`PUT`: the caller's own settings, and which organisation they print for.
pub const ME_PRINTING_PATH: &str = "/api/me/printing";
/// `GET` for the organisation's members, `PUT` for its administrators: `{ORGS_PATH}/{id}/printing`.
pub const ORG_PRINTING_SUFFIX: &str = "printing";

const NAMESPACE: &str = "printing";
/// A slip's HTML past this is not a slip.
const MAX_TEMPLATE_BYTES: usize = 256 * 1024;

/// One level's settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PrintingSettings {
    #[serde(default)]
    pub printers: Vec<PrinterProfile>,
    /// The slip per event type (`schema_id`), as a competition carries one.
    #[serde(default)]
    pub templates: BTreeMap<String, SlipTemplate>,
    /// A user's only: the organisation whose printers and slips apply wherever they print.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_org: Option<String>,
}

fn org_key(id: &str) -> String {
    format!("org:{id}")
}
fn user_key(uid: &str) -> String {
    format!("user:{uid}")
}

async fn load(core: &Core, key: &str) -> Result<PrintingSettings> {
    Ok(core.get::<PrintingSettings>(NAMESPACE, key).await?.unwrap_or_default())
}

/// Checks a level's settings: the printer list as the deployment's is checked, each slip an
/// event type's with something in it.
fn check(mut settings: PrintingSettings) -> Result<PrintingSettings> {
    settings.printers = checked(settings.printers)?;
    for (schema, slip) in &settings.templates {
        if !steel_formats::is_ident(schema) {
            bail!("{schema} is not an event type");
        }
        if slip.html.trim().is_empty() {
            bail!("the slip for {schema} is empty");
        }
        if slip.html.len() > MAX_TEMPLATE_BYTES {
            bail!("the slip for {schema} is too large");
        }
    }
    Ok(settings)
}

pub async fn org_settings(core: &Core, org_id: &str) -> Result<PrintingSettings> {
    let mut settings = load(core, &org_key(org_id)).await?;
    settings.active_org = None;
    Ok(settings)
}

pub async fn save_org_settings(core: &Core, org_id: &str, settings: PrintingSettings, actor: &Actor) -> Result<PrintingSettings> {
    let mut settings = check(settings)?;
    settings.active_org = None;
    core.set(NAMESPACE, &org_key(org_id), &settings, actor.context("save_org_printing")).await?;
    Ok(settings)
}

pub async fn user_settings(core: &Core, uid: &str) -> Result<PrintingSettings> {
    load(core, &user_key(uid)).await
}

pub async fn save_user_settings(core: &Core, uid: &str, settings: PrintingSettings, actor: &Actor) -> Result<PrintingSettings> {
    let settings = check(settings)?;
    core.set(NAMESPACE, &user_key(uid), &settings, actor.context("save_user_printing")).await?;
    Ok(settings)
}

/// Mounted by steel_online alone: organisations and their settings are the cloud's.
pub fn attach_printing(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(ME_PRINTING_PATH, get(read_mine).put(write_mine))
        .route(
            &format!("{}/{{id}}/{ORG_PRINTING_SUFFIX}", crate::api::ORGS_PATH),
            get(read_org).put(write_org),
        )
        .with_state(services);
    router.merge(routes)
}

/// The caller's role in the organisation, a global administrator being its owner.
async fn role_in(services: &Services, org_id: &str, claims: &crate::auth::FirebaseClaims) -> ApiResult<OrgRole> {
    let org = services.orgs.get(org_id).await?.ok_or(ApiError::NotFound)?;
    if services.super_admins.contains(claims) {
        return Ok(OrgRole::Owner);
    }
    org.role_of(&claims.sub).ok_or(ApiError::NotFound)
}

async fn read_org(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<PrintingSettings>> {
    // Every member prints with them; nobody else learns what a club's printers are.
    role_in(&services, &id, &claims).await?;
    Ok(Json(org_settings(services.events.core_handle_ref(), &id).await?))
}

async fn write_org(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(settings): Json<PrintingSettings>,
) -> ApiResult<Json<PrintingSettings>> {
    if !role_in(&services, &id, &claims).await?.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    let saved = save_org_settings(services.events.core_handle_ref(), &id, settings, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    Ok(Json(saved))
}

async fn read_mine(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<PrintingSettings>> {
    Ok(Json(user_settings(services.events.core_handle_ref(), &claims.sub).await?))
}

async fn write_mine(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(settings): Json<PrintingSettings>,
) -> ApiResult<Json<PrintingSettings>> {
    // Printing for an organisation takes being in it.
    if let Some(org) = settings.active_org.as_deref() {
        role_in(&services, org, &claims).await.map_err(|_| ApiError::BadRequest("you are not a member of that organisation".into()))?;
    }
    let saved = save_user_settings(services.events.core_handle_ref(), &claims.sub, settings, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    Ok(Json(saved))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printer(name: &str, encoding: &str) -> PrinterProfile {
        PrinterProfile { name: name.into(), mac: None, encoding: encoding.into(), code_page: None, cutter: None, note: String::new() }
    }

    #[tokio::test]
    async fn each_level_keeps_its_own_and_an_organisation_has_no_active_org() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        assert_eq!(user_settings(&core, "anna").await.unwrap(), PrintingSettings::default());

        let mut slips = BTreeMap::new();
        slips.insert("individual".to_owned(), SlipTemplate { html: "<p>{{competitor.name}}</p>".into(), doc: None });
        let org = PrintingSettings { printers: vec![printer("PT-210", "utf8")], templates: slips, active_org: Some("x".into()) };
        let saved = save_org_settings(&core, "club", org, &Actor::system()).await.unwrap();
        assert_eq!(saved.active_org, None);
        assert_eq!(org_settings(&core, "club").await.unwrap(), saved);

        let mine = PrintingSettings { printers: vec![printer("MPT-II", "cp852")], active_org: Some("club".into()), ..Default::default() };
        save_user_settings(&core, "anna", mine.clone(), &Actor::system()).await.unwrap();
        assert_eq!(user_settings(&core, "anna").await.unwrap(), mine);
        assert_eq!(user_settings(&core, "bela").await.unwrap(), PrintingSettings::default());
    }

    #[tokio::test]
    async fn refuses_a_slip_that_is_no_slip() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        for (schema, html) in [("individual", "  "), ("Not An Id", "<p></p>")] {
            let mut slips = BTreeMap::new();
            slips.insert(schema.to_owned(), SlipTemplate { html: html.into(), doc: None });
            let settings = PrintingSettings { templates: slips, ..Default::default() };
            assert!(save_user_settings(&core, "anna", settings, &Actor::system()).await.is_err());
        }
    }
}
