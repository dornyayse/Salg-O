pub use anyhow::Result;

mod database;
#[cfg(feature = "redis")]
mod redis_index;
pub use database::{BatchOp, ChangeWrite, Database, JsonType, Mutation, Range, RawValue, RmwWrite};

#[cfg(any(feature = "local", feature = "redis"))]
mod ops;

pub mod usage;
pub mod time_index;
pub mod logging;
pub use logging::Logger;

#[cfg(feature = "local")]
mod local;

#[cfg(feature = "redis")]
mod redis_backend;
#[cfg(feature = "redis")]
pub use redis_backend::reconnecting as redis_reconnecting;
