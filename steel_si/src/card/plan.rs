//! What to do with a card's memory as it is read: ask for more blocks, or decode it.
//!
//! The decision the machine's reader makes inside `SiReader::read_card`, taken out as a pure
//! function for a reader that is not this crate's — a page driving a station itself, which
//! sends what it has read and is told the blocks still needed, then the card. Used by the
//! server (`steel_event::si_card_http`) and, built to WebAssembly, by the page itself
//! (`steel_si_wasm`), so both answer exactly as the machine does.

use super::{BLOCK_LEN, CardFamily, SIAC_BATTERY_BLOCK, SiCard, blocks_to_read, card_number, card_punch_count, decode_blocks, decode_si5, is_block_readable};

/// What has been read off one card so far.
pub struct Memory {
    /// What the insert frame said: `si5`, `si6`, or anything else for the SI8-and-later group.
    pub family: String,
    /// The number the insert frame carried, which places a card of the later group.
    pub number: Option<u32>,
    /// An SI5's whole memory: the one card that arrives in one piece.
    pub si5: Option<Vec<u8>>,
    /// The blocks read so far, by number.
    pub blocks: Vec<(u8, Vec<u8>)>,
    /// Blocks the reader asked for and could not have. Only an optional one — a SIAC's battery
    /// block — may be given up on; a block holding punches still has to arrive.
    pub unreadable: Vec<u8>,
}

/// The next step.
pub enum Answer {
    /// Read these blocks next.
    Need(Vec<u8>),
    /// Everything the card's punch count reaches into has been read.
    Card(SiCard),
}

/// The next step for a card read this far — or why it cannot be read.
pub fn next_step(memory: &Memory) -> Result<Answer, String> {
    if let Some(image) = &memory.si5 {
        if image.len() != BLOCK_LEN {
            return Err(format!("an SI5 image of {} bytes, not {BLOCK_LEN}", image.len()));
        }
        return Ok(Answer::Card(decode_si5(image)));
    }

    let hinted = match memory.family.as_str() {
        "si6" => CardFamily::Si6,
        _ => match memory.number.map(CardFamily::from_number) {
            Some(CardFamily::Unknown) | None => CardFamily::Si8,
            Some(known) => known,
        },
    };
    if !is_block_readable(hinted) {
        return Err(format!("reading a {hinted:?} card"));
    }
    for (block, data) in &memory.blocks {
        if data.len() < BLOCK_LEN {
            return Err(format!("block {block} is {} bytes, not {BLOCK_LEN}", data.len()));
        }
    }
    let Some((_, block0)) = memory.blocks.iter().find(|(n, _)| *n == 0) else {
        return Ok(Answer::Need(vec![0]));
    };

    // The number on the card decides the family from here on, as `SiReader::read_card` does.
    let family = match CardFamily::from_number(card_number(block0, hinted)) {
        CardFamily::Unknown => hinted,
        known => known,
    };
    let count = card_punch_count(block0, family);
    // A SIAC's battery is in block 3, read after its punches, as the machine's reader does.
    let mut wanted = blocks_to_read(family, count);
    if family == CardFamily::Siac && !memory.unreadable.contains(&SIAC_BATTERY_BLOCK) {
        wanted.push(SIAC_BATTERY_BLOCK);
    }
    let need: Vec<u8> = wanted
        .into_iter()
        .filter(|wanted| !memory.blocks.iter().any(|(held, _)| held == wanted))
        .collect();
    if !need.is_empty() {
        return Ok(Answer::Need(need));
    }
    let blocks: Vec<(u8, Vec<u8>)> =
        memory.blocks.iter().map(|(n, d)| (*n, d[..BLOCK_LEN].to_vec())).collect();
    let card = decode_blocks(&blocks, hinted).ok_or("a card block 0 that is not a card")?;
    if card.punches.len() < count {
        return Err(format!("the card says {count} punches and holds {}", card.punches.len()));
    }
    Ok(Answer::Card(card))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An SI10 with `punches` punches, as `parse.rs`'s own tests lay one out.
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
    fn block_zero_first_then_the_punch_blocks_then_the_card() {
        let mut memory = Memory { family: "si8".into(), number: Some(7_980_411), si5: None, blocks: vec![], unreadable: vec![] };
        assert!(matches!(next_step(&memory), Ok(Answer::Need(ref n)) if n == &vec![0]));

        memory.blocks.push((0, si10_block0(3)));
        assert!(matches!(next_step(&memory), Ok(Answer::Need(ref n)) if n == &vec![4]));

        let mut block4 = vec![0xEE; BLOCK_LEN];
        for i in 0..3 {
            block4[i * 4..i * 4 + 4].copy_from_slice(&[0x00, 31 + i as u8, 0x10, i as u8]);
        }
        memory.blocks.push((4, block4));
        match next_step(&memory) {
            Ok(Answer::Card(card)) => {
                assert_eq!(card.number, 7_980_411);
                assert_eq!(card.punches.iter().map(|p| p.code).collect::<Vec<_>>(), vec![31, 32, 33]);
            }
            _ => panic!("not a card"),
        }
    }

    #[test]
    fn a_siac_is_asked_for_its_battery_block_after_its_punches() {
        let mut block0 = si10_block0(0);
        block0[24..28].copy_from_slice(&[0x00, 0x7B, 0xF4, 0x41]); // 8,123,457
        let mut memory = Memory { family: "si8".into(), number: Some(8_123_457), si5: None, blocks: vec![(0, block0)], unreadable: vec![] };
        assert!(matches!(next_step(&memory), Ok(Answer::Need(ref n)) if n == &vec![3]));
        // A reader that could not have it is not asked again, and the card stands without it.
        let mut without = Memory { unreadable: vec![3], ..Memory { family: memory.family.clone(), number: memory.number, si5: None, blocks: memory.blocks.clone(), unreadable: vec![] } };
        assert!(matches!(next_step(&without), Ok(Answer::Card(ref c)) if c.battery.is_none()));
        without.unreadable.clear();
        let mut block3 = vec![0xEE; BLOCK_LEN];
        block3[71] = 5;
        block3[84] = 6;
        block3[85] = 0xAA;
        memory.blocks.push((3, block3));
        match next_step(&memory) {
            Ok(Answer::Card(card)) => {
                let battery = card.battery.unwrap();
                assert_eq!(battery.millivolts, Some(2_350));
                assert!(battery.low, "2.35 V is at or below the card's own 2.44 V");
            }
            _ => panic!("not a card"),
        }
    }

    #[test]
    fn an_si5_image_of_the_wrong_length_is_refused() {
        let memory = Memory { family: "si5".into(), number: None, si5: Some(vec![0; 10]), blocks: vec![], unreadable: vec![] };
        assert!(next_step(&memory).is_err());
    }
}
