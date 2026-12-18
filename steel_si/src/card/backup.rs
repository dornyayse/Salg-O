//! A readout station's backup memory: every card it read, as the 128-byte blocks it read them
//! in, one card after another. Split back into cards here and decoded with the same decoder a
//! card held to the station goes through ([`decode_blocks`](super::decode_blocks)).
//!
//! A card's first block is recognisable on its own — `EA EA EA EA` at offset 4 for every card
//! from SI8 on, `ED ED ED ED` for an SI6, and an SI5's whole image by its own checksum — and the
//! blocks after it belong to it until the next one. A SIAC, SI10 or SI11 names two of its later
//! blocks (`EB×4` at 44 in block 1, a signature at 112 in block 3); the rest are its punch
//! blocks, from 4 on, in order. An SI6 may have its personal-data block 1 next (recognised by
//! three spaces in it or a date at its end), then its punch blocks in the order its count needs:
//! 6 and 7 for up to sixty-four punches, 2 to 7 beyond.

use super::{BLOCK_LEN, CardFamily, SiCard, card_number, decode_blocks, decode_si5};

/// What a readout station's memory gave back.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BackupCards {
    pub cards: Vec<SiCard>,
    /// Cards found and not decoded, by number.
    pub skipped: Vec<u32>,
}

fn marked(block: &[u8], at: usize, byte: u8) -> bool {
    block.get(at..at + 4).is_some_and(|b| b.iter().all(|&x| x == byte))
}

fn is_si5(block: &[u8]) -> bool {
    if block.len() < BLOCK_LEN || marked(block, 124, 0xEE) {
        return false;
    }
    let series_ok = block[6] <= 4 || block[6] == 82 || block[6] == 85;
    let checksum_ok = (block[17] as u32 + block[18] as u32 + block[28] as u32) & 0xFF == block[29] as u32;
    let number = ((block[4] as u32) << 8) | block[5] as u32;
    series_ok && checksum_ok && (1..=65_000).contains(&number)
}

enum Start {
    Si5,
    Si6,
    Later,
}

fn starts_a_card(block: &[u8]) -> Option<Start> {
    if marked(block, 4, 0xEA) {
        Some(Start::Later)
    } else if marked(block, 4, 0xED) {
        Some(Start::Si6)
    } else if is_si5(block) {
        Some(Start::Si5)
    } else {
        None
    }
}

/// An SI6's block 1, its owner's details: SPORTident's test is three spaces in it, or a valid
/// date (day, month, year as two bytes of hundreds) at its end.
fn si6_personal_block(block: &[u8]) -> bool {
    if block.windows(3).any(|w| w == b"   ") {
        return true;
    }
    let (day, month) = (block[124], block[125]);
    let year = block[126] as u32 * 100 + block[127] as u32;
    (1..=31).contains(&day) && (1..=12).contains(&month) && (1900..=2100).contains(&year)
}

/// The blocks of the card being collected, by number, and its family.
type Collecting = Option<(Vec<(u8, Vec<u8>)>, CardFamily)>;

