//! The SPORTident **Reader BT**: its Bluetooth Low Energy protocol, as bytes.
//!
//! Not the SI serial protocol over a radio: its own GATT services, little-endian messages with
//! a 4-byte header, and a wrapper message that carries anything longer than the connection's
//! MTU in segments. This module is that protocol and nothing else — no Bluetooth client, no
//! async runtime — so it builds wherever [`card`](crate::card) does, WebAssembly included, and
//! a page using Web Bluetooth decodes with the same code an app would.
//!
//! - [`gatt`] — the services and characteristics, and which one each request is written to.
//! - [`wire`] — the header, and [`Reassembler`] for segmented notifications.
//! - [`message`] — the messages: [`Request`]s to encode, [`Message`]s decoded from
//!   notifications, and [`Readout::to_card`] onto the [`SiCard`](crate::SiCard) a station read
//!   produces.
//!
//! Written from SPORTident's developer documentation (firmware 2.0.0); **untried on hardware**.

pub mod gatt;
#[cfg(all(feature = "ble", not(target_os = "android")))]
pub mod link;
pub mod message;
#[cfg(feature = "station")]
pub mod session;
pub mod wire;

pub use gatt::Characteristic;
pub use message::{
    CardState, DeviceInfo, Feedback, Message, OperatingMode, Owner, ReaderPunchType, Readout,
    ReadoutPunch, Request, SessionData, SessionEntry, SessionPage, Settings, SiacProduction,
};
pub use wire::{Reassembler, decode, encode};
