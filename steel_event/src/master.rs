//! Which machine is running an event right now. `docs/RACE_DAY_SYNC.md` is the design.
//!
//! **A lease, not a flag.** A boolean would be set by a laptop that then drives into a tunnel,
//! leaving the event stuck with no way back short of a database edit. A lease expires: the
//! holder keeps saying it is alive ([`heartbeat`](MasterStore::claim), same instance id), and
//! when it stops the event returns to being cloud-authoritative on its own. Nothing has to
//! notice the crash.
//!
//! **The epoch is a fencing token**, and is the one guarantee this record cannot be built
//! without. A master is partitioned, its lease expires, a second machine claims, and the first
//! reconnects still believing it is in charge. Every claim increments
//! [`epoch`](MasterLease::epoch); every master-originated write carries the epoch it believes
//! it holds; the server refuses anything older.
//!
//! **Release, and transfer.** A holder may release, making steel_online authoritative again; an
//! owner may force one, for a lease held by the wrong machine that is still healthy enough to
//! keep renewing it (expiry already covers a dead machine). A holder may also **transfer**
//! straight to another machine, which is what a race actually does — the finish laptop is being
//! packed up and the results machine takes over — and bouncing through "nobody is in charge"
//! would send every client to the cloud for those seconds.
//!
//! A transfer is **one write on the server**: the epoch moves, the new holder is installed, and
//! the old holder's next fenced request fails. What it must not be is two calls (release, then
//! claim), which is the two-masters window it exists to avoid. A transferred lease starts on a
//! short grace TTL until the new holder heartbeats, so handing the race to a machine that is
//! switched off costs seconds rather than a full lease.
//!
//! **A transfer cannot move data.** Anything the old holder applied and had not pushed is
//! stranded — its next push is fenced and refused, which is the correct outcome, but it means a
//! handoff wants the outgoing machine to sync first. That is a thing to say in the interface,
//! not to solve here.
//!
//! **Stored in its own namespace**, `{event_slug}:master`, deliberately not on the event
//! document: a heartbeat every few seconds would rewrite the event and, because the change
//! tracker snapshots what it replaces, bury the event's real history under thousands of
//! identical entries. `event_changes` does not merge this namespace.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use steel_core::Core;

use crate::audit::Actor;
use crate::session::{MasterSession, SessionEnd, SessionStore};

/// Suffix appended to an event's slug to form its mastership namespace.
pub const MASTER_SUFFIX: &str = "master";

/// The single document key inside that namespace. One event, one lease.
const LEASE_KEY: &str = "lease";

/// How long a freshly transferred lease lasts before the new holder has said anything.
///
/// Short on purpose. A transfer installs a claim on a machine that has not spoken yet,
/// and if that machine is switched off the event would otherwise be stuck for a full
/// TTL. With a grace window, handing the race to the wrong machine costs seconds: it
/// never picks the claim up, the lease lapses, and the cloud is authoritative again.
/// The new holder's first heartbeat replaces this with the ordinary TTL.
pub const HANDOFF_GRACE_SECONDS: u64 = 30;

/// How long a lease outlives its last heartbeat when the claim does not say: a borrow's,
/// which is also what an app from before 0.5.16, sending nothing, is given.
pub const DEFAULT_TTL_SECONDS: u64 = BORROW_TTL_SECONDS;

/// How long a borrow outlives its last heartbeat: what a machine asks for when it takes a race.
///
/// A day, because a borrower with no signal is the case the loan exists for, not a fault: a
/// forest with no uplink from the first start to the last finisher is an ordinary race, and a
/// loan that lapsed after a minute and a half handed the race back to the cloud while the
/// finish went on writing it. A machine that restarts resumes its own claim; one gone for good
/// is taken back by a manager (`DELETE master?force=true`), which is the act a lapse used to
/// stand in for. `docs/RACE_DAY_SYNC.md`, *Failure cases*.
pub const BORROW_TTL_SECONDS: u64 = 24 * 3600;

/// How long a borrower has to be silent before a manager's machine may take the race off it
/// ([`ClaimRequest::take_over`]): the finish laptop's battery went flat, and the race carries
/// on at the second one. Long enough that a laptop changing wifi is not taken over; an owner
/// may force it at any time.
pub const TAKEOVER_AFTER_SECONDS: u64 = 5 * 60;

