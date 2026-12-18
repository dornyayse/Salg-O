//! Punches as a station keeps them: in its backup memory, and as it sends them by itself
//! (autosend, `TransmitRecord`). Pure decoding, tested from bytes.
//!
//! A control, start or finish station writes one 8-byte record per punch into its backup
//! memory — card number, the date and half of the day, the time, a sub-second byte — and a
//! station in autosend sends each punch as it happens. Both are what a race secretary needs
//! when a card says a control was missed and the runner says it was not.

use serde::Serialize;

use super::system_data::StationInfo;
use crate::card::decode_si_number;

/// Where the punch records start in a station's memory.
pub const BACKUP_START: u32 = 256;
/// How much is asked for at once: sixteen 8-byte records.
pub const BACKUP_BLOCK: u8 = 128;
/// One record in the extended protocol.
pub const RECORD_LEN: usize = 8;
/// One record in the legacy protocol, read twenty to a block.
pub const LEGACY_RECORD_LEN: usize = 6;
pub const LEGACY_BLOCK: u8 = 120;

/// One punch, from a station's memory or as it sent it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StationPunch {
    pub card: u32,
    /// The station's code number.
    pub code: u16,
    /// Seconds since midnight.
    pub time_of_day: u32,
    /// 0 Sunday … 6 Saturday, when known.
    pub day_of_week: Option<u8>,
    /// `[year, month, day]`, which a backup record carries and a sent punch does not.
    pub date: Option<[u16; 3]>,
    /// Sub-second part, from a station in sprint mode; absent when it carries none.
    pub millis: Option<u16>,
}

/// A punch a station in autosend sent by itself: `CN1 CN0 SI3 SI2 SI1 SI0 TD TH TL TSS MEM2
/// MEM1 MEM0`. `None` for anything shorter or a record of filler.
pub fn decode_transmitted(data: &[u8]) -> Option<StationPunch> {
    if data.len() < 10 {
        return None;
    }
    let code = (((data[0] & 0x01) as u16) << 8) | data[1] as u16;
    let card = decode_si_number(&data[2..6]);
    let td = data[6];
    let half = u16::from_be_bytes([data[7], data[8]]) as u32;
    if card == 0 || half == 0xFFFF {
        return None;
    }
    let pm = (td & 0x01) as u32;
    let day = (td >> 1) & 0x07;
    Some(StationPunch {
        card,
        code,
        time_of_day: (half + 43_200 * pm) % 86_400,
        day_of_week: (day < 7).then_some(day),
        date: None,
        millis: (data[9] != 0).then(|| (data[9] as u32 * 1000 / 256) as u16),
    })
}

/// One 8-byte backup record of a station whose code is `code`: `SI2 SI1 SI0 DATE1 DATE0 TH TL
/// MS`, the date word holding the year since 2000 (6 bits), month (4), day (5) and the
/// afternoon bit. `None` for erased memory.
pub fn decode_backup_record(record: &[u8], code: u16) -> Option<StationPunch> {
    if record.len() < RECORD_LEN || record.iter().all(|&b| b == 0xFF) {
        return None;
    }
    let card = decode_si_number(&record[0..3]);
    let word = u16::from_be_bytes([record[3], record[4]]);
    let half = u16::from_be_bytes([record[5], record[6]]) as u32;
    if card == 0 || half == 0xFFFF {
        return None;
    }
    let year = 2000 + ((word >> 10) & 0x3F);
    let month = ((word >> 6) & 0x0F).clamp(1, 12);
    let day = ((word >> 1) & 0x1F).clamp(1, 31);
    let pm = (word & 0x01) as u32;
    Some(StationPunch {
        card,
        code,
        time_of_day: (half + 43_200 * pm) % 86_400,
        day_of_week: Some(day_of_week(year, month, day)),
        date: Some([year, month, day]),
        millis: (record[7] != 0).then(|| (record[7] as u32 * 1000 / 256) as u16),
    })
}

/// One 6-byte record of a station on the legacy protocol: `SI1 SI0 TH TL TD SI2` — the card's
/// top byte last, the half-of-day and day of the week in `TD`, and no date.
pub fn decode_legacy_record(record: &[u8], code: u16) -> Option<StationPunch> {
    if record.len() < LEGACY_RECORD_LEN || record.iter().all(|&b| b == 0xFF) {
        return None;
    }
    let card = decode_si_number(&[record[5], record[0], record[1]]);
    let half = u16::from_be_bytes([record[2], record[3]]) as u32;
    let td = record[4];
    if card == 0 || half == 0xFFFF {
        return None;
    }
    let day = (td >> 1) & 0x07;
    Some(StationPunch {
        card,
        code,
        time_of_day: (half + 43_200 * (td & 0x01) as u32) % 86_400,
        day_of_week: (day < 7).then_some(day),
        date: None,
        millis: None,
    })
}

/// Every record in a run of a legacy-protocol station's memory, in order.
pub fn decode_legacy_block(data: &[u8], code: u16) -> Vec<StationPunch> {
    data.chunks_exact(LEGACY_RECORD_LEN).filter_map(|record| decode_legacy_record(record, code)).collect()
}

