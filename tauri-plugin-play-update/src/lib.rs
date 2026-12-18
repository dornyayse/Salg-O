//! Google Play's flexible in-app update, for the Android app. `docs/GOOGLE_PLAY.md`.
//!
//! Play is the only way a Play app may update, and it decides what is newer for this user —
//! track included, so an internal tester is offered the internal build. The download runs in
//! the background; installing restarts the app, so it is a press, withheld while the phone
//! runs a race. A copy not installed from Play answers `not_from_play`.
//!
//! Off Android this does nothing and still compiles, like the other plugins here.

use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;

/// Matches the `namespace` in `android/build.gradle.kts`.
#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "hu.dornyayse.playupdate";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Platform(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// What Play says about this copy — `check`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Check {
    /// `not_from_play`, `current`, `available`, `downloading` or `downloaded`.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloaded_bytes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<i64>,
}

/// The handle the application keeps.
pub struct PlayUpdate<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<R: Runtime> PlayUpdate<R> {
    /// Whether Play has something newer for this user. Blocks: call it off the runtime.
    pub fn check(&self) -> Result<Check> {
        #[cfg(target_os = "android")]
        {
            self.handle.run_mobile_plugin::<Check>("check", ()).map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        Ok(Check { state: "not_from_play".into(), version_code: None, downloaded_bytes: None, total_bytes: None })
    }

    /// Play's own sheet; on yes the download starts in the background. Answers whether it was
    /// accepted.
    pub fn start(&self) -> Result<bool> {
        #[cfg(target_os = "android")]
        {
            #[derive(serde::Deserialize)]
            struct Started {
                accepted: bool,
            }
            self.handle
                .run_mobile_plugin::<Started>("start", ())
                .map(|s| s.accepted)
                .map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Platform("only the Android app is updated by Google Play".into()))
    }

    /// Install what was downloaded. Android restarts the app, so on success this does not return.
    pub fn complete(&self) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin::<serde_json::Value>("complete", ())
                .map(|_| ())
                .map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Platform("only the Android app is updated by Google Play".into()))
    }
}

/// Reach the plugin from an app handle.
pub trait PlayUpdateExt<R: Runtime> {
    fn play_update(&self) -> &PlayUpdate<R>;
}

impl<R: Runtime, T: Manager<R>> PlayUpdateExt<R> for T {
    fn play_update(&self) -> &PlayUpdate<R> {
        self.state::<PlayUpdate<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("play-update")
        .setup(|app, _api| {
            #[cfg(target_os = "android")]
            let plugin = PlayUpdate { handle: _api.register_android_plugin(PLUGIN_IDENTIFIER, "PlayUpdatePlugin")? };
            #[cfg(not(target_os = "android"))]
            let plugin = PlayUpdate::<R> { _runtime: std::marker::PhantomData };
            app.manage(plugin);
            Ok(())
        })
        .build()
}
