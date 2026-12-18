//! Shared example setup: build a `Core` on whichever backend is compiled in.
//!
//! - default / `--features local`: an embedded redb database in a temp dir.
//! - `--features online --no-default-features`: a Redis connection.
//!
//! This lets every example run unchanged on both backends:
//!   `cargo run -p steel_core --example change_tracking`
//!   `cargo run -p steel_core --no-default-features --features online --example change_tracking`

use steel_core::{Core, Result};

/// A `Core` plus anything that must outlive it — the temp dir on the local
/// backend. Keep the whole `Setup` alive for as long as you use `.core`.
pub struct Setup {
    pub core: Core,
    #[cfg(feature = "local")]
    _dir: tempfile::TempDir,
}

/// Open the configured backend.
pub async fn setup() -> Result<Setup> {
    #[cfg(feature = "local")]
    {
        let dir = tempfile::tempdir()?;
        let core = Core::open(dir.path().join("event.db"))?;
        Ok(Setup { core, _dir: dir })
    }
    #[cfg(all(feature = "online", not(feature = "local")))]
    {
        // A throwaway logical DB; override with REDIS_URL if you like.
        let url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1/15".to_owned());
        let core = Core::connect(&url).await?;
        Ok(Setup { core })
    }
}

/// A namespace unique to this run, so repeated runs against a shared Redis don't
/// accumulate state. Harmless on the local backend (each run is a fresh temp db).
pub fn unique_ns(base: &str) -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{base}_{n}")
}
