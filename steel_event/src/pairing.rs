//! Signing in on a machine that cannot run a sign-in.
//!
//! Two of the four surfaces in `steel_ui/src/auth/surface.ts` cannot use Google: the Android app,
//! because Google refuses a phone webview whatever the origin, and a browser on a venue
//! machine's address, because `192.168.1.9` is not a domain anybody can authorise. Neither is a
//! bug to fix in the client — both are somebody else's rule. So the sign-in happens **somewhere
//! it can**, a real browser on the deployment's domain, and what is solved here is carrying the
//! result back.
//!
//! 1. The device asks for a pairing, sending the **hash** of a secret it has just made
//!    (`POST {PAIRING_PATH}`), and gets back a short code and how long it has.
//! 2. It shows the code and the address. Somebody opens that address in an ordinary browser and
//!    signs in normally.
//! 3. They type the code and confirm what they are letting in (`POST {PAIRING_PATH}/approve`),
//!    a request carrying an ordinary ID token — so the server knows whose account this is.
//! 4. The device presents its secret and collects a custom token (`GET {PAIRING_PATH}/{code}`),
//!    which it exchanges for a real session.
//!
//! **Both a code and a secret, because either alone leaves a hole.** The code is typed by a
//! person and is what ties the account to *this* device; without it a device could be handed a
//! session for whoever approved next. The secret never leaves the device — only its hash is sent
//! — and is what makes a short code safe: overhearing it, reading it off a screen or guessing it
//! collects nothing.
//!
//! The residual risk is the one every flow of this shape has: an attacker runs their *own*
//! pairing and talks somebody into approving that code. Nothing cryptographic prevents it,
//! because the person is doing it — so the approval page describes the device rather than
//! showing a bare code, and the window is minutes rather than hours.
//!
//! **Mounted by steel_online only**, and only with a service-account key configured
//! ([`crate::custom_token`]). A venue machine must not: that key can mint a session for any
//! account in the project.

use anyhow::{bail, Context, Result};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::custom_token::CustomTokens;

/// Where pairings live.
///
/// Not event-scoped: signing in is not something you do to a race. Written **untracked**, so
/// none of it reaches the audit trail — a race's history is the race, not who signed in
/// while it was on.
pub const NAMESPACE: &str = "auth_pairing";

/// How long a pairing may be approved and collected within.
///
/// Long enough to find a phone, unlock it, open a page and sign in — which is the slow part,
/// and is slower at a windy car park than at a desk. Short enough that a code left on a
/// screen is not a standing invitation.
pub const LIFETIME_SECONDS: i64 = 600;

/// Wrong codes, in a row, before this deployment stops answering approvals for a while.
///
/// The counter is global rather than per pairing, because guessing is done *across* codes:
/// an attacker tries one guess against every pending pairing, and a per-pairing counter
/// would never reach its limit.
///
/// **It is defence in depth, not the control.** What guessing a live code could achieve is
/// approving it with the attacker's own account, so that somebody's device ends up signed in
/// as *them* and whatever is typed on it lands in the attacker's race. Collecting is not on
/// the table — that needs the secret. Against a space of thirty to the eighth with a handful
/// of codes live at a time, the search is hopeless with or without a pause; the pause is
/// there to make the attempt visible and cheap to stop, not to be the thing that stops it.
///
/// Which is also why the counter is read and written rather than incremented atomically:
/// concurrent guesses can lose a count, and that costs a few attempts out of an impossible
/// number. Worth knowing before anybody moves this to a place where it *is* the control.
const GUESSES_BEFORE_PAUSE: u32 = 20;

/// How long that pause lasts.
const PAUSE_SECONDS: i64 = 60;

/// Pairings that may be open at once, across the deployment.
///
/// Bounds what an unauthenticated caller can make this database hold. Deliberately far
/// above real use — a pairing lives ten minutes and is started by a person holding a
/// device — so reaching it means somebody is hammering the route, not that a club is busy.
const MOST_AT_ONCE: usize = 200;

