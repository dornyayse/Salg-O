//! mDNS service discovery (behind the `discovery` feature).
//!
//! steel servers advertise themselves as `_steel._tcp` on the LAN; a machine that wants to
//! find the others browses for that service type and gets addresses and metadata without
//! anybody typing an IP. Built on `mdns-sd` (pure Rust, no system Avahi/Bonjour).
//!
//! - [`Advertiser`] — a server announces its HTTP endpoint; stops on drop.
//! - [`Discovery`] — looks for the others **when asked**, and remembers what it last found.
//!
//! # Announcing always, looking only when asked
//!
//! The two halves are deliberately not symmetrical. Announcing is continuous, because a
//! machine nobody can find is not on the network in any useful sense and the cost is one
//! registration. Looking is not: it used to run a browse thread for the life of the process,
//! keeping a snapshot up to date for a question nobody had asked yet — multicast traffic on
//! somebody's venue wifi, and a list of machines that quietly aged into being wrong.
//!
//! So [`Discovery::search`] is an act with a beginning and an end. Somebody presses a
//! button, the browse runs for [`SEARCH_FOR`], and what comes back is what answered *then* —
//! which is also the honest thing to show, since a machine on a network is not a fact that
//! stays true.
//!
//! # Finding yourself
//!
//! A machine advertises to the same network it searches, so it finds its own advert. That is
//! not a peer, and it is filtered out by full name — the exact string this process
//! registered ([`Advertiser::fullname`]), handed to [`Discovery::ignoring`]. Matching on the
//! hostname instead would also hide a second steel on the same machine, which is a real
//! arrangement and a legitimate thing to find.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::api::Peer;

/// mDNS service type steel servers register and browse for.
pub const SERVICE_TYPE: &str = "_steel._tcp.local.";

/// Advertises this process's HTTP server as a `_steel._tcp` peer until dropped.
pub struct Advertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Advertiser {
    /// Announce `role` listening on `port`, with `properties` as TXT metadata
    /// (e.g. `[("version", "0.1.0")]`). Host addresses are filled in automatically from
    /// the machine's interfaces.
    ///
    /// # Two machines may have the same name
    ///
    /// The instance name used to be `{role}@{hostname}`, on the reasoning that a hostname
    /// makes a device unique. It does not: `steel-laptop` is what the second identically
    /// imaged laptop in the club's cupboard is also called, and two services advertising the
    /// same instance name in the same service type is a conflict on the wire — not a
    /// cosmetic one. Browsers see a single entry flapping between two machines, or one of
    /// them renamed to `… (2)` by whichever daemon notices, and either way one machine is
    /// invisible while appearing to be found.
    ///
    /// So the name on the network carries a short random tag, made once per process, and it
    /// is a **network identifier rather than a label**: nothing shows it to anybody. What is
    /// shown comes from the `name` property, which is the plain hostname and is welcome to
    /// be the same on both machines — that is the point. What tells them apart for a person
    /// is the address, and for everything else the address and port together.
    pub fn start(role: &str, port: u16, properties: &[(&str, &str)]) -> Result<Self> {
        let daemon = ServiceDaemon::new().context("starting mDNS daemon")?;
        let host = host_label();
        // Six hex characters: one in sixteen million of two machines colliding, against a
        // certainty of it when they are named the same, and short enough to read in a log.
        let tag = uuid::Uuid::new_v4().simple().to_string()[..6].to_owned();
        let instance = format!("{role}@{host}-{tag}");
        // Unique for the same reason the instance is, since it is derived from it. Port
        // stays in it: one machine can legitimately run two of these, and their SRV records
        // must not collide on address and port.
        let dns_host = format!("{}-{port}.local.", sanitize_label(&instance));
        let mut props: HashMap<String, String> = properties
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        // What a person should be shown. Deliberately not unique.
        props.insert("name".to_owned(), host);
        // Empty IP + `enable_addr_auto` → addresses tracked from live interfaces.
        let info = ServiceInfo::new(SERVICE_TYPE, &instance, &dns_host, "", port, props)
            .context("building service info")?
            .enable_addr_auto();
        let fullname = info.get_fullname().to_owned();
        daemon.register(info).context("registering mDNS service")?;
        tracing::info!(%fullname, port, "advertising steel service over mDNS");
        Ok(Self { daemon, fullname })
    }
}

