//! Decoding of raw card memory into [`SiCard`]s.
//!
//! Offsets follow the SPORTident card-data layout documented in the communication
//! protocol (the same layout `SPORTident.Communication` decodes). Times on the
//! card are 12-hour: a two-byte seconds value plus a PM bit, which we fold into a
//! 0..86399 seconds-of-day. Absolute dates need the event zero-hour and are not
//! applied here.
//!
//! Coverage: SI-Card 5 is one image and is decoded in full. Everything read in
//! blocks — SI6, SI8, SI9, pCard, SI10, SI11, SIAC — goes through one [`Layout`]
//! table of where that family keeps its number, its counts and its punches, taken
//! from `SPORTident.Communication`'s per-family parsers. tCard and fCard are not
//! read; they are refused by name rather than decoded as something else.

use super::{CardFamily, Punch, PunchKind, SiCard};

/// Half a day in seconds — the PM offset for 12-hour card times.
const HALF_DAY: u32 = 12 * 60 * 60;

/// Read a big-endian u16.
fn be16(hi: u8, lo: u8) -> u16 {
    ((hi as u16) << 8) | lo as u16
}

/// Decode a card number from the leading bytes of an insert/readout image.
///
/// **Three bytes carry the number, whatever the family.** A fourth, when the frame has
/// one, is the card *family* and is not part of it — reading it as the top byte of a
/// big-endian u32 is what made one card arrive under two numbers: `0F 79 C5 7B` on the
/// insert frame read as 259,638,651, and the same card's removal frame (which carries a
/// zero there) as 7,980,411, which is the number printed on it.
///
/// The rules below are `SPORTident.Common.Helper.GetSiidFromBytes`, and they are not a
/// single arithmetic: the high byte selects which. Call the three `high`, `mid`, `low`:
///
/// * `high == 1` — an SI5 in the 1..65000 range: the number is the low 16 bits, and the
///   1 is a marker rather than a digit.
/// * `high == 7` upwards — a plain 24-bit number, which is every SI6/8/9/10/11/SIAC.
/// * anything below 7 — an SI5 whose series *is* its leading digit:
///   `high * 100000 + the low 16 bits`, giving the 200001..465000 blocks.
///
/// Two values are cards whose printed id is not a number at all: `82`/`85` are the `R`
/// and `U` series, shown by SPORTident as `R05000`. There is nowhere in a `u32` to keep
/// the letter, so the digits are returned and the letter is lost — those cards are
/// distinguishable by their number range ([`CardFamily::from_number`]) and nothing else
/// here needs them.
pub fn decode_si_number(bytes: &[u8]) -> u32 {
    // Four bytes: drop the family. Three: they are all number. Anything shorter is not
    // a card number at all.
    let number = match bytes.len() {
        0..=2 => return 0,
        3 => &bytes[..3],
        _ => &bytes[1..4],
    };
    let (high, mid, low) = (number[0] as u32, number[1] as u32, number[2] as u32);
    let low16 = mid * 256 + low;

    match high {
        1 => low16,
        // The R and U series, less their letter — see above.
        82 | 85 => low16,
        0..=6 => high * 100_000 + low16,
        _ => high * 65_536 + low16,
    }
}

/// Decode one 4-byte punch record `[TD, CN, TH, TL]` (SI6/SI8+ families).
///
/// `TD` carries the PM bit (bit 0) and the day-of-week counter (bits 1..3); the
/// high bits of control codes above 255 live in `TD` bits 6..7. `TH:TL` is the
/// 12-hour seconds. A record of all `0xEE`/`0x00` filler decodes to `None`.
pub fn decode_punch(rec: [u8; 4], kind: PunchKind) -> Option<Punch> {
    // Empty slots are stored as 0xEE EE EE EE (erased) or all-zero.
    if rec == [0xEE, 0xEE, 0xEE, 0xEE] || rec == [0, 0, 0, 0] {
        return None;
    }
    let td = rec[0];
    let code = rec[1] as u16 | (((td & 0xC0) as u16) << 2); // bits 6..7 -> code bits 8..9
    let pm = td & 0x01;
    let dow = (td >> 1) & 0x07;

    let secs = be16(rec[2], rec[3]) as u32 + if pm != 0 { HALF_DAY } else { 0 };
    Some(Punch::new(kind, code, Some(secs % 86_400), Some(dow)))
}

/// Encode a punch back into the four bytes a card stores it as.
///
/// The exact inverse of [`decode_punch`], and it exists for one purpose: putting a run
/// onto a card so the whole chain — card, station, readout, result — can be rehearsed with
/// real hardware and nobody running anywhere. See `SiReader::write_punch`.
///
/// A card keeps twelve-hour times: the seconds are `0..43200` and a flag says which half
/// of the day. So a punch at 17:24 is stored as 5:24 with the flag set, and the day-of-week
/// counter beside it is what a multi-day event uses to tell Saturday's punch from Sunday's.
pub fn encode_punch(code: u16, time_of_day: u32, day_of_week: u8) -> [u8; 4] {
    let seconds = time_of_day % 86_400;
    let pm = seconds >= HALF_DAY;
    let half = if pm { seconds - HALF_DAY } else { seconds };

    // TD: the PM bit, the day counter, and the two high bits of a control code above 255.
    let td = (pm as u8)
        | ((day_of_week & 0x07) << 1)
        | (((code >> 8) & 0x03) as u8) << 6;

    [td, (code & 0xFF) as u8, (half >> 8) as u8, (half & 0xFF) as u8]
}

/// Where a punch lives on the card, as a byte offset from the start of it.
///
/// `None` when this family has nowhere to put a punch with that index — the card being
/// full, which is a thing to tell somebody rather than a mistake.
pub fn punch_offset(family: CardFamily, index: usize) -> Option<usize> {
    let layout = layout(family)?;
    layout.runs.iter().find_map(|&(block, offset, capacity, from)| {
        (index >= from && index < from + capacity)
            .then(|| block as usize * BLOCK_LEN + offset + (index - from) * RECORD)
    })
}

/// How many control punches a card can be told it holds.
pub fn punch_limit(family: CardFamily) -> usize {
    layout(family).map(|l| l.capacity).unwrap_or(0)
}