/// How recent a wrong code has to be to still count towards the pause.
const COUNTING_WINDOW_SECONDS: i64 = 300;

/// Alphabet for the typed code: no `I`, `L`, `O`, `U`, `0`, `1`.
///
/// Crockford's set, for the reason it exists — this is read off one screen and typed into
/// another, sometimes across a car park, and `0`/`O` is the pair that costs the attempt.
const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Characters in a code. Thirty to the eighth is a little over 39 bits, which with the
/// pause above is far past guessable and still two short groups to read out.
const CODE_LENGTH: usize = 8;

/// A pairing, as stored.
///
/// Note what is **not** here: the secret (only its hash), and the minted token (made when it
/// is collected, never held). A dump of this namespace hands over nothing that can be used.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pairing {
    /// The typed code. Also the key this is stored under.
    pub code: String,
    /// SHA-256 of the device's secret, hex.
    pub verifier_hash: String,
    /// What the device says it is, shown on the approval page.
    pub device: DeviceDescription,
    pub created_at: String,
    pub expires_at: String,
    /// Who approved it, once somebody has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_at: Option<String>,
    /// Set when the token has been handed over. A pairing is collectable **once**.
    #[serde(default)]
    pub collected: bool,
}

/// What the device says it is. Shown to the person approving, and nothing else.
///
/// Not trusted, and it does not need to be — it is a description on a screen, next to a code
/// the reader is holding. It is escaped where it is displayed like any other text from
/// outside.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceDescription {
    /// `android`, `venue`, `desktop` — whichever surface asked.
    #[serde(default)]
    pub kind: String,
    /// Something a person recognises: "the laptop at the finish", a phone's model.
    #[serde(default)]
    pub name: String,
}

/// What the device is told when it asks for a pairing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingStarted {
    pub code: String,
    pub expires_at: String,
    pub expires_in_seconds: i64,
}

/// What the device is told while it waits, and at the end.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PairingState {
    /// Nobody has approved it yet. Keep asking.
    Waiting,
    /// Approved, and here is the token to exchange. Said exactly once.
    Ready { custom_token: String, uid: String },
    /// Too late, already used, or never existed. All one answer on purpose: telling a
    /// caller that a code *did* exist is telling them their guess was close.
    Gone,
}

/// What the approval page shows before anybody presses anything.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingRequest {
    pub code: String,
    pub device: DeviceDescription,
    pub expires_at: String,
}

/// The pairing store, over the shared change tracker.
#[derive(Clone)]
pub struct Pairings {
    core: steel_core::Core,
    tokens: CustomTokens,
}

impl Pairings {
    pub fn new(core: steel_core::Core, tokens: CustomTokens) -> Self {
        Self { core, tokens }
    }

    /// Begin one. The device has already made its secret; this only ever sees the hash.
    pub async fn start(
        &self,
        verifier_hash: &str,
        device: DeviceDescription,
    ) -> Result<PairingStarted> {
        if verifier_hash.len() != 64 || !verifier_hash.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("a pairing needs the hash of a secret, as 64 hex characters");
        }
        // Spent and expired pairings are cleared here, by the thing that makes them.
        //
        // Not on a timer: a timer is a second place to configure, a thing to forget on one
        // deployment, and — since this shipped without one — a thing that is easy to write
        // and never call. Sweeping on the way in ties the clearing to the creating, so the
        // namespace cannot grow while nobody is pairing, and cannot grow *because* somebody
        // is. A failure to sweep must not stop somebody signing in, so it is logged rather
        // than raised.
        if let Err(e) = self.sweep().await {
            tracing::warn!("could not clear old pairings: {e:#}");
        }

