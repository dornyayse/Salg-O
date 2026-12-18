//! The timing station on this machine, managed from any browser at the venue.
//!
//! # Why not straight from the browser
//!
//! The obvious answer to "manage the station from the web" is the browser's own Web Serial
//! or WebHID API, and it is the wrong one here for a reason that is not going away: both
//! are **secure-context only**. A page served from `http://192.168.1.9:1421` — which is
//! exactly how a helper at a venue reaches the machine running the race — cannot use
//! them at all. They also exist only in Chromium: no Firefox, no Safari, nothing on iOS.
//!
//! So the station stays where it is plugged in, and the machine it is plugged into offers
//! it over HTTP like everything else it owns. Any browser on the venue network manages it
//! — a phone, a Mac, the laptop at registration — over plain HTTP, with the role checks
//! that already exist. The one machine that must have drivers is the one with the cable
//! in it, which was always true.
//!
//! (Web Serial is still worth having one day for the *other* case: somebody with a station
//! on their own laptop, on the cloud's HTTPS page, running a small event with no app
//! installed. That is a different feature, and it does not replace this one.)
//!
//! # One station, held by the process
//!
//! A serial port is exclusive: whoever opens it has it. So the connection lives in the
//! server rather than in a request, and the routes below are ways of talking to the thing
//! it is holding. Connecting twice replaces the first connection rather than failing,
//! because the common reason to press it again is that the first attempt is wedged.
//!
//! # What the events buffer is for
//!
//! Card in, card out and the station's own chatter arrive whenever they arrive, and the
//! interface wants to show them. Rather than a long-lived stream — which on a venue's wifi
//! is a connection that drops and has to be nursed — the reader's events are kept in a
//! small ring here and handed out with the status. A browser polls every couple of
//! seconds and sees the same thing a stream would have shown it, and a phone that walks
//! out of range catches up when it comes back instead of reconnecting.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use steel_si::protocol::StationInfo;
use steel_si::protocol::system_data::Problem;
use steel_si::{DeviceCandidate, ReaderEvent, SiReader};
use tokio::sync::broadcast;

/// How many recent station events are kept for the interface to catch up on.
///
/// A card read is two events and an operator polls every couple of seconds, so this is
/// about a minute of a busy download tent — long enough to miss a poll and lose nothing,
/// short enough that it is never worth paging.
const EVENT_BUFFER: usize = 64;

/// How many times the station beeps when a card has been read and kept.
///
/// Two, following SPORTident's own convention: the station beeps once by itself when a
/// card lands on it, and a second pair says the read is done. One beep would be
/// indistinguishable from the card simply having arrived, which is the one thing the
/// person at the station must not be told wrongly — they take the card away on it.
const BEEPS_ON_READ: u8 = 2;

/// One thing the station said, with the moment it said it.
#[derive(Debug, Clone, Serialize)]
pub struct StationEvent {
    pub at: String,
    #[serde(flatten)]
    pub event: ReaderEvent,
}

/// What this machine is holding, if anything.
#[derive(Debug, Clone, Serialize)]
pub struct StationStatus {
    /// False when nothing is connected — the ordinary state of a machine with no cable.
    pub connected: bool,
    /// The device it was opened by, so an interface can show which cable this is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// When it was opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_at: Option<String>,
    /// Why the last attempt failed, when one did. Kept so the screen can say what
    /// happened rather than going quiet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The station went away without being let go — unplugged, or it stopped answering —
    /// and this machine is trying to open it again ([`StationHost::lost`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reconnecting: bool,
    /// When this machine gave up opening a lost station again ([`RECONNECT_FOR`]). The screens
    /// show it red for a while, then as no station.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disconnected_at: Option<String>,
    /// What the station said about itself when it was opened, when it would say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station: Option<StationInfo>,
    /// What is wrong with it as the station cards are read on, worst first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Problem>,
    /// The baud rate it answered at — not necessarily the one asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baud: Option<u32>,
    /// The most recent things the station said, oldest first.
    pub events: Vec<StationEvent>,
}

/// The one station this process is holding, and what it has been saying.
///
/// Cloneable and shared: a handle rather than the thing, so the routes and the reader's
/// own listener task hold the same station.
#[derive(Clone)]
pub struct StationHost {
    inner: Arc<Mutex<Held>>,
    /// Where a change goes the moment it happens, for the screens watching.
    ///
    /// The ring below is what a *late* client catches up from; this is how a client that is
    /// already there hears about a card while the runner is still holding it. Both exist on
    /// purpose — see [`station_http::stream`].
    signals: broadcast::Sender<StationStatus>,
}

impl Default for StationHost {
    fn default() -> Self {
        Self { inner: Arc::default(), signals: broadcast::channel(SIGNAL_BUFFER).0 }
    }
}

/// How many signals a slow screen may fall behind before it is cut loose.
///
/// A phone that went into a pocket stops reading its socket; the alternative to dropping it
/// is holding every card read since, for ever, in a machine running a race. It is told it
/// lagged and asks for the status again, which is exactly the catch-up the ring is for.
const SIGNAL_BUFFER: usize = 64;

#[derive(Default)]
struct Held {
    reader: Option<Link>,
    device: Option<String>,
    label: Option<String>,
    connected_at: Option<String>,
    error: Option<String>,
    events: VecDeque<StationEvent>,
    /// The card **on the station now**, as the frame announcing it described it.
    ///
    /// Set when one arrives and cleared when it leaves, because the difference matters:
    /// writing to a card needs the family the arrival frame named, and it needs the card
    /// to still be there. Remembering only the last one seen answers the first question
    /// and lies about the second — the station then NAKs a read of a card that is in
    /// somebody pocket.
    card_now: Option<steel_si::CardFamily>,
    /// Counts connections and releases, so a watcher can tell its own connection's end from
    /// one somebody asked for.
    connection: u64,
    /// Counts reconnect attempts started and cancelled; a retry loop stops when it changes.
    reconnect: u64,
    /// The baud rate the station was opened with, for opening it again.
    baud: u32,
    reconnecting: bool,
    disconnected_at: Option<String>,
    station: Option<StationInfo>,
}

/// What the station is: a station on a cable (or USB), spoken to in the SI protocol, or a
/// Reader BT this machine reached over Bluetooth. Both speak in [`ReaderEvent`]s; only the first
/// answers commands (the clock, the memory, writing a card).
#[derive(Clone)]
enum Link {
    Si(SiReader),
    /// A Reader BT through the platform's Bluetooth ([`PlatformBle`]): the APK.
    Platform(PlatformReaderBt),
    #[cfg(all(feature = "ble", not(target_os = "android")))]
    Bt(steel_si::reader_bt::link::ReaderBtLink),
}

