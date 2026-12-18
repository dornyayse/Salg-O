//! What a station says about itself: its 128-byte system memory, asked for with
//! `GetSystemData [0, 128]` and answered as `CN1 CN0 ADR` followed by the memory.
//!
//! [`StationInfo::parse`] turns the memory into the product, firmware, serial number, operating
//! mode, code number, protocol settings and battery; [`StationInfo::problems`] says what is wrong
//! with it **as the station steel reads cards with** — a mode that punches or erases cards, the
//! legacy protocol, autosend, a low battery, old firmware. Pure, so it is tested from recorded
//! memory and needs no station.

use serde::Serialize;

/// The memory a full read returns.
pub const SYSTEM_DATA_LEN: u8 = 128;

/// A station's description of itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StationInfo {
    pub serial: u32,
    /// The firmware version as the station spells it, `"656"`.
    pub firmware: String,
    /// The product family byte (memory 12) and the configuration word it forms with byte 11 —
    /// `0x9198` for a BSM8.
    pub product_config: u16,
    /// What it is, as SPORTident names it: `BSM8`, `BSF7`, `BS11 Large`, `SRR`.
    pub product: String,
    /// A master station: the kind that sits on a cable and reads cards.
    pub master: bool,
    pub mode: OperatingMode,
    pub code: u16,
    /// The extended protocol, which every frame steel speaks is; off means the legacy one.
    pub extended_protocol: bool,
    /// Sends punches by itself rather than waiting to be asked.
    pub autosend: bool,
    /// Answers card inserts with an insert frame and waits to be asked — "handshake".
    pub handshake: bool,
    /// Keeps punch times to the millisecond.
    pub sprint: bool,
    pub beeps: bool,
    pub flashes: bool,
    /// How long it stays awake with nothing happening.
    pub operating_minutes: u16,
    pub battery: Option<Battery>,
    /// Backup memory: its size in KiB, where the next record goes, whether it has filled up
    /// and gone round, and whether it stops when full instead.
    pub backup_kb: u8,
    pub backup_pointer: u32,
    pub backup_wrapped: bool,
    pub stop_if_backup_full: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Battery {
    /// Volts, when the station measures them.
    pub voltage: Option<f32>,
    pub state: BatteryState,
    /// Used of the rated capacity, 0–100, when the station keeps both.
    pub used_percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryState {
    Ok,
    Low,
    Critical,
    Unknown,
}

/// The station's operating mode (memory 113, low five bits).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatingMode {
    DControl,
    Control,
    Start,
    Finish,
    Readout,
    Clear,
    Check,
    Printout,
    StartWithTime,
    FinishWithTime,
    /// One of the beacon (SIAC contactless) modes, 17–31.
    Beacon(u8),
    Other(u8),
}

impl OperatingMode {
    fn from_byte(b: u8) -> OperatingMode {
        match b & 0x1F {
            1 => OperatingMode::DControl,
            2 => OperatingMode::Control,
            3 => OperatingMode::Start,
            4 => OperatingMode::Finish,
            5 => OperatingMode::Readout,
            6 | 7 => OperatingMode::Clear,
            10 => OperatingMode::Check,
            11 => OperatingMode::Printout,
            12 => OperatingMode::StartWithTime,
            13 => OperatingMode::FinishWithTime,
            n @ 17..=31 => OperatingMode::Beacon(n),
            n => OperatingMode::Other(n),
        }
    }

    /// A card held on it gets something written: a punch, or erased.
    fn writes_to_cards(self) -> bool {
        !matches!(self, OperatingMode::Readout | OperatingMode::Printout | OperatingMode::Other(_))
    }
}

