use anyhow::{anyhow, Result};
use tracing::Level;
use tracing_subscriber::{filter::LevelFilter, prelude::*, reload, Registry};

/// A handle to the active tracing subscriber, allowing runtime log-level changes.
///
/// Call [`Logger::init`] once at application startup. If a subscriber is already
/// installed (e.g. in tests), the call returns an error you can safely ignore.
pub struct Logger {
    handle: reload::Handle<LevelFilter, Registry>,
}

impl Logger {
    /// Install a `fmt` subscriber with `level` as the initial filter.
    pub fn init(level: Level) -> Result<Self> {
        let (filter, handle) = reload::Layer::new(LevelFilter::from_level(level));
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .try_init()
            .map_err(|e| anyhow!("tracing subscriber already set: {e}"))?;
        Ok(Self { handle })
    }

    /// Change the active log level at runtime.
    pub fn set_level(&self, level: Level) {
        let _ = self.handle.modify(|f| *f = LevelFilter::from_level(level));
    }
}