impl Link {
    fn si(&self) -> Option<SiReader> {
        match self {
            Link::Si(reader) => Some(reader.clone()),
            Link::Platform(_) => None,
            #[cfg(all(feature = "ble", not(target_os = "android")))]
            Link::Bt(_) => None,
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<ReaderEvent> {
        match self {
            Link::Si(reader) => reader.subscribe(),
            Link::Platform(link) => link.events.subscribe(),
            #[cfg(all(feature = "ble", not(target_os = "android")))]
            Link::Bt(link) => link.subscribe(),
        }
    }

    async fn closed(&self) {
        match self {
            Link::Si(reader) => reader.closed().await,
            Link::Platform(link) => link.closed().await,
            #[cfg(all(feature = "ble", not(target_os = "android")))]
            Link::Bt(link) => link.closed().await,
        }
    }

    async fn shutdown(&self) {
        match self {
            Link::Si(reader) => reader.shutdown().await,
            Link::Platform(link) => link.shutdown().await,
            #[cfg(all(feature = "ble", not(target_os = "android")))]
            Link::Bt(link) => link.shutdown().await,
        }
    }
}

/// A Reader BT's device id: `bt:{the platform's id for it}`.
pub const READER_BT_PREFIX: &str = "bt:";

/// How this process reaches a Reader BT on a platform whose Bluetooth only its own code may
/// touch — **Android**, through `tauri-plugin-ble-reader` — installed by the application as
/// [`PlatformUsb`] is. The radio only: what the bytes mean is `steel_si`'s
/// [`Session`](steel_si::reader_bt::session::Session). Every call may block briefly.
pub trait PlatformBle: Send + Sync + 'static {
    /// Readers advertising within `seconds`: `(id, name)`.
    fn scan(&self, seconds: u32) -> anyhow::Result<Vec<(String, String)>>;
    fn connect(&self, id: &str) -> anyhow::Result<()>;
    /// Writes to the characteristic with this UUID, with response.
    fn write(&self, id: &str, characteristic: &str, data: &[u8]) -> anyhow::Result<()>;
    /// What was notified since the last call, by characteristic UUID, and whether the reader is
    /// still connected.
    fn poll(&self, id: &str) -> anyhow::Result<(bool, Vec<(String, Vec<u8>)>)>;
    fn disconnect(&self, id: &str);
}

static PLATFORM_BLE: OnceLock<Arc<dyn PlatformBle>> = OnceLock::new();

/// Install the platform's Bluetooth, once, at start-up.
pub fn use_platform_ble(platform: Arc<dyn PlatformBle>) {
    if PLATFORM_BLE.set(platform).is_err() {
        tracing::warn!("a platform Bluetooth provider was already installed; keeping the first");
    }
}

pub fn platform_ble() -> Option<&'static Arc<dyn PlatformBle>> {
    PLATFORM_BLE.get()
}

