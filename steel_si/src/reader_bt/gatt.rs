//! The Reader BT's GATT layout, by UUID.
//!
//! Attribute handles change between firmware versions, so a client discovers these by UUID on
//! every connection and never caches a handle. Writes are **with response**, and
//! notifications are subscribed as notifications, not indications: a segmented message does
//! not arrive whole under indications.

use serde::{Deserialize, Serialize};

/// The settings service, and the one UUID the reader advertises — what a scan filters on.
pub const SETTINGS_SERVICE: &str = "bd510001-6aec-4628-a146-f3e95bc49e62";
pub const CARD_READOUT_SERVICE: &str = "bd510011-6aec-4628-a146-f3e95bc49e62";
/// Present on the reader and absent from the developer documentation; nothing known uses it.
pub const PUNCH_SERVICE: &str = "bd510021-6aec-4628-a146-f3e95bc49e62";
pub const SESSIONS_SERVICE: &str = "bd510031-6aec-4628-a146-f3e95bc49e62";
/// The Bluetooth SIG battery service; its level is one byte, a percentage.
pub const BATTERY_SERVICE: &str = "0000180f-0000-1000-8000-00805f9b34fb";

/// What the reader calls itself while advertising, followed by its serial number.
pub const NAME_PREFIX: &str = "Reader BT";
/// How long the reader advertises after the Service/OFF card, and so how long to scan.
pub const ADVERTISING_SECONDS: u32 = 20;
/// The MTU some platforms have to ask for explicitly.
pub const PREFERRED_MTU: u16 = 517;

/// The characteristics a client uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Characteristic {
    /// Requests for information and settings go here, and their answers come back here.
    ReadSettings,
    /// Settings, AUTOSEND and sleep are written here; nothing comes back.
    WriteSettings,
    /// Card in, card out. Notify only.
    CardState,
    /// Readout requests and feedback go here; readouts come back here, possibly segmented.
    CardData,
    /// The reader's memory: session tables and session data.
    Sessions,
    /// Battery level, one byte.
    BatteryLevel,
}

impl Characteristic {
    pub const ALL: [Characteristic; 6] = [
        Characteristic::ReadSettings,
        Characteristic::WriteSettings,
        Characteristic::CardState,
        Characteristic::CardData,
        Characteristic::Sessions,
        Characteristic::BatteryLevel,
    ];

    pub fn uuid(self) -> &'static str {
        match self {
            Characteristic::ReadSettings => "bd510002-6aec-4628-a146-f3e95bc49e62",
            Characteristic::WriteSettings => "bd510003-6aec-4628-a146-f3e95bc49e62",
            Characteristic::CardState => "bd510012-6aec-4628-a146-f3e95bc49e62",
            Characteristic::CardData => "bd510013-6aec-4628-a146-f3e95bc49e62",
            Characteristic::Sessions => "bd510032-6aec-4628-a146-f3e95bc49e62",
            Characteristic::BatteryLevel => "00002a19-0000-1000-8000-00805f9b34fb",
        }
    }

    pub fn service(self) -> &'static str {
        match self {
            Characteristic::ReadSettings | Characteristic::WriteSettings => SETTINGS_SERVICE,
            Characteristic::CardState | Characteristic::CardData => CARD_READOUT_SERVICE,
            Characteristic::Sessions => SESSIONS_SERVICE,
            Characteristic::BatteryLevel => BATTERY_SERVICE,
        }
    }

    /// Whether a client subscribes to it. Write settings is the only one that never notifies.
    pub fn notifies(self) -> bool {
        self != Characteristic::WriteSettings
    }

    pub fn from_uuid(uuid: &str) -> Option<Characteristic> {
        Characteristic::ALL
            .into_iter()
            .find(|c| c.uuid().eq_ignore_ascii_case(uuid))
    }
}
