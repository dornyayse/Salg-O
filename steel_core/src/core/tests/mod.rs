// Common imports re-exported for all test submodules.
pub(super) use super::{Core, ConflictError, Resolution, helpers::now_ts};
pub(super) use crate::change::ChangeEntry;

mod apply_change;
mod announce;
mod atomic;
mod backup;
mod change_tracking;
mod concurrency;
mod prev_value;
mod revert;
mod rmw;
mod shared;

/// Where the Redis-backed tests point.
///
/// `STEEL_TEST_REDIS` names the server; the database number is appended per suite. It
/// exists because the machine that runs these builds also runs a steel_online with real
/// races in it — one Redis for a deployment, another for builds to write over. The default
/// keeps a developer's laptop working with no configuration. See the same note in
/// `steel_db::database::tests`.
#[cfg(feature = "online")]
pub(crate) fn test_redis(db: u8) -> String {
    let base =
        std::env::var("STEEL_TEST_REDIS").unwrap_or_else(|_| "redis://localhost".to_owned());
    format!("{}/{db}", base.trim_end_matches('/'))
}