/// The four bytes holding the punch count, with the count and its reserve pointer set.
///
/// A card is written four bytes at a time, so putting a new count on one means writing
/// the bytes *beside* it too — which is why this takes the word as the card currently has
/// it and gives back the same word with two bytes moved. Everything else in it is the
/// card's own and travels through untouched.
///
/// Returns the byte offset of that word and its new contents.
pub fn count_word(family: CardFamily, current: [u8; 4], punches: usize) -> Option<(usize, [u8; 4])> {
    let layout = layout(family)?;
    let word_at = layout.punch_count - layout.punch_count % RECORD;
    let count = u8::try_from(punches.min(layout.capacity)).ok()?;

    let mut word = current;
    word[layout.punch_count - word_at] = count;
    // The reserve pointer, if it shares this word — it does on every family here, and a
    // card whose two pointers disagree is one SPORTident's own software calls possibly
    // wrong. Which direction it goes is the card's business, not ours.
    if layout.reserve >= word_at && layout.reserve < word_at + RECORD {
        let reserve = i16::from(count) + layout.reserve_offset;
        word[layout.reserve - word_at] = reserve.clamp(0, 255) as u8;
    }
    Some((word_at, word))
}

/// The four bytes a card write must address, for a byte offset that is one of them.
pub fn word_at(offset: usize) -> usize {
    offset - offset % RECORD
}

// --- SI-Card 5 ------------------------------------------------------------
// Offsets into the 128-byte SI5 readout image.
const SI5_CN1: usize = 0x04;
const SI5_CN0: usize = 0x05;
const SI5_CN2: usize = 0x06;
const SI5_START: usize = 0x13; // 2 bytes, time only
const SI5_FINISH: usize = 0x15;
const SI5_CHECK: usize = 0x19;
const SI5_NUM_PUNCHES: usize = 0x17; // stored count + 1; 0xEE/0xFF mean none
/// First byte of the punch area. Six 16-byte pages, `0x20..=0x7F`.
const SI5_PUNCH_BASE: usize = 0x20;
/// Punches that carry a time. Beyond these the card keeps codes alone — see below.
const SI5_TIMED_PUNCHES: usize = 30;
/// Everything an SI5 can hold: 30 timed, then 6 more as bare codes.
const SI5_MAX_PUNCHES: usize = 36;
/// Bytes in a page, and the timed records that fit in one after its header byte.
const SI5_PAGE: usize = 16;
const SI5_PER_PAGE: usize = 5;

/// Where timed control punch `i` starts.
///
/// **The punch area is not contiguous, and reading it as if it were is wrong from the
/// first punch on.** An SI5 divides `0x20..=0x7F` into six 16-byte pages, and each page
/// spends its *first* byte on something else, leaving fifteen — five 3-byte records of
/// `[CN, TH, TL]`. So punch 0 is at `0x21`, punch 4 ends at `0x2F`, and punch 5 begins at
/// `0x31`, having stepped over `0x30`. `SPORTident.Communication` writes the same sum as
/// `i * 3 + 33 + i / 5`.
///
/// The six skipped header bytes are not padding: they are punches 31..=36, each a
/// **1-byte record with no time at all** ([`si5_overflow_punch_at`]). A card that full is
/// rare and the layout is what makes it possible — which is why the first byte of every
/// page is reserved rather than the last.
fn si5_punch_at(i: usize) -> usize {
    SI5_PUNCH_BASE + 1 + i * 3 + i / SI5_PER_PAGE
}

/// Where control punch `SI5_TIMED_PUNCHES + j` sits: the header byte of page `j`.
fn si5_overflow_punch_at(j: usize) -> usize {
    SI5_PUNCH_BASE + j * SI5_PAGE
}

/// Is a slot one of the three fillers an SI5 leaves in an unused record?
///
/// `SPORTident.Communication._isEmptyRecord`: all zero, all `0xEE` (erased) or all `0xFF`
/// (never written). Every byte must agree, which is what keeps a control code of 238 or
/// 255 from erasing its own punch.
fn si5_is_empty(rec: &[u8]) -> bool {
    !rec.is_empty()
        && (rec.iter().all(|&b| b == 0x00)
            || rec.iter().all(|&b| b == 0xEE)
            || rec.iter().all(|&b| b == 0xFF))
}

/// SI5 stores no PM bit or day; a 2-byte time slot decodes straight to seconds.
///
/// Used for the start, finish and check slots, which are whole records of their own — so
/// an empty one is empty by [`si5_is_empty`], including the all-zero case that a punch's
/// time bytes would read as midnight.
fn si5_time(image: &[u8], at: usize) -> Option<u32> {
    let slot = image.get(at..at + 2)?;
    if si5_is_empty(slot) {
        return None;
    }
    Some(be16(slot[0], slot[1]) as u32 % 86_400)
}

/// The time half of a 3-byte punch record, which is empty only when it is `FF FF`.
///
/// Narrower than [`si5_time`] on purpose: here the code byte has already said there is a
/// punch, so `00 00` is a time and not an absent record.
fn si5_punch_time(rec: &[u8]) -> Option<u32> {
    if rec[1] == 0xFF && rec[2] == 0xFF {
        return None;
    }
    Some(be16(rec[1], rec[2]) as u32 % 86_400)
}

/// One block, as a station returns it.
pub const BLOCK_LEN: usize = 128;
/// A punch record is four bytes on every card that is read in blocks.
const RECORD: usize = 4;

/// Where one family keeps the things a readout needs.
///
/// SPORTident's own reader has a parser per family and they differ in two ways only:
/// which byte of block 0 holds what, and where the control punches are. Both are data,
/// so they are written as data here — one table to check against theirs, rather than
/// four functions that drifted apart one card at a time.
struct Layout {
    /// The four bytes of the card number, in block 0.
    siid: usize,
    /// How many control punches were written. `0xEE`/`0xFF` mean none.
    punch_count: usize,
    clear: usize,
    check: usize,
    start: usize,
    finish: usize,
    /// The pointer the card keeps *beside* the count, and what it holds relative to it.
    ///
    /// Not a detail worth unifying, because the cards do not agree and each one's firmware
    /// is the authority on its own: an SI8-or-later keeps it at byte 20, one **below** the
    /// count; an SI6 keeps it at byte 19, one **above**. `SPORTident.Communication` warns
    /// on both when they disagree — "card contents could possibly be wrong" — which is
    /// what a card written by something that did not know this looks like afterwards.
    reserve: usize,
    reserve_offset: i16,
    /// The most control punches this family can hold, whatever its pointer claims. A
    /// byte can say 200; the card cannot, and reading the difference means reading
    /// filler as punches.
    capacity: usize,
    /// Where the controls are: `(block, offset in it, how many fit, the index of the
    /// first one)`. The last field is what makes an SI6 work — its blocks are not in
    /// punch order, and blocks 6 and 7 hold the *first* sixty-four.
    runs: &'static [(u8, usize, usize, usize)],
}

