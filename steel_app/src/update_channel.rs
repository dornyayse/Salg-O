//! Which release line this machine follows, and getting onto its latest build.
//!
//! Two channels, two folders beside each other on the update blob (`docs/AUTO_UPDATE.md`):
//! **stable** is what production runs — published when a version is deployed — and **alpha**
//! ("testing" on the screen) is every push to main. A build used to follow the channel it was
//! built for, baked into its configuration; now that is only the default, and the machine can
//! be switched. The choice is a file in the application's configuration folder, so it survives
//! an update — which replaces the program, not the folder.
//!
//! Switching offers the newest build of the chosen line **even when it is older**: a testing
//! machine moved to stable is offered production's version though its own alpha numbers
//! higher, because "what production runs" is the point of the choice. Within a line, and moving
//! to testing, only a newer build is offered: testing must never take a machine below stable.

#[cfg(desktop)]
use tauri::Manager as _;

/// What a check found, for the window.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ChannelCheck {
    /// The line this machine follows now.
    pub channel: String,
    /// The version running.
    pub current: String,
    /// The newest build of the line on offer, when it differs from this one as the rule above
    /// allows; `None` when there is nothing to install.
    pub available: Option<Offered>,
    /// Why the line could not be read — nothing published on it yet, no network. The choice
    /// stands, so the window can still offer the other line.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Offered {
    pub version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
    /// Older than what runs: a move from testing back to stable.
    pub older: bool,
}

/// The two lines, as the blob names their folders.
pub const CHANNELS: [&str; 2] = ["stable", "alpha"];

/// A line as people call it.
#[cfg(desktop)]
fn label(channel: &str) -> &str {
    if channel == "alpha" { "testing" } else { channel }
}

#[cfg(desktop)]
fn choice_file(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_config_dir().ok().map(|dir| dir.join("update-channel"))
}

/// Where this build looks when nobody has chosen: the folder its configured endpoint names.
#[cfg(desktop)]
fn built_for(app: &tauri::AppHandle) -> Option<(String, String)> {
    let endpoint = app
        .config()
        .plugins
        .0
        .get("updater")?
        .get("endpoints")?
        .get(0)?
        .as_str()?
        .to_owned();
    // `{base}/{channel}/latest.json`
    let without = endpoint.strip_suffix("/latest.json")?;
    let (base, channel) = without.rsplit_once('/')?;
    Some((base.to_owned(), channel.to_owned()))
}

#[cfg(desktop)]
fn chosen(app: &tauri::AppHandle) -> Option<String> {
    let (_, built) = built_for(app)?;
    let stored = choice_file(app)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| CHANNELS.contains(&s.as_str()));
    Some(stored.unwrap_or(built))
}

/// The updater for `channel`, offering what the rule in the module header allows.
#[cfg(desktop)]
fn updater_for(app: &tauri::AppHandle, channel: &str) -> Result<tauri_plugin_updater::Updater, String> {
    use tauri_plugin_updater::UpdaterExt as _;
    let (base, _) = built_for(app).ok_or("this build has nowhere to update from")?;
    let url = format!("{base}/{channel}/latest.json").parse().map_err(|e| format!("{e}"))?;
    let to_stable = channel == "stable";
    app.updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .version_comparator(move |current, release| {
            // On stable while running a testing build: production's version, older or not.
            if to_stable && !current.pre.is_empty() {
                release.version != current
            } else {
                release.version > current
            }
        })
        .build()
        .map_err(|e| e.to_string())
}

/// `invoke("update_channel_check", { channel? })` — the line this machine follows (or `channel`,
/// which is then stored as its choice) and what it has on offer.
#[tauri::command]
pub async fn update_channel_check(
    app: tauri::AppHandle,
    channel: Option<String>,
) -> Result<ChannelCheck, String> {
    #[cfg(desktop)]
    {
        if let Some(asked) = channel.as_deref() {
            if !CHANNELS.contains(&asked) {
                return Err(format!("no update channel called {asked}"));
            }
            let path = choice_file(&app).ok_or("no configuration folder to keep the choice in")?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, asked).map_err(|e| e.to_string())?;
        }
        let channel = chosen(&app).ok_or("this build has nowhere to update from")?;
        let current = app.package_info().version.to_string();
        let found = match updater_for(&app, &channel)?.check().await {
            Ok(found) => found,
            Err(e) => {
                let problem = format!("the {} channel could not be read ({e}) — nothing may be published on it yet", label(&channel));
                return Ok(ChannelCheck { channel, current, available: None, problem: Some(problem) });
            }
        };
        let available = found.map(|update| {
            let older = semver::Version::parse(&update.version)
                .ok()
                .zip(semver::Version::parse(&current).ok())
                .is_some_and(|(offered, running)| offered < running);
            Offered {
                version: update.version.clone(),
                notes: update.body.clone(),
                date: update.date.map(|d| d.to_string()),
                older,
            }
        });
        Ok(ChannelCheck { channel, current, available, problem: None })
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, channel);
        Err("a phone is updated by its store".to_owned())
    }
}

/// `invoke("update_channel_install")` — downloads and installs the build the chosen line offers,
/// then restarts into it. The window has already checked that no race is running here.
#[tauri::command]
pub async fn update_channel_install(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    {
        let channel = chosen(&app).ok_or("this build has nowhere to update from")?;
        let update = updater_for(&app, &channel)?
            .check()
            .await
            .map_err(|e| e.to_string())?
            .ok_or("nothing to install on this channel")?;
        tracing::info!(channel, version = %update.version, "installing an update");
        update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
        app.restart();
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err("a phone is updated by its store".to_owned())
    }
}
