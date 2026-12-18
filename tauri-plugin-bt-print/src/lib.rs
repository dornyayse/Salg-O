//! Printing a slip on a thermal printer over Bluetooth.
//!
//! # Why not Android's printing
//!
//! Two reasons, either of which would be enough. The app's page runs in a WebView, where
//! `window.print()` is a stub that returns cleanly and does nothing — no dialogue, no error,
//! no paper, which is the worst way for a finish tent to find out. And Android's print
//! framework always shows a system dialogue asking for printer, copies and paper size, which
//! is right for a document and wrong for a slip that should appear the moment a card is
//! read.
//!
//! A 58mm thermal printer avoids both. It advertises the Serial Port Profile and nothing
//! else, so printing is: open an RFCOMM socket, write ESC/POS bytes, close. No dialogue, no
//! driver, no print framework.
//!
//! # The boundary is bytes
//!
//! This plugin moves them and decides nothing. What a slip says, how it is laid out and
//! which code page its accented letters are encoded into is settled above — in one place, in
//! one language, where it can be tested without a printer in the room. The same split as
//! `tauri-plugin-si-usb`, for the same reason: the half that decides whether a competitor's
//! name is right should not be spread across Kotlin and Rust.
//!
//! # Off Android this does nothing, and still compiles
//!
//! A desktop reaches the same printer as a serial port the operating system has already
//! made, so there is nothing to ask for. The calls report that rather than being absent,
//! which keeps the platform question inside this crate instead of around every call site.

use serde::{Deserialize, Serialize};
use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;

