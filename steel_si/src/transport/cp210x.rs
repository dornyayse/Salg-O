//! A SPORTident station over its own USB bridge, driven directly.
//!
//! # Why a driver and not a serial port
//!
//! On a desktop the operating system already has a driver for the bridge chip inside a
//! SPORTident station, so the station appears as `COM3` or `/dev/ttyUSB0` and
//! [`serial`](super::serial) opens it by name. Android has no such thing. It grants an
//! application a **file descriptor for a USB device** and nothing else — no port, no
//! terminal, no kernel driver in between — so anything that wants to talk to a station on
//! a phone has to speak the bridge's own protocol.
//!
//! That protocol is small, which is the only reason this is a reasonable thing to do. The
//! station's bridge is a Silicon Labs CP210x (`10c4:800a`, "SPORTident USB to UART Bridge
//! Controller"): one vendor-specific interface, one bulk endpoint each way, and four
//! control requests to configure the line. Bytes written to the OUT endpoint come out of
//! the UART and bytes arriving at the UART turn up on the IN endpoint, so above this file
//! the transport is the same byte pipe [`serial`](super::serial) provides and the frame
//! codec above it cannot tell the difference.
//!
//! # Where the descriptor comes from
//!
//! Not from here. Android will not let a process enumerate USB or open a device by itself:
//! permission belongs to the user and is granted through `UsbManager`, in Java, one device
//! at a time. The Kotlin half of `tauri-plugin-si-usb` asks for it, opens the device and
//! passes the descriptor down; this module starts at the point where a descriptor exists.
//!
//! Keeping it that way is deliberate. This file has no Android in it beyond the `cfg` on
//! its `from_fd` constructor — it is a CP210x driver, testable as one, and the platform
//! question is somebody else's. It works unchanged on Linux against a descriptor from any
//! source, which is what makes it possible to develop without a phone.
//!
//! # What this is not
//!
//! It is not a general CP210x driver and should not grow into one. It configures the line
//! the way a SPORTident station wants it and offers no way to say otherwise: no flow
//! control, no parity settings, no modem-line control beyond asserting DTR and RTS once at
//! startup. Every one of those is a knob that would need a caller to know what to set it
//! to, and the answer for this hardware is always the same.

use std::time::Duration;

use nusb::io::{EndpointRead, EndpointWrite};
use nusb::descriptors::TransferType;
use nusb::transfer::{Bulk, ControlOut, ControlType, Direction, In, Out, Recipient};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::error::{Error, Result};

/// Silicon Labs' vendor id.
pub const VENDOR_ID: u16 = 0x10c4;
/// The product id SPORTident ships on its stations. Silicon Labs' generic CP210x is
/// `0xea60`; SPORTident have their own, which is what makes a station recognisable from
/// the descriptor alone — see [`is_a_station`].
pub const PRODUCT_ID: u16 = 0x800a;

/// The bridge presents one vendor-specific interface.
const INTERFACE: u8 = 0;
/// Bulk IN: bytes the station has sent — where a BSM7-USB has it. The BSM8-USB's bridge puts
/// its pair at `0x82`/`0x02`, so the addresses are read off the interface ([`bulk_pair`]) and
/// these are the preference and the fallback, not an assumption.
const IN_ENDPOINT: u8 = 0x81;
/// Bulk OUT: bytes to send it. See [`IN_ENDPOINT`].
const OUT_ENDPOINT: u8 = 0x01;
/// One packet's worth. The endpoints report 64, and a SPORTident frame is well under it.
const BUF_SIZE: usize = 64;

/// A control request that does not answer should not hold the read loop up; the device is
/// on the end of a cable in the same room, not across a network.
const CONTROL_TIMEOUT: Duration = Duration::from_millis(500);

// The four vendor requests this needs, from Silicon Labs' interface specification (AN571)
// and matching Linux's `cp210x` driver. `bmRequestType` is vendor + interface, and `index`
// is the interface number.
/// Turn the UART on or off. Nothing else takes effect until it is on.
const IFC_ENABLE: u8 = 0x00;
/// Line format: data bits, parity, stop bits, in `wValue`.
const SET_LINE_CTL: u8 = 0x03;
/// Modem handshake lines — DTR and RTS, each with its own mask bit.
const SET_MHS: u8 = 0x07;
/// Baud rate, as a little-endian `u32` in the data stage. The older `SET_BAUDDIV` takes a
/// divisor instead and is not used: this one says what it means.
const SET_BAUDRATE: u8 = 0x1e;

/// `wValue` for [`IFC_ENABLE`]: on.
const UART_ENABLE: u16 = 0x0001;
/// `wValue` for [`SET_LINE_CTL`]: eight data bits, no parity, one stop bit. The high byte
/// is the data-bit count; the low nibble pair is parity and stop bits, both zero.
const EIGHT_NONE_ONE: u16 = 0x0800;
/// `wValue` for [`SET_MHS`]: assert DTR and RTS, and set the mask bit for each saying that
/// this request is about that line at all. A station will not talk with them low.
const DTR_AND_RTS: u16 = 0x0303;

