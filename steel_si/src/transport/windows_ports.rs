//! What is actually plugged into a Windows machine, read out of the registry.
//!
//! Windows has no `/dev` to scan, and the version of this that shipped first answered
//! that by inventing `COM1`..`COM32` and offering all thirty-two — so a machine with one
//! reader in it presented a list of thirty-one doors that open onto nothing, with the real
//! one indistinguishable among them. An operator at a venue cannot pick out of that, and
//! the station screen's whole job is to hand them a short list.
//!
//! Two registry keys answer it properly, and neither needs a driver-enumeration API:
//!
//! * `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM` — the ports that exist *now*. A port appears
//!   here when a driver has created it and disappears when the cable is pulled, which is
//!   exactly the question being asked.
//! * `HKLM\SYSTEM\CurrentControlSet\Enum\{USB,FTDIBUS}` — the USB devices behind them,
//!   with the name Windows shows in Device Manager and, under `Device Parameters`, the
//!   `PortName` tying a device to its port. That is what turns `COM3` into
//!   `SPORTident USB Device (COM3)`.
//!
//! # The device that is there and cannot be used
//!
//! The second key is also read for devices with *no* port, because the state worth naming
//! is a reader plugged in with no driver bound: Windows creates no COM port for it, so
//! every list built from `SERIALCOMM` alone is empty and the honest-looking answer is
//! "nothing is plugged in". It is not nothing — it is a station and one driver install.
//! Saying so is the difference between a five-minute fix and taking the laptop apart
//! looking for a broken cable.

use std::collections::BTreeMap;

use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};

use super::{DeviceCandidate, DeviceKind};

/// Silicon Labs' vendor id and the product id SPORTident ship their USB readers under.
/// Matched as text because that is how the device tree spells it.
const SPORTIDENT_HARDWARE_ID: &str = "VID_10C4&PID_800A";

/// The enumerators worth walking for a USB-serial adapter: SPORTident's CP210x and every
/// other Silicon Labs part land under `USB`, FTDI's driver puts its ports under `FTDIBUS`.
const ENUMERATORS: [&str; 2] = ["USB", "FTDIBUS"];

/// What the registry knows about one USB device that might carry a station.
struct UsbDevice {
    /// `FriendlyName`, else `DeviceDesc` — what Device Manager shows.
    name: String,
    /// The port its driver created, when one is bound.
    port: Option<String>,
    /// Parsed out of the hardware id, when it is spelled the usual way.
    vid_pid: Option<(u16, u16)>,
    /// True when the hardware id is SPORTident's, or the name says so.
    sportident: bool,
    /// False when no driver service is bound: the device is present and unusable.
    has_driver: bool,
}

/// Every serial candidate this machine can honestly offer.
pub fn candidates() -> Vec<DeviceCandidate> {
    let devices = usb_devices();
    let by_port: BTreeMap<&str, &UsbDevice> = devices
        .iter()
        .filter_map(|d| d.port.as_deref().map(|p| (p, d)))
        .collect();

    let mut found: Vec<DeviceCandidate> = present_ports()
        .into_iter()
        .map(|port| {
            let device = by_port.get(port.as_str());
            DeviceCandidate {
                label: match device {
                    Some(d) => d.name.clone(),
                    // A port with no USB device behind it: a built-in serial port, a
                    // Bluetooth serial profile, a virtual pair. Real, and offered under
                    // its own name because it might still be where the cable is.
                    None => port.clone(),
                },
                sportident: device.is_some_and(|d| d.sportident),
                id: port,
                kind: DeviceKind::Serial,
                unavailable: None,
                driver_url: None,
            }
        })
        .collect();

    // Devices that are plugged in and have no port. Only the ones that look like a
    // station: every machine has USB devices with no driver bound and listing them all
    // would rebuild the haystack this module exists to remove.
    found.extend(
        devices
            .iter()
            .filter(|d| d.sportident && d.port.is_none())
            .map(|d| DeviceCandidate {
                id: format!("usb:{SPORTIDENT_HARDWARE_ID}"),
                label: d.name.clone(),
                kind: DeviceKind::Serial,
                sportident: true,
                unavailable: Some(match d.has_driver {
                    // A driver is bound but made no port — it is starting, or it failed.
                    true => "plugged in, but its driver has not created a serial port yet"
                        .to_owned(),
                    false =>
                        "plugged in, but Windows has no driver for it — install the SPORTident USB driver"
                            .to_owned(),
                }),
                driver_url: (!d.has_driver).then(|| super::SPORTIDENT_DRIVER_URL.to_owned()),
            }),
    );

    found.sort_by(|a, b| {
        // A station first, then the other ports in port order — the list an operator
        // reads top-down and stops at the first line.
        b.sportident
            .cmp(&a.sportident)
            .then_with(|| port_order(&a.id).cmp(&port_order(&b.id)))
            .then_with(|| a.id.cmp(&b.id))
    });
    found
}

/// The USB devices that are being driven *as serial ports* on this machine.
///
/// A device with a port has a driver holding it, so nothing else can claim its interfaces
/// — offering it a second time as a raw-USB candidate is offering a door that is already
/// somebody's. It happens with every USB-serial bridge: SPORTident's CP210x appears under
/// its own name in the port list and again in the USB list, one line apart, and only one
/// of them opens. See [`super::candidates`].
pub fn driven_as_serial() -> Vec<(u16, u16)> {
    usb_devices()
        .iter()
        .filter(|d| d.port.is_some())
        .filter_map(|d| d.vid_pid)
        .collect()
}