/// How often the platform's notifications are collected.
const BLE_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// A Reader BT held through the platform's Bluetooth: a task collects its notifications and
/// runs them through the shared [`Session`](steel_si::reader_bt::session::Session).
#[derive(Clone)]
struct PlatformReaderBt {
    id: String,
    events: broadcast::Sender<ReaderEvent>,
    closed: Arc<tokio::sync::Notify>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl PlatformReaderBt {
    async fn connect(platform: &'static Arc<dyn PlatformBle>, id: &str) -> Result<Self> {
        use steel_si::reader_bt::gatt::Characteristic;
        use steel_si::reader_bt::session::{Effect, Session};
        use steel_si::reader_bt::wire::encode;

        let owned = id.to_owned();
        tokio::task::spawn_blocking(move || platform.connect(&owned)).await??;
        let (events, _) = broadcast::channel(64);
        let link = Self {
            id: id.to_owned(),
            events,
            closed: Arc::new(tokio::sync::Notify::new()),
            stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        let write = move |id: String, request: steel_si::reader_bt::message::Request| {
            let characteristic = request.characteristic().uuid();
            let bytes = encode(&request);
            let _ = platform.write(&id, characteristic, &bytes);
        };
        {
            let id = link.id.clone();
            tokio::task::spawn_blocking(move || {
                for request in Session::start() {
                    write(id.clone(), request);
                }
            });
        }
        let running = link.clone();
        tokio::spawn(async move {
            let mut session = Session::new();
            while !running.stop.load(std::sync::atomic::Ordering::SeqCst) {
                let id = running.id.clone();
                let polled = tokio::task::spawn_blocking(move || platform.poll(&id)).await;
                let Ok(Ok((connected, notes))) = polled else { break };
                for (uuid, value) in notes {
                    let Some(kind) = Characteristic::from_uuid(&uuid) else { continue };
                    for effect in session.feed(kind, &value) {
                        match effect {
                            Effect::Event(event) => {
                                let _ = running.events.send(event);
                            }
                            Effect::Send(request) => {
                                let id = running.id.clone();
                                tokio::task::spawn_blocking(move || write(id, request));
                            }
                            Effect::Battery(_) => {}
                        }
                    }
                }
                if !connected {
                    break;
                }
                tokio::time::sleep(BLE_POLL).await;
            }
            running.closed.notify_waiters();
        });
        Ok(link)
    }

    async fn closed(&self) {
        let notified = self.closed.notified();
        if self.stop.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        notified.await;
    }

    async fn shutdown(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(platform) = platform_ble() {
            let id = self.id.clone();
            let _ = tokio::task::spawn_blocking(move || platform.disconnect(&id)).await;
        }
        self.closed.notify_waiters();
    }
}

impl Held {
    /// The status as it stands, carrying `events`.
    fn status(&self, events: Vec<StationEvent>) -> StationStatus {
        StationStatus {
            connected: self.reader.is_some(),
            device: self.device.clone(),
            label: self.label.clone(),
            connected_at: self.connected_at.clone(),
            reconnecting: self.reconnecting,
            disconnected_at: self.disconnected_at.clone(),
            error: self.error.clone(),
            problems: self.station.as_ref().map(StationInfo::problems).unwrap_or_default(),
            station: self.station.clone(),
            baud: self.reader.is_some().then_some(self.baud),
            events,
        }
    }
}

impl StationHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a device and starts listening to it, replacing whatever was held.
    ///
    /// `device` is a serial path (`/dev/ttyUSB0`, `COM3`), `hid:{vid}:{pid}`, or
    /// `usb:{platform name}` where the platform owns the device — which is what
    /// [`station_candidates`] hands out, so the interface never builds one.
    pub async fn connect(&self, device: &str, baud: u32) -> Result<()> {
        // Somebody chose a station: whatever was being retried is not wanted any more.
        self.stop_reconnecting();
        self.open_and_listen(device, baud, true).await
    }

    /// Opens `device` and starts listening, replacing whatever was held — the work of
    /// [`connect`](Self::connect), shared with the reconnect loop. `fresh` starts the event
    /// ring empty; a reconnect keeps it, because it may hold card reads the page has not
    /// collected yet (a phone in a pocket), and losing those would lose somebody's run.
    async fn open_and_listen(&self, device: &str, baud: u32, fresh: bool) -> Result<()> {
        // Whatever was held goes first: a serial port is exclusive, and connecting to the
        // same cable twice would otherwise fail with the previous connection's own grip.
        self.release().await;

        let (reader, baud, station) = open_link(device, baud).await.with_context(|| format!("opening {device}"))?;
        let label = if device.starts_with(READER_BT_PREFIX) {
            Some("SPORTident Reader BT".to_owned())
        } else {
            station_candidates().into_iter().find(|c| c.id == device).map(|c: DeviceCandidate| c.label)
        };

        {
            let mut held = self.inner.lock().expect("station lock");
            held.reader = Some(reader.clone());
            held.device = Some(device.to_owned());
            held.label = label;
            held.connected_at = Some(chrono::Utc::now().to_rfc3339());
            held.error = None;
            if fresh {
                held.events.clear();
            }
            held.baud = baud;
            held.station = station;
            held.reconnecting = false;
            held.disconnected_at = None;
            held.connection += 1;
        }
        let connection = self.inner.lock().expect("station lock").connection;

        // Hears the station going away. A reader keeps its own event sender, so the stream
        // below never ends on its own; the end of the connection is this.
        {
            let host = self.clone();
            let reader = reader.clone();
            tokio::spawn(async move {
                reader.closed().await;
                host.lost(connection);
            });
        }
        // The pill in every bar at the venue goes green here rather than within two seconds.
        self.publish(Vec::new());

        // One listener per connection, ended by the reader shutting down.
        let host = self.clone();
        let mut events = reader.subscribe();
        let listening = reader.clone();
        // Which card is on the station, counting from the first. Every arrival and every
        // departure moves it on, and a read carries the number it started under — see
        // below for what that is worth.
        let on_the_station = Arc::new(AtomicU64::new(0));
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let inserted = match &event {
                    ReaderEvent::CardInserted { family, .. } => {
                        host.card_arrived(*family);
                        Some(*family)
                    }
                    ReaderEvent::CardRemoved { .. } => {
                        on_the_station.fetch_add(1, Ordering::SeqCst);
                        host.card_left();
                        None
                    }
                    _ => None,
                };
                host.record(event);

                // A card arriving is the moment to read it, and the read has to happen
                // while it is still on the station — so it goes here rather than being
                // something an operator presses. The listener is not blocked by it: the
                // card can be lifted off and the removal must still be heard.
                if let Some(family) = inserted {
                    let reading = on_the_station.fetch_add(1, Ordering::SeqCst) + 1;
                    let generation = on_the_station.clone();
                    let reader = listening.clone();
                    let host = host.clone();
                    tokio::spawn(async move {
                        // A Reader BT sends the card's contents by itself; only a station on a
                        // cable has to be asked.
                        let Some(reader) = reader.si() else { return };
                        let read = reader.read_card(family).await;
                        // The card that was being read is not the card on the station any
                        // more. This is not a slow read to be kept — a station whose card
                        // has gone answers with whatever it has, and what came back was a
                        // real card number with **no punches at all**, recorded against a
                        // competitor who had in fact just run a course. Thrown away, and
                        // the read of the card that is actually there stands.
                        if generation.load(Ordering::SeqCst) != reading {
                            tracing::info!("dropped a card read: the card left mid-read");
                            return;
                        }
                        match read {
                            Ok(card) => {
                                tracing::info!(
                                    number = card.number,
                                    punches = card.punches.len(),
                                    "card read"
                                );
                                // Two beeps: the person holding the card cannot see the
                                // screen, and this is how they are told to take it away.
                                // After the event is recorded rather than before, so the
                                // sound means the read is kept and not merely finished —
                                // and a failure to beep is not a failure to read, so it
                                // is logged and nothing more.
                                host.record(ReaderEvent::CardRead { card });
                                if let Err(e) = reader.beep(BEEPS_ON_READ).await {
                                    tracing::warn!("could not beep the station: {e}");
                                }
                            }
                            // Recorded as an error rather than dropped: an operator
                            // watching the screen has to be able to tell a card that
                            // failed to read from one that was never held on long enough.
                            Err(e) => {
                                tracing::warn!("card read failed: {e}");
                                host.record(ReaderEvent::Error { message: e.to_string() });
                            }
                        }
                    });
                }
            }
        });

        tracing::info!(device, "timing station connected");
        Ok(())
    }

    /// Lets go of the station, so another program — or another attempt — can have it, and
    /// stops any attempt to open it again: somebody asked for it to be let go.
    pub async fn disconnect(&self) {
        self.stop_reconnecting();
        self.release().await;
    }

    fn stop_reconnecting(&self) {
        let mut held = self.inner.lock().expect("station lock");
        held.reconnect += 1;
        held.reconnecting = false;
        held.disconnected_at = None;
    }

    /// Lets go of whatever is held, leaving a reconnect loop running if there is one.
    async fn release(&self) {
        let (reader, device) = {
            let mut held = self.inner.lock().expect("station lock");
            let device = held.device.take();
            held.label = None;
            held.station = None;
            held.connected_at = None;
            held.connection += 1;
            (held.reader.take(), device)
        };
        if let Some(reader) = reader {
            reader.shutdown().await;
            tracing::info!("timing station released");
        }
        // The descriptor going out of scope closes this process's handle; the platform's
        // own claim on the device is a separate thing and outlives it. Left behind, the
        // next connection — or the next application — finds the station busy, and the
        // symptom is a reconnect that fails until the cable is pulled.
        if let Some(name) = device.as_deref().and_then(|d| d.strip_prefix(PLATFORM_USB_PREFIX))
            && let Some(platform) = platform_usb()
        {
            platform.release(name);
        }
        // And grey again, at once. A station released while a helper is watching from a
        // phone is exactly the moment a stale "listening" light is worst.
        self.publish(Vec::new());
    }

    /// The connection `connection` ended without anybody letting it go: the cable was pulled,
    /// or the station stopped answering. Mark it, let the platform's claim go, and try to open
    /// the same station again — for [`RECONNECT_FOR`], then give it up as disconnected
    /// ([`give_up`](Self::give_up)), unless somebody chooses otherwise first.
    fn lost(&self, connection: u64) {
        let (device, label, baud, token) = {
            let mut held = self.inner.lock().expect("station lock");
            if held.connection != connection {
                return; // released or replaced on purpose
            }
            held.connection += 1;
            held.reader = None;
            held.connected_at = None;
            held.card_now = None;
            held.reconnecting = true;
            held.reconnect += 1;
            held.error = Some(
                "The station was unplugged or stopped answering. Trying to connect again…".into(),
            );
            (held.device.clone(), held.label.clone(), held.baud, held.reconnect)
        };
        let Some(device) = device else { return };
        tracing::warn!(device, "timing station lost; trying to reconnect");
        if let Some(name) = device.strip_prefix(PLATFORM_USB_PREFIX)
            && let Some(platform) = platform_usb()
        {
            platform.release(name);
        }
        self.record(ReaderEvent::Error {
            message: "The station was unplugged or stopped answering. Trying to connect again…"
                .into(),
        });

        let host = self.clone();
        let since = std::time::Instant::now();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(RECONNECT_EVERY).await;
                if !host.still_reconnecting(token) {
                    return;
                }
                if since.elapsed() >= RECONNECT_FOR {
                    host.give_up(token);
                    return;
                }
                let candidates = tokio::task::spawn_blocking(station_candidates)
                    .await
                    .unwrap_or_default();
                let Some(found) = same_station(&candidates, &device, label.as_deref()) else {
                    continue; // not back yet
                };
                match host.open_and_listen(&found, baud, false).await {
                    Ok(()) => {
                        tracing::info!(device = found, "timing station reconnected");
                        return;
                    }
                    Err(e) => {
                        if !host.still_reconnecting_after_attempt(token, &device, label.clone()) {
                            return;
                        }
                        host.note_error(format!(
                            "The station was unplugged or stopped answering. Trying to connect again… ({e:#})"
                        ));
                    }
                }
            }
        });
    }

    /// Stops trying: the station is disconnected. Said in the event list, and kept as
    /// `disconnected_at` so the screens show it red for a while before it reads as no station.
    fn give_up(&self, token: u64) {
        {
            let mut held = self.inner.lock().expect("station lock");
            if held.reconnect != token {
                return;
            }
            held.reconnecting = false;
            held.device = None;
            held.label = None;
            held.disconnected_at = Some(chrono::Utc::now().to_rfc3339());
            held.error = Some("The station was disconnected.".into());
        }
        tracing::warn!("timing station not back; disconnected");
        self.record(ReaderEvent::Error { message: "The station was disconnected.".into() });
    }

    fn still_reconnecting(&self, token: u64) -> bool {
        let held = self.inner.lock().expect("station lock");
        held.reconnect == token && held.reconnecting
    }

    /// After a failed attempt: still ours to retry? The attempt let go of the device record,
    /// which is put back so the screen goes on saying which station is being waited for.
    fn still_reconnecting_after_attempt(&self, token: u64, device: &str, label: Option<String>) -> bool {
        let mut held = self.inner.lock().expect("station lock");
        if held.reconnect != token {
            return false;
        }
        held.reconnecting = true;
        held.device = Some(device.to_owned());
        held.label = label;
        true
    }

    /// The reader, for a route that wants to ask the station something.
    pub fn reader(&self) -> Option<SiReader> {
        self.inner.lock().expect("station lock").reader.as_ref().and_then(Link::si)
    }

    /// The card on the station at this moment, if there is one.
    pub fn card_on_station(&self) -> Option<steel_si::CardFamily> {
        self.inner.lock().expect("station lock").card_now
    }

    fn card_arrived(&self, family: steel_si::CardFamily) {
        self.inner.lock().expect("station lock").card_now = Some(family);
    }

    fn card_left(&self) {
        self.inner.lock().expect("station lock").card_now = None;
    }

    /// Records why an attempt failed, so the screen can say so.
    pub fn note_error(&self, message: impl Into<String>) {
        self.inner.lock().expect("station lock").error = Some(message.into());
        self.publish(Vec::new());
    }

    fn record(&self, event: ReaderEvent) {
        let arrived = StationEvent { at: chrono::Utc::now().to_rfc3339(), event };
        {
            let mut held = self.inner.lock().expect("station lock");
            held.events.push_back(arrived.clone());
            while held.events.len() > EVENT_BUFFER {
                held.events.pop_front();
            }
        }
        // Outside the lock. `send` takes no lock of its own but it does walk every
        // subscriber, and holding the station's mutex across that would put the reader's
        // listener task behind however many screens are watching.
        self.publish(vec![arrived]);
    }

    /// Tells whoever is watching, with the connection as it stands and what is new on it.
    ///
    /// `events` is **only what has just happened**, never the ring: a subscriber is sent the
    /// whole of it once when it arrives and appends from there, so a card read costs one
    /// card rather than the last sixty-four. An error means nobody is listening, which is
    /// the ordinary case on a machine with no screen open.
    fn publish(&self, events: Vec<StationEvent>) {
        let signal = self.inner.lock().expect("station lock").status(events);
        let _ = self.signals.send(signal);
    }

    /// The stream of changes, for a screen that would otherwise be asking every two seconds.
    pub fn subscribe(&self) -> broadcast::Receiver<StationStatus> {
        self.signals.subscribe()
    }

    pub fn status(&self) -> StationStatus {
        let held = self.inner.lock().expect("station lock");
        held.status(held.events.iter().cloned().collect())
    }
}