/// Whether a device's vendor and product ids are a SPORTident station's.
///
/// The bridge chip is a common one, so the vendor id alone means "some Silicon Labs
/// serial adapter". The pair means SPORTident: they ship their own product id, which is
/// what lets a phone offer *the station* rather than a list of every adapter plugged in.
pub const fn is_a_station(vendor_id: u16, product_id: u16) -> bool {
    vendor_id == VENDOR_ID && product_id == PRODUCT_ID
}

/// A SPORTident station reachable over its USB bridge, with no serial port in between.
pub struct Cp210xTransport {
    reader: EndpointRead<Bulk>,
    writer: EndpointWrite<Bulk>,
}

impl Cp210xTransport {
    /// Adopt an already-open USB device descriptor and configure the line for `baud`.
    ///
    /// The descriptor must be one Android's `UsbDeviceConnection.getFileDescriptor()`
    /// returned — that is, a device the user has granted this application permission to
    /// use. Ownership passes to this transport, which closes it when dropped; the Kotlin
    /// side must therefore **not** close its `UsbDeviceConnection` while this is alive, and
    /// hands over a duplicate rather than its own.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    pub async fn from_fd(fd: std::os::fd::OwnedFd, baud: u32) -> Result<Self> {
        let device = nusb::Device::from_fd(fd)
            .await
            .map_err(|e| Error::Usb(format!("this descriptor is not a usable USB device: {e}")))?;
        Self::configure(device, baud).await
    }

    /// Open by vendor and product id, for a host that can enumerate USB itself.
    ///
    /// Not what Android uses — see [`from_fd`](Self::from_fd) — and not what a desktop uses
    /// either, since there the operating system's own driver has already made the station a
    /// serial port and claiming the interface underneath it would take it away from
    /// whatever else has the port open. It exists so this driver can be exercised on a
    /// development machine against real hardware.
    ///
    /// Compiled out on Android, where `nusb::list_devices` does not exist: enumeration is
    /// the platform's to do, and that asymmetry is the whole reason `from_fd` is the way in
    /// there.
    #[cfg(not(target_os = "android"))]
    pub async fn open(vendor_id: u16, product_id: u16, baud: u32) -> Result<Self> {
        let info = nusb::list_devices()
            .await
            .map_err(|e| Error::Usb(e.to_string()))?
            .find(|d| d.vendor_id() == vendor_id && d.product_id() == product_id)
            .ok_or_else(|| Error::Usb(format!("no device {vendor_id:04x}:{product_id:04x}")))?;
        let device = info.open().await.map_err(|e| Error::Usb(e.to_string()))?;
        Self::configure(device, baud).await
    }

    /// Claim the interface, bring the UART up, and take the two bulk endpoints.
    pub(crate) async fn configure(device: nusb::Device, baud: u32) -> Result<Self> {
        let interface = device
            .claim_interface(INTERFACE)
            .await
            .map_err(|e| Error::Usb(format!("cannot claim the bridge's interface: {e}")))?;

        // Order matters and is the driver's, not ours: nothing else takes effect while the
        // UART is disabled, so enabling it comes first and the line settings follow.
        let control = async |request: u8, value: u16, data: &[u8]| -> Result<()> {
            interface
                .control_out(
                    ControlOut {
                        control_type: ControlType::Vendor,
                        recipient: Recipient::Interface,
                        request,
                        value,
                        index: u16::from(INTERFACE),
                        data,
                    },
                    CONTROL_TIMEOUT,
                )
                .await
                .map_err(|e| Error::Usb(format!("the bridge refused request {request:#04x}: {e}")))
        };

        control(IFC_ENABLE, UART_ENABLE, &[]).await?;
        control(SET_BAUDRATE, 0, &baud.to_le_bytes()).await?;
        control(SET_LINE_CTL, EIGHT_NONE_ONE, &[]).await?;
        control(SET_MHS, DTR_AND_RTS, &[]).await?;

        let (in_address, out_address) = match interface.descriptor() {
            Some(descriptor) => bulk_pair(
                descriptor.endpoints().map(|e| (e.address(), e.transfer_type(), e.direction())),
            )?,
            None => (IN_ENDPOINT, OUT_ENDPOINT),
        };
        let ep_in = interface.endpoint::<Bulk, In>(in_address).map_err(|e| {
            Error::Usb(format!("the bridge has no bulk-in endpoint at {in_address:#04x}: {e}"))
        })?;
        let ep_out = interface.endpoint::<Bulk, Out>(out_address).map_err(|e| {
            Error::Usb(format!("the bridge has no bulk-out endpoint at {out_address:#04x}: {e}"))
        })?;

        Ok(Self { reader: ep_in.reader(BUF_SIZE), writer: ep_out.writer(BUF_SIZE) })
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.reader.read(buf).await?)
    }

    pub async fn write_all(&mut self, data: &[u8]) -> Result<()> {
        self.writer.write_all(data).await?;
        self.writer.flush().await?;
        Ok(())
    }
}

