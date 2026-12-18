//! The high-level reader: own the transport on a background task, publish
//! [`ReaderEvent`]s, and issue request/response commands.
//!
//! Async and channel-based. A [`SiReader`] spawns a Tokio task that owns the [`Transport`] and a
//! [`FrameDecoder`]; unsolicited frames (card inserted/removed, autosent punches)
//! become [`ReaderEvent`]s on a broadcast channel, while [`SiReader::command`]
//! sends a frame and awaits the matching reply. All event payloads are
//! `serde::Serialize`, ready to forward over Tauri IPC.

use std::time::Duration;

use serde::Serialize;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::card::{self, CardFamily, SiCard, decode_si_number};
use crate::error::{Error, Result};
use crate::protocol::{Command, Frame, FrameDecoder, Incoming};
use crate::transport::Transport;

/// Default time to wait for a command reply.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);
/// Broadcast backlog before lagging subscribers drop events.
const EVENT_CAPACITY: usize = 256;
/// How many times one card block is asked for before the read is called failed, and how
/// long to wait between asks. Both are `SPORTident.Communication`'s own numbers for the
/// same command.
const BLOCK_READ_ATTEMPTS: u8 = 3;
const BLOCK_RETRY_WAIT: Duration = Duration::from_millis(500);
/// And for a *write*, which SPORTident retries far harder than a read — ten attempts to
/// a read's three, at the same interval.
const WRITE_ATTEMPTS: u8 = 10;
const WRITE_RETRY_WAIT: Duration = Duration::from_millis(500);
/// The highest control code a punch record can carry: eight bits in the code byte and two
/// more borrowed from the flags byte beside it.
const MAX_CONTROL_CODE: u16 = 1023;

/// An event published by a [`SiReader`].
///
/// Serialized with an internal `type` tag for clean JSON across the Tauri bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReaderEvent {
    /// A card was placed on the station.
    CardInserted { number: u32, family: CardFamily },
    /// The card was lifted off.
    CardRemoved { number: u32 },
    /// The card was read: its number and everything written on it.
    ///
    /// Separate from [`ReaderEvent::CardInserted`] because they are separate facts a
    /// second or so apart — the card arrived, and then the station handed over what is on
    /// it. Anything recording a run wants this one; the insert is what tells an operator
    /// the card is on and being read.
    CardRead { card: SiCard },
    /// A punch a station in autosend sent by itself: the frame's payload, and what it says
    /// when it decodes ([`decode_transmitted`](crate::protocol::punches::decode_transmitted)).
    Punch { data: Vec<u8>, punch: Option<crate::protocol::punches::StationPunch> },
    /// Any frame not otherwise interpreted (escape hatch for callers).
    Raw(Frame),
    /// A recoverable error in the read loop (e.g. a CRC mismatch); the loop keeps
    /// running.
    Error { message: String },
}

/// What [`SiReader::read_backup`] found: the station as it described itself, and either the
/// punches it gave or the cards it read.
#[derive(Debug, Clone, Serialize)]
pub struct StationBackup {
    pub station: crate::protocol::StationInfo,
    pub punches: Vec<crate::protocol::punches::StationPunch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cards: Option<crate::card::backup::BackupCards>,
}

/// Commands sent from [`SiReader`] handles to the background task.
enum Job {
    Command { frame: Frame, reply: oneshot::Sender<Result<Frame>> },
    Shutdown,
}

/// A handle to a running reader. Cheaply cloneable; the background task lives
/// until every handle is dropped or [`SiReader::shutdown`] is called.
#[derive(Clone)]
pub struct SiReader {
    jobs: mpsc::Sender<Job>,
    events: broadcast::Sender<ReaderEvent>,
    timeout: Duration,
}

impl SiReader {
    /// Connect over a serial port and start the read loop.
    #[cfg(feature = "serial")]
    pub fn connect_serial(path: &str, baud: u32) -> Result<Self> {
        let t = crate::transport::serial::SerialTransport::open(path, baud)?;
        Ok(Self::spawn(Transport::Serial(t)))
    }

    /// Connect over USB HID (by vendor/product id) and start the read loop.
    #[cfg(all(feature = "hid", not(target_os = "android")))]
    pub fn connect_hid(vendor_id: u16, product_id: u16) -> Result<Self> {
        let t = crate::transport::hid::HidTransport::open(vendor_id, product_id)?;
        Ok(Self::spawn(Transport::Hid(t)))
    }