/// Every card in a readout station's memory, oldest first.
pub fn cards_from_backup(memory: &[u8]) -> BackupCards {
    let mut out = BackupCards::default();
    let mut current: Collecting = None;
    let mut next_block = 0u8;
    let mut si6_order: Vec<u8> = Vec::new();
    let mut si6_personal_possible = false;

    let finish = |out: &mut BackupCards, current: Collecting| {
        if let Some((blocks, family)) = current
            && let Some(card) = decode_blocks(&blocks, family)
        {
            out.cards.push(card);
        }
    };

    for block in memory.chunks_exact(BLOCK_LEN) {
        if block.iter().all(|&b| b == 0xFF) {
            continue;
        }
        match starts_a_card(block) {
            Some(Start::Si5) => {
                finish(&mut out, current.take());
                out.cards.push(decode_si5(block));
            }
            Some(Start::Si6) => {
                finish(&mut out, current.take());
                si6_order = if block[18] != 0xEE && block[18] > 64 { vec![2, 3, 4, 5, 6, 7] } else { vec![6, 7] };
                si6_personal_possible = true;
                current = Some((vec![(0, block.to_vec())], CardFamily::Si6));
            }
            Some(Start::Later) => {
                finish(&mut out, current.take());
                let family = match CardFamily::from_number(card_number(block, CardFamily::Si8)) {
                    CardFamily::Unknown => CardFamily::Si8,
                    known => known,
                };
                next_block = match family {
                    CardFamily::Si10 | CardFamily::Si11 | CardFamily::Siac => 4,
                    _ => 1,
                };
                current = Some((vec![(0, block.to_vec())], family));
            }
            None => {
                let Some((blocks, family)) = current.as_mut() else { continue };
                if *family == CardFamily::Si6 {
                    let personal = si6_personal_possible && si6_personal_block(block);
                    si6_personal_possible = false;
                    let number = if personal { Some(1) } else if si6_order.is_empty() { None } else { Some(si6_order.remove(0)) };
                    if let Some(number) = number {
                        blocks.push((number, block.to_vec()));
                    }
                    continue;
                }
                let number = match family {
                    CardFamily::Si10 | CardFamily::Si11 | CardFamily::Siac if marked(block, 44, 0xEB) => 1,
                    CardFamily::Si10 | CardFamily::Si11 | CardFamily::Siac
                        if block.get(112..116) == Some(&[0xE5, 0x73, 0xEC, 0x61][..]) =>
                    {
                        3
                    }
                    _ => {
                        let n = next_block;
                        next_block = next_block.saturating_add(1);
                        n
                    }
                };
                if number < 8 {
                    blocks.push((number, block.to_vec()));
                }
            }
        }
    }
    finish(&mut out, current);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::encode_card;
    use crate::card::{Punch, PunchKind};

    fn card(number: u32, codes: &[u16]) -> SiCard {
        let mut card = SiCard::empty(number, CardFamily::from_number(number));
        card.start = Some(Punch::new(PunchKind::Start, 0, Some(36_000), Some(5)));
        card.finish = Some(Punch::new(PunchKind::Finish, 0, Some(37_000), Some(5)));
        for (i, &code) in codes.iter().enumerate() {
            card.punches.push(Punch::new(PunchKind::Control, code, Some(36_100 + i as u32 * 60), Some(5)));
        }
        card
    }

    /// The blocks a station would have read off `card`, in its order.
    fn as_read(card: &SiCard) -> Vec<u8> {
        let memory = encode_card(card).unwrap();
        let mut blocks = memory.blocks.clone();
        blocks.sort_by_key(|(n, _)| *n);
        // A real card's block 0 carries EA EA EA EA at 4; the invented one leaves it blank.
        blocks[0].1[4..8].copy_from_slice(&[0xEA; 4]);
        blocks.into_iter().flat_map(|(_, data)| data).collect()
    }

    #[test]
    fn two_cards_read_in_turn_come_back_as_two_cards() {
        let first = card(2_000_123, &[31, 32, 33]);
        let second = card(8_123_457, &[41, 42]);
        let mut memory = as_read(&first);
        memory.extend(as_read(&second));
        memory.extend(vec![0xFF; BLOCK_LEN]);
        let found = cards_from_backup(&memory);
        assert_eq!(found.cards.len(), 2, "{found:?}");
        assert_eq!(found.cards[0].number, 2_000_123);
        assert_eq!(found.cards[0].punches.iter().map(|p| p.code).collect::<Vec<_>>(), vec![31, 32, 33]);
        assert_eq!(found.cards[1].number, 8_123_457);
        assert_eq!(found.cards[1].punches.iter().map(|p| p.code).collect::<Vec<_>>(), vec![41, 42]);
        assert_eq!(found.cards[1].finish.unwrap().time_of_day, Some(37_000));
    }

    #[test]
    fn an_si6_in_the_memory_is_decoded_with_its_punch_blocks() {
        let mut first = card(600_123, &[31, 32]);
        first.family = CardFamily::Si6;
        let memory = encode_card(&first).unwrap();
        // A station reads what the punch count needs, in punch order: block 0, then 6.
        let wanted = crate::card::blocks_to_read(CardFamily::Si6, 2);
        let mut stream = Vec::new();
        for n in wanted {
            let mut data = memory.blocks.iter().find(|(b, _)| *b == n).unwrap().1.clone();
            if n == 0 {
                data[4..8].copy_from_slice(&[0xED; 4]);
            }
            stream.extend(data);
        }
        let found = cards_from_backup(&stream);
        assert!(found.skipped.is_empty());
        assert_eq!(found.cards.len(), 1, "{found:?}");
        assert_eq!(found.cards[0].number, 600_123);
        assert_eq!(found.cards[0].punches.iter().map(|p| p.code).collect::<Vec<_>>(), vec![31, 32]);
    }
}
