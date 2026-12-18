//! Keeping a phone that is running a race serving, with the app in the background.
//!
//! Every few seconds: does this machine hold a race? While it does, the foreground service of
//! `tauri-plugin-keep-running` runs, naming the race in its notification; when it lets go, the
//! service stops. Decided here, from the lease, rather than by the page — the page is what
//! Android pauses first, and a race can be taken over from another machine while nobody is
//! looking at this one. Why it matters: `docs/RACE_DAY_SYNC.md`, *A phone running the race*.

use std::sync::Arc;
use std::time::Duration;

use tauri_plugin_keep_running::KeepRunningExt as _;

/// Short enough that a race taken on the phone is covered before its owner puts it down.
const EVERY: Duration = Duration::from_secs(10);

/// How often a running service is refreshed: its notification shown again if it was swiped
/// away, its wake lock renewed.
const REFRESH: Duration = Duration::from_secs(60);

pub async fn run(app: tauri::AppHandle, services: Arc<steel_event::Services>) {
    // What the notification says now; `None` while the service is not running.
    let mut shown: Option<String> = None;
    let mut refreshed = std::time::Instant::now();
    loop {
        let held = match steel_event::races_held_here(&services).await {
            Ok(held) => held,
            Err(e) => {
                tracing::debug!("could not list the races held here: {e}");
                tokio::time::sleep(EVERY).await;
                continue;
            }
        };
        let wanted = match held.as_slice() {
            [] => None,
            [one] => Some(one.name.clone()),
            // Their names rather than a count, which would need words in the phone's language.
            many => Some(many.iter().map(|race| race.name.as_str()).collect::<Vec<_>>().join(", ")),
        };
        let due = wanted.is_some() && refreshed.elapsed() >= REFRESH;
        if wanted != shown || due {
            let app = app.clone();
            let next = wanted.clone();
            let done = tauri::async_runtime::spawn_blocking(move || match &next {
                Some(name) => app.keep_running().start(
                    &format!("{} · {name}", crate::APP_NAME),
                    // Empty: the plugin's own line, in the phone's language.
                    "",
                ),
                None => app.keep_running().stop(),
            })
            .await;
            match done {
                Ok(Ok(())) => {
                    if wanted != shown {
                        tracing::info!(race = ?wanted, "keeping this phone serving");
                    }
                    shown = wanted;
                    refreshed = std::time::Instant::now();
                }
                // Refused while in the background (Android 12+): tried again next time round,
                // which is when the app has come back to the front.
                Ok(Err(e)) => tracing::warn!("{e}"),
                Err(e) => tracing::warn!("keep-running task failed: {e}"),
            }
        }
        tokio::time::sleep(EVERY).await;
    }
}
