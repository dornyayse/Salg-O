//! Keeping a desktop machine that is running a race serving, with its window closed.
//!
//! Every few seconds: does this machine hold a race? While it does, a tray icon names it, and
//! closing the main window hides it there instead of quitting — the server, the station and
//! the sync carry on, which is what the helpers' phones and the cloud are talking to. When it
//! lets go, the icon goes and closing quits again. The desktop's counterpart of
//! `keep_running.rs`, decided the same way: from the lease, not by the page.
//! `docs/RACE_DAY_SYNC.md`, *A machine running the race*.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager as _};

/// As often as the phone asks, for the same reason: a race taken here is covered before
/// anybody reaches for the close button.
const EVERY: Duration = Duration::from_secs(10);

const TRAY: &str = "hosting";
const MAIN: &str = "main";

/// Whether this machine holds a race right now, as last seen. Read by the main window's close
/// handler, which has to answer at once.
static HOSTING: AtomicBool = AtomicBool::new(false);

/// Whether closing the main window should hide it rather than quit.
pub fn hosting() -> bool {
    HOSTING.load(Ordering::Relaxed)
}

pub async fn run(app: AppHandle, services: Arc<steel_event::Services>) {
    // What the tray says now; `None` while there is no tray.
    let mut shown: Option<String> = None;
    loop {
        let held = match steel_event::races_held_here(&services).await {
            Ok(held) => held,
            Err(e) => {
                tracing::debug!("could not list the races held here: {e}");
                tokio::time::sleep(EVERY).await;
                continue;
            }
        };
        let wanted = match held.as_slice() {
            [] => None,
            [one] => Some(one.name.clone()),
            many => Some(format!("{} verseny", many.len())),
        };
        HOSTING.store(wanted.is_some(), Ordering::Relaxed);
        if wanted != shown {
            let on_main = app.clone();
            let next = wanted.clone();
            // Tray icons belong to the main thread on every platform that has one.
            let posted = app.run_on_main_thread(move || show(&on_main, next.as_deref()));
            match posted {
                Ok(()) => {
                    tracing::info!(race = ?wanted, "tray icon for the race held here");
                    shown = wanted;
                }
                Err(e) => tracing::warn!("could not update the tray icon: {e}"),
            }
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// Puts the tray in step with `race`: an icon naming it, or none.
fn show(app: &AppHandle, race: Option<&str>) {
    let Some(race) = race else {
        app.remove_tray_by_id(TRAY);
        // Nothing holds the window in the tray any more. One hidden there would otherwise stay
        // hidden with no icon to bring it back by, and the program running unseen.
        if let Some(window) = app.get_webview_window(MAIN) {
            if !window.is_visible().unwrap_or(true) {
                open_main(app);
            }
        }
        return;
    };
    let tooltip = format!("{} · {race} — ezen a gépen fut", crate::APP_NAME);
    let menu = match menu(app, race) {
        Ok(menu) => menu,
        Err(e) => {
            tracing::warn!("could not build the tray menu: {e}");
            return;
        }
    };
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(&tooltip));
        let _ = tray.set_menu(Some(menu));
        return;
    }
    let mut builder = TrayIconBuilder::with_id(TRAY)
        .tooltip(&tooltip)
        .menu(&menu)
        // Left opens the window, as a tray icon does on Windows; right is the menu.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                open_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    if let Err(e) = builder.build(app) {
        tracing::warn!("could not put an icon in the tray: {e}");
    }
}

fn menu(app: &AppHandle, race: &str) -> tauri::Result<Menu<tauri::Wry>> {
    Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "race", format!("{race} — ezen a gépen fut"), false, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "open", format!("A {} megnyitása", crate::APP_NAME), true, None::<&str>)?,
            // Says what quitting costs, since the window that would have asked is closed.
            &MenuItem::with_id(app, "quit", "Kilépés — a verseny leáll ezen a gépen", true, None::<&str>)?,
        ],
    )
}

/// Brings the main window back from the tray, or from behind everything else.
pub fn open_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
