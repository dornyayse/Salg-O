//! Async USB-HID transport, pure-Rust via `nusb`.
//!
//! For SPORTident devices that expose a raw USB HID interface. No `libusb`/`hidapi` C dependency, which
//! keeps it bundling cleanly inside a Tauri app. Endpoints default to the usual
//! HID interrupt pair and can be overridden per device.
//!
//! `nusb` exposes its interrupt endpoints as `tokio::io::AsyncRead`/`AsyncWrite`
//! adapters, so this transport mirrors the serial one byte-for-byte.

use nusb::MaybeFuture;
use nusb::io::{EndpointRead, EndpointWrite};
use nusb::transfer::{In, Interrupt, Out};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::error::{Error, Result};

/// Default HID interrupt-IN endpoint address.
const DEFAULT_IN_EP: u8 = 0x81;
/// Default HID interrupt-OUT endpoint address.
const DEFAULT_OUT_EP: u8 = 0x01;
/// Buffered transfer size (one HID report).
const BUF_SIZE: usize = 64;

/// A SPORTident station reachable over USB HID.
pub struct HidTransport {
    reader: EndpointRead<Interrupt>,
    writer: EndpointWrite<Interrupt>,
}

impl HidTransport {
    /// Open the first device matching `vendor_id`/`product_id`, claiming
    /// interface 0 with the default HID interrupt endpoints.
    pub fn open(vendor_id: u16, product_id: u16) -> Result<Self> {
        Self::open_with(vendor_id, product_id, 0, DEFAULT_IN_EP, DEFAULT_OUT_EP)
    }

    /// Open with an explicit interface number and endpoint addresses.
    pub fn open_with(
        vendor_id: u16,
        product_id: u16,
        interface: u8,
        in_ep: u8,
        out_ep: u8,
    ) -> Result<Self> {
        let info = nusb::list_devices()
            .wait()
            .map_err(|e| Error::Usb(e.to_string()))?
            .find(|d| d.vendor_id() == vendor_id && d.product_id() == product_id)
            .ok_or_else(|| Error::Usb(format!("no device {vendor_id:04x}:{product_id:04x}")))?;

        let device = info.open().wait().map_err(|e| Error::Usb(e.to_string()))?;
        let interface = device
            .claim_interface(interface)
            .wait()
            .map_err(|e| Error::Usb(e.to_string()))?;

        let ep_in = interface
            .endpoint::<Interrupt, In>(in_ep)
            .map_err(|e| Error::Usb(e.to_string()))?;
        let ep_out = interface
            .endpoint::<Interrupt, Out>(out_ep)
            .map_err(|e| Error::Usb(e.to_string()))?;

        Ok(Self {
            reader: ep_in.reader(BUF_SIZE),
            writer: ep_out.writer(BUF_SIZE),
        })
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