        // Starting a pairing is the one write on this server that takes **no credential** —
        // it cannot, since the whole point is a device that has none — so it is also the one
        // place where anybody at all can make this database grow. Each attempt stores a
        // record that lives ten minutes, so a script calling this in a loop holds as many as
        // it can make in ten minutes, for ever, at no cost to itself.
        //
        // The cap is what makes that bounded rather than a matter of how fast somebody's
        // connection is. It is far above any real use: pairings last minutes and are started
        // by a person holding a phone, so a deployment with a hundred of them live at once
        // is one being played with. When it bites, what is refused is the *new* attempt —
        // never an existing one, so a flood cannot take a pairing away from somebody who is
        // halfway through reading a code out.
        let live = self.core.count(NAMESPACE, "pairing:").await.unwrap_or(0);
        if live >= MOST_AT_ONCE {
            tracing::warn!(live, "refusing a pairing: too many are already open");
            bail!("too many devices are being signed in just now — try again in a few minutes");
        }

        let now = chrono::Utc::now();
        let expires = now + chrono::Duration::seconds(LIFETIME_SECONDS);

        // Retried rather than assumed unique: the space is enormous, and a collision would
        // otherwise hand two devices one pairing, which is the one failure here that would
        // be a real breach rather than an inconvenience.
        for _ in 0..8 {
            let code = mint_code();
            if self.core.get::<Pairing>(NAMESPACE, &key(&code)).await?.is_some() {
                continue;
            }
            let pairing = Pairing {
                code: code.clone(),
                verifier_hash: verifier_hash.to_ascii_lowercase(),
                device,
                created_at: now.to_rfc3339(),
                expires_at: expires.to_rfc3339(),
                uid: None,
                approved_at: None,
                collected: false,
            };
            self.core.set_untracked(NAMESPACE, &key(&code), &pairing).await?;
            tracing::info!(kind = %pairing.device.kind, "a device asked to be paired");
            return Ok(PairingStarted {
                code,
                expires_at: expires.to_rfc3339(),
                expires_in_seconds: LIFETIME_SECONDS,
            });
        }
        bail!("could not allocate a pairing code")
    }

    /// What the approval page shows for `code`, before anybody approves it.
    ///
    /// Requires a signed-in caller at the route, so this is not a way to enumerate pending
    /// pairings anonymously — and a wrong code counts as a guess, exactly as approving does.
    pub async fn describe(&self, code: &str) -> Result<Option<PairingRequest>> {
        // Paused for the same reason approving is, and this is the half that was missed:
        // looking a code up is the *cheaper* way to find a live one, so rate-limiting only
        // the approval left the search itself open. An attacker could walk the code space
        // here undisturbed, note a code that answered, and approve it once the pause on the
        // other route had lapsed.
        if self.paused().await? {
            bail!("too many wrong codes just now — wait a moment and try again");
        }
        let code = normalise(code);
        match self.live(&code).await? {
            Some(pairing) if pairing.uid.is_none() => Ok(Some(PairingRequest {
                code: pairing.code,
                device: pairing.device,
                expires_at: pairing.expires_at,
            })),
            // A code that exists and has already been approved is somebody reloading the
            // page they just used, not somebody guessing. Counting it made a person who
            // pressed refresh into an attack signal — the same mistake as counting last
            // month's typos, in a smaller place. The answer they get is unchanged, so
            // nothing is disclosed by declining to count it.
            Some(_) => Ok(None),
            None => {
                self.record_a_guess().await?;
                Ok(None)
            }
        }
    }

    /// Hand this account to whoever is holding `code`.
    ///
    /// `uid` comes from a verified Firebase ID token on the request — never from the body.
    pub async fn approve(&self, code: &str, uid: &str) -> Result<()> {
        if self.paused().await? {
            bail!("too many wrong codes just now — wait a moment and try again");
        }
        let code = normalise(code);
        let Some(mut pairing) = self.live(&code).await? else {
            self.record_a_guess().await?;
            bail!("that code is not one this server is waiting for");
        };
        if pairing.uid.is_some() {
            bail!("that code has already been approved");
        }
        pairing.uid = Some(uid.to_string());
        pairing.approved_at = Some(chrono::Utc::now().to_rfc3339());
        self.core.set_untracked(NAMESPACE, &key(&code), &pairing).await?;
        tracing::info!(%uid, kind = %pairing.device.kind, "a device was paired to an account");
        Ok(())
    }

    /// The device asking whether it may come in yet.
    ///
    /// `verifier` is the secret whose hash was sent at the start. This is the only step that
    /// hands anything over, and it is the only step the code alone cannot reach.
    pub async fn collect(&self, code: &str, verifier: &str) -> Result<PairingState> {
        let code = normalise(code);
        let Some(mut pairing) = self.live(&code).await? else {
            return Ok(PairingState::Gone);
        };
        if hash_of(verifier) != pairing.verifier_hash {
            // Not counted as a guess: the code was right, so this is a device with the
            // wrong secret, which is a bug or an attempt that the secret already stopped.
            // Answered as if the pairing were not there, because it is not — not to them.
            tracing::warn!("a pairing was collected with the wrong secret");
            return Ok(PairingState::Gone);
        }
        let Some(uid) = pairing.uid.clone() else {
            return Ok(PairingState::Waiting);
        };

        // Marked collected **before** the token is minted, and the pairing is spent whatever
        // happens next. A retry after a failed mint gets `Gone` and starts again, which is
        // the safe direction: the alternative is a code that can be collected twice.
        pairing.collected = true;
        self.core.set_untracked(NAMESPACE, &key(&code), &pairing).await?;

        let custom_token = self.tokens.mint(&uid).context("minting the paired session")?;
        tracing::info!(%uid, "a paired device collected its session");
        Ok(PairingState::Ready { custom_token, uid })
    }

    /// Drop pairings whose time is up.
    ///
    /// Expiry is enforced on read, so this is only housekeeping — but without it the
    /// namespace grows by one key per attempt for ever, and the thing that grows for ever is
    /// eventually the thing that breaks.
    pub async fn sweep(&self) -> Result<usize> {
        let now = chrono::Utc::now();
        let all: Vec<(String, Pairing)> = self.core.get_by_prefix(NAMESPACE, "pairing:", "$").await?;
        let mut gone = 0;
        for (key, pairing) in all {
            let past = chrono::DateTime::parse_from_rfc3339(&pairing.expires_at)
                .map(|at| at.with_timezone(&chrono::Utc) < now)
                .unwrap_or(true);
            if past || pairing.collected {
                self.core.delete_untracked(NAMESPACE, &key).await?;
                gone += 1;
            }
        }
        Ok(gone)
    }

    /// The pairing behind `code`, if it is still usable.
    async fn live(&self, code: &str) -> Result<Option<Pairing>> {
        let Some(pairing) = self.core.get::<Pairing>(NAMESPACE, &key(code)).await? else {
            return Ok(None);
        };
        if pairing.collected {
            return Ok(None);
        }
        let expired = chrono::DateTime::parse_from_rfc3339(&pairing.expires_at)
            .map(|at| at.with_timezone(&chrono::Utc) < chrono::Utc::now())
            .unwrap_or(true);
        Ok(if expired { None } else { Some(pairing) })
    }

    async fn record_a_guess(&self) -> Result<()> {
        let mut state =
            self.core.get::<Guessing>(NAMESPACE, GUESSES).await?.unwrap_or_default();
        let now = chrono::Utc::now();

        // Wrong codes are only counted while they are *recent*. Without this the count is
        // for all time, so twenty typos spread over a month eventually pause a server that
        // nobody is attacking — and the person it stops is whoever happens to be signing a
        // phone in that afternoon. Twenty in five minutes is somebody guessing; twenty since
        // the spring is a busy season.
        let stale = state
            .counting_since
            .as_deref()
            .and_then(|since| chrono::DateTime::parse_from_rfc3339(since).ok())
            .map(|since| now.signed_duration_since(since).num_seconds() > COUNTING_WINDOW_SECONDS)
            .unwrap_or(true);
        if stale {
            state.wrong = 0;
            state.counting_since = Some(now.to_rfc3339());
        }

        state.wrong += 1;
        if state.wrong >= GUESSES_BEFORE_PAUSE {
            state.wrong = 0;
            state.counting_since = Some(now.to_rfc3339());
            state.paused_until =
                Some((now + chrono::Duration::seconds(PAUSE_SECONDS)).to_rfc3339());
            tracing::warn!("pausing pairing approvals after repeated wrong codes");
        }
        self.core.set_untracked(NAMESPACE, GUESSES, &state).await
    }

    async fn paused(&self) -> Result<bool> {
        let Some(state) = self.core.get::<Guessing>(NAMESPACE, GUESSES).await? else {
            return Ok(false);
        };
        let Some(until) = state.paused_until else { return Ok(false) };
        Ok(chrono::DateTime::parse_from_rfc3339(&until)
            .map(|at| at.with_timezone(&chrono::Utc) > chrono::Utc::now())
            .unwrap_or(false))
    }
}