/// Something worth telling whoever plugged the station in. `Severe` means cards will not be read
/// right; `Warning` that something will go wrong later; `Info` that it could be better.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    pub kind: ProblemKind,
    pub severity: Severity,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProblemKind {
    /// Not in readout mode: every card held on it is punched or, in clear mode, erased.
    NotReadout { mode: OperatingMode },
    LegacyProtocol,
    Autosend,
    NoHandshake,
    BatteryLow { voltage: Option<f32> },
    /// Older than the newest firmware SPORTident publishes for this product.
    OldFirmware { current: String, latest: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Severe,
}

/// The newest firmware SPORTident publishes per product configuration word (package
/// 2021-03-09).
const LATEST_FIRMWARE: &[(u16, u16)] = &[
    (0x8188, 656), // BS8 SI-Master
    (0x8197, 656), // BSF7
    (0x9597, 656), // BS7-S
    (0xB197, 656), // BS7-P
    (0x8198, 656), // BSF8
    (0x819E, 656), // BSF9
    (0x9197, 656), // BSM7
    (0x9198, 657), // BSM8
    (0x8190, 659), // BSF8 O-Starter
    (0x9D9A, 704), // BS11 Large
    (0xCD9B, 704), // BS11 Small
    (0x8D99, 704), // BS11 Loop Antenna
];

fn be16(m: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([m[at], m[at + 1]])
}
fn le16(m: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([m[at], m[at + 1]])
}
fn be32(m: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]])
}
fn le32(m: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]])
}

/// The families with the BSx layout this module reads: BSx7/8/9, BS8 SI-Master, O-Starter, BS11.
fn is_station_family(family: u8) -> bool {
    matches!(family, 136 | 144 | 151 | 152 | 153 | 154 | 155 | 158 | 159)
}

fn product_name(family: u8, cfg1: u8, cfg2: u8, master_bit: bool) -> (String, bool) {
    let board = family & 0x0F;
    match family {
        158 => ("BSF9".into(), false),
        159 => ("BSM9".into(), true),
        153 => ("BS11 Loop Antenna".into(), false),
        154 => ("BS11 Large".into(), false),
        155 => ("BS11 Small".into(), false),
        33 => ("SRR".into(), false),
        157 => ("SI-GSM".into(), false),
        241 | 114 => ("SI-Point".into(), false),
        136 => (format!("{}{board} Master", if master_bit { "BSM" } else { "BSF" }), master_bit),
        144 | 151 | 152 => {
            let has_uart = cfg1 & 0x18 != 0;
            // A BSM8 without its USB interface is a BSF8 carrying an SRR module.
            if family == 152 && cfg1 == 145 && (cfg2 & 0x38) != 48 {
                return ("BSF8 SRR".into(), false);
            }
            let master = master_bit && has_uart;
            let mut name = format!("{}{}", if master { "BSM" } else { "BSF" }, if family == 144 { 8 } else { board });
            if cfg1 & 0x20 != 0 {
                name.push_str("-P");
            }
            if cfg1 & 0x04 != 0 {
                name.push_str(if cfg1 & 0x20 != 0 { "S" } else { "-S" });
            }
            if family == 144 {
                name.push_str(" O-Starter");
            }
            (name, master)
        }
        _ => (format!("SPORTident {family:#04x}"), false),
    }
}