/// How this process reaches a USB device on a platform that will not let it open one.
///
/// **Android, and only Android.** There an application may not enumerate USB or open a
/// device: both belong to the user, granted per device through a dialogue that only the
/// Java side can raise. So the platform half lives in `tauri-plugin-si-usb`, and this is
/// the seam it plugs into.
///
/// A trait installed at start-up rather than a direct dependency, because the alternative
/// is `steel_event` — which is a library about races, and which the headless `steel_venue`
/// binary also builds — depending on Tauri to compile. The machine that has the platform
/// hands it over; the machine that has not is unchanged and this is never consulted.
pub trait PlatformUsb: Send + Sync + 'static {
    /// Stations the platform can see, in `steel_si`'s own terms so the list the interface
    /// reads is the same shape wherever it came from.
    fn stations(&self) -> anyhow::Result<Vec<DeviceCandidate>>;

    /// Open one and hand over the descriptor, asking the user if it has to.
    ///
    /// May block for as long as somebody takes to answer a dialogue.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    fn open(&self, id: &str) -> anyhow::Result<std::os::fd::OwnedFd>;

    /// Let go, so the next thing that wants the station can have it.
    fn release(&self, id: &str);
}

/// Set once, by the application that has a platform to ask. See [`PlatformUsb`].
static PLATFORM_USB: OnceLock<Arc<dyn PlatformUsb>> = OnceLock::new();

