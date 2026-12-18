//! A debug throttle on this machine's link to the cloud: the app's answer to the network
//! throttling a browser's developer tools give a page, for the connections a browser cannot see
//! — the race's sync, the WebSocket, sign-in refreshes. `docs/TESTING_THE_APP.md`, *Slowing the
//! uplink down*.
//!
//! **In memory only**: a restart forgets it, so a machine cannot arrive at a race still slowed
//! down from last week's test.
//!
//! While it is engaged, every client from [`crate::http_client`] reaches the outside through a
//! relay on loopback ([`proxy_for`]) and the WebSocket connects through the same relay; the relay
//! delays, paces, stalls and cuts each direction. A peer on this machine or the local network
//! passes untouched unless [`Throttle::include_local`] says otherwise, so "offline" is the venue
//! that lost its uplink and kept its wifi.
//!
//! **Loss is TCP's, not the wire's.** The relay carries a byte stream, where a lost packet is
//! never seen as missing data, only as the stall while it is sent again: so a lost packet is a
//! retransmission timeout (at least 200 ms or the round trip, doubling each time the same packet
//! is lost again), with everything behind it waiting in line.

use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::Instant;

/// What the link is made to look like. All zero is no throttle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Throttle {
    /// Nothing gets through.
    pub offline: bool,
    /// Added round trip, split evenly between the two directions.
    pub latency_ms: u32,
    /// Up to this much more round trip, at random, per chunk; order is kept.
    pub jitter_ms: u32,
    /// Download and upload in kilobits per second; 0 is unlimited.
    pub down_kbps: u32,
    pub up_kbps: u32,
    /// Packets lost, in percent (at most [`MAX_LOSS_PERCENT`]) — as TCP's retransmission stalls.
    pub loss_percent: f32,
    /// An outage about this often (between half and one and a half times it, at random), in
    /// seconds; 0 is never.
    pub outage_every_s: u32,
    /// How long each outage lasts, in seconds.
    pub outage_for_s: u32,
    /// An outage resets every connection. Otherwise it stalls them — the signal gone, nothing
    /// refused — and whatever was waiting runs into its own timeout.
    pub outage_cut: bool,
    /// Slow machines on this network down too, not only the internet.
    pub include_local: bool,
}

/// Past this TCP connections barely move at all, which "Offline" says more plainly.
pub const MAX_LOSS_PERCENT: f32 = 30.0;

impl Throttle {
    pub fn is_on(&self) -> bool {
        self.offline
            || self.latency_ms > 0
            || self.jitter_ms > 0
            || self.down_kbps > 0
            || self.up_kbps > 0
            || self.loss_percent > 0.0
            || (self.outage_every_s > 0 && self.outage_for_s > 0)
    }

    /// Whether a connection to `peer` is held to this, or to an outage.
    fn applies_to(&self, peer: IpAddr) -> bool {
        engaged(self) && (self.include_local || !is_local(peer))
    }
}

/// On, or in an outage started by hand ([`drop_for`]).
fn engaged(throttle: &Throttle) -> bool {
    throttle.is_on() || outage_ends().is_some()
}

/// What the app shows: the setting, and the outage it is in or the next one due.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Status {
    pub throttle: Throttle,
    pub outage_ends_in_ms: Option<u64>,
    pub next_outage_in_ms: Option<u64>,
}

pub fn status() -> Status {
    let now = Instant::now();
    let left = |at: Instant| at.saturating_duration_since(now).as_millis() as u64;
    let ends = outage_ends();
    Status {
        throttle: current(),
        outage_ends_in_ms: ends.map(left),
        next_outage_in_ms: if ends.is_some() { None } else { NEXT_OUTAGE.lock().unwrap().map(left) },
    }
}

fn settings() -> &'static watch::Sender<Throttle> {
    static SETTINGS: OnceLock<watch::Sender<Throttle>> = OnceLock::new();
    SETTINGS.get_or_init(|| watch::Sender::new(Throttle::default()))
}

/// The throttle as it is now.
pub fn current() -> Throttle {
    *settings().borrow()
}

