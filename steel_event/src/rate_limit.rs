//! **How often somebody may try, or do, a thing** — `docs/RATE_LIMITS.md`.
//!
//! Two shapes, and every limit in the application is one of them:
//!
//! - **Strikes** ([`Guard`]): wrong tries at something guessable — a race's password, a
//!   venue's passphrase, an API key. So many within a while and whoever tried is **out** for
//!   a time, right answer or wrong. Only wrong tries count; using the thing correctly is never
//!   slowed.
//! - **Allowance** ([`Allowance`]): things that cost the deployment storage or work —
//!   making a race, importing, uploading. So many within a while, and the next is refused
//!   until the oldest has aged out.
//!
//! Counted in this process's memory. A deployment of two servers therefore allows up to twice
//! each number, and a restart forgets; both are accepted for what these are — a brake on
//! guessing and on filling the store, not an account of anything.
//!
//! **Whose tries**: a signed-in caller is their account; anybody else is the address they
//! reach the server from ([`address`]).

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

use crate::http_error::ApiError;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// Wrong tries at something guessable: `strikes` within `within`, and out for `out_for`.
pub struct Guard {
    name: &'static str,
    strikes: usize,
    within: Duration,
    out_for: Duration,
}

/// So many of a thing within a while.
pub struct Allowance {
    name: &'static str,
    at_most: usize,
    within: Duration,
}

/// A race's results password: ten wrong from one address in ten minutes, out for ten.
pub const RESULTS_PASSWORD: Guard = Guard { name: "results_password", strikes: 10, within: Duration::from_secs(600), out_for: Duration::from_secs(600) };
/// A venue's passphrase: ten wrong from one device in ten minutes, out for ten.
pub const VENUE_PASSPHRASE: Guard = Guard { name: "venue_passphrase", strikes: 10, within: Duration::from_secs(600), out_for: Duration::from_secs(600) };
/// An API key that is not one: three from one address, out for half an hour. Nobody mistypes
/// a key; one that is wrong three times is being guessed or has been taken away.
pub const API_KEY: Guard = Guard { name: "api_key", strikes: 3, within: Duration::from_secs(30 * 60), out_for: Duration::from_secs(30 * 60) };

/// Races made by one account in an hour.
pub const RACES_MADE: Allowance = Allowance { name: "races_made", at_most: 20, within: HOUR };
/// Organisations made by one account in an hour.
pub const ORGANISATIONS_MADE: Allowance = Allowance { name: "organisations_made", at_most: 5, within: HOUR };
/// Imports by one account in an hour: a whole race, an entry list.
pub const IMPORTS: Allowance = Allowance { name: "imports", at_most: 30, within: HOUR };
/// Files uploaded by one account in an hour: pictures, an organisation's files.
pub const UPLOADS: Allowance = Allowance { name: "uploads", at_most: 60, within: HOUR };

tokio::task_local! {
    static ENFORCED: ();
}

/// Runs `work` with the limits in force — for a test of one. Everywhere else in the tests they
/// are not: a suite makes hundreds of races as one made-up person from one made-up address,
/// and would be refused by its own twentieth.
#[cfg(test)]
pub async fn enforced<F: std::future::Future>(work: F) -> F::Output {
    ENFORCED.scope((), work).await
}

fn in_force() -> bool {
    !cfg!(test) || ENFORCED.try_with(|_| ()).is_ok()
}

#[derive(Default)]
struct Tally {
    times: VecDeque<Instant>,
    out_until: Option<Instant>,
    /// The last wrong thing tried, so the same one sent again and again is one strike: a page
    /// left open with a password that has since been changed asks with it on every refresh,
    /// and that is not guessing.
    last: Option<u64>,
}

