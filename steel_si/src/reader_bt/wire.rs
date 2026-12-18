//! The Reader BT's framing: a 4-byte header (`message_id`, `payload_length`, both
//! little-endian u16) before every payload, and the wrapper message `0xA101` that carries a
//! longer message in segments.

use super::message::{Message, Request};
use crate::error::{Error, Result};

/// The message that carries a segment of another: `01 A1` on the wire, little-endian like every
/// other id. The developer documentation's segmentation example prints it as `A1 01`; the
/// example is wrong.
pub const WRAPPER: u16 = 0xA101;
const FIRST: u8 = 0x01;
const CONTINUATION: u8 = 0x00;
const LAST: u8 = 0x02;

/// A header and payload as one message's bytes.
pub fn frame(id: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// One message's id and payload, checked against the length its header gives.
pub fn split(bytes: &[u8]) -> Result<(u16, &[u8])> {
    if bytes.len() < 4 {
        return Err(Error::protocol(format!(
            "a Reader BT message of {} bytes, shorter than its header",
            bytes.len()
        )));
    }
    let id = u16::from_le_bytes([bytes[0], bytes[1]]);
    let len = u16::from_le_bytes([bytes[2], bytes[3]]) as usize;
    let payload = &bytes[4..];
    if payload.len() != len {
        return Err(Error::protocol(format!(
            "Reader BT message {id:#06x} says {len} payload bytes and carries {}",
            payload.len()
        )));
    }
    Ok((id, payload))
}

/// A request as the bytes written to its characteristic ([`Request::characteristic`]).
pub fn encode(request: &Request) -> Vec<u8> {
    frame(request.id(), &request.payload())
}

/// One whole, unsegmented message.
pub fn decode(bytes: &[u8]) -> Result<Message> {
    let (id, payload) = split(bytes)?;
    Message::decode(id, payload)
}

/// Puts segmented notifications back together. **One per characteristic**: segments of two
/// messages on different characteristics may interleave, those of one characteristic do not.
#[derive(Debug, Default, Clone)]
pub struct Reassembler {
    buffer: Vec<u8>,
    /// The length the first segment announced, while a message is being collected.
    total: Option<usize>,
}

impl Reassembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether part of a message has arrived and the rest has not.
    pub fn pending(&self) -> bool {
        self.total.is_some()
    }

    /// One notification. A whole message when this completes one — directly, or as the last
    /// segment — and `None` while segments are still arriving.
    ///
    /// A segment out of order, or a reassembled message of the wrong length, is an error and
    /// drops what was collected, so the next first segment starts clean. A whole message
    /// arriving mid-collection is decoded and the collection kept: the documentation says
    /// nothing either way, and losing a readout to a stray settings answer would be worse.
    pub fn push(&mut self, notification: &[u8]) -> Result<Option<Message>> {
        let (id, payload) = split(notification)?;
        if id != WRAPPER {
            return Message::decode(id, payload).map(Some);
        }
        let Some((&flag, rest)) = payload.split_first() else {
            return Err(self.abandon("a segment without its flag"));
        };
        match flag {
            FIRST => {
                if rest.len() < 4 {
                    return Err(self.abandon("a first segment without its total length"));
                }
                let total = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
                self.buffer.clear();
                self.buffer.extend_from_slice(&rest[4..]);
                self.total = Some(total);
            }
            CONTINUATION | LAST => {
                if self.total.is_none() {
                    return Err(self.abandon("a segment with no first segment before it"));
                }
                self.buffer.extend_from_slice(rest);
            }
            other => return Err(self.abandon(&format!("a segment flagged {other:#04x}"))),
        }
        let total = self.total.unwrap_or(0);
        if self.buffer.len() > total {
            return Err(self.abandon(&format!("segments longer than the {total} bytes announced")));
        }
        if flag != LAST {
            return Ok(None);
        }
        if self.buffer.len() != total {
            let got = self.buffer.len();
            return Err(self.abandon(&format!(
                "a message of {got} bytes where {total} were announced"
            )));
        }
        self.total = None;
        let whole = std::mem::take(&mut self.buffer);
        decode(&whole).map(Some)
    }

    fn abandon(&mut self, why: &str) -> Error {
        self.buffer.clear();
        self.total = None;
        Error::protocol(format!("Reader BT segmentation: {why}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_bt::message::Readout;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    /// The documentation's example, an 11-byte minimal readout in three wrapper packets, with
    /// the wrapper id in its real byte order.
    #[test]
    fn the_documented_three_segment_example() {
        let mut r = Reassembler::new();
        assert!(
            r.push(&hex("01 A1 06 00 01 0B 00 00 00 02"))
                .unwrap()
                .is_none()
        );
        assert!(r.pending());
        assert!(
            r.push(&hex("01 A1 06 00 00 11 07 00 01 02"))
                .unwrap()
                .is_none()
        );
        let message = r
            .push(&hex("01 A1 06 00 02 03 04 00 00 00"))
            .unwrap()
            .unwrap();
        assert!(!r.pending());
        match message {
            Message::Readout(Readout {
                complete,
                card_number,
                family_code,
                punches,
                ..
            }) => {
                assert!(!complete);
                assert_eq!(card_number, 0x0403_0201);
                assert_eq!(family_code, 0);
                assert!(punches.is_empty());
            }
            other => panic!("decoded as {other:?}"),
        }
    }

    #[test]
    fn an_unsegmented_message_passes_straight_through() {
        let mut r = Reassembler::new();
        let message = r.push(&hex("02 11 07 00 01 02 03 04 00 00 00")).unwrap();
        assert!(matches!(message, Some(Message::Readout(_))));
    }

    #[test]
    fn a_continuation_without_a_first_is_refused_and_the_next_message_starts_clean() {
        let mut r = Reassembler::new();
        assert!(r.push(&hex("01 A1 06 00 00 11 07 00 01 02")).is_err());
        assert!(
            r.push(&hex("01 A1 06 00 01 0B 00 00 00 02"))
                .unwrap()
                .is_none()
        );
        assert!(
            r.push(&hex("01 A1 06 00 00 11 07 00 01 02"))
                .unwrap()
                .is_none()
        );
        assert!(
            r.push(&hex("01 A1 06 00 02 03 04 00 00 00"))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_short_reassembly_is_an_error_not_a_readout() {
        let mut r = Reassembler::new();
        r.push(&hex("01 A1 06 00 01 0C 00 00 00 02")).unwrap();
        r.push(&hex("01 A1 06 00 00 11 07 00 01 02")).unwrap();
        assert!(r.push(&hex("01 A1 06 00 02 03 04 00 00 00")).is_err());
        assert!(!r.pending());
    }

    #[test]
    fn a_header_that_lies_about_its_length_is_refused() {
        assert!(decode(&hex("02 11 08 00 01 02 03 04 00 00 00")).is_err());
        assert!(decode(&hex("02 11")).is_err());
    }
}