/// Bumped whenever connections must go another way: a client built before it is rebuilt
/// ([`crate::http_client::client`]) and the WebSocket reconnects, so nothing keeps a connection
/// made under the old setting.
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Told when connections must go another way ([`generation`]).
pub fn changes() -> watch::Receiver<Throttle> {
    settings().subscribe()
}

/// Sets the throttle, starting the relay and the outage clock the first time.
pub async fn set(mut throttle: Throttle) -> anyhow::Result<Throttle> {
    throttle.loss_percent = throttle.loss_percent.clamp(0.0, MAX_LOSS_PERCENT);
    if !throttle.loss_percent.is_finite() {
        throttle.loss_percent = 0.0;
    }
    relay().await?;
    outage_clock();
    let was = current();
    // Off is off: an outage under way ends with it.
    if !throttle.is_on() {
        outage().send_replace(None);
    }
    settings().send_replace(throttle);
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if was != throttle {
        tracing::warn!(?throttle, "network throttle changed — a debug setting");
    }
    Ok(throttle)
}

/// An outage now, for `seconds`, whatever the setting — stalling or cutting as the setting says.
pub async fn drop_for(seconds: u32) -> anyhow::Result<Status> {
    relay().await?;
    begin_outage(Duration::from_secs(u64::from(seconds.clamp(1, 600))));
    Ok(status())
}

/// Where a client should send a request to `url`: the relay while engaged, unless the address
/// is a local one the throttle leaves alone. A name is decided by the relay, once looked up.
pub fn proxy_for(url: &reqwest::Url) -> Option<String> {
    let throttle = current();
    if !engaged(&throttle) {
        return None;
    }
    let host = url.host_str()?.trim_matches(['[', ']']);
    let literal = if host.eq_ignore_ascii_case("localhost") { Some(IpAddr::from([127, 0, 0, 1])) } else { host.parse::<IpAddr>().ok() };
    if literal.is_some_and(|ip| !throttle.applies_to(ip)) {
        return None;
    }
    RELAY.get().map(|addr| format!("http://{addr}"))
}

/// A TCP connection to `host:port` through the relay while engaged, or `None` when the caller
/// should connect itself — for the WebSocket, which no proxy setting reaches.
pub async fn connect_through(host: &str, port: u16) -> anyhow::Result<Option<TcpStream>> {
    let throttle = current();
    if !engaged(&throttle) {
        return Ok(None);
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>()
        && !throttle.applies_to(ip)
    {
        return Ok(None);
    }
    let mut stream = TcpStream::connect(relay().await?).await?;
    stream.write_all(format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n").as_bytes()).await?;
    let (head, _) = read_head(&mut stream).await?;
    anyhow::ensure!(head.starts_with(b"HTTP/1.1 200"), "the throttle relay refused the connection");
    Ok(Some(stream))
}

// ---- outages ----------------------------------------------------------------------------

fn outage() -> &'static watch::Sender<Option<Instant>> {
    static OUTAGE: OnceLock<watch::Sender<Option<Instant>>> = OnceLock::new();
    OUTAGE.get_or_init(|| watch::Sender::new(None))
}

static NEXT_OUTAGE: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

/// When the outage under way ends.
fn outage_ends() -> Option<Instant> {
    (*outage().borrow()).filter(|until| *until > Instant::now())
}

/// Connections go another way when being engaged flips: through the relay or past it.
fn rerouted(was_engaged: bool) {
    if was_engaged != engaged(&current()) {
        GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        settings().send_modify(|_| {});
    }
}

fn begin_outage(length: Duration) {
    let was = engaged(&current());
    let until = Instant::now() + length;
    let until = outage_ends().map_or(until, |held| held.max(until));
    outage().send_replace(Some(until));
    tracing::warn!(seconds = length.as_secs(), cut = current().outage_cut, "network throttle: outage");
    rerouted(was);
    tokio::spawn(async move {
        tokio::time::sleep_until(until).await;
        if *outage().borrow() == Some(until) {
            outage().send_replace(None);
            rerouted(true);
        }
    });
}

/// Starts the outages the setting asks for, once per process.
fn outage_clock() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    tokio::spawn(async move {
        let mut changed = settings().subscribe();
        loop {
            let throttle = *changed.borrow_and_update();
            if throttle.outage_every_s == 0 || throttle.outage_for_s == 0 {
                *NEXT_OUTAGE.lock().unwrap() = None;
                if changed.changed().await.is_err() {
                    return;
                }
                continue;
            }
            let wait = Duration::from_secs_f64(f64::from(throttle.outage_every_s) * (0.5 + rand::random::<f64>()));
            let at = Instant::now() + wait;
            *NEXT_OUTAGE.lock().unwrap() = Some(at);
            tokio::select! {
                () = tokio::time::sleep_until(at) => {
                    let length = Duration::from_secs(u64::from(throttle.outage_for_s));
                    *NEXT_OUTAGE.lock().unwrap() = None;
                    begin_outage(length);
                    tokio::time::sleep(length).await;
                }
                r = changed.changed() => if r.is_err() { return },
            }
        }
    });
}