    /// Connect to a SPORTident HID unit — a CP2110 bridge
    /// ([`cp2110`](crate::transport::cp2110)) — at `baud`, and start the read loop.
    #[cfg(all(feature = "usb", not(target_os = "android")))]
    pub async fn connect_cp2110(vendor_id: u16, product_id: u16, baud: u32) -> Result<Self> {
        // Windows' HID class driver owns the unit; only its HID API reaches it.
        #[cfg(windows)]
        {
            let t = crate::transport::cp2110_windows::Cp2110WindowsTransport::open(vendor_id, product_id, baud)?;
            Ok(Self::spawn(Transport::Cp2110Windows(t)))
        }
        #[cfg(not(windows))]
        {
            let t = crate::transport::cp2110::Cp2110Transport::open(vendor_id, product_id, baud).await?;
            Ok(Self::spawn(Transport::Cp2110(t)))
        }
    }

    /// Adopt a USB device descriptor the platform has already opened, drive the station's
    /// own bridge over it, and start the read loop.
    ///
    /// This is how a station is reached on Android, where there is no serial port to open
    /// and no way for this process to enumerate USB: `UsbManager` grants the descriptor
    /// after the user has allowed it, and everything from there is [`cp210x`]'s.
    ///
    /// Async, unlike its siblings, because claiming the interface and configuring the line
    /// are themselves USB transfers — there is no kernel driver here to have done them
    /// already.
    ///
    /// [`cp210x`]: crate::transport::cp210x
    #[cfg(all(feature = "usb", any(target_os = "android", target_os = "linux")))]
    pub async fn connect_usb_fd(fd: std::os::fd::OwnedFd, baud: u32) -> Result<Self> {
        // The CP210x of a serial station or the CP2110 of a HID unit, by the device's own ids.
        Ok(Self::spawn(crate::transport::from_fd(fd, baud).await?))
    }

