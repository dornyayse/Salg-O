//! Async serial transport over `tokio-serial`.
//!
//! Covers SPORTident master stations that enumerate as a virtual COM / USB-serial
//! port (the common BSM/BSF-USB case). Ports are opened by path; enumeration is
//! intentionally not behind `libudev` (see the crate manifest).

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_serial::{SerialPortBuilderExt, SerialStream};

use crate::error::Result;

/// A SPORTident station reachable over a serial port.
pub struct SerialTransport {
    inner: SerialStream,
}

impl SerialTransport {
    /// Open `path` (e.g. `/dev/ttyUSB0`, `COM3`) at `baud`.
    ///
    /// Stations boot at 38400 (extended protocol); pass
    /// [`Baud::High`](crate::protocol::Baud::High)`.rate()` unless you know the
    /// device is at the legacy 4800.
    pub fn open(path: &str, baud: u32) -> Result<Self> {
        let inner = tokio_serial::new(path, baud)
            .open_native_async()
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(Self { inner })
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.inner.read(buf).await?)
    }

    pub async fn write_all(&mut self, data: &[u8]) -> Result<()> {
        self.inner.write_all(data).await?;
        self.inner.flush().await?;
        Ok(())
    }
}
