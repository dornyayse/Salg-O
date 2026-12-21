//! Steel desktop app (Tauri v2). The window loads the `steel_ui` frontend, which talks to the
//! Rust side over HTTP: on startup the app serves the shared [`steel_event::http`] API — the
//! same router as steel_online.
//!
//! **It is a web server, not only a window.** It binds `0.0.0.0:1421` (override with
//! `STEEL_APP_ADDR`; `127.0.0.1:1421` keeps it to this machine) and serves the **whole
//! frontend**. Anybody on the venue's network opens `http://<this machine>:1421` and gets the
//! same screens as the window on this laptop — no installer, no second copy of the data, and
//! everything they type goes to the machine running the event because it *is* that machine's
//! server. Exposing it is safe in the way that matters: every event route requires a verified
//! token and resolves the caller's role, exactly as steel_online does. What is
//! unauthenticated is what is harmless — the version, the mDNS peer list, the static files.
//!
//! A browser needs two things the window does not, and both ride in on `index.html` (see
//! [`serve_ui`]): to be told this page came from a steel_app rather than the cloud, so "the
//! local machine" means *this origin* and not the browser's own loopback, and to be told where
//! the machine is, so somebody can read the address out loud.
//!
//! **It keeps its own copy** — a database of its own, with the event routes served over it,
//! which is what makes race day possible. The [`sync`](steel_event::sync) loop keeps that copy
//! and the cloud's in step: mastering the events this machine has claimed, following the ones
//! another machine is running.
//!
//! **The token the loop uses** comes from the window, the frontend being the only place a
//! Firebase session exists: it hands the token down with `set_cloud_token` and refreshes it as
//! it rotates. A machine left running unattended keeps working for exactly as long as the
//! frontend keeps that token fresh, which is the honest limit of the arrangement.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::http::{header, StatusCode, Uri};
// `Manager` for `get_webview_window`, `Emitter` for telling that window something.
use tauri::{Emitter, Manager};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;
use steel_event::steel_si;

mod update_channel;
mod log_upload;
mod args;
// Keeping a phone that runs a race serving in the background.
#[cfg(target_os = "android")]
mod keep_running;
#[cfg(desktop)]
mod tray;

/// The application's name as people see it: the tray, the phone's notification. Not its
/// identity — the app id, `productName`, crates and storage stay "steel". The frontend's
/// counterpart is `steel_ui/src/lib/brand.ts`.
pub(crate) const APP_NAME: &str = "Salg-O";
// Joining the platform USB plugin to the station host. Every target; it installs nothing
// where the operating system opens its own devices. See the module header.
mod platform_ble;
mod platform_usb;
mod window_state;
// The print spooler, which is how a receipt printer is reached on Windows.
#[cfg(windows)]
mod windows_printers;
// A printer on a cable, driven from here: Linux and macOS (`usb_printer.rs`).
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod usb_printer;
// Wherever btleplug reaches the radio: the desktops, and an iPhone or iPad (CoreBluetooth).
// Android has its own plugin.
#[cfg(not(target_os = "android"))]
mod ble_printer;

/// The frontend built for **this window** — `steel_ui`'s `APP` build.
///
/// `steel_ui` is a TanStack Start app that builds three ways: an SSR server for
/// steel_online, and two prerendered SPAs. Only the SPAs are embeddable, since the desktop
/// app has no Node runtime to server-render with.
#[derive(RustEmbed)]
#[folder = "../steel_ui/dist/client"]
struct Ui;

/// The frontend built for **a browser on the venue network** — the `APP_HTTP` build. A separate
/// bundle rather than a runtime branch, for the reasons in `docs/FRONTEND_ENVIRONMENTS.md`.
#[derive(RustEmbed)]
#[folder = "../steel_ui/dist-http/client"]
struct UiHttp;

/// Which of the two bundles a request should get.
///
/// By `Host`, the only thing that distinguishes them: the window is moved onto
/// `http://localhost:1421` at start-up and a helper's phone reaches the same server on the LAN
/// address. Not by user-agent, which is the same WebKit either way on Linux.
///
/// Imperfect in one case — somebody opening `localhost:1421` in an ordinary browser on the
/// machine — which `environment()` reconciles at runtime rather than being guessed at here.
fn wants_window_bundle(headers: &axum::http::HeaderMap) -> bool {
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    // Strip the port; `localhost:1421` and a bare `localhost` are the same machine.
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    // A request with no Host at all is HTTP/1.0 or a bare probe; the window is the
    // safer answer, since it is the bundle that has always been served here.
    name.is_empty() || name == "localhost" || name == "127.0.0.1" || name == "[::1]" || name == "::1"
}

/// Default port the embedded HTTP server binds. `steel_ui` targets this via axios.
const HTTP_PORT: u16 = 1421;

/// Address to bind, from `STEEL_APP_ADDR` (e.g. `127.0.0.1:1421` to stay loopback-only),
/// default `0.0.0.0:1421` (reachable from LAN peers).
fn bind_addr() -> SocketAddr {
    let mut addr = std::env::var("STEEL_APP_ADDR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], HTTP_PORT)));
    // The command line is the most explicit thing anybody says to this program, so it wins
    // over the environment — and it is what lets a second copy be started from a shortcut
    // rather than from a shell with a variable set. See `args`.
    if let Some(port) = args::current().port {
        addr.set_port(port);
    }
    addr
}

/// Give a copy of its own its own WebView2 user-data folder.
///
/// The third resource a second copy collides over, and the only one not fixed by naming a
/// database and a port: WebView2 holds its profile folder — cookies, IndexedDB, the Firebase
/// session — exclusively, so a second process pointed at the same one gets no window at all.
///
/// Named after the database and port this copy was asked for, so it is **stable across
/// restarts** and the same second copy comes back signed in. A hash rather than the path, a path
/// not being a directory name. Only where a copy of its own was asked for, and Windows only —
/// elsewhere Tauri tells the webview where to put things.
#[cfg(windows)]
fn name_this_copys_webview_profile(identifier: &str) {
    use std::hash::{Hash, Hasher};

    if !args::current().wants_its_own_copy() {
        return;
    }
    // Somebody who set it themselves has already answered this question.
    if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
        return;
    }
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        // No such directory to put it in. WebView2 falls back to its own choice, which is
        // the shared one — so this copy may not get a window, and that is worth a line.
        tracing::warn!("no LOCALAPPDATA: this copy shares the webview profile and may not open");
        return;
    };

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    args::current().db.hash(&mut hasher);
    args::current().port.hash(&mut hasher);
    let tag = format!("{:016x}", hasher.finish());

    // The bundle identifier, passed in rather than written out here. It decides where Tauri
    // puts everything else this application owns, and a second copy of it in the source is a
    // second thing to change when it changes — the kind of miss that is noticed later, when a
    // rename moved the database and left this folder behind.
    let dir = std::path::Path::new(&local).join(identifier).join("webviews").join(&tag);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(dir = %dir.display(), "could not make this copy's webview profile: {e}");
        return;
    }
    tracing::info!(dir = %dir.display(), "this copy keeps its own webview profile");
    // SAFETY: called at the very top of `run`, before any thread is spawned and before the
    // webview exists — which is also the only moment WebView2 reads it.
    unsafe { std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &dir) };
}

