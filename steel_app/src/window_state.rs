//! Where the window was last time, and how big.
//!
//! A desktop application that opens at 1024×768 in the middle of the screen every morning is one
//! somebody resizes every morning. The size is not a preference anybody wants to set — it is the
//! one they already set, by dragging the corner.
//!
//! **Only the main window**, deliberately: the sign-in window is a dialog that exists for thirty
//! seconds and is labelled `signin-{timestamp}`, so remembering it would grow a file of dead
//! entries one per sign-in, and an event window is opened at a size chosen for it by somebody
//! about to put it on the other screen. The shape here takes a label if that ever changes.
//!
//! **Logical units, not physical.** The builder's `inner_size`/`position` take logical pixels;
//! the window reports physical, and the two differ by the scale factor of the monitor it is
//! *currently* on. Storing physical and restoring as logical is the classic version of this bug —
//! remembered on a 150% display, reopened against a 100% one, and half the size, or two-thirds
//! bigger the other way, which on a laptop puts the title bar above the top of the screen.
//!
//! **Checked before it is believed.** Between two runs a monitor gets unplugged, and a position on
//! a screen that no longer exists is a window nobody can see and, on Windows, cannot drag back —
//! so the position is used only if it still lands on a monitor that is there. A size below
//! [`MIN_WIDTH`]×[`MIN_HEIGHT`] is discarded the same way: a window can be dragged down to
//! nothing, and reopening at nothing looks exactly like a failure to start.
//!
//! **A file rather than the database**, because it is the machine's and not the race's. The
//! database is replicated, exported, imported and audited, and `merge` putting a window position
//! into a colleague's app would be absurd. It sits beside the database, in the same per-platform
//! application-data directory.

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{Manager, WebviewWindow};

/// Beside the database, in the platform's application-data directory.
const FILE: &str = "window.json";

/// Smaller than this is treated as no answer at all. A window can be dragged down to a
/// title bar, and an application that reopens like that looks broken rather than tidy.
const MIN_WIDTH: f64 = 480.0;
const MIN_HEIGHT: f64 = 360.0;

/// How often the window is asked where it is.
///
/// **Asked, rather than told**, and that is the whole of why this is a poll. Windows emits
/// `Resized` for a maximize *before* `is_maximized()` starts saying yes, so a handler that
/// reacts to the event records the size of the screen as the size to come back to — the
/// exact thing the flag exists to prevent. Two seconds later the window is in one state and
/// answers for it honestly. A drag emits an event per frame too, so reacting would also
/// mean a hundred writes to move a window across the desk.
///
/// The cost is a resize in the last two seconds before a crash. A normal quit is covered:
/// the close path asks once more, by which time the window has settled.
const FLUSH_EVERY: Duration = Duration::from_secs(2);

/// The geometry of the main window, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Remembered {
    pub width: f64,
    pub height: f64,
    /// Absent on a first run, and dropped when it no longer lands on a monitor.
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    /// Restored *as well as* the size, which is why the size is never the maximized one:
    /// un-maximizing has to give back the window somebody had before they maximized it.
    #[serde(default)]
    pub maximized: bool,
}

impl Default for Remembered {
    fn default() -> Self {
        // The configured window size, so a first run and a discarded file agree.
        Self { width: 1024.0, height: 768.0, x: None, y: None, maximized: false }
    }
}

/// What the window is doing now, and what is already on disk.
///
/// Two values rather than a dirty flag: the comparison is the flag, and it also stops the
/// flusher rewriting an identical file every two seconds for the rest of the day.
static LATEST: Mutex<Option<Remembered>> = Mutex::new(None);
static WRITTEN: Mutex<Option<Remembered>> = Mutex::new(None);

/// One file per copy of the application.
///
/// Copies can run side by side now (`args::Args::wants_its_own_copy`), and two windows
/// writing to one file would each keep putting the other back — the last one moved wins for
/// two seconds, then the other flusher disagrees. Named after what makes the copy its own,
/// so the same copy comes back to the same corner of the screen and a copy that never passes
/// a flag keeps the plain name it has always had.
fn file_name() -> String {
    use std::hash::{Hash, Hasher};

    let args = crate::args::current();
    if !args.wants_its_own_copy() {
        return FILE.to_owned();
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    args.db.hash(&mut hasher);
    args.port.hash(&mut hasher);
    format!("window-{:016x}.json", hasher.finish())
}

fn path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    match app.path().app_data_dir() {
        Ok(dir) => Some(dir.join(file_name())),
        Err(e) => {
            tracing::debug!("no application data directory for the window state: {e}");
            None
        }
    }
}

