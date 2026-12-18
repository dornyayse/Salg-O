//! Tracing subscriber setup for steel_event applications.
//!
//! steel_event (and its deps `steel_core`, `steel_si`) emit `tracing` events; a binary
//! built on top installs a subscriber once at startup to see them. [`Logger::init`]
//! installs a `fmt` subscriber with a reloadable filter so the level can change at
//! runtime.

use anyhow::{anyhow, Result};
use tracing::Level;
use tracing_subscriber::{filter::EnvFilter, prelude::*, reload, Registry};

/// A handle to the active tracing subscriber, allowing runtime filter changes.
///
/// Call one of the `init*` constructors **once** at application startup. If a
/// subscriber is already installed (e.g. by another crate or in tests), the call
/// returns an error you can safely ignore.
pub struct Logger {
    handle: reload::Handle<EnvFilter, Registry>,
}

impl Logger {
    /// Install a `fmt` subscriber filtering at `level` (and above) for all targets.
    pub fn init(level: Level) -> Result<Self> {
        Self::init_with(EnvFilter::new(level.to_string()))
    }

    /// Install a `fmt` subscriber configured from the `RUST_LOG` environment variable,
    /// on top of a floor of `info` for everything else.
    ///
    /// The floor is the point. A bare `EnvFilter` from `RUST_LOG=steel_event=debug`
    /// enables *only* that target, so turning the detail up on one crate silently turns
    /// every other line off — including the server's own "listening on", "auth disabled"
    /// and "no super admins configured", which are exactly the lines somebody sets
    /// `RUST_LOG` to go looking for. With a default directive, raising one target adds
    /// detail rather than trading it.
    pub fn init_from_env() -> Result<Self> {
        Self::init_with(Self::env_filter())
    }

    /// The filter [`init_from_env`](Self::init_from_env) installs: `info` for everything,
    /// with `RUST_LOG` layered over it. An unparseable `RUST_LOG` is ignored rather than
    /// fatal — a typo in a variable should not stop a race being timed.
    fn env_filter() -> EnvFilter {
        let directives = std::env::var("RUST_LOG").unwrap_or_default();
        let with_floor = with_default_level(&directives, "info");
        EnvFilter::try_new(&with_floor).unwrap_or_else(|_| {
            eprintln!("RUST_LOG could not be parsed ({directives:?}); logging at info");
            EnvFilter::new("info")
        })
    }

    /// Install a `fmt` subscriber with an explicit [`EnvFilter`] (e.g.
    /// `EnvFilter::new("steel_event=debug,info")`).
    pub fn init_with(filter: EnvFilter) -> Result<Self> {
        let (filter, handle) = reload::Layer::new(filter);
        // A second copy, to a file once one is given (`log_to_file`): a Windows app has no
        // console, so without it a race day on the laptop left no log at all.
        if let Ok(path) = std::env::var("STEEL_LOG_FILE") {
            if let Err(e) = log_to_file(std::path::Path::new(&path)) {
                eprintln!("could not log to {path}: {e:#}");
            }
        }
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(LogFile))
            .try_init()
            .map_err(|e| anyhow!("tracing subscriber already set: {e}"))?;
        Ok(Self { handle })
    }

    /// Change the active level (all targets) at runtime.
    pub fn set_level(&self, level: Level) {
        self.set_directives(&level.to_string());
    }

    /// Replace the active filter from a directive string (e.g.
    /// `"steel_event=trace,steel_core=debug"`). Invalid directives are ignored.
    pub fn set_directives(&self, directives: &str) {
        if let Ok(filter) = EnvFilter::try_new(directives) {
            let _ = self.handle.modify(|f| *f = filter);
        }
    }
}