impl Advertiser {
    /// The exact name this process registered, so a search can leave itself out.
    pub fn fullname(&self) -> &str {
        &self.fullname
    }
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

/// How long one search listens before answering.
///
/// mDNS is a question shouted at the network and answered whenever each machine gets round
/// to it, so this is a trade rather than a timeout: too short and a laptop that was busy is
/// reported as absent, too long and somebody is watching a spinner wondering whether the
/// button worked. Three seconds is comfortably past the usual answer and short enough to
/// press again without annoyance.
pub const SEARCH_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// Finds `_steel._tcp` peers on the LAN, when asked.
pub struct Discovery {
    daemon: ServiceDaemon,
    /// What the last search found. Empty until one has been run — which is a true answer,
    /// not a missing one, and the interface says as much.
    found: Arc<Mutex<HashMap<String, Peer>>>,
    /// This process's own advert, which is not a peer.
    ignoring: Option<String>,
}

impl Discovery {
    /// Ready to search. Nothing goes on the network until [`search`] is called.
    ///
    /// [`search`]: Discovery::search
    pub fn new() -> Result<Self> {
        Ok(Self {
            daemon: ServiceDaemon::new().context("starting mDNS daemon")?,
            found: Arc::new(Mutex::new(HashMap::new())),
            ignoring: None,
        })
    }

    /// Leave this process's own advert out of every search. See the module header.
    pub fn ignoring(mut self, fullname: impl Into<String>) -> Self {
        self.ignoring = Some(fullname.into());
        self
    }

    /// Ask the network who is there, and wait [`SEARCH_FOR`] for the answers.
    ///
    /// **Blocking**, and called from a blocking task by the route: the whole point is to sit
    /// still and listen. What comes back replaces the previous answer wholesale rather than
    /// being merged into it, because a machine that has been switched off does not send a
    /// goodbye anybody is guaranteed to hear — and a list that only ever grows is a list
    /// with a laptop on it that went home an hour ago.
    pub fn search(&self) -> Result<Vec<Peer>> {
        let receiver = self.daemon.browse(SERVICE_TYPE).context("browsing mDNS")?;
        let deadline = std::time::Instant::now() + SEARCH_FOR;
        let mut seen: HashMap<String, Peer> = HashMap::new();

        while let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) {
            match receiver.recv_timeout(remaining) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    if self.ignoring.as_deref() == Some(info.fullname.as_str()) {
                        continue;
                    }
                    seen.insert(info.fullname.clone(), to_peer(&info));
                }
                // A machine that says it is going while we happen to be listening.
                Ok(ServiceEvent::ServiceRemoved(_, fullname)) => {
                    seen.remove(&fullname);
                }
                Ok(_) => {}
                // The window closed, or the daemon went away. Either way, answer with what
                // arrived: a search that found nothing is an answer.
                Err(_) => break,
            }
        }

        // Best effort: leaving a browse running would put this back to the thing being
        // replaced, but failing to stop it is not a reason to lose the answer.
        let _ = self.daemon.stop_browse(SERVICE_TYPE);

        let peers = collate(seen.values().cloned().collect());
        *self.found.lock().unwrap() = seen;
        Ok(peers)
    }

    /// What the last search found, without going near the network.
    ///
    /// Empty before any search, and stale immediately afterwards — it is the previous
    /// answer, not the current state of the room.
    pub fn last_found(&self) -> Vec<Peer> {
        collate(self.found.lock().unwrap().values().cloned().collect())
    }
}

