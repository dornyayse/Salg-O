//! Getting at a SPORTident station plugged into a phone.
//!
//! # The one thing Android will not let a program do for itself
//!
//! Everything else about driving a station is `steel_si`'s, on every platform. What is
//! different here is not the hardware, the protocol or the transport: it is that **an
//! Android application may not enumerate USB or open a device**. Both belong to the user,
//! through `UsbManager`, and are granted one device at a time by a dialogue the system
//! draws. There is no permission to declare in a manifest that avoids it and no way to ask
//! from native code, because the answer arrives as a broadcast that only a Java receiver
//! can catch.
//!
//! So this plugin is exactly that boundary and nothing more. Kotlin lists what is plugged
//! in, asks the user, opens the device, and passes down a **file descriptor**. From there
//! `steel_si::transport::cp210x` drives the station's bridge chip directly, the same code
//! that would run against a descriptor from any other source.
//!
//! Keeping the boundary this narrow is the point. The alternative — a Kotlin serial library
//! doing reads and writes, with the protocol above it talking through JNI — would put half
//! a timing system in a language the rest of it is not written in, and the half that
//! decides whether a competitor's punches were read correctly.
//!
//! # On every other platform this does nothing
//!
//! Deliberately, and it still compiles and registers. A desktop reaches its station through
//! a serial port the operating system has already made, so there is nothing to ask for; the
//! calls below report that there is no platform to ask rather than being absent, which
//! keeps the `#[cfg]` in one file instead of around every call site in the application.

use serde::{Deserialize, Serialize};
use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;

/// Matches the `identifier` in `android/build.gradle.kts`' namespace.
#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "hu.dornyayse.siusb";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// This build has no platform to ask. Every desktop, where a station is a serial port.
    #[error("this platform opens its own devices; there is nothing to ask for")]
    NotThisPlatform,
    /// The user was asked and said no, or dismissed the dialogue.
    ///
    /// Kept apart from every other failure because it is the one that is not a fault: the
    /// answer is to ask again, and the screen should say so rather than showing an error.
    #[error("permission to use the device was refused")]
    Refused,
    #[error("{0}")]
    Platform(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A USB device the phone can see, as the platform describes it.
///
/// `camelCase` on the wire because the other side of it is Kotlin, where that is the
/// convention and where `JSObject` keys are written by hand. A mismatch here does not fail
/// to compile on either side — it deserializes into a missing field at runtime, on a phone.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbStation {
    /// The platform's own name for the device (`/dev/bus/usb/001/003`).
    ///
    /// Opaque, and the only safe way to name one: vendor and product ids are shared by
    /// every station of the same model, so two plugged into one hub would be one entry and
    /// the wrong one would open.
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// What the device calls itself — "SPORTident USB to UART Bridge Controller".
    #[serde(default)]
    pub product_name: Option<String>,
    /// The station's own serial number, when it reports one. Shown so somebody with two
    /// can tell which is which.
    #[serde(default)]
    pub serial_number: Option<String>,
    /// Whether the user has already allowed this application to use it. False means
    /// opening it will draw a dialogue; it does not mean it will fail.
    #[serde(default)]
    pub permitted: bool,
}

#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ByName<'a> {
    name: &'a str,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct Descriptor {
    /// The open file descriptor, in this process. Ownership passes to the caller.
    fd: i32,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct Listing {
    stations: Vec<UsbStation>,
}

/// A slip printer on the phone's cable, as the platform lists it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbPrinter {
    /// `usb:{vendor}:{product}` — the handle for [`SiUsb::print`], the same after a replug.
    pub address: String,
    /// What the device calls itself.
    pub name: String,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct PrinterListing {
    printers: Vec<UsbPrinter>,
}

#[cfg(target_os = "android")]
#[derive(Serialize)]
struct PrintPayload<'a> {
    address: &'a str,
    data: String,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct Sent {
    #[serde(default)]
    paper: Option<String>,
}

/// The prefix of a USB printer's address.
pub const USB_PRINTER_PREFIX: &str = "usb:";