impl StationInfo {
    /// The 128 bytes of system memory (without the `CN1 CN0 ADR` the reply starts with).
    pub fn parse(m: &[u8]) -> Result<StationInfo, String> {
        if m.len() < SYSTEM_DATA_LEN as usize {
            return Err(format!("system data of {} bytes, not {SYSTEM_DATA_LEN}", m.len()));
        }
        let serial = match be32(m, 0) {
            u32::MAX => 0,
            n => n,
        };
        let firmware: String = m[5..8].iter().map(|&b| b as char).filter(|c| c.is_ascii_graphic()).collect();
        let version: u16 = firmware.parse().unwrap_or(0);
        let (family, cfg1, cfg2) = (m[12], m[11], m[4]);
        let product_config = u16::from_le_bytes([family, cfg1]);
        let (product, master) = product_name(family, cfg1, cfg2, family & 0x80 != 0);
        let board = if matches!(family, 153..=155) { 11 } else { family & 0x0F };

        let station = is_station_family(family);
        let code = if !station {
            0
        } else if board >= 10 {
            (((m[115] & 0x40) as u16) << 2) + m[114] as u16
        } else {
            (((m[115] & 0xC0) as u16) << 2) + m[114] as u16
        };
        let new_layout = version >= 700;
        let operating_minutes = if new_layout { le16(m, 126) } else { be16(m, 126) }.clamp(2, 5759);

        let battery = station.then(|| {
            let bs11 = matches!(family, 153..=155);
            let raw = if new_layout { le16(m, 80) } else { be16(m, 80) };
            let volts = match raw {
                u16::MAX | 0 => None,
                v if new_layout || bs11 => Some(v as f32 / 100.0),
                v if v > 13_100 => Some((v as f32 / 131.0).floor() / 100.0),
                v => Some(v as f32 / 100.0),
            };
            let (critical, low) = if bs11 { (3.35, 3.5) } else { (3.0, 3.2) };
            let state = match volts {
                Some(v) if v < 2.5 => BatteryState::Unknown,
                Some(v) if v <= critical => BatteryState::Critical,
                Some(v) if v <= low => BatteryState::Low,
                Some(_) => BatteryState::Ok,
                None => BatteryState::Unknown,
            };
            let (capacity, used) = if new_layout {
                (le32(m, 24), le32(m, 28))
            } else {
                (be32(m, 24), be32(m, 52))
            };
            let used_percent = (capacity != 0
                && capacity != u32::MAX
                && used != u32::MAX
                && used != 0xEEEE_EEEE
                && used <= capacity.saturating_mul(2))
            .then(|| ((used as u64 * 100 / capacity as u64).min(100)) as u8);
            Battery { voltage: volts, state, used_percent }
        });

        Ok(StationInfo {
            serial,
            firmware,
            product_config,
            product,
            master,
            mode: if station { OperatingMode::from_byte(m[113]) } else { OperatingMode::Other(0) },
            code,
            extended_protocol: m[116] & 0x01 != 0,
            autosend: m[116] & 0x02 != 0,
            handshake: m[116] & 0x04 != 0,
            sprint: m[116] & 0x08 != 0,
            beeps: m[115] & 0x04 != 0,
            flashes: m[115] & 0x01 != 0,
            operating_minutes,
            battery,
            backup_kb: if station && m[13] != 0xFF { m[13] } else { 0 },
            backup_pointer: if new_layout {
                le32(m, 52) & 0xF_FFFF
            } else {
                u32::from_be_bytes([m[28], m[29], m[33], m[34]]) & 0xF_FFFF
            },
            backup_wrapped: m[61] & 0x7F != 0,
            stop_if_backup_full: m[116] & 0x20 != 0,
        })
    }

    /// The newest firmware SPORTident publishes for this product, when it is known.
    pub fn latest_firmware(&self) -> Option<u16> {
        LATEST_FIRMWARE.iter().find(|(cfg, _)| *cfg == self.product_config).map(|(_, v)| *v)
    }

    /// What is wrong with this station as the one cards are read on, worst first.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        let mut add = |kind, severity| out.push(Problem { kind, severity });
        if self.mode.writes_to_cards() {
            add(ProblemKind::NotReadout { mode: self.mode }, Severity::Severe);
        }
        if !self.extended_protocol {
            add(ProblemKind::LegacyProtocol, Severity::Severe);
        }
        if self.autosend {
            add(ProblemKind::Autosend, Severity::Warning);
        } else if !self.handshake {
            add(ProblemKind::NoHandshake, Severity::Warning);
        }
        if let Some(battery) = &self.battery
            && matches!(battery.state, BatteryState::Low | BatteryState::Critical)
        {
            let severity = if battery.state == BatteryState::Critical { Severity::Warning } else { Severity::Info };
            add(ProblemKind::BatteryLow { voltage: battery.voltage }, severity);
        }
        if let Some(latest) = self.latest_firmware()
            && let Ok(current) = self.firmware.parse::<u16>()
            && current < latest
        {
            add(ProblemKind::OldFirmware { current: self.firmware.clone(), latest }, Severity::Info);
        }
        out.sort_by_key(|p| std::cmp::Reverse(p.severity));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A BSM8 on firmware 656 as a readout station: extended protocol, handshake, beeps.
    fn bsm8() -> Vec<u8> {
        let mut m = vec![0u8; 128];
        m[0..4].copy_from_slice(&138_526u32.to_be_bytes());
        m[4] = 0x30; // USB interface
        m[5..8].copy_from_slice(b"656");
        m[11] = 145; // master
        m[12] = 152; // BSx8
        m[24..28].copy_from_slice(&(1_000u32 * 3600).to_be_bytes());
        m[52..56].copy_from_slice(&(250u32 * 3600).to_be_bytes());
        m[80..82].copy_from_slice(&330u16.to_be_bytes());
        m[113] = 5; // readout
        m[114] = 10;
        m[115] = 0x05; // beep + flash
        m[116] = 0x05; // extended + handshake
        m[126..128].copy_from_slice(&120u16.to_be_bytes());
        m
    }

