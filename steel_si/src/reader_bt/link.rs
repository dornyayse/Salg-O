//! A Reader BT connected by **this machine** over Bluetooth Low Energy, as a station.
//!
//! The protocol is [`reader_bt`](super)'s; this is the Bluetooth around it, through `btleplug`
//! (WinRT on Windows, BlueZ on Linux), for the desktop app, whose webview has no Web Bluetooth.
//! It speaks in [`ReaderEvent`]s — a card in, the card read, the card out — so the machine's
//! station holds a Reader BT as it holds a cable station, and every read takes the same path.
//!
//! What the notifications mean and what to write back is [`Session`]'s, shared with the
//! Android plugin's path.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use btleplug::api::{Central, CentralEvent, Characteristic as BleCharacteristic, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use tokio::sync::{Mutex, Notify, broadcast};
use uuid::Uuid;

use super::gatt::{self, Characteristic};
use super::message::Request;
use super::session::{Effect, Session};
use super::wire::encode;
use crate::error::{Error, Result};
use crate::reader::ReaderEvent;

/// A Reader BT seen while scanning.
#[derive(Debug, Clone, serde::Serialize)]
pub struct FoundReader {
    /// How to connect to it: the platform's own id for the peripheral.
    pub id: String,
    pub name: String,
}

fn ble_error(what: &str) -> impl Fn(btleplug::Error) -> Error + '_ {
    move |e| Error::Bluetooth(format!("{what}: {e}"))
}

/// **One adapter for the process.** On Windows (WinRT) the devices an adapter knows are the
/// ones *that adapter object* saw while scanning: a second one, made to connect with, knows
/// none of them, and a Reader BT found a moment ago was "not in range". BlueZ keeps one list
/// for the system, so Linux never showed it.
static ADAPTER: tokio::sync::OnceCell<Adapter> = tokio::sync::OnceCell::const_new();

async fn adapter() -> Result<Adapter> {
    ADAPTER
        .get_or_try_init(|| async {
            let manager = Manager::new().await.map_err(ble_error("Bluetooth is not available"))?;
            manager
                .adapters()
                .await
                .map_err(ble_error("Bluetooth is not available"))?
                .into_iter()
                .next()
                .ok_or_else(|| Error::Bluetooth("this machine has no Bluetooth adapter".into()))
        })
        .await
        .cloned()
}

/// How long connecting looks for a reader the adapter does not know yet: a remembered one
/// after a restart, where nothing has scanned.
const FIND_FOR: Duration = Duration::from_secs(8);

/// The peripheral `id` as this adapter knows it.
async fn known(central: &Adapter, id: &str) -> Result<Option<Peripheral>> {
    let all = central.peripherals().await.map_err(ble_error("could not list Bluetooth devices"))?;
    Ok(all.into_iter().find(|p| p.id().to_string() == id))
}

fn uuid(text: &str) -> Uuid {
    Uuid::parse_str(text).expect("the Reader BT's UUIDs are valid")
}

/// Reader BTs advertising now, found within `duration` — the reader advertises for twenty
/// seconds after its Service/OFF card, or after any card while it is not connected.
pub async fn scan(duration: Duration) -> Result<Vec<FoundReader>> {
    let central = adapter().await?;
    central
        .start_scan(ScanFilter { services: vec![uuid(gatt::SETTINGS_SERVICE)] })
        .await
        .map_err(ble_error("could not scan"))?;
    tokio::time::sleep(duration).await;
    let _ = central.stop_scan().await;
    let mut found = Vec::new();
    for peripheral in central.peripherals().await.map_err(ble_error("could not scan"))? {
        let properties = peripheral.properties().await.ok().flatten();
        let name = properties.as_ref().and_then(|p| p.local_name.clone()).unwrap_or_default();
        let offers = properties.as_ref().is_some_and(|p| p.services.contains(&uuid(gatt::SETTINGS_SERVICE)));
        if offers || name.starts_with(gatt::NAME_PREFIX) {
            found.push(FoundReader { id: peripheral.id().to_string(), name });
        }
    }
    Ok(found)
}

/// A connected Reader BT. Cloneable; the notification task lives until [`shutdown`] or the
/// reader goes away.
///
/// [`shutdown`]: ReaderBtLink::shutdown
#[derive(Clone)]
pub struct ReaderBtLink {
    peripheral: Peripheral,
    characteristics: Arc<HashMap<Characteristic, BleCharacteristic>>,
    events: broadcast::Sender<ReaderEvent>,
    closed: Arc<Notify>,
    battery: Arc<Mutex<Option<u8>>>,
}