    /// Spawn the background task around an already-open transport.
    pub fn spawn(transport: Transport) -> Self {
        let (jobs_tx, jobs_rx) = mpsc::channel(32);
        let (events_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let task_events = events_tx.clone();
        tokio::spawn(run_loop(transport, jobs_rx, task_events));
        SiReader { jobs: jobs_tx, events: events_tx, timeout: DEFAULT_TIMEOUT }
    }

    /// Override the command reply timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Subscribe to the event stream. Each subscriber gets its own receiver.
    pub fn subscribe(&self) -> broadcast::Receiver<ReaderEvent> {
        self.events.subscribe()
    }

    /// Resolves when the connection has ended: the device gone (unplugged, or stopped
    /// answering) or [`shutdown`](Self::shutdown). The event stream cannot say so — this
    /// handle keeps its sender alive — so this is how a holder learns the station went.
    pub async fn closed(&self) {
        self.jobs.closed().await;
    }

    /// Send a command frame and await the device's matching reply.
    pub async fn command(&self, command: Command, data: Vec<u8>) -> Result<Frame> {
        self.command_raw(command.as_u8(), data).await
    }

    /// Send a raw command byte + payload and await the reply with the same
    /// command byte.
    pub async fn command_raw(&self, command: u8, data: Vec<u8>) -> Result<Frame> {
        let (reply_tx, reply_rx) = oneshot::channel();
        let frame = Frame::new(command, data);
        self.jobs
            .send(Job::Command { frame, reply: reply_tx })
            .await
            .map_err(|_| Error::NotConnected)?;

        match tokio::time::timeout(self.timeout, reply_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(Error::NotConnected),
            Err(_) => Err(Error::Timeout(command)),
        }
    }

    /// Read the card that is on the station now, and return what is written on it.
    ///
    /// An insert frame says a card arrived and what its number is. It says nothing about
    /// the run — the punches are in the card's memory, and the station hands them over
    /// only when asked, a 128-byte block at a time. So this is what turns "a card was
    /// here" into a result: without it a station reports arrivals and the race has no
    /// times.
    ///
    /// `family` is the guess from the insert frame; block 0 carries the number, and the
    /// family that number falls in decides where the punches are and how many blocks
    /// follow. The card is read for exactly the blocks its punch count reaches into.
    ///
    /// Reads are sequential on purpose: the card is held against the station by a person,
    /// and asking for four blocks at once gets four replies interleaved with the
    /// station's own chatter for a card that may already have been lifted off.
    pub async fn read_card(&self, inserted_as: CardFamily) -> Result<SiCard> {
        if inserted_as == CardFamily::Si5 {
            let reply = self.command(Command::GetCard5, Vec::new()).await?;
            // Two station-code bytes, then the whole 128-byte image in one reply — the
            // only card that arrives in one piece. The length is checked rather than
            // sliced hopefully: a short reply decoded anyway yields a card with a
            // plausible-looking number and no punches, which at the finish tent is
            // indistinguishable from a card nobody ran with.
            // `SPORTident.Communication` rejects any payload that is not 130 for the
            // same reason.
            const SI5_REPLY: usize = 2 + card::BLOCK_LEN;
            if reply.data.len() != SI5_REPLY {
                return Err(Error::Unsupported(format!(
                    "an SI5 readout of {} bytes, not {SI5_REPLY}",
                    reply.data.len()
                )));
            }
            return Ok(card::decode_si5(&reply.data[2..]));
        }
        if !card::is_block_readable(inserted_as) {
            return Err(Error::Unsupported(format!("reading a {inserted_as:?} card")));
        }
        // An SI6 answers a command of its own; everything from SI8 on shares one.
        let get_block = match inserted_as {
            CardFamily::Si6 => Command::GetCard6,
            _ => Command::GetCard8Plus,
        };

        // Block 0 first: it holds the number, the punch count and the special punches,
        // and only it can say how much else is worth fetching.
        let mut blocks = vec![(0u8, self.read_block(get_block, 0).await?)];
        // The number on the card decides the family from here on, not the byte the insert
        // frame carried: how many punches can be on it, and which blocks they are in,
        // both follow from that.
        let family = match CardFamily::from_number(card::card_number(&blocks[0].1, inserted_as)) {
            CardFamily::Unknown => inserted_as,
            known => known,
        };
        let count = card::card_punch_count(&blocks[0].1, family);
        for block in card::blocks_to_read(family, count) {
            if block == 0 {
                continue;
            }
            match self.read_block(get_block, block).await {
                Ok(data) => blocks.push((block, data)),
                // Every block this card's own punch count reaches into has to arrive.
                // Returning what was collected sounds generous and is not: a card whose
                // punch blocks were refused decodes to a *complete-looking* run with no
                // punches in it, which is a finished result saying the runner punched
                // nothing. The card is still in somebody's hand — asking for it again
                // costs a second.
                Err(e) => {
                    tracing::warn!(block, "card read failed at a block that holds punches: {e}");
                    return Err(Error::IncompleteRead { expected: count, got: 0 });
                }
            }
        }

        // A SIAC's battery, after the punches and only if the card is still there to give it:
        // the run is complete without it, so a refusal here is logged and the read stands.
        if family == CardFamily::Siac {
            match self.read_block(get_block, card::SIAC_BATTERY_BLOCK).await {
                Ok(data) => blocks.push((card::SIAC_BATTERY_BLOCK, data)),
                Err(e) => tracing::info!("no battery state from the SIAC: {e}"),
            }
        }

        let card = card::decode_blocks(&blocks, inserted_as)
            .ok_or(Error::Unsupported("a card block 0 that is not a card".into()))?;
        // Every block arrived and the punches still do not add up: the card's own count
        // disagrees with what is written in it. Reported the same way, because the
        // difference between the two is nothing an operator can act on differently.
        if card.punches.len() < count {
            return Err(Error::IncompleteRead { expected: count, got: card.punches.len() });
        }
        Ok(card)
    }

    /// One 128-byte block, by number, retried the way SPORTident's own reader retries it.
    ///
    /// A station NAKs a block read for reasons that pass: the card is being held a
    /// fraction off the coil, the station is busy with its own housekeeping. Observed on
    /// a real reader — block 0 answered and block 4 was refused on the first ask, for a
    /// card sitting still on the station. `SPORTident.Communication` gives every card
    /// block three attempts half a second apart, and so does this; giving up on the first
    /// NAK turns a card that reads perfectly on the second ask into a failed read.
    pub async fn read_block(&self, command: Command, block: u8) -> Result<Vec<u8>> {
        let mut last = None;
        for attempt in 0..BLOCK_READ_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(BLOCK_RETRY_WAIT).await;
                tracing::debug!(block, attempt, "asking for the block again");
            }
            match self.read_block_once(command, block).await {
                Ok(data) => return Ok(data),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or(Error::NotConnected))
    }

