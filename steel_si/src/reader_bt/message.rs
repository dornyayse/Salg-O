//! The Reader BT's messages: what a client writes ([`Request`]) and what the reader notifies
//! ([`Message`]), payloads after the 4-byte header ([`wire`](super::wire)).

use serde::{Deserialize, Serialize};

use super::gatt::Characteristic;
use crate::card::{CardFamily, Punch, PunchKind, SiCard};
use crate::error::{Error, Result};

const DAY_MS: u32 = 86_400_000;
const WEEK_MS: u32 = 7 * DAY_MS;

pub mod id {
    pub const SET_TO_SLEEP_MODE: u16 = 0x0101;
    pub const READ_ALL_SETTINGS: u16 = 0x010C;
    pub const WRITE_ALL_SETTINGS: u16 = 0x010D;
    pub const READ_DEVICE_INFO: u16 = 0x010E;
    pub const SET_AUTOSEND: u16 = 0x010F;
    pub const READ_AUTOSEND: u16 = 0x0110;
    pub const CARD_STATE_CHANGE: u16 = 0x1101;
    pub const CARD_READOUT_MINIMAL: u16 = 0x1102;
    pub const CARD_READOUT_COMPLETE: u16 = 0x1103;
    pub const FEEDBACK: u16 = 0x1110;
    pub const READ_SESSIONS_REQUEST: u16 = 0x3101;
    pub const READ_SESSION_DATA_REQUEST: u16 = 0x3102;
    pub const READ_SESSIONS_RESPONSE: u16 = 0x3103;
    pub const READ_SESSION_DATA_RESPONSE: u16 = 0x3104;
}

// ── Requests ────────────────────────────────────────────────────────────────────────────────

/// What a client asks of the reader. Each is written, with response, to
/// [`Request::characteristic`]; [`wire::encode`](super::wire::encode) gives the bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    /// Answered by [`Message::DeviceInfo`].
    ReadDeviceInfo,
    /// Answered by [`Message::Settings`].
    ReadAllSettings,
    /// Answered by [`Message::Autosend`]. Firmware 2.0.0 and later.
    ReadAutosend,
    /// Persisted. Moving out of readout mode while connected ends the connection.
    WriteAllSettings { settings: Settings },
    /// For this connection only; every connection starts with it off. Firmware 2.0.0 and
    /// later. On: a card in sends its complete readout and no [`Message::CardState`]. No answer.
    SetAutosend { enabled: bool },
    /// The documentation gives no payload; sent as a bare header.
    SetToSleepMode,
    /// Answered by [`Message::Readout`]. The documentation gives no payload; sent as a bare
    /// header, which is the shape of every other request without one.
    ReadCard { complete: bool },
    /// The reader's light and beep. In readout mode it gives none of its own, so a client sends
    /// [`Feedback::Ok`] after each readout it has kept.
    Feedback { feedback: Feedback },
    /// One page (five entries, page 0 the newest) of the session table; answered by
    /// [`Message::SessionPage`].
    ReadSessions { page: u8 },
    /// Every readout of one session; answered by [`Message::SessionData`], segmented.
    ReadSession { session: u16 },
}

impl Request {
    pub fn id(&self) -> u16 {
        match self {
            Request::ReadDeviceInfo => id::READ_DEVICE_INFO,
            Request::ReadAllSettings => id::READ_ALL_SETTINGS,
            Request::ReadAutosend => id::READ_AUTOSEND,
            Request::WriteAllSettings { .. } => id::WRITE_ALL_SETTINGS,
            Request::SetAutosend { .. } => id::SET_AUTOSEND,
            Request::SetToSleepMode => id::SET_TO_SLEEP_MODE,
            Request::ReadCard { complete: false } => id::CARD_READOUT_MINIMAL,
            Request::ReadCard { complete: true } => id::CARD_READOUT_COMPLETE,
            Request::Feedback { .. } => id::FEEDBACK,
            Request::ReadSessions { .. } => id::READ_SESSIONS_REQUEST,
            Request::ReadSession { .. } => id::READ_SESSION_DATA_REQUEST,
        }
    }