/// Every punch record in a run of backup memory, in order.
pub fn decode_backup_block(data: &[u8], code: u16) -> Vec<StationPunch> {
    data.chunks_exact(RECORD_LEN).filter_map(|record| decode_backup_record(record, code)).collect()
}

/// The parts of memory to read, oldest first, as `[start, end)` address ranges: from the start
/// to the pointer, or — once a station that keeps going has filled its memory and wrapped — from
/// the pointer to the end and then from the start to the pointer.
pub fn backup_ranges(info: &StationInfo) -> Vec<(u32, u32)> {
    let size = info.backup_kb as u32 * 1024;
    let pointer = info.backup_pointer.min(size.max(BACKUP_START));
    if info.backup_wrapped && !info.stop_if_backup_full && size > BACKUP_START {
        vec![(pointer, size), (BACKUP_START, pointer)].into_iter().filter(|(a, b)| b > a).collect()
    } else if pointer > BACKUP_START {
        vec![(BACKUP_START, pointer)]
    } else {
        Vec::new()
    }
}

/// Sakamoto's method; 0 is Sunday.
fn day_of_week(year: u16, month: u16, day: u16) -> u8 {
    const T: [u16; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    ((y + y / 4 - y / 100 + y / 400 + T[(month - 1) as usize] + day) % 7) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_punch_decodes_card_code_and_afternoon_time() {
        // Code 31, card 2,000,123 (an SI8), Saturday afternoon, 14:05:07.500.
        let half = (2 * 3600 + 5 * 60 + 7) as u16;
        let data = [0x00, 31, 0x02, 0x1E, 0x84, 0xFB, (6 << 1) | 1, (half >> 8) as u8, half as u8, 128, 0, 0, 1];
        let punch = decode_transmitted(&data).unwrap();
        assert_eq!(punch.card, 2_000_123);
        assert_eq!(punch.code, 31);
        assert_eq!(punch.time_of_day, 14 * 3600 + 5 * 60 + 7);
        assert_eq!(punch.day_of_week, Some(6));
        assert_eq!(punch.millis, Some(500));
    }

    #[test]
    fn a_backup_record_carries_its_date() {
        // Card 8,123,457 (a SIAC), 2026-12-04 morning, 09:30:00.
        let word: u16 = (26 << 10) | (12 << 6) | (4 << 1);
        let half = (9 * 3600 + 30 * 60) as u16;
        let record = [0x7B, 0xF4, 0x41, (word >> 8) as u8, word as u8, (half >> 8) as u8, half as u8, 0];
        let punch = decode_backup_record(&record, 45).unwrap();
        assert_eq!(punch.card, 8_123_457);
        assert_eq!(punch.code, 45);
        assert_eq!(punch.date, Some([2026, 12, 4]));
        assert_eq!(punch.day_of_week, Some(5), "4 December 2026 is a Friday");
        assert_eq!(punch.time_of_day, 9 * 3600 + 30 * 60);
        assert_eq!(punch.millis, None);
        assert!(decode_backup_record(&[0xFF; 8], 45).is_none());
    }

    #[test]
    fn a_block_skips_erased_records() {
        let word: u16 = (26 << 10) | (12 << 6) | (4 << 1) | 1;
        let mut block = vec![0xFF; 128];
        block[..8].copy_from_slice(&[0x1E, 0x8C, 0xDB, (word >> 8) as u8, word as u8, 0x00, 0x3C, 0]);
        let punches = decode_backup_block(&block, 31);
        assert_eq!(punches.len(), 1);
        assert_eq!(punches[0].time_of_day, 12 * 3600 + 60);
    }

    #[test]
    fn memory_is_read_from_the_start_or_round_from_the_pointer() {
        let mut m = vec![0u8; 128];
        m[5..8].copy_from_slice(b"656");
        m[11] = 145;
        m[12] = 152;
        m[13] = 128; // 128 KiB
        m[28..30].copy_from_slice(&[0, 0]);
        m[33..35].copy_from_slice(&[0x08, 0x00]); // pointer 2048
        m[116] = 0x05;
        let info = StationInfo::parse(&m).unwrap();
        assert_eq!(info.backup_pointer, 2048);
        assert_eq!(backup_ranges(&info), vec![(256, 2048)]);
        m[61] = 1; // full and gone round
        let info = StationInfo::parse(&m).unwrap();
        assert_eq!(backup_ranges(&info), vec![(2048, 131_072), (256, 2048)]);
        m[116] |= 0x20; // stops when full instead
        let info = StationInfo::parse(&m).unwrap();
        assert_eq!(backup_ranges(&info), vec![(256, 2048)]);
    }

    #[test]
    fn a_legacy_record_has_its_card_top_byte_last() {
        // Card 2,000,123 = 1E 84 FB; Tuesday afternoon 13:00:10.
        let half = (3600 + 10) as u16;
        let record = [0x84, 0xFB, (half >> 8) as u8, half as u8, (2 << 1) | 1, 0x1E];
        let punch = decode_legacy_record(&record, 33).unwrap();
        assert_eq!((punch.card, punch.code, punch.time_of_day, punch.day_of_week), (2_000_123, 33, 13 * 3600 + 10, Some(2)));
        assert!(decode_legacy_record(&[0xFF; 6], 33).is_none());
    }
}