/// The geometry from the last run, if there is one worth using.
///
/// Every failure is `None` — a missing file is a first run, and an unreadable or malformed
/// one is a first run too. There is nothing to tell anybody about it and nothing to fix:
/// the window opens at its configured size and the next resize writes a good file over the
/// bad one.
pub fn remembered(app: &tauri::AppHandle) -> Option<Remembered> {
    let path = path(app)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let state: Remembered = serde_json::from_str(&text)
        .inspect_err(|e| tracing::debug!(file = %path.display(), "ignoring the window state: {e}"))
        .ok()?;
    if !usable(&state) {
        tracing::debug!("ignoring a remembered window size that is too small to open");
        return None;
    }
    Some(state)
}

/// Whether a size is one a window can actually be opened at.
///
/// `is_finite` because these are floats read off a file: a `NaN` width passes every
/// comparison written the other way round and reaches the window builder.
fn usable(state: &Remembered) -> bool {
    state.width.is_finite()
        && state.height.is_finite()
        && state.width >= MIN_WIDTH
        && state.height >= MIN_HEIGHT
}

/// Apply what was remembered to the builder, before the window exists.
///
/// Size and position are set here rather than after the window is up, so it opens where it
/// belongs instead of appearing at the default and jumping. The position is still checked
/// afterwards by [`settle`] — whether it is on a monitor can only be asked of a real
/// window.
pub fn restore_into<'a, R: tauri::Runtime, M: Manager<R>>(
    builder: tauri::WebviewWindowBuilder<'a, R, M>,
    state: Option<Remembered>,
) -> tauri::WebviewWindowBuilder<'a, R, M> {
    let Some(state) = state else { return builder };
    let builder = builder.inner_size(state.width, state.height);
    match (state.x, state.y) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => builder.position(x, y),
        _ => builder,
    }
}

/// Put the window right once it exists, and start remembering where it goes.
pub fn settle(window: &WebviewWindow, state: Option<Remembered>) {
    if let Some(state) = state {
        // Desktop only, and not because of a build error: a phone has one window, it is
        // the screen, and it can be neither centred nor maximized. `center`, `maximize`,
        // `available_monitors` and `outer_position` do not exist on Android at all, which
        // is how the APK build found this — the desktop is where remembering geometry is
        // a feature and the only place these calls compile.
        #[cfg(desktop)]
        {
            // Centre rather than leave it: a window on an unplugged monitor is one nobody
            // can reach, and the taskbar's "move" trick is not something to expect of
            // anybody.
            if !on_a_monitor(window) {
                tracing::info!("the remembered window position is off every monitor; centring");
                let _ = window.center();
            }
            if state.maximized {
                let _ = window.maximize();
            }
        }
        // Seeded from the file rather than from the window, so a session that starts
        // maximized still knows the un-maximized size to write back.
        *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
        *WRITTEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
    } else {
        capture(window);
    }

    let closing = window.clone();
    window.on_window_event(move |event| {
        // The last word on where the window was, taken while there is still a window to
        // ask. `Destroyed` is too late — the geometry calls fail on a window that has gone.
        if let tauri::WindowEvent::CloseRequested { .. } = event {
            capture(&closing);
            flush(&closing.app_handle().clone());
        }
    });

    let watched = window.clone();
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(FLUSH_EVERY).await;
            capture(&watched);
            flush(&app);
        }
    });
}

/// Whether the window's top-left corner is on a monitor that exists.
///
/// The corner rather than the whole window on purpose: a window deliberately hanging off
/// the right-hand edge is somebody's arrangement, and moving it would be this module
/// overruling them. What is being caught is the window that is *entirely* somewhere there
/// is no longer a screen.
///
/// Anything that cannot be asked answers `true` — leave the window where it is. A guess
/// that re-centres a window every launch is worse than no guess.
#[cfg(desktop)]
fn on_a_monitor(window: &WebviewWindow) -> bool {
    let (Ok(pos), Ok(monitors)) = (window.outer_position(), window.available_monitors()) else {
        return true;
    };
    if monitors.is_empty() {
        return true;
    }
    monitors.iter().any(|monitor| {
        let at = monitor.position();
        let size = monitor.size();
        pos.x >= at.x
            && pos.y >= at.y
            && pos.x < at.x + size.width as i32
            && pos.y < at.y + size.height as i32
    })
}