/// The app version, parsed as semver from the workspace version (`CARGO_PKG_VERSION`).
fn app_version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("workspace version is valid semver")
}

/// Firebase project id, read from `tauri.conf.json` (`plugins.steel.firebaseProjectId`),
/// falling back to the `FIREBASE_PROJECT_ID` env var. `None` disables auth.
fn firebase_project_id(app: &tauri::App) -> Option<String> {
    app.config()
        .plugins
        .0
        .get("steel")
        .and_then(|v| v.get("firebaseProjectId"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .or_else(|| std::env::var("FIREBASE_PROJECT_ID").ok())
}

/// Serves the embedded `steel_ui` for any non-API path. Unknown paths fall back to
/// `index.html` so client-side (SPA) routes resolve. The `/api/*` routes are explicit
/// routes on the router, so they take precedence over this fallback.
async fn serve_ui(uri: Uri, headers: axum::http::HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    // An API path that matched no route is a 404, never the page. See
    // `steel_online::frontend` for what answering it with the page cost; this machine
    // serves the same frontend to the same clients and must not differ.
    if path == "api" || path.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "application/json")],
            r#"{"error":"no such API route on this machine"}"#,
        )
            .into_response();
    }
    let path = if path.is_empty() { "index.html" } else { path };
    let window = wants_window_bundle(&headers);
    // Both bundles are looked up through the same two closures, so the fallback to
    // `index.html` — which is what makes client-side routes resolve — cannot be right for
    // one of them and wrong for the other.
    let get = |name: &str| if window { Ui::get(name) } else { UiHttp::get(name) };
    let requested_page = path == "index.html" || get(path).is_none();

    match get(path).or_else(|| get("index.html")) {
        Some(file) => {
            let mime = file.metadata.mimetype();
            // Only the page itself is rewritten; assets go out byte for byte.
            let body = if requested_page {
                announce_self(&file.data).into_bytes()
            } else {
                file.data.into_owned()
            };
            ([(header::CONTENT_TYPE, mime.to_owned())], body).into_response()
        }
        None => (StatusCode::NOT_FOUND, "steel_ui not built").into_response(),
    }
}

/// Tells the page it was served by this app, and where this app is.
///
/// The same bundle is served by steel_online and by every steel_app, and from the browser's side
/// they are indistinguishable — while "the local machine" means something different in each: a
/// page served by the cloud must reach a steel_app on its own address, and one served *by* a
/// steel_app is already talking to one, where asking loopback would ask the phone in somebody's
/// pocket. A marker rather than an endpoint, because the frontend picks its API bases as it
/// loads and cannot wait for a request.
fn announce_self(page: &[u8]) -> String {
    let html = String::from_utf8_lossy(page);
    let address = steel_event::http::lan_address()
        .map(|ip| format!("{}://{ip}:{}", steel_event::http::served_scheme(), bind_addr().port()))
        .unwrap_or_default();

    let marker = format!(
        "<script>window.__STEEL_APP__={{\"origin\":location.origin,\"lan\":{}}};</script>",
        serde_json::to_string(&address).unwrap_or_else(|_| "\"\"".into()),
    );
    // Straight after `<head>`, before any stylesheet, preload or module. Anchored on the
    // *opening* tag: the prerendered shell omits `</head>` entirely, which is legal HTML5 and
    // silently defeated a version of this that looked for the closing one.
    match html.find("<head>") {
        Some(at) => {
            let at = at + "<head>".len();
            format!("{}{marker}{}", &html[..at], &html[at..])
        }
        // No head at all: put it first and let the parser build one, rather than serving
        // a page the frontend cannot tell the origin of.
        None => format!("{marker}{html}"),
    }
}

/// The event the window is told about a second launch on.
///
/// A scheme in the name so it cannot collide with an event any library emits.
#[cfg(desktop)]
const ALREADY_RUNNING_EVENT: &str = "steel://already-running";

/// Somebody started the application again while it was already running.
///
/// Bring the existing window to the front, and *say so* — a window quietly coming forward is
/// indistinguishable from having clicked the taskbar by accident, and somebody doing this at a
/// venue usually thinks the first copy has hung.
#[cfg(desktop)]
fn already_running(app: &tauri::AppHandle) {
    tracing::info!("a second copy of steel was started; this one is already running");
    let Some(window) = app.get_webview_window("main") else {
        // No main window: the headless shape of this binary, where there is nothing to
        // raise and nobody to tell.
        return;
    };
    // Minimised counts as running, and is the likeliest way to end up here.
    let _ = window.unminimize();
    let _ = window.set_focus();
    if let Err(e) = window.emit(ALREADY_RUNNING_EVENT, ()) {
        // The window is up and in front, which is most of the answer; only the sentence
        // is lost.
        tracing::warn!("could not tell the window about the second launch: {e}");
    }
}

/// One punch to put on a card: which control, and at what time of day.
#[derive(Debug, serde::Deserialize)]
struct DemoPunch {
    code: u16,
    /// Seconds since midnight, as the card stores it.
    seconds: u32,
}

/// `invoke("write_demo_punches", { punches, dayOfWeek })` — put a rehearsal run on the
/// card sitting on this machine's station.
///
/// **A Tauri command and not a route**, unlike everything else here. It is the only operation
/// that changes somebody's *property* rather than this machine's database — a card is carried
/// away afterwards and used at other people's events — and it exists for rehearsal. Over the IPC
/// bridge there is no route for a phone on the venue network to find and nobody to reason about:
/// the window is the whole of the access control, and it is on the machine the cable is in.
///
/// The card decides its own family and refuses what it cannot do — `SiReader::write_punches`
/// reads before it writes anything.
#[tauri::command]
async fn write_demo_punches(
    station: tauri::State<'_, HeldStation>,
    punches: Vec<DemoPunch>,
    day_of_week: Option<u8>,
) -> std::result::Result<steel_si::SiCard, String> {
    let reader = station
        .0
        .reader()
        .ok_or("no station is connected on this machine")?;
    // The card that is on the station *now*, as its arrival frame described it.
    // `write_punches` treats that as a hint about which read command to use and nothing
    // more; the card's own number decides where anything goes. Asking for the card
    // present rather than the last one seen is what stops this being a read of a card
    // that has gone back in somebody pocket — which the station answers with a NAK.
    let inserted_as = station
        .0
        .card_on_station()
        .ok_or("there is no card on the station — hold one against it and try again")?;

    let run: Vec<(u16, u32)> = punches.into_iter().map(|p| (p.code, p.seconds)).collect();
    reader
        .write_punches(inserted_as, &run, day_of_week.unwrap_or(0))
        .await
        .map_err(|e| e.to_string())
}

/// What `--cloud` was given: one of this build's named deployments, or a URL.
///
/// Deployments have names (`STEEL_CLOUD_CHOICES`) and those are what somebody picks inside the
/// app, so a name is matched first, ignoring case, and anything else is taken as an address — a
/// name also stays right when a deployment moves. Unrecognised names are *not* refused:
/// `--cloud https://…` must keep working, and a machine with its own choices should not be
/// second-guessed.
fn cloud_named(asked_for: &str) -> String {
    steel_event::cloud_choice::choices()
        .into_iter()
        .find(|choice| choice.label.eq_ignore_ascii_case(asked_for))
        .map(|choice| choice.url)
        .unwrap_or_else(|| asked_for.to_owned())
}

