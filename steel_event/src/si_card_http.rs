//! Reading a card off a station a **browser** drives: `POST /api/si/card`.
//!
//! A station on a machine is read by `steel_si` end to end (`station.rs`). A station plugged
//! into the computer or phone a page is open on is driven by the page (`steel_ui`'s
//! `api/browserStation.ts`), which can ask the station for the card's memory but has no card
//! decoder — and writing a second one in TypeScript would be ten card layouts kept in step by
//! hand. So the page sends the raw memory here and `steel_si` decodes it, the same functions
//! the machine's reader calls.
//!
//! **One question, asked until it is answered.** The page sends what it has read; the answer
//! is either the blocks still needed — block 0 first, then the ones the card's own punch count
//! reaches into (`blocks_to_read`) — or the card. Pure: nothing is stored here; the page records
//! the readout through the ordinary route.

use std::sync::Arc;

use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_si::card;
use steel_si::SiCard;

use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Mirrored in `steel_ui/src/api/browserStation.ts`.
pub const SI_CARD_PATH: &str = "/api/si/card";

#[derive(Debug, Deserialize)]
pub struct CardMemory {
    /// What the insert frame said: `si5`, `si6`, or anything else for the SI8-and-later group.
    pub family: String,
    /// The number the insert frame carried, which places a card of the later group.
    #[serde(default)]
    pub number: Option<u32>,
    /// An SI5's whole memory, in hex: the one card that arrives in one piece.
    #[serde(default)]
    pub si5: Option<String>,
    /// The blocks read so far, each 128 bytes in hex.
    #[serde(default)]
    pub blocks: Vec<CardBlock>,
    /// Blocks the page asked the station for and could not have (`card::plan::Memory`).
    #[serde(default)]
    pub unreadable: Vec<u8>,
}

#[derive(Debug, Deserialize)]
pub struct CardBlock {
    pub block: u8,
    pub data: String,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum CardAnswer {
    /// Read these next.
    Need { need: Vec<u8> },
    /// The card, as the machine's station reports one.
    Card { card: SiCard },
}

pub fn attach_si_card(router: Router, _services: Arc<Services>) -> Router {
    router.route(SI_CARD_PATH, post(read_card))
}

async fn read_card(_user: AuthUser, Json(memory): Json<CardMemory>) -> ApiResult<Json<CardAnswer>> {
    Ok(Json(answer(&memory).map_err(ApiError::BadRequest)?))
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return Err("an odd number of hex digits".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| "not hex".to_owned()))
        .collect()
}

/// The decision — `steel_si`'s, which the page's WebAssembly build makes too.
pub fn answer(memory: &CardMemory) -> Result<CardAnswer, String> {
    let memory = card::plan::Memory {
        family: memory.family.clone(),
        number: memory.number,
        si5: memory.si5.as_deref().map(unhex).transpose()?,
        blocks: memory
            .blocks
            .iter()
            .map(|b| Ok((b.block, unhex(&b.data)?)))
            .collect::<Result<_, String>>()?,
        unreadable: memory.unreadable.clone(),
    };
    Ok(match card::plan::next_step(&memory)? {
        card::plan::Answer::Need(need) => CardAnswer::Need { need },
        card::plan::Answer::Card(card) => CardAnswer::Card { card },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use steel_si::card::BLOCK_LEN;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn block_zero_is_asked_for_first() {
        let memory = CardMemory { family: "si8".into(), number: Some(2_000_123), si5: None, blocks: vec![], unreadable: vec![] };
        assert!(matches!(answer(&memory), Ok(CardAnswer::Need { need }) if need == vec![0]));
    }

    #[test]
    fn an_si5_image_of_the_wrong_length_is_refused() {
        let memory = CardMemory { family: "si5".into(), number: None, si5: Some(hex(&[0; 10])), blocks: vec![], unreadable: vec![] };
        assert!(answer(&memory).is_err());
    }

    /// An SI10 with three punches, as `steel_si`'s own tests lay one out.
    fn si10_block0(punches: u8) -> Vec<u8> {
        let mut block = vec![0xEE; BLOCK_LEN];
        block[22] = punches;
        block[24..28].copy_from_slice(&[0x0F, 0x79, 0xC5, 0x7B]); // 7,980,411
        block[8..12].copy_from_slice(&[0x00, 0x00, 0x10, 0x00]);
        block[12..16].copy_from_slice(&[0x00, 0x00, 0x20, 0x00]);
        block[16..20].copy_from_slice(&[0x00, 0x00, 0x30, 0x00]);
        block
    }

    #[test]
    fn the_blocks_the_punches_are_in_are_asked_for_then_the_card_is_decoded() {
        let mut memory = CardMemory {
            family: "si8".into(),
            number: Some(7_980_411),
            si5: None,
            blocks: vec![CardBlock { block: 0, data: hex(&si10_block0(3)) }],
            unreadable: vec![],
        };
        assert!(matches!(answer(&memory), Ok(CardAnswer::Need { ref need }) if need == &vec![4]));

        let mut block4 = vec![0xEE; BLOCK_LEN];
        for i in 0..3 {
            block4[i * 4..i * 4 + 4].copy_from_slice(&[0x00, 31 + i as u8, 0x10, i as u8]);
        }
        memory.blocks.push(CardBlock { block: 4, data: hex(&block4) });
        match answer(&memory) {
            Ok(CardAnswer::Card { card }) => {
                assert_eq!(card.number, 7_980_411);
                assert_eq!(card.punches.iter().map(|p| p.code).collect::<Vec<_>>(), vec![31, 32, 33]);
                assert_eq!(card.finish.unwrap().time_of_day, Some(0x3000));
            }
            other => panic!("not a card: {other:?}"),
        }
    }
}
