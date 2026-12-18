# steel_si

A native Rust library for SPORTident hardware: talk to
[SPORTident](https://www.sportident.com/) orienteering timing stations (BSM/BSF,
BS8 SI-Master, BS10/BS11, …) and read SI cards over **serial** or **USB HID**.

It is event-driven (`SiCardInserted`, `TriggerPunchReceived`), in **async, Tauri-v2
friendly** form:

- async on Tokio; all handles are `Send + Sync`;
- every public data type derives `serde::Serialize`, so events and cards cross the
  Tauri IPC boundary unchanged;
- events are a [`tokio::sync::broadcast`] stream of [`ReaderEvent`]s,
  while commands are plain `async` methods;
- no C dependencies (no `hidapi`/`libusb`/`libudev`) — it bundles cleanly inside a
  Tauri app.

## Architecture

```
steel_si/
├── protocol/      wire protocol
│   ├── constants  control bytes, command codes (C_*), product families, modes
│   ├── crc        the SPORTident CRC (reference algorithm)
│   └── frame      Frame encode + incremental, noise-tolerant FrameDecoder
├── card/          SI card families, punch-time decoding, readout parsers
├── reader_bt/     the SPORTident Reader BT's BLE protocol as bytes (no client; builds to wasm)
├── transport/     one Transport enum over two byte transports
│   ├── serial     tokio-serial (virtual COM / USB-serial master stations)
│   └── hid        pure-Rust nusb (raw USB HID devices)
└── reader         SiReader: background task, ReaderEvent stream, commands
```

Data flow: a `SiReader` owns the `Transport` on a background Tokio task with a
`FrameDecoder`. Unsolicited frames (card inserted/removed, autosent punches) are
published as `ReaderEvent`s; `SiReader::command` writes a frame and awaits the
reply whose command byte matches (the protocol is half-duplex, one outstanding
command).

## Cargo features

| Feature  | Default | Brings in     | For                                    |
|----------|---------|---------------|----------------------------------------|
| `serial` | yes     | `tokio-serial`| USB-serial / virtual COM master stations |
| `hid`    | yes     | `nusb`        | raw USB HID devices                    |

`tokio-serial` is pulled with `default-features = false` so the build does not
link `libudev`; ports are opened by path.

## Usage

```rust
use steel_si::{SiReader, ReaderEvent, protocol::Baud};

#[tokio::main]
async fn main() -> steel_si::Result<()> {
    // Serial master station (boots at 38400, extended protocol).
    let reader = SiReader::connect_serial("/dev/ttyUSB0", Baud::High.rate())?;

    // Or a USB-HID device by vendor/product id:
    // let reader = SiReader::connect_hid(0x10c4, 0x800a)?;

    let mut events = reader.subscribe();

    // Read the station clock.
    let _time = reader.get_time().await?;

    // Stream card events.
    while let Ok(ev) = events.recv().await {
        match ev {
            ReaderEvent::CardInserted { number, family } => {
                println!("card {number} ({family:?}) inserted");
            }
            ReaderEvent::CardRemoved { number } => println!("card {number} removed"),
            ReaderEvent::Punch { data } => println!("punch {data:?}"),
            other => println!("{other:?}"),
        }
    }
    Ok(())
}
```

## Status & roadmap

Working today (with unit tests): the CRC, frame encode/decode, card
number/family/punch-time decoding, the **SI-Card 5** readout, both transports,
and the `SiReader` event stream + request/response commands.

Implemented **as needed** in later steps (deliberately deferred):

- [ ] Multi-block readout assembly + decode for **SI6 / SI8 / SI9 / SI10 / SI11 /
      pCard / tCard / SIAC** (SI5 is done; the 4-byte punch decoder is in place).
- [ ] Auto-readout on card insert (issue the readout and emit a full `SiCard`).
- [ ] Decode autosent punch records (`TransmitRecord` / `C_TRANS_REC`).
- [ ] Device scanner / enumeration (list attached stations).
- [ ] Backup-memory streaming (`C_READ_BACKUP`) and erase.
- [ ] Station configuration (master/slave, modes, time set) beyond the raw
      `get_system_data` / `command` access already exposed.
- [ ] Firmware / boot.
- [ ] Replace provisional protocol constants and parsing offsets with
      **hardware-captured test vectors**.

Provisional bits are commented in-source; command-byte values and several
card offsets come from the public protocol docs, not yet confirmed against a
physical station.

## Testing

```bash
cargo test -p steel_si                                   # all backends
cargo build -p steel_si --no-default-features --features serial
cargo build -p steel_si --no-default-features --features hid
```