/// Waits out an outage that holds `peer`. `false` when it cuts instead: the connection is to
/// close.
async fn through_outage(peer: IpAddr) -> bool {
    let mut watching = outage().subscribe();
    loop {
        let throttle = current();
        let Some(until) = outage_ends().filter(|_| throttle.applies_to(peer)) else {
            return true;
        };
        if throttle.outage_cut {
            return false;
        }
        tokio::select! {
            () = tokio::time::sleep_until(until) => {}
            _ = watching.changed() => {}
        }
    }
}

// ---- the relay --------------------------------------------------------------------------

static RELAY: OnceLock<SocketAddr> = OnceLock::new();

async fn relay() -> anyhow::Result<SocketAddr> {
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = STARTING.lock().await;
    if let Some(addr) = RELAY.get() {
        return Ok(*addr);
    }
    let listener = TcpListener::bind((IpAddr::from([127, 0, 0, 1]), 0)).await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else { continue };
            tokio::spawn(async move {
                if let Err(e) = relay_one(client).await {
                    tracing::debug!("throttle relay: {e:#}");
                }
            });
        }
    });
    let _ = RELAY.set(addr);
    Ok(addr)
}

/// One client connection: `CONNECT host:port` (HTTPS, the WebSocket) or a plain request in
/// absolute form (`GET http://host/…`), which goes upstream as it came.
async fn relay_one(mut client: TcpStream) -> anyhow::Result<()> {
    let (head, rest) = read_head(&mut client).await?;
    let line = String::from_utf8_lossy(head.split(|b| *b == b'\n').next().unwrap_or_default()).into_owned();
    let mut words = line.split_whitespace();
    let (method, target) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let tunnel = method.eq_ignore_ascii_case("CONNECT");
    let authority = if tunnel {
        target.to_owned()
    } else {
        let url = reqwest::Url::parse(target)?;
        format!("{}:{}", url.host_str().unwrap_or_default(), url.port_or_known_default().unwrap_or(80))
    };
    // Connected before offline is decided: a local peer still gets through, and only its
    // address says whether it is one.
    let upstream = match TcpStream::connect(&authority).await {
        Ok(upstream) => upstream,
        Err(e) => {
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n").await;
            return Err(e.into());
        }
    };
    let peer = upstream.peer_addr()?.ip();
    // A new connection in an outage hangs, as a connect with no signal does — or is refused.
    if (current().offline && current().applies_to(peer)) || !through_outage(peer).await {
        let _ = client.write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\n\r\n").await;
        return Ok(());
    }
    let first = if tunnel {
        client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
        rest
    } else {
        [head, rest].concat()
    };
    let _ = upstream.set_nodelay(true);
    let _ = client.set_nodelay(true);
    let (client_read, client_write) = client.into_split();
    let (upstream_read, upstream_write) = upstream.into_split();
    tokio::select! {
        r = pump(client_read, upstream_write, first, peer, Direction::Up) => r,
        r = pump(upstream_read, client_write, Vec::new(), peer, Direction::Down) => r,
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Up,
    Down,
}

/// Whether a connection to `peer` is to close now: offline, or an outage that cuts.
fn cut(peer: IpAddr) -> bool {
    let throttle = current();
    throttle.applies_to(peer) && (throttle.offline || (throttle.outage_cut && outage_ends().is_some()))
}

/// A TCP segment's worth of payload, for counting packets.
const SEGMENT: usize = 1460;

/// How long the packets of a chunk of `len` bytes stall for being lost and sent again.
fn retransmissions(len: usize, throttle: &Throttle) -> Duration {
    if throttle.loss_percent <= 0.0 {
        return Duration::ZERO;
    }
    let p = f64::from(throttle.loss_percent.min(MAX_LOSS_PERCENT)) / 100.0;
    let packets = len.div_ceil(SEGMENT).max(1) as i32;
    if rand::random::<f64>() >= 1.0 - (1.0 - p).powi(packets) {
        return Duration::ZERO;
    }
    let mut timeout = Duration::from_millis(u64::from(throttle.latency_ms).max(200));
    let mut stalled = timeout;
    // The same packet lost again doubles the wait, as TCP's back-off does; six times is a minute.
    for _ in 0..6 {
        if rand::random::<f64>() >= p {
            break;
        }
        timeout *= 2;
        stalled += timeout;
    }
    stalled
}

/// One direction of a relayed connection: a delay line of half the round trip (plus jitter, plus
/// any retransmission stall), then paced to the rate, waiting out a stalling outage. The throttle
/// is read afresh for every chunk, so a change applies to a connection already open; going
/// offline, or an outage that cuts, closes it.
async fn pump(
    mut from: impl AsyncRead + Unpin + Send,
    mut to: impl AsyncWrite + Unpin + Send,
    first: Vec<u8>,
    peer: IpAddr,
    direction: Direction,
) -> anyhow::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<(Instant, Vec<u8>)>(32);
    let mut settings_changed = changes();
    let mut outage_changed = outage().subscribe();
    let reader = async move {
        if !first.is_empty() && tx.send((Instant::now(), first)).await.is_err() {
            return;
        }
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            tokio::select! {
                read = from.read(&mut buffer) => match read {
                    Ok(0) | Err(_) => return,
                    Ok(n) => if tx.send((Instant::now(), buffer[..n].to_vec())).await.is_err() { return },
                },
                changed = settings_changed.changed() => if changed.is_err() || cut(peer) { return },
                changed = outage_changed.changed() => if changed.is_err() || cut(peer) { return },
            }
        }
    };
    let writer = async move {
        let mut free_at = Instant::now();
        let mut last_due = Instant::now();
        while let Some((read_at, bytes)) = rx.recv().await {
            if !through_outage(peer).await || cut(peer) {
                break;
            }
            let throttle = current();
            if !throttle.applies_to(peer) {
                to.write_all(&bytes).await?;
                continue;
            }
            let jitter = if throttle.jitter_ms > 0 { rand::random::<f64>() * f64::from(throttle.jitter_ms) / 2.0 } else { 0.0 };
            let due = read_at + Duration::from_secs_f64((f64::from(throttle.latency_ms) / 2.0 + jitter) / 1000.0);
            last_due = last_due.max(due) + retransmissions(bytes.len(), &throttle);
            tokio::time::sleep_until(last_due).await;
            if !through_outage(peer).await || cut(peer) {
                break;
            }
            let kbps = match direction {
                Direction::Up => throttle.up_kbps,
                Direction::Down => throttle.down_kbps,
            };
            if kbps == 0 {
                to.write_all(&bytes).await?;
                continue;
            }
            // A tenth of a second's worth at a time, so a large body trickles rather than lands.
            let slice = (kbps as usize * 1000 / 8 / 10).max(512);
            for part in bytes.chunks(slice) {
                to.write_all(part).await?;
                let takes = Duration::from_secs_f64(part.len() as f64 * 8.0 / (f64::from(kbps) * 1000.0));
                free_at = free_at.max(Instant::now()) + takes;
                tokio::time::sleep_until(free_at).await;
            }
        }
        to.shutdown().await.ok();
        anyhow::Ok(())
    };
    let (_, written) = tokio::join!(reader, writer);
    written
}

