//! The SPORTident wire protocol: constants, CRC and framing.

mod constants;
mod crc;
mod frame;
pub mod punches;
pub mod system_data;

pub use constants::{Baud, Command, ControlByte, ProductFamily, StationMode};
pub use crc::crc;
pub use frame::{Frame, FrameDecoder, Incoming};
pub use system_data::StationInfo;