/// The handle the application keeps, and asks for a station through.
pub struct SiUsb<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    // `fn() -> R` rather than `R`: a marker for an unused parameter should not also decide
    // whether this can cross a thread, and Tauri's managed state requires `Send + Sync`.
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<R: Runtime> SiUsb<R> {
    /// Whether this platform hands out descriptors at all.
    ///
    /// The honest form of the question every caller has: not "is this Android" but "is
    /// there something to ask".
    pub const fn asks_the_platform() -> bool {
        cfg!(target_os = "android")
    }

    /// What is plugged in, whether or not this application may use it yet.
    ///
    /// Devices that are not stations are left out here rather than by the caller — the
    /// filter is the vendor and product id pair, which the Kotlin side applies — because a
    /// list including the user's keyboard would be a list somebody has to read.
    pub fn stations(&self) -> Result<Vec<UsbStation>> {
        #[cfg(target_os = "android")]
        {
            let listing: Listing = self
                .handle
                .run_mobile_plugin("listStations", ())
                .map_err(|e| Error::Platform(e.to_string()))?;
            Ok(listing.stations)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::NotThisPlatform)
    }

    /// Ask the user for a device if necessary, open it, and take the descriptor.
    ///
    /// **Blocks until the dialogue is answered**, which may be a long time — it is a person
    /// reading a question. The caller is the station host's connect path, which is already
    /// an operation somebody has just asked for and is waiting on.
    ///
    /// The descriptor is this process's and is owned by the caller from here: dropping it
    /// closes it. The Kotlin side keeps its own `UsbDeviceConnection` open behind this and
    /// hands over a duplicate, so releasing this one does not release the device — see
    /// [`release`](Self::release).
    ///
    /// Absent on Windows, which has no such thing as a file descriptor to return. That is
    /// the one place the platform shows through this type, and it shows through as a
    /// missing method rather than as one that cannot succeed.
    #[cfg(unix)]
    pub fn open(&self, name: &str) -> Result<std::os::fd::OwnedFd> {
        #[cfg(target_os = "android")]
        {
            use std::os::fd::FromRawFd;

            let descriptor: Descriptor = self
                .handle
                .run_mobile_plugin("openStation", ByName { name })
                .map_err(|e| match e.to_string().contains("permission was refused") {
                    true => Error::Refused,
                    false => Error::Platform(e.to_string()),
                })?;
            if descriptor.fd < 0 {
                return Err(Error::Platform(format!(
                    "the platform returned {} instead of a descriptor",
                    descriptor.fd
                )));
            }
            // SAFETY: the descriptor was opened by this process (the Kotlin half runs in
            // it) and duplicated for this caller, so nothing else holds or will close it.
            Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(descriptor.fd) })
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = name;
            Err(Error::NotThisPlatform)
        }
    }

    /// Let go of the device, closing the connection the platform is holding behind it.
    ///
    /// Separate from dropping the descriptor because they are two different things: the
    /// descriptor is this process's handle, and the `UsbDeviceConnection` is the platform's
    /// claim on the device. Leaving the second behind means the next application to want
    /// the station — or this one after a reconnect — finds it busy.
    /// Slip printers plugged into the phone: devices of the USB printer class. None anywhere
    /// else, where a printer on a cable is the system's to offer.
    pub fn printers(&self) -> Result<Vec<UsbPrinter>> {
        #[cfg(target_os = "android")]
        {
            let listing: PrinterListing =
                self.handle.run_mobile_plugin("listPrinters", ()).map_err(|e| Error::Platform(e.to_string()))?;
            Ok(listing.printers)
        }
        #[cfg(not(target_os = "android"))]
        Ok(Vec::new())
    }

    /// Sends ESC/POS bytes to one of them, asking the user for the device the first time.
    /// Answers the paper's state, which such a printer does not report: `unknown`.
    pub fn print(&self, address: &str, bytes: &[u8]) -> Result<String> {
        #[cfg(target_os = "android")]
        {
            use base64::Engine as _;
            let payload = PrintPayload { address, data: base64::engine::general_purpose::STANDARD.encode(bytes) };
            self.handle
                .run_mobile_plugin::<Sent>("printUsb", payload)
                .map(|sent| sent.paper.unwrap_or_else(|| "unknown".into()))
                .map_err(|e| match e.to_string().contains("permission was refused") {
                    true => Error::Refused,
                    false => Error::Platform(e.to_string()),
                })
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (address, bytes);
            Err(Error::NotThisPlatform)
        }
    }

    pub fn release(&self, name: &str) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin::<()>("closeStation", ByName { name })
                .map_err(|e| Error::Platform(e.to_string()))
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = name;
            Ok(())
        }
    }
}

/// Reach the plugin from an app handle.
pub trait SiUsbExt<R: Runtime> {
    fn si_usb(&self) -> &SiUsb<R>;
}

impl<R: Runtime, T: Manager<R>> SiUsbExt<R> for T {
    fn si_usb(&self) -> &SiUsb<R> {
        self.state::<SiUsb<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("si-usb")
        .setup(|app, _api| {
            #[cfg(target_os = "android")]
            let plugin = SiUsb {
                handle: _api.register_android_plugin(PLUGIN_IDENTIFIER, "SiUsbPlugin")?,
            };
            #[cfg(not(target_os = "android"))]
            let plugin = SiUsb::<R> { _runtime: std::marker::PhantomData };

            app.manage(plugin);
            Ok(())
        })
        .build()
}