    pub fn characteristic(&self) -> Characteristic {
        match self {
            Request::ReadDeviceInfo | Request::ReadAllSettings | Request::ReadAutosend => {
                Characteristic::ReadSettings
            }
            Request::WriteAllSettings { .. }
            | Request::SetAutosend { .. }
            | Request::SetToSleepMode => Characteristic::WriteSettings,
            Request::ReadCard { .. } | Request::Feedback { .. } => Characteristic::CardData,
            Request::ReadSessions { .. } | Request::ReadSession { .. } => Characteristic::Sessions,
        }
    }

    pub fn payload(&self) -> Vec<u8> {
        match self {
            Request::WriteAllSettings { settings } => settings.encode().to_vec(),
            Request::SetAutosend { enabled } => vec![*enabled as u8],
            Request::Feedback { feedback } => vec![*feedback as u8],
            Request::ReadSessions { page } => vec![*page],
            Request::ReadSession { session } => session.to_le_bytes().to_vec(),
            Request::ReadDeviceInfo
            | Request::ReadAllSettings
            | Request::ReadAutosend
            | Request::SetToSleepMode
            | Request::ReadCard { .. } => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Feedback {
    /// Two short flashes and beeps.
    Ok = 1,
    /// Four.
    Error = 2,
}

// ── Messages ────────────────────────────────────────────────────────────────────────────────

/// A whole message from the reader, after reassembly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "message", rename_all = "snake_case")]
// A readout's owner makes it the large variant; a message is decoded and handed on, never kept
// in numbers, so boxing it would buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum Message {
    CardState(CardState),
    Readout(Readout),
    DeviceInfo(DeviceInfo),
    Settings(Settings),
    Autosend {
        enabled: bool,
    },
    SessionPage(SessionPage),
    SessionData(SessionData),
    /// An id this module does not know: a newer firmware's, kept rather than refused.
    Other {
        id: u16,
        payload: Vec<u8>,
    },
}

impl Message {
    /// The message `id` with its `payload`, the header already taken off.
    pub fn decode(id: u16, payload: &[u8]) -> Result<Message> {
        let mut at = Bytes::new(id, payload);
        Ok(match id {
            id::CARD_STATE_CHANGE => Message::CardState(CardState {
                card_number: at.u32()?,
                inserted: at.u8()? == 1,
                code_number: at.u16()?,
            }),
            id::CARD_READOUT_MINIMAL | id::CARD_READOUT_COMPLETE => {
                Message::Readout(Readout::decode(id == id::CARD_READOUT_COMPLETE, payload)?)
            }
            id::READ_DEVICE_INFO => Message::DeviceInfo(DeviceInfo {
                serial_number: at.u32()?,
                device_type: at.u16()?,
                hw_version: (at.u8()?, at.u8()?),
                production_date: Date {
                    year: at.u16()?,
                    month: at.u8()?,
                    day: at.u8()?,
                },
                battery_date: Date {
                    year: at.u16()?,
                    month: at.u8()?,
                    day: at.u8()?,
                },
                sw_version: ascii(at.rest()),
            }),
            id::READ_ALL_SETTINGS => Message::Settings(Settings::decode(&mut at)?),
            id::READ_AUTOSEND => Message::Autosend {
                enabled: at.u8()? != 0,
            },
            id::READ_SESSIONS_RESPONSE => {
                let page = at.u8()?;
                let total_pages = at.u8()?;
                let count = at.u8()?;
                let entries = (0..count)
                    .map(|_| {
                        Ok(SessionEntry {
                            session: at.u16()?,
                            start_time: at.u64()?,
                            end_time: at.u64()?,
                            readouts: at.u16()?,
                        })
                    })
                    .collect::<Result<_>>()?;
                Message::SessionPage(SessionPage {
                    page,
                    total_pages,
                    entries,
                })
            }
            id::READ_SESSION_DATA_RESPONSE => Message::SessionData(SessionData::decode(&mut at)?),
            other => Message::Other {
                id: other,
                payload: payload.to_vec(),
            },
        })
    }
}

/// A card put in or taken out. With AUTOSEND off, a card in is the cue to send
/// [`Request::ReadCard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CardState {
    pub card_number: u32,
    pub inserted: bool,
    /// The reader's own control code.
    pub code_number: u16,
}

/// A card's contents as the reader sends them: from a [`Request::ReadCard`], from AUTOSEND,
/// or out of a session in the reader's memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Readout {
    /// The complete readout (`0x1103`) rather than the minimal (`0x1102`).
    pub complete: bool,
    pub card_number: u32,
    /// The reader's family code: 1 SI9, 2 SI8, 4 pCard, 15 SIAC (and SI10/SI11, which share
    /// it). [`Readout::family`] decides by the number instead.
    pub family_code: u8,
    pub punches: Vec<ReadoutPunch>,
    /// Complete readouts of a family-15 card above 8 000 000 (SIAC, SI11) only.
    pub siac_production: Option<SiacProduction>,
    /// Complete readouts only, when the card holds any.
    pub owner: Option<Owner>,
}

