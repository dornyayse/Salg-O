pub use anyhow::Result;
pub use steel_db::{Database, JsonType, RawValue};
#[cfg(feature = "online")]
pub use steel_db::redis_reconnecting;
pub use steel_db::usage as storage_usage;

/// Where a namespace's time-ordered change keys begin (`steel_db::time_index`).
pub fn time_index_marker() -> &'static str {
    steel_db::time_index::MARKER
}

mod core;
pub use core::{ConflictError, Core, Resolution};

pub mod change;
pub use change::ChangeEntry;
pub use core::now_ts;

mod backup;

pub mod logging;
pub use logging::Logger;
