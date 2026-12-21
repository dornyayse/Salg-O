//! A slip printer on a cable, driven by the app itself — **Linux and macOS**, where a thermal
//! printer is no queue anybody set up and the system's dialog prints a page, not a slip.
//!
//! A printer of the USB **printer class** takes raw bytes on one bulk endpoint, so this is the
//! whole of it: find the device, claim that interface, write the frontend's ESC/POS
//! (`docs/PRINTING.md`). Windows is not here — its driver owns the device, and the spooler's
//! queue is the way to it (`windows_printers`); Android does the same in Kotlin, where the
//! permission dialogue is (`tauri-plugin-si-usb`).
//!
//! **Untried on a real printer.** Two things a first try may meet: on Linux the device node
//! has to be writable by the user (the `lp` group, or a udev rule), and the kernel's `usblp`
//! driver is detached from the interface for the length of a slip; on macOS the system may
//! hold a printer it has a queue for.

use std::time::Duration;

use nusb::transfer::{Bulk, Direction, Out};
use nusb::descriptors::TransferType;
use tokio::io::AsyncWriteExt;

/// The USB class a printer's interface declares.
const PRINTER_CLASS: u8 = 7;
/// How long a slip may take: a printer out of paper stops taking bytes and says nothing.
const LIMIT: Duration = Duration::from_secs(15);

/// The prefix of such a printer's address: `usb:{vendor}:{product}`, in hexadecimal — the
/// same printer after the cable was pulled, and what Android's plugin names one by too.
pub const PREFIX: &str = "usb:";

fn address_of(vendor: u16, product: u16) -> String {
    format!("{PREFIX}{vendor:04x}:{product:04x}")
}

/// The printers plugged in. Empty where the system will not say what is on the bus.
pub async fn list() -> Vec<tauri_plugin_bt_print::Printer> {
    let Ok(devices) = nusb::list_devices().await else { return Vec::new() };
    devices
        .filter(|device| device.interfaces().any(|face| face.class() == PRINTER_CLASS))
        .map(|device| tauri_plugin_bt_print::Printer {
            address: address_of(device.vendor_id(), device.product_id()),
            name: format!("{} (USB)", device.product_string().or(device.manufacturer_string()).unwrap_or("USB printer")),
            sportident: false,
        })
        .collect()
}

/// Sends a slip. Answers the paper's state, which such a printer does not report: `unknown`.
pub async fn print(address: &str, bytes: &[u8]) -> Result<&'static str, String> {
    match tokio::time::timeout(LIMIT, send(address, bytes)).await {
        Ok(sent) => sent.map(|()| "unknown"),
        Err(_) => Err("the printer stopped taking the slip: is it out of paper?".into()),
    }
}

async fn send(address: &str, bytes: &[u8]) -> Result<(), String> {
    let info = nusb::list_devices()
        .await
        .map_err(|e| format!("could not list USB devices: {e}"))?
        .find(|device| address_of(device.vendor_id(), device.product_id()) == address)
        .ok_or("that printer is not plugged in")?;
    let number = info
        .interfaces()
        .find(|face| face.class() == PRINTER_CLASS)
        .map(|face| face.interface_number())
        .ok_or("that device is not a printer")?;
    let device = info.open().await.map_err(|e| format!("the printer would not open ({e}): on Linux the user needs access to it, the lp group or a udev rule"))?;
    // Taken from the kernel's own printer driver where one holds it (Linux); a plain claim elsewhere.
    let interface = device
        .detach_and_claim_interface(number)
        .await
        .map_err(|e| format!("the printer is in use by something else: {e}"))?;
    let out = interface
        .descriptor()
        .and_then(|descriptor| {
            descriptor
                .endpoints()
                .find(|e| e.transfer_type() == TransferType::Bulk && e.direction() == Direction::Out)
                .map(|e| e.address())
        })
        .ok_or("the printer has nowhere to send a slip to")?;
    let endpoint = interface.endpoint::<Bulk, Out>(out).map_err(|e| format!("the printer's endpoint would not open: {e}"))?;
    let mut writer = endpoint.writer(4096);
    writer.write_all(bytes).await.map_err(|e| format!("the slip did not reach the printer: {e}"))?;
    writer.flush().await.map_err(|e| format!("the slip did not reach the printer: {e}"))?;
    Ok(())
}