/// Install the platform's way of reaching USB devices.
///
/// Called by steel_app at start-up, before anything can ask for a station. Later calls are
/// ignored rather than replacing it: two of these would mean two things holding descriptors
/// for one cable.
pub fn use_platform_usb(platform: Arc<dyn PlatformUsb>) {
    if PLATFORM_USB.set(platform).is_err() {
        tracing::warn!("a platform USB provider was already installed; keeping the first");
    }
}

/// The installed provider, if this build has one and the application registered it.
pub fn platform_usb() -> Option<&'static Arc<dyn PlatformUsb>> {
    PLATFORM_USB.get()
}

/// Ids naming a device the platform has to open for us.
///
/// The rest of the id is the platform's own name for the device (`/dev/bus/usb/001/003`),
/// passed through untouched: vendor and product ids name a *model*, and two stations of the
/// same model on one hub would be one entry with the wrong one opening.
pub const PLATFORM_USB_PREFIX: &str = "usb:";

/// Everything this machine could open, from wherever it knows about devices.
///
/// On a desktop that is `steel_si`, reading `/dev` or the registry. On Android it is the
/// platform, because nothing else can see a USB device there — which is why this is not
/// simply `steel_si::candidates()` at the call site.
/// How often a lost station is looked for again.
const RECONNECT_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// How long a lost station is tried before it is given up as disconnected. Long enough for a
/// cable that was knocked out and pushed back; short enough that a station really gone is
/// said to be gone rather than "reconnecting" all afternoon.
pub const RECONNECT_FOR: std::time::Duration = std::time::Duration::from_secs(10);

/// The station that was lost, among what is plugged in now: the same device if it is back
/// under the same name (a serial port usually is), otherwise the one with the same label —
/// Android names a re-plugged device afresh, and the label carries its serial number —
/// otherwise the only SPORTident there is. Never something the machine cannot open.
fn same_station(candidates: &[DeviceCandidate], device: &str, label: Option<&str>) -> Option<String> {
    let open: Vec<&DeviceCandidate> = candidates.iter().filter(|c| c.unavailable.is_none()).collect();
    if let Some(same) = open.iter().find(|c| c.id == device) {
        return Some(same.id.clone());
    }
    if let Some(label) = label
        && let Some(same) = open.iter().find(|c| c.label == label)
    {
        return Some(same.id.clone());
    }
    let stations: Vec<&&DeviceCandidate> = open.iter().filter(|c| c.sportident).collect();
    match stations.as_slice() {
        [only] => Some(only.id.clone()),
        _ => None,
    }
}

pub fn station_candidates() -> Vec<DeviceCandidate> {
    if let Some(platform) = platform_usb() {
        match platform.stations() {
            Ok(found) => return found,
            Err(e) => {
                tracing::warn!("the platform could not list its USB devices: {e:#}");
                return Vec::new();
            }
        }
    }
    steel_si::candidates()
}

/// How long a station has to answer the first question before the other baud rate is tried.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1500);

/// Opens `device` at `baud` and asks the station to describe itself; when nothing answers,
/// tries the other rate a station speaks (38400 ↔ 4800) before settling.
///
/// A station set to 4800 used to be a cable that "connected" and then read nothing all
/// morning. Now the rate is found rather than chosen. When neither rate answers — an old
/// station that has no system data to give, or one still waking up — it is opened at the rate
/// asked for, as before, and cards are read as they arrive; the screen just has no
/// description to show. A USB-HID device has no baud rate and is probed once.
async fn open_answering(device: &str, baud: u32) -> Result<(SiReader, u32, Option<StationInfo>)> {
    let reader = open_device(device, baud).await?;
    let probed = reader.clone().with_timeout(PROBE_TIMEOUT).station_info().await;
    let first = match probed {
        Ok(info) => return Ok((reader, baud, Some(info))),
        Err(e) => e,
    };
    if device.starts_with("hid:") && !is_cp2110_id(device) {
        tracing::info!(device, "the station did not describe itself ({first})");
        return Ok((reader, baud, None));
    }
    let other = if baud == 4800 { 38400 } else { 4800 };
    close_for_reopening(device, &reader).await;
    if let Ok(reader) = open_device(device, other).await {
        if let Ok(info) = reader.clone().with_timeout(PROBE_TIMEOUT).station_info().await {
            tracing::info!(device, baud = other, "the station answered at the other baud rate");
            return Ok((reader, other, Some(info)));
        }
        close_for_reopening(device, &reader).await;
    }
    tracing::info!(device, baud, "the station did not describe itself at either baud rate ({first})");
    Ok((open_device(device, baud).await?, baud, None))
}

/// A `hid:{vid}:{pid}` that is one of SPORTident's CP2110 HID units: a UART behind HID, so it
/// has a baud rate like a serial station.
fn is_cp2110_id(device: &str) -> bool {
    let Some(rest) = device.strip_prefix("hid:") else { return false };
    let Some((vid, pid)) = rest.split_once(':') else { return false };
    match (u16::from_str_radix(vid, 16), u16::from_str_radix(pid, 16)) {
        #[cfg(feature = "wired")]
        (Ok(vid), Ok(pid)) => steel_si::transport::cp2110::is_cp2110(vid, pid),
        _ => false,
    }
}

