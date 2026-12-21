//! Error type for the whole crate.

use std::fmt;

/// Crate-wide result alias.
pub type Result<T> = std::result::Result<T, Error>;

/// Everything that can go wrong talking to a SPORTident device.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Underlying byte-stream I/O failure (serial or USB).
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// A Reader BT over Bluetooth: the sentence is the whole message, for a person to read.
    #[error("{0}")]
    Bluetooth(String),

    /// A failure of the device's own USB link (the HID transport).
    #[error("usb error: {0}")]
    #[cfg(any(feature = "hid", feature = "ble"))]
    Usb(String),

    /// A received frame was malformed (framing/length/control bytes).
    #[error("protocol error: {0}")]
    Protocol(String),

    /// CRC of a received frame did not match.
    #[error("crc mismatch: computed {computed:#06x}, frame carried {expected:#06x}")]
    Crc { computed: u16, expected: u16 },

    /// The device replied with NAK to a command.
    #[error("device replied NAK to command {0:#04x}")]
    Nak(u8),

    /// No response within the configured timeout.
    #[error("timed out waiting for response to command {0:#04x}")]
    Timeout(u8),

    /// The reader's background task is gone (channel closed).
    #[error("reader is not connected")]
    NotConnected,

    /// A card family or device feature we do not yet decode.
    #[error("unsupported: {0}")]
    Unsupported(String),

    /// The card said it held punches and the station would not hand them over.
    ///
    /// Deliberately an error rather than a short readout. A card read as having no
    /// punches is not a gap in a result, it is a *finished* one that says the runner
    /// punched nothing — and the card is still in somebody's hand, so the honest answer
    /// is to say the read failed and let them hold it there again.
    #[error("the card holds {expected} punches and only {got} could be read; read it again")]
    IncompleteRead { expected: usize, got: usize },
}

impl Error {
    pub(crate) fn protocol(msg: impl fmt::Display) -> Self {
        Error::Protocol(msg.to_string())
    }
}
