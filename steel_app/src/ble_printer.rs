//! A Bluetooth Low Energy thermal printer driven by the desktop app itself, through `btleplug`
//! (WinRT on Windows, BlueZ on Linux) — the PT-210 and kin, which Windows offers no printer
//! queue for. The bytes are the frontend's ESC/POS; this is only the radio, and it follows the
//! browser's Web Bluetooth printer (`steel_ui/src/print/webBlePrinter.ts`): the same services,
//! the same characteristic choice, the same chunks. `docs/PRINTING.md`.
//!
//! A printer is chosen from [`scan`] in the printer card's Bluetooth dialog, as
//! `ble:{peripheral id}`; the remembered choice and `print_bytes` then treat it like any other.
//!
//! **Every step has a time limit** ([`LIMIT`]) and is logged: a Bluetooth stack that stops
//! answering mid-write would otherwise hold the connection for ever, and every slip and search
//! after it would wait behind it — which on a desk looks like the app has frozen. A search
//! never waits for a print; it lists what it can see, and the printers this app holds.
//!
//! The connection is kept between slips and let go a quarter of an hour after the last ([`IDLE`]): a BLE
//! printer advertises only while nothing holds it, so a connection kept for ever hid it from
//! every other phone, browser and search. Every failure closes it rather than only forgetting
//! it, for the same reason. The next slip connects again, finding the printer by a short scan,
//! so it needs to be switched on, not paired.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use btleplug::api::{Central, CentralState, CharPropFlags, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Adapter, Manager, Peripheral};
use tokio::sync::Mutex;
use uuid::Uuid;

/// The prefix that marks a printer address as one of these.
pub const PREFIX: &str = "ble:";

/// Services BLE thermal printers put their write characteristic in — `webBlePrinter.ts`'s list.
const SERVICES: [&str; 6] = [
    "000018f0-0000-1000-8000-00805f9b34fb",
    "e7810a71-73ae-499d-8c15-faa9aef0c3f2",
    "49535343-fe7d-4ae5-8fa9-9fafd205e455",
    "0000ff00-0000-1000-8000-00805f9b34fb",
    "0000ffe0-0000-1000-8000-00805f9b34fb",
    "6e400001-b5a3-f393-e0a9-e50e24dcca9e",
];

/// Names that say "printer" when the advertisement names no service.
const NAME_HINTS: [&str; 9] = ["print", "pt-2", "pt2", "mpt", "pos", "goojprt", "xp-", "mtp", "rpp"];

const SCAN: Duration = Duration::from_secs(4);
/// The most any one Bluetooth step may take before it is given up as hung.
const LIMIT: Duration = Duration::from_secs(10);
/// The most a whole slip may take: a long one is a few hundred writes.
const SLIP_LIMIT: Duration = Duration::from_secs(60);
/// How long a connection is kept after the last slip. A BLE printer advertises only while
/// nothing is connected, so a connection held for ever hides it from every other phone,
/// browser and search — but reconnecting costs seconds a finish feels, and at a race slips
/// come minutes apart. A quarter of an hour covers a race's gaps.
const IDLE: Duration = Duration::from_secs(15 * 60);

/// `work`, or an error naming `what` once [`LIMIT`] has passed.
async fn limited<T, E: std::fmt::Display>(what: &str, work: impl std::future::Future<Output = Result<T, E>>) -> Result<T, String> {
    match tokio::time::timeout(LIMIT, work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => {
            tracing::warn!(target: "ble_printer", "{what}: {e}");
            Err(format!("{what}: {e}"))
        }
        Err(_) => {
            tracing::warn!(target: "ble_printer", "{what}: no answer in {}s", LIMIT.as_secs());
            Err(format!("{what}: the Bluetooth printer did not answer"))
        }
    }
}
const SMALL_CHUNK: usize = 20;
const LARGE_CHUNK: usize = 180;
const PAUSE: Duration = Duration::from_millis(8);

