//! Printer profiles: which encoding a thermal printer gets by default, by its name.
//!
//! A printer's firmware decides how it reads the bytes above 0x7F — CP852 behind one `ESC t`
//! number or another, Windows-1250, UTF-8 — and a slip in the wrong one loses its á and ő.
//! Each device can choose for itself (the printer card's code-page test); this list lets an
//! administrator say it once for a model, matched by the name the printer gives itself over
//! Bluetooth or in the system's printer list. The name is the one thing every path sees: a Web
//! Bluetooth device id is random per browser. `docs/PRINTING.md`.
//!
//! Kept by the cloud alone, read by anybody (`GET {PRINTER_PROFILES_PATH}`), written whole by
//! an administrator. Machines and browsers cache the last answer, so an offline venue uses it.

use std::sync::Arc;

use anyhow::{Result, bail};
use axum::extract::State;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// `GET`: the list, for anybody. Mirrors `steel_ui/src/print/printerProfiles.ts`.
pub const PRINTER_PROFILES_PATH: &str = "/api/printer-profiles";
/// `PUT`: the whole list, administrators only.
pub const SUPER_ADMIN_PRINTER_PROFILES_PATH: &str = "/api/super-admin/printer-profiles";

const NAMESPACE: &str = "printer_profiles";
const KEY: &str = "list";
/// The encodings `steel_ui/src/print/escpos.ts` can write.
pub const ENCODINGS: [&str; 5] = ["cp852", "cp1250", "iso8859-2", "cp850", "utf8"];
const MAX_PROFILES: usize = 200;

/// One model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrinterProfile {
    /// Matched against the printer's name, letters and digits only and case aside, as a part
    /// of it: `PT-210` matches `PT210L_318B`. May be empty when [`mac`](Self::mac) is given.
    #[serde(default)]
    pub name: String,
    /// One printer by its Bluetooth address, `AA:BB:CC:DD:EE:FF` — beats any name match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    pub encoding: String,
    /// The `ESC t` number, for a single-byte encoding; none for UTF-8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_page: Option<u8>,
    /// Whether it has a cutter. A printer without one (a tear bar only) is not sent the cut
    /// command, which many such printers take as "feed to where the cutter would be" — a
    /// centimetre or two of blank roll under every slip. Absent means it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutter: Option<bool>,
    #[serde(default)]
    pub note: String,
}