/// Matches the `namespace` in `android/build.gradle.kts`.
#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "hu.dornyayse.btprint";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// This build has no platform to ask — every desktop, where a printer is a serial port.
    #[error("this platform reaches its printers directly; there is nothing to ask for")]
    NotThisPlatform,
    /// The user was asked for Bluetooth and said no. Not a fault: the answer is to ask again.
    #[error("permission to use Bluetooth was refused")]
    Refused,
    /// Bluetooth is switched off, which is a thing somebody can fix in two taps.
    #[error("Bluetooth is switched off")]
    SwitchedOff,
    #[error("{0}")]
    Platform(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A printer this device has been paired with.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Printer {
    /// Bluetooth address, and the handle for [`BtPrint::print`].
    pub address: String,
    /// What it calls itself — "BlueTooth Printer" on the one this was written against.
    pub name: String,
    /// It names itself a SPORTident printer; such printers are listed first.
    #[serde(default)]
    pub sportident: bool,
}

/// A Bluetooth LE device seen by [`BtPrint::scan_ble`] — any device, so a printer that
/// advertises neither a printer service nor a printer's name can still be chosen.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BleDevice {
    /// Its Bluetooth address, the handle for [`BtPrint::print_ble`].
    pub address: String,
    /// What it advertises itself as; empty when it advertises no name.
    pub name: String,
    /// Signal strength in dBm, when known: nearer is larger.
    #[serde(default)]
    pub rssi: Option<i16>,
    /// It advertises a printer service or a printer's name.
    #[serde(default)]
    pub printer: bool,
    /// This app holds a connection to it now — which is why it is not advertising.
    #[serde(default)]
    pub connected: bool,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct BleListing {
    devices: Vec<BleDevice>,
}

#[cfg(target_os = "android")]
#[derive(Serialize)]
struct ScanPayload {
    seconds: u32,
}

#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PrintPayload<'a> {
    address: &'a str,
    /// base64: `run_mobile_plugin` speaks JSON, which has no bytes.
    data: String,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct Listing {
    printers: Vec<Printer>,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
#[allow(dead_code)]
struct Sent {
    #[allow(dead_code)]
    sent: usize,
    /// `ok`, `low`, `out` or `unknown`, as the printer answered after the slip.
    #[serde(default)]
    paper: Option<String>,
}

/// The handle the application keeps.
pub struct BtPrint<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<R: Runtime> BtPrint<R> {
    /// Whether this platform reaches printers through a permission dialogue at all.
    pub const fn asks_the_platform() -> bool {
        cfg!(target_os = "android")
    }

    /// Printers this device has been paired with.
    ///
    /// Paired only, never a scan: pairing belongs in the system settings where the PIN
    /// prompt is, and a scan here would need location permission to do a worse job.
    pub fn printers(&self) -> Result<Vec<Printer>> {
        #[cfg(target_os = "android")]
        {
            let listing: Listing =
                self.handle.run_mobile_plugin("listPrinters", ()).map_err(classify)?;
            Ok(listing.printers)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::NotThisPlatform)
    }

    /// Send bytes to a printer, connecting and disconnecting around the job.
    ///
    /// The bytes are ESC/POS and already encoded: this does not know what a code page is.
    /// Refused when the printer says it has no paper or is offline. Answers the paper's state
    /// after the slip — `ok`, `low` (the near-end sensor), or `unknown` for a printer that does
    /// not answer status requests, which many cheap ones do not.
    pub fn print(&self, address: &str, bytes: &[u8]) -> Result<String> {
        #[cfg(target_os = "android")]
        {
            use base64::Engine as _;
            let payload = PrintPayload {
                address,
                data: base64::engine::general_purpose::STANDARD.encode(bytes),
            };
            self.handle
                .run_mobile_plugin::<Sent>("printBytes", payload)
                .map(|sent| sent.paper.unwrap_or_else(|| "unknown".into()))
                .map_err(classify)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (address, bytes);
            Err(Error::NotThisPlatform)
        }
    }
}

impl<R: Runtime> BtPrint<R> {
    /// Every Bluetooth LE device advertising within `seconds`, printers first.
    pub fn scan_ble(&self, seconds: u32) -> Result<Vec<BleDevice>> {
        #[cfg(target_os = "android")]
        {
            let listing: BleListing =
                self.handle.run_mobile_plugin("scanBle", ScanPayload { seconds }).map_err(classify)?;
            Ok(listing.devices)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = seconds;
            Err(Error::NotThisPlatform)
        }
    }

    /// Send bytes to a BLE printer from [`scan_ble`](Self::scan_ble), keeping the connection
    /// between slips. Answers `unknown`: a BLE printer reports no paper state here.
    pub fn print_ble(&self, address: &str, bytes: &[u8]) -> Result<String> {
        #[cfg(target_os = "android")]
        {
            use base64::Engine as _;
            let payload = PrintPayload {
                address,
                data: base64::engine::general_purpose::STANDARD.encode(bytes),
            };
            self.handle
                .run_mobile_plugin::<Sent>("printBle", payload)
                .map(|sent| sent.paper.unwrap_or_else(|| "unknown".into()))
                .map_err(classify)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (address, bytes);
            Err(Error::NotThisPlatform)
        }
    }
}

/// Turns the Kotlin side's message back into the case it belongs to.
///
/// By text, which is fragile and deliberate: the alternative is an error-code enum
/// crossing the JSON boundary, kept in step by hand in two languages. The three sentences
/// matched here are written once each in `BtPrintPlugin.kt` and nowhere else, and anything
/// unrecognised falls through to [`Error::Platform`] with its words intact rather than
/// being mistaken for one of them.
#[cfg(target_os = "android")]
fn classify(e: tauri::plugin::mobile::PluginInvokeError) -> Error {
    let text = e.to_string();
    if text.contains("permission to use Bluetooth was refused") {
        Error::Refused
    } else if text.contains("Bluetooth is switched off") {
        Error::SwitchedOff
    } else {
        Error::Platform(text)
    }
}

/// Reach the plugin from an app handle.
pub trait BtPrintExt<R: Runtime> {
    fn bt_print(&self) -> &BtPrint<R>;
}

impl<R: Runtime, T: Manager<R>> BtPrintExt<R> for T {
    fn bt_print(&self) -> &BtPrint<R> {
        self.state::<BtPrint<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("bt-print")
        .setup(|app, _api| {
            #[cfg(target_os = "android")]
            let plugin = BtPrint {
                handle: _api.register_android_plugin(PLUGIN_IDENTIFIER, "BtPrintPlugin")?,
            };
            #[cfg(not(target_os = "android"))]
            let plugin = BtPrint::<R> { _runtime: std::marker::PhantomData };

            app.manage(plugin);
            Ok(())
        })
        .build()
}