/// Opens whatever the id names: a Reader BT over Bluetooth, or a station (probed, with the
/// baud-rate fallback).
async fn open_link(device: &str, baud: u32) -> Result<(Link, u32, Option<StationInfo>)> {
    if let Some(id) = device.strip_prefix(READER_BT_PREFIX) {
        if let Some(platform) = platform_ble() {
            return Ok((Link::Platform(PlatformReaderBt::connect(platform, id).await?), baud, None));
        }
        #[cfg(all(feature = "ble", not(target_os = "android")))]
        {
            let link = steel_si::reader_bt::link::ReaderBtLink::connect(id).await?;
            return Ok((Link::Bt(link), baud, None));
        }
        #[cfg(not(all(feature = "ble", not(target_os = "android"))))]
        {
            let _ = id;
            anyhow::bail!("this build cannot reach a Reader BT over Bluetooth");
        }
    }
    let (reader, baud, station) = open_answering(device, baud).await?;
    Ok((Link::Si(reader), baud, station))
}

/// Lets go of a device completely before it is opened again: the port is exclusive, and a
/// platform-owned USB device keeps its claim until it is released.
async fn close_for_reopening(device: &str, reader: &SiReader) {
    reader.shutdown().await;
    reader.closed().await;
    if let Some(name) = device.strip_prefix(PLATFORM_USB_PREFIX)
        && let Some(platform) = platform_usb()
    {
        platform.release(name);
    }
}

/// A build with no cable to a station (`wired` off: an iPhone's) reaches a Reader BT alone.
#[cfg(not(feature = "wired"))]
async fn open_device(device: &str, baud: u32) -> Result<SiReader> {
    let _ = baud;
    anyhow::bail!("this build reaches a station over Bluetooth only, and {device} is not one")
}

/// Opens whichever kind of device the id names.
#[cfg(feature = "wired")]
async fn open_device(device: &str, baud: u32) -> Result<SiReader> {
    if let Some(name) = device.strip_prefix(PLATFORM_USB_PREFIX) {
        let platform = platform_usb()
            .context("this build has no way to open a USB device the platform owns")?;

        #[cfg(any(target_os = "android", target_os = "linux"))]
        {
            let fd = platform.open(name)?;
            // Async because claiming the interface and configuring the line are themselves
            // USB transfers: there is no kernel driver here to have done them already.
            return Ok(SiReader::connect_usb_fd(fd, baud).await?);
        }
        #[cfg(not(any(target_os = "android", target_os = "linux")))]
        {
            let _ = (platform, name);
            anyhow::bail!("this platform does not hand out USB descriptors");
        }
    }
    #[cfg(not(target_os = "android"))]
    if is_cp2110_id(device)
        && let Some((vid, pid)) = device.strip_prefix("hid:").and_then(|r| r.split_once(':'))
    {
        let vid = u16::from_str_radix(vid, 16).context("the vendor id is hexadecimal")?;
        let pid = u16::from_str_radix(pid, 16).context("the product id is hexadecimal")?;
        return Ok(SiReader::connect_cp2110(vid, pid, baud).await?);
    }
    open(device, baud)
}

/// Opens whichever kind of device the id names.
#[cfg(feature = "wired")]
fn open(device: &str, baud: u32) -> Result<SiReader> {
    if let Some(rest) = device.strip_prefix("hid:") {
        let (vid, pid) = rest
            .split_once(':')
            .context("a hid device is named hid:{vendor}:{product}")?;
        let vid = u16::from_str_radix(vid, 16).context("the vendor id is hexadecimal")?;
        let pid = u16::from_str_radix(pid, 16).context("the product id is hexadecimal")?;

        // USB-HID is absent on Android: an app there does not get to claim a USB
        // interface without the platform's own permission dance, so `steel_si` compiles
        // that transport out. Refused by name rather than failing to build.
        #[cfg(not(target_os = "android"))]
        {
            return Ok(SiReader::connect_hid(vid, pid)?);
        }
        #[cfg(target_os = "android")]
        {
            let _ = (vid, pid);
            anyhow::bail!("this platform cannot open a USB-HID station");
        }
    }
    Ok(SiReader::connect_serial(device, baud)?)
}

/// What is plugged in, and whether this build could use it if anything were.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StationDevices {
    /// False on a platform with no way to reach a station — Android, today.
    pub supported: bool,
    /// Why not, when it is false. Written for somebody holding the device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported_reason: Option<String>,
    pub devices: Vec<DeviceCandidate>,
}

/// The baud rate SPORTident master stations speak at.
///
/// 38400 is what every modern station uses; 4800 is the old rate, offered because a club
/// with a station from 2005 is not an unusual club.
pub const DEFAULT_BAUD: u32 = 38400;

/// The routes, mounted by venue machines only — the cloud has no cable.
#[cfg(feature = "auth")]
pub mod http {
    use axum::extract::State;
    use axum::routing::{get, post};
    use axum::{Json, Router};

    use super::*;
    use crate::auth::AuthUser;
    use crate::http_error::{ApiError, ApiResult};

    /// Where the station lives: `/api/station`.
    pub const STATION_PATH: &str = "/api/station";

    #[derive(Debug, Deserialize)]
    pub struct ConnectRequest {
        pub device: String,
        #[serde(default)]
        pub baud: Option<u32>,
    }

    /// Mount **before** [`attach_auth`](crate::http::attach_auth).
    pub fn attach_station(router: Router, host: StationHost) -> Router {
        let routes = Router::new()
            .route(&format!("{STATION_PATH}/devices"), get(devices))
            .route(STATION_PATH, get(status).post(connect).delete(disconnect))
            .route(&format!("{STATION_PATH}/stream"), get(stream))
            .route(&format!("{STATION_PATH}/time"), post(set_time))
            .route(&format!("{STATION_PATH}/backup"), get(backup))
            .route(&format!("{STATION_PATH}/bluetooth-scan"), post(bluetooth_scan))
            .with_state(host);
        router.merge(routes)
    }