    /// One attempt at one block.
    ///
    /// The reply is the two station-code bytes, the block number the station is
    /// answering for, and then the block — and the block number is checked rather than
    /// assumed, because a reply that arrives for the wrong block would otherwise be
    /// filed as the right one and read as punches.
    async fn read_block_once(&self, command: Command, block: u8) -> Result<Vec<u8>> {
        let reply = self.command(command, vec![block]).await?;
        let body = reply.data.get(2..).unwrap_or(&[]);
        match body.split_first() {
            Some((&answered, data)) if answered == block && data.len() >= 128 => {
                Ok(data[..128].to_vec())
            }
            _ => Err(Error::Unsupported("a card block reply of the wrong shape".into())),
        }
    }

    /// Write one four-byte word into the card on the station.
    ///
    /// **This writes to somebody's card**, and there is no undo on the card itself: a
    /// wrong address lands in the card number or the personal data. So the address is
    /// built by [`write_command`], which is a pure function with the two families'
    /// addressing written out and tested, rather than arithmetic done here where it could
    /// only be checked by trying it on a card.
    /// Retried the way SPORTident retries it, which is a great deal harder than a read.
    ///
    /// A station NAKs a card write for reasons that pass — the card a fraction off the
    /// coil, the station busy with its own housekeeping, the write arriving too soon
    /// after the read before it. `SPORTident.Communication` gives every card write **ten**
    /// attempts half a second apart, against three for a read, and that difference is
    /// the measurement: writing is the flakier of the two and giving up on the first NAK
    /// mistakes ordinary for fatal.
    pub async fn write_word(&self, family: CardFamily, at: usize, data: [u8; 4]) -> Result<()> {
        let (command, payload) = write_command(family, at, data)
            .ok_or_else(|| Error::Unsupported(format!("writing to a {family:?} card")))?;

        let mut last = None;
        for attempt in 0..WRITE_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(WRITE_RETRY_WAIT).await;
                tracing::debug!(word = at / 4, attempt, "writing the word again");
            }
            match self.command(command, payload.clone()).await {
                Ok(_) => return Ok(()),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or(Error::NotConnected))
    }

    /// Put a run of control punches onto the card on the station.
    ///
    /// For rehearsing a race with real hardware: a card with a plausible run on it, read
    /// back through the same station, the same decoder and the same results screen a real
    /// one would go through. The alternative — invented readouts — proves everything
    /// *except* the two ends that actually break at a venue.
    ///
    /// Each punch is one word, written in order, and the card's punch count goes last: a
    /// count is a promise that the punches under it exist, so writing it first would leave
    /// a card claiming punches that were never written if the card came off mid-way. The
    /// count's own word carries the reserve pointer beside it, which is put back one below
    /// the count exactly as a station leaves it.
    ///
    /// Returns what the card holds afterwards, read back off it rather than assumed — the
    /// same rule the backups follow, and for the same reason: a write that cannot be read
    /// back is not a write.
    pub async fn write_punches(
        &self,
        inserted_as: CardFamily,
        punches: &[(u16, u32)],
        day_of_week: u8,
    ) -> Result<SiCard> {
        // The card says what it is, before anything is written to it.
        //
        // `inserted_as` is what the insert frame's series byte claimed, and that byte
        // cannot tell an SI10 from an SI11 from a SIAC — it says `0x0F` for all three. It
        // is trustworthy for one thing only, which is which *read* command the card
        // answers, so it picks that and nothing else. The number in block 0 then decides
        // the family, and with it where the punches go and how many fit.
        //
        // Reading first costs one command and removes the whole class of accident this
        // function could otherwise cause: an SI8's punches are in block 1 and an SI9's
        // begin in block 0, so being wrong about which is in your hand does not write the
        // wrong punch — it writes into a stranger's personal data.
        if inserted_as == CardFamily::Si5 {
            // No card-write command exists for an SI5. Its punches are written by
            // stations and by nothing else, which is worth saying plainly rather than
            // failing on an address later.
            return Err(Error::Unsupported("an SI-Card 5 cannot be written, only read".into()));
        }
        let read_block = match inserted_as {
            CardFamily::Si6 => Command::GetCard6,
            _ => Command::GetCard8Plus,
        };
        let block0 = self.read_block(read_block, 0).await?;
        let number = card::card_number(&block0, inserted_as);
        let family = match CardFamily::from_number(number) {
            // A number in none of SPORTident's ranges. Writing to a card nobody can
            // classify means writing at addresses guessed from the frame that announced
            // it, which is the guess this whole function exists to avoid making.
            CardFamily::Unknown => {
                return Err(Error::Unsupported(format!(
                    "card {number} is in none of the known number ranges, so where its \
                     punches live is a guess"
                )));
            }
            known => known,
        };
        // The card answered one family's read command and its number says another's. The
        // two groups are written by different commands at different addresses, so a card
        // that is one by the frame and the other by its number is not one to bet on.
        if (inserted_as == CardFamily::Si6) != (family == CardFamily::Si6) {
            return Err(Error::Unsupported(format!(
                "the station announced a {inserted_as:?} and the card's number says it is \
                 a {family:?}"
            )));
        }

        // Everything else that can be refused is refused before a single byte is written.
        // A card half-written because the eleventh punch turned out not to fit is the
        // thing this whole function is arranged to avoid.
        let limit = card::punch_limit(family);
        if limit == 0 || write_command(family, 0, [0; 4]).is_none() {
            return Err(Error::Unsupported(format!("writing punches to a {family:?} card")));
        }
        if punches.len() > limit {
            return Err(Error::Unsupported(format!(
                "a {family:?} card holds {limit} punches and this run has {}",
                punches.len()
            )));
        }
        if let Some((code, _)) = punches.iter().find(|(code, _)| *code > MAX_CONTROL_CODE) {
            return Err(Error::Unsupported(format!(
                "control {code} is above {MAX_CONTROL_CODE}, which is as high as a card records"
            )));
        }
        let offsets: Vec<usize> = (0..punches.len())
            .map(|i| card::punch_offset(family, i))
            .collect::<Option<_>>()
            .ok_or_else(|| Error::Unsupported("this card has nowhere to put that run".into()))?;

        // Block 0 is the one read above — the count shares its four bytes with things that
        // are the card's own, and they go back exactly as they came.
        let count_word = |punches: usize| -> Result<(usize, [u8; 4])> {
            let (at, _) = card::count_word(family, [0; 4], 0)
                .ok_or_else(|| Error::Unsupported("this card keeps no punch count".into()))?;
            let current: [u8; 4] = block0
                .get(at..at + 4)
                .and_then(|w| w.try_into().ok())
                .ok_or_else(|| Error::Unsupported("a card block 0 that is not a card".into()))?;
            card::count_word(family, current, punches)
                .ok_or_else(|| Error::Unsupported("this card keeps no punch count".into()))
        };

        // Zero first. The count is what says how many of the punch records below it are
        // real, so between the first record and the final count the card must not claim
        // any: a run interrupted half way — the card lifted off, the station unplugged —
        // then reads as a card with no punches, which is true, rather than as this run's
        // first four punches followed by the last seven of somebody else's.
        let (at, cleared) = count_word(0)?;
        self.write_word(family, at, cleared).await?;

        for (&offset, &(code, time)) in offsets.iter().zip(punches) {
            self.write_word(family, offset, card::encode_punch(code, time, day_of_week)).await?;
        }

        let (at, counted) = count_word(punches.len())?;
        self.write_word(family, at, counted).await?;

        // Read back, and check it is what was asked for. A write that cannot be read back
        // is not a write — the same rule the backups follow — and on a card the stakes are
        // higher, because the next thing to read it will be a results screen.
        let card = self.read_card(family).await?;
        let written: Vec<(u16, Option<u32>)> =
            card.punches.iter().map(|p| (p.code, p.time_of_day)).collect();
        let asked: Vec<(u16, Option<u32>)> =
            punches.iter().map(|&(code, time)| (code, Some(time % 86_400))).collect();
        if written != asked {
            return Err(Error::Unsupported(format!(
                "the card came back with {} punches, not the {} written to it",
                written.len(),
                asked.len()
            )));
        }
        Ok(card)
    }

    /// Sound the station's buzzer `times` times.
    ///
    /// This is what tells the person holding the card that they can take it away, and it
    /// is the only feedback they get: the operator is looking at a screen they cannot
    /// see. SPORTident's own software uses the same command with the same one-byte count,
    /// and the convention on it — one beep when the card lands, two when the read is
    /// finished — is what everybody at a download tent already knows.
    pub async fn beep(&self, times: u8) -> Result<()> {
        self.command(Command::Beep, vec![times]).await?;
        Ok(())
    }

    /// Read the station clock (returns the raw reply payload for now).
    pub async fn get_time(&self) -> Result<Frame> {
        self.command(Command::GetTime, Vec::new()).await
    }

    /// Read the station's master/slave + system data.
    pub async fn get_system_data(&self, address: u8, length: u8) -> Result<Frame> {
        self.command(Command::GetSystemData, vec![address, length]).await
    }

    /// What the station says about itself: product, firmware, mode, protocol settings, battery
    /// ([`StationInfo`](crate::protocol::system_data::StationInfo)). Also the cheapest way to
    /// find out whether anything is answering at this baud rate at all.
    pub async fn station_info(&self) -> Result<crate::protocol::StationInfo> {
        use crate::protocol::system_data::{SYSTEM_DATA_LEN, StationInfo};
        let reply = self.get_system_data(0, SYSTEM_DATA_LEN).await?;
        // `CN1 CN0 ADR`, then the memory from ADR on.
        let memory = reply.data.get(3..).ok_or_else(|| Error::protocol("system data without its header"))?;
        StationInfo::parse(memory).map_err(Error::Protocol)
    }

    /// What a station keeps in its backup memory, oldest first: the punches it gave, or — a
    /// readout station — the cards it read ([`BackupCards`](crate::card::backup::BackupCards)).
    ///
    /// A block at a time, each retried as a card block is. A station on the legacy protocol
    /// keeps 6-byte records with no date, read twenty to a block.
    pub async fn read_backup(&self) -> Result<StationBackup> {
        use crate::protocol::punches::{BACKUP_BLOCK, LEGACY_BLOCK, backup_ranges, decode_backup_block, decode_legacy_block};
        use crate::protocol::system_data::OperatingMode;
        let info = self.station_info().await?;
        let holds_cards = matches!(info.mode, OperatingMode::Readout | OperatingMode::Printout);
        // A legacy-protocol station keeps 6-byte punch records, twenty to a block.
        let legacy = !holds_cards && !info.extended_protocol;
        let block_len = if legacy { LEGACY_BLOCK } else { BACKUP_BLOCK };
        let mut memory = Vec::new();
        for (start, end) in backup_ranges(&info) {
            let mut at = start;
            while at < end {
                let len = (end - at).min(block_len as u32) as u8;
                let mut last = None;
                let mut data = None;
                for attempt in 0..BLOCK_READ_ATTEMPTS {
                    if attempt > 0 {
                        tokio::time::sleep(BLOCK_RETRY_WAIT).await;
                    }
                    let request = vec![(at >> 16) as u8, (at >> 8) as u8, at as u8, len];
                    match self.command(Command::GetBackup, request).await {
                        // `CN1 CN0 ADR2 ADR1 ADR0`, then the memory.
                        Ok(reply) if reply.data.len() > 5 => {
                            data = Some(reply.data[5..].to_vec());
                            break;
                        }
                        Ok(_) => last = Some(Error::protocol("a backup block without its data")),
                        Err(e) => last = Some(e),
                    }
                }
                let Some(data) = data else {
                    return Err(last.unwrap_or(Error::NotConnected));
                };
                memory.extend(data);
                at += len as u32;
            }
        }
        let (punches, cards) = if holds_cards {
            (Vec::new(), Some(crate::card::backup::cards_from_backup(&memory)))
        } else if legacy {
            (decode_legacy_block(&memory, info.code), None)
        } else {
            (decode_backup_block(&memory, info.code), None)
        };
        Ok(StationBackup { station: info, punches, cards })
    }

    /// Stop the background task.
    pub async fn shutdown(&self) {
        let _ = self.jobs.send(Job::Shutdown).await;
    }
}

