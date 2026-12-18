//! Byte transports to a SPORTident device.
//!
//! Both transports expose the same minimal async `read`/`write_all` surface; the
//! [`Transport`] enum lets the [`reader`](crate::reader) drive either without
//! generics or trait objects.

// The HID transport needs `nusb::list_devices`, which upstream gates to Linux, macOS
// and Windows — Android is excluded, because there a process cannot enumerate USB
// itself: the Java `UsbManager` grants a file descriptor per device. So `hid` is
// additionally gated off on Android, letting steel_app cross-compile for it with the
// crate's default features on. The same predicate guards every HID item below and in
// `reader.rs`; keep them in sync.
#[cfg(all(feature = "hid", not(target_os = "android")))]
pub mod hid;
#[cfg(feature = "serial")]
pub mod serial;
#[cfg(all(feature = "serial", windows))]
mod windows_ports;

// The station's own USB bridge, driven directly. Compiled everywhere `usb` is on, because
// it is a CP210x driver and not an Android one — the platform question is which side the
// file descriptor comes from, and that is answered elsewhere.
#[cfg(feature = "usb")]
pub mod cp210x;
// SPORTident's HID units: a CP2110 bridge, driven over the same `nusb` as the CP210x.
#[cfg(feature = "usb")]
pub mod cp2110;
#[cfg(all(feature = "usb", windows))]
pub mod cp2110_windows;

use crate::error::Result;

/// An open connection to a device, over whichever transport was selected.
pub enum Transport {
    #[cfg(feature = "serial")]
    Serial(serial::SerialTransport),
    #[cfg(all(feature = "hid", not(target_os = "android")))]
    Hid(hid::HidTransport),
    #[cfg(feature = "usb")]
    Cp210x(cp210x::Cp210xTransport),
    #[cfg(feature = "usb")]
    Cp2110(cp2110::Cp2110Transport),
    #[cfg(all(feature = "usb", windows))]
    Cp2110Windows(cp2110_windows::Cp2110WindowsTransport),
}

/// A station from a descriptor the platform opened, by what the device says it is: a CP2110
/// HID unit or a CP210x serial bridge.
#[cfg(all(feature = "usb", any(target_os = "android", target_os = "linux")))]
pub async fn from_fd(fd: std::os::fd::OwnedFd, baud: u32) -> Result<Transport> {
    let device = nusb::Device::from_fd(fd)
        .await
        .map_err(|e| crate::error::Error::Usb(format!("this descriptor is not a usable USB device: {e}")))?;
    let ids = device.device_descriptor();
    if cp2110::is_cp2110(ids.vendor_id(), ids.product_id()) {
        Ok(Transport::Cp2110(cp2110::Cp2110Transport::configure(device, baud).await?))
    } else {
        Ok(Transport::Cp210x(cp210x::Cp210xTransport::configure(device, baud).await?))
    }
}

impl Transport {
    /// Read up to `buf.len()` bytes; returns the count read.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        match self {
            #[cfg(feature = "serial")]
            Transport::Serial(t) => t.read(buf).await,
            #[cfg(all(feature = "hid", not(target_os = "android")))]
            Transport::Hid(t) => t.read(buf).await,
            #[cfg(feature = "usb")]
            Transport::Cp210x(t) => t.read(buf).await,
            #[cfg(feature = "usb")]
            Transport::Cp2110(t) => t.read(buf).await,
            #[cfg(all(feature = "usb", windows))]
            Transport::Cp2110Windows(t) => t.read(buf).await,            // A build with no wired transport (an iPhone's) has no connection to hold.
            #[cfg(not(any(feature = "serial", feature = "usb")))]
            _ => {
                let _ = buf;
                unreachable!("this build has no wired transport")
            }
        }
    }

    /// Write all of `data`, flushing.
    pub async fn write_all(&mut self, data: &[u8]) -> Result<()> {
        match self {
            #[cfg(feature = "serial")]
            Transport::Serial(t) => t.write_all(data).await,
            #[cfg(all(feature = "hid", not(target_os = "android")))]
            Transport::Hid(t) => t.write_all(data).await,
            #[cfg(feature = "usb")]
            Transport::Cp210x(t) => t.write_all(data).await,
            #[cfg(feature = "usb")]
            Transport::Cp2110(t) => t.write_all(data).await,
            #[cfg(all(feature = "usb", windows))]
            Transport::Cp2110Windows(t) => t.write_all(data).await,            // A build with no wired transport (an iPhone's) has no connection to hold.
            #[cfg(not(any(feature = "serial", feature = "usb")))]
            _ => {
                let _ = data;
                unreachable!("this build has no wired transport")
            }
        }
    }
}

