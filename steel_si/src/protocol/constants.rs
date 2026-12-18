//! Wire constants for the SPORTident protocol.
//!
//! Values are the documented SPORTident extended-protocol codes.

use serde::Serialize;

/// Single-byte control / framing codes.
///
/// Used both as stream markers (STX/ETX/…) and handshake bytes (ACK/NAK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum ControlByte {
    /// Wakeup byte sent before a command to wake a sleeping station (`C_FF`).
    Wakeup = 0xFF,
    /// Start of an extended-protocol frame (`C_STX`).
    Stx = 0x02,
    /// End of frame (`C_ETX`).
    Etx = 0x03,
    /// Positive acknowledge (`C_ACK`).
    Ack = 0x06,
    /// Negative acknowledge (`C_NAK`).
    Nak = 0x15,
    /// Data-link escape, used for byte stuffing in the basic protocol (`C_DLE`).
    Dle = 0x10,
}

impl ControlByte {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Extended-protocol command codes (`cmdByte`).
///
/// Only the commands we model are enumerated. Cast with [`Command::as_u8`]; parse a received byte with
/// [`Command::from_u8`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum Command {
    /// Read backup memory block (`C_READ_BACKUP`).
    GetBackup = 0x81,
    /// Write a system-data address (`C_SET_SYSDATA`).
    SetSystemData = 0x82,
    /// Read system-data addresses (`C_GET_SYSDATA`).
    GetSystemData = 0x83,
    /// Read SI-Card 5 (`C_GET_SI5`).
    GetCard5 = 0xB1,
    /// Autosent punch record while in autosend mode (`C_PUNCH_TRIGGER` / `C_TRANS_REC`).
    TransmitRecord = 0xD3,
    /// SI-Card 5 inserted (`C_CARD5_IN`).
    Card5Inserted = 0xE5,
    /// SI-Card 6 inserted (`C_CARD6_IN`).
    Card6Inserted = 0xE6,
    /// Any SI card removed (`C_CARD_OUT`).
    CardRemoved = 0xE7,
    /// SI-Card 8/9/10/11/pCard/tCard/SIAC inserted (`C_CARD_CARD_X_IN`).
    Card8PlusInserted = 0xE8,
    /// Read SI-Card 6 block (`C_GET_SI6`).
    GetCard6 = 0xE1,
    /// Read SI-Card 8+/Card X block/page/word (`C_READ_CARDX_BLOCK`).
    GetCard8Plus = 0xEF,
    /// Write four bytes into an SI-Card 8+/Card X (`C_WRITE_CARDX_WORD`).
    ///
    /// Payload is `[word, b0, b1, b2, b3]`: a **word index**, not a byte offset. A card is
    /// 1024 bytes and a word is four of them, so 0..=255 addresses all of it — word `w`
    /// is block `w / 32`, offset `(w % 32) * 4`. A punch record is exactly one word, which
    /// is what makes writing one a single command.
    WriteCardWord = 0xEA,
    /// Write four bytes into an SI-Card 6 (`C_WRITE_CARD6_WORD`).
    ///
    /// Payload is `[block, page, word, b0, b1, b2, b3]`: an SI6 is addressed by block
    /// (128 bytes), page (16) and word (4) rather than by one flat index.
    WriteCard6Word = 0xE4,
    /// Set master/slave mode (`C_SET_MS`).
    SetMsMode = 0xF0,
    /// Get master/slave mode (`C_GET_MS`).
    GetMsMode = 0xF1,
    /// Erase backup data (`C_ERASE_B_DATA`).
    EraseBackup = 0xF5,
    /// Set station time (`C_SET_TIME`).
    SetTime = 0xF6,
    /// Get station time (`C_GET_TIME`).
    GetTime = 0xF7,
    /// Turn the station off (`C_OFF`).
    Off = 0xF8,
    /// Sound the station's buzzer, once per beep asked for (`C_BEEP`). The payload is a
    /// single byte: how many. The station replies, and the reply carries nothing.
    Beep = 0xF9,
    /// Set serial baud rate (`C_SET_BAUD`).
    SetBaud = 0xFE,
}

impl Command {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Map a received command byte to a [`Command`], if known.
    pub fn from_u8(b: u8) -> Option<Command> {
        use Command::*;
        Some(match b {
            0x81 => GetBackup,
            0x82 => SetSystemData,
            0x83 => GetSystemData,
            0xB1 => GetCard5,
            0xD3 => TransmitRecord,
            0xE5 => Card5Inserted,
            0xE6 => Card6Inserted,
            0xE7 => CardRemoved,
            0xE8 => Card8PlusInserted,
            0xE1 => GetCard6,
            0xEF => GetCard8Plus,
            0xEA => WriteCardWord,
            0xE4 => WriteCard6Word,
            0xF0 => SetMsMode,
            0xF1 => GetMsMode,
            0xF5 => EraseBackup,
            0xF6 => SetTime,
            0xF7 => GetTime,
            0xF8 => Off,
            0xF9 => Beep,
            0xFE => SetBaud,
            _ => return None,
        })
    }
}

/// Serial baud rates SPORTident stations speak.
///
/// Stations boot at [`Low`](Baud::Low); a handshake may switch to
/// [`High`](Baud::High) for faster card readout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Baud {
    Low = 4800,
    High = 38400,
}

impl Baud {
    pub const fn rate(self) -> u32 {
        self as u32
    }
}

/// Master/slave configuration of a station (`C_CFG_MSMODE_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StationMode {
    /// Directly attached station that reads cards and talks to the PC.
    Master,
    /// Station chained behind a master.
    Slave,
}

/// SPORTident device/product families.
///
/// Determined from the station's system data; used to pick readout strategy and
/// feature support.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ProductFamily {
    /// BSF7 / BSF8 printer-control & control stations.
    Bsf7,
    Bsf8,
    /// BSM7 / BSM8 master (USB) stations.
    Bsm7,
    Bsm8,
    /// BS8 SI-Master.
    Bs8SiMaster,
    /// BS10 UFO reader.
    Bs10,
    /// BS11 large/small loop readers.
    Bs11,
    /// Anything we have not classified yet.
    Unknown,
}