fn normalise(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What this deployment knows before anybody wrote the list: the printers tried so far.
fn starting() -> Vec<PrinterProfile> {
    vec![PrinterProfile {
        name: "PT-210".into(),
        mac: None,
        encoding: "utf8".into(),
        code_page: None,
        cutter: Some(false),
        note: "Takes UTF-8; a byte that is not valid UTF-8 swallows the rest of its line. No cutter.".into(),
    }]
}

pub async fn list(core: &Core) -> Result<Vec<PrinterProfile>> {
    Ok(core.get::<Vec<PrinterProfile>>(NAMESPACE, KEY).await?.unwrap_or_else(starting))
}

/// A Bluetooth address in its one written form, `AA:BB:CC:DD:EE:FF`, from any of the forms a
/// platform gives — colons, dashes, underscores (BlueZ), none — or `None` when it is not one.
pub fn normalise_mac(text: &str) -> Option<String> {
    let hex: String = text.chars().filter(char::is_ascii_hexdigit).collect();
    if hex.len() != 12 || text.chars().any(|c| !(c.is_ascii_hexdigit() || ":-_ ".contains(c))) {
        return None;
    }
    let upper = hex.to_ascii_uppercase();
    Some(upper.as_bytes().chunks(2).map(|p| std::str::from_utf8(p).unwrap_or("")).collect::<Vec<_>>().join(":"))
}

/// A list checked: each entry names a printer (a name with a letter or digit in it, or a
/// Bluetooth address), a known encoding, a code page only beside a single-byte one, no printer
/// twice.
pub fn checked(profiles: Vec<PrinterProfile>) -> Result<Vec<PrinterProfile>> {
    if profiles.len() > MAX_PROFILES {
        bail!("at most {MAX_PROFILES} printer profiles");
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(profiles.len());
    for mut p in profiles {
        p.name = p.name.trim().to_owned();
        p.note = p.note.trim().to_owned();
        p.mac = match p.mac.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            None => None,
            Some(text) => Some(normalise_mac(text).ok_or_else(|| anyhow::anyhow!("{text} is not a Bluetooth address"))?),
        };
        let key = match &p.mac {
            Some(mac) => mac.clone(),
            None => normalise(&p.name),
        };
        if key.is_empty() {
            bail!("a printer profile needs a name with a letter or digit in it, or a Bluetooth address");
        }
        if !seen.insert(key) {
            bail!("{} is in the list twice", if p.name.is_empty() { p.mac.clone().unwrap_or_default() } else { p.name.clone() });
        }
        if !ENCODINGS.contains(&p.encoding.as_str()) {
            bail!("{} is not an encoding steel writes", p.encoding);
        }
        if p.encoding == "utf8" {
            p.code_page = None;
        }
        out.push(p);
    }
    Ok(out)
}

/// Replaces the list, [`checked`].
pub async fn save(core: &Core, profiles: Vec<PrinterProfile>, actor: &Actor) -> Result<Vec<PrinterProfile>> {
    let out = checked(profiles)?;
    core.set(NAMESPACE, KEY, &out, actor.context("save_printer_profiles")).await?;
    Ok(out)
}

/// Mounted by steel_online alone: the list is the deployment's, and a machine reads the cloud's.
pub fn attach_printer_profiles(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(PRINTER_PROFILES_PATH, get(read))
        .route(SUPER_ADMIN_PRINTER_PROFILES_PATH, put(write))
        .with_state(services);
    router.merge(routes)
}

async fn read(State(services): State<Arc<Services>>) -> ApiResult<Json<Vec<PrinterProfile>>> {
    Ok(Json(list(services.events.core_handle_ref()).await?))
}

async fn write(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Json(profiles): Json<Vec<PrinterProfile>>,
) -> ApiResult<Json<Vec<PrinterProfile>>> {
    // 404 rather than 403, as every administrator route answers a non-administrator.
    if !services.is_super_admin(&claims, crate::auth::bearer(&headers)).await {
        return Err(ApiError::NotFound);
    }
    let saved = save(services.events.core_handle_ref(), profiles, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    Ok(Json(saved))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, encoding: &str, code_page: Option<u8>) -> PrinterProfile {
        PrinterProfile { name: name.into(), mac: None, encoding: encoding.into(), code_page, cutter: None, note: String::new() }
    }

    #[tokio::test]
    async fn starts_with_the_known_printers_and_keeps_what_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        assert_eq!(list(&core).await.unwrap(), starting());

        let saved = save(&core, vec![profile(" MPT-II ", "cp852", Some(18)), profile("PT-210", "utf8", Some(4))], &Actor::system())
            .await
            .unwrap();
        assert_eq!(saved[0].name, "MPT-II");
        assert_eq!(saved[1].code_page, None, "UTF-8 takes no code page");
        assert_eq!(list(&core).await.unwrap(), saved);

        // Emptied is emptied: the starting list does not come back.
        save(&core, vec![], &Actor::system()).await.unwrap();
        assert!(list(&core).await.unwrap().is_empty());
    }

    #[test]
    fn a_bluetooth_address_is_written_one_way() {
        assert_eq!(normalise_mac("aa-bb-cc-dd-ee-0f").as_deref(), Some("AA:BB:CC:DD:EE:0F"));
        assert_eq!(normalise_mac("dev_AA_BB_CC_DD_EE_0F").as_deref(), None, "a path is not an address");
        assert_eq!(normalise_mac("AABBCCDDEE0F").as_deref(), Some("AA:BB:CC:DD:EE:0F"));
        assert_eq!(normalise_mac("AA:BB:CC"), None);
        let only_mac = checked(vec![PrinterProfile { mac: Some("aa:bb:cc:dd:ee:0f".into()), ..profile("", "cp852", Some(18)) }]).unwrap();
        assert_eq!(only_mac[0].mac.as_deref(), Some("AA:BB:CC:DD:EE:0F"));
    }

    #[tokio::test]
    async fn refuses_what_a_slip_could_not_use() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        for bad in [
            vec![profile("--", "utf8", None)],
            vec![PrinterProfile { mac: Some("not-a-mac".into()), ..profile("", "utf8", None) }],
            vec![profile("PT-210", "gb18030", None)],
            vec![profile("PT-210", "utf8", None), profile("pt 210", "cp852", Some(18))],
        ] {
            assert!(save(&core, bad, &Actor::system()).await.is_err());
        }
    }
}
