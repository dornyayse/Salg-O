//! Sends what this machine's log gained to the cloud, for the deployment's administrators —
//! `steel_event::machine_logs` is the other half and says why.
//!
//! Every five minutes (the first a minute after starting), when switched on — it is unless
//! somebody turned it off on this machine — signed in and with a cloud chosen: the log from where
//! the last upload stopped, a whole line at a time, at most [`CHUNK`] per upload and
//! [`CHUNKS_PER_PASS`] uploads per pass, credentials masked before it leaves. Where it stopped is
//! written down (`logs/upload.offset`), so nothing is sent twice and a machine that was offline
//! catches up. A file shorter than that place was moved aside at a restart and is read from the
//! start. A cloud with no file store answers 404 and is asked again in an hour; a day's allowance
//! spent answers 429 and waits.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Under the server's limit, so masking that lengthens a line cannot push one over.
const CHUNK: usize = 200 * 1024;
const CHUNKS_PER_PASS: usize = 8;
const EVERY: Duration = Duration::from_secs(5 * 60);
const FIRST_AFTER: Duration = Duration::from_secs(60);
const NO_STORE_WAIT: Duration = Duration::from_secs(60 * 60);

/// What the settings card shows.
#[derive(Debug, Clone, Default, Serialize)]
pub struct LogUploadState {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_upload_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Prefs {
    enabled: bool,
}

static STATE: Mutex<Option<(PathBuf, LogUploadState)>> = Mutex::new(None);

fn prefs_path(logs: &Path) -> PathBuf {
    logs.join("upload.json")
}

fn read_enabled(logs: &Path) -> bool {
    std::fs::read(prefs_path(logs))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Prefs>(&raw).ok())
        .is_none_or(|p| p.enabled)
}

fn with_state<T>(f: impl FnOnce(&mut LogUploadState) -> T) -> Option<T> {
    STATE.lock().ok().and_then(|mut s| s.as_mut().map(|(_, state)| f(state)))
}

/// Starts sending `logs/steel_app.log` from `logs`, for as long as the app runs.
pub fn start(logs: PathBuf, credential: steel_event::CloudCredential, instance_id: String, version: String) {
    let enabled = read_enabled(&logs);
    if let Ok(mut s) = STATE.lock() {
        *s = Some((logs.clone(), LogUploadState { enabled, ..Default::default() }));
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_AFTER).await;
        loop {
            let wait = match pass(&logs, &credential, &instance_id, &version).await {
                Ok(()) => EVERY,
                Err(Wait(wait, why)) => {
                    with_state(|s| s.last_error = why);
                    wait
                }
            };
            tokio::time::sleep(wait).await;
        }
    });
}

/// How long to wait before the next pass, and why, when a pass stopped early.
struct Wait(Duration, Option<String>);

async fn pass(logs: &Path, credential: &steel_event::CloudCredential, instance_id: &str, version: &str) -> Result<(), Wait> {
    if !with_state(|s| s.enabled).unwrap_or(false) {
        return Ok(());
    }
    let (Some(cloud), Some(token)) = (steel_event::cloud_choice::resolved(), credential.current()) else {
        return Ok(());
    };
    let file = logs.join("steel_app.log");
    let offset_file = logs.join("upload.offset");
    let mut offset: u64 = std::fs::read_to_string(&offset_file).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    for _ in 0..CHUNKS_PER_PASS {
        let Ok(bytes) = std::fs::read(&file) else { return Ok(()) };
        if (bytes.len() as u64) < offset {
            offset = 0; // moved aside at a restart: a new file, from its start
        }
        let rest = &bytes[offset as usize..];
        if rest.is_empty() {
            return Ok(());
        }
        // Whole lines only: a line still being written goes next time.
        let take = rest.len().min(CHUNK);
        let take = match rest[..take].iter().rposition(|b| *b == b'\n') {
            Some(newline) => newline + 1,
            None if take == rest.len() => return Ok(()),
            None => take, // one line longer than a chunk: send it in pieces
        };
        let text = steel_event::machine_logs::scrub(&String::from_utf8_lossy(&rest[..take]));
        let body = serde_json::json!({
            "instance_id": instance_id,
            "instance_name": steel_event::machine_name::machine_name(instance_id),
            "version": version,
            "platform": std::env::consts::OS,
            "text": text,
        });
        let url = format!("{}{}", cloud.trim_end_matches('/'), steel_event::machine_logs::MACHINE_LOGS_PATH);
        let sent = steel_event::http_client::client()
            .post(&url)
            .bearer_auth(&token)
            .json(&body)
            .timeout(Duration::from_secs(30))
            .send()
            .await;
        match sent.map(|r| r.status()) {
            Ok(status) if status.is_success() => {
                offset += take as u64;
                let _ = std::fs::write(&offset_file, offset.to_string());
                with_state(|s| {
                    s.last_upload_at = Some(steel_core::now_ts());
                    s.last_error = None;
                });
            }
            Ok(status) if status.as_u16() == 404 => {
                return Err(Wait(NO_STORE_WAIT, Some("the cloud does not keep machines' logs".into())));
            }
            Ok(status) if status.as_u16() == 429 => {
                return Err(Wait(EVERY, Some("today's allowance is used up".into())));
            }
            Ok(status) => return Err(Wait(EVERY, Some(format!("the cloud answered {status}")))),
            Err(e) => return Err(Wait(EVERY, Some(format!("could not reach the cloud: {e}")))),
        }
    }
    Ok(())
}

/// `invoke("log_upload_state")`.
#[tauri::command]
pub fn log_upload_state() -> LogUploadState {
    with_state(|s| s.clone()).unwrap_or_default()
}

/// `invoke("log_upload_set", { enabled })` — kept across restarts.
#[tauri::command]
pub fn log_upload_set(enabled: bool) -> LogUploadState {
    if let Ok(mut s) = STATE.lock()
        && let Some((logs, state)) = s.as_mut()
    {
        let _ = std::fs::create_dir_all(&*logs);
        let _ = std::fs::write(prefs_path(logs), serde_json::to_vec(&Prefs { enabled }).unwrap_or_default());
        state.enabled = enabled;
    }
    log_upload_state()
}