impl Readout {
    fn decode(complete: bool, payload: &[u8]) -> Result<Readout> {
        let id = if complete {
            id::CARD_READOUT_COMPLETE
        } else {
            id::CARD_READOUT_MINIMAL
        };
        let mut at = Bytes::new(id, payload);
        let card_number = at.u32()?;
        let family_code = at.u8()?;
        let count = at.u16()?;
        let punches = (0..count)
            .map(|_| {
                Ok(ReadoutPunch {
                    control_info: at.u8()?,
                    punch_type: ReaderPunchType::from(at.u8()?),
                    code: at.u16()?,
                    time_ms: at.u32()?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut readout = Readout {
            complete,
            card_number,
            family_code,
            punches,
            siac_production: None,
            owner: None,
        };
        if !complete {
            return Ok(readout);
        }
        // Above 8 000 000 with no upper bound, not the documentation's "below 9 000 000": an
        // SI11 in family 15 carries the block too. Required when present, so a missing block is
        // an error rather than production bytes read as the owner's name.
        if family_code == 15 && card_number > 8_000_000 {
            readout.siac_production = Some(SiacProduction::decode(&mut at)?);
        }
        let rest = at.rest();
        if !rest.is_empty() {
            readout.owner = Owner::decode(rest);
        }
        Ok(readout)
    }

    /// The family, by the number where the number says, as everywhere else in this crate
    /// ([`CardFamily::from_number`]), and by the reader's code otherwise.
    pub fn family(&self) -> CardFamily {
        match CardFamily::from_number(self.card_number) {
            CardFamily::Unknown => match self.family_code {
                1 => CardFamily::Si9,
                2 => CardFamily::Si8,
                4 => CardFamily::PCard,
                15 => CardFamily::Siac,
                _ => CardFamily::Unknown,
            },
            known => known,
        }
    }

    /// The same [`SiCard`] a station's read produces, so nothing after the read needs to know
    /// which reader it came from.
    ///
    /// Milliseconds are dropped: a card read off a station has whole seconds, and the two must
    /// not round differently. A reserve start or finish fills the slot only when the card has
    /// no main one, and the last of several wins, as on a card's single slot. A record of an
    /// undefined or unknown type is kept as a control punch rather than lost.
    pub fn to_card(&self) -> SiCard {
        let mut card = SiCard::empty(self.card_number, self.family());
        // A complete readout of a SIAC carries its battery voltage, without the card's own
        // threshold: judged against the one SPORTident sets.
        if let Some(production) = &self.siac_production
            && production.battery_mv > 0
            && production.battery_mv != u16::MAX
        {
            let fitted = production.battery_date;
            card.battery = Some(crate::card::CardBattery {
                millivolts: Some(production.battery_mv),
                low_millivolts: Some(crate::card::SIAC_LOW_MILLIVOLTS),
                low: production.battery_mv <= crate::card::SIAC_LOW_MILLIVOLTS,
                fitted: (fitted.month > 0).then_some([fitted.year, fitted.month as u16, fitted.day as u16]),
            });
        }
        let (mut main_start, mut main_finish) = (false, false);
        for record in &self.punches {
            let punch = |kind| {
                Punch::new(
                    kind,
                    record.code,
                    record.time_of_day(),
                    record.day_of_week(),
                )
            };
            match record.punch_type {
                ReaderPunchType::Clear => card.clear = Some(punch(PunchKind::Clear)),
                ReaderPunchType::Check => card.check = Some(punch(PunchKind::Check)),
                ReaderPunchType::Start => {
                    card.start = Some(punch(PunchKind::Start));
                    main_start = true;
                }
                ReaderPunchType::StartReserve if !main_start => {
                    card.start = Some(punch(PunchKind::Start))
                }
                ReaderPunchType::Finish => {
                    card.finish = Some(punch(PunchKind::Finish));
                    main_finish = true;
                }
                ReaderPunchType::FinishReserve if !main_finish => {
                    card.finish = Some(punch(PunchKind::Finish))
                }
                ReaderPunchType::StartReserve | ReaderPunchType::FinishReserve => {}
                ReaderPunchType::Control
                | ReaderPunchType::Undefined
                | ReaderPunchType::Other(_) => card.punches.push(punch(PunchKind::Control)),
            }
        }
        card
    }
}

/// One 8-byte punch record of a readout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ReadoutPunch {
    /// SIAC only, 0 otherwise: bit 5 punching (not timing) beacon mode, bits 6–7 radio mode.
    pub control_info: u8,
    pub punch_type: ReaderPunchType,
    pub code: u16,
    /// Milliseconds since Sunday 00:00. A whole day of the week and a 24-hour time: none of a
    /// station's twelve-hour ambiguity.
    pub time_ms: u32,
}

impl ReadoutPunch {
    /// Within the week, or not a time at all.
    fn in_week(&self) -> Option<u32> {
        (self.time_ms < WEEK_MS).then_some(self.time_ms)
    }

    /// Seconds since midnight.
    pub fn time_of_day(&self) -> Option<u32> {
        self.in_week().map(|ms| (ms % DAY_MS) / 1000)
    }

    /// 0 Sunday … 6 Saturday — the counter a card's own punch records carry.
    pub fn day_of_week(&self) -> Option<u8> {
        self.in_week().map(|ms| (ms / DAY_MS) as u8)
    }

    pub fn punching_mode(&self) -> bool {
        self.control_info & 0x20 != 0
    }

    /// 0 No, 1 Last, 2 All, 3 AllNew.
    pub fn radio_mode(&self) -> u8 {
        (self.control_info & 0xC0) >> 6
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderPunchType {
    Undefined,
    Clear,
    Check,
    Start,
    StartReserve,
    Finish,
    FinishReserve,
    Control,
    Other(u8),
}

impl From<u8> for ReaderPunchType {
    fn from(value: u8) -> Self {
        match value {
            0 => ReaderPunchType::Undefined,
            1 => ReaderPunchType::Clear,
            2 => ReaderPunchType::Check,
            3 => ReaderPunchType::Start,
            4 => ReaderPunchType::StartReserve,
            5 => ReaderPunchType::Finish,
            6 => ReaderPunchType::FinishReserve,
            7 => ReaderPunchType::Control,
            other => ReaderPunchType::Other(other),
        }
    }
}

/// A SIAC's own record, in a complete readout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SiacProduction {
    /// `(major, minor)`.
    pub hw_version: (u8, u8),
    pub sw_version: (u8, u8),
    pub signal_count: u16,
    pub clear_count: u16,
    pub battery_mv: u16,
    /// When its battery was fitted.
    pub battery_date: Date,
    /// Day is 0: the card records a month.
    pub production_date: Date,
}

impl SiacProduction {
    fn decode(at: &mut Bytes) -> Result<SiacProduction> {
        let version = |raw: u8| (raw / 10, raw % 10);
        Ok(SiacProduction {
            hw_version: version(at.u8()?),
            sw_version: version(at.u8()?),
            signal_count: at.u16()?,
            clear_count: at.u16()?,
            battery_mv: at.u16()?,
            battery_date: Date {
                year: 2000 + at.u8()? as u16,
                month: at.u8()?,
                day: at.u8()?,
            },
            production_date: Date {
                year: 2000 + at.u8()? as u16,
                month: at.u8()?,
                day: 0,
            },
        })
    }
}

/// Who the card says it belongs to. An SI8 or SI9 holds a name only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Owner {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub sex: Option<String>,
    pub year_of_birth: Option<String>,
    pub club: Option<String>,
    pub email: Option<String>,
    pub mobile: Option<String>,
    pub city: Option<String>,
    pub street: Option<String>,
    pub zip: Option<String>,
    pub country: Option<String>,
}

impl Owner {
    /// A character-set byte (1 ISO 8859-1, 17 GB2312), then fields separated by `;` up to a NUL.
    /// `None` when every field is empty. GB2312 is not decoded here; its bytes go through as
    /// UTF-8, lossily.
    fn decode(bytes: &[u8]) -> Option<Owner> {
        let (&charset, text) = bytes.split_first()?;
        let text = &text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())];
        let text: String = if charset == 17 {
            String::from_utf8_lossy(text).into_owned()
        } else {
            text.iter().map(|&b| b as char).collect()
        };
        let mut fields = text
            .split(';')
            .map(|f| Some(f.trim().to_owned()).filter(|f| !f.is_empty()));
        let mut next = || fields.next().flatten();
        let owner = Owner {
            first_name: next(),
            last_name: next(),
            sex: next(),
            year_of_birth: next(),
            club: next(),
            email: next(),
            mobile: next(),
            city: next(),
            street: next(),
            zip: next(),
            country: next(),
        };
        (owner != Owner::default()).then_some(owner)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    pub serial_number: u32,
    /// `0x00A7` for a Reader BT.
    pub device_type: u16,
    pub hw_version: (u8, u8),
    pub production_date: Date,
    pub battery_date: Date,
    pub sw_version: String,
}

/// The reader's persisted settings: read whole, written whole. The developer documentation calls
/// the last seven bytes reserved; they carry a station's usual settings, sent back as read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub code_number: u16,
    /// Before firmware 2.0.0 this byte was an auto-read flag, 0 or 1.
    pub operating_mode: OperatingMode,
    #[serde(default)]
    pub station_function: u8,
    #[serde(default)]
    pub station_time: u32,
    #[serde(default)]
    pub radio_mode: u8,
    #[serde(default)]
    pub station_feedback: u8,
}

impl Settings {
    fn decode(at: &mut Bytes) -> Result<Settings> {
        Ok(Settings {
            code_number: at.u16()?,
            operating_mode: OperatingMode::from(at.u8()?),
            station_function: at.u8()?,
            station_time: at.u32()?,
            radio_mode: at.u8()?,
            station_feedback: at.u8()?,
        })
    }