/// A device found by [`scan`]: the address `print_bytes` takes, its name (empty when it
/// advertises none), its signal, and whether it looks like a printer.
pub type Found = tauri_plugin_bt_print::BleDevice;

fn known_service(uuid: &Uuid) -> bool {
    SERVICES.iter().any(|s| Uuid::parse_str(s).is_ok_and(|known| known == *uuid))
}

/// The adapter, made once and kept: a fresh one knows no device, so every connection through
/// one began with a full search even for the printer it had just printed on.
async fn adapter() -> Result<Adapter, String> {
    static ADAPTER: OnceLock<Mutex<Option<Adapter>>> = OnceLock::new();
    let mut kept = ADAPTER.get_or_init(Default::default).lock().await;
    if let Some(adapter) = kept.as_ref() {
        return Ok(adapter.clone());
    }
    let adapter = fresh_adapter().await?;
    *kept = Some(adapter.clone());
    Ok(adapter)
}

/// An adapter of its own, knowing no device yet: what the search dialog uses, so it lists what
/// is advertising now rather than everything the kept one has ever seen.
async fn fresh_adapter() -> Result<Adapter, String> {
    let manager = limited("Bluetooth is not available", Manager::new()).await?;
    limited("Bluetooth is not available", manager.adapters())
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| "this machine has no Bluetooth adapter".to_owned())
}

/// Every Bluetooth LE device advertising nearby, printers first — the printer card's search
/// dialog lists them all, so a printer that advertises neither a printer service nor a
/// printer's name can still be chosen. Never waits for a print in progress: its printer is
/// silent while connected, and is chosen already.
pub async fn scan() -> Result<Vec<Found>, String> {
    // One search at a time: several watchers on one adapter help nobody.
    static SCANNING: OnceLock<Mutex<()>> = OnceLock::new();
    let _one = SCANNING.get_or_init(Default::default).lock().await;
    let central = fresh_adapter().await?;
    // An adapter that is switched off scans without complaint and finds nothing, which reads
    // as "no printer near" — say what it is instead.
    let state = tokio::time::timeout(LIMIT, central.adapter_state()).await;
    let info = tokio::time::timeout(LIMIT, central.adapter_info()).await;
    tracing::info!(target: "ble_printer", "adapter {:?}, state {:?}", info.ok().and_then(Result::ok), state.as_ref().ok().and_then(|s| s.as_ref().ok()));
    if matches!(state, Ok(Ok(CentralState::PoweredOff))) {
        return Err("Bluetooth is switched off on this computer: switch it on in the system settings".into());
    }
    limited("could not scan", central.start_scan(ScanFilter::default())).await?;
    tokio::time::sleep(SCAN).await;
    let _ = tokio::time::timeout(LIMIT, central.stop_scan()).await;
    let peripherals = limited("could not scan", central.peripherals()).await?;
    let mut found = Vec::new();
    for peripheral in peripherals {
        let Ok(Ok(Some(properties))) = tokio::time::timeout(LIMIT, peripheral.properties()).await else { continue };
        let name = properties.local_name.unwrap_or_default();
        let lower = name.to_lowercase();
        let printer = properties.services.iter().any(known_service) || NAME_HINTS.iter().any(|h| lower.contains(h));
        if !name.is_empty() && let Ok(mut names) = names().lock() {
            names.insert(peripheral.id().to_string(), name.clone());
        }
        found.push(Found { address: format!("{PREFIX}{}", peripheral.id()), name, rssi: properties.rssi, printer, connected: false });
    }
    // Those this app is connected to: silent, so the air did not list them.
    if let Ok(held) = connected().try_lock() {
        for id in held.keys() {
            let address = format!("{PREFIX}{id}");
            if found.iter().any(|f| f.address == address) {
                continue;
            }
            let name = names().lock().ok().and_then(|n| n.get(id).cloned()).unwrap_or_default();
            found.push(Found { address, name, rssi: None, printer: true, connected: true });
        }
    }
    found.sort_by_key(|f| (!f.connected, !f.printer, f.name.is_empty(), std::cmp::Reverse(f.rssi.unwrap_or(i16::MIN))));
    tracing::info!(
        target: "ble_printer",
        "scan saw {} Bluetooth devices, {} like printers: {:?}",
        found.len(),
        found.iter().filter(|f| f.printer).count(),
        found.iter().filter(|f| !f.name.is_empty()).map(|f| &f.name).collect::<Vec<_>>()
    );
    Ok(found)
}

