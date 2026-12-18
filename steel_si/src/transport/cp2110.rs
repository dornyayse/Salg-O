//! A SPORTident unit whose USB side is a Silicon Labs **CP2110** — a HID-to-UART bridge — driven
//! directly.
//!
//! Some SPORTident units present themselves as HID devices rather than serial ports
//! (`10c4:89c6`, `10c4:88c9`, and `10c4:ea80`, the chip's own id), so they get no `COM` port and
//! no `/dev/ttyUSB`. Behind the HID face they are a UART like any other station: the same
//! frames, at the same baud rates. What differs is only the packaging, which this module does:
//!
//! - **Data** travels in interrupt reports whose report id **is the number of bytes** that
//!   follow (1–63), both ways.
//! - **The UART** is switched on and configured with HID **feature reports**: `0x41` enables it,
//!   `0x50` sets baud rate (big-endian), parity, flow control, data and stop bits, `0x43` empties
//!   its FIFOs.
//!
//! Each report is one transfer, so reads use `nusb`'s queued transfers rather than a byte
//! stream: a stream would join two reports and take the second one's length byte for data.
//!
//! Where it works: Linux (the kernel's HID driver is detached and the interface claimed — the
//! desktop app needs permission for the device, as for any USB device it opens itself) and
//! Android (a descriptor from `UsbManager`, as for the CP210x). On Windows the HID class driver
//! owns the device and `nusb`, which speaks WinUSB, cannot open it: [`cp2110_windows`]
//! (super::cp2110_windows) does the same through `hid.dll`.

use std::collections::VecDeque;
use std::time::Duration;

use nusb::transfer::{Buffer, ControlOut, ControlType, In, Interrupt, Out, Recipient};

use crate::error::{Error, Result};

/// SPORTident's CP2110 units, and the chip's default id, which a unit may still carry.
pub const PRODUCT_IDS: [u16; 3] = [0x89c6, 0x88c9, 0xea80];
pub const VENDOR_ID: u16 = 0x10c4;

const INTERFACE: u8 = 0;
const SET_REPORT: u8 = 0x09;
const FEATURE: u16 = 0x0300;
const UART_ENABLE: u8 = 0x41;
const UART_CONFIG: u8 = 0x50;
const PURGE_FIFOS: u8 = 0x43;
/// A data report carries at most this many bytes after its length.
const MAX_DATA: usize = 63;
const CONTROL_TIMEOUT: Duration = Duration::from_secs(2);

pub fn is_cp2110(vendor_id: u16, product_id: u16) -> bool {
    vendor_id == VENDOR_ID && PRODUCT_IDS.contains(&product_id)
}

/// The UART configuration report: baud rate big-endian, no parity, no flow control, eight data
/// bits, one stop bit.
pub fn config_report(baud: u32) -> [u8; 9] {
    let b = baud.to_be_bytes();
    [UART_CONFIG, b[0], b[1], b[2], b[3], 0x00, 0x00, 0x03, 0x00]
}

/// `data` as the interrupt reports that carry it, each led by its own length.
pub fn data_reports(data: &[u8]) -> Vec<Vec<u8>> {
    data.chunks(MAX_DATA)
        .map(|chunk| {
            let mut report = Vec::with_capacity(chunk.len() + 1);
            report.push(chunk.len() as u8);
            report.extend_from_slice(chunk);
            report
        })
        .collect()
}

/// The data an incoming report carries: its length byte says how much follows. Anything else —
/// a report id above 63 — carries none.
pub fn report_data(report: &[u8]) -> &[u8] {
    match report.split_first() {
        Some((&len, rest)) if (1..=MAX_DATA as u8).contains(&len) => &rest[..(len as usize).min(rest.len())],
        _ => &[],
    }
}

pub struct Cp2110Transport {
    ep_in: nusb::Endpoint<Interrupt, In>,
    ep_out: nusb::Endpoint<Interrupt, Out>,
    /// Bytes from a report that did not fit the caller's buffer.
    held: VecDeque<u8>,
}

