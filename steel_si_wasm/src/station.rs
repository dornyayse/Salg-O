//! A station on the page's own cable (Web Serial), described and read the way the machine's
//! reader does it: `steel_si::protocol::system_data`, `punches` and `card::backup` for a page
//! that drives the station itself. Its own WebAssembly file (`station` feature), loaded when such
//! a station connects. One JSON request, one JSON answer:
//!
//! - `{"op":"describe","memory":"<hex, 128 bytes>"}` — `{"station":…,"problems":[…]}`.
//! - `{"op":"punch","data":"<hex>"}` — a punch the station sent by itself: `{"punch":…}`.
//! - `{"op":"backup_plan","memory":"<hex>"}` — what to read of its backup memory:
//!   `{"ranges":[[start,end],…],"block":n,"holds_cards":bool,"legacy":bool,"code":n}`.
//! - `{"op":"backup","data":"<hex>","holds_cards":…,"legacy":…,"code":n}` — the memory read,
//!   decoded: `{"punches":[…]}` or `{"cards":{…}}`.

use serde::{Deserialize, Serialize};
use steel_si::card::backup::{BackupCards, cards_from_backup};
use steel_si::protocol::StationInfo;
use steel_si::protocol::punches::{
    BACKUP_BLOCK, LEGACY_BLOCK, StationPunch, backup_ranges, decode_backup_block, decode_legacy_block,
    decode_transmitted,
};
use steel_si::protocol::system_data::{OperatingMode, Problem};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Input {
    Describe { memory: String },
    Punch { data: String },
    BackupPlan { memory: String },
    Backup { data: String, holds_cards: bool, legacy: bool, code: u16 },
}

#[derive(Serialize)]
#[serde(untagged)]
enum Output {
    Described { station: StationInfo, problems: Vec<Problem> },
    Punch { punch: Option<StationPunch> },
    Plan { ranges: Vec<(u32, u32)>, block: u8, holds_cards: bool, legacy: bool, code: u16 },
    Punches { punches: Vec<StationPunch> },
    Cards { cards: BackupCards },
    Error { error: String },
}

fn info(memory: &str) -> Result<StationInfo, String> {
    StationInfo::parse(&crate::unhex(memory)?)
}

pub fn answer(json: &[u8]) -> String {
    let run = || -> Result<Output, String> {
        let input: Input = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        Ok(match input {
            Input::Describe { memory } => {
                let station = info(&memory)?;
                Output::Described { problems: station.problems(), station }
            }
            Input::Punch { data } => Output::Punch { punch: decode_transmitted(&crate::unhex(&data)?) },
            Input::BackupPlan { memory } => {
                let station = info(&memory)?;
                let holds_cards = matches!(station.mode, OperatingMode::Readout | OperatingMode::Printout);
                let legacy = !holds_cards && !station.extended_protocol;
                Output::Plan {
                    ranges: backup_ranges(&station),
                    block: if legacy { LEGACY_BLOCK } else { BACKUP_BLOCK },
                    holds_cards,
                    legacy,
                    code: station.code,
                }
            }
            Input::Backup { data, holds_cards, legacy, code } => {
                let data = crate::unhex(&data)?;
                if holds_cards {
                    Output::Cards { cards: cards_from_backup(&data) }
                } else if legacy {
                    Output::Punches { punches: decode_legacy_block(&data, code) }
                } else {
                    Output::Punches { punches: decode_backup_block(&data, code) }
                }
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
    fn a_readout_bsm8_is_described_and_planned() {
        let mut m = vec![0u8; 128];
        m[5..8].copy_from_slice(b"657");
        m[4] = 0x30;
        m[11] = 145;
        m[12] = 152;
        m[13] = 128;
        m[33..35].copy_from_slice(&[0x04, 0x00]);
        m[113] = 5;
        m[116] = 0x05;
        let hex: String = m.iter().map(|b| format!("{b:02x}")).collect();
        let described = answer(format!(r#"{{"op":"describe","memory":"{hex}"}}"#).as_bytes());
        assert!(described.contains(r#""product":"BSM8""#), "{described}");
        assert!(described.contains(r#""problems":[]"#), "{described}");
        let plan = answer(format!(r#"{{"op":"backup_plan","memory":"{hex}"}}"#).as_bytes());
        assert_eq!(plan, r#"{"ranges":[[256,1024]],"block":128,"holds_cards":true,"legacy":false,"code":0}"#);
    }
}
