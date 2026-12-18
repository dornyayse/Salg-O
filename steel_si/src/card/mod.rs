//! SI card families and the decoded representation of a card.
//!
//! A [`SiCard`] is the parsed result of a readout: the card number, its family,
//! the special start/finish/check/clear marks, and the ordered list of control
//! [`Punch`]es. Times are kept as seconds-of-day plus an optional day-of-week
//! counter, exactly as the card stores them; turning that into an absolute
//! `DateTime` needs the event's zero-hour and is left to the caller.

pub mod backup;
mod parse;
pub mod plan;

pub use parse::{
    BLOCK_LEN, CardMemory, SIAC_BATTERY_BLOCK, SIAC_LOW_MILLIVOLTS, blocks_to_read, decode_siac_battery, encode_card, card_number, card_punch_count, decode_blocks, decode_punch,
    decode_si5,
    count_word, decode_si_number, encode_punch, is_block_readable, punch_limit, punch_offset,
    word_at,
};

use serde::Serialize;

/// SPORTident card families (`Card5`, `Card6`, `Card8/9`, `PCard`, `TCard`, `FCard`, SIAC, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CardFamily {
    Si5,
    Si6,
    Si8,
    Si9,
    Si10,
    Si11,
    /// pCard.
    PCard,
    /// tCard.
    TCard,
    /// fCard.
    FCard,
    /// SIAC active card.
    Siac,
    Unknown,
}

impl CardFamily {
    /// Classify a card by its number.
    ///
    /// **The number is what decides, not the series byte**, and that is not a preference
    /// — it is the only thing that can. Series `0x0F` covers SI10, SI11 *and* SIAC
    /// together, so a station reporting it has said "one of these three"; only the range
    /// separates them, which is why a real SI10 was being shown as an SI11. These are
    /// `SPORTident.Common.Helper.GetCardTypeFromSiid`'s ranges, verbatim, including the
    /// gaps: a number in none of them is [`CardFamily::Unknown`] rather than the nearest
    /// guess.
    pub fn from_number(n: u32) -> CardFamily {
        match n {
            // SI5 in four blocks, each with its leading digit as the series.
            1..=65_000
            | 200_001..=265_000
            | 300_001..=365_000
            | 400_001..=465_000
            | 3_000_000..=3_999_999 => CardFamily::Si5,
            // The R and U series are SI5s whose printed id carries a letter.
            5_373_953..=5_438_952 | 5_570_561..=5_635_560 => CardFamily::Si5,
            500_000..=999_999 => CardFamily::Si6,
            1_000_000..=1_999_999 => CardFamily::Si9,
            // 2_800_000..=2_999_999 is SPORTident's ComCardUp, which this crate has no
            // variant for and which reads as the SI8 it shares its block layout with.
            2_000_000..=2_999_999 => CardFamily::Si8,
            4_000_000..=4_999_999 => CardFamily::PCard,
            6_000_000..=6_999_999 => CardFamily::TCard,
            7_000_000..=7_999_999 => CardFamily::Si10,
            // 16777215 is 0xFFFFFF: a SIAC that has not been given a number yet.
            8_000_000..=8_999_999 | 16_777_215 => CardFamily::Siac,
            9_000_000..=9_999_999 => CardFamily::Si11,
            14_000_000..=14_999_999 => CardFamily::FCard,
            _ => CardFamily::Unknown,
        }
    }

    /// The group a `Card8PlusInserted` (`0xE8`) frame's series byte names.
    ///
    /// A fallback for a number in none of the known ranges, and no better than that:
    /// `0x0F` is three families at once (see [`CardFamily::from_number`]), so this
    /// answers with the most common of them and the number overrules it wherever it can.
    pub fn from_series(series: u8) -> Option<CardFamily> {
        Some(match series & 0x0F {
            0x01 => CardFamily::Si9,
            0x02 => CardFamily::Si8,
            0x04 => CardFamily::PCard,
            0x06 => CardFamily::TCard,
            0x0E => CardFamily::FCard,
            0x0F => CardFamily::Si10,
            _ => return None,
        })
    }
}

/// What a punch records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PunchKind {
    /// A control-station punch.
    Control,
    Start,
    Finish,
    Check,
    Clear,
}

/// A single mark on the card: which station, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Punch {
    pub kind: PunchKind,
    /// Control-station code (1..=65535).
    pub code: u16,
    /// Seconds since midnight (0..86399), or `None` if the slot held no time.
    pub time_of_day: Option<u32>,
    /// Day-of-week / week counter from the card, when the family stores it.
    pub day_of_week: Option<u8>,
}

impl Punch {
    pub fn new(kind: PunchKind, code: u16, time_of_day: Option<u32>, day_of_week: Option<u8>) -> Self {
        Punch { kind, code, time_of_day, day_of_week }
    }
}

/// A fully decoded SI card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SiCard {
    pub number: u32,
    pub family: CardFamily,
    pub start: Option<Punch>,
    pub finish: Option<Punch>,
    pub check: Option<Punch>,
    pub clear: Option<Punch>,
    /// Control punches, in the order stored on the card.
    pub punches: Vec<Punch>,
    /// A SIAC's battery, when its block 3 was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<CardBattery>,
}

/// What a SIAC says about its battery, in block 3 of its memory. The voltage is the card's own
/// measurement at its last use, in steps of 90 mV from 1.9 V.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CardBattery {
    pub millivolts: Option<u16>,
    /// The voltage below which the card itself calls its battery low.
    pub low_millivolts: Option<u16>,
    /// At or below the card's own threshold: change the battery.
    pub low: bool,
    /// When the battery was fitted, `[year, month, day]`.
    pub fitted: Option<[u16; 3]>,
}

impl SiCard {
    pub fn empty(number: u32, family: CardFamily) -> Self {
        SiCard {
            number,
            family,
            start: None,
            finish: None,
            check: None,
            clear: None,
            punches: Vec::new(),
            battery: None,
        }
    }
}