    fn encode(&self) -> [u8; 10] {
        let mut out = [0; 10];
        out[..2].copy_from_slice(&self.code_number.to_le_bytes());
        out[2] = self.operating_mode.into();
        out[3] = self.station_function;
        out[4..8].copy_from_slice(&self.station_time.to_le_bytes());
        out[8] = self.radio_mode;
        out[9] = self.station_feedback;
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatingMode {
    /// Connected to a client, which is what steel would use.
    Readout,
    /// To a printer of its own; plays its own feedback.
    Printout,
    /// Alone, keeping readouts in its memory.
    Standalone,
    Other(u8),
}

impl From<u8> for OperatingMode {
    fn from(value: u8) -> Self {
        match value {
            0x05 => OperatingMode::Readout,
            0x0B => OperatingMode::Printout,
            0x0C => OperatingMode::Standalone,
            other => OperatingMode::Other(other),
        }
    }
}

impl From<OperatingMode> for u8 {
    fn from(mode: OperatingMode) -> u8 {
        match mode {
            OperatingMode::Readout => 0x05,
            OperatingMode::Printout => 0x0B,
            OperatingMode::Standalone => 0x0C,
            OperatingMode::Other(other) => other,
        }
    }
}

/// One page of the reader's session table. A session begins with each connection (and in
/// standalone mode after ten idle hours); 291 are kept, the oldest overwritten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionPage {
    pub page: u8,
    pub total_pages: u8,
    pub entries: Vec<SessionEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SessionEntry {
    pub session: u16,
    /// Unix seconds, or 0. The reader has no clock, so today always 0.
    pub start_time: u64,
    /// Unix seconds, or a duration when `start_time` is 0.
    pub end_time: u64,
    pub readouts: u16,
}

/// Every readout of one session in the reader's memory: its backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionData {
    pub session: u16,
    pub readouts: Vec<Readout>,
}

impl SessionData {
    fn decode(at: &mut Bytes) -> Result<SessionData> {
        let session = at.u16()?;
        let count = at.u16()?;
        let length = at.u32()? as usize;
        let mut data = Bytes::new(id::READ_SESSION_DATA_RESPONSE, at.take(length)?);
        let readouts = (0..count)
            .map(|_| {
                let id = data.u16()?;
                let len = data.u16()? as usize;
                let payload = data.take(len)?;
                match id {
                    id::CARD_READOUT_MINIMAL | id::CARD_READOUT_COMPLETE => {
                        Readout::decode(id == id::CARD_READOUT_COMPLETE, payload)
                    }
                    other => Err(Error::protocol(format!(
                        "session {session} holds a message {other:#06x}, not a readout"
                    ))),
                }
            })
            .collect::<Result<_>>()?;
        Ok(SessionData { session, readouts })
    }
}

/// The battery characteristic's value: a percentage, not a framed message.
pub fn battery_level(value: &[u8]) -> Option<u8> {
    value.first().copied()
}

fn ascii(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end]
        .iter()
        .map(|&b| b as char)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Little-endian reading with a message's id in its errors.
struct Bytes<'a> {
    id: u16,
    data: &'a [u8],
}

impl<'a> Bytes<'a> {
    fn new(id: u16, data: &'a [u8]) -> Self {
        Bytes { id, data }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.data.len() < n {
            return Err(Error::protocol(format!(
                "Reader BT message {:#06x} ends {} bytes early",
                self.id,
                n - self.data.len()
            )));
        }
        let (head, tail) = self.data.split_at(n);
        self.data = tail;
        Ok(head)
    }

    fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.data)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_bt::wire::{decode, encode, frame};

    fn punch(kind: u8, code: u16, time_ms: u32) -> Vec<u8> {
        let mut out = vec![0, kind];
        out.extend_from_slice(&code.to_le_bytes());
        out.extend_from_slice(&time_ms.to_le_bytes());
        out
    }

    fn readout_payload(number: u32, family: u8, punches: &[Vec<u8>]) -> Vec<u8> {
        let mut out = number.to_le_bytes().to_vec();
        out.push(family);
        out.extend_from_slice(&(punches.len() as u16).to_le_bytes());
        punches.iter().for_each(|p| out.extend_from_slice(p));
        out
    }

    #[test]
    fn the_documented_time_is_tuesday_three_oh_four() {
        let p = ReadoutPunch {
            control_info: 0,
            punch_type: ReaderPunchType::Control,
            code: 31,
            time_ms: 183_845_000,
        };
        assert_eq!(p.day_of_week(), Some(2));
        assert_eq!(p.time_of_day(), Some(3 * 3600 + 4 * 60 + 5));
    }

    #[test]
    fn a_readout_becomes_the_card_a_station_would_have_read() {
        let sat = 6 * DAY_MS;
        let payload = readout_payload(
            8_123_456,
            15,
            &[
                punch(1, 0, sat + 9 * 3_600_000),            // clear
                punch(2, 0, sat + 9 * 3_600_000 + 5_000),    // check
                punch(4, 0, sat + 10 * 3_600_000 - 1_000),   // reserve start, superseded
                punch(3, 0, sat + 10 * 3_600_000),           // start
                punch(7, 31, sat + 10 * 3_600_000 + 61_500), // control, ms dropped
                punch(7, 32, sat + 10 * 3_600_000 + 120_000),
                punch(6, 0, sat + 10 * 3_600_000 + 600_000), // reserve finish, no main one
            ],
        );
        let Message::Readout(readout) = decode(&frame(id::CARD_READOUT_MINIMAL, &payload)).unwrap()
        else {
            panic!("not a readout");
        };
        let card = readout.to_card();
        assert_eq!(card.number, 8_123_456);
        assert_eq!(card.family, CardFamily::Siac);
        assert_eq!(card.start.unwrap().time_of_day, Some(36_000));
        assert_eq!(card.start.unwrap().day_of_week, Some(6));
        assert_eq!(card.finish.unwrap().time_of_day, Some(36_600));
        assert_eq!(card.check.unwrap().time_of_day, Some(32_405));
        assert!(card.clear.is_some());
        assert_eq!(
            card.punches
                .iter()
                .map(|p| (p.code, p.time_of_day))
                .collect::<Vec<_>>(),
            vec![(31, Some(36_061)), (32, Some(36_120))]
        );
    }