/// The names devices had when last seen advertising, by id: a connected one is silent.
fn names() -> &'static std::sync::Mutex<HashMap<String, String>> {
    static NAMES: OnceLock<std::sync::Mutex<HashMap<String, String>>> = OnceLock::new();
    NAMES.get_or_init(Default::default)
}

/// Which slip each printer printed last, so the idle release lets go only of a printer that
/// has not printed since.
fn last_slip() -> &'static std::sync::Mutex<HashMap<String, u64>> {
    static LAST: OnceLock<std::sync::Mutex<HashMap<String, u64>>> = OnceLock::new();
    LAST.get_or_init(Default::default)
}

/// Forgets a connection **and closes it** — forgetting alone left Windows holding the link,
/// and the printer silent to everybody.
async fn release(held: &mut HashMap<String, (Peripheral, Characteristic)>, id: &str) {
    if let Some((peripheral, _)) = held.remove(id) {
        let _ = tokio::time::timeout(LIMIT, peripheral.disconnect()).await;
        tracing::info!(target: "ble_printer", "let go of {id}");
    }
}

/// Connected printers by address, with the characteristic slips go to.
fn connected() -> &'static Mutex<HashMap<String, (Peripheral, Characteristic)>> {
    static CONNECTED: OnceLock<Mutex<HashMap<String, (Peripheral, Characteristic)>>> = OnceLock::new();
    CONNECTED.get_or_init(Default::default)
}

/// The peripheral behind `id`, scanning for it when the adapter has not seen it since start.
async fn find(central: &Adapter, id: &str) -> Result<Peripheral, String> {
    let known = |peripherals: Vec<Peripheral>| peripherals.into_iter().find(|p| p.id().to_string() == id);
    if let Some(p) = known(limited("could not list Bluetooth devices", central.peripherals()).await?) {
        return Ok(p);
    }
    // Not seen yet: search, and stop the moment it shows rather than at the end of the search.
    limited("could not scan", central.start_scan(ScanFilter::default())).await?;
    let started = std::time::Instant::now();
    let mut found = None;
    while started.elapsed() < SCAN {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Ok(Ok(peripherals)) = tokio::time::timeout(LIMIT, central.peripherals()).await
            && let Some(p) = known(peripherals)
        {
            found = Some(p);
            break;
        }
    }
    let _ = tokio::time::timeout(LIMIT, central.stop_scan()).await;
    tracing::info!(target: "ble_printer", "searched {} ms for {id}: {}", started.elapsed().as_millis(), if found.is_some() { "found" } else { "not found" });
    found.ok_or_else(|| "the Bluetooth printer is not in range: switch it on and try again".into())
}

async fn connect(id: &str) -> Result<(Peripheral, Characteristic), String> {
    let central = adapter().await?;
    let started = std::time::Instant::now();
    tracing::info!(target: "ble_printer", "connecting to {id}");
    let peripheral = find(&central, id).await?;
    if !matches!(tokio::time::timeout(LIMIT, peripheral.is_connected()).await, Ok(Ok(true))) {
        limited("the printer did not accept a connection", peripheral.connect()).await?;
    }
    limited("the printer's services could not be read", peripheral.discover_services()).await?;
    tracing::info!(target: "ble_printer", "connected to {id} in {} ms", started.elapsed().as_millis());
    let writable = |c: &Characteristic| c.properties.intersects(CharPropFlags::WRITE | CharPropFlags::WRITE_WITHOUT_RESPONSE);
    // The known services in their order, as the browser looks.
    for known in SERVICES {
        let Ok(uuid) = Uuid::parse_str(known) else { continue };
        if let Some(c) = peripheral.characteristics().into_iter().find(|c| c.service_uuid == uuid && writable(c)) {
            tracing::info!(target: "ble_printer", "connected to {id}, writing to {} ({:?})", c.uuid, c.properties);
            return Ok((peripheral, c));
        }
    }
    let _ = tokio::time::timeout(LIMIT, peripheral.disconnect()).await;
    tracing::warn!(target: "ble_printer", "{id} has no printing service steel knows");
    Err("this device has no Bluetooth printing service steel knows".into())
}