/// One entry per machine, in a stable order.
///
/// **What makes two adverts the same machine is address and port**, not the name. Names are
/// allowed to repeat — two identically imaged laptops are both called `steel-laptop`, and
/// hiding one of them because of that would be losing a machine over a label. An address and
/// port, though, is a single place: two adverts pointing at it are one server answering
/// twice, which happens while a service is being re-announced and would otherwise put the
/// same machine on screen twice.
///
/// Sorted by what a person reads first — the name, then the address — so a list of
/// identically named machines still comes back in the same order every time.
fn collate(peers: Vec<Peer>) -> Vec<Peer> {
    let mut seen: BTreeMap<(Vec<IpAddr>, u16), Peer> = BTreeMap::new();
    for peer in peers {
        seen.entry((peer.addresses.clone(), peer.port)).or_insert(peer);
    }
    let mut peers: Vec<Peer> = seen.into_values().collect();
    peers.sort_by(|a, b| {
        display_name(a)
            .cmp(display_name(b))
            .then_with(|| a.addresses.cmp(&b.addresses))
            .then_with(|| a.port.cmp(&b.port))
    });
    peers
}

/// What this machine calls itself, which is not what it is called on the network.
fn display_name(peer: &Peer) -> &str {
    peer.properties.get("name").map(String::as_str).unwrap_or(&peer.instance)
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Builds a [`Peer`] DTO from a resolved mDNS service, keeping only addresses a client
/// can actually dial (no loopback / link-local), deduped and sorted.
fn to_peer(s: &ResolvedService) -> Peer {
    let instance = s
        .fullname
        .strip_suffix(&format!(".{SERVICE_TYPE}"))
        .unwrap_or(&s.fullname)
        .to_owned();
    let addresses: Vec<IpAddr> = s
        .addresses
        .iter()
        .map(|a| a.to_ip_addr())
        .filter(is_dialable)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let properties: BTreeMap<String, String> = s
        .txt_properties
        .iter()
        .map(|p| (p.key().to_owned(), p.val_str().to_owned()))
        .collect();
    Peer { instance, host: s.host.clone(), port: s.port, addresses, properties }
}

/// Whether an address is usable to reach a peer: not loopback, not link-local.
fn is_dialable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_link_local(),
        // IPv6 unicast link-local is fe80::/10.
        IpAddr::V6(v6) => !v6.is_loopback() && (v6.segments()[0] & 0xffc0) != 0xfe80,
    }
}

/// The OS hostname as a plain string, falling back to `"unknown"`.
fn host_label() -> String {
    gethostname::gethostname()
        .to_string_lossy()
        .split('.')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_owned()
}