/// The COM ports that exist at this moment, from `SERIALCOMM`.
///
/// The values are named for the device stack that made them (`\Device\Silabser0`) and
/// hold the port; only the port is of any use here.
fn present_ports() -> Vec<String> {
    let Ok(map) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"HARDWARE\DEVICEMAP\SERIALCOMM", KEY_READ)
    else {
        // No key at all is what a machine with no serial ports of any kind looks like.
        return Vec::new();
    };
    map.enum_values()
        .filter_map(|v| v.ok())
        .map(|(_, value)| value.to_string())
        .filter(|port| port.starts_with("COM"))
        .collect()
}

/// The USB devices under the enumerators that carry serial ports.
fn usb_devices() -> Vec<UsbDevice> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut found = Vec::new();

    for enumerator in ENUMERATORS {
        let path = format!(r"SYSTEM\CurrentControlSet\Enum\{enumerator}");
        let Ok(root) = hklm.open_subkey_with_flags(&path, KEY_READ) else {
            continue;
        };
        // `Enum\USB\VID_10C4&PID_800A\138526` — a key per hardware id, then one per unit
        // plugged in. Both levels are walked; neither is deep.
        for hardware_id in root.enum_keys().filter_map(|k| k.ok()) {
            let Ok(units) = root.open_subkey_with_flags(&hardware_id, KEY_READ) else {
                continue;
            };
            for unit in units.enum_keys().filter_map(|k| k.ok()) {
                let Ok(device) = units.open_subkey_with_flags(&unit, KEY_READ) else {
                    continue;
                };
                let name: String = device
                    .get_value("FriendlyName")
                    .or_else(|_| device.get_value("DeviceDesc"))
                    .map(|raw: String| clean_device_name(&raw))
                    .unwrap_or_else(|_| hardware_id.clone());
                let port = device
                    .open_subkey_with_flags("Device Parameters", KEY_READ)
                    .and_then(|p| p.get_value::<String, _>("PortName"))
                    .ok()
                    .filter(|p| p.starts_with("COM"));
                let service = device.get_value::<String, _>("Service").ok();

                found.push(UsbDevice {
                    sportident: hardware_id.contains(SPORTIDENT_HARDWARE_ID)
                        || name.to_lowercase().contains("sportident"),
                    vid_pid: parse_vid_pid(&hardware_id),
                    name,
                    port,
                    has_driver: service.is_some_and(|s| !s.is_empty()),
                });
            }
        }
    }
    found
}

/// The readable half of a device description.
///
/// `DeviceDesc` is usually an indirect string — `@silabser.inf,%DriverName%;SPORTident USB
/// Device` — where everything before the last `;` is a pointer into the driver package and
/// only the tail is meant for a person. `FriendlyName` is normally plain, and passing it
/// through this costs nothing.
fn clean_device_name(raw: &str) -> String {
    match raw.starts_with('@') {
        true => raw.rsplit(';').next().unwrap_or(raw).trim().to_owned(),
        false => raw.trim().to_owned(),
    }
}

/// The numbers out of a hardware id — `VID_10C4&PID_800A` and whatever follows it.
///
/// Anything else (`FTDIBUS` spells its keys differently, and composite devices carry an
/// interface suffix) yields nothing rather than a guess.
fn parse_vid_pid(hardware_id: &str) -> Option<(u16, u16)> {
    let vid = hardware_id.split("VID_").nth(1)?.get(..4)?;
    let pid = hardware_id.split("PID_").nth(1)?.get(..4)?;
    Some((
        u16::from_str_radix(vid, 16).ok()?,
        u16::from_str_radix(pid, 16).ok()?,
    ))
}

/// `COM3` before `COM10`, which sorting the ids as text gets backwards.
fn port_order(id: &str) -> u32 {
    id.strip_prefix("COM")
        .and_then(|n| n.parse().ok())
        // Anything that is not a port sorts after every port.
        .unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_indirect_description_is_reduced_to_its_readable_tail() {
        assert_eq!(
            clean_device_name("@silabser.inf,%DriverName%;SPORTident USB Device"),
            "SPORTident USB Device"
        );
        // A plain name is left alone, including one with a semicolon nowhere near it.
        assert_eq!(
            clean_device_name("SPORTident USB Device (COM3)"),
            "SPORTident USB Device (COM3)"
        );
    }

    #[test]
    fn ports_sort_by_number_rather_than_by_text() {
        let mut ids = vec!["COM10", "COM3", "COM1", "usb:VID_10C4&PID_800A"];
        ids.sort_by_key(|id| port_order(id));
        assert_eq!(ids, vec!["COM1", "COM3", "COM10", "usb:VID_10C4&PID_800A"]);
    }

    #[test]
    fn a_hardware_id_gives_up_its_numbers_or_nothing() {
        assert_eq!(parse_vid_pid("VID_10C4&PID_800A"), Some((0x10c4, 0x800a)));
        // A composite device carries an interface suffix, and the numbers are still there.
        assert_eq!(
            parse_vid_pid("VID_0B05&PID_19B6&MI_02"),
            Some((0x0b05, 0x19b6))
        );
        // FTDI's own enumerator spells its keys another way entirely; better nothing than
        // a number invented from the wrong half of the string.
        assert_eq!(parse_vid_pid("FTDIBUS\\COMPORT&VID_0403"), None);
        assert_eq!(parse_vid_pid("VID_ZZZZ&PID_800A"), None);
    }

    /// Not an assertion about this machine — it is about the shape of the answer, which
    /// used to be thirty-two fabricated ports whatever was plugged in.
    #[test]
    fn nothing_is_offered_that_is_not_there() {
        for candidate in candidates() {
            assert!(
                candidate.id.starts_with("COM") || candidate.id.starts_with("usb:"),
                "unexpected candidate id {}",
                candidate.id
            );
            assert!(!candidate.label.is_empty());
        }
    }
}