/// A claim on an event, held by one app instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterLease {
    /// Monotonically increasing across every claim on this event. The fencing token:
    /// see the module docs.
    pub epoch: u64,
    /// Stable id of the app instance, generated once per installation. Two claims from
    /// the same instance are a renewal; from a different one, a takeover.
    pub instance_id: String,
    /// What to call the machine in the interface — "finish-laptop", "Anna's ThinkPad".
    pub instance_name: String,
    /// Base URL other clients on the same network should send changes to, when the
    /// holder is reachable directly. `None` when it did not offer one, in which case
    /// everyone goes through the cloud queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_url: Option<String>,
    /// The period of mastership this lease belongs to — see [`crate::session`].
    ///
    /// One per claim, and the identifier every follower's cursor names. A renewal keeps
    /// it, for the same reason a renewal keeps the epoch: nothing about the run of the
    /// race changed. Empty only for a lease written before sessions existed.
    #[serde(default)]
    pub session_id: String,
    /// Whether changes may reach this master through the cloud at all.
    ///
    /// True — the default — is a race run with the internet in the loop: anyone with a
    /// role queues changes at steel_online and this machine collects them, whether they
    /// are in the next room or in another country.
    ///
    /// False is a race run on the venue's own network and nowhere else. The cloud refuses
    /// to take a change for this event from anybody, so the only way to write is to reach
    /// this machine directly; the cloud copy keeps being updated and becomes a read-only
    /// mirror of the race. It is a deliberate choice by whoever is running the event — not
    /// a consequence of the connection dropping, which is what the outbox is for — and the
    /// reason to make it is that a race being timed on a laptop in a forest should not be
    /// alterable by somebody at home who is not there to see what they are doing.
    ///
    /// `#[serde(default = ...)]` reads leases written before the switch existed as
    /// accepting, which is what they did.
    #[serde(default = "accepts_by_default")]
    pub accepts_cloud_changes: bool,
    /// uid of the person who claimed it. The machine holds the lease; a person is
    /// answerable for it.
    pub claimed_by: String,
    /// How [`Self::claimed_by`] reads, copied from the cloud by [`MasterStore::adopt`] for a
    /// borrower that has never seen that person's profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_by_name: Option<String>,
    pub claimed_at: String,
    /// Last time the holder said it was alive.
    pub heartbeat_at: String,
    pub ttl_seconds: u64,
    /// Set when the lease was given back, with why. A released lease is kept rather
    /// than deleted so the epoch keeps climbing — deleting it would let the counter
    /// restart and make an old fencing token valid again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released_reason: Option<ReleaseReason>,
    /// True between a transfer and the new holder's first heartbeat.
    ///
    /// The claim is already theirs — the epoch moved and the previous holder is fenced
    /// out — but nothing has confirmed the machine is actually there. Worth showing,
    /// because "handed over and picked up" and "handed over into the void" look the
    /// same for the first few seconds and mean very different things.
    #[serde(default)]
    pub awaiting_first_heartbeat: bool,
    /// See [`LeasePhase`]. A renewal keeps it; a claim or a transfer starts at `Lending`.
    #[serde(default)]
    pub phase: LeasePhase,
}

/// Where a loan is: being lent, running, or being given back.
///
/// Only `Borrowed` takes writes. The other two are the moments the race changes hands, when
/// two machines could both believe they are the writer or neither has the data, so every
/// server, the borrower included, refuses direct writes and keeps changes queued.
/// `docs/BORROWING_MASTER.md`, *Changing hands*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeasePhase {
    /// Claimed; the borrower is copying the race down from the cloud.
    Lending,
    /// The borrower is running the race. The default, so a lease stored before phases
    /// existed reads as what it was.
    #[default]
    Borrowed,
    /// Somebody asked for the race back; the borrower is sending up what it holds.
    Returning,
}

/// Why a lease stopped being held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseReason {
    /// The holder gave it back.
    Released,
    /// An owner took it back from a machine that was still renewing it.
    Forced,
}

impl MasterLease {
    /// Whether this lease is still in force at `now`.
    ///
    /// A released lease is never live. An unreleased one is live until `ttl_seconds`
    /// after its last heartbeat.
    pub fn is_live_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        if self.released_at.is_some() {
            return false;
        }
        match chrono::DateTime::parse_from_rfc3339(&self.heartbeat_at) {
            Ok(beat) => now < beat.with_timezone(&chrono::Utc) + chrono::Duration::seconds(self.ttl_seconds as i64),
            // An unparseable heartbeat is treated as expired: refusing everyone's writes
            // because of a corrupt timestamp is the worse of the two failures.
            Err(_) => false,
        }
    }

    /// Whether the holder may write: live, and not in the middle of changing hands.
    pub fn takes_writes(&self) -> bool {
        self.phase == LeasePhase::Borrowed && self.is_live()
    }

    /// Whether this lease is in force now.
    pub fn is_live(&self) -> bool {
        self.is_live_at(chrono::Utc::now())
    }

    /// Seconds since the holder last reported in.
    pub fn heard_seconds_ago(&self) -> i64 {
        chrono::DateTime::parse_from_rfc3339(&self.heartbeat_at)
            .map(|beat| (chrono::Utc::now() - beat.with_timezone(&chrono::Utc)).num_seconds().max(0))
            .unwrap_or(0)
    }

    /// Seconds until this lease goes stale, or 0 once it has.
    pub fn expires_in_seconds(&self) -> i64 {
        let Ok(beat) = chrono::DateTime::parse_from_rfc3339(&self.heartbeat_at) else {
            return 0;
        };
        let deadline = beat.with_timezone(&chrono::Utc) + chrono::Duration::seconds(self.ttl_seconds as i64);
        (deadline - chrono::Utc::now()).num_seconds().max(0)
    }
}

/// The value [`MasterLease::accepts_cloud_changes`] takes when nothing says otherwise.
///
/// **Open** — a browser anywhere queues its change and the borrower collects it. It was closed
/// from 0.3.14 to 0.5.8, while nothing told a submitter their change was only waiting
/// (`docs/HISTORY.md`, *Race-day sync*); the receipts and *My changes* are that telling.
/// Closing it is one call (`POST {EVENTS_PATH}/{id}/master/cloud_changes`), offered on the
/// borrower's own screen.
fn accepts_by_default() -> bool {
    true
}

/// What an app sends to take or renew a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimRequest {
    pub instance_id: String,
    #[serde(default)]
    pub instance_name: Option<String>,
    /// Where LAN clients should reach this instance, if anywhere.
    #[serde(default)]
    pub lan_url: Option<String>,
    /// Override the default lease length. Clamped server-side.
    #[serde(default)]
    pub ttl_seconds: Option<u64>,
    /// Whether to take changes through the cloud — see
    /// [`MasterLease::accepts_cloud_changes`].
    ///
    /// `None` on a renewal **keeps whatever is set**, which is what lets the switch be
    /// thrown from a manager's browser rather than only from the machine's own
    /// configuration: the master heartbeats every few seconds, and a heartbeat that
    /// re-asserted its own idea of the setting would undo the decision within one tick.
    /// `None` on a fresh claim means the default.
    #[serde(default)]
    pub accepts_cloud_changes: Option<bool>,
    /// Take the race off another machine that has gone quiet — silent for
    /// [`TAKEOVER_AFTER_SECONDS`] — the way a lapse used to, but as somebody's act. Its
    /// unsent work is the handover offer's once it comes back.
    #[serde(default)]
    pub take_over: bool,
}