/// Devices on this machine that might be a SPORTident station.
///
/// Deliberately a list of *candidates* rather than a list of stations. Telling a station
/// from any other USB-serial adapter means opening the port and asking it, which takes it
/// away from whatever else might have it open — so the discovery step stays cheap and
/// honest, and the answer to "is this one?" is "connect to it and see". An operator at a
/// venue knows which cable they plugged in; the interface's job is to show them a short
/// list rather than a text field to type a device path into.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeviceCandidate {
    /// How to reach it: a serial path (`/dev/ttyUSB0`, `COM3`) or `hid:{vid}:{pid}`.
    pub id: String,
    /// What to show somebody choosing from a list.
    pub label: String,
    pub kind: DeviceKind,
    /// The machine says this one is a SPORTident — its USB hardware id is theirs, or the
    /// operating system names it as such. Everything above about candidates still holds:
    /// this is what the device tree claims, not an answer from the station. It is enough
    /// to put the right line at the top of the list instead of asking somebody to
    /// recognise `COM3` among thirty others.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sportident: bool,
    /// Present when the device is plugged in and *cannot* be opened, saying why. A
    /// reader with no driver bound is invisible to every other way of asking, so the
    /// screen would otherwise show an empty list and imply the cable is out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    /// Where the missing driver is, when the reason is one: the interface links it rather
    /// than leaving somebody to search for it at the venue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_url: Option<String>,
}

/// SPORTident's own download page for the USB driver its stations' CP210x bridge needs on
/// Windows.
pub const SPORTIDENT_DRIVER_URL: &str = "https://www.sportident.com/products/usb-driver";

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Serial,
    Hid,
}

/// Serial ports that could carry a station.
///
/// Enumerated by looking rather than by asking the operating system's device manager:
/// `serialport`'s enumeration links libudev on Linux, which is the dependency this crate
/// exists to avoid — it has to bundle inside a desktop app on three platforms without a
/// build environment on any of them. Unix looks at `/dev`; Windows reads the two registry
/// keys that hold the same answer (see [`windows_ports`]).
/// The registry holds both halves of the answer — which ports exist, and what is behind
/// them — and returns them already in the order to show.
#[cfg(all(feature = "serial", windows))]
pub fn serial_candidates() -> Vec<DeviceCandidate> {
    windows_ports::candidates()
}

#[cfg(all(feature = "serial", not(windows)))]
pub fn serial_candidates() -> Vec<DeviceCandidate> {
    let mut found = Vec::new();

    // The names USB-serial adapters take: FTDI and CP210x land on ttyUSB, CDC-ACM
    // devices on ttyACM, and macOS calls them cu.usbserial-*/cu.usbmodem*.
    let interesting = |name: &str| {
        name.starts_with("ttyUSB")
            || name.starts_with("ttyACM")
            || name.starts_with("cu.usbserial")
            || name.starts_with("cu.usbmodem")
            || name.starts_with("cu.SLAB")
    };
    if let Ok(entries) = std::fs::read_dir("/dev") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if interesting(&name) {
                found.push(DeviceCandidate {
                    id: entry.path().display().to_string(),
                    label: name,
                    kind: DeviceKind::Serial,
                    // A tty is named after the driver that made it, not after the device,
                    // so there is nothing here to recognise a station by.
                    sportident: false,
                    unavailable: None,
                    driver_url: None,
                });
            }
        }
    }

    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

#[cfg(not(feature = "serial"))]
pub fn serial_candidates() -> Vec<DeviceCandidate> {
    Vec::new()
}

/// USB devices that could be a station speaking HID.
#[cfg(all(feature = "hid", not(target_os = "android")))]
pub fn hid_candidates() -> Vec<DeviceCandidate> {
    use nusb::MaybeFuture;

    let Ok(devices) = nusb::list_devices().wait() else {
        return Vec::new();
    };
    devices
        .map(|info| {
            let vid = info.vendor_id();
            let pid = info.product_id();
            let name = info
                .product_string()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("USB device {vid:04x}:{pid:04x}"));
            let maker = info.manufacturer_string().unwrap_or_default();
            let label = match maker.is_empty() {
                true => name,
                false => format!("{maker} {name}"),
            };
            DeviceCandidate {
                id: format!("hid:{vid:04x}:{pid:04x}"),
                // By what the device calls itself, and nothing else: USB does not hand
                // out a vendor id per product, and claiming every Silicon Labs part is a
                // station would put somebody's development board above their reader.
                // SPORTident's own HID units by their ids; a part carrying the chip's
                // default id only if it says so.
                sportident: label.to_lowercase().contains("sportident")
                    || (vid == 0x10c4 && matches!(pid, 0x89c6 | 0x88c9)),
                label,
                kind: DeviceKind::Hid,
                unavailable: None,
                driver_url: None,
            }
        })
        .collect()
}

