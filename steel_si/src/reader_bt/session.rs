//! A connected Reader BT's conversation, without the Bluetooth: what each notification means as
//! [`ReaderEvent`]s, and what to write back. The desktop's `btleplug` link and the Android
//! plugin both drive one, so a reader behaves the same whichever radio carries it.

use std::collections::HashMap;

use super::gatt::Characteristic;
use super::message::{Feedback, Message, Request};
use super::wire::Reassembler;
use crate::card::CardFamily;
use crate::reader::ReaderEvent;

/// Something the session wants done.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Tell whoever is listening.
    Event(ReaderEvent),
    /// Write this to the reader (`Request::characteristic` says where).
    Send(Request),
    /// The battery, as a percentage.
    Battery(u8),
}

#[derive(Debug, Default)]
pub struct Session {
    reassemblers: HashMap<Characteristic, Reassembler>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// What to write as soon as the reader is connected and subscribed: AUTOSEND, which resets
    /// with every connection (a reader too old for it ignores the request).
    pub fn start() -> Vec<Request> {
        vec![Request::SetAutosend { enabled: true }]
    }

    /// One notification on `kind`.
    pub fn feed(&mut self, kind: Characteristic, value: &[u8]) -> Vec<Effect> {
        if kind == Characteristic::BatteryLevel {
            return value.first().map(|&b| vec![Effect::Battery(b)]).unwrap_or_default();
        }
        match self.reassemblers.entry(kind).or_default().push(value) {
            Ok(Some(message)) => Self::on_message(message),
            Ok(None) => Vec::new(),
            Err(e) => vec![Effect::Event(ReaderEvent::Error { message: format!("Reader BT: {e}") })],
        }
    }

    fn on_message(message: Message) -> Vec<Effect> {
        match message {
            Message::CardState(state) if state.inserted => vec![
                Effect::Event(ReaderEvent::CardInserted {
                    number: state.card_number,
                    family: CardFamily::from_number(state.card_number),
                }),
                // With AUTOSEND the readout follows by itself and this notice is never sent;
                // without it, the card has to be asked for.
                Effect::Send(Request::ReadCard { complete: true }),
            ],
            Message::CardState(state) => vec![Effect::Event(ReaderEvent::CardRemoved { number: state.card_number })],
            // The reader gives no feedback of its own in readout mode: this is the beep that
            // tells the runner they may go.
            Message::Readout(readout) => vec![
                Effect::Event(ReaderEvent::CardRead { card: readout.to_card() }),
                Effect::Send(Request::Feedback { feedback: Feedback::Ok }),
            ],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_bt::wire::frame;

    #[test]
    fn a_card_in_asks_for_its_readout_and_a_readout_is_answered_with_ok() {
        let mut session = Session::new();
        let effects = session.feed(Characteristic::CardState, &frame(0x1101, &[0x40, 0xE2, 0x01, 0x00, 1, 31, 0]));
        assert!(matches!(effects[0], Effect::Event(ReaderEvent::CardInserted { number: 123_456, .. })));
        assert_eq!(effects[1], Effect::Send(Request::ReadCard { complete: true }));

        let readout = frame(0x1102, &[0x40, 0xE2, 0x01, 0x00, 1, 0, 0]);
        let effects = session.feed(Characteristic::CardData, &readout);
        assert!(matches!(&effects[0], Effect::Event(ReaderEvent::CardRead { card }) if card.number == 123_456));
        assert_eq!(effects[1], Effect::Send(Request::Feedback { feedback: Feedback::Ok }));
        assert_eq!(session.feed(Characteristic::BatteryLevel, &[87]), vec![Effect::Battery(87)]);
    }
}