/// Wrong codes seen lately, across every pairing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Guessing {
    #[serde(default)]
    wrong: u32,
    /// When the current run of wrong codes started, so an old one stops counting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    counting_since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paused_until: Option<String>,
}

const GUESSES: &str = "guessing";

fn key(code: &str) -> String {
    format!("pairing:{code}")
}

/// Codes are compared in one shape, so `h7k2qxab`, `H7K2QXAB` and `H7K2-QXAB` are one code.
///
/// The hyphen is how it is displayed, and somebody typing what they see should not be wrong
/// for having typed what they saw.
fn normalise(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn mint_code() -> String {
    let mut rng = rand::rng();
    (0..CODE_LENGTH)
        .map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char)
        .collect()
}

/// SHA-256, hex. The device sends this; the secret behind it stays on the device.
pub fn hash_of(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pairings() -> Pairings {
        let dir = tempfile::tempdir().unwrap();
        let core = steel_core::Core::open(dir.path().join("t.redb")).unwrap();
        // Leaked so the directory outlives the test's store, which is what a temp dir in a
        // test is always for.
        std::mem::forget(dir);
        Pairings::new(core, crate::custom_token::tests_support::a_key())
    }

    fn secret() -> (String, String) {
        let verifier = "a-device-secret-32-bytes-of-random".to_string();
        let hash = hash_of(&verifier);
        (verifier, hash)
    }

    #[tokio::test]
    async fn a_device_waits_then_collects_once() {
        let pairings = pairings().await;
        let (verifier, hash) = secret();

        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();

        // Nothing to collect before anybody approves.
        assert!(matches!(
            pairings.collect(&started.code, &verifier).await.unwrap(),
            PairingState::Waiting
        ));

        pairings.approve(&started.code, "user-1").await.unwrap();

        let state = pairings.collect(&started.code, &verifier).await.unwrap();
        let PairingState::Ready { uid, custom_token } = state else {
            panic!("should be ready, got {state:?}");
        };
        assert_eq!(uid, "user-1");
        assert!(!custom_token.is_empty());

        // And exactly once: a collected pairing is spent, so a token seen in a log or a
        // proxy cannot be collected again by somebody else.
        assert!(matches!(
            pairings.collect(&started.code, &verifier).await.unwrap(),
            PairingState::Gone
        ));
    }

    #[tokio::test]
    async fn the_code_alone_cannot_collect() {
        // The property the whole design rests on: knowing the code — overheard, read off a
        // screen, guessed — must not be enough.
        let pairings = pairings().await;
        let (_verifier, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        pairings.approve(&started.code, "user-1").await.unwrap();

        let state = pairings.collect(&started.code, "not-the-secret").await.unwrap();
        assert!(matches!(state, PairingState::Gone), "got {state:?}");

        // And the real device is not locked out by somebody else's attempt.
        assert!(matches!(
            pairings.collect(&started.code, &_verifier).await.unwrap(),
            PairingState::Ready { .. }
        ));
    }

    #[tokio::test]
    async fn a_code_is_approved_once() {
        let pairings = pairings().await;
        let (_v, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        pairings.approve(&started.code, "user-1").await.unwrap();
        // The second person to type it must not be able to replace whose account it is.
        assert!(pairings.approve(&started.code, "user-2").await.is_err());
    }

    #[tokio::test]
    async fn typing_it_the_way_it_looks_works() {
        let pairings = pairings().await;
        let (verifier, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();

        let shown = format!("{}-{}", &started.code[..4], &started.code[4..]).to_lowercase();
        pairings.approve(&shown, "user-1").await.unwrap();
        assert!(matches!(
            pairings.collect(&started.code, &verifier).await.unwrap(),
            PairingState::Ready { .. }
        ));
    }

    #[tokio::test]
    async fn guessing_pauses_the_whole_server() {
        // Per-pairing counters never trip: an attacker tries one guess against each of a
        // thousand codes. So the limit is global, and this proves it.
        let pairings = pairings().await;
        for _ in 0..GUESSES_BEFORE_PAUSE {
            let _ = pairings.approve("ZZZZZZZZ", "user-1").await;
        }
        let (_v, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        let error = pairings.approve(&started.code, "user-1").await.unwrap_err().to_string();
        assert!(error.contains("wait a moment"), "{error}");
    }

    /// Looking a code up is rate-limited too, not only approving it.
    ///
    /// The hole this closes: `describe` is the cheaper way to find a live code, so limiting
    /// only `approve` left the search itself open — walk the space here undisturbed, note
    /// what answered, approve it after the pause lapses.
    #[tokio::test]
    async fn looking_a_code_up_is_paused_as_well() {
        let pairings = pairings().await;
        for _ in 0..GUESSES_BEFORE_PAUSE {
            let _ = pairings.describe("ZZZZZZZZ").await;
        }
        let (_v, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        let error = pairings.describe(&started.code).await.unwrap_err().to_string();
        assert!(error.contains("wait a moment"), "{error}");
    }

    /// Nothing is left behind, without anything having to remember to tidy up.
    ///
    /// The namespace is written to on every attempt and read by nothing that would notice it
    /// growing, which is the shape of a leak found in a year by a bill. `sweep` was written
    /// for exactly this and then called from nowhere but a test — so the call is now on the
    /// path that creates the garbage, and this is what says so.
    #[tokio::test]
    async fn starting_one_clears_the_ones_that_are_over() {
        let pairings = pairings().await;
        let (verifier, hash) = secret();

        let spent = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        pairings.approve(&spent.code, "user-1").await.unwrap();
        pairings.collect(&spent.code, &verifier).await.unwrap();

        let abandoned = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        let mut stored: Pairing =
            pairings.core.get(NAMESPACE, &key(&abandoned.code)).await.unwrap().unwrap();
        stored.expires_at = (chrono::Utc::now() - chrono::Duration::seconds(1)).to_rfc3339();
        pairings.core.set_untracked(NAMESPACE, &key(&abandoned.code), &stored).await.unwrap();

        // The next person to sign a device in takes both of those with them.
        let fresh = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        let left: Vec<(String, Pairing)> =
            pairings.core.get_by_prefix(NAMESPACE, "pairing:", "$").await.unwrap();
        assert_eq!(left.len(), 1, "only the new one should be left");
        assert_eq!(left[0].1.code, fresh.code);
    }

    /// What an unauthenticated caller can make this database hold is bounded.
    ///
    /// Starting a pairing takes no credential — it cannot, since the device has none — so
    /// this is the one write on the server anybody at all can perform. Without a cap, a
    /// script in a loop holds as many records as it can make in ten minutes, indefinitely.
    ///
    /// The half that matters as much: what is refused is the **new** attempt. A flood must
    /// not be able to take a pairing away from somebody halfway through reading a code out.
    #[tokio::test]
    async fn a_flood_is_capped_and_takes_nobody_elses_pairing_away() {
        let pairings = pairings().await;
        let (verifier, hash) = secret();

        // Somebody real, part-way through.
        let mine = pairings.start(&hash, DeviceDescription::default()).await.unwrap();

        while pairings.core.count(NAMESPACE, "pairing:").await.unwrap() < MOST_AT_ONCE {
            pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        }

        let error = pairings
            .start(&hash, DeviceDescription::default())
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("try again"), "{error}");

        // And the one already in somebody's hand still works.
        pairings.approve(&mine.code, "user-1").await.unwrap();
        assert!(matches!(
            pairings.collect(&mine.code, &verifier).await.unwrap(),
            PairingState::Ready { .. }
        ));
    }

    /// Pressing refresh is not an attack.
    ///
    /// A person who has just approved a code and reloads the page hits `describe` with a
    /// code that exists and is spent. Counting that as a guess made ordinary use push the
    /// server towards a pause — the same mistake as counting last month's typos, in a
    /// smaller place.
    #[tokio::test]
    async fn reloading_after_approving_is_not_counted_as_a_guess() {
        let pairings = pairings().await;
        let (_v, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        pairings.approve(&started.code, "user-1").await.unwrap();

        for _ in 0..(GUESSES_BEFORE_PAUSE * 2) {
            assert!(pairings.describe(&started.code).await.unwrap().is_none());
        }

        // Nothing was counted, so the next person is not held up.
        let other = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        assert!(pairings.describe(&other.code).await.unwrap().is_some());
    }

    /// Old typos do not add up to a pause.
    ///
    /// Counting for all time means twenty mistyped codes spread over a season eventually
    /// stop a server nobody is attacking, and the person it stops is whoever is signing a
    /// phone in that afternoon.
    #[tokio::test]
    async fn wrong_codes_stop_counting_once_they_are_old() {
        let pairings = pairings().await;
        for _ in 0..(GUESSES_BEFORE_PAUSE - 1) {
            let _ = pairings.approve("ZZZZZZZZ", "user-1").await;
        }

        // Backdated past the window, as if those had been last week's.
        let mut state: Guessing = pairings.core.get(NAMESPACE, GUESSES).await.unwrap().unwrap();
        assert_eq!(state.wrong, GUESSES_BEFORE_PAUSE - 1);
        state.counting_since = Some(
            (chrono::Utc::now() - chrono::Duration::seconds(COUNTING_WINDOW_SECONDS + 1))
                .to_rfc3339(),
        );
        pairings.core.set_untracked(NAMESPACE, GUESSES, &state).await.unwrap();

        // One more must start a fresh run rather than trip the pause.
        let _ = pairings.approve("ZZZZZZZZ", "user-1").await;
        let state: Guessing = pairings.core.get(NAMESPACE, GUESSES).await.unwrap().unwrap();
        assert_eq!(state.wrong, 1, "the old run should have been forgotten");

        let (_v, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        assert!(pairings.approve(&started.code, "user-1").await.is_ok());
    }

    #[tokio::test]
    async fn an_expired_pairing_is_gone() {
        let pairings = pairings().await;
        let (verifier, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();

        // Backdated in place, since waiting ten minutes is not a test.
        let mut stored: Pairing =
            pairings.core.get(NAMESPACE, &key(&started.code)).await.unwrap().unwrap();
        stored.expires_at = (chrono::Utc::now() - chrono::Duration::seconds(1)).to_rfc3339();
        pairings.core.set_untracked(NAMESPACE, &key(&started.code), &stored).await.unwrap();

        assert!(pairings.approve(&started.code, "user-1").await.is_err());
        assert!(matches!(
            pairings.collect(&started.code, &verifier).await.unwrap(),
            PairingState::Gone
        ));
        assert_eq!(pairings.sweep().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn the_secret_is_never_stored() {
        let pairings = pairings().await;
        let (verifier, hash) = secret();
        let started = pairings.start(&hash, DeviceDescription::default()).await.unwrap();
        let stored: serde_json::Value =
            pairings.core.get(NAMESPACE, &key(&started.code)).await.unwrap().unwrap();
        let text = stored.to_string();
        assert!(!text.contains(&verifier), "the secret is in the database: {text}");
        assert!(text.contains(&hash));
    }

    #[test]
    fn a_code_has_no_characters_that_get_misread() {
        for _ in 0..200 {
            let code = mint_code();
            assert_eq!(code.len(), CODE_LENGTH);
            for c in code.chars() {
                assert!(!"OIL01U".contains(c), "{code} has a character that gets misread");
            }
        }
    }
}
