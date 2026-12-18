//! Tokens from the Container App's managed identity (`IDENTITY_ENDPOINT`/`IDENTITY_HEADER`) — no
//! key, no secret on the deployment. One per Azure resource asked for (storage for the files and
//! the archive, management for `crate::monitoring`), kept until five minutes before it expires.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;
use tokio::sync::Mutex;

/// Azure Storage, for blobs.
pub const STORAGE: &str = "https://storage.azure.com/";
/// Azure Resource Manager, for metrics and resource state.
pub const MANAGEMENT: &str = "https://management.azure.com/";

fn held() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static HELD: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

/// Whether this process runs with a managed identity at all.
pub fn available() -> bool {
    std::env::var("IDENTITY_ENDPOINT").is_ok() && std::env::var("IDENTITY_HEADER").is_ok()
}

/// A bearer token for `resource`.
pub async fn token(resource: &str) -> Result<String> {
    let mut held = held().lock().await;
    if let Some((token, until)) = held.get(resource)
        && Instant::now() < *until
    {
        return Ok(token.clone());
    }
    let endpoint = std::env::var("IDENTITY_ENDPOINT").context("no managed identity here (IDENTITY_ENDPOINT)")?;
    let secret = std::env::var("IDENTITY_HEADER").context("no managed identity here (IDENTITY_HEADER)")?;
    #[derive(Deserialize)]
    struct Answer {
        access_token: String,
        #[serde(default)]
        expires_in: Option<serde_json::Value>,
    }
    let answer: Answer = crate::http_client::client()
        .get(format!("{endpoint}?resource={}&api-version=2019-08-01", resource.replace(':', "%3A").replace('/', "%2F")))
        .header("X-IDENTITY-HEADER", secret)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let seconds = answer
        .expires_in
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
        .unwrap_or(3600);
    let until = Instant::now() + Duration::from_secs(seconds.saturating_sub(300).max(60));
    held.insert(resource.to_owned(), (answer.access_token.clone(), until));
    Ok(answer.access_token)
}