/// The layout of a family, or `None` for one that is not read in blocks.
fn layout(family: CardFamily) -> Option<Layout> {
    // SI8, SI9, pCard, ComCardUp, SI10, SI11 and SIAC share every offset in block 0;
    // SPORTident parses them in two functions that read the same bytes.
    let card_x = |capacity, runs| Layout {
        siid: 24,
        punch_count: 22,
        // One record, which SPORTident reads as both the clear and the check.
        clear: 8,
        check: 8,
        start: 12,
        finish: 16,
        reserve: 20,
        reserve_offset: -1,
        capacity,
        runs,
    };
    Some(match family {
        CardFamily::Si9 => card_x(50, &[(0, 56, 18, 0), (1, 0, 32, 18)]),
        CardFamily::Si8 => card_x(30, &[(1, 8, 30, 0)]),
        CardFamily::PCard => card_x(20, &[(1, 48, 20, 0)]),
        CardFamily::Si10 | CardFamily::Si11 | CardFamily::Siac => card_x(
            128,
            &[(4, 0, 32, 0), (5, 0, 32, 32), (6, 0, 32, 64), (7, 0, 32, 96)],
        ),
        // An SI6 is laid out differently throughout, and its blocks are not in punch
        // order: 6 and 7 hold the first sixty-four punches and 2..5 everything after,
        // which is why runs carry the index they start at.
        CardFamily::Si6 => Layout {
            siid: 10,
            punch_count: 18,
            clear: 32,
            check: 28,
            start: 24,
            finish: 20,
            reserve: 19,
            reserve_offset: 1,
            capacity: 192,
            runs: &[
                (6, 0, 32, 0),
                (7, 0, 32, 32),
                (2, 0, 32, 64),
                (3, 0, 32, 96),
                (4, 0, 32, 128),
                (5, 0, 32, 160),
            ],
        },
        // SI5 is one image rather than blocks; tCard and fCard are neither.
        _ => return None,
    })
}

/// Whether this family can be read block by block at all.
pub fn is_block_readable(family: CardFamily) -> bool {
    layout(family).is_some()
}

/// The blocks that have to be fetched to read this card, header first.
///
/// The card says how many punches it holds before any of them are read, so a card with
/// six punches on it costs one block rather than five — worth having when somebody is
/// standing at the download tent holding it against the station.
pub fn blocks_to_read(family: CardFamily, punch_count: usize) -> Vec<u8> {
    let mut blocks = vec![0u8];
    let Some(layout) = layout(family) else { return blocks };
    for &(block, _, capacity, from) in layout.runs {
        // Empty when the punches stop before this run begins.
        if punch_count.saturating_sub(from).min(capacity) == 0 || block == 0 {
            continue;
        }
        blocks.push(block);
    }
    blocks
}

/// The number of control punches block 0 says the card holds.
pub fn card_punch_count(block0: &[u8], family: CardFamily) -> usize {
    let Some(layout) = layout(family) else { return 0 };
    let raw = match block0.get(layout.punch_count) {
        // Both are "nothing here": erased memory and a never-written byte.
        Some(&0xEE) | Some(&0xFF) | None => 0,
        Some(&n) => n as usize,
    };
    raw.min(layout.capacity)
}

/// The card number in block 0, which is what says which family this actually is.
pub fn card_number(block0: &[u8], family: CardFamily) -> u32 {
    let Some(layout) = layout(family) else { return 0 };
    block0
        .get(layout.siid..layout.siid + 4)
        .map(decode_si_number)
        .unwrap_or(0)
}

/// Assemble the blocks read off a card into the run written on it.
///
/// `blocks` is what came back, by block number; a missing one costs its punches and
/// nothing else, so a card lifted off halfway through still yields what was read. That
/// matters more than it sounds: a partial read with the right number and six of eleven
/// punches is a competitor to talk to, and an error is a competitor to find again.
///
/// `read_as` is the family the blocks were *requested* as, which is what says where to
/// find the number; from there the number decides the rest, because a series byte cannot
/// tell an SI10 from an SI11 from a SIAC and they are not laid out alike.
pub fn decode_blocks(blocks: &[(u8, Vec<u8>)], read_as: CardFamily) -> Option<SiCard> {
    let block0 = blocks.iter().find(|(n, _)| *n == 0).map(|(_, b)| b)?;
    if block0.len() < BLOCK_LEN {
        return None;
    }
    let number = card_number(block0, read_as);
    let family = match CardFamily::from_number(number) {
        // A number in none of SPORTident's ranges: keep reading it as what it answered
        // to rather than throwing the card away.
        CardFamily::Unknown => read_as,
        known => known,
    };
    let layout = layout(family)?;

    let mut card = SiCard::empty(number, family);
    card.clear = punch_at(block0, layout.clear, PunchKind::Clear);
    card.check = punch_at(block0, layout.check, PunchKind::Check);
    card.start = punch_at(block0, layout.start, PunchKind::Start);
    card.finish = punch_at(block0, layout.finish, PunchKind::Finish);
    // The same four bytes read twice on the SI8+ cards; keeping both would put one punch
    // in a readout under two names.
    if layout.clear == layout.check {
        card.clear = None;
    }

    let count = card_punch_count(block0, family);
    for &(block, offset, capacity, from) in layout.runs {
        let in_this_block = count.saturating_sub(from).min(capacity);
        if in_this_block == 0 {
            continue;
        }
        let Some((_, data)) = blocks.iter().find(|(n, _)| *n == block) else {
            // Not read — the card left the station early, or the station stopped
            // answering. Its punches are lost; the ones already collected are not.
            continue;
        };
        for i in 0..in_this_block {
            match punch_at(data, offset + i * RECORD, PunchKind::Control) {
                Some(punch) => card.punches.push(punch),
                // Filler inside the run: the pointer over-counted, which the cap only
                // bounds. Nothing further in this run is a punch either.
                None => break,
            }
        }
    }
    if family == CardFamily::Siac
        && let Some((_, block3)) = blocks.iter().find(|(n, _)| *n == SIAC_BATTERY_BLOCK)
    {
        card.battery = decode_siac_battery(block3);
    }
    Some(card)
}