/// Reading and writing one event's lease.
pub struct MasterStore {
    core: Core,
    /// Opened and closed alongside the lease, because a period of mastership starts and
    /// ends at exactly the moments a claim does. Keeping them in one place is what
    /// guarantees no claim exists without a session to number its changes into.
    sessions: SessionStore,
}

/// The namespace holding one event's lease.
pub fn master_namespace(event_slug: &str) -> String {
    format!("{event_slug}:{MASTER_SUFFIX}")
}

impl MasterStore {
    pub fn new(core: Core) -> Self {
        Self { sessions: SessionStore::new(core.clone()), core }
    }

    /// The sessions of mastership on this event.
    pub fn sessions(&self) -> &SessionStore {
        &self.sessions
    }

    /// The session changes are currently being numbered into, if the event is mastered.
    pub async fn live_session(&self, event_slug: &str) -> Result<Option<MasterSession>> {
        let Some(lease) = self.live(event_slug).await? else {
            return Ok(None);
        };
        if lease.session_id.is_empty() {
            return Ok(None);
        }
        self.sessions.get(event_slug, &lease.session_id).await
    }

    /// The stored lease, live or not. `None` when this event has never had one.
    pub async fn get(&self, event_slug: &str) -> Result<Option<MasterLease>> {
        self.core.get(&master_namespace(event_slug), LEASE_KEY).await
    }

    /// The lease only if it is currently in force.
    ///
    /// This is what every caller asking "is this event mastered right now" wants: an
    /// expired lease is history, not an answer.
    pub async fn live(&self, event_slug: &str) -> Result<Option<MasterLease>> {
        Ok(self.get(event_slug).await?.filter(MasterLease::is_live))
    }

    /// Takes the claim, or renews it if this instance already holds it.
    ///
    /// Returns the resulting lease. Fails when another instance holds a live claim —
    /// mastership is taken from the cloud or not at all, never from another machine.
    pub async fn claim(
        &self,
        event_slug: &str,
        request: &ClaimRequest,
        uid: &str,
        actor: &Actor,
    ) -> Result<MasterLease> {
        if request.instance_id.trim().is_empty() {
            bail!("an instance id is required to claim an event");
        }
        let now = chrono::Utc::now();
        let existing = self.get(event_slug).await?;

        let taken_over = match &existing {
            Some(current) if current.is_live_at(now) && current.instance_id != request.instance_id => {
                let name = if current.instance_name.trim().is_empty() {
                    current.instance_id.as_str()
                } else {
                    current.instance_name.as_str()
                };
                if !request.take_over {
                    bail!("{name} is already running this event");
                }
                let quiet = current.heard_seconds_ago();
                if quiet < TAKEOVER_AFTER_SECONDS as i64 {
                    bail!(
                        "{name} reported in {quiet} seconds ago, so it is still running this event; \
                         it can be taken over once it has been quiet for {} minutes",
                        TAKEOVER_AFTER_SECONDS / 60
                    );
                }
                Some(current)
            }
            _ => None,
        };

        // A renewal keeps the epoch: the holder has not changed, so no fencing token
        // needs to be invalidated. A fresh claim increments it, which is what makes
        // every write from the previous holder refusable from this moment on.
        let renewing = existing
            .as_ref()
            .is_some_and(|c| c.is_live_at(now) && c.instance_id == request.instance_id);

        let epoch = match (&existing, renewing) {
            (Some(current), true) => current.epoch,
            (Some(current), false) => current.epoch + 1,
            (None, _) => 1,
        };

        let ttl = request
            .ttl_seconds
            .unwrap_or(DEFAULT_TTL_SECONDS)
            // Clamped rather than trusted: a one-second lease would flap, and one longer than
            // a borrow has no use but holding a race nobody can reach.
            .clamp(15, BORROW_TTL_SECONDS);

        let instance_name = request
            .instance_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| request.instance_id.clone());

        // A renewal carries on writing into the session it opened; a fresh claim is a
        // new run of the race, so it gets one of its own — and opening it closes
        // whatever the previous holder left behind.
        let session_id = match (&existing, renewing) {
            (Some(current), true) if !current.session_id.is_empty() => current.session_id.clone(),
            _ => {
                self.sessions
                    .open(event_slug, epoch, &request.instance_id, &instance_name, uid, actor)
                    .await?
                    .id
            }
        };

        let lease = MasterLease {
            epoch,
            instance_id: request.instance_id.clone(),
            instance_name,
            lan_url: request.lan_url.clone().filter(|u| !u.trim().is_empty()),
            // Said explicitly, or kept from what the lease already says, or the default.
            // A renewal that forgets to mention it must not throw the switch back.
            accepts_cloud_changes: request.accepts_cloud_changes.unwrap_or(match (&existing, renewing) {
                (Some(current), true) => current.accepts_cloud_changes,
                // Somebody decided this for the race, not for the machine that went quiet.
                _ if taken_over.is_some() => taken_over.is_some_and(|c| c.accepts_cloud_changes),
                _ => accepts_by_default(),
            }),
            session_id,
            claimed_by: match (&existing, renewing) {
                // A renewal keeps the person who originally claimed it.
                (Some(current), true) => current.claimed_by.clone(),
                _ => uid.to_owned(),
            },
            claimed_by_name: match (&existing, renewing) {
                (Some(current), true) => current.claimed_by_name.clone(),
                _ => None,
            },
            claimed_at: match (&existing, renewing) {
                (Some(current), true) => current.claimed_at.clone(),
                _ => now.to_rfc3339(),
            },
            heartbeat_at: now.to_rfc3339(),
            ttl_seconds: ttl,
            released_at: None,
            released_reason: None,
            // A heartbeat from the machine a transfer named is the confirmation that it
            // picked the race up.
            awaiting_first_heartbeat: false,
            phase: match (&existing, renewing) {
                (Some(current), true) => current.phase,
                _ => LeasePhase::Lending,
            },
        };

