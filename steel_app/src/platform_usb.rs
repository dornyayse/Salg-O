//! Joining the platform's USB permission to the station host that wants a station.
//!
//! Two halves that must not know about each other meet here. `steel_event` is a library
//! about races and is built by the headless `steel_venue` binary too, so it cannot depend
//! on Tauri; `tauri-plugin-si-usb` is a Tauri plugin and knows nothing about stations. This
//! file is the twenty lines that make one the other's answer, and it is in the application
//! because the application is the only thing that has both.
//!
//! Registered on every target. Off Android the plugin reports that there is nothing to ask
//! and this is never installed, so a desktop keeps opening its station through the serial
//! port the operating system already made — see [`install`].

use std::sync::Arc;

use steel_event::station::{PLATFORM_USB_PREFIX, PlatformUsb};
use steel_event::steel_si::{DeviceCandidate, DeviceKind};
use tauri::{AppHandle, Runtime};
use tauri_plugin_si_usb::{SiUsb, SiUsbExt};

/// Through `steel_event`, which re-exports it: this crate has one dependency on the race
/// side and adding a second for an error type would be two versions to keep in step.
use steel_event::anyhow;

/// The station host's platform hook, answered by the Tauri plugin.
struct AndroidUsb<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> AndroidUsb<R> {
    fn plugin(&self) -> &SiUsb<R> {
        self.app.si_usb()
    }
}

impl<R: Runtime> PlatformUsb for AndroidUsb<R> {
    fn stations(&self) -> anyhow::Result<Vec<DeviceCandidate>> {
        let found = self.plugin().stations().map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(found
            .into_iter()
            .map(|station| {
                // The label is what somebody reads when choosing, and on a phone there is
                // normally exactly one line in the list. The serial number goes on it
                // because it is the only thing that distinguishes two identical stations,
                // and it is what is printed on the case.
                let name =
                    station.product_name.unwrap_or_else(|| "SPORTident station".to_owned());
                let label = match station.serial_number.as_deref() {
                    Some(serial) if !serial.is_empty() => format!("{name} ({serial})"),
                    _ => name,
                };
                DeviceCandidate {
                    id: format!("{PLATFORM_USB_PREFIX}{}", station.name),
                    label,
                    kind: DeviceKind::Hid,
                    // The platform filtered by SPORTident's own vendor and product id, so
                    // anything in this list is one. That is a stronger claim than the
                    // desktop can make from a port name, and it is why the phone's list is
                    // short instead of being every adapter plugged in.
                    sportident: true,
                    // Not knowing yet whether the user will allow it is not the same as the
                    // device being unusable: opening it is what raises the dialogue, so
                    // saying "unavailable" here would refuse on the user's behalf before
                    // they had been asked.
                    unavailable: None,
                    driver_url: None,
                }
            })
            .collect())
    }

    #[cfg(any(target_os = "android", target_os = "linux"))]
    fn open(&self, id: &str) -> anyhow::Result<std::os::fd::OwnedFd> {
        self.plugin().open(id).map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn release(&self, id: &str) {
        if let Err(e) = self.plugin().release(id) {
            // Worth a line and not worth failing a disconnect over: the station is already
            // out of this process's hands, and the cost of a leaked claim is the next
            // connection finding it busy.
            tracing::warn!("could not release the station on the platform's side: {e}");
        }
    }
}

/// Tell `steel_event` how to reach a USB device, on a platform where it cannot.
///
/// Does nothing where the platform opens its own devices, which is every desktop — asking
/// there would be asking for permission to use a serial port that is already open.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    if !SiUsb::<R>::asks_the_platform() {
        return;
    }
    steel_event::station::use_platform_usb(Arc::new(AndroidUsb { app: app.clone() }));
    tracing::info!("stations on this platform are opened through the system's USB permission");
}