/// The background read/command loop.
async fn run_loop(
    mut transport: Transport,
    mut jobs: mpsc::Receiver<Job>,
    events: broadcast::Sender<ReaderEvent>,
) {
    let mut decoder = FrameDecoder::new();
    let mut buf = [0u8; 256];
    // At most one outstanding request (the protocol is half-duplex).
    let mut pending: Option<(u8, oneshot::Sender<Result<Frame>>)> = None;

    loop {
        tokio::select! {
            job = jobs.recv() => match job {
                Some(Job::Command { frame, reply }) => {
                    if let Err(e) = transport.write_all(&frame.to_bytes(true)).await {
                        let _ = reply.send(Err(e));
                        continue;
                    }
                    // Drop any stale waiter, keep only the newest.
                    pending = Some((frame.command, reply));
                }
                Some(Job::Shutdown) | None => break,
            },
            read = transport.read(&mut buf) => {
                let n = match read {
                    Ok(0) => break, // EOF / device gone
                    Ok(n) => n,
                    Err(e) => {
                        let _ = events.send(ReaderEvent::Error { message: e.to_string() });
                        break;
                    }
                };
                decoder.push(&buf[..n]);
                drain_decoder(&mut decoder, &mut pending, &events);
            }
        }
    }
}

/// Pull every ready item out of the decoder, routing replies and events.
fn drain_decoder(
    decoder: &mut FrameDecoder,
    pending: &mut Option<(u8, oneshot::Sender<Result<Frame>>)>,
    events: &broadcast::Sender<ReaderEvent>,
) {
    loop {
        match decoder.next_item() {
            Ok(Some(Incoming::Ack)) => {}
            Ok(Some(Incoming::Nak)) => {
                if let Some((cmd, reply)) = pending.take() {
                    let _ = reply.send(Err(Error::Nak(cmd)));
                }
            }
            Ok(Some(Incoming::Frame(frame))) => {
                // A reply if its command byte matches the outstanding request.
                if matches!(pending, Some((c, _)) if *c == frame.command) {
                    let (_, reply) = pending.take().unwrap();
                    let _ = reply.send(Ok(frame));
                } else if let Some(ev) = interpret(&frame) {
                    let _ = events.send(ev);
                } else {
                    let _ = events.send(ReaderEvent::Raw(frame));
                }
            }
            Ok(None) => break,
            Err(e) => {
                let _ = events.send(ReaderEvent::Error { message: e.to_string() });
            }
        }
    }
}