        untracked_announced(
                &self.core,
                &master_namespace(event_slug),
                LEASE_KEY,
                &lease,
                actor.context_with(
                    if renewing { "master_heartbeat" } else { "master_claim" },
                    json!({ "instance": lease.instance_id, "epoch": lease.epoch }),
                ),
            )
            .await?;
        Ok(lease)
    }

    /// Says whether changes may reach this race through the cloud.
    ///
    /// Written on the lease rather than held by the machine, because everybody has to
    /// agree about it and the lease is the one record every party already reads: the
    /// cloud consults it to decide whether to take a change at all, the master's own
    /// heartbeat preserves it, and every client is told from the poll it already makes.
    /// It is also why the switch can be thrown from anywhere a manager happens to be —
    /// including from a browser on the far side of the country, which is where somebody
    /// realises the race should be closed off.
    ///
    /// Only meaningful while a claim is live: with no master the cloud *is* the record
    /// and refusing changes for it would mean refusing everything.
    pub async fn set_accepts_cloud_changes(
        &self,
        event_slug: &str,
        accepts: bool,
        actor: &Actor,
    ) -> Result<MasterLease> {
        let Some(mut lease) = self.get(event_slug).await? else {
            bail!("no machine is running this event, so there is nothing to close off");
        };
        if !lease.is_live() {
            bail!("this event's claim has lapsed, so the cloud is already in charge");
        }
        lease.accepts_cloud_changes = accepts;
        untracked_announced(
                &self.core,
                &master_namespace(event_slug),
                LEASE_KEY,
                &lease,
                actor.context_with(
                    "master_cloud_changes",
                    json!({ "instance": lease.instance_id, "accepts": accepts }),
                ),
            )
            .await?;
        Ok(lease)
    }

    /// Gives the claim back, so the cloud is authoritative again.
    ///
    /// `instance_id` must match the holder unless `force`, which is an owner taking it
    /// back from a machine that is still renewing. Releasing an already-released or
    /// expired lease is a no-op rather than an error: the caller wanted the cloud to be
    /// in charge, and it is.
    pub async fn release(
        &self,
        event_slug: &str,
        instance_id: Option<&str>,
        force: bool,
        actor: &Actor,
    ) -> Result<Option<MasterLease>> {
        let Some(mut lease) = self.get(event_slug).await? else {
            return Ok(None);
        };
        if !lease.is_live() {
            return Ok(Some(lease));
        }
        if !force && instance_id != Some(lease.instance_id.as_str()) {
            bail!("only the machine holding this event can give it back");
        }

        lease.released_at = Some(chrono::Utc::now().to_rfc3339());
        lease.released_reason =
            Some(if force { ReleaseReason::Forced } else { ReleaseReason::Released });

        // The session ends with the claim. Closed before the lease is written, so a
        // crash between the two leaves a closed session under a live lease — which the
        // next claim replaces — rather than an open session nobody will ever close.
        if !lease.session_id.is_empty() {
            let because = if force { SessionEnd::Forced } else { SessionEnd::Released };
            self.sessions.close(event_slug, &lease.session_id, because, actor).await?;
        }

        untracked_announced(
                &self.core,
                &master_namespace(event_slug),
                LEASE_KEY,
                &lease,
                actor.context_with(
                    "master_release",
                    json!({ "instance": lease.instance_id, "epoch": lease.epoch, "forced": force }),
                ),
            )
            .await?;
        Ok(Some(lease))
    }

    /// Hands the claim straight to another machine, in one step.
    ///
    /// The epoch moves, so the previous holder is fenced out the moment this returns —
    /// there is no interval in which both machines would pass a fencing check. See the
    /// module docs for why this is safe where a release-then-claim pair would not be.
    ///
    /// `from_instance_id` must name the current holder unless `force`, mirroring
    /// [`release`](Self::release): the machine giving the race away, or an owner taking
    /// it away.
    pub async fn transfer(
        &self,
        event_slug: &str,
        from_instance_id: Option<&str>,
        to: &ClaimRequest,
        uid: &str,
        force: bool,
        actor: &Actor,
    ) -> Result<MasterLease> {
        if to.instance_id.trim().is_empty() {
            bail!("a transfer needs the instance id of the machine taking over");
        }
        let Some(current) = self.get(event_slug).await? else {
            bail!("this event has no master to hand on");
        };
        if !current.is_live() {
            bail!("this event's claim has already lapsed, so there is nothing to hand on");
        }
        if !force && from_instance_id != Some(current.instance_id.as_str()) {
            bail!("only the machine holding this event can hand it on");
        }
        if current.instance_id == to.instance_id {
            bail!("that machine is already running this event");
        }

        let now = chrono::Utc::now();
        let epoch = current.epoch + 1;
        let instance_name = to
            .instance_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| to.instance_id.clone());

        // A handoff is a new run of the race for everyone downstream: the machine
        // numbering changes has changed, so a follower's cursor into the old log means
        // nothing and it has to take a snapshot from the new master.
        // Closed before the new one opens, and in that order: opening a session closes
        // whatever was left open as *lapsed*, which is not how this one ended.
        if !current.session_id.is_empty() {
            self.sessions
                .close(event_slug, &current.session_id, SessionEnd::Transferred, actor)
                .await?;
        }
        let session = self
            .sessions
            .open(event_slug, epoch, &to.instance_id, &instance_name, uid, actor)
            .await?;

        let lease = MasterLease {
            epoch,
            instance_id: to.instance_id.clone(),
            instance_name,
            lan_url: to.lan_url.clone().filter(|u| !u.trim().is_empty()),
            // Carried across the handoff unless the incoming machine says otherwise: the
            // decision was about how this race is being run, and the race is the same one
            // a moment after it changes hands.
            accepts_cloud_changes: to
                .accepts_cloud_changes
                .unwrap_or(current.accepts_cloud_changes),
            session_id: session.id.clone(),
            claimed_by: uid.to_owned(),
            claimed_by_name: None,
            claimed_at: now.to_rfc3339(),
            heartbeat_at: now.to_rfc3339(),
            // The new holder has not spoken yet; a short window keeps a handoff to a
            // machine that is not there from stranding the event.
            ttl_seconds: HANDOFF_GRACE_SECONDS,
            released_at: None,
            released_reason: None,
            awaiting_first_heartbeat: true,
            // The incoming machine copies the race down first, as on any borrow.
            phase: LeasePhase::Lending,
        };

        untracked_announced(
                &self.core,
                &master_namespace(event_slug),
                LEASE_KEY,
                &lease,
                actor.context_with(
                    "master_transfer",
                    json!({
                        "from": current.instance_id,
                        "to": lease.instance_id,
                        "epoch": lease.epoch,
                        "forced": force,
                    }),
                ),
            )
            .await?;
        Ok(lease)
    }

    /// Installs a claim that was registered somewhere else, verbatim.
    ///
    /// The machine running an event claims it *in the cloud*, because that is where the
    /// one record of who is in charge has to live. But its own server is the one that
    /// answers LAN clients, applies their changes on the spot, and numbers them into the
    /// log — and every one of those asks the local store "am I the master?". Without
    /// this, the machine actually running the race would answer no to itself: it would
    /// hold changes in its queue instead of applying them, and log nothing for its
    /// followers to copy.
    ///
    /// The session comes across under the same id, so the two halves of one period of
    /// mastership are the same period. The epoch is the cloud's, so the fencing token a
    /// local write carries is the one the cloud will check it against.
    pub async fn adopt(
        &self,
        event_slug: &str,
        remote: &crate::api::MasterInfo,
        actor: &Actor,
    ) -> Result<MasterLease> {
        let now = chrono::Utc::now();
        let lease = MasterLease {
            epoch: remote.epoch,
            instance_id: remote.instance_id.clone(),
            instance_name: remote.instance_name.clone(),
            lan_url: remote.lan_url.clone(),
            // The cloud's copy is the record of this, as of the claim it just granted.
            accepts_cloud_changes: remote.accepts_cloud_changes,
            session_id: remote.session_id.clone(),
            claimed_by: remote.claimed_by.clone(),
            claimed_by_name: remote.claimed_by_name.clone(),
            claimed_at: remote.claimed_at.clone(),
            // Dated now, not from the cloud's clock: the two machines' clocks are not the
            // same, and a lease that looks expired locally would make the master refuse
            // its own writes.
            heartbeat_at: now.to_rfc3339(),
            // What the cloud has left, so this copy lapses when the record does: a borrower
            // with no signal goes on running the race for as long as the loan lasts.
            ttl_seconds: (remote.expires_in_seconds.max(1) as u64).clamp(15, BORROW_TTL_SECONDS),
            released_at: None,
            released_reason: None,
            awaiting_first_heartbeat: remote.awaiting_first_heartbeat,
            phase: remote.phase,
        };

        if !lease.session_id.is_empty() {
            self.sessions
                .adopt(
                    event_slug,
                    &MasterSession {
                        id: lease.session_id.clone(),
                        epoch: lease.epoch,
                        instance_id: lease.instance_id.clone(),
                        instance_name: lease.instance_name.clone(),
                        opened_by: lease.claimed_by.clone(),
                        opened_at: lease.claimed_at.clone(),
                        closed_at: None,
                        ended_because: None,
                        last_seq: 0,
                    },
                    actor,
                )
                .await?;
        }

        untracked_announced(
                &self.core,
                &master_namespace(event_slug),
                LEASE_KEY,
                &lease,
                actor.context_with(
                    "master_adopt",
                    json!({ "instance": lease.instance_id, "epoch": lease.epoch }),
                ),
            )
            .await?;
        Ok(lease)
    }

    /// The borrower has its copy: the race is running on it from now on.
    ///
    /// Fenced like any master write. Only from `Lending`: a return asked for while the copy
    /// was still being made stands, and the borrower gives the race back rather than
    /// starting it.
    pub async fn mark_borrowed(
        &self,
        event_slug: &str,
        instance_id: &str,
        epoch: u64,
        actor: &Actor,
    ) -> Result<MasterLease> {
        let mut lease = self.authorize_master_write(event_slug, instance_id, epoch).await?;
        if lease.phase != LeasePhase::Lending {
            return Ok(lease);
        }
        lease.phase = LeasePhase::Borrowed;
        self.write_phase(event_slug, &lease, actor).await?;
        Ok(lease)
    }

    /// Asks for the race back. The borrower sends up what it holds and then releases.
    ///
    /// Idempotent, and a no-op with no live lease: whoever asked wanted the cloud in
    /// charge, and it is.
    pub async fn request_return(&self, event_slug: &str, actor: &Actor) -> Result<Option<MasterLease>> {
        let Some(mut lease) = self.live(event_slug).await? else {
            return Ok(None);
        };
        if lease.phase != LeasePhase::Returning {
            lease.phase = LeasePhase::Returning;
            self.write_phase(event_slug, &lease, actor).await?;
        }
        Ok(Some(lease))
    }

    async fn write_phase(&self, event_slug: &str, lease: &MasterLease, actor: &Actor) -> Result<()> {
        untracked_announced(
                &self.core,
                &master_namespace(event_slug),
                LEASE_KEY,
                lease,
                actor.context_with(
                    "master_phase",
                    json!({ "instance": lease.instance_id, "epoch": lease.epoch, "phase": lease.phase }),
                ),
            )
            .await
    }

    /// Drops a locally-held claim without touching anybody else's record of it.
    ///
    /// What a machine does when it learns it is no longer running the event. Not a
    /// [`release`](Self::release) — there is nothing to give back, the claim has already
    /// gone elsewhere — but the local store must stop saying this machine is in charge,
    /// or it would carry on applying LAN clients' changes into a copy nobody reads.
    pub async fn abandon(&self, event_slug: &str, actor: &Actor) -> Result<()> {
        let Some(mut lease) = self.get(event_slug).await? else {
            return Ok(());
        };
        if lease.released_at.is_some() {
            return Ok(());
        }
        lease.released_at = Some(chrono::Utc::now().to_rfc3339());
        lease.released_reason = Some(ReleaseReason::Forced);
        if !lease.session_id.is_empty() {
            self.sessions
                .close(event_slug, &lease.session_id, SessionEnd::Lapsed, actor)
                .await?;
        }
        untracked_announced(
                &self.core,
                &master_namespace(event_slug),
                LEASE_KEY,
                &lease,
                actor.context_with("master_abandon", json!({ "epoch": lease.epoch })),
            )
            .await
    }

    /// Checks a master-originated write against the live lease.
    ///
    /// The fencing check. Succeeds only when this event is mastered *now*, by this
    /// instance, at this epoch — so a returning ex-master, a stale retry, or a machine
    /// whose lease quietly expired underneath it is all refused rather than applied.
    pub async fn authorize_master_write(
        &self,
        event_slug: &str,
        instance_id: &str,
        epoch: u64,
    ) -> Result<MasterLease> {
        let Some(lease) = self.live(event_slug).await? else {
            bail!("this event has no master, so there is nothing to write on its behalf");
        };
        if lease.instance_id != instance_id {
            bail!("this event is being run by another machine");
        }
        if lease.epoch != epoch {
            bail!(
                "this claim is out of date: the event is on epoch {}, not {epoch}",
                lease.epoch
            );
        }
        Ok(lease)
    }
}