/// `invoke("set_cloud_token", { token, refreshToken })` — the frontend hands its session
/// down.
///
/// The ID token is what the loop sends and lasts an hour; the refresh token *is* the session,
/// and holding one is what lets this machine sign itself in with the window closed — which is
/// what the browser has been doing on its own behalf all along. `null` on sign-out drops both.
#[tauri::command]
fn set_cloud_token(
    state: tauri::State<'_, steel_event::CloudCredential>,
    token: Option<String>,
    refresh_token: Option<String>,
) {
    // A renewal keeps the session, a sign-out drops it: `CloudCredential::hand_down`.
    state.hand_down(token, refresh_token);
}

/// Where the app's own database lives: `STEEL_APP_DB`, else this platform's own place for
/// an application's data.
///
/// Not the working directory, which is wherever the process was started from — the desktop,
/// `C:\Windows\System32`, or somewhere the installed application cannot write at all, which
/// puts the race in a different file depending on how the app was launched.
///
/// `app_data_dir` is `%APPDATA%\{identifier}` on Windows, `~/.local/share/{identifier}` on Linux
/// and the private storage on Android — where each platform keeps exactly this, and where a
/// backup program already looks. The environment variable still wins, because `steel_venue` and
/// the process tests need to say where the file goes.
fn db_path(app: &tauri::AppHandle) -> std::path::PathBuf {
    // `--db` first: the command line is the most explicit thing anybody says to this
    // program and it is said last. See `args`.
    if let Some(from_argv) = args::current().db.as_deref() {
        return from_argv.into();
    }
    if let Ok(configured) = std::env::var("STEEL_APP_DB")
        && !configured.trim().is_empty()
    {
        return configured.into();
    }
    match app.path().app_data_dir() {
        Ok(dir) => {
            // Created here rather than assumed: on a first run the directory does not
            // exist, and redb reports a missing parent as a failure to open the database,
            // which reads like a corrupt file rather than a missing folder.
            if let Err(e) = std::fs::create_dir_all(&dir) {
                tracing::error!(dir = %dir.display(), "could not create the data directory: {e}");
            }
            dir.join("steel_app.redb")
        }
        Err(e) => {
            // No such directory on this platform, which should not happen. The old
            // behaviour is the fallback, and it says so rather than failing silently.
            tracing::error!("no application data directory: {e}; falling back to the working directory");
            "steel_app.redb".into()
        }
    }
}

/// Mounts every event route over this machine's own store.
///
/// The list itself lives in [`steel_event::http::attach_venue_machine_api`], because the
/// headless server a machine with no display runs has to serve exactly the same thing —
/// two copies of it would drift, and the drift would only show up at a race.
/// The station this process is holding.
///
/// Made here rather than inside the router so the window can reach the *same* connection:
/// a serial port is exclusive, and a second `StationHost` would be a second opener
/// fighting the first for the cable. The router gets this one, and so does the Tauri
/// command that writes a card — see [`write_demo_punches`].
#[derive(Clone)]
struct HeldStation(steel_event::StationHost);

async fn attach_event_api(
    app: axum::Router,
    services: Arc<steel_event::Services>,
    station: steel_event::StationHost,
) -> axum::Router {
    steel_event::http::attach_venue_machine_api_with(app, services, station)
}

/// Starts the loop that keeps this machine and the cloud in step — standing by while no
/// cloud is configured.
///
/// The address published to LAN clients is worked out rather than configured — it is the port
/// the server just bound, and advertising one it is not listening on sends every client on the
/// venue network to a closed door. `STEEL_LAN_URL` overrides it where the reachable address is
/// not the bound one: behind a reverse proxy, or on a machine with several interfaces.
fn start_sync(
    services: std::sync::Arc<steel_event::Services>,
    credential: steel_event::CloudCredential,
    addr: SocketAddr,
) {
    // Started with no cloud as well, standing by: a deployment chosen on this machine later
    // (`cloud_choice_http`) is picked up on the loop's next pass rather than at the next
    // launch — which on a phone, with no environment to start from, was every choice.
    let mut config = steel_event::sync::SyncConfig::standing_by(&services.instance_id);
    if config.cloud_url.is_empty() {
        tracing::info!("no cloud yet: this machine keeps to itself until one is chosen");
    }
    if config.lan_url.is_none() {
        config.lan_url = lan_url_for(addr);
    }
    tracing::info!(
        cloud = %config.cloud_url,
        instance = %config.instance_id,
        lan = config.lan_url.as_deref().unwrap_or("(none)"),
        "syncing with the cloud"
    );

    if credential.is_self_sufficient() {
        tracing::info!("this machine can sign itself in; it keeps syncing with nobody at it");
    } else {
        tracing::info!(
            "this machine signs in with the window's token: closing it stops the sync within the hour"
        );
    }

    // Minting runs beside the loop, not inside it: the loop asks for a token from within
    // the async runtime, and going and fetching one there would block a worker thread
    // driving the very calls that are waiting for it.
    tauri::async_runtime::spawn(credential.clone().keep_fresh());

    // Read on every call rather than held, so a session that arrives later — or a token
    // minted a moment ago — takes effect with nothing to restart.
    let read_token = move || credential.current();
    tauri::async_runtime::spawn(steel_event::sync::run(
        services,
        config,
        std::sync::Arc::new(read_token),
    ));
}

/// The address LAN clients should use for this machine.
///
/// A wildcard bind says nothing about *which* address to publish, so the machine asks the
/// operating system which interface it would reach the network on — without which a machine on
/// `0.0.0.0`, the default and what every venue installation is, published nothing and sent every
/// client on the same wifi through the cloud. A loopback bind still publishes nothing, correctly:
/// a machine listening only to itself has no address worth giving anybody.
fn lan_url_for(addr: SocketAddr) -> Option<String> {
    if addr.ip().is_loopback() {
        return None;
    }
    if addr.ip().is_unspecified() {
        let scheme = steel_event::http::served_scheme();
        return steel_event::http::lan_address().map(|ip| format!("{scheme}://{ip}:{}", addr.port()));
    }
    Some(format!("{}://{addr}", steel_event::http::served_scheme()))
}

/// Hosts a page in this window may open a second window for.
///
/// Only the sign-in handoff. `signInWithPopup` opens the Firebase auth handler on the project's
/// own domain and Google's account chooser walks through inside that same window, so only the
/// address it is *opened* with is checked and this is the whole list.
///
/// A leading dot means "any host under this domain"; without one, that host exactly. Not
/// decoration: a suffix test against a bare host matches `evilaccounts.google.com` as happily as
/// `accounts.google.com`, and the dot is what makes it a label boundary.
const POPUP_HOSTS: &[&str] = &[".firebaseapp.com", "auth.salg-o.hu", "accounts.google.com"];

