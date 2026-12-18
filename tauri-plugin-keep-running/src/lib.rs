//! Keeping a phone that is running a race awake and serving, with the app in the background.
//!
//! Android pauses an app that is not in front and lets the processor sleep with the screen off,
//! and a phone running a race is a server: venue clients write to it, it sends the race up to
//! the cloud, a station may be plugged into it. While it holds a race steel_app starts this
//! plugin's foreground service — an ongoing notification, a wake lock and a Wi-Fi lock — and
//! stops it when the race is handed back. See `docs/RACE_DAY_SYNC.md`, *A phone running the race*.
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
const PLUGIN_IDENTIFIER: &str = "hu.dornyayse.keeprunning";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Platform(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(target_os = "android")]
#[derive(serde::Serialize)]
struct StartPayload<'a> {
    title: &'a str,
    text: &'a str,
}

/// Whether this phone's "running a race" notification can be seen — `status`.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Status {
    /// The foreground service is up.
    pub running: bool,
    /// Notifications are allowed for the app and its race channel is not turned off. Without
    /// them the service still runs; Android only hides what says so.
    pub notifications: bool,
    /// Left out of battery optimisation.
    pub battery_exempt: bool,
}

/// The handle the application keeps.
pub struct KeepRunning<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<R: Runtime> KeepRunning<R> {
    /// Start, or update the notification of, the service keeping this phone serving. On a
    /// running service this shows the notification again (one swiped away comes back) and
    /// renews its locks.
    ///
    /// Android refuses to start one from the background (Android 12+), so this can fail while
    /// the app is not in front; the caller tries again later. Blocks: call it off the runtime.
    pub fn start(&self, title: &str, text: &str) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin::<serde_json::Value>("start", StartPayload { title, text })
                .map(|_| ())
                .map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (title, text);
            Ok(())
        }
    }

    /// Whether the notification can be seen. Off Android: everything is fine, nothing runs.
    pub fn status(&self) -> Result<Status> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin::<Status>("status", ())
                .map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        Ok(Status { running: false, notifications: true, battery_exempt: true })
    }

    /// Android's question for the notification permission while it may still be asked, its
    /// notification settings for the app once not. Answers which it opened.
    pub fn allow_notifications(&self) -> Result<String> {
        #[cfg(target_os = "android")]
        {
            #[derive(serde::Deserialize)]
            struct Opened {
                opened: String,
            }
            self.handle
                .run_mobile_plugin::<Opened>("allowNotifications", ())
                .map(|o| o.opened)
                .map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        Ok(String::new())
    }

    /// Stop it: the notification goes and the phone may sleep again.
    pub fn stop(&self) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin::<serde_json::Value>("stop", ())
                .map(|_| ())
                .map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        Ok(())
    }
}

/// Reach the plugin from an app handle.
pub trait KeepRunningExt<R: Runtime> {
    fn keep_running(&self) -> &KeepRunning<R>;
}

impl<R: Runtime, T: Manager<R>> KeepRunningExt<R> for T {
    fn keep_running(&self) -> &KeepRunning<R> {
        self.state::<KeepRunning<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("keep-running")
        .setup(|app, _api| {
            #[cfg(target_os = "android")]
            let plugin = KeepRunning {
                handle: _api.register_android_plugin(PLUGIN_IDENTIFIER, "KeepRunningPlugin")?,
            };
            #[cfg(not(target_os = "android"))]
            let plugin = KeepRunning::<R> {
                _runtime: std::marker::PhantomData,
            };

            app.manage(plugin);
            Ok(())
        })
        .build()
}