/// `directives` with a global `level` prepended, unless it already sets one.
///
/// `EnvFilter`'s own default directive is a fallback for an *empty* variable, not a
/// floor: `RUST_LOG=steel_event=debug` enables that target and nothing else, which is why
/// turning the detail up on one crate used to make the server's own start-up lines
/// disappear. A directive with no `target=` part is a global level, so if the string
/// carries one the author has said what they want and it is left alone.
fn with_default_level(directives: &str, level: &str) -> String {
    let directives = directives.trim();
    if directives.is_empty() {
        return level.to_owned();
    }
    let sets_global = directives
        .split(',')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        // A bare level (`debug`) has no `=`; a span filter (`[span]=debug`) and a target
        // filter (`steel_event=debug`) both do.
        .any(|d| !d.contains('='));
    if sets_global {
        directives.to_owned()
    } else {
        format!("{level},{directives}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raising_one_target_keeps_everything_else_at_info() {
        // The failure this guards: on a bare filter, `RUST_LOG=steel_event=debug` enables
        // that target *only*, so "listening on", "auth disabled" and "no super admins
        // configured" all vanish — which is what somebody setting RUST_LOG went looking
        // for in the first place.
        assert_eq!(with_default_level("steel_event=debug", "info"), "info,steel_event=debug");
        assert_eq!(
            with_default_level("steel_event=debug,tower_http=debug", "info"),
            "info,steel_event=debug,tower_http=debug"
        );
    }

    #[test]
    fn an_explicit_global_level_is_left_alone() {
        // Somebody who wrote a global level has said what they want, including when what
        // they want is silence.
        assert_eq!(with_default_level("warn,steel_event=trace", "info"), "warn,steel_event=trace");
        assert_eq!(with_default_level("off", "info"), "off");
        assert_eq!(with_default_level("", "info"), "info");
        assert_eq!(with_default_level("   ", "info"), "info");
    }

    #[test]
    fn every_produced_filter_parses() {
        for directives in ["", "debug", "steel_event=debug", "warn,steel_core=trace"] {
            let built = with_default_level(directives, "info");
            assert!(EnvFilter::try_new(&built).is_ok(), "{built:?} did not parse");
        }
    }
}

/// Past this, a log file is moved aside (`.1`, replacing the one before) when it is opened.
const LOG_FILE_LIMIT: u64 = 10 * 1024 * 1024;

static FILE: std::sync::OnceLock<std::sync::Mutex<std::fs::File>> = std::sync::OnceLock::new();

/// Also writes every log line to `path`, from now on — appended, the folder made if needed, and
/// a file past [`LOG_FILE_LIMIT`] moved aside first. Once per process: a second call is
/// ignored. For a machine that has no console to read (the desktop app), and for a server run
/// where nobody keeps the console (`STEEL_LOG_FILE`).
pub fn log_to_file(path: &std::path::Path) -> Result<()> {
    if FILE.get().is_some() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > LOG_FILE_LIMIT) {
        let _ = std::fs::rename(path, path.with_extension("log.1"));
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let _ = FILE.set(std::sync::Mutex::new(file));
    Ok(())
}

/// The file layer's writer: the file once [`log_to_file`] has given one, nothing before.
struct LogFile;

struct LogFileWriter;

impl std::io::Write for LogFileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // A span's fields are formatted once, by the console's layer, and shared — colours
        // and all — so they are taken out here rather than trusted to `with_ansi(false)`.
        if let Some(file) = FILE.get()
            && let Ok(mut f) = file.lock()
        {
            f.write_all(&without_colours(buf))?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match FILE.get() {
            Some(file) => file.lock().map_or(Ok(()), |mut f| f.flush()),
            None => Ok(()),
        }
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogFile {
    type Writer = LogFileWriter;

    fn make_writer(&'a self) -> Self::Writer {
        LogFileWriter
    }
}

/// `buf` without terminal colour sequences (`ESC [ … m`).
fn without_colours(buf: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(buf.len());
    let mut i = 0;
    while i < buf.len() {
        if buf[i] == 0x1b && buf.get(i + 1) == Some(&b'[') {
            let mut j = i + 2;
            while j < buf.len() && !buf[j].is_ascii_alphabetic() {
                j += 1;
            }
            i = j + 1;
            continue;
        }
        out.push(buf[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod file_tests {
    #[test]
    fn colours_are_taken_out_of_the_file() {
        let coloured = "http{\x1b[3mmethod\x1b[0m\x1b[2m=\x1b[0mGET}: refused".replace("\\x1b", "\x1b");
        assert_eq!(super::without_colours(coloured.as_bytes()), b"http{method=GET}: refused");
    }
}