impl Cp2110Transport {
    /// Adopt a descriptor the platform opened (Android's `UsbManager`), as for the CP210x.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    pub async fn from_fd(fd: std::os::fd::OwnedFd, baud: u32) -> Result<Self> {
        let device = nusb::Device::from_fd(fd)
            .await
            .map_err(|e| Error::Usb(format!("this descriptor is not a usable USB device: {e}")))?;
        Self::configure(device, baud).await
    }

    /// Open by vendor and product id, on a host that can enumerate USB itself.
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

    pub(crate) async fn configure(device: nusb::Device, baud: u32) -> Result<Self> {
        // The kernel's HID driver has the interface; on Linux (and Android) it is let go.
        let interface = device
            .detach_and_claim_interface(INTERFACE)
            .await
            .map_err(|e| Error::Usb(format!("cannot claim the unit's HID interface: {e}")))?;

        let feature = async |report: &[u8]| -> Result<()> {
            interface
                .control_out(
                    ControlOut {
                        control_type: ControlType::Class,
                        recipient: Recipient::Interface,
                        request: SET_REPORT,
                        value: FEATURE | report[0] as u16,
                        index: u16::from(INTERFACE),
                        data: report,
                    },
                    CONTROL_TIMEOUT,
                )
                .await
                .map_err(|e| Error::Usb(format!("the unit refused feature report {:#04x}: {e}", report[0])))
        };
        feature(&[UART_ENABLE, 0x01]).await?;
        feature(&config_report(baud)).await?;
        feature(&[PURGE_FIFOS, 0x03]).await?;

        let (mut in_address, mut out_address) = (0x81, 0x01);
        if let Some(descriptor) = interface.descriptor() {
            for endpoint in descriptor.endpoints() {
                if endpoint.transfer_type() == nusb::descriptors::TransferType::Interrupt {
                    match endpoint.direction() {
                        nusb::transfer::Direction::In => in_address = endpoint.address(),
                        nusb::transfer::Direction::Out => out_address = endpoint.address(),
                    }
                }
            }
        }
        let ep_in = interface
            .endpoint::<Interrupt, In>(in_address)
            .map_err(|e| Error::Usb(format!("the unit has no interrupt-in endpoint at {in_address:#04x}: {e}")))?;
        let ep_out = interface
            .endpoint::<Interrupt, Out>(out_address)
            .map_err(|e| Error::Usb(format!("the unit has no interrupt-out endpoint at {out_address:#04x}: {e}")))?;
        Ok(Self { ep_in, ep_out, held: VecDeque::new() })
    }

    /// Up to `buf.len()` bytes. Cancel-safe, which the reader's `select!` needs: a report asked
    /// for and not yet arrived stays asked for, and the next call waits for the same one.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        while self.held.is_empty() {
            if self.ep_in.pending() == 0 {
                let size = self.ep_in.max_packet_size();
                self.ep_in.submit(Buffer::new(size));
            }
            let done = self.ep_in.next_complete().await;
            let report = done.into_result().map_err(|e| Error::Usb(format!("reading from the unit: {e}")))?;
            self.held.extend(report_data(&report));
        }
        let n = buf.len().min(self.held.len());
        for (slot, byte) in buf.iter_mut().zip(self.held.drain(..n)) {
            *slot = byte;
        }
        Ok(n)
    }

    pub async fn write_all(&mut self, data: &[u8]) -> Result<()> {
        for report in data_reports(data) {
            let mut buffer = Buffer::new(report.len());
            buffer.extend_from_slice(&report);
            self.ep_out.submit(buffer);
            self.ep_out
                .next_complete()
                .await
                .into_result()
                .map_err(|e| Error::Usb(format!("writing to the unit: {e}")))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sportidents_hid_units_are_recognised_and_its_serial_ones_are_not() {
        assert!(is_cp2110(0x10c4, 0x89c6));
        assert!(is_cp2110(0x10c4, 0x88c9));
        assert!(is_cp2110(0x10c4, 0xea80));
        assert!(!is_cp2110(0x10c4, 0x800a));
        assert!(!is_cp2110(0x1234, 0x89c6));
    }

    #[test]
    fn the_uart_is_configured_at_38400_eight_none_one() {
        assert_eq!(config_report(38_400), [0x50, 0x00, 0x00, 0x96, 0x00, 0x00, 0x00, 0x03, 0x00]);
    }

    #[test]
    fn data_goes_out_in_reports_led_by_their_length() {
        let long: Vec<u8> = (0..70).collect();
        let reports = data_reports(&long);
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0][0], 63);
        assert_eq!(reports[0].len(), 64);
        assert_eq!(reports[1], [vec![7u8], (63..70).collect::<Vec<u8>>()].concat());
    }

    #[test]
    fn a_report_carries_as_many_bytes_as_its_id_says() {
        let mut report = vec![0u8; 64];
        report[0] = 3;
        report[1..4].copy_from_slice(&[0x02, 0xF0, 0x01]);
        assert_eq!(report_data(&report), &[0x02, 0xF0, 0x01]);
        assert_eq!(report_data(&[0x41, 1]), &[] as &[u8]);
        assert_eq!(report_data(&[]), &[] as &[u8]);
    }
}