/// Note where the window is now.
///
/// Two states are skipped rather than recorded, because both would be restored literally
/// and neither is what anybody meant. A **minimized** window has no useful geometry at all.
/// A **maximized** one has the size of the screen, and writing that down loses the size to
/// come back to when it is un-maximized — so the flag is updated and the size is left as
/// it was.
fn capture(window: &WebviewWindow) {
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);

    let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut next = latest.unwrap_or_default();
    next.maximized = maximized;

    if !maximized {
        let scale = window.scale_factor().unwrap_or(1.0);
        if let Ok(size) = window.inner_size() {
            let size = size.to_logical::<f64>(scale);
            next.width = size.width;
            next.height = size.height;
        }
        if let Ok(at) = window.outer_position() {
            let at = at.to_logical::<f64>(scale);
            next.x = Some(at.x);
            next.y = Some(at.y);
        }
    }

    if usable(&next) {
        *latest = Some(next);
    }
}

/// Write the current geometry, if it is not already what is on disk.
fn flush(app: &tauri::AppHandle) {
    let latest = *LATEST.lock().unwrap_or_else(|e| e.into_inner());
    let Some(state) = latest else { return };
    {
        let written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
        if *written == Some(state) {
            return;
        }
    }
    let Some(path) = path(app) else { return };
    if let Some(dir) = path.parent() {
        // The same directory the database is created in, and for the same reason: on a
        // first run it does not exist yet.
        let _ = std::fs::create_dir_all(dir);
    }
    match serde_json::to_vec(&state).map_err(std::io::Error::other).and_then(|bytes| std::fs::write(&path, bytes)) {
        Ok(()) => *WRITTEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(state),
        // Debug, not warn: a machine that cannot write here will fail on every flush for
        // the life of the process, and losing a window size is not worth a log nobody can
        // then read. The database has its own, louder, complaint about the same directory.
        Err(e) => tracing::debug!(file = %path.display(), "could not write the window state: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(width: f64, height: f64) -> Remembered {
        Remembered { width, height, ..Default::default() }
    }

    #[test]
    fn a_window_too_small_to_see_is_not_restored() {
        assert!(usable(&sized(1024.0, 768.0)));
        assert!(!usable(&sized(120.0, 768.0)));
        assert!(!usable(&sized(1024.0, 20.0)));
        // Dragged down to nothing, which is a thing a window will let you do.
        assert!(!usable(&sized(0.0, 0.0)));
    }

    #[test]
    fn nonsense_from_the_file_is_not_believed() {
        // Every comparison against NaN is false, so a check written as `width < MIN` would
        // let this through and hand a NaN to the window builder.
        assert!(!usable(&sized(f64::NAN, 768.0)));
        assert!(!usable(&sized(1024.0, f64::INFINITY)));
    }

    #[test]
    fn the_default_is_the_configured_window() {
        // Matches tauri.conf.json, so a discarded file and a first run open the same way.
        let fresh = Remembered::default();
        assert_eq!((fresh.width, fresh.height), (1024.0, 768.0));
        assert!(!fresh.maximized);
        assert_eq!(fresh.x, None);
    }

    #[test]
    fn a_file_without_a_position_is_still_a_size() {
        // What a first run writes before the window has ever been moved, and what an older
        // version of this file looks like. `serde(default)` is what keeps it readable.
        let state: Remembered = serde_json::from_str(r#"{"width":1280,"height":800}"#).unwrap();
        assert_eq!(state.width, 1280.0);
        assert_eq!(state.x, None);
        assert!(!state.maximized);
        assert!(usable(&state));
    }

    #[test]
    fn what_is_written_is_read_back_the_same() {
        let state = Remembered { width: 1280.0, height: 800.0, x: Some(-8.0), y: Some(24.0), maximized: true };
        let round_tripped: Remembered = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(state, round_tripped);
        // A negative x is a second monitor to the left, not a corrupt file.
        assert!(usable(&round_tripped));
    }
}