/// The bulk endpoint each way, from what the interface says it has.
///
/// The usual pair when the bridge offers it — which a BSM7-USB does, so it gets exactly the
/// endpoints it always did — and otherwise the first bulk endpoint in each direction, which
/// is where a BSM8-USB keeps them. Refused, naming what was there, if either is missing.
fn bulk_pair(endpoints: impl Iterator<Item = (u8, TransferType, Direction)>) -> Result<(u8, u8)> {
    let bulk: Vec<(u8, Direction)> = endpoints
        .filter(|(_, kind, _)| *kind == TransferType::Bulk)
        .map(|(address, _, direction)| (address, direction))
        .collect();
    let pick = |direction: Direction, preferred: u8| {
        let mut candidates = bulk.iter().filter(|(_, d)| *d == direction).map(|(a, _)| *a);
        let all: Vec<u8> = candidates.clone().collect();
        if all.contains(&preferred) { Some(preferred) } else { candidates.next() }
    };
    match (pick(Direction::In, IN_ENDPOINT), pick(Direction::Out, OUT_ENDPOINT)) {
        (Some(input), Some(output)) => Ok((input, output)),
        _ => Err(Error::Usb(format!(
            "the bridge does not offer a bulk endpoint each way (it has {:02x?})",
            bulk.iter().map(|(a, _)| *a).collect::<Vec<_>>()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN: Direction = Direction::In;
    const OUT: Direction = Direction::Out;

    /// The BSM7-USB: the pair it has always been given.
    #[test]
    fn a_bsm7_keeps_its_endpoints() {
        let bsm7 = [(0x81, TransferType::Bulk, IN), (0x01, TransferType::Bulk, OUT)];
        assert_eq!(bulk_pair(bsm7.into_iter()).unwrap(), (0x81, 0x01));
    }

    /// The BSM8-USB (the mini reader), as a Pixel 9 Pro XL reported it: `0x82` and `0x02`.
    #[test]
    fn a_bsm8_is_found_where_it_is() {
        let bsm8 = [(0x02, TransferType::Bulk, OUT), (0x82, TransferType::Bulk, IN)];
        assert_eq!(bulk_pair(bsm8.into_iter()).unwrap(), (0x82, 0x02));
    }

    /// Something other than bulk is passed over, and the usual pair still wins where present.
    #[test]
    fn the_usual_pair_wins_and_other_kinds_are_ignored() {
        let mixed = [
            (0x83, TransferType::Interrupt, IN),
            (0x82, TransferType::Bulk, IN),
            (0x81, TransferType::Bulk, IN),
            (0x01, TransferType::Bulk, OUT),
        ];
        assert_eq!(bulk_pair(mixed.into_iter()).unwrap(), (0x81, 0x01));
    }

    #[test]
    fn a_bridge_with_no_way_out_is_refused_saying_what_it_has() {
        let only_in = [(0x82, TransferType::Bulk, IN)];
        let error = bulk_pair(only_in.into_iter()).unwrap_err().to_string();
        assert!(error.contains("82"), "{error}");
    }

    /// The ids are the station's, not the bridge chip's generic ones. Silicon Labs'
    /// `ea60` is every other CP210x adapter in the world and must not match, or a phone
    /// would offer somebody's Arduino cable as a timing station.
    #[test]
    fn only_sportidents_own_ids_are_a_station() {
        assert!(is_a_station(0x10c4, 0x800a));
        assert!(!is_a_station(0x10c4, 0xea60), "the generic CP210x is not a station");
        assert!(!is_a_station(0x0403, 0x6001), "an FTDI adapter is not a station");
        assert!(!is_a_station(0x800a, 0x10c4), "the ids are not interchangeable");
    }

    /// The control words are the ones a station wants, spelled out here so a change to
    /// either constant has to be a deliberate answer to "what did you mean it to say".
    /// They are the hard part to debug in the field: a wrong line format does not fail,
    /// it delivers plausible rubbish.
    #[test]
    fn the_line_is_configured_the_way_a_station_expects() {
        // 8 data bits in the high byte, no parity and one stop bit in the low.
        assert_eq!(EIGHT_NONE_ONE >> 8, 8, "eight data bits");
        assert_eq!(EIGHT_NONE_ONE & 0x00f0, 0, "no parity");
        assert_eq!(EIGHT_NONE_ONE & 0x000f, 0, "one stop bit");
        // Each modem line has a value bit and a mask bit saying the request is about it.
        assert_eq!(DTR_AND_RTS & 0x00ff, 0x03, "DTR and RTS asserted");
        assert_eq!(DTR_AND_RTS >> 8, 0x03, "and both said to be meant");
    }

    /// The baud rate goes out as a little-endian `u32` in the data stage. Worth pinning:
    /// the older request took a divisor in `wValue`, and confusing the two sends a station
    /// a number that looks like a rate and is not.
    #[test]
    fn the_baud_rate_is_sent_as_four_little_endian_bytes() {
        assert_eq!(crate::protocol::Baud::High.rate().to_le_bytes(), [0x00, 0x96, 0x00, 0x00]);
        assert_eq!(crate::protocol::Baud::Low.rate().to_le_bytes(), [0xc0, 0x12, 0x00, 0x00]);
    }
}
