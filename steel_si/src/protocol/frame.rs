//! Extended-protocol frame encode/decode.
//!
//! Extended frame on the wire:
//! ```text
//! STX | CMD | LEN | DATA[LEN] | CRC_hi | CRC_lo | ETX
//! ```
//! The CRC ([`crc`](super::crc)) covers `CMD | LEN | DATA`. Standalone `ACK`,
//! `NAK` and `WAKEUP` bytes may appear between frames.

use std::collections::VecDeque;

use serde::Serialize;

use super::constants::ControlByte;
use super::crc::{append_crc, crc};
use crate::error::{Error, Result};

/// A decoded (or to-be-encoded) extended-protocol frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Frame {
    /// Command byte (`cmdByte`).
    pub command: u8,
    /// Payload between the length byte and the CRC.
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(command: u8, data: Vec<u8>) -> Self {
        Frame { command, data }
    }

    /// Serialize to wire bytes, optionally prefixed with a wakeup byte.
    ///
    /// Panics in debug if `data` exceeds 255 bytes (the single length byte limit);
    /// long payloads are split by the caller.
    pub fn to_bytes(&self, wakeup: bool) -> Vec<u8> {
        debug_assert!(self.data.len() <= u8::MAX as usize, "frame data too long");

        // CRC input: CMD | LEN | DATA.
        let mut crc_input = Vec::with_capacity(2 + self.data.len());
        crc_input.push(self.command);
        crc_input.push(self.data.len() as u8);
        crc_input.extend_from_slice(&self.data);

        let mut out = Vec::with_capacity(crc_input.len() + 4 + wakeup as usize);
        if wakeup {
            out.push(ControlByte::Wakeup.as_u8());
        }
        out.push(ControlByte::Stx.as_u8());
        out.extend_from_slice(&crc_input);
        append_crc(&crc_input, &mut out);
        out.push(ControlByte::Etx.as_u8());
        out
    }
}

/// One item pulled from the incoming byte stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    Ack,
    Nak,
    Frame(Frame),
}

/// Incremental decoder: feed it transport bytes, pull [`Incoming`] items out.
///
/// Tolerant of stream noise — leading wakeup bytes and unrecognized garbage are
/// skipped while resynchronizing to the next `STX`.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: VecDeque<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append freshly read transport bytes.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend(bytes.iter().copied());
    }

    /// Pull the next item, or `None` if more bytes are needed.
    ///
    /// Returns [`Error::Crc`] for a complete-but-corrupt frame; the bad frame is
    /// consumed so decoding can continue.
    pub fn next_item(&mut self) -> Result<Option<Incoming>> {
        loop {
            let Some(&head) = self.buf.front() else {
                return Ok(None);
            };

            match head {
                b if b == ControlByte::Ack.as_u8() => {
                    self.buf.pop_front();
                    return Ok(Some(Incoming::Ack));
                }
                b if b == ControlByte::Nak.as_u8() => {
                    self.buf.pop_front();
                    return Ok(Some(Incoming::Nak));
                }
                b if b == ControlByte::Wakeup.as_u8() => {
                    self.buf.pop_front(); // skip wakeup padding
                }
                b if b == ControlByte::Stx.as_u8() => match self.try_frame()? {
                    Some(frame) => return Ok(Some(Incoming::Frame(frame))),
                    None => return Ok(None), // need more bytes
                },
                _ => {
                    // Unexpected byte: drop it and resync.
                    self.buf.pop_front();
                }
            }
        }
    }

    /// Attempt to decode an extended frame whose `STX` is at the front.
    ///
    /// `Ok(None)` means the frame is incomplete (wait for more bytes). On a
    /// structural error the leading `STX` is dropped so the caller resyncs.
    fn try_frame(&mut self) -> Result<Option<Frame>> {
        // STX(1) CMD(1) LEN(1) DATA(len) CRC(2) ETX(1)
        if self.buf.len() < 3 {
            return Ok(None);
        }
        let cmd = self.buf[1];
        let len = self.buf[2] as usize;
        let total = 1 + 1 + 1 + len + 2 + 1;
        if self.buf.len() < total {
            return Ok(None);
        }

        let etx = self.buf[total - 1];
        if etx != ControlByte::Etx.as_u8() {
            // Misframed — not a real STX here. Drop it and let the caller resync.
            self.buf.pop_front();
            return Err(Error::protocol(format!(
                "expected ETX at frame end, got {etx:#04x}"
            )));
        }

        // Pull the whole frame out.
        let frame_bytes: Vec<u8> = self.buf.drain(..total).collect();
        let data = frame_bytes[3..3 + len].to_vec();

        // CRC over CMD | LEN | DATA.
        let crc_input = &frame_bytes[1..3 + len];
        let computed = crc(crc_input);
        let expected = ((frame_bytes[3 + len] as u16) << 8) | frame_bytes[4 + len] as u16;
        if computed != expected {
            return Err(Error::Crc { computed, expected });
        }

        Ok(Some(Frame::new(cmd, data)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_frame() {
        let frame = Frame::new(0xF7, vec![0x01, 0x02, 0x03]);
        let bytes = frame.to_bytes(true);
        assert_eq!(bytes.first(), Some(&ControlByte::Wakeup.as_u8()));

        let mut dec = FrameDecoder::new();
        dec.push(&bytes);
        let item = dec.next_item().unwrap().unwrap();
        assert_eq!(item, Incoming::Frame(frame));
        assert!(dec.next_item().unwrap().is_none());
    }

    #[test]
    fn standalone_ack_nak() {
        let mut dec = FrameDecoder::new();
        dec.push(&[ControlByte::Ack.as_u8(), ControlByte::Nak.as_u8()]);
        assert_eq!(dec.next_item().unwrap(), Some(Incoming::Ack));
        assert_eq!(dec.next_item().unwrap(), Some(Incoming::Nak));
    }

    #[test]
    fn resync_after_garbage() {
        let frame = Frame::new(0xE5, vec![0x10, 0x20]);
        let mut bytes = vec![0x00, 0x99]; // junk
        bytes.extend(frame.to_bytes(false));
        let mut dec = FrameDecoder::new();
        dec.push(&bytes);
        assert_eq!(dec.next_item().unwrap(), Some(Incoming::Frame(frame)));
    }

    #[test]
    fn partial_then_complete() {
        let frame = Frame::new(0xF7, vec![0xAA, 0xBB, 0xCC, 0xDD]);
        let bytes = frame.to_bytes(false);
        let (a, b) = bytes.split_at(4);
        let mut dec = FrameDecoder::new();
        dec.push(a);
        assert!(dec.next_item().unwrap().is_none());
        dec.push(b);
        assert_eq!(dec.next_item().unwrap(), Some(Incoming::Frame(frame)));
    }

    #[test]
    fn crc_error_is_reported_and_consumed() {
        let frame = Frame::new(0xF7, vec![0x01, 0x02]);
        let mut bytes = frame.to_bytes(false);
        let dlen = frame.data.len();
        // Corrupt a data byte so the CRC no longer matches.
        bytes[3] ^= 0xFF;
        let _ = dlen;
        let mut dec = FrameDecoder::new();
        dec.push(&bytes);
        assert!(matches!(dec.next_item(), Err(Error::Crc { .. })));
        // Frame consumed; nothing left.
        assert!(dec.next_item().unwrap().is_none());
    }
}