/// The command and payload that write four bytes at a byte offset on a card.
///
/// Two families, two ways of saying where — and this is the function that must not be
/// wrong, because the failure is not an error message, it is somebody's card with a
/// number written over their punches.
///
/// * **SI8 and later** (`C_WRITE_CARDX_WORD`): `[word, …]`, a single-byte *word index*
///   across the whole card. 1024 bytes ÷ 4 is 256, so one byte reaches all of it.
/// * **SI6** (`C_WRITE_CARD6_WORD`): `[block, page, word, …]` — a block is 128 bytes, a
///   page 16 of them, a word 4. SPORTident writes `[1, 7, 0]`, `[1, 7, 1]`, `[1, 7, 2]`
///   for three consecutive words, which is byte 240, 244, 248.
///
/// `None` for a family that is not written here, and for an offset that is not on the
/// card or is not the start of a word.
pub fn write_command(family: CardFamily, at: usize, data: [u8; 4]) -> Option<(Command, Vec<u8>)> {
    // A card is eight blocks of 128 bytes, and a write lands on a word boundary or not at
    // all: an unaligned one would straddle two records and corrupt both.
    if at % 4 != 0 || at + 4 > 8 * 128 {
        return None;
    }
    match family {
        CardFamily::Si6 => {
            let (block, page, word) = ((at / 128) as u8, ((at % 128) / 16) as u8, ((at % 16) / 4) as u8);
            Some((
                Command::WriteCard6Word,
                vec![block, page, word, data[0], data[1], data[2], data[3]],
            ))
        }
        CardFamily::Si8
        | CardFamily::Si9
        | CardFamily::Si10
        | CardFamily::Si11
        | CardFamily::Siac
        | CardFamily::PCard => Some((
            Command::WriteCardWord,
            vec![(at / 4) as u8, data[0], data[1], data[2], data[3]],
        )),
        // SI5 is written whole or not at all, and tCard/fCard are not written here.
        _ => None,
    }
}