/// Reads up to the end of an HTTP head; returns it and whatever came after it.
async fn read_head(stream: &mut TcpStream) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let mut held = Vec::with_capacity(1024);
    let mut buffer = [0u8; 2048];
    loop {
        let n = stream.read(&mut buffer).await?;
        anyhow::ensure!(n > 0, "closed before the end of the request head");
        held.extend_from_slice(&buffer[..n]);
        if let Some(end) = held.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = held.split_off(end + 4);
            return Ok((held, rest));
        }
        anyhow::ensure!(held.len() < 16 * 1024, "request head too long");
    }
}

/// This machine, or an address that is not on the internet.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test for the lot, since the throttle is the process's: the slow link is slow, loss
    /// stalls, offline refuses, an outage stalls or cuts, a local peer is spared unless asked,
    /// and off is off.
    #[tokio::test]
    async fn the_relay_slows_loses_stalls_cuts_and_spares() {
        let app = axum::Router::new().route("/big", axum::routing::get(|| async { vec![b'x'; 40_000] }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let url = format!("http://{addr}/big");
        let timed = || async {
            let started = std::time::Instant::now();
            let request = crate::http_client::client().get(&url).timeout(Duration::from_secs(10)).send();
            let status = match request.await {
                Ok(response) => {
                    let status = response.status().as_u16();
                    response.bytes().await.ok().map(|_| status)
                }
                Err(_) => None,
            };
            (status, started.elapsed())
        };
        let local = |throttle: Throttle| Throttle { include_local: true, ..throttle };

        let (status, quick) = timed().await;
        assert_eq!(status, Some(200));

        // Loopback is spared unless asked.
        set(Throttle { latency_ms: 400, ..Default::default() }).await.unwrap();
        let (_, spared) = timed().await;
        assert!(spared < Duration::from_millis(300), "a local peer was slowed: {spared:?}");

        // 40 kB at 400 kbit/s is 0.8 s, plus the round trip.
        set(local(Throttle { latency_ms: 200, down_kbps: 400, ..Default::default() })).await.unwrap();
        let (status, slow) = timed().await;
        assert_eq!(status, Some(200));
        assert!(slow >= Duration::from_millis(900), "not slowed: {slow:?} (unthrottled {quick:?})");

        // 28 segments at 25 % loss: some stall is all but certain (1 in 3000 that none is lost).
        set(local(Throttle { loss_percent: 25.0, ..Default::default() })).await.unwrap();
        let (status, lossy) = timed().await;
        assert_eq!(status, Some(200), "loss is a stall, never corruption");
        assert!(lossy >= Duration::from_millis(200), "no retransmission stall: {lossy:?}");

        set(local(Throttle { offline: true, ..Default::default() })).await.unwrap();
        let (status, _) = timed().await;
        assert_ne!(status, Some(200), "offline let a request through");

        // An outage by hand, stalling: the request waits it out and then succeeds.
        set(local(Throttle::default())).await.unwrap();
        drop_for(1).await.unwrap();
        assert!(super::status().outage_ends_in_ms.is_some());
        let (status, stalled) = timed().await;
        assert_eq!(status, Some(200));
        assert!(stalled >= Duration::from_millis(800), "the outage did not hold it: {stalled:?}");

        // Cutting: refused while it lasts.
        set(local(Throttle { outage_cut: true, ..Default::default() })).await.unwrap();
        drop_for(1).await.unwrap();
        let (status, _) = timed().await;
        assert_ne!(status, Some(200), "a cutting outage let a request through");
        tokio::time::sleep(Duration::from_millis(1100)).await;

        set(Throttle::default()).await.unwrap();
        let (status, again) = timed().await;
        assert_eq!(status, Some(200));
        assert!(again < Duration::from_millis(300), "still slow once off: {again:?}");
        assert!(super::status().outage_ends_in_ms.is_none());
    }
}