    /// `GET /api/station/stream` — the station's changes as they happen.
    ///
    /// # Why this exists beside `GET /api/station`
    ///
    /// The poll is two seconds, and two seconds is the wrong number for the one thing this
    /// carries: a card lands, and the screen at the desk has to ask *whose run was that*
    /// while the runner is still standing there with the stick in their hand. It is also two
    /// seconds of request per screen per event for the whole afternoon, on the wifi a race is
    /// being run over, and almost every one of them answers "nothing has happened".
    ///
    /// # Why server-sent events, and not WebTransport or a WebSocket
    ///
    /// **WebTransport cannot be used here at all.** It is HTTP/3 over QUIC and therefore TLS
    /// only, and the surface that most needs this is a helper's phone on
    /// `http://192.168.1.9:1421` — a venue machine serving plain HTTP, which is the ordinary
    /// case and the whole reason the station is offered over HTTP rather than through the
    /// browser's own serial API. A transport that requires a certificate would work on the
    /// deployment, which has no station, and not at the finish, which does.
    ///
    /// A WebSocket would work. SSE is chosen over it because this traffic is **one way** —
    /// the station talks, the screen listens — and because the browser reconnects an
    /// `EventSource` on its own, which is the behaviour a phone that went into a pocket
    /// needs. A socket would mean writing that reconnect, and writing it again in every
    /// client.
    ///
    /// # What is sent
    ///
    /// A [`StationStatus`] per message. The first carries the whole ring, so a screen that
    /// has just opened is immediately as up to date as one that has been watching; every
    /// message after it carries **only what has just happened** in `events`, so a card read
    /// costs one card rather than the last sixty-four. A client replaces the connection
    /// fields and appends the events — the same merge for the first message and for all the
    /// rest, since appending to nothing is the whole ring.
    ///
    /// The poll is deliberately **not** removed. It is what covers a client that lagged, a
    /// proxy that buffers, and a server too old to have this route — and once a screen is
    /// streaming it can slow down to a heartbeat rather than a question every two seconds.
    async fn stream(
        AuthUser(_claims): AuthUser,
        State(host): State<StationHost>,
    ) -> axum::response::Sse<impl tokio_stream::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>>
    {
        use tokio_stream::StreamExt as _;

        // Subscribed *before* the snapshot is taken, so a card read landing between the two
        // is delivered late rather than lost. The client merges by appending, and a repeat
        // of an event it already holds is recognised by its `at` — see `api/stationReads.ts`,
        // which has always had to be safe against seeing one twice.
        let changes = tokio_stream::wrappers::BroadcastStream::new(host.subscribe());
        let first = host.status();

        let body = tokio_stream::once(first)
            .chain(changes.filter_map(Result::ok))
            .map(|status| {
                // Serialisation cannot fail for this type; if it somehow did, an empty
                // comment frame is a better answer than tearing the stream down.
                Ok(axum::response::sse::Event::default()
                    .json_data(&status)
                    .unwrap_or_else(|_| axum::response::sse::Event::default().comment("unserialisable")))
            });

        // A comment every few seconds, so a phone's radio and anything between here and it
        // keep the connection rather than reclaiming an idle one. A finish with no cards is
        // otherwise silent for minutes at a time.
        axum::response::Sse::new(body).keep_alive(axum::response::sse::KeepAlive::default())
    }

    /// `GET /api/station/devices` — what is plugged into this machine.
    ///
    /// Candidates rather than confirmed stations: telling one from another USB-serial
    /// adapter means opening it, which takes it away from whatever has it. The operator
    /// knows which cable they plugged in.
    ///
    /// The answer carries whether this build can host a station at all, because "none
    /// found" and "this device cannot" are the same empty list and very different
    /// situations — see [`steel_si::can_host_station`]. On a desktop the list is exactly
    /// what it always was, with `supported: true` beside it.
    async fn devices(AuthUser(_claims): AuthUser) -> ApiResult<Json<StationDevices>> {
        Ok(Json(StationDevices {
            supported: steel_si::can_host_station(),
            unsupported_reason: steel_si::why_no_station().map(str::to_owned),
            devices: station_candidates(),
        }))
    }

    /// `GET /api/station` — what this machine is holding, and what it has heard.
    async fn status(
        State(host): State<StationHost>,
        AuthUser(_claims): AuthUser,
    ) -> ApiResult<Json<StationStatus>> {
        Ok(Json(host.status()))
    }

    /// `POST /api/station` — open a device and start listening.
    ///
    /// Not event-scoped: a station belongs to a machine, not to a race, and the same
    /// cable serves whichever event that machine is running. Any signed-in caller with a
    /// role somewhere on this machine may do it, including a venue sign-in — the person
    /// who plugs the cable in is the person at the download tent.
    async fn connect(
        State(host): State<StationHost>,
        AuthUser(claims): AuthUser,
        Json(body): Json<ConnectRequest>,
    ) -> ApiResult<Json<StationStatus>> {
        let baud = body.baud.unwrap_or(DEFAULT_BAUD);
        if let Err(e) = host.connect(&body.device, baud).await {
            let message = format!("{e:#}");
            host.note_error(message.clone());
            tracing::warn!(device = %body.device, by = %claims.sub, "station would not open: {e:#}");
            return Err(ApiError::BadRequest(message));
        }
        Ok(Json(host.status()))
    }

    /// `DELETE /api/station` — let go of it.
    async fn disconnect(
        State(host): State<StationHost>,
        AuthUser(_claims): AuthUser,
    ) -> ApiResult<Json<StationStatus>> {
        host.disconnect().await;
        Ok(Json(host.status()))
    }

    /// `POST /api/station/time` — read the station's clock, and offer to set it.
    ///
    /// The one piece of station housekeeping that decides whether a day's results are
    /// usable: punch times come from the station's clock, and a station an hour out
    /// produces a whole field of times that are wrong in the same direction and look
    /// plausible. Every operating guide has "check the clocks" as its first morning step.
    /// `GET /api/station/backup` — what the connected station keeps in its memory: the punches
    /// it gave, or for a readout station the cards it read.
    ///
    /// For the control, start or finish station somebody has carried back to the finish and
    /// plugged in to answer "did this card punch here?". Several seconds for a full memory; the
    /// station should not be read with cards meanwhile.
    async fn backup(
        State(host): State<StationHost>,
        AuthUser(_claims): AuthUser,
    ) -> ApiResult<Json<steel_si::reader::StationBackup>> {
        let reader = host.reader().ok_or_else(|| {
            ApiError::BadRequest("no station is connected to this machine".into())
        })?;
        Ok(Json(reader.read_backup().await.map_err(|e| ApiError::BadRequest(e.to_string()))?))
    }

    /// One Reader BT found by a scan: connect with `POST /api/station` and this `id`.
    #[derive(Debug, Serialize)]
    pub struct FoundReaderBt {
        pub id: String,
        pub label: String,
    }

