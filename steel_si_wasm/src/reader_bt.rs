//! The Reader BT protocol for a page that talks to the reader over Web Bluetooth
//! (`steel_si::reader_bt`). The page owns the connection; this owns the bytes: what to write
//! where, and what a notification says. One JSON request, one JSON answer:
//!
//! - `{"op":"gatt"}` — the services and characteristics to discover and subscribe to.
//! - `{"op":"encode","request":{"kind":"read_card","complete":true}}` — the bytes of a
//!   request and the characteristic to write them to.
//! - `{"op":"notify","characteristic":"card_data","data":"<hex>"}` — one notification:
//!   `{"pending":true}` while segments are arriving, then `{"message":…}`; a readout also
//!   carries `card`, the `SiCard` a station read produces, and a session's data `cards`.
//! - `{"op":"reset"}` — after a disconnect, so half a message is not finished by the next
//!   connection's first.
//!
//! The reassemblers live here between calls, one per characteristic: a page has one module
//! instance per reader it talks to.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use steel_si::reader_bt::{
    Characteristic, Message, Reassembler, Request, encode, gatt, message::battery_level,
};

static REASSEMBLERS: Mutex<BTreeMap<Characteristic, Reassembler>> = Mutex::new(BTreeMap::new());

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Input {
    Gatt,
    Encode {
        request: Request,
    },
    Notify {
        characteristic: Characteristic,
        data: String,
    },
    Reset,
}

#[derive(Serialize)]
struct CharacteristicInfo {
    name: Characteristic,
    uuid: &'static str,
    service: &'static str,
    notifies: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)] // built, serialised and dropped in one call
enum Output {
    Gatt {
        services: [&'static str; 4],
        /// The one UUID the reader advertises: what to scan for.
        scan_for: &'static str,
        name_prefix: &'static str,
        advertising_seconds: u32,
        preferred_mtu: u16,
        characteristics: Vec<CharacteristicInfo>,
    },
    Encoded {
        characteristic: Characteristic,
        uuid: &'static str,
        service: &'static str,
        data: String,
    },
    Pending {
        pending: bool,
    },
    Message {
        message: Message,
        #[serde(skip_serializing_if = "Option::is_none")]
        card: Option<steel_si::SiCard>,
        /// A session's readouts as cards, in its order.
        #[serde(skip_serializing_if = "Option::is_none")]
        cards: Option<Vec<steel_si::SiCard>>,
    },
    Battery {
        battery: u8,
    },
    Ok {
        ok: bool,
    },
    Error {
        error: String,
    },
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn answer(json: &[u8]) -> String {
    let run = || -> Result<Output, String> {
        let input: Input = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        Ok(match input {
            Input::Gatt => Output::Gatt {
                services: [
                    gatt::SETTINGS_SERVICE,
                    gatt::CARD_READOUT_SERVICE,
                    gatt::SESSIONS_SERVICE,
                    gatt::BATTERY_SERVICE,
                ],
                scan_for: gatt::SETTINGS_SERVICE,
                name_prefix: gatt::NAME_PREFIX,
                advertising_seconds: gatt::ADVERTISING_SECONDS,
                preferred_mtu: gatt::PREFERRED_MTU,
                characteristics: Characteristic::ALL
                    .into_iter()
                    .map(|c| CharacteristicInfo {
                        name: c,
                        uuid: c.uuid(),
                        service: c.service(),
                        notifies: c.notifies(),
                    })
                    .collect(),
            },
            Input::Encode { request } => {
                let characteristic = request.characteristic();
                Output::Encoded {
                    characteristic,
                    uuid: characteristic.uuid(),
                    service: characteristic.service(),
                    data: hex(&encode(&request)),
                }
            }
            Input::Notify {
                characteristic: Characteristic::BatteryLevel,
                data,
            } => {
                let level = battery_level(&crate::unhex(&data)?).ok_or("an empty battery level")?;
                Output::Battery { battery: level }
            }
            Input::Notify {
                characteristic,
                data,
            } => {
                let bytes = crate::unhex(&data)?;
                let mut all = REASSEMBLERS
                    .lock()
                    .map_err(|_| "the reassembler was poisoned")?;
                match all
                    .entry(characteristic)
                    .or_default()
                    .push(&bytes)
                    .map_err(|e| e.to_string())?
                {
                    None => Output::Pending { pending: true },
                    Some(message) => {
                        let card = match &message {
                            Message::Readout(readout) => Some(readout.to_card()),
                            _ => None,
                        };
                        let cards = match &message {
                            Message::SessionData(session) => {
                                Some(session.readouts.iter().map(|r| r.to_card()).collect())
                            }
                            _ => None,
                        };
                        Output::Message { message, card, cards }
                    }
                }
            }
            Input::Reset => {
                REASSEMBLERS
                    .lock()
                    .map_err(|_| "the reassembler was poisoned")?
                    .clear();
                Output::Ok { ok: true }
            }
        })
    };
    let output = run().unwrap_or_else(|error| Output::Error { error });
    serde_json::to_string(&output).unwrap_or_else(|_| "{\"error\":\"could not answer\"}".into())
}

#[cfg(test)]
mod tests {
    use super::answer;

    #[test]
    fn encode_names_the_characteristic_and_gives_the_bytes() {
        assert_eq!(
            answer(br#"{"op":"encode","request":{"kind":"feedback","feedback":"ok"}}"#),
            r#"{"characteristic":"card_data","uuid":"bd510013-6aec-4628-a146-f3e95bc49e62","service":"bd510011-6aec-4628-a146-f3e95bc49e62","data":"1011010001"}"#
        );
    }

    /// The documentation's three-segment example (wrapper id in its real byte order), then a whole card-state notification on
    /// another characteristic. One test, because the reassemblers are shared state.
    #[test]
    fn segments_reassemble_across_calls_and_a_readout_carries_its_card() {
        let notify = |c: &str, data: &str| {
            answer(
                format!(r#"{{"op":"notify","characteristic":"{c}","data":"{data}"}}"#).as_bytes(),
            )
        };
        assert_eq!(
            notify(
                "card_data",
                "01a106000 10b00000002".replace(' ', "").as_str()
            ),
            r#"{"pending":true}"#
        );
        assert_eq!(
            notify(
                "card_data",
                "01a1060000110700010 2".replace(' ', "").as_str()
            ),
            r#"{"pending":true}"#
        );
        let done = notify(
            "card_data",
            "01a1060002030400000 0".replace(' ', "").as_str(),
        );
        assert!(done.contains(r#""message":"readout""#), "{done}");
        assert!(done.contains(r#""card":{"number":67305985"#), "{done}");

        let state = notify("card_state", "0111070040e20100011f00");
        assert!(
            state.contains(r#""message":"card_state","card_number":123456,"inserted":true"#),
            "{state}"
        );
        assert_eq!(notify("battery_level", "5a"), r#"{"battery":90}"#);
        assert_eq!(answer(br#"{"op":"reset"}"#), r#"{"ok":true}"#);
    }

    #[test]
    fn gatt_lists_what_to_scan_for() {
        assert!(
            answer(br#"{"op":"gatt"}"#)
                .contains(r#""scan_for":"bd510001-6aec-4628-a146-f3e95bc49e62""#)
        );
    }
}
