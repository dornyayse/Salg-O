use anyhow::{anyhow, Result};
use tracing::Level;
use tracing_subscriber::{
    filter::LevelFilter, prelude::*, reload, Registry,
};

/// A handle to the active tracing subscriber that allows changing the log level at runtime.
///
/// Obtain one via [`Logger::init`]. If you have your own tracing setup, skip this entirely —
/// the instrumentation in `steel_db` emits to whatever subscriber is globally registered.
pub struct Logger {
    handle: reload::Handle<LevelFilter, Registry>,
}

impl Logger {
    /// Install a `fmt` tracing subscriber with the given initial level.
    ///
    /// Returns an error if a global subscriber has already been set (e.g. by the application).
    /// In that case, ignore this call and rely on the existing subscriber.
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
