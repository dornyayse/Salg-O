//! `steel_si` — talk to SPORTident timing stations (BSM/BSF/BS8…) and read SI cards
//! over a serial port or USB HID.
//!
//! It is event-driven (`SiCardInserted`, `TriggerPunchReceived`), in async, Tauri-v2
//! friendly form: a [`SiReader`] owns the transport on a background Tokio task and
//! publishes [`ReaderEvent`]s on a broadcast channel, while commands are issued
//! through async methods. All public data types derive `serde::Serialize` so they
//! can cross the Tauri IPC boundary unchanged.
//!
//! # Layout
//! - [`protocol`] — the wire protocol: control/command bytes, the SI CRC, and
//!   frame encode/decode (basic + extended).
//! - [`card`] — SI card families and decoding of card memory into punches.
//! - [`transport`] — the byte transports ([`serial`](transport::serial) and
//!   [`hid`](transport::hid)) behind one [`Transport`](transport::Transport) enum.
//! - [`reader_bt`] — the SPORTident Reader BT's Bluetooth Low Energy protocol, as bytes:
//!   no client, so it builds to WebAssembly with [`card`].
//! - [`reader`] — the high-level [`SiReader`] + its [`ReaderEvent`] stream.

pub mod card;
pub mod error;
pub mod protocol;
pub mod reader_bt;
#[cfg(feature = "station")]
pub mod reader;
#[cfg(feature = "station")]
pub mod transport;

pub use card::{CardFamily, Punch, PunchKind, SiCard};
pub use error::{Error, Result};
pub use protocol::{Command, ControlByte, Frame, ProductFamily, StationMode};
#[cfg(feature = "station")]
pub use reader::{ReaderEvent, SiReader};
#[cfg(feature = "station")]
pub use transport::{can_host_station, candidates, why_no_station, DeviceCandidate, DeviceKind};