fn tallies() -> &'static Mutex<HashMap<(&'static str, String), Tally>> {
    static TALLIES: std::sync::OnceLock<Mutex<HashMap<(&'static str, String), Tally>>> = std::sync::OnceLock::new();
    TALLIES.get_or_init(Default::default)
}

/// Past this many tallies the settled ones are dropped — which a flood of made-up addresses
/// would otherwise make a way to fill the memory with.
const TALLIES_AT_MOST: usize = 50_000;

fn with<T>(name: &'static str, who: &str, within: Duration, work: impl FnOnce(&mut Tally, Instant) -> T) -> T {
    let now = Instant::now();
    let mut held = tallies().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if held.len() >= TALLIES_AT_MOST {
        held.retain(|_, tally| tally.out_until.is_some_and(|until| until > now) || tally.times.back().is_some_and(|at| now.duration_since(*at) < HOUR));
    }
    let tally = held.entry((name, who.to_owned())).or_default();
    while tally.times.front().is_some_and(|at| now.duration_since(*at) > within) {
        tally.times.pop_front();
    }
    work(tally, now)
}

fn minutes(left: Duration) -> u64 {
    left.as_secs().div_ceil(60).max(1)
}

impl Guard {
    /// How much longer `who` is out, if they are.
    pub fn out(&self, who: &str) -> Option<Duration> {
        if !in_force() {
            return None;
        }
        with(self.name, who, self.within, |tally, now| tally.out_until.and_then(|until| until.checked_duration_since(now)).filter(|left| !left.is_zero()))
    }

    /// The refusal for somebody who is out, or `Ok` for somebody who may try.
    pub fn admit(&self, who: &str) -> Result<(), ApiError> {
        match self.out(who) {
            Some(left) => Err(ApiError::TooManyRequests(format!("too many wrong tries; try again in {} minutes", minutes(left)))),
            None => Ok(()),
        }
    }

    /// A wrong try by `who`, at `tried` (hashed, never kept). Returns whether that put them out.
    pub fn strike(&self, who: &str, tried: &str) -> bool {
        if !in_force() {
            return false;
        }
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        tried.hash(&mut hasher);
        let tried = hasher.finish();
        let out = with(self.name, who, self.within, |tally, now| {
            if tally.last == Some(tried) && !tally.times.is_empty() {
                return false;
            }
            tally.last = Some(tried);
            tally.times.push_back(now);
            if tally.times.len() >= self.strikes {
                tally.times.clear();
                tally.out_until = Some(now + self.out_for);
                return true;
            }
            false
        });
        if out {
            tracing::warn!(limit = self.name, who, minutes = self.out_for.as_secs() / 60, "out after repeated wrong tries");
        }
        out
    }

    /// A right try: what was counted against `who` is forgotten.
    pub fn cleared(&self, who: &str) {
        with(self.name, who, self.within, |tally, _| {
            tally.times.clear();
            tally.last = None;
        });
    }
}

impl Allowance {
    /// One more by `who`, or the refusal when they have had their allowance.
    pub fn spend(&self, who: &str) -> Result<(), ApiError> {
        if !in_force() {
            return Ok(());
        }
        let refused = with(self.name, who, self.within, |tally, now| {
            if tally.times.len() >= self.at_most {
                return tally.times.front().map(|oldest| self.within.saturating_sub(now.duration_since(*oldest)));
            }
            tally.times.push_back(now);
            None
        });
        match refused {
            Some(left) => {
                tracing::warn!(limit = self.name, who, "allowance used up");
                Err(ApiError::TooManyRequests(format!("that is as many as an hour allows; try again in {} minutes", minutes(left.max(MINUTE)))))
            }
            None => Ok(()),
        }
    }
}

/// The address a request came from, for counting.
///
/// **The last of `X-Forwarded-For`**, where there is one: a deployment's front door adds the
/// address it took the connection from at the end, so the last is the one thing in that
/// header the caller did not write themselves. The first — the usual choice — is whatever
/// the caller sent, and a limit keyed on it is a limit anybody can step around by sending a
/// different one each time. With no such header (a venue machine, reached directly) it is
/// the connection's own address.
///
/// **Behind a second proxy that last address is the proxy's**, the same for everybody. Such
/// a proxy says whose request it is in a header of its own, and `STEEL_CLIENT_ADDRESS_HEADER`
/// names it (`cf-connecting-ip` behind Cloudflare). Only to be set where nothing but that
/// proxy can reach the server: anybody who can reach it directly can write the header too.
pub fn address(headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
    static NAMED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let named = NAMED.get_or_init(|| std::env::var("STEEL_CLIENT_ADDRESS_HEADER").ok().map(|h| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty()));
    address_by(headers, peer, named.as_deref())
}

fn address_by(headers: &HeaderMap, peer: Option<SocketAddr>, named: Option<&str>) -> String {
    let said = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
    named
        .and_then(said)
        .or_else(|| said("x-forwarded-for").and_then(|v| v.rsplit(',').next().map(|v| v.trim().to_owned())).filter(|v| !v.is_empty()))
        .or_else(|| peer.map(|peer| peer.ip().to_string()))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// [`address`] of a request's parts.
pub fn address_of(headers: &HeaderMap, extensions: &axum::http::Extensions) -> String {
    address(headers, extensions.get::<axum::extract::ConnectInfo<SocketAddr>>().map(|info| info.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRIES: Guard = Guard { name: "test_tries", strikes: 3, within: Duration::from_secs(600), out_for: Duration::from_secs(600) };
    const THINGS: Allowance = Allowance { name: "test_things", at_most: 2, within: HOUR };

    #[tokio::test]
    async fn so_many_wrong_tries_and_out_right_answer_or_wrong() {
        enforced(async {
            let who = "address:so_many";
            assert!(TRIES.admit(who).is_ok());
            assert!(!TRIES.strike(who, "a"));
            assert!(!TRIES.strike(who, "b"));
            assert!(TRIES.admit(who).is_ok(), "two wrong is not out");
            assert!(TRIES.strike(who, "c"), "the third puts them out");
            assert!(matches!(TRIES.admit(who), Err(ApiError::TooManyRequests(_))));
            assert!(TRIES.admit("address:somebody_else").is_ok(), "nobody else is");
        })
        .await;
    }

    #[tokio::test]
    async fn the_same_wrong_thing_again_is_one_strike() {
        enforced(async {
            let who = "address:same_again";
            for _ in 0..20 {
                assert!(!TRIES.strike(who, "stale"), "a page asking with an old password is not guessing");
            }
            assert!(TRIES.admit(who).is_ok());
            assert!(!TRIES.strike(who, "other"));
            assert!(TRIES.strike(who, "another"));
        })
        .await;
    }

    #[tokio::test]
    async fn a_right_try_forgets_the_wrong_ones() {
        enforced(async {
            let who = "address:forgiven";
            TRIES.strike(who, "a");
            TRIES.strike(who, "b");
            TRIES.cleared(who);
            assert!(!TRIES.strike(who, "c"));
            assert!(!TRIES.strike(who, "d"));
            assert!(TRIES.admit(who).is_ok());
        })
        .await;
    }

    #[tokio::test]
    async fn an_allowance_is_spent_and_then_refused() {
        enforced(async {
            let who = "account:spender";
            assert!(THINGS.spend(who).is_ok());
            assert!(THINGS.spend(who).is_ok());
            let Err(ApiError::TooManyRequests(message)) = THINGS.spend(who) else { panic!("the third is refused") };
            assert!(message.contains("minutes"), "{message}");
            assert!(THINGS.spend("account:another").is_ok());
        })
        .await;
    }

    #[test]
    fn the_address_is_the_one_the_front_door_added() {
        let mut headers = HeaderMap::new();
        let peer: SocketAddr = "192.168.1.9:5000".parse().unwrap();
        assert_eq!(address(&headers, Some(peer)), "192.168.1.9", "reached directly: the connection's own");
        assert_eq!(address(&headers, None), "unknown");
        // What the caller wrote comes first and is not believed; the door's own is last.
        headers.insert("x-forwarded-for", "1.2.3.4, 203.0.113.7".parse().unwrap());
        assert_eq!(address(&headers, Some(peer)), "203.0.113.7");
        // Behind a proxy that names the caller itself, that is who it is.
        headers.insert("cf-connecting-ip", "198.51.100.4".parse().unwrap());
        assert_eq!(address_by(&headers, Some(peer), Some("cf-connecting-ip")), "198.51.100.4");
        assert_eq!(address_by(&headers, Some(peer), None), "203.0.113.7", "and not unless the deployment says so");
    }
}