fn is_sign_in_popup(url: &tauri::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    POPUP_HOSTS.iter().any(|allowed| match allowed.strip_prefix('.') {
        Some(_) => host.ends_with(allowed),
        None => host == *allowed,
    })
}

/// Create the window this application is.
///
/// Built here rather than by the configuration (`"create": false` in tauri.conf.json) because
/// one thing can only be said at build time: whether a page may open a second window.
///
/// A webview opens no popup by itself. Tauri asks this application about every `window.open`,
/// and with nothing to ask, wry marks the request handled and creates nothing — the call returns
/// null and `signInWithPopup` reports a blocked popup, which was most of "Google login does not
/// work on Windows".
///
/// So: allowed for the sign-in handoff, refused for everything else. Narrow rather than a
/// blanket yes, since this window loads the same frontend a venue's browsers do. Refusals are
/// logged, a silently absent popup being the failure this fixes.
fn open_main_window(app: &tauri::App) -> tauri::Result<()> {
    // Cloned so the builder is not holding a borrow of the application's configuration.
    let config = app.config().app.windows.first().cloned();
    let Some(config) = config else {
        // No window described at all: a headless build of this binary. Nothing to open, and
        // the HTTP server above is the whole of what it does.
        return Ok(());
    };

    let builder = tauri::WebviewWindowBuilder::from_config(app, &config)?;

    // Which port this copy serves on, before the page has run a line of its own. The page moves
    // itself onto this process's server (`auth/appOrigin`), and a constant 1421 would walk a
    // second copy onto the *first* one's server: same origin, same marker, a window quietly
    // operating somebody else's database.
    let builder = builder.initialization_script(format!(
        "window.__STEEL_PORT__ = {};",
        bind_addr().port()
    ));

    // Where it was when it was last closed, in place of the size in the configuration.
    // Read before the window is built so it opens there rather than appearing at the
    // default and jumping — see `window_state`.
    let remembered = window_state::remembered(app.handle());
    let builder = window_state::restore_into(builder, remembered);

    #[cfg(desktop)]
    let builder = builder.on_new_window(|url, _features| {
        if is_sign_in_popup(&url) {
            tauri::webview::NewWindowResponse::Allow
        } else {
            tracing::warn!(%url, "refused a request to open a second window");
            tauri::webview::NewWindowResponse::Deny
        }
    });

    let window = builder.build()?;
    // Correct a position no monitor covers any more, and keep writing the geometry down
    // as it changes. Only this window: see the module's header for why.
    window_state::settle(&window, remembered);
    // While this machine runs a race, closing the window puts it in the tray rather than
    // taking the server down with it — see `tray.rs`.
    #[cfg(desktop)]
    {
        let hiding = window.clone();
        window.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray::hosting() {
                    api.prevent_close();
                    let _ = hiding.hide();
                }
            }
        });
    }
    Ok(())
}

/// `invoke("list_printers")` — thermal printers this device has been paired with.
///
/// The window's own IPC rather than a route, for `write_demo_punches`'s reason: the printer is
/// paired to *this* device and nobody else could usefully ask — a helper's phone across the
/// venue network has its own Bluetooth and its own pairings. On Windows a receipt printer is a
/// **queue**, not a pairing; see `windows_printers`.
#[tauri::command]
async fn list_printers(
    app: tauri::AppHandle,
) -> std::result::Result<Vec<tauri_plugin_bt_print::Printer>, String> {
    #[cfg(windows)]
    let printers = {
        let _ = &app;
        windows_printers::list()?
    };
    #[cfg(not(windows))]
    let printers = {
        use tauri_plugin_bt_print::BtPrintExt as _;
        use tauri_plugin_si_usb::SiUsbExt as _;
        // A printer on the phone's cable (`tauri-plugin-si-usb`, Android; none elsewhere),
        // first: whoever plugged one in means to use it. Bluetooth refusing — switched off,
        // not permitted — is only an error where there is no such printer to offer instead.
        #[allow(unused_mut)]
        let mut printers: Vec<tauri_plugin_bt_print::Printer> = app
            .si_usb()
            .printers()
            .unwrap_or_default()
            .into_iter()
            .map(|p| tauri_plugin_bt_print::Printer { address: p.address, name: format!("{} (USB)", p.name), sportident: false })
            .collect();
        // And on a Linux or macOS desktop, driven from here (`usb_printer.rs`).
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        printers.extend(usb_printer::list().await);
        match app.bt_print().printers() {
            Ok(paired) => printers.extend(paired),
            Err(_) if !printers.is_empty() => {}
            Err(e) => return Err(e.to_string()),
        }
        printers
    };
    Ok(printers)
}

/// The prefix of a BLE printer's address, on every platform: `ble_printer` on a desktop and on
/// an iPhone or iPad, `tauri-plugin-bt-print`'s `printBle` on Android.
const BLE_PREFIX: &str = "ble:";

/// `invoke("scan_ble_printers")` — every Bluetooth LE device nearby, printers first, for the
/// printer card's search dialog. A few seconds; never part of `list_printers`, which is asked
/// whenever the card opens.
#[tauri::command]
async fn scan_ble_printers(app: tauri::AppHandle) -> std::result::Result<Vec<tauri_plugin_bt_print::BleDevice>, String> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = &app;
        ble_printer::scan().await
    }
    #[cfg(target_os = "android")]
    {
        use tauri_plugin_bt_print::BtPrintExt as _;
        // The plugin blocks for the scan; off the async runtime's threads.
        let found = tauri::async_runtime::spawn_blocking(move || app.bt_print().scan_ble(5))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        Ok(found
            .into_iter()
            .map(|d| tauri_plugin_bt_print::BleDevice { address: format!("{BLE_PREFIX}{}", d.address), ..d })
            .collect())
    }
}

/// `invoke("forget_ble_printer", { address })` — let go of a Bluetooth LE printer somebody
/// stopped using. Android's plugin holds none between slips, so there it is nothing.
#[tauri::command]
async fn forget_ble_printer(address: String) {
    #[cfg(not(target_os = "android"))]
    ble_printer::forget(&address).await;
    #[cfg(target_os = "android")]
    let _ = address;
}

/// `invoke("print_bytes", { address, data })` — send ESC/POS to one of them. Answers the paper's
/// state where the printer reports one (`ok`, `low`, `unknown`); a printer out of paper or offline
/// is refused before anything is sent.
///
/// Bytes, not text and not a document: what a slip says and how its accented letters are encoded
/// is decided in the frontend, where the template lives. `address` is whatever `list_printers`
/// handed out on this platform — a Bluetooth address on Android, a queue's name on Windows.
#[tauri::command]
async fn print_bytes(
    app: tauri::AppHandle,
    address: String,
    data: Vec<u8>,
) -> std::result::Result<String, String> {
    #[cfg(not(target_os = "android"))]
    if address.starts_with(BLE_PREFIX) {
        let _ = &app;
        return ble_printer::print(&address, &data).await.map(str::to_owned);
    }
    #[cfg(target_os = "android")]
    if let Some(ble) = address.strip_prefix(BLE_PREFIX) {
        use tauri_plugin_bt_print::BtPrintExt as _;
        let (app, ble) = (app.clone(), ble.to_owned());
        return tauri::async_runtime::spawn_blocking(move || app.bt_print().print_ble(&ble, &data))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string());
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if address.starts_with(usb_printer::PREFIX) {
        let _ = &app;
        return usb_printer::print(&address, &data).await.map(str::to_owned);
    }
    // A printer on the phone's cable: the platform's dialogue the first time, then the bytes.
    #[cfg(target_os = "android")]
    if address.starts_with(tauri_plugin_si_usb::USB_PRINTER_PREFIX) {
        use tauri_plugin_si_usb::SiUsbExt as _;
        let app = app.clone();
        return tauri::async_runtime::spawn_blocking(move || app.si_usb().print(&address, &data))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string());
    }
    #[cfg(windows)]
    {
        let _ = app;
        // The spooler's own word on the printer, asked before the job.
        return windows_printers::print(&address, &data).map(str::to_owned);
    }
    #[cfg(not(windows))]
    {
        use tauri_plugin_bt_print::BtPrintExt as _;
        app.bt_print().print(&address, &data).map_err(|e| e.to_string())
    }
}