    #[test]
    fn a_readout_bsm8_reads_as_one_and_has_nothing_wrong_but_its_firmware() {
        let info = StationInfo::parse(&bsm8()).unwrap();
        assert_eq!(info.serial, 138_526);
        assert_eq!(info.product, "BSM8");
        assert!(info.master);
        assert_eq!(info.product_config, 0x9198);
        assert_eq!(info.mode, OperatingMode::Readout);
        assert_eq!(info.code, 10);
        assert!(info.extended_protocol && info.handshake && !info.autosend);
        assert_eq!(info.operating_minutes, 120);
        let battery = info.battery.clone().unwrap();
        assert_eq!(battery.voltage, Some(3.3));
        assert_eq!(battery.state, BatteryState::Ok);
        assert_eq!(battery.used_percent, Some(25));
        assert_eq!(info.problems(), vec![Problem {
            kind: ProblemKind::OldFirmware { current: "656".into(), latest: 657 },
            severity: Severity::Info
        }]);
    }

    #[test]
    fn a_station_left_in_clear_mode_is_the_worst_thing_it_can_be() {
        let mut m = bsm8();
        m[113] = 7;
        m[116] = 0x07; // autosend too
        m[5..8].copy_from_slice(b"657");
        let problems = StationInfo::parse(&m).unwrap().problems();
        assert_eq!(problems[0].kind, ProblemKind::NotReadout { mode: OperatingMode::Clear });
        assert_eq!(problems[0].severity, Severity::Severe);
        assert!(problems.iter().any(|p| p.kind == ProblemKind::Autosend));
    }

    #[test]
    fn legacy_protocol_and_a_flat_battery() {
        let mut m = bsm8();
        m[116] = 0x04;
        m[80..82].copy_from_slice(&295u16.to_be_bytes());
        let kinds: Vec<_> = StationInfo::parse(&m).unwrap().problems().into_iter().map(|p| p.kind).collect();
        assert!(kinds.contains(&ProblemKind::LegacyProtocol));
        assert!(kinds.contains(&ProblemKind::BatteryLow { voltage: Some(2.95) }));
    }

    #[test]
    fn firmware_700_keeps_its_numbers_little_endian() {
        let mut m = bsm8();
        m[11] = 0x9D; // a BS11 Large: family 154, config 0x9D9A
        m[12] = 154;
        m[5..8].copy_from_slice(b"704");
        m[80..82].copy_from_slice(&360u16.to_le_bytes());
        m[24..28].copy_from_slice(&(800u32 * 3600).to_le_bytes());
        m[28..32].copy_from_slice(&(400u32 * 3600).to_le_bytes());
        m[126..128].copy_from_slice(&90u16.to_le_bytes());
        m[115] = 0x40; // code bit 8 for a board ≥ 10
        m[114] = 4;
        let info = StationInfo::parse(&m).unwrap();
        assert_eq!(info.product, "BS11 Large");
        assert_eq!(info.code, 260);
        assert_eq!(info.operating_minutes, 90);
        let battery = info.battery.as_ref().unwrap();
        assert_eq!(battery.voltage, Some(3.6));
        assert_eq!(battery.state, BatteryState::Ok);
        assert_eq!(battery.used_percent, Some(50));
        assert_eq!(info.latest_firmware(), Some(704));
    }

    #[test]
    fn short_memory_is_refused() {
        assert!(StationInfo::parse(&[0; 64]).is_err());
    }
}