    #[test]
    fn the_number_decides_the_family_not_the_shared_code() {
        let readout = |n| Readout {
            complete: false,
            card_number: n,
            family_code: 15,
            punches: vec![],
            siac_production: None,
            owner: None,
        };
        assert_eq!(readout(7_500_000).family(), CardFamily::Si10);
        assert_eq!(readout(9_100_000).family(), CardFamily::Si11);
        assert_eq!(readout(8_100_000).family(), CardFamily::Siac);
    }

    #[test]
    fn a_complete_siac_readout_carries_production_data_and_its_owner() {
        let mut payload = readout_payload(8_000_001, 15, &[punch(7, 40, 1_000)]);
        payload.extend_from_slice(&[
            32, 41, 0x10, 0x00, 0x05, 0x00, 0x0C, 0x0B, 24, 3, 15, 21, 11,
        ]);
        payload.push(1);
        payload.extend_from_slice(
            "Zsófia;Kovács;F;1990;DSE;;;Salgótarján;;;HUN"
                .chars()
                .map(|c| c as u8)
                .collect::<Vec<_>>()
                .as_slice(),
        );
        payload.extend_from_slice(&[0, 0, 0]);
        let Message::Readout(r) = decode(&frame(id::CARD_READOUT_COMPLETE, &payload)).unwrap()
        else {
            panic!()
        };
        let battery = r.to_card().battery.unwrap();
        assert_eq!((battery.millivolts, battery.low), (Some(2_828), false));
        let production = r.siac_production.unwrap();
        assert_eq!(production.hw_version, (3, 2));
        assert_eq!(production.sw_version, (4, 1));
        assert_eq!(production.signal_count, 16);
        assert_eq!(production.battery_mv, 2_828);
        assert_eq!(
            production.battery_date,
            Date {
                year: 2024,
                month: 3,
                day: 15
            }
        );
        assert_eq!(
            production.production_date,
            Date {
                year: 2021,
                month: 11,
                day: 0
            }
        );
        let owner = r.owner.unwrap();
        assert_eq!(owner.first_name.as_deref(), Some("Zsófia"));
        assert_eq!(owner.last_name.as_deref(), Some("Kovács"));
        assert_eq!(owner.club.as_deref(), Some("DSE"));
        assert_eq!(owner.email, None);
        assert_eq!(owner.city.as_deref(), Some("Salgótarján"));
        assert_eq!(owner.country.as_deref(), Some("HUN"));
    }