/// The block a SIAC keeps its battery's state in.
pub const SIAC_BATTERY_BLOCK: u8 = 3;

/// The threshold SPORTident sets on a SIAC, for a reading that comes without the card's own.
pub const SIAC_LOW_MILLIVOLTS: u16 = 2_440;

/// A SIAC's battery from its block 3: the date it was fitted at 60–62 (years since 2000,
/// month, day), the last measured voltage at 71 and the card's low threshold at 84, each in
/// steps of 90 mV from 1.9 V, anything from 16 up meaning not measured.
pub fn decode_siac_battery(block3: &[u8]) -> Option<super::CardBattery> {
    if block3.len() < BLOCK_LEN {
        return None;
    }
    let volts = |b: u8| (b < 16).then(|| 1_900 + 90 * b as u16);
    let millivolts = volts(block3[71]);
    let low_millivolts = volts(block3[84]);
    let (y, m, d) = (block3[60], block3[61], block3[62]);
    let fitted = (y < 100 && (1..=12).contains(&m) && (1..=31).contains(&d)).then(|| [2000 + y as u16, m as u16, d as u16]);
    // At or below the card's threshold, or measured and not marked "battery good" (0xAA at 85).
    let low = matches!((millivolts, low_millivolts), (Some(v), Some(t)) if v <= t)
        || (millivolts.is_some() && block3[85] != 0xAA);
    Some(super::CardBattery { millivolts, low_millivolts, low, fitted })
}

/// One four-byte punch record at an offset, or `None` if it is filler or off the end.
fn punch_at(block: &[u8], at: usize, kind: PunchKind) -> Option<Punch> {
    let rec: [u8; 4] = block.get(at..at + RECORD)?.try_into().ok()?;
    // A record of all 0xFF is the never-written state of these blocks, beside the 0xEE
    // erased state `decode_punch` already knows.
    if rec == [0xFF, 0xFF, 0xFF, 0xFF] {
        return None;
    }
    decode_punch(rec, kind)
}

/// Decode a full 128-byte SI-Card 5 readout image.
pub fn decode_si5(image: &[u8]) -> SiCard {
    let number = if image.len() > SI5_CN2 {
        decode_si_number(&[image[SI5_CN2], image[SI5_CN1], image[SI5_CN0]])
    } else {
        0
    };

    let mut card = SiCard::empty(number, CardFamily::Si5);
    card.start = si5_time(image, SI5_START).map(|t| Punch::new(PunchKind::Start, 0, Some(t), None));
    card.finish = si5_time(image, SI5_FINISH).map(|t| Punch::new(PunchKind::Finish, 0, Some(t), None));
    card.check = si5_time(image, SI5_CHECK).map(|t| Punch::new(PunchKind::Check, 0, Some(t), None));

    // The stored count is one more than the punches written — except that an unwritten
    // card keeps `0xEE` or `0xFF` there, and subtracting one from those yields 237 or 254
    // punches out of a card that has none. That is not a rounding error in a number
    // nobody reads: it is 237 fabricated controls on somebody's run.
    let count = match image.get(SI5_NUM_PUNCHES) {
        None | Some(&0xEE) | Some(&0xFF) => 0,
        Some(&c) => (c.saturating_sub(1) as usize).min(SI5_MAX_PUNCHES),
    };

    for i in 0..count.min(SI5_TIMED_PUNCHES) {
        let base = si5_punch_at(i);
        let Some(rec) = image.get(base..base + 3) else {
            break;
        };
        if si5_is_empty(rec) {
            continue;
        }
        let time = si5_punch_time(rec);
        card.punches
            .push(Punch::new(PunchKind::Control, rec[0] as u16, time, None));
    }

    // Punches 31..=36, in the page header bytes: a code and nothing else. The count is
    // the only thing that says these exist, so they are read on its word alone — there is
    // no filler pattern to test against a single byte that is also a legal control code.
    for j in 0..count.saturating_sub(SI5_TIMED_PUNCHES) {
        let Some(&code) = image.get(si5_overflow_punch_at(j)) else {
            break;
        };
        card.punches
            .push(Punch::new(PunchKind::Control, code as u16, None, None));
    }

    card
}

// --- Writing a card's memory -------------------------------------------------

/// A card's memory as a station hands it over: an SI5's one image, or the blocks of every
/// other family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardMemory {
    pub si5: Option<Vec<u8>>,
    pub blocks: Vec<(u8, Vec<u8>)>,
}

/// The memory a station would read off a card holding `card` — the exact inverse of
/// [`decode_si5`] and [`decode_blocks`], to the limits of the card: an SI5 keeps twelve-hour
/// times and no day, and every family holds only so many punches.
///
/// For rehearsing a readout end to end with no card at all: what comes out is fed through the
/// same reading a real station's bytes go through (`plan::next_step`), so an invented run
/// costs the page what a real one does. Refused for a family that is not read (tCard, fCard,
/// a number in no range), or a run the card could not hold.
pub fn encode_card(card: &SiCard) -> Result<CardMemory, String> {
    let family = match CardFamily::from_number(card.number) {
        CardFamily::Unknown => return Err(format!("{} is in no card family's range", card.number)),
        known => known,
    };
    if family == CardFamily::Si5 {
        return encode_si5(card).map(|image| CardMemory { si5: Some(image), blocks: Vec::new() });
    }
    let layout = layout(family).ok_or_else(|| format!("a {family:?} is not read in blocks"))?;
    if card.punches.len() > layout.capacity {
        return Err(format!("a {family:?} holds {} punches, not {}", layout.capacity, card.punches.len()));
    }
    let mut block_numbers: Vec<u8> = std::iter::once(0).chain(layout.runs.iter().map(|r| r.0)).collect();
    block_numbers.sort_unstable();
    block_numbers.dedup();
    let mut blocks: Vec<(u8, Vec<u8>)> = block_numbers.iter().map(|&n| (n, vec![0xEE; BLOCK_LEN])).collect();
    let mut put = |offset: usize, bytes: &[u8]| {
        let (block, at) = ((offset / BLOCK_LEN) as u8, offset % BLOCK_LEN);
        if let Some((_, data)) = blocks.iter_mut().find(|(n, _)| *n == block) {
            data[at..at + bytes.len()].copy_from_slice(bytes);
        }
    };
    // The number: a series byte, then three. Which series is not read back — the number is.
    let n = card.number;
    put(layout.siid, &[0x0F, (n >> 16) as u8, (n >> 8) as u8, n as u8]);
    let record = |p: &Option<Punch>| p.as_ref().and_then(|p| Some(encode_punch(p.code, p.time_of_day?, p.day_of_week.unwrap_or(0))));
    for (at, punch) in [(layout.check, &card.check), (layout.start, &card.start), (layout.finish, &card.finish)] {
        if let Some(bytes) = record(punch) {
            put(at, &bytes);
        }
    }
    if layout.clear != layout.check
        && let Some(bytes) = record(&card.clear)
    {
        put(layout.clear, &bytes);
    }
    let count = card.punches.len();
    put(layout.punch_count, &[count as u8]);
    put(layout.reserve, &[(count as i16 + layout.reserve_offset).clamp(0, 255) as u8]);
    for (i, punch) in card.punches.iter().enumerate() {
        let time = punch.time_of_day.ok_or("a control punch with no time")?;
        let at = punch_offset(family, i).ok_or("a punch past the card's end")?;
        put(at, &encode_punch(punch.code, time, punch.day_of_week.unwrap_or(0)));
    }
    Ok(CardMemory { si5: None, blocks })
}

