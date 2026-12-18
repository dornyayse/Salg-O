//! A SPORTident Reader BT over Bluetooth Low Energy, on Android.
//!
//! The radio only: find readers, connect, write a request, collect what was notified. What the
//! bytes mean is `steel_si::reader_bt::session`'s, driven by `steel_event`'s station host through
//! the application (`steel_app/src/platform_ble.rs`). Called from Rust alone — no commands are
//! exposed to the webview (see `build.rs`).
//!
//! Off Android every call answers [`Error::NotThisPlatform`]: the desktop reaches a reader
//! through `btleplug` instead.

use serde::{Deserialize, Serialize};
use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;

#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "hu.dornyayse.blereader";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this platform reaches a Reader BT another way")]
    NotThisPlatform,
    #[error("{0}")]
    Platform(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A Reader BT seen while scanning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoundReader {
    pub address: String,
    pub name: String,
}

/// What [`BleReader::poll`] collected: the notifications since the last call, by
/// characteristic UUID, and whether the reader is still connected.
#[derive(Debug, Clone, Default)]
pub struct Polled {
    pub connected: bool,
    pub notifications: Vec<(String, Vec<u8>)>,
}

#[cfg(target_os = "android")]
mod wire {
    use serde::{Deserialize, Serialize};

    #[derive(Serialize)]
    pub struct Scan {
        pub seconds: u32,
    }
    #[derive(Serialize)]
    pub struct Device<'a> {
        pub address: &'a str,
    }
    #[derive(Serialize)]
    pub struct Write<'a> {
        pub address: &'a str,
        pub characteristic: &'a str,
        pub data: String,
    }
    #[derive(Deserialize)]
    pub struct Found {
        pub readers: Vec<super::FoundReader>,
    }
    #[derive(Deserialize)]
    pub struct Note {
        pub characteristic: String,
        pub data: String,
    }
    #[derive(Deserialize)]
    pub struct Polled {
        pub connected: bool,
        pub notifications: Vec<Note>,
    }
    #[derive(Deserialize)]
    pub struct Empty {}
}

pub struct BleReader<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
}

#[cfg(target_os = "android")]
fn platform(e: tauri::plugin::mobile::PluginInvokeError) -> Error {
    Error::Platform(e.to_string())
}

impl<R: Runtime> BleReader<R> {
    /// Whether this platform reaches a Reader BT through this plugin.
    pub const fn asks_the_platform() -> bool {
        cfg!(target_os = "android")
    }

    /// Readers advertising within `seconds`.
    pub fn scan(&self, seconds: u32) -> Result<Vec<FoundReader>> {
        #[cfg(target_os = "android")]
        {
            let found: wire::Found = self.handle.run_mobile_plugin("scan", wire::Scan { seconds }).map_err(platform)?;
            Ok(found.readers)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = seconds;
            Err(Error::NotThisPlatform)
        }
    }

    pub fn connect(&self, address: &str) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            self.handle.run_mobile_plugin::<wire::Empty>("connect", wire::Device { address }).map_err(platform)?;
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = address;
            Err(Error::NotThisPlatform)
        }
    }

    /// Writes `data` to the characteristic `characteristic` (a UUID), with response.
    pub fn write(&self, address: &str, characteristic: &str, data: &[u8]) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            use base64::Engine as _;
            let data = base64::engine::general_purpose::STANDARD.encode(data);
            self.handle
                .run_mobile_plugin::<wire::Empty>("write", wire::Write { address, characteristic, data })
                .map_err(platform)?;
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (address, characteristic, data);
            Err(Error::NotThisPlatform)
        }
    }

    pub fn poll(&self, address: &str) -> Result<Polled> {
        #[cfg(target_os = "android")]
        {
            use base64::Engine as _;
            let polled: wire::Polled = self.handle.run_mobile_plugin("poll", wire::Device { address }).map_err(platform)?;
            Ok(Polled {
                connected: polled.connected,
                notifications: polled
                    .notifications
                    .into_iter()
                    .filter_map(|n| {
                        base64::engine::general_purpose::STANDARD.decode(n.data).ok().map(|d| (n.characteristic, d))
                    })
                    .collect(),
            })
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = address;
            Err(Error::NotThisPlatform)
        }
    }

    pub fn disconnect(&self, address: &str) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            self.handle.run_mobile_plugin::<wire::Empty>("disconnect", wire::Device { address }).map_err(platform)?;
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = address;
            Err(Error::NotThisPlatform)
        }
    }
}

pub trait BleReaderExt<R: Runtime> {
    fn ble_reader(&self) -> &BleReader<R>;
}

impl<R: Runtime, T: Manager<R>> BleReaderExt<R> for T {
    fn ble_reader(&self) -> &BleReader<R> {
        self.state::<BleReader<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("ble-reader")
        .setup(|app, _api| {
            #[cfg(target_os = "android")]
            let plugin = BleReader { handle: _api.register_android_plugin(PLUGIN_IDENTIFIER, "BleReaderPlugin")? };
            #[cfg(not(target_os = "android"))]
            let plugin = BleReader::<R> { _runtime: std::marker::PhantomData };
            app.manage(plugin);
            Ok(())
        })
        .build()
}