impl ReaderBtLink {
    /// Connects to the Reader BT `id` (from [`scan`]) and starts listening.
    pub async fn connect(id: &str) -> Result<Self> {
        let central = adapter().await?;
        let mut peripheral = known(&central, id).await?;
        if peripheral.is_none() {
            // Not seen by this adapter yet — the app restarted with a reader remembered, or
            // the search was another process's. Look for it, and stop as soon as it shows.
            central
                .start_scan(ScanFilter { services: vec![uuid(gatt::SETTINGS_SERVICE)] })
                .await
                .map_err(ble_error("could not scan"))?;
            let until = tokio::time::Instant::now() + FIND_FOR;
            while peripheral.is_none() && tokio::time::Instant::now() < until {
                tokio::time::sleep(Duration::from_millis(300)).await;
                peripheral = known(&central, id).await?;
            }
            let _ = central.stop_scan().await;
        }
        let peripheral = peripheral.ok_or_else(|| {
            Error::Bluetooth("that Reader BT is not in range: put the Service/OFF card on it and search again".into())
        })?;
        peripheral.connect().await.map_err(ble_error("the Reader BT did not accept a connection"))?;
        peripheral.discover_services().await.map_err(ble_error("the Reader BT's services could not be read"))?;

        let mut characteristics = HashMap::new();
        for c in peripheral.characteristics() {
            if let Some(known) = Characteristic::from_uuid(&c.uuid.to_string()) {
                characteristics.insert(known, c);
            }
        }
        if !characteristics.contains_key(&Characteristic::CardData) || !characteristics.contains_key(&Characteristic::CardState) {
            let _ = peripheral.disconnect().await;
            return Err(Error::Bluetooth("this is not a Reader BT, or its card service is missing".into()));
        }
        for (kind, c) in &characteristics {
            if kind.notifies() {
                peripheral.subscribe(c).await.map_err(ble_error("the Reader BT refused a subscription"))?;
            }
        }

        let (events, _) = broadcast::channel(64);
        let link = Self {
            peripheral: peripheral.clone(),
            characteristics: Arc::new(characteristics),
            events,
            closed: Arc::new(Notify::new()),
            battery: Arc::new(Mutex::new(None)),
        };

        // Notifications, put back together per characteristic and turned into events.
        let mut stream = peripheral.notifications().await.map_err(ble_error("no notifications from the Reader BT"))?;
        let listening = link.clone();
        tokio::spawn(async move {
            let mut session = Session::new();
            while let Some(note) = stream.next().await {
                let Some(kind) = Characteristic::from_uuid(&note.uuid.to_string()) else { continue };
                for effect in session.feed(kind, &note.value) {
                    match effect {
                        Effect::Event(event) => {
                            let _ = listening.events.send(event);
                        }
                        Effect::Send(request) => {
                            let _ = listening.send(&request).await;
                        }
                        Effect::Battery(level) => *listening.battery.lock().await = Some(level),
                    }
                }
            }
            listening.closed.notify_waiters();
        });

        // The reader going away, as the adapter says it.
        let watching = link.clone();
        if let Ok(mut central_events) = central.events().await {
            let id = peripheral.id();
            tokio::spawn(async move {
                while let Some(event) = central_events.next().await {
                    if matches!(event, CentralEvent::DeviceDisconnected(ref gone) if *gone == id) {
                        watching.closed.notify_waiters();
                        break;
                    }
                }
            });
        }

        for request in Session::start() {
            let _ = link.send(&request).await;
        }
        if let Some(battery) = link.characteristics.get(&Characteristic::BatteryLevel)
            && let Ok(value) = link.peripheral.read(battery).await
        {
            *link.battery.lock().await = value.first().copied();
        }
        Ok(link)
    }

    async fn send(&self, request: &Request) -> Result<()> {
        let c = self
            .characteristics
            .get(&request.characteristic())
            .ok_or_else(|| Error::Bluetooth("the Reader BT lacks that characteristic".into()))?;
        self.peripheral
            .write(c, &encode(request), WriteType::WithResponse)
            .await
            .map_err(ble_error("writing to the Reader BT"))
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ReaderEvent> {
        self.events.subscribe()
    }

    /// Resolves when the reader has gone: out of range, switched off, or [`shutdown`](Self::shutdown).
    pub async fn closed(&self) {
        if !self.peripheral.is_connected().await.unwrap_or(false) {
            return;
        }
        self.closed.notified().await;
    }

    /// The battery, as a percentage, when the reader has said.
    pub async fn battery(&self) -> Option<u8> {
        *self.battery.lock().await
    }

    pub async fn shutdown(&self) {
        let _ = self.peripheral.disconnect().await;
        self.closed.notify_waiters();
    }
}
