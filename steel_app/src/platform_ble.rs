//! Joining the Android Bluetooth plugin to the station host, as `platform_usb` does for USB:
//! `steel_event` cannot depend on Tauri, the plugin knows nothing about stations, and this is
//! the handful of lines that make one the other's answer. On a desktop the plugin reports that
//! there is nothing to ask and this is never installed — `btleplug` reaches the reader there.

use std::sync::Arc;

use steel_event::anyhow;
use steel_event::station::PlatformBle;
use tauri::{AppHandle, Runtime};
use tauri_plugin_ble_reader::{BleReader, BleReaderExt};

struct AndroidBle<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> PlatformBle for AndroidBle<R> {
    fn scan(&self, seconds: u32) -> anyhow::Result<Vec<(String, String)>> {
        let found = self.app.ble_reader().scan(seconds).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(found.into_iter().map(|r| (r.address, r.name)).collect())
    }

    fn connect(&self, id: &str) -> anyhow::Result<()> {
        self.app.ble_reader().connect(id).map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn write(&self, id: &str, characteristic: &str, data: &[u8]) -> anyhow::Result<()> {
        self.app.ble_reader().write(id, characteristic, data).map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn poll(&self, id: &str) -> anyhow::Result<(bool, Vec<(String, Vec<u8>)>)> {
        let polled = self.app.ble_reader().poll(id).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok((polled.connected, polled.notifications))
    }

    fn disconnect(&self, id: &str) {
        if let Err(e) = self.app.ble_reader().disconnect(id) {
            tracing::warn!("could not let the Reader BT go: {e}");
        }
    }
}

/// Tell `steel_event` how to reach a Reader BT, on a platform where only this plugin can.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    if !BleReader::<R>::asks_the_platform() {
        return;
    }
    steel_event::station::use_platform_ble(Arc::new(AndroidBle { app: app.clone() }));
    tracing::info!("a Reader BT on this platform is reached through the system's Bluetooth");
}