/// An SI5's 128-byte image.
fn encode_si5(card: &SiCard) -> Result<Vec<u8>, String> {
    if card.punches.len() > SI5_TIMED_PUNCHES {
        return Err(format!("an SI5 holds {SI5_TIMED_PUNCHES} timed punches, not {}", card.punches.len()));
    }
    let n = card.number;
    // The inverse of `decode_si_number`'s three rules.
    let (high, low16) = if n <= 65_000 {
        (1, n)
    } else if n <= 465_000 && n % 100_000 <= 65_000 {
        (n / 100_000, n % 100_000)
    } else {
        (n >> 16, n & 0xFFFF)
    };
    let mut image = vec![0xEE; BLOCK_LEN];
    image[SI5_CN2] = high as u8;
    image[SI5_CN1] = (low16 >> 8) as u8;
    image[SI5_CN0] = low16 as u8;
    // Twelve-hour seconds, which is all an SI5 keeps.
    let half = |t: u32| ((t % HALF_DAY) as u16).to_be_bytes();
    for (at, punch) in [(SI5_START, &card.start), (SI5_FINISH, &card.finish), (SI5_CHECK, &card.check)] {
        if let Some(t) = punch.as_ref().and_then(|p| p.time_of_day) {
            image[at..at + 2].copy_from_slice(&half(t));
        }
    }
    image[SI5_NUM_PUNCHES] = card.punches.len() as u8 + 1;
    for (i, punch) in card.punches.iter().enumerate() {
        if punch.code > 255 {
            return Err(format!("an SI5 keeps control codes up to 255, not {}", punch.code));
        }
        let time = punch.time_of_day.ok_or("a control punch with no time")?;
        let at = si5_punch_at(i);
        image[at] = punch.code as u8;
        image[at + 1..at + 3].copy_from_slice(&half(time));
    }
    Ok(image)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_siac_battery_block_reads_its_voltage_threshold_and_date() {
        let mut block3 = vec![0xEE; BLOCK_LEN];
        block3[60..63].copy_from_slice(&[24, 3, 15]);
        block3[71] = 12; // 2.98 V
        block3[84] = 6; // 2.44 V
        block3[85] = 0xAA; // battery good
        let battery = decode_siac_battery(&block3).unwrap();
        assert_eq!(battery.millivolts, Some(2_980));
        assert_eq!(battery.low_millivolts, Some(2_440));
        assert!(!battery.low);
        assert_eq!(battery.fitted, Some([2024, 3, 15]));
        block3[71] = 0xEE;
        let unmeasured = decode_siac_battery(&block3).unwrap();
        assert_eq!(unmeasured.millivolts, None);
        assert!(!unmeasured.low);
    }

    /// Every family a station reads gives back, through the decoder, the run written onto it
    /// — SI5 to its twelve-hour clock.
    #[test]
    fn a_card_written_reads_back_as_itself() {
        let run = |number: u32, afternoon: bool| {
            let base = if afternoon { 50_000 } else { 36_000 };
            let mut card = SiCard::empty(number, CardFamily::from_number(number));
            card.check = Some(Punch::new(PunchKind::Check, 0, Some(base - 300), Some(1)));
            card.start = Some(Punch::new(PunchKind::Start, 0, Some(base), Some(1)));
            card.finish = Some(Punch::new(PunchKind::Finish, 0, Some(base + 2_400), Some(1)));
            card.punches = (0..40)
                .map(|i| Punch::new(PunchKind::Control, 31 + i as u16, Some(base + 60 * (i + 1)), Some(1)))
                .collect();
            card
        };
        for number in [8_123_456, 9_100_200, 7_700_100, 2_100_300, 1_200_400, 4_100_100, 600_123] {
            let mut card = run(number, true);
            card.punches.truncate(punch_limit(card.family).min(40));
            let memory = encode_card(&card).unwrap();
            let read_as = if card.family == CardFamily::Si6 { CardFamily::Si6 } else { CardFamily::Si8 };
            let back = decode_blocks(&memory.blocks, read_as).unwrap();
            assert_eq!(back, card, "{number}");
        }
        for number in [881, 212_345, 465_000] {
            let mut card = run(number, false);
            card.punches.truncate(SI5_TIMED_PUNCHES);
            let image = encode_card(&card).unwrap().si5.unwrap();
            let back = decode_si5(&image);
            assert_eq!(back.number, number);
            assert_eq!(back.start.unwrap().time_of_day, card.start.unwrap().time_of_day);
            assert_eq!(back.punches.len(), card.punches.len());
            assert!(back.punches.iter().zip(&card.punches).all(|(a, b)| a.code == b.code && a.time_of_day == b.time_of_day));
        }
        assert!(encode_card(&SiCard::empty(6_100_000, CardFamily::TCard)).is_err());
    }

    use super::*;

    #[test]
    fn si5_number_special_cases() {
        // A 1 in the high byte is a marker, not a digit: the number is the low 16 bits.
        assert_eq!(decode_si_number(&[0x01, 0x10, 0x20]), 0x10 * 256 + 0x20);
        // Below 7 it *is* the leading digit, in hundreds of thousands.
        assert_eq!(decode_si_number(&[0x03, 0x00, 0x05]), 3 * 100_000 + 5);
        // The R and U series keep their digits and lose their letter (`R05000`).
        assert_eq!(decode_si_number(&[82, 0x13, 0x88]), 5_000);
    }

    #[test]
    fn si_number_4byte() {
        assert_eq!(decode_si_number(&[0x00, 0x1E, 0x84, 0x80]), 2_000_000);
    }

    /// Off a station, from the card that found this: the insert frame carries the family
    /// in the first byte and the removal frame carries a zero there, so reading four
    /// bytes as one number reported the same card as 259,638,651 and 7,980,411 — the
    /// second of which is the number printed on it.
    #[test]
    fn the_family_byte_is_not_part_of_the_number() {
        let inserted = [0x0F, 0x79, 0xC5, 0x7B];
        let removed = [0x00, 0x79, 0xC5, 0x7B];
        assert_eq!(decode_si_number(&inserted), 7_980_411);
        assert_eq!(decode_si_number(&removed), 7_980_411);
        // And it is an SI10 — the 0x0F says only "one of SI10, SI11, SIAC".
        assert_eq!(CardFamily::from_number(7_980_411), CardFamily::Si10);
        assert_eq!(CardFamily::from_series(0x0F), Some(CardFamily::Si10));
    }

    /// The boundaries of SPORTident's own table, where an off-by-a-million lived: 7M is
    /// an SI10, 9M an SI11, 8M a SIAC, and 6M a tCard rather than any of them.
    #[test]
    fn families_come_from_the_documented_ranges() {
        for (number, family) in [
            (65_000, CardFamily::Si5),
            (200_001, CardFamily::Si5),
            (500_000, CardFamily::Si6),
            (1_000_000, CardFamily::Si9),
            (2_000_000, CardFamily::Si8),
            (3_500_000, CardFamily::Si5),
            (4_000_000, CardFamily::PCard),
            (6_000_000, CardFamily::TCard),
            (7_999_999, CardFamily::Si10),
            (8_000_000, CardFamily::Siac),
            (9_000_000, CardFamily::Si11),
            (14_000_000, CardFamily::FCard),
            // A gap in the table stays a gap.
            (100_000, CardFamily::Unknown),
        ] {
            assert_eq!(CardFamily::from_number(number), family, "number {number}");
        }
    }

    /// A block 0 as an SI10 lays it out, with a punch count and the three specials.
    fn si10_block0(punches: u8) -> Vec<u8> {
        let mut block = vec![0xEE; 128];
        block[22] = punches;
        // 7,980,411 — an SI10, and the card this was written against.
        block[24..28].copy_from_slice(&[0x0F, 0x79, 0xC5, 0x7B]);
        // check at 8, start at 12, finish at 16: [TD, code, TH, TL].
        block[8..12].copy_from_slice(&[0x00, 0x00, 0x10, 0x00]);
        block[12..16].copy_from_slice(&[0x00, 0x00, 0x20, 0x00]);
        block[16..20].copy_from_slice(&[0x00, 0x00, 0x30, 0x00]);
        block
    }

    #[test]
    fn a_card_reads_its_number_family_and_specials_from_block_0() {
        let card = decode_blocks(&[(0, si10_block0(0))], CardFamily::Si10).expect("a card");
        assert_eq!(card.number, 7_980_411);
        assert_eq!(card.family, CardFamily::Si10);
        assert_eq!(card.start.unwrap().time_of_day, Some(0x2000));
        assert_eq!(card.finish.unwrap().time_of_day, Some(0x3000));
        assert!(card.punches.is_empty());
    }

    #[test]
    fn control_punches_come_out_of_the_blocks_the_count_reaches_into() {
        // Thirty-four punches: all of block 4 and two of block 5.
        let mut block4 = vec![0xEE; 128];
        for i in 0..32 {
            block4[i * 4..i * 4 + 4].copy_from_slice(&[0x00, 31 + i as u8, 0x10, i as u8]);
        }
        let mut block5 = vec![0xEE; 128];
        for i in 0..2 {
            block5[i * 4..i * 4 + 4].copy_from_slice(&[0x00, 63 + i as u8, 0x20, i as u8]);
        }
        let card = decode_blocks(&[(0, si10_block0(34)), (4, block4), (5, block5)], CardFamily::Si10).expect("a card");
        assert_eq!(card.punches.len(), 34);
        assert_eq!(card.punches[0].code, 31);
        assert_eq!(card.punches[33].code, 64);

        // And only the blocks it needs are asked for: thirty-four punches is two.
        assert_eq!(blocks_to_read(CardFamily::Si10, 34), vec![0, 4, 5]);
        assert_eq!(blocks_to_read(CardFamily::Si10, 0), vec![0]);
        // An SI9 keeps its first eighteen in the header block, so nineteen needs one more.
        assert_eq!(blocks_to_read(CardFamily::Si9, 18), vec![0]);
        assert_eq!(blocks_to_read(CardFamily::Si9, 19), vec![0, 1]);
    }

    /// A card lifted off after the header: what was read is kept, and the number with it.
    #[test]
    fn a_read_that_stopped_early_keeps_what_it_got() {
        let card = decode_blocks(&[(0, si10_block0(34))], CardFamily::Si10).expect("a card");
        assert_eq!(card.number, 7_980_411);
        assert!(card.punches.is_empty());
    }

    /// An SI6 keeps everything somewhere else, and its blocks are not in punch order:
    /// 6 and 7 hold the first sixty-four, and only a card with more than that reaches
    /// into 2..5.
    #[test]
    fn an_si6_is_read_by_its_own_layout() {
        let mut block0 = vec![0xEE; 128];
        block0[18] = 3; // three control punches
        block0[10..14].copy_from_slice(&[0x00, 0x0D, 0x8E, 0x1F]); // 888,351 — the SI6 this was written against
        block0[24..28].copy_from_slice(&[0x00, 0x00, 0x20, 0x00]); // start
        block0[20..24].copy_from_slice(&[0x00, 0x00, 0x30, 0x00]); // finish
        let mut block6 = vec![0xEE; 128];
        for i in 0..3 {
            block6[i * 4..i * 4 + 4].copy_from_slice(&[0x00, 100 + i as u8, 0x25, i as u8]);
        }

        let card = decode_blocks(&[(0, block0), (6, block6)], CardFamily::Si6).expect("a card");
        assert_eq!(card.number, 888_351);
        assert_eq!(card.family, CardFamily::Si6);
        assert_eq!(card.start.unwrap().time_of_day, Some(0x2000));
        assert_eq!(card.finish.unwrap().time_of_day, Some(0x3000));
        assert_eq!(card.punches.len(), 3);
        assert_eq!(card.punches[0].code, 100);

        // Three punches is block 6 alone; sixty-five reaches block 2, which holds the
        // ones *after* the first sixty-four.
        assert_eq!(blocks_to_read(CardFamily::Si6, 3), vec![0, 6]);
        assert_eq!(blocks_to_read(CardFamily::Si6, 40), vec![0, 6, 7]);
        assert_eq!(blocks_to_read(CardFamily::Si6, 65), vec![0, 6, 7, 2]);
        assert_eq!(blocks_to_read(CardFamily::Si6, 0), vec![0]);
    }

    #[test]
    fn a_pointer_larger_than_the_card_is_capped() {
        // A byte can say 200; an SI10 holds 128, and an SI8 thirty.
        assert_eq!(card_punch_count(&si10_block0(200), CardFamily::Si10), 128);
        assert_eq!(card_punch_count(&si10_block0(200), CardFamily::Si8), 30);
        // Erased and never-written both mean none.
        assert_eq!(card_punch_count(&si10_block0(0xEE), CardFamily::Si10), 0);
        assert_eq!(card_punch_count(&si10_block0(0xFF), CardFamily::Si10), 0);
    }

    /// Everything written can be read back as what it was. This is the whole safety of
    /// writing to a card: the decoder is the one proven against a real station's frames,
    /// so an encoder that round-trips through it is writing what a station would.
    #[test]
    fn a_punch_survives_being_written_and_read_again() {
        for (code, time, dow) in [
            (31u16, 0u32, 0u8),
            (100, 12 * 3600 - 1, 3),  // the last second of the morning half
            (101, 12 * 3600, 3),      // and the first of the afternoon, which sets the flag
            (200, 17 * 3600 + 24 * 60 + 22, 3), // the start time off the card in hand
            (999, 23 * 3600 + 59 * 60 + 59, 6), // a code above 255, in its two spare bits
            (1023, 86_399, 7),
        ] {
            let record = encode_punch(code, time, dow);
            let back = decode_punch(record, PunchKind::Control).expect("a punch");
            assert_eq!(back.code, code, "code in {record:02X?}");
            assert_eq!(back.time_of_day, Some(time), "time in {record:02X?}");
            assert_eq!(back.day_of_week, Some(dow), "day in {record:02X?}");
        }
    }

    /// Where a punch is written is where the reader looks for it. Both come off the same
    /// table, so this asks the only question that matters: do writing and reading agree
    /// about where punch number `n` lives.
    #[test]
    fn a_punch_is_written_where_the_reader_looks_for_it() {
        for family in [CardFamily::Si10, CardFamily::Si9, CardFamily::Si8, CardFamily::Si6] {
            let limit = punch_limit(family);
            for index in [0, 1, 17, 18, 31, 32, 63, limit - 1] {
                let Some(at) = punch_offset(family, index) else { continue };
                // Every punch lands inside the card, on a word boundary, and — the part
                // that would ruin one — never in block 0's header, where the card number
                // and the counts live. An SI9's own punches start at byte 56, after them.
                assert_eq!(at % 4, 0, "{family:?} punch {index} is not word-aligned");
                assert!(at + 4 <= 8 * 128, "{family:?} punch {index} is off the card");
                assert!(at >= 56, "{family:?} punch {index} lands in the header at {at}");
            }
            // One past the end is the card being full, not an address to write at.
            assert_eq!(punch_offset(family, limit), None, "{family:?} overran its capacity");
        }

        // SI10/11/SIAC: blocks 4..7, one word each, starting at byte 512.
        assert_eq!(punch_offset(CardFamily::Si10, 0), Some(512));
        assert_eq!(punch_offset(CardFamily::Si10, 32), Some(640)); // into block 5
        assert_eq!(punch_offset(CardFamily::Si10, 127), Some(1020)); // the last word there is
        // An SI9 keeps eighteen in the header block after the personal data, then block 1.
        assert_eq!(punch_offset(CardFamily::Si9, 0), Some(56));
        assert_eq!(punch_offset(CardFamily::Si9, 18), Some(128));
        // An SI6's first sixty-four are in blocks 6 and 7, and only then does it use 2..5.
        assert_eq!(punch_offset(CardFamily::Si6, 0), Some(768));
        assert_eq!(punch_offset(CardFamily::Si6, 32), Some(896));
        assert_eq!(punch_offset(CardFamily::Si6, 64), Some(256));
    }

    /// The count, and the pointer the card keeps beside it — which the two families
    /// disagree about in both position and direction. Getting this wrong does not lose a
    /// punch; it produces a card SPORTident's own software calls "possibly wrong".
    #[test]
    fn the_count_and_its_reserve_pointer_follow_the_family() {
        // SI8+: count at 22, reserve at 20 and one *below* it. The word is bytes 20..24,
        // and bytes 21 and 23 are the card's own — they come through untouched.
        let (at, word) = count_word(CardFamily::Si10, [0xAA, 0xBB, 0xCC, 0xDD], 14).unwrap();
        assert_eq!(at, 20);
        assert_eq!(word, [13, 0xBB, 14, 0xDD]);

        // SI6: count at 18, reserve at 19 and one *above* it. The word is bytes 16..20.
        let (at, word) = count_word(CardFamily::Si6, [0x11, 0x22, 0x33, 0x44], 14).unwrap();
        assert_eq!(at, 16);
        assert_eq!(word, [0x11, 0x22, 14, 15]);

        // An empty card is written as zero punches with a reserve that does not underflow.
        let (_, word) = count_word(CardFamily::Si10, [0; 4], 0).unwrap();
        assert_eq!(word[0], 0, "the reserve went below zero");
        // And a count is never written above what the card can hold.
        let (_, word) = count_word(CardFamily::Si10, [0; 4], 500).unwrap();
        assert_eq!(word[2], 128);
    }

    #[test]
    fn punch_pm_bit_and_code() {
        // PM set -> +12h; code high bits from TD bits 6..7.
        let p = decode_punch([0xC1, 0x05, 0x00, 0x10], PunchKind::Control).unwrap();
        assert_eq!(p.code, 0x05 + (3 << 8));
        assert_eq!(p.time_of_day, Some(0x10 + HALF_DAY));
    }

    #[test]
    fn empty_punch_is_none() {
        assert!(decode_punch([0xEE; 4], PunchKind::Control).is_none());
        assert!(decode_punch([0; 4], PunchKind::Control).is_none());
    }

    #[test]
    fn si5_full_image() {
        let mut img = vec![0xEEu8; 128];
        // number = series 1 -> 0x0102 = 258
        img[SI5_CN2] = 0x01;
        img[SI5_CN1] = 0x01;
        img[SI5_CN0] = 0x02;
        // start = 100s, finish = 200s
        img[SI5_START] = 0x00;
        img[SI5_START + 1] = 100;
        img[SI5_FINISH] = 0x00;
        img[SI5_FINISH + 1] = 200;
        // two punches (stored count = 3)
        img[SI5_NUM_PUNCHES] = 3;
        write_si5_punch(&mut img, 0, 31, 50);
        write_si5_punch(&mut img, 1, 32, 60);

        let card = decode_si5(&img);
        assert_eq!(card.number, 258);
        assert_eq!(card.family, CardFamily::Si5);
        assert_eq!(card.start.unwrap().time_of_day, Some(100));
        assert_eq!(card.finish.unwrap().time_of_day, Some(200));
        assert_eq!(card.punches.len(), 2);
        assert_eq!(card.punches[0].code, 31);
        assert_eq!(card.punches[0].time_of_day, Some(50));
        assert_eq!(card.punches[1].code, 32);
    }

    /// Put timed punch `i` where the card would.
    fn write_si5_punch(img: &mut [u8], i: usize, code: u8, time: u16) {
        let at = si5_punch_at(i);
        img[at] = code;
        img[at + 1] = (time >> 8) as u8;
        img[at + 2] = time as u8;
    }

    /// The punch area is six pages of fifteen usable bytes, not ninety contiguous ones.
    /// Reading it as contiguous puts every punch from the sixth on into the wrong slot and
    /// starts the first one a byte early — off by a whole record before the card is full.
    #[test]
    fn si5_punches_step_over_every_page_header() {
        assert_eq!(si5_punch_at(0), 0x21);
        assert_eq!(si5_punch_at(4), 0x2D); // last of page 0, ending at 0x2F
        assert_eq!(si5_punch_at(5), 0x31); // page 1, having skipped 0x30
        assert_eq!(si5_punch_at(29), 0x7D); // the last one ends on the last byte, 0x7F

        // No timed record straddles a page boundary or lands on a header byte.
        for i in 0..SI5_TIMED_PUNCHES {
            let at = si5_punch_at(i);
            assert_ne!(at % SI5_PAGE, 0, "punch {i} sits on a page header");
            assert_eq!(
                at / SI5_PAGE,
                (at + 2) / SI5_PAGE,
                "punch {i} crosses a page"
            );
            assert!(at + 3 <= 128, "punch {i} runs off the card");
        }

        // The headers are the six code-only slots, in page order.
        for j in 0..6 {
            assert_eq!(si5_overflow_punch_at(j), SI5_PUNCH_BASE + j * SI5_PAGE);
        }
    }

    /// An unused card keeps `0xEE` (or `0xFF`) in the count byte. Subtracting one from
    /// that is 237 punches invented out of a card nobody has run with.
    #[test]
    fn si5_unwritten_count_is_no_punches() {
        for filler in [0xEEu8, 0xFF] {
            let mut img = vec![filler; 128];
            img[SI5_CN2] = 0x01;
            img[SI5_CN1] = 0x01;
            img[SI5_CN0] = 0x02;
            img[SI5_NUM_PUNCHES] = filler;

            let card = decode_si5(&img);
            assert_eq!(card.number, 258);
            assert!(
                card.punches.is_empty(),
                "filler {filler:#x} invented punches"
            );
            assert!(card.start.is_none() && card.finish.is_none() && card.check.is_none());
        }

        // An all-zero image is the other filler, and means nothing was written either.
        let card = decode_si5(&vec![0u8; 128]);
        assert!(card.punches.is_empty());
        assert!(card.start.is_none() && card.finish.is_none() && card.check.is_none());
    }

    /// Past thirty the card keeps codes with no time, in the bytes the timed records
    /// stepped over. A card can hold thirty-six and the count is capped there.
    #[test]
    fn si5_holds_thirty_six_punches_the_last_six_untimed() {
        let mut img = vec![0xEEu8; 128];
        img[SI5_NUM_PUNCHES] = 37; // stored count is one more than written
        for i in 0..SI5_TIMED_PUNCHES {
            write_si5_punch(&mut img, i, 31 + i as u8, 1000 + i as u16);
        }
        for j in 0..6 {
            img[si5_overflow_punch_at(j)] = 200 + j as u8;
        }

        let card = decode_si5(&img);
        assert_eq!(card.punches.len(), SI5_MAX_PUNCHES);
        assert_eq!(card.punches[0].code, 31);
        assert_eq!(card.punches[0].time_of_day, Some(1000));
        assert_eq!(card.punches[29].code, 60);
        assert_eq!(card.punches[29].time_of_day, Some(1029));
        assert_eq!(card.punches[30].code, 200);
        assert_eq!(card.punches[30].time_of_day, None);
        assert_eq!(card.punches[35].code, 205);

        // A count larger than the card can hold is the card's, not a length to trust.
        img[SI5_NUM_PUNCHES] = 0xFE;
        assert_eq!(decode_si5(&img).punches.len(), SI5_MAX_PUNCHES);
    }

    /// 238 and 255 are legal control codes, so a record is only empty when *every* byte
    /// carries the same filler — which is the rule SPORTident's own reader applies.
    #[test]
    fn si5_filler_needs_the_whole_record() {
        let mut img = vec![0xEEu8; 128];
        img[SI5_NUM_PUNCHES] = 4;
        write_si5_punch(&mut img, 0, 0xEE, 120); // control 238, a real punch
        write_si5_punch(&mut img, 1, 0xFF, 130); // control 255, likewise
        // Punch 2 is left as the card's own 0xEE filler and is not a punch at all.

        let card = decode_si5(&img);
        assert_eq!(card.punches.len(), 2);
        assert_eq!(card.punches[0].code, 238);
        assert_eq!(card.punches[0].time_of_day, Some(120));
        assert_eq!(card.punches[1].code, 255);
        assert_eq!(card.punches[1].time_of_day, Some(130));
    }
}