/// Translate an unsolicited frame into a [`ReaderEvent`].
///
/// Insert frames carry a 2-byte station code followed by the card number; the
/// number decode below is provisional and refined against captured frames.
fn interpret(frame: &Frame) -> Option<ReaderEvent> {
    let cmd = Command::from_u8(frame.command)?;
    // Strip the leading 2-byte station code when present.
    let payload: &[u8] = if frame.data.len() >= 6 { &frame.data[2..] } else { &frame.data };

    match cmd {
        Command::Card5Inserted => {
            let number = decode_si_number(payload);
            Some(ReaderEvent::CardInserted { number, family: CardFamily::Si5 })
        }
        Command::Card6Inserted => {
            let number = decode_si_number(payload);
            Some(ReaderEvent::CardInserted { number, family: CardFamily::Si6 })
        }
        Command::Card8PlusInserted => {
            let number = decode_si_number(payload);
            // The number first: the series byte cannot tell an SI10 from an SI11 from a
            // SIAC — it says `0x0F` for all three — and the range can.
            let family = match CardFamily::from_number(number) {
                CardFamily::Unknown => payload
                    .first()
                    .and_then(|&s| CardFamily::from_series(s))
                    .unwrap_or(CardFamily::Unknown),
                known => known,
            };
            Some(ReaderEvent::CardInserted { number, family })
        }
        Command::CardRemoved => {
            // The same decode as the insert, which is the point: a station puts the
            // family byte in one frame and a zero in the other, and the two used to
            // disagree about which card had just been lifted off.
            let number = decode_si_number(payload);
            Some(ReaderEvent::CardRemoved { number })
        }
        Command::TransmitRecord => Some(ReaderEvent::Punch {
            data: frame.data.clone(),
            punch: crate::protocol::punches::decode_transmitted(&frame.data),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;
    use crate::card;

    /// The bytes that go on the wire to write a card, for both families' addressing.
    ///
    /// A pure function precisely so this can be asserted: the alternative is finding out
    /// on somebody's card, and the failure there is not an error message, it is a run
    /// written over a card number.
    #[test]
    fn a_write_addresses_the_word_it_was_given() {
        // SI8+: one flat word index. Byte 512 is word 128, where an SI10's first punch
        // goes.
        let (cmd, payload) = write_command(CardFamily::Si10, 512, [1, 2, 3, 4]).unwrap();
        assert_eq!(cmd, Command::WriteCardWord);
        assert_eq!(payload, vec![128, 1, 2, 3, 4]);

        // SI6: block, page, word. SPORTident writes `[1, 7, 0]`, `[1, 7, 1]`, `[1, 7, 2]`
        // for three consecutive words — bytes 240, 244, 248 — and so does this.
        for (byte, want) in [(240usize, [1u8, 7, 0]), (244, [1, 7, 1]), (248, [1, 7, 2])] {
            let (cmd, payload) = write_command(CardFamily::Si6, byte, [9, 9, 9, 9]).unwrap();
            assert_eq!(cmd, Command::WriteCard6Word);
            assert_eq!(payload, vec![want[0], want[1], want[2], 9, 9, 9, 9]);
        }
        // An SI6's first punch, at byte 768: block 6, page 0, word 0.
        let (_, payload) = write_command(CardFamily::Si6, 768, [0; 4]).unwrap();
        assert_eq!(payload[..3], [6, 0, 0]);
    }

    /// Refusals, which are the whole safety of this: a write that cannot be addressed
    /// exactly is not attempted at all.
    #[test]
    fn a_write_that_cannot_be_placed_exactly_is_refused() {
        // Not on a word boundary: it would straddle two records and corrupt both.
        assert!(write_command(CardFamily::Si10, 513, [0; 4]).is_none());
        assert!(write_command(CardFamily::Si6, 242, [0; 4]).is_none());
        // Off the end of the card.
        assert!(write_command(CardFamily::Si10, 1024, [0; 4]).is_none());
        // Families this does not write. An SI5 is written whole or not at all.
        assert!(write_command(CardFamily::Si5, 0, [0; 4]).is_none());
        assert!(write_command(CardFamily::TCard, 0, [0; 4]).is_none());
        assert!(write_command(CardFamily::Unknown, 0, [0; 4]).is_none());
    }

    /// Every punch address a card can be asked for is one this can actually write.
    #[test]
    fn every_punch_a_card_holds_can_be_addressed() {
        for family in [
            CardFamily::Si6,
            CardFamily::Si8,
            CardFamily::Si9,
            CardFamily::Si10,
            CardFamily::Si11,
            CardFamily::Siac,
            CardFamily::PCard,
        ] {
            for index in 0..card::punch_limit(family) {
                let at = card::punch_offset(family, index)
                    .unwrap_or_else(|| panic!("{family:?} punch {index} has no address"));
                assert!(
                    write_command(family, at, [0; 4]).is_some(),
                    "{family:?} punch {index} at {at} cannot be written"
                );
            }
        }
    }
}