/// Sends a slip. Answers `"unknown"`: a BLE printer reports no paper state here.
pub async fn print(address: &str, data: &[u8]) -> Result<&'static str, String> {
    let id = address.strip_prefix(PREFIX).unwrap_or(address);
    let started = std::time::Instant::now();
    tracing::info!(target: "ble_printer", "printing {} bytes to {id}", data.len());
    match tokio::time::timeout(SLIP_LIMIT, send(id, data)).await {
        Ok(Ok(())) => {
            tracing::info!(target: "ble_printer", "slip to {id} took {} ms", started.elapsed().as_millis());
            release_when_idle(id);
            Ok("unknown")
        }
        Ok(Err(e)) => Err(e),
        Err(_) => {
            // The slip's own steps are limited; this is the whole of it, in case of a stack
            // that answers each write just slowly enough. Made again at the next slip.
            release(&mut *connected().lock().await, id).await;
            tracing::warn!(target: "ble_printer", "slip to {id} not finished in {}s", SLIP_LIMIT.as_secs());
            Err("the Bluetooth printer did not finish the slip".into())
        }
    }
}

/// Lets go of the printer at `address` now: somebody chose to stop using it. Nothing to do
/// when it is not held — between slips it usually is not.
pub async fn forget(address: &str) {
    let id = address.strip_prefix(PREFIX).unwrap_or(address);
    release(&mut *connected().lock().await, id).await;
    tracing::info!(target: "ble_printer", "{id} let go of");
}

/// Lets go of `id` after [`IDLE`] unless another slip went to it meanwhile.
fn release_when_idle(id: &str) {
    let slip = {
        let Ok(mut last) = last_slip().lock() else { return };
        let next = last.get(id).copied().unwrap_or(0) + 1;
        last.insert(id.to_owned(), next);
        next
    };
    let id = id.to_owned();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(IDLE).await;
        if last_slip().lock().ok().and_then(|l| l.get(&id).copied()) == Some(slip) {
            release(&mut *connected().lock().await, &id).await;
        }
    });
}

async fn send(id: &str, data: &[u8]) -> Result<(), String> {
    let mut held = connected().lock().await;
    let alive = match held.get(id) {
        Some((p, _)) => matches!(tokio::time::timeout(LIMIT, p.is_connected()).await, Ok(Ok(true))),
        None => false,
    };
    if !alive {
        release(&mut held, id).await;
        let link = connect(id).await?;
        held.insert(id.to_owned(), link);
    }
    let (peripheral, characteristic) = held.get(id).ok_or("the Bluetooth printer is not connected")?;
    let with_response = characteristic.properties.contains(CharPropFlags::WRITE);
    let chunk = if with_response { LARGE_CHUNK } else { SMALL_CHUNK };
    for piece in data.chunks(chunk) {
        let kind = if with_response { WriteType::WithResponse } else { WriteType::WithoutResponse };
        let written = limited("writing to the Bluetooth printer", peripheral.write(characteristic, piece, kind)).await;
        if !with_response {
            tokio::time::sleep(PAUSE).await;
        }
        if let Err(e) = written {
            // Made again at the next slip.
            release(&mut held, id).await;
            return Err(e);
        }
    }
    tracing::info!(target: "ble_printer", "slip sent to {id} in {} writes", data.len().div_ceil(chunk));
    Ok(())
}