/// `invoke("keep_running_status")` — can this phone's "running a race" notification be seen?
///
/// The window's IPC, like `list_printers`: it is about *this* phone's settings. Asked by
/// the race card, which offers to put a refused permission right (`keep_running.rs`).
#[tauri::command]
async fn keep_running_status(
    app: tauri::AppHandle,
) -> std::result::Result<tauri_plugin_keep_running::Status, String> {
    use tauri_plugin_keep_running::KeepRunningExt as _;
    tauri::async_runtime::spawn_blocking(move || app.keep_running().status())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// `invoke("keep_running_allow_notifications")` — Android's question, or its settings once it
/// may not be asked again. Answers `"prompt"` or `"settings"`.
#[tauri::command]
async fn keep_running_allow_notifications(app: tauri::AppHandle) -> std::result::Result<String, String> {
    use tauri_plugin_keep_running::KeepRunningExt as _;
    tauri::async_runtime::spawn_blocking(move || app.keep_running().allow_notifications())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// `invoke("play_update_check")` — has Google Play a newer version for this phone's user? The
/// window's IPC: it is about *this* phone. `tauri-plugin-play-update`.
#[tauri::command]
async fn play_update_check(
    app: tauri::AppHandle,
) -> std::result::Result<tauri_plugin_play_update::Check, String> {
    use tauri_plugin_play_update::PlayUpdateExt as _;
    tauri::async_runtime::spawn_blocking(move || app.play_update().check())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// `invoke("play_update_start")` — Play's own sheet, then the download in the background.
#[tauri::command]
async fn play_update_start(app: tauri::AppHandle) -> std::result::Result<bool, String> {
    use tauri_plugin_play_update::PlayUpdateExt as _;
    tauri::async_runtime::spawn_blocking(move || app.play_update().start())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// `invoke("play_update_complete")` — install it; Android restarts the app. The page asks first
/// whether a race is being run here.
#[tauri::command]
async fn play_update_complete(app: tauri::AppHandle) -> std::result::Result<(), String> {
    use tauri_plugin_play_update::PlayUpdateExt as _;
    tauri::async_runtime::spawn_blocking(move || app.play_update().complete())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// `invoke("desktop_sign_in_cloud")` — the deployment whose `/desktop-sign-in` page signs this
/// window in with Google: the one chosen on this machine, or the first real one when none is,
/// because a machine that syncs with nothing still belongs to somebody's account.
#[tauri::command]
fn desktop_sign_in_cloud() -> Option<String> {
    steel_event::cloud_choice::configured().or_else(steel_event::cloud_choice::first_real)
}

/// Build and run the Tauri application.
/// `invoke("network_throttle_state")` — the debug throttle on this machine's uplink
/// (`steel_event::throttle`). The window's own requests to the cloud follow it too
/// (`steel_ui/src/lib/throttle.ts`).
#[tauri::command]
fn network_throttle_state() -> steel_event::throttle::Status {
    steel_event::throttle::status()
}

/// `invoke("network_throttle_set", { throttle })` — until the app is closed, never longer.
#[tauri::command]
async fn network_throttle_set(throttle: steel_event::throttle::Throttle) -> Result<steel_event::throttle::Status, String> {
    steel_event::throttle::set(throttle).await.map_err(|e| format!("{e:#}"))?;
    Ok(steel_event::throttle::status())
}

/// `invoke("network_throttle_drop", { seconds })` — an outage now, stalling or cutting as set.
#[tauri::command]
async fn network_throttle_drop(seconds: u32) -> Result<steel_event::throttle::Status, String> {
    steel_event::throttle::drop_for(seconds).await.map_err(|e| format!("{e:#}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Best-effort subscriber so server/app logs are visible; ignore if already set.
    let _ = steel_event::Logger::init_from_env();

    // Asked what the flags are: answer, and do not open a window. Printed rather than
    // logged, because somebody who typed  is looking at a terminal.
    if args::current().help {
        println!("{}", args::USAGE);
        return;
    }

    // The configuration this build carries. Read here rather than further down because two
    // things need it before the application exists: the webview profile's folder just below,
    // and whether this build was given an update source at all.
    let context = tauri::generate_context!();

    // Before anything builds a webview, which is the only moment this can be decided.
    // Creating the context above builds none, so this is still early enough.
    #[cfg(windows)]
    name_this_copys_webview_profile(context.config().identifier.as_str());

    let builder = tauri::Builder::default();

    // One copy of *the* application, and as many copies of its own as anybody asks for.
    // Registered before anything else, as this plugin requires: a second copy hands its
    // arguments to the first and exits, and the first is told.
    //
    // Without it a second launch is not refused, it *lingers*. Each part fails on its own —
    // redb will not open a database another process holds, the port is bound, WebView2 will not
    // build a second window on the same user-data folder — and the process survives all three,
    // staying up with no window, no database and no server, having already advertised itself
    // over mDNS as this machine's steel.
    //
    // All three are collisions over *named resources*, so a copy that names its own database and
    // port collides over none of them: a legitimate second program, two races set up side by
    // side. The guard therefore applies to the ordinary launch, the icon with no arguments. See
    // [`args::Args::wants_its_own_copy`] and [`webview_data_dir`], the third resource, which has
    // to be given a name rather than merely not shared.
    #[cfg(desktop)]
    let builder = if args::current().wants_its_own_copy() {
        tracing::info!(
            db = args::current().db.as_deref().unwrap_or("(the usual one)"),
            port = args::current().port,
            "starting a copy of its own, beside whatever else is running"
        );
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            already_running(app);
        }))
    };

    // Opening a URL somewhere that is not this webview. Every target, unlike the plugin
    // above: it is on Android that it matters most, because that is where signing in with
    // Google has to happen in a real browser and where a plain link would replace the page
    // that is waiting for the result. See `steel_ui/src/lib/openExternally.ts`.
    let builder = builder.plugin(tauri_plugin_opener::init());

    // Permission to the SPORTident station plugged into a phone. Registered on every
    // target: off Android it is a plugin that reports there is nothing to ask, which keeps
    // the platform question inside the plugin rather than around this line.
    let builder = builder.plugin(tauri_plugin_si_usb::init());

    // A slip printer on the end of a Bluetooth serial link. Every target, like the one
    // above: off Android it reports that there is nothing to ask for.
    let builder = builder.plugin(tauri_plugin_bt_print::init());
    let builder = builder.plugin(tauri_plugin_ble_reader::init());

    // Keeping the phone serving while it runs a race. Every target, like the two above; the
    // loop that starts and stops it is `keep_running.rs`.
    let builder = builder.plugin(tauri_plugin_keep_running::init());

    // Google Play's in-app update, on a phone installed from Play. Every target, like the three
    // above; asked by the update banner through the `play_update_*` commands.
    let builder = builder.plugin(tauri_plugin_play_update::init());

    // Google sign-in the way the platform does it. On Android that is the Credential Manager
    // account picker — the system bottom sheet rather than a browser tab — which is the whole
    // reason for it: a sign-in that leaves the app and comes back does work, and does not feel
    // like the phone. Registered on every target; which flow a surface uses is decided in
    // `steel_ui/src/auth/surface.ts`, and the desktop keeps the loopback one.
    // Not on an iPhone or iPad, which sign in through the system browser (`Cargo.toml`).
    #[cfg(not(target_os = "ios"))]
    let builder = builder.plugin(tauri_plugin_google_auth::init());

    // Fetching and installing a newer copy of this application. Desktop only — the plugin
    // does not build for mobile, and on a phone installing a package is the store's job.
    //
    // **Registered only when this build was given an update source.** `tauri.updater.conf.json`
    // is merged in by the release workflow and not by a local `cargo build`, and the plugin does
    // not treat a missing `plugins.updater` as nothing to do — it fails to initialise, which
    // `run` reports by panicking before the window, the database or the server exist, so every
    // locally built copy died at start-up naming a plugin nobody had touched.
    //
    // A build with no source reports that honestly: the frontend reads the absent command as
    // "nowhere to update from" rather than a failed check every few hours (`api/updates.ts`).
    #[cfg(desktop)]
    let builder = match context.config().plugins.0.contains_key("updater") {
        true => builder.plugin(tauri_plugin_updater::Builder::new().build()),
        false => {
            tracing::info!(
                "no update source in this build's configuration, so it cannot replace itself"
            );
            builder
        }
    };

    builder
        .setup(|app| {
            let version = app_version();
            tracing::info!(%version, "starting steel_app");
            // Serve the shared HTTP API on Tauri's async runtime for the app's lifetime,
            // advertising over mDNS and browsing for peers (kept alive by this task).
            let addr = bind_addr();
            let version = version.to_string();
            let firebase_cfg = firebase_project_id(app).map(steel_event::FirebaseConfig::new);
            // Anything the environment already supplies — a headless machine's saved
            // session — and whatever the window hands down on top of it.
            let credential = steel_event::CloudCredential::from_env();
            app.manage(credential.clone());
            // Cloned for the task below, which outlives this closure and needs the handle
            // to ask the platform where an application keeps its data.
            let handle = app.handle().clone();

            // Before anything can ask for a station, and before the server that offers the
            // routes to ask with. On a phone this is the only way a station can be reached
            // at all; everywhere else it installs nothing.
            platform_usb::install(app.handle());
            platform_ble::install(app.handle());

            tauri::async_runtime::spawn(async move {
                let _advertiser = steel_event::discovery::Advertiser::start(
                    "steel_app",
                    addr.port(),
                    &[("version", version.as_str()), ("role", "desktop")],
                )
                .inspect_err(|e| tracing::warn!("mDNS advertise failed: {e}"))
                .ok();

                // Ready to look, looking only when somebody asks. The advert above is
                // continuous — a machine nobody can find is not on the network — and this
                // machine's own advert is what a search must leave out of its answer.
                let discovery = steel_event::discovery::Discovery::new().map(|d| {
                    match _advertiser.as_ref() {
                        Some(advert) => d.ignoring(advert.fullname()),
                        None => d,
                    }
                });
                let app = match discovery {
                    Ok(d) => steel_event::http::router_with_peers(std::sync::Arc::new(d)),
                    Err(e) => {
                        tracing::warn!("mDNS discovery failed, peers unavailable: {e}");
                        steel_event::http::router()
                    }
                };

                // Protect the API with Firebase auth when a project id is configured, and
                // mount the event routes over this machine's own database.
                // Carried out of the branch that builds it: the serving edge needs the
                // events to turn a slug in a URL into an id, and they exist only where a
                // database and a verifier both do. See `steel_event::event_handle`.
                let mut serving_events: Option<std::sync::Arc<steel_event::Services>> = None;
                let app = match firebase_cfg {
                    Some(cfg) => match steel_event::FirebaseVerifier::new(cfg).await {
                        Ok(v) => {
                            tracing::info!("Firebase auth enabled");
                            let path = db_path(&handle);
                            // The log beside the race's database: a desktop window has no
                            // console, so this file is the only log a race day leaves.
                            if std::env::var_os("STEEL_LOG_FILE").is_none()
                                && let Some(dir) = path.parent()
                                && let Err(e) = steel_event::log_to_file(&dir.join("logs").join("steel_app.log"))
                            {
                                tracing::warn!("could not keep a log file: {e:#}");
                            }
                            match steel_core::Core::open(&path) {
                                Ok(core) => {
                                    // The cloud's administrators count here too; otherwise the
                                    // list is `STEEL_SUPER_ADMIN_UIDS` on somebody's laptop,
                                    // empty on every machine that has run a race. See
                                    // `steel_event::remote_admin`.
                                    let services = steel_event::Services::new(core).with_remote_admins(
                                        std::sync::Arc::new(steel_event::RemoteAdmins::new()),
                                    );
                                    // The same machine after a restart, so a race it was
                                    // running is still its own.
                                    let services = std::sync::Arc::new(services.keeping_its_identity().await);
                                    tracing::info!(db = %path.display(), "local store open");
                                    serving_events = Some(services.clone());

                                    // Nothing to install and nothing to compile: the
                                    // formats are in this binary. Logged because the
                                    // version is now what decides whether a race synced
                                    // down from the cloud can be opened at all.
                                    tracing::info!(
                                        formats = steel_event::format_host::all().len(),
                                        version = env!("CARGO_PKG_VERSION"),
                                        "formats built in",
                                    );

                                    // Before the sync loop is built, so its first pass talks to
                                    // the chosen deployment rather than syncing once with the
                                    // environment's. `--cloud` wins over a stored choice, and
                                    // for this run only — the stored choice is left untouched,
                                    // so a shortcut carrying a flag does not quietly
                                    // reconfigure the machine. See `cloud_choice_http`.
                                    match args::current().cloud.as_deref() {
                                        Some(named) => {
                                            let url = cloud_named(named);
                                            steel_event::cloud_choice::choose(Some(url.clone()));
                                            tracing::info!(
                                                cloud = %url,
                                                asked_for = named,
                                                "using the deployment named on the command line"
                                            );
                                        }
                                        None => {
                                            // Nothing named: the first real deployment, on
                                            // the phone (no environment to name one in) and
                                            // on the desktop alike — production is what
                                            // almost everybody means, and a fresh laptop that
                                            // synced with nothing showed no choice at all.
                                            steel_event::cloud_choice::set_default(
                                                steel_event::cloud_choice::first_real(),
                                            );
                                            steel_event::cloud_choice_http::load(&services).await
                                        }
                                    }

                                    // This machine's log, to the cloud's administrators — on unless
                                    // turned off here (`log_upload`).
                                    if let Some(dir) = path.parent() {
                                        log_upload::start(
                                            dir.join("logs"),
                                            credential.clone(),
                                            services.instance_id.clone(),
                                            app_version().to_string(),
                                        );
                                    }
                                    start_sync(services.clone(), credential, addr);
                                    // A phone running a race keeps itself serving in the
                                    // background — see `keep_running.rs`.
                                    #[cfg(target_os = "android")]
                                    tauri::async_runtime::spawn(keep_running::run(handle.clone(), services.clone()));
                                    // A desktop one keeps serving from the tray — see `tray.rs`.
                                    #[cfg(desktop)]
                                    tauri::async_runtime::spawn(tray::run(handle.clone(), services.clone()));
                                    // Copies on this machine's own disk, taken on a
                                    // timer — see `steel_event::backup`.
                                    tauri::async_runtime::spawn(steel_event::backup::run(
                                        services.clone(),
                                    ));

                                    // One station, held by this process and reachable two
                                    // ways: the routes every device at the venue uses, and
                                    // the window's own IPC for the one thing that must not
                                    // be a route. Same connection either way — a serial
                                    // port has room for one opener.
                                    let station = steel_event::StationHost::new();
                                    handle.manage(HeldStation(station.clone()));
                                    let app =
                                        attach_event_api(app, services.clone(), station).await;
                                    // Deliberately here rather than inside
                                    // `attach_venue_machine_api`: this is the one route
                                    // the app serves and the headless `steel_venue` does
                                    // not. See `steel_event::cloud_choice_http`.
                                    let app = steel_event::attach_cloud_choice(
                                        app,
                                        services.clone(),
                                    );
                                    // Where the system browser hands a Google
                                    // authorization code to this window. Beside the route
                                    // above rather than in `attach_venue_machine_api`:
                                    // it exists for the app's own sign-in, and a headless
                                    // machine has no window to sign in.
                                    let app = steel_event::attach_google_handoff(
                                        app,
                                        std::sync::Arc::new(steel_event::HandoffSlot::new()),
                                    );
                                    // The way back from the deployment's sign-in page
                                    // (`/desktop-sign-in`): the desktop's for Google and
                                    // Apple, and the phone's for Apple — Android's own
                                    // picker knows only Google.
                                    let app = steel_event::attach_google_desktop_handoff(
                                        app,
                                        std::sync::Arc::new(steel_event::HandoffSlot::new()),
                                    );
                                    // This machine's own identity, minted on first run and
                                    // kept in its database. It is what lets somebody with
                                    // no account and no internet use the laptop in front of
                                    // them — from this machine only, which is where the
                                    // safety of it lives. See `steel_event::local_operator`.
                                    let operator =
                                        match steel_event::LocalOperator::load_or_create(
                                            &services.events.core_handle(),
                                        )
                                        .await
                                        {
                                            Ok(operator) => Some(std::sync::Arc::new(operator)),
                                            Err(e) => {
                                                tracing::error!(
                                                    "could not read this machine's identity, so \
                                                     signing in will be required: {e:#}"
                                                );
                                                None
                                            }
                                        };
                                    steel_event::http::attach_auth_with_operator(
                                        app,
                                        std::sync::Arc::new(v),
                                        steel_event::SuperAdmins::from_env(),
                                        Some(services),
                                        operator,
                                    )
                                }
                                Err(e) => {
                                    // The app still serves its window and the version
                                    // endpoint; what it cannot do is hold any data.
                                    // The likeliest cause by far now that copies may run
                                    // side by side: redb holds the file exclusively, so a
                                    // second copy pointed at the same `--db` gets this and
                                    // nothing else explains it.
                                    tracing::error!(
                                        db = %path.display(),
                                        "this copy has no database, so it can hold no races: {e:#} \
                                         — if another copy is already open on this file, give \
                                         this one its own with --db"
                                    );
                                    steel_event::http::attach_auth(
                                        app,
                                        std::sync::Arc::new(v),
                                        steel_event::SuperAdmins::from_env(),
                                        None,
                                    )
                                }
                            }
                        }
                        Err(e) => {
                            tracing::error!("Firebase auth init failed: {e}");
                            app
                        }
                    },
                    None => {
                        tracing::warn!("Firebase auth disabled: no project id configured");
                        app
                    }
                };

                // Serve the steel_ui frontend at `/` (and any non-API path).
                let app = app.fallback(serve_ui);
                // Counted here as in the cloud: race day happens on this machine, and what it
                // counts for the race it runs is sent up with its pushes (`docs/STATISTICS.md`).
                let app = match &serving_events {
                    Some(services) => steel_event::stats::attach(app, services.events.core_handle()),
                    None => app,
                };

                if let Err(e) =
                    steel_event::http::serve_router_for(addr, app, serving_events).await
                {
                    // Same shape as the database above: an address is exclusive, so a
                    // second copy on the same port never serves anything, and the window
                    // it does open talks to a server that is not there.
                    tracing::error!(
                        %addr,
                        "this copy is serving nothing: {e} — if another copy already has \
                         that address, give this one its own with --port"
                    );
                }
            });

            open_main_window(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_cloud_token,
            write_demo_punches,
            list_printers,
            print_bytes,
            scan_ble_printers,
            forget_ble_printer,
            keep_running_status,
            keep_running_allow_notifications,
            play_update_check,
            play_update_start,
            play_update_complete,
            desktop_sign_in_cloud,
            update_channel::update_channel_check,
            update_channel::update_channel_install,
            log_upload::log_upload_state,
            log_upload::log_upload_set,
            network_throttle_state,
            network_throttle_set,
            network_throttle_drop
        ])
        .run(context)
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command the window can call is declared to `tauri-build` and granted by a
    /// capability: one that is not is refused at runtime with "not allowed", which the update
    /// card read as "this build cannot update" and hid itself (`build.rs` explains the three
    /// places a command lives).
    #[test]
    fn every_command_is_declared_and_granted() {
        let source = include_str!("lib.rs");
        let start = source.find("generate_handler![").expect("the handler list") + "generate_handler![".len();
        let end = start + source[start..].find(']').expect("its end");
        let manifest = include_str!("../build.rs");
        let granted = format!("{}{}", include_str!("../capabilities/default.json"), include_str!("../capabilities/desktop.json"));
        let mut checked = 0;
        for entry in source[start..end].split(',') {
            let name = entry.trim().rsplit("::").next().unwrap_or("").trim();
            if name.is_empty() {
                continue;
            }
            checked += 1;
            assert!(manifest.contains(&format!("\"{name}\"")), "{name} is not declared in build.rs");
            let permission = format!("\"allow-{}\"", name.replace('_', "-"));
            assert!(granted.contains(&permission), "{name} is not granted by a capability ({permission})");
        }
        assert!(checked >= 10, "read only {checked} commands off the handler list");
    }

    /// The sign-in popup is let through, and nothing else is.
    ///
    /// Both halves fail in opposite directions: too narrow and Google sign-in is a button that
    /// does nothing, too broad and any page this window loads can put a window with no address
    /// bar on somebody's screen.
    #[test]
    fn only_the_sign_in_handoff_may_open_a_window() {
        let allowed = [
            "https://steel-77f4f.firebaseapp.com/__/auth/handler?apiKey=x",
            "https://auth.salg-o.hu/__/auth/handler?apiKey=x",
            "https://accounts.google.com/o/oauth2/auth?client_id=x",
        ];
        for url in allowed {
            assert!(is_sign_in_popup(&url.parse().unwrap()), "should allow {url}");
        }

        let refused = [
            "https://example.com/",
            // The suffix check must be a suffix of a *label*, not of the string: this is
            // somebody else's domain and the naive `ends_with` would take it.
            "https://evilfirebaseapp.com/",
            "https://evilauth.salg-o.hu/",
            "https://auth.salg-o.hu.evil.test/",
            "https://accounts.google.com.evil.test/",
            // The other direction, and the one a suffix test gets wrong: a host somebody
            // else can register that ends with the string being looked for.
            "https://evilaccounts.google.com/",
            "http://localhost:1421/events",
            // Plain HTTP to the real host: a popup opened over a link that can be rewritten
            // in transit is not the sign-in handoff, whatever it is addressed to.
            "http://accounts.google.com/o/oauth2/auth",
            "about:blank",
        ];
        for url in refused {
            assert!(!is_sign_in_popup(&url.parse().unwrap()), "should refuse {url}");
        }
    }

    /// The capability actually covers the address this window moves itself to.
    ///
    /// The failure that took Google sign-in out on Windows, invisibly: the window moves onto
    /// `http://localhost:1421` so Firebase accepts the origin, Tauri then classes the page as
    /// *remote*, and a remote page is refused every command unless a capability names it — after
    /// being served the frontend, so the application looks fine and stops answering.
    ///
    /// So both halves are pinned together here — the port the server binds and the pattern the
    /// capability grants, compared with Tauri's own matcher. Changing either alone fails this.
    #[test]
    fn the_capability_covers_the_origin_the_window_moves_to() {
        let file = include_str!("../capabilities/default.json");
        let capability: serde_json::Value = serde_json::from_str(file).unwrap();
        let patterns: Vec<String> = capability["remote"]["urls"]
            .as_array()
            .expect("the capability must grant remote access at all")
            .iter()
            .map(|u| u.as_str().unwrap().to_string())
            .collect();

        let covers = |url: &str| {
            let url: url::Url = url.parse().unwrap();
            patterns.iter().any(|pattern| {
                let init = urlpattern::UrlPatternInit::parse_constructor_string::<regex::Regex>(
                    pattern, None,
                )
                .unwrap();
                urlpattern::UrlPattern::<regex::Regex>::parse(init, Default::default())
                    .unwrap()
                    .test(urlpattern::UrlPatternMatchInput::Url(url.clone()))
                    .unwrap()
            })
        };

        // Where the window ends up, on the port this binary serves.
        let port = HTTP_PORT;
        assert!(covers(&format!("http://localhost:{port}/")));
        assert!(covers(&format!("http://localhost:{port}/events/abc")));
        // The sign-in window, which is opened with a marker on the query string. A pattern
        // that matched the path but not the query would fail only during a sign-in.
        assert!(covers(&format!("http://localhost:{port}/login?google=1")));
        assert!(covers(&format!("http://127.0.0.1:{port}/login")));

        // And nothing else. A page fetched from somewhere else must not be able to drive
        // the application, which is the reason remote access is off by default.
        assert!(!covers("https://example.com/"));
        assert!(!covers(&format!("http://192.168.1.9:{port}/login")));
    }

    /// Headers as the app's own window sends them.
    fn window_host() -> axum::http::HeaderMap {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(axum::http::header::HOST, "localhost:1421".parse().unwrap());
        headers
    }

    /// Headers as a helper's phone on the venue network sends them.
    fn lan_host() -> axum::http::HeaderMap {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(axum::http::header::HOST, "192.168.1.9:1421".parse().unwrap());
        headers
    }

    /// The window and the network get *different bundles*, and the rule that decides is
    /// the Host. Worth a test of its own: the two builds differ only in a constant, so a
    /// mix-up would not fail to render — it would render the wrong set of features, which
    /// is the kind of thing found at a venue rather than here.
    #[test]
    fn the_window_and_the_network_are_told_apart_by_host() {
        assert!(wants_window_bundle(&window_host()));
        let mut bare = axum::http::HeaderMap::new();
        bare.insert(axum::http::header::HOST, "localhost".parse().unwrap());
        assert!(wants_window_bundle(&bare));
        bare.insert(axum::http::header::HOST, "127.0.0.1:1421".parse().unwrap());
        assert!(wants_window_bundle(&bare));
        // No Host at all: the window, which is what this server has always answered with.
        assert!(wants_window_bundle(&axum::http::HeaderMap::new()));

        assert!(!wants_window_bundle(&lan_host()));
        let mut named = axum::http::HeaderMap::new();
        named.insert(axum::http::header::HOST, "finish.local:1421".parse().unwrap());
        assert!(!wants_window_bundle(&named));
        // A name that merely *contains* localhost is somebody else's host.
        named.insert(axum::http::header::HOST, "notlocalhost:1421".parse().unwrap());
        assert!(!wants_window_bundle(&named));
    }

    #[tokio::test]
    async fn both_bundles_are_served_and_the_marker_rides_on_each() {
        for headers in [window_host(), lan_host()] {
            let res = serve_ui("/".parse().unwrap(), headers).await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let html = String::from_utf8_lossy(&body);
            // Whichever bundle it is, it must still be told it was served by this app.
            assert!(html.contains("__STEEL_APP__"), "the marker is missing");
        }
    }

    #[tokio::test]
    async fn serves_index_at_root() {
        let res = serve_ui("/".parse().unwrap(), window_host()).await;
        assert_eq!(res.status(), StatusCode::OK);
        let ct = res.headers().get(header::CONTENT_TYPE).unwrap().to_str().unwrap();
        assert!(ct.contains("text/html"), "got {ct}");
    }

    /// A feature that is not configured must not answer with the web page.
    ///
    /// Pairing is the case in hand — it is mounted only where a key is configured, which is
    /// never on this machine — but the rule is general, and the failure it prevents is a
    /// client reading a page as data and believing it.
    #[tokio::test]
    async fn an_unrouted_api_path_is_not_answered_with_the_page() {
        let res = serve_ui("/api/auth/pairing".parse().unwrap(), window_host()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let kind = res.headers().get(header::CONTENT_TYPE).unwrap().to_str().unwrap();
        assert!(kind.contains("json"), "got {kind}");
    }

    #[tokio::test]
    async fn unknown_path_falls_back_to_index() {
        // SPA client route → index.html (200), not 404.
        let res = serve_ui("/events/123".parse().unwrap(), window_host()).await;
        assert_eq!(res.status(), StatusCode::OK);
    }
}