#[cfg(not(all(feature = "hid", not(target_os = "android"))))]
pub fn hid_candidates() -> Vec<DeviceCandidate> {
    Vec::new()
}

/// Whether a build for this platform can drive a station plugged into the machine at all.
///
/// **False on Android, and not because of an oversight.** Both transports are unavailable
/// there for different reasons, and neither can be turned on with a flag:
///
/// * **USB-HID** is compiled out — see the gate at the top of this module. Enumerating USB
///   is not something an Android process may do; the platform's `UsbManager` hands a file
///   descriptor to an application that has asked the user for permission, one device at a
///   time.
/// * **Serial** is compiled in and finds nothing. It looks for a station by reading `/dev`,
///   and an unprivileged Android app cannot see `/dev/ttyUSB0` even when a reader is
///   plugged into the socket, because no kernel driver has bound it.
///
/// **`usb` is the way in, and it is why this is now true on Android too.** A station's
/// bridge chip is a CP210x, and [`cp210x`] drives it directly from a descriptor rather
/// than through a port — so the missing piece was never the transport but the descriptor,
/// which `tauri-plugin-si-usb` asks the user for. What is still true is everything above
/// about *enumeration*: a phone cannot list its own USB devices, so `candidates()` returns
/// nothing there and the list comes from the platform instead.
///
/// This constant exists so a build with no way to reach a station can say *"this device
/// cannot do that"* rather than showing an empty list that looks like an unplugged cable.
pub const fn can_host_station() -> bool {
    if cfg!(target_os = "android") {
        // Not `serial`: the port it would look for cannot exist here.
        return cfg!(feature = "usb");
    }
    cfg!(feature = "serial") || cfg!(feature = "hid")
}

/// Why not, when [`can_host_station`] is false — for a screen to show rather than an
/// empty list.
pub const fn why_no_station() -> Option<&'static str> {
    if can_host_station() {
        None
    } else {
        Some("This build was made without any way to talk to a station.")
    }
}

// Checked when the crate is *compiled*, which is the only way to check it for a platform
// this machine cannot run. Cross-compiling for Windows or Android is then itself the
// test — a change to the predicate above that took the station away from either, or
// handed one to a build with no transport in it, stops that build rather than shipping.
//
// Guarded on a transport existing, so a deliberate `--no-default-features` build is still
// allowed to have no station at all.
#[cfg(all(not(target_os = "android"), any(feature = "serial", feature = "hid")))]
const _: () = assert!(
    can_host_station(),
    "a desktop build has the cable in it and must be able to open a station",
);
// Android reaches a station only through `usb`; a build without it has no way to use the
// descriptor the platform would hand over, and must say so rather than offering the screen.
#[cfg(all(target_os = "android", feature = "usb"))]
const _: () = assert!(
    can_host_station(),
    "an Android build with `usb` drives the station's bridge itself and can host one",
);
#[cfg(all(target_os = "android", not(feature = "usb")))]
const _: () = assert!(
    !can_host_station(),
    "without `usb` there is no way to reach a station on Android: serial finds no port there",
);

/// Everything on this machine worth offering as a station.
///
/// Anything the machine names as a SPORTident comes first, in the order each half found
/// them. The list is read top-down by somebody who is about to start a race, and the line
/// they want is the one the operating system already knows the name of.
pub fn candidates() -> Vec<DeviceCandidate> {
    let mut all = serial_candidates();
    // Written to only by the Windows filter below, so on every other target the compiler is
    // right that nothing mutates it. Kept rather than restructured because the alternative
    // is rebinding through a `#[cfg]` block, which hides what the filter does behind more
    // ceremony than the filter itself.
    #[allow(unused_mut)]
    let mut usb = hid_candidates();

    // A device already being driven as a serial port is not also a raw-USB candidate:
    // its driver holds the interfaces, so claiming them fails. Without this, one reader
    // appears twice — as its port and again as itself — and only the first line opens.
    #[cfg(all(feature = "serial", windows))]
    {
        let taken = windows_ports::driven_as_serial();
        usb.retain(|candidate| {
            !taken
                .iter()
                .any(|(vid, pid)| candidate.id == format!("hid:{vid:04x}:{pid:04x}"))
        });
    }

    all.extend(usb);
    all.sort_by(|a, b| b.sportident.cmp(&a.sportident));
    all
}