    #[test]
    fn a_complete_siac_readout_without_its_production_block_is_refused() {
        let payload = readout_payload(8_000_001, 15, &[]);
        assert!(decode(&frame(id::CARD_READOUT_COMPLETE, &payload)).is_err());
    }

    #[test]
    fn card_state_device_info_settings_and_autosend() {
        let state = decode(&frame(
            id::CARD_STATE_CHANGE,
            &[0x40, 0xE2, 0x01, 0x00, 1, 0x1F, 0x00],
        ))
        .unwrap();
        assert_eq!(
            state,
            Message::CardState(CardState {
                card_number: 123_456,
                inserted: true,
                code_number: 31
            })
        );

        let mut info = vec![
            0x39, 0x30, 0, 0, 0xA7, 0x00, 1, 2, 0xEA, 0x07, 10, 1, 0xEA, 0x07, 9, 30,
        ];
        info.extend_from_slice(b"2.0.0\0\0\0");
        let Message::DeviceInfo(info) = decode(&frame(id::READ_DEVICE_INFO, &info)).unwrap() else {
            panic!()
        };
        assert_eq!(
            (info.serial_number, info.device_type, info.hw_version),
            (12_345, 0xA7, (1, 2))
        );
        assert_eq!(
            info.production_date,
            Date {
                year: 2026,
                month: 10,
                day: 1
            }
        );
        assert_eq!(info.sw_version, "2.0.0");

        let raw = [0x1F, 0x00, 0x05, 9, 8, 7, 6, 5, 4, 3];
        let Message::Settings(settings) = decode(&frame(id::READ_ALL_SETTINGS, &raw)).unwrap()
        else {
            panic!()
        };
        assert_eq!(settings.operating_mode, OperatingMode::Readout);
        let write = encode(&Request::WriteAllSettings { settings });
        assert_eq!(
            write,
            frame(id::WRITE_ALL_SETTINGS, &raw),
            "a write sends back what was read"
        );

        assert_eq!(
            decode(&frame(id::READ_AUTOSEND, &[1])).unwrap(),
            Message::Autosend { enabled: true }
        );
    }