/// Lowercases and reduces to a DNS-safe label: `[a-z0-9]` kept, anything else → `-`,
/// collapsed, trimmed.
fn sanitize_label(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "steel".to_owned() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::time::{Duration, Instant};

    #[test]
    fn sanitize_label_makes_dns_safe() {
        assert_eq!(sanitize_label("steel_app@My Laptop"), "steel-app-my-laptop");
        assert_eq!(sanitize_label("__!!__"), "steel");
        assert_eq!(sanitize_label("Already-OK"), "already-ok");
    }

    #[test]
    fn is_dialable_drops_loopback_and_link_local() {
        assert!(is_dialable(&IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5))));
        assert!(!is_dialable(&IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!is_dialable(&IpAddr::V4(Ipv4Addr::new(169, 254, 3, 4)))); // link-local
        assert!(!is_dialable(&IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!is_dialable(&"fe80::1".parse::<IpAddr>().unwrap())); // link-local
        assert!(is_dialable(&"2a01:36d:1900::1".parse::<IpAddr>().unwrap()));
    }

    fn peer_at(name: &str, address: &str, port: u16) -> Peer {
        Peer {
            instance: format!("steel_app@{name}-{port}"),
            host: format!("{name}.local."),
            port,
            addresses: vec![address.parse().unwrap()],
            properties: BTreeMap::from([("name".to_owned(), name.to_owned())]),
        }
    }

    #[test]
    fn two_machines_called_the_same_thing_are_two_machines() {
        // The club's two identically imaged laptops. Same name, different address: both are
        // real and both have to be listed, or somebody drives to a venue with a machine
        // nobody can find.
        let peers = collate(vec![
            peer_at("steel-laptop", "192.168.1.11", 1421),
            peer_at("steel-laptop", "192.168.1.12", 1421),
        ]);
        assert_eq!(peers.len(), 2);
        assert_eq!(display_name(&peers[0]), "steel-laptop");
        assert_eq!(display_name(&peers[1]), "steel-laptop");
        // Ordered by the thing that differs, so the list does not shuffle between searches.
        assert_eq!(peers[0].addresses[0].to_string(), "192.168.1.11");
    }

    #[test]
    fn one_address_and_port_is_one_machine_however_often_it_answers() {
        // A service being re-announced answers twice in the same window.
        let peers = collate(vec![
            peer_at("steel-laptop", "192.168.1.11", 1421),
            peer_at("steel-laptop", "192.168.1.11", 1421),
        ]);
        assert_eq!(peers.len(), 1);
    }

    #[test]
    fn the_same_machine_may_run_two_of_these() {
        // One host, two ports: an app and a headless venue server, both real.
        let peers = collate(vec![
            peer_at("steel-laptop", "192.168.1.11", 1421),
            peer_at("steel-laptop", "192.168.1.11", 1499),
        ]);
        assert_eq!(peers.len(), 2);
        assert_eq!(peers[0].port, 1421);
        assert_eq!(peers[1].port, 1499);
    }

    #[test]
    fn nothing_is_known_until_something_has_been_searched_for() {
        // The distinction the interface rests on: a machine that has not looked reports an
        // empty list rather than pretending to a snapshot it never took.
        let disco = Discovery::new().unwrap();
        assert!(disco.last_found().is_empty());
    }

    /// Live mDNS: needs a real network with multicast, so it is `#[ignore]`d by default.
    /// Run with `cargo test -p steel_event --features discovery -- --ignored`.
    #[test]
    #[ignore]
    fn a_search_finds_what_is_advertised_and_leaves_out_this_process() {
        // The same role on the same host, twice: on the network this is two machines with
        // the identical name, which is the case the random tag exists for. Before it, both
        // registered `steel-test@{host}` and one of them vanished.
        let mine = Advertiser::start("steel-test", 1421, &[("kind", "test")]).unwrap();
        let other = Advertiser::start("steel-test", 1422, &[("kind", "test")]).unwrap();
        assert_ne!(mine.fullname(), other.fullname(), "two adverts, two names on the wire");

        // Searching while ignoring nothing sees both, and both call themselves the same.
        let both = Discovery::new().unwrap().search().unwrap();
        let named: Vec<&Peer> =
            both.iter().filter(|p| p.instance.starts_with("steel-test@")).collect();
        assert_eq!(named.len(), 2, "both are listed: {both:#?}");
        assert_eq!(display_name(named[0]), display_name(named[1]));

        // Searching as the owner of the first advert leaves that one out and keeps the
        // other — including when both are on this same machine, under the same name.
        let disco = Discovery::new().unwrap().ignoring(mine.fullname());
        let peers = disco.search().unwrap();
        assert!(!peers.iter().any(|p| p.instance == mine.fullname().trim_end_matches(
            &format!(".{SERVICE_TYPE}")
        )));
        let peer = peers
            .iter()
            .find(|p| p.port == 1422)
            .expect("the other advert is a peer");
        assert_eq!(peer.properties.get("kind").map(String::as_str), Some("test"));
        assert!(peer.properties.contains_key("name"), "it says what to call it");

        // And it is remembered, without going back to the network.
        assert_eq!(disco.last_found().len(), peers.len());
        drop(other);
    }

    #[test]
    #[ignore]
    fn a_search_takes_about_as_long_as_it_says_it_will() {
        let started = Instant::now();
        Discovery::new().unwrap().search().unwrap();
        let took = started.elapsed();
        assert!(took >= SEARCH_FOR, "it waited for answers: {took:?}");
        assert!(took < SEARCH_FOR + Duration::from_secs(2), "and then stopped: {took:?}");
    }
}