    /// `POST /api/station/bluetooth-scan` — the Reader BTs advertising now, after listening for
    /// eight seconds (a reader advertises for twenty after its Service/OFF card, or after any
    /// card while nothing is connected to it).
    async fn bluetooth_scan(AuthUser(_claims): AuthUser) -> ApiResult<Json<Vec<FoundReaderBt>>> {
        if let Some(platform) = platform_ble() {
            let found = tokio::task::spawn_blocking(move || platform.scan(8))
                .await
                .map_err(|e| ApiError::BadRequest(e.to_string()))?
                .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
            return Ok(Json(
                found
                    .into_iter()
                    .map(|(id, name)| FoundReaderBt { id: format!("{READER_BT_PREFIX}{id}"), label: name })
                    .collect(),
            ));
        }
        #[cfg(all(feature = "ble", not(target_os = "android")))]
        {
            let found = steel_si::reader_bt::link::scan(std::time::Duration::from_secs(8))
                .await
                .map_err(|e| ApiError::BadRequest(e.to_string()))?;
            Ok(Json(
                found
                    .into_iter()
                    .map(|r| FoundReaderBt {
                        id: format!("{READER_BT_PREFIX}{}", r.id),
                        label: if r.name.is_empty() { "Reader BT".into() } else { r.name },
                    })
                    .collect(),
            ))
        }
        #[cfg(not(all(feature = "ble", not(target_os = "android"))))]
        {
            Err(ApiError::BadRequest("this machine cannot reach a Reader BT over Bluetooth".into()))
        }
    }

    async fn set_time(
        State(host): State<StationHost>,
        AuthUser(_claims): AuthUser,
    ) -> ApiResult<Json<serde_json::Value>> {
        let reader = host.reader().ok_or_else(|| {
            ApiError::BadRequest("no station is connected to this machine".into())
        })?;
        let now = chrono::Local::now();
        crate::station::set_station_time(&reader, now)
            .await
            .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
        Ok(Json(serde_json::json!({ "set_to": now.to_rfc3339() })))
    }
}

/// Sets a station's clock to `when`.
///
/// The wire format is the protocol's own: the station keeps a half-day clock with an
/// am/pm flag and a day-of-week, which is why this is not simply "seconds since
/// midnight". Sent as one command; the station answers with what it now believes.
pub async fn set_station_time(
    reader: &SiReader,
    when: chrono::DateTime<chrono::Local>,
) -> Result<()> {
    use chrono::{Datelike, Timelike};

    let seconds_since_midnight = when.num_seconds_from_midnight();
    let half_day = (seconds_since_midnight % 43_200) as u16;
    let pm = u8::from(seconds_since_midnight >= 43_200);
    // Sunday is 0 in the protocol, as it is in chrono's `num_days_from_sunday`.
    let weekday = when.weekday().num_days_from_sunday() as u8;

    let payload = vec![
        (when.year() % 100) as u8,
        when.month() as u8,
        when.day() as u8,
        // Day of week in the top bits, am/pm in the low one, as the protocol packs it.
        (weekday << 1) | pm,
        (half_day >> 8) as u8,
        (half_day & 0xFF) as u8,
        // Sub-second counter: zero, because a clock set over USB is not that precise and
        // pretending otherwise would be a lie with decimal places.
        0,
    ];

    reader
        .command(steel_si::Command::SetTime, payload)
        .await
        .context("the station did not accept the time")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_machine_with_no_cable_says_so_rather_than_failing() {
        let host = StationHost::new();
        let status = host.status();
        assert!(!status.connected);
        assert!(status.device.is_none());
        assert!(status.events.is_empty());
        // Letting go of nothing is not an error: the button means "make sure it is
        // released", and a machine that never had one is in that state already.
        host.disconnect().await;
        assert!(!host.status().connected);
    }

    #[tokio::test]
    async fn a_device_that_is_not_there_is_reported_not_panicked() {
        let host = StationHost::new();
        let failed = host.connect("/dev/steel-no-such-port", DEFAULT_BAUD).await;
        assert!(failed.is_err());
        host.note_error(format!("{:#}", failed.unwrap_err()));
        let status = host.status();
        assert!(!status.connected);
        assert!(status.error.is_some(), "the screen has something to say");
    }

    #[test]
    fn a_hid_id_is_parsed_and_a_serial_path_is_not_mistaken_for_one() {
        // Only the shape is under test here; opening either needs the hardware.
        assert!(open("hid:not-hex:0000", DEFAULT_BAUD).is_err());
        assert!(open("hid:10c4", DEFAULT_BAUD).is_err(), "a hid id names both halves");
    }

    fn candidate(id: &str, label: &str, sportident: bool, unavailable: bool) -> DeviceCandidate {
        DeviceCandidate {
            id: id.into(),
            label: label.into(),
            kind: steel_si::transport::DeviceKind::Serial,
            sportident,
            unavailable: unavailable.then(|| "no driver".to_owned()),
            driver_url: None,
        }
    }

    /// A serial port comes back under its own name.
    #[test]
    fn a_station_back_under_its_own_name_is_the_one() {
        let now = [candidate("COM4", "Other", true, false), candidate("COM3", "SPORTident", true, false)];
        assert_eq!(same_station(&now, "COM3", Some("SPORTident")).as_deref(), Some("COM3"));
    }

    /// Android names a re-plugged device afresh; its label still carries the serial number.
    #[test]
    fn a_re_plugged_phone_station_is_found_by_its_label() {
        let label = "SPORTident USB to UART Bridge Controller (597675)";
        let now = [
            candidate("usb:/dev/bus/usb/001/006", "SPORTident USB to UART Bridge Controller (170868)", true, false),
            candidate("usb:/dev/bus/usb/001/005", label, true, false),
        ];
        assert_eq!(
            same_station(&now, "usb:/dev/bus/usb/001/004", Some(label)).as_deref(),
            Some("usb:/dev/bus/usb/001/005")
        );
    }

    #[test]
    fn otherwise_the_only_station_there_is() {
        let now = [candidate("/dev/ttyS0", "Serial port", false, false), candidate("/dev/ttyUSB1", "SPORTident", true, false)];
        assert_eq!(same_station(&now, "/dev/ttyUSB0", Some("SPORTident 1")).as_deref(), Some("/dev/ttyUSB1"));
        // Two stations and neither is the one: wait rather than guess.
        let two = [candidate("/dev/ttyUSB1", "A", true, false), candidate("/dev/ttyUSB2", "B", true, false)];
        assert_eq!(same_station(&two, "/dev/ttyUSB0", Some("C")), None);
    }

    #[test]
    fn never_a_device_that_cannot_be_opened() {
        let now = [candidate("COM3", "SPORTident", true, true)];
        assert_eq!(same_station(&now, "COM3", Some("SPORTident")), None);
    }

    #[test]
    fn candidates_are_offered_without_opening_anything() {
        // Whatever this machine has, asking must be cheap and must not throw: a venue
        // laptop with nothing plugged in is the ordinary case.
        let _ = steel_si::candidates();
    }
}