    #[test]
    fn requests_go_to_the_documented_characteristic_with_the_documented_bytes() {
        let cases = [
            (
                Request::ReadDeviceInfo,
                Characteristic::ReadSettings,
                vec![0x0E, 0x01, 0, 0],
            ),
            (
                Request::SetAutosend { enabled: true },
                Characteristic::WriteSettings,
                vec![0x0F, 0x01, 1, 0, 1],
            ),
            (
                Request::ReadCard { complete: true },
                Characteristic::CardData,
                vec![0x03, 0x11, 0, 0],
            ),
            (
                Request::Feedback {
                    feedback: Feedback::Ok,
                },
                Characteristic::CardData,
                vec![0x10, 0x11, 1, 0, 1],
            ),
            (
                Request::ReadSessions { page: 0 },
                Characteristic::Sessions,
                vec![0x01, 0x31, 1, 0, 0],
            ),
            (
                Request::ReadSession { session: 0x0102 },
                Characteristic::Sessions,
                vec![0x02, 0x31, 2, 0, 2, 1],
            ),
        ];
        for (request, characteristic, bytes) in cases {
            assert_eq!(request.characteristic(), characteristic, "{request:?}");
            assert_eq!(encode(&request), bytes, "{request:?}");
        }
    }

    #[test]
    fn a_session_page_and_its_data() {
        let mut page = vec![0, 3, 2];
        for (n, count) in [(7u16, 2u16), (6, 0)] {
            page.extend_from_slice(&n.to_le_bytes());
            page.extend_from_slice(&0u64.to_le_bytes());
            page.extend_from_slice(&3600u64.to_le_bytes());
            page.extend_from_slice(&count.to_le_bytes());
        }
        let Message::SessionPage(p) = decode(&frame(id::READ_SESSIONS_RESPONSE, &page)).unwrap()
        else {
            panic!()
        };
        assert_eq!((p.page, p.total_pages, p.entries.len()), (0, 3, 2));
        assert_eq!(
            p.entries[0],
            SessionEntry {
                session: 7,
                start_time: 0,
                end_time: 3600,
                readouts: 2
            }
        );

        let embedded: Vec<u8> = [
            frame(
                id::CARD_READOUT_MINIMAL,
                &readout_payload(2_000_001, 2, &[punch(7, 31, 1_000)]),
            ),
            frame(
                id::CARD_READOUT_MINIMAL,
                &readout_payload(1_000_001, 1, &[]),
            ),
        ]
        .concat();
        let mut data = 7u16.to_le_bytes().to_vec();
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&(embedded.len() as u32).to_le_bytes());
        data.extend_from_slice(&embedded);
        let Message::SessionData(s) =
            decode(&frame(id::READ_SESSION_DATA_RESPONSE, &data)).unwrap()
        else {
            panic!()
        };
        assert_eq!(s.session, 7);
        assert_eq!(
            s.readouts.iter().map(|r| r.card_number).collect::<Vec<_>>(),
            vec![2_000_001, 1_000_001]
        );
    }

    #[test]
    fn an_unknown_message_is_kept_not_refused() {
        assert_eq!(
            decode(&frame(0x0999, &[1, 2])).unwrap(),
            Message::Other {
                id: 0x0999,
                payload: vec![1, 2]
            }
        );
    }
}