/// **Untracked, announced** (`docs/ARCHIVING.md`, *Part 1*): the lease is the sync's
/// bookkeeping, not race data — its change history, a tenth of a race day's memory, was read by
/// nothing. Announced, because a lease moving wakes a borrower's held collection
/// (`live::queue_waiter`). `_why` is what the tracked write recorded; kept at the call sites
/// because it says what each write is.
async fn untracked_announced<T: serde::Serialize>(
    core: &Core,
    namespace: &str,
    key: &str,
    value: &T,
    _why: serde_json::Value,
) -> Result<()> {
    core.set_untracked(namespace, key, value).await?;
    core.announce(namespace);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use steel_core::Core;

    fn store() -> (MasterStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (MasterStore::new(core), dir)
    }

    fn claim_of(instance: &str) -> ClaimRequest {
        ClaimRequest {
            instance_id: instance.to_owned(),
            instance_name: Some(format!("{instance} laptop")),
            lan_url: Some("http://192.168.1.44:1421".to_owned()),
            ttl_seconds: None,
            accepts_cloud_changes: None,
            take_over: false,
        }
    }

    fn actor() -> Actor {
        Actor::user("uid-anna")
    }

    #[tokio::test]
    async fn a_loan_starts_lending_and_a_heartbeat_does_not_restart_it() {
        let (store, _dir) = store();
        let lease = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        assert_eq!(lease.phase, LeasePhase::Lending);
        assert!(!lease.takes_writes(), "nobody writes before the copy is down");

        let lease = store.mark_borrowed("cup-1", "laptop-a", 1, &actor()).await.unwrap();
        assert_eq!(lease.phase, LeasePhase::Borrowed);
        assert!(lease.takes_writes());

        let lease = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        assert_eq!(lease.phase, LeasePhase::Borrowed, "a renewal keeps the phase");
    }

    #[tokio::test]
    async fn only_the_holder_at_its_epoch_may_say_the_copy_is_down() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        assert!(store.mark_borrowed("cup-1", "laptop-b", 1, &actor()).await.is_err());
        assert!(store.mark_borrowed("cup-1", "laptop-a", 2, &actor()).await.is_err());
        assert_eq!(store.get("cup-1").await.unwrap().unwrap().phase, LeasePhase::Lending);
    }

    #[tokio::test]
    async fn a_return_stands_against_a_late_copy_and_a_heartbeat() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        let lease = store.request_return("cup-1", &actor()).await.unwrap().unwrap();
        assert_eq!(lease.phase, LeasePhase::Returning);

        // The copy finishing afterwards does not start the race.
        let lease = store.mark_borrowed("cup-1", "laptop-a", 1, &actor()).await.unwrap();
        assert_eq!(lease.phase, LeasePhase::Returning);
        // Nor does the next heartbeat.
        let lease = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        assert_eq!(lease.phase, LeasePhase::Returning);
        // Asking twice is asking once.
        assert_eq!(
            store.request_return("cup-1", &actor()).await.unwrap().unwrap().phase,
            LeasePhase::Returning
        );
    }

    #[tokio::test]
    async fn asking_for_a_race_nobody_borrowed_is_a_no_op() {
        let (store, _dir) = store();
        assert!(store.request_return("cup-1", &actor()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_hand_on_starts_the_new_borrower_lending() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        store.mark_borrowed("cup-1", "laptop-a", 1, &actor()).await.unwrap();
        let lease = store
            .transfer("cup-1", Some("laptop-a"), &claim_of("laptop-b"), "uid-anna", false, &actor())
            .await
            .unwrap();
        assert_eq!(lease.phase, LeasePhase::Lending, "laptop-b copies the race down first");
    }

    #[test]
    fn a_lease_stored_before_phases_reads_as_borrowed() {
        let lease: MasterLease = serde_json::from_value(serde_json::json!({
            "epoch": 3, "instance_id": "laptop-a", "instance_name": "a", "session_id": "s",
            "claimed_by": "uid-anna", "claimed_at": "2026-08-15T09:00:00Z",
            "heartbeat_at": "2026-08-15T09:00:00Z", "ttl_seconds": 90,
        }))
        .unwrap();
        assert_eq!(lease.phase, LeasePhase::Borrowed);
    }

    #[tokio::test]
    async fn claiming_an_unmastered_event_starts_at_epoch_one() {
        let (store, _dir) = store();
        let lease = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        assert_eq!(lease.epoch, 1);
        assert!(lease.is_live());
        assert_eq!(store.live("cup-1").await.unwrap().unwrap().instance_id, "laptop-a");
    }

    #[tokio::test]
    async fn renewing_keeps_the_epoch_and_the_person_who_claimed() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        let renewed = store
            .claim("cup-1", &claim_of("laptop-a"), "uid-someone-else", &Actor::user("uid-someone-else"))
            .await
            .unwrap();
        // The epoch is a fencing token, not a heartbeat counter: bumping it on every
        // beat would invalidate the holder's own in-flight writes.
        assert_eq!(renewed.epoch, 1);
        assert_eq!(renewed.claimed_by, "uid-anna");
    }

    #[tokio::test]
    async fn a_second_machine_cannot_take_a_live_claim() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        let err = store
            .claim("cup-1", &claim_of("laptop-b"), "uid-bela", &actor())
            .await
            .expect_err("a live claim is not transferable");
        assert!(err.to_string().contains("already running"), "got {err}");
    }

    #[tokio::test]
    async fn a_quiet_borrower_is_taken_over_only_when_somebody_asks_and_only_once_it_is_quiet() {
        let (store, _dir) = store();
        let borrow = claim_of("laptop-a");
        store.claim("cup-1", &borrow, "uid-anna", &actor()).await.unwrap();
        store.set_accepts_cloud_changes("cup-1", false, &actor()).await.unwrap();
        let taking = ClaimRequest { take_over: true, ..claim_of("laptop-b") };

        // Changing wifi is not going quiet.
        let err = store.claim("cup-1", &taking, "uid-bela", &actor()).await.expect_err("it just reported in");
        assert!(err.to_string().contains("quiet for 5 minutes"), "got {err}");

        // A flat battery, six minutes ago. Still on loan — nothing lapses on its own …
        let mut lease = store.get("cup-1").await.unwrap().unwrap();
        lease.heartbeat_at = (chrono::Utc::now() - chrono::Duration::minutes(6)).to_rfc3339();
        store.core.set(&master_namespace("cup-1"), LEASE_KEY, &lease, json!({})).await.unwrap();
        assert!(store.live("cup-1").await.unwrap().is_some());
        let err = store
            .claim("cup-1", &claim_of("laptop-b"), "uid-bela", &actor())
            .await
            .expect_err("a plain claim does not take a race off anybody");
        assert!(err.to_string().contains("already running"), "got {err}");

        // … but somebody may take it, fencing the quiet one out and starting from the copy.
        let taken = store.claim("cup-1", &taking, "uid-bela", &actor()).await.unwrap();
        assert_eq!((taken.epoch, taken.instance_id.as_str()), (2, "laptop-b"));
        assert_eq!(taken.phase, LeasePhase::Lending);
        assert!(!taken.accepts_cloud_changes, "closing the race was a decision about the race");
    }

    #[tokio::test]
    async fn an_expired_claim_is_taken_over_and_the_epoch_climbs() {
        let (store, _dir) = store();
        let mut lease = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();

        // Backdate the heartbeat past the TTL, which is what a dead machine looks like.
        lease.heartbeat_at = (chrono::Utc::now() - chrono::Duration::hours(25)).to_rfc3339();
        store
            .core
            .set(&master_namespace("cup-1"), LEASE_KEY, &lease, json!({}))
            .await
            .unwrap();
        assert!(store.live("cup-1").await.unwrap().is_none(), "a stale lease is not live");

        let taken = store.claim("cup-1", &claim_of("laptop-b"), "uid-bela", &actor()).await.unwrap();
        assert_eq!(taken.epoch, 2, "a new holder must invalidate the old fencing token");
        assert_eq!(taken.instance_id, "laptop-b");
    }

    #[tokio::test]
    async fn releasing_returns_the_event_to_the_cloud_but_keeps_the_epoch() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();

        store.release("cup-1", Some("laptop-a"), false, &actor()).await.unwrap();
        assert!(store.live("cup-1").await.unwrap().is_none());

        // The counter carries on rather than restarting, or an old epoch-1 write would
        // become valid again against a fresh epoch-1 lease.
        let next = store.claim("cup-1", &claim_of("laptop-b"), "uid-bela", &actor()).await.unwrap();
        assert_eq!(next.epoch, 2);
    }

    #[tokio::test]
    async fn only_the_holder_gives_it_back_unless_forced() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();

        let err = store
            .release("cup-1", Some("laptop-b"), false, &actor())
            .await
            .expect_err("another machine cannot release someone else's claim");
        assert!(err.to_string().contains("holding this event"), "got {err}");

        let forced = store.release("cup-1", None, true, &actor()).await.unwrap().unwrap();
        assert_eq!(forced.released_reason, Some(ReleaseReason::Forced));
        assert!(store.live("cup-1").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_stale_epoch_cannot_write_even_from_the_right_machine() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        store.release("cup-1", Some("laptop-a"), false, &actor()).await.unwrap();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();

        // Same machine, but carrying the token it held before it lost and retook the
        // event — exactly the write that must not land.
        let err = store
            .authorize_master_write("cup-1", "laptop-a", 1)
            .await
            .expect_err("an old epoch is refused");
        assert!(err.to_string().contains("out of date"), "got {err}");

        assert!(store.authorize_master_write("cup-1", "laptop-a", 2).await.is_ok());
    }

    #[tokio::test]
    async fn a_transfer_fences_the_old_holder_out_at_once() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        assert!(store.authorize_master_write("cup-1", "laptop-a", 1).await.is_ok());

        let handed = store
            .transfer("cup-1", Some("laptop-a"), &claim_of("laptop-b"), "uid-anna", false, &actor())
            .await
            .unwrap();
        assert_eq!(handed.epoch, 2);
        assert_eq!(handed.instance_id, "laptop-b");
        assert!(handed.awaiting_first_heartbeat);

        // The whole point: no window in which both machines pass a fencing check.
        assert!(store.authorize_master_write("cup-1", "laptop-a", 1).await.is_err());
        assert!(store.authorize_master_write("cup-1", "laptop-b", 2).await.is_ok());
    }

    #[tokio::test]
    async fn a_transferred_claim_starts_on_a_short_fuse_until_it_is_picked_up() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        let handed = store
            .transfer("cup-1", Some("laptop-a"), &claim_of("laptop-b"), "uid-anna", false, &actor())
            .await
            .unwrap();
        // Handing the race to a machine that is switched off must cost seconds, not a
        // full lease.
        assert_eq!(handed.ttl_seconds, HANDOFF_GRACE_SECONDS);

        let picked_up = store.claim("cup-1", &claim_of("laptop-b"), "uid-bela", &actor()).await.unwrap();
        assert_eq!(picked_up.epoch, 2, "picking it up is a renewal, not a new claim");
        assert!(!picked_up.awaiting_first_heartbeat);
        assert_eq!(picked_up.ttl_seconds, DEFAULT_TTL_SECONDS);
    }

    #[tokio::test]
    async fn only_the_holder_hands_it_on_unless_forced() {
        let (store, _dir) = store();
        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();

        let err = store
            .transfer("cup-1", Some("laptop-c"), &claim_of("laptop-b"), "uid-anna", false, &actor())
            .await
            .expect_err("a machine that does not hold it cannot give it away");
        assert!(err.to_string().contains("holding this event"), "got {err}");

        assert!(store
            .transfer("cup-1", None, &claim_of("laptop-b"), "uid-anna", true, &actor())
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn there_is_nothing_to_hand_on_when_nobody_holds_it() {
        let (store, _dir) = store();
        let err = store
            .transfer("cup-1", None, &claim_of("laptop-b"), "uid-anna", true, &actor())
            .await
            .expect_err("no lease to move");
        assert!(err.to_string().contains("no master"), "got {err}");

        store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        store.release("cup-1", Some("laptop-a"), false, &actor()).await.unwrap();
        let err = store
            .transfer("cup-1", None, &claim_of("laptop-b"), "uid-anna", true, &actor())
            .await
            .expect_err("a lapsed claim is not transferable");
        assert!(err.to_string().contains("lapsed"), "got {err}");
    }

    #[tokio::test]
    async fn a_claim_opens_a_session_and_a_renewal_stays_in_it() {
        let (store, _dir) = store();
        let claimed = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        assert!(!claimed.session_id.is_empty());

        let renewed = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        // A heartbeat is not a new run of the race: a follower's cursor must survive it,
        // or every client would resnapshot several times a minute.
        assert_eq!(renewed.session_id, claimed.session_id);
        assert!(store.live_session("cup-1").await.unwrap().unwrap().is_open());
    }

    #[tokio::test]
    async fn giving_the_event_back_closes_the_session() {
        let (store, _dir) = store();
        let lease = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        store.release("cup-1", Some("laptop-a"), false, &actor()).await.unwrap();

        let session = store.sessions().get("cup-1", &lease.session_id).await.unwrap().unwrap();
        assert!(!session.is_open());
        assert_eq!(session.ended_because, Some(crate::session::SessionEnd::Released));
        assert!(store.live_session("cup-1").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_handoff_ends_one_session_and_starts_another() {
        let (store, _dir) = store();
        let first = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        let handed = store
            .transfer("cup-1", Some("laptop-a"), &claim_of("laptop-b"), "uid-anna", false, &actor())
            .await
            .unwrap();

        // A new machine numbering the changes means every follower's cursor into the old
        // log is meaningless, which is exactly what a different session id tells them.
        assert_ne!(handed.session_id, first.session_id);
        let old = store.sessions().get("cup-1", &first.session_id).await.unwrap().unwrap();
        assert_eq!(old.ended_because, Some(crate::session::SessionEnd::Transferred));
        assert!(store.sessions().get("cup-1", &handed.session_id).await.unwrap().unwrap().is_open());
    }

    #[tokio::test]
    async fn taking_over_a_dead_machines_claim_closes_the_session_it_abandoned() {
        let (store, _dir) = store();
        let mut lease = store.claim("cup-1", &claim_of("laptop-a"), "uid-anna", &actor()).await.unwrap();
        lease.heartbeat_at = (chrono::Utc::now() - chrono::Duration::hours(25)).to_rfc3339();
        store
            .core
            .set(&master_namespace("cup-1"), LEASE_KEY, &lease, json!({}))
            .await
            .unwrap();

        let taken = store.claim("cup-1", &claim_of("laptop-b"), "uid-bela", &actor()).await.unwrap();
        assert_ne!(taken.session_id, lease.session_id);
        let abandoned = store.sessions().get("cup-1", &lease.session_id).await.unwrap().unwrap();
        // Nobody closed it, because the machine that would have is gone.
        assert_eq!(abandoned.ended_because, Some(crate::session::SessionEnd::Lapsed));
    }

    #[tokio::test]
    async fn writing_on_behalf_of_an_unmastered_event_is_refused() {
        let (store, _dir) = store();
        let err = store
            .authorize_master_write("cup-1", "laptop-a", 1)
            .await
            .expect_err("nothing to fence against");
        assert!(err.to_string().contains("no master"), "got {err}");
    }
}
