//! The loop a machine runs while it is the master of an event — the app half of
//! [`crate::master`]. `docs/RACE_DAY_SYNC.md` is the design.
//!
//! **Here rather than in steel_app**, because steel_app is a Tauri binary needing a windowing
//! system, a webview and a built frontend to start at all, and nothing about running an event
//! needs a window. So a handoff, a partitioned master being fenced out and a queue draining are
//! all testable with no display: the tests at the bottom of this file run an agent with its own
//! database against a real cloud router, which is every part of the mechanism except the socket.
//!
//! **The cloud is reached through [`CloudApi`]** — what the agent needs from steel_online and
//! nothing more. [`HttpCloud`] in production; in tests a real client against localhost, or a
//! fake returning failures, which is the half a live cloud will not produce on demand.
//!
//! One tick:
//!
//! 1. **Heartbeat.** Renew the claim. An epoch that is not ours means we are no longer the
//!    master, and the tick stops there rather than writing anything.
//! 2. **Collect** the intents nobody has applied yet.
//! 3. **Apply** each through the ordinary local write path, so the format's own `validate` runs
//!    and the audit trail records it against whoever submitted it.
//! 4. **Push** the resulting documents and outcomes up in one call, so a client watching its
//!    receipt sees `applied` only once the change is everywhere it needs to be.
//!
//! Every step is fenced by the epoch: a tick that started while we held the event and finished
//! after we lost it writes nothing.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::api::MasterState;
use crate::audit::Actor;
use crate::change_queue::{ChangeIntent, IntentOutcome, IntentStatus};
use crate::event::Event;
use crate::master::{ClaimRequest, LeasePhase};
use crate::services::Services;

/// The id the cloud is recorded under on the master's follower roll.
///
/// A constant rather than the cloud's URL: a deployment that moves is still the same one
/// follower, and a cursor that reset because someone changed a hostname would re-push a
/// race's worth of documents.
pub const CLOUD_FOLLOWER_ID: &str = "steel_online";

/// One document the master is mirroring into the cloud copy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncedDoc {
    pub plugin_id: String,
    pub collection: String,
    pub doc_id: String,
    /// `None` when the document was deleted locally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<serde_json::Value>,
    /// Where its last change came from, when the push knows (an incremental one does; a
    /// whole-race re-send does not).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::replication::ChangeOrigin>,
}

/// What the master sends up on each push.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncPayload {
    pub documents: Vec<SyncedDoc>,
    /// Punches. They travel with the documents rather than by a route of their own,
    /// because a result the cloud can show and the readout it was computed from must not
    /// arrive by two paths that can fail separately.
    pub readouts: Vec<crate::readout::SiReadout>,
    /// Where each card read came from, by its id — as [`SyncedDoc::origin`].
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub readout_origins: std::collections::BTreeMap<String, crate::replication::ChangeOrigin>,
    /// Card reads deleted here since the cloud's cursor, by id. A whole-race re-send carries
    /// none: it adds what the cloud lacks and has never removed what it holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_readouts: Vec<String>,
    pub outcomes: Vec<IntentOutcome>,
    /// How far this push brings the cloud. Read before the documents, so a write that
    /// lands mid-collection is included in the *next* push rather than being claimed by
    /// this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<crate::replication::LogPosition>,
}

/// What the cloud said about a push.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncAck {
    /// Documents the cloud actually wrote. Identical ones do not count.
    pub written: usize,
    /// What the cloud confirms it now holds. `None` when it did not say — an older
    /// deployment, or a push that carried no position — in which case the master
    /// records nothing rather than guessing, and the cloud shows as behind.
    #[serde(default)]
    pub acknowledged: Option<crate::replication::LogPosition>,
}

/// What one tick did, for logs and for tests to assert on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickReport {
    /// The epoch we hold, if we still hold the event.
    pub epoch: Option<u64>,
    /// Intents collected from the cloud this tick.
    pub collected: usize,
    pub applied: usize,
    pub rejected: usize,
    /// Documents the cloud actually wrote (identical ones do not count).
    pub pushed: usize,
    /// Changes the cloud has not confirmed it holds, after this tick. `None` when it has
    /// acknowledged nothing at all on this session, which is what a cloud that cannot be
    /// reached looks like.
    pub cloud_behind: Option<u64>,
    /// Entries dropped from the log because every follower had confirmed them.
    pub pruned: usize,
    /// Of the applied ones, how many went in combined with somebody else's edit.
    pub merged: usize,
    /// Changes nobody can apply until a person says which version is right. The number
    /// that should reach whoever is operating this machine.
    pub conflicted: usize,
    /// Conflicts a person had already answered, carried out this pass.
    pub settled: usize,
    /// Set while the race is still being copied down: claimed, not yet taking writes.
    pub lending: bool,
    /// Set by the pass that gave the race back: everything sent up, acknowledged, released.
    pub returned: bool,
    /// Set when this tick found we are not the master any more.
    pub lost: bool,
    /// The wait for queued changes ended early — something arrived, or the lease moved
    /// (asked back, handed on, lapsed). The loop runs the next pass straight away rather than
    /// sleeping out the interval, so this machine is always waiting at the cloud: a change or
    /// a hand-back made between two passes is acted on in a second, not ten.
    pub again: bool,
    /// What the cloud said when it refused the heartbeat, when it said anything.
    ///
    /// Worth carrying up to the interface: "the results machine is running this event
    /// now" is something the person watching this one needs to read, and by the time
    /// they look the lease will name a machine without explaining how it got there.
    pub lost_because: Option<String>,
}

/// What the cloud said when asked for the claim.
///
/// "Another machine has it" is an answer, not a failure — it is the normal outcome of a
/// heartbeat that arrives after the race moved on, and the agent has to tell it apart
/// from wifi dropping. Collapsing the two would either turn every lost network packet
/// into "you are not the master any more" or crash the loop that exists to notice the
/// race coming back.
#[derive(Debug, Clone)]
pub enum ClaimOutcome {
    /// The cloud registered a claim. Whether it is *ours* is a separate question — a
    /// lease naming another machine comes back this way too.
    Held(MasterState),
    /// Refused: another machine holds the event. Carries the cloud's own words, so a
    /// person who pressed "run this event" is told which machine to go and ask.
    Refused(String),
}

/// What the agent needs from steel_online.
///
/// Deliberately the smallest surface that does the job: four calls, all of them fenced
/// server-side. Anything larger would be a second, subtly different client of the same
/// API, and the two would drift.
#[allow(async_fn_in_trait)]
pub trait CloudApi {
    /// Who the cloud says is running this event. A read, so a machine can find out what
    /// it should be doing without taking the claim by asking.
    async fn state(&self, event_id: &str) -> Result<MasterState>;
    /// Take or renew the claim. A refusal is an outcome; anything else is an error.
    async fn claim(&self, event_id: &str, request: &ClaimRequest) -> Result<ClaimOutcome>;
    /// The intents nobody has applied yet.
    async fn pending(
        &self,
        event_id: &str,
        instance_id: &str,
        epoch: u64,
    ) -> Result<Vec<ChangeIntent>>;
    /// [`pending`](Self::pending), held at the cloud for up to `wait` seconds until there is
    /// something. A cloud that does not hold it answers at once, which is merely slower.
    async fn pending_waiting(
        &self,
        event_id: &str,
        instance_id: &str,
        epoch: u64,
        wait: u64,
    ) -> Result<Vec<ChangeIntent>> {
        let _ = wait;
        self.pending(event_id, instance_id, epoch).await
    }
    /// Mirror applied documents and report what became of the intents behind them.
    async fn sync(
        &self,
        event_id: &str,
        instance_id: &str,
        epoch: u64,
        payload: &SyncPayload,
    ) -> Result<SyncAck>;
    /// Everything the cloud holds for one event, in the shape the backup route answers
    /// with. What a machine about to run a race starts from — see
    /// [`MasterAgent::seed_from_cloud`].
    async fn export(&self, event_id: &str) -> Result<serde_json::Value>;
    /// Sends what this machine counted for the event (`stats::store_machine_hours`). Best
    /// effort, and nothing at all for a test's cloud.
    async fn upload_stats(&self, _event_id: &str, _body: &crate::api::MachineStatsUpload) -> Result<()> {
        Ok(())
    }
    /// Hand the claim to another machine, in one step.
    async fn transfer(
        &self,
        event_id: &str,
        from_instance_id: &str,
        to: &ClaimRequest,
    ) -> Result<MasterState>;
    /// The copy is down: start taking writes. Fenced by instance and epoch.
    async fn borrowed(&self, event_id: &str, instance_id: &str, epoch: u64) -> Result<MasterState>;
    /// Give the claim back, as its holder.
    async fn release(&self, event_id: &str, instance_id: &str) -> Result<MasterState>;
    /// Queue one change at the cloud, as any client would — card reads this machine held
    /// while the race changed hands, once the race is no longer its own.
    async fn submit(&self, event_id: &str, intent: &serde_json::Value) -> Result<ChangeIntent>;
    /// The event document as the cloud holds it — who has which role, above all, which is
    /// administered there while the race is on loan.
    async fn document(&self, event_id: &str) -> Result<Event>;
    /// The members of the race's organisations who qualify for one of its grants
    /// (`crate::hosted_roles`), for the host to keep. Nobody, by default.
    async fn org_roles(&self, _event_id: &str) -> Result<Vec<crate::hosted_roles::HostedRole>> {
        Ok(Vec::new())
    }
}

/// The phase of a claim as the cloud reported it; a lease from before phases is borrowed.
fn phase_of(state: &MasterState) -> LeasePhase {
    state.master.as_ref().map(|m| m.phase).unwrap_or_default()
}

/// The machine's own identity and where clients can reach it.
#[derive(Debug, Clone)]
pub struct AgentIdentity {
    /// Stable across restarts, so a machine that reboots mid-race resumes its own claim
    /// rather than waiting for it to lapse.
    pub instance_id: String,
    pub instance_name: String,
    /// Advertised to clients on the same network. `None` keeps everyone on the cloud
    /// queue, which is the right answer for a machine behind a firewall.
    pub lan_url: Option<String>,
}

/// Runs one event on this machine.
pub struct MasterAgent<C: CloudApi> {
    cloud: C,
    identity: AgentIdentity,
    /// The epoch we believe we hold. `None` until the first successful claim.
    /// When this machine last sent its own figures up (`upload_stats`).
    stats_sent: Option<std::time::Instant>,
    epoch: Option<u64>,
    /// How long a collection may wait at the cloud for something to arrive — see
    /// [`set_long_poll`](Self::set_long_poll). Zero asks and returns at once.
    wait_seconds: u64,
    /// Whether this machine has been switched offline — see [`Self::set_offline_check`].
    offline: fn() -> bool,
    /// Creates this machine refused, by [`crate::master_http::refusal_key`], so an edit of the
    /// same document collected before the cloud has heard of the refusal is refused naming it.
    refused_creates: std::collections::HashMap<String, String>,
    /// The last pass did not get its push answered — see [`catching_up`](Self::catching_up).
    catching_up: bool,
    /// The race was plainly ours at the last heartbeat: not being lent here or given back.
    borrowing: bool,
}

impl<C: CloudApi> MasterAgent<C> {
    /// **Catching up**: the last pass did not get its push answered — a drop-out, an upload
    /// that timed out. The next pass then spends as few round trips as it can before the
    /// backlog goes up (`tick`), and the sync loop skips asking who holds the race, which the
    /// heartbeat answers as well (`sync.rs`). Only then: an ordinary pass is left as it was.
    pub fn catching_up(&self) -> bool {
        self.catching_up
    }

    pub fn new(cloud: C, identity: AgentIdentity) -> Self {
        Self {
            cloud,
            identity,
            epoch: None,
            stats_sent: None,
            wait_seconds: 0,
            offline: || false,
            refused_creates: Default::default(),
            catching_up: false,
            borrowing: false,
        }
    }

    /// Lets each collection wait at the cloud for up to `seconds` until something is
    /// queued, so a remote change lands in a second or two rather than at the next pass.
    /// The sync loop sets it to its own interval and does not sleep after a pass that
    /// waited, so the heartbeat keeps its rhythm.
    pub fn set_long_poll(&mut self, seconds: u64) {
        self.wait_seconds = seconds;
    }

    /// How to tell this machine has been switched offline, checked between waiting at the cloud
    /// and pushing to it — the app's loop hands in the switch; on its own, never.
    pub fn set_offline_check(&mut self, offline: fn() -> bool) {
        self.offline = offline;
    }

    /// Whether passes wait at the cloud, in which case the loop need not sleep between them.
    pub fn long_polls(&self) -> bool {
        self.wait_seconds > 0
    }

    /// The epoch this agent currently believes it holds.
    pub fn epoch(&self) -> Option<u64> {
        self.epoch
    }

    pub fn instance_id(&self) -> &str {
        &self.identity.instance_id
    }

    /// The cloud this agent talks to, for a caller that needs to ask it something without
    /// a second client of the same API.
    pub fn cloud(&self) -> &C {
        &self.cloud
    }

    fn claim_request(&self) -> ClaimRequest {
        ClaimRequest {
            instance_id: self.identity.instance_id.clone(),
            instance_name: Some(self.identity.instance_name.clone()),
            lan_url: self.identity.lan_url.clone(),
            ttl_seconds: Some(crate::master::BORROW_TTL_SECONDS),
            // Not stated by a heartbeat: whether the race takes changes through the cloud
            // is a decision made by a person, from wherever they are, and a machine
            // re-asserting its own idea of it every few seconds would undo theirs.
            accepts_cloud_changes: None,
            take_over: false,
        }
    }

    /// Claims the event, or renews a claim already held.
    ///
    /// Unlike [`tick`](Self::tick), a refusal here *is* an error: this is somebody asking
    /// this machine to start running the race, and they need to be told it did not.
    pub async fn claim(&mut self, services: &Services, event: &Event) -> Result<u64> {
        self.claim_with(services, event, self.claim_request()).await
    }

    /// Claims the event off a machine that has gone quiet — `ClaimRequest::take_over`.
    pub async fn take_over(&mut self, services: &Services, event: &Event) -> Result<u64> {
        let request = ClaimRequest {
            take_over: true,
            ..self.claim_request()
        };
        self.claim_with(services, event, request).await
    }

    async fn claim_with(
        &mut self,
        services: &Services,
        event: &Event,
        request: ClaimRequest,
    ) -> Result<u64> {
        let outcome = self
            .cloud
            .claim(&event.id, &request)
            .await
            .context("claiming the event")?;
        let state = match outcome {
            ClaimOutcome::Held(state) => state,
            ClaimOutcome::Refused(why) => anyhow::bail!("{why}"),
        };
        let epoch = self
            .epoch_if_ours(&state)
            .context("the claim was taken by another machine")?;
        self.adopt(services, event, &state).await?;
        self.epoch = Some(epoch);
        // The copy, now rather than on the next pass: until it is down nobody can write,
        // and the person who pressed Take is watching. A failure is retried by the loop.
        if phase_of(&state) == LeasePhase::Lending
            && let Err(e) = self.finish_lending(services, event, epoch).await
        {
            tracing::warn!(event = %event.slug, "took the race but could not copy it down yet: {e:#}");
        }
        Ok(epoch)
    }

    /// Copies the race down and starts taking writes. `Ok(true)` once borrowed.
    ///
    /// Nothing is written by anybody until this succeeds: a borrower starting on an empty
    /// copy would push that emptiness up as the race. Claiming needed the cloud, so a seed
    /// that fails is a moment of bad signal and the next pass tries again.
    pub async fn finish_lending(
        &mut self,
        services: &Services,
        event: &Event,
        epoch: u64,
    ) -> Result<bool> {
        let seeded = self.seed_from_cloud(services, event).await?;
        if seeded > 0 {
            tracing::info!(event = %event.slug, seeded, "started this machine's copy from what the cloud held");
        }
        let state = self
            .cloud
            .borrowed(&event.id, &self.identity.instance_id, epoch)
            .await?;
        self.adopt(services, event, &state).await?;
        Ok(phase_of(&state) == LeasePhase::Borrowed)
    }

    /// Records the card reads held while the race was being copied down, now that this
    /// machine writes it.
    async fn record_held_here(&self, services: &Services, event: &Event) -> Result<usize> {
        let held = crate::held_reads::held(services, &event.slug).await?;
        for readout in &held {
            crate::replication::record_readout(
                services,
                event,
                readout.clone(),
                None,
                &Actor::system(),
            )
            .await?;
        }
        crate::held_reads::forget(services, &event.slug, &held).await?;
        Ok(held.len())
    }

    /// Hands card reads this machine held to the cloud's queue, once the race is somebody
    /// else's — given back, taken back, or lapsed. The cloud applies them, or queues them for
    /// whoever borrows the race now. Kept and tried again on the next pass if the cloud does
    /// not take them. `Ok(n)` with how many it handed on.
    pub async fn hand_on_held(&self, services: &Services, event: &Event) -> Result<usize> {
        let held = crate::held_reads::held(services, &event.slug).await?;
        if held.is_empty() {
            return Ok(0);
        }
        let intent = serde_json::json!({
            "id": crate::held_reads::intent_id(&held),
            "kind": "readout_sync",
            "readouts": held,
        });
        self.cloud
            .submit(&event.id, &intent)
            .await
            .context("handing on card reads held here")?;
        crate::held_reads::forget(services, &event.slug, &held).await?;
        tracing::info!(event = %event.slug, reads = held.len(), "handed on card reads held while the race changed hands");
        Ok(held.len())
    }

    /// Brings this machine's copy of the event document up to the cloud's for what is
    /// administered there during a loan: its name, visibility, members, invitations and
    /// organisation grants. A helper given a role this morning can then sign in at the venue
    /// and be checked here. The race's own state on the document — the round the finish is
    /// on, whether it takes cards — is the venue's, and is left alone. `Ok(true)` if anything
    /// changed. `docs/RACE_DAY_SYNC.md`, *What the deployment refuses while a lease is live*.
    pub async fn refresh_access(&self, services: &Services, event: &Event) -> Result<bool> {
        let remote = self.cloud.document(&event.id).await?;
        let Some(mut local) = services.events.get(&event.id).await? else {
            return Ok(false);
        };
        let before = serde_json::to_value(&local)?;
        local.name = remote.name;
        local.visibility = remote.visibility;
        // Except the people this machine signed in itself — helpers on the race's phrase, its
        // own operator — whom the cloud has never heard of and would otherwise strip of their
        // role a minute after they started.
        let signed_in_here: Vec<_> = local
            .members
            .iter()
            .filter(|(uid, _)| {
                crate::venue::is_venue_uid(uid)
                    || uid.starts_with(crate::local_operator::UID_PREFIX)
            })
            .map(|(uid, role)| (uid.clone(), *role))
            .collect();
        local.members = remote.members;
        local.members.extend(signed_in_here);
        local.invitations = remote.invitations;
        local.org_grants = remote.org_grants;
        if serde_json::to_value(&local)? == before {
            return Ok(false);
        }
        services.events.put(local, Actor::system().context("event_access_from_cloud")).await?;
        tracing::info!(event = %event.slug, "took the cloud's members and grants for this event");
        Ok(true)
    }

    /// Gives the race back: everything up, acknowledged, then released.
    ///
    /// The release waits for the cloud to confirm the push reached this machine's head,
    /// so nothing applied here is left behind. A push that fails or falls short leaves the
    /// lease in `Returning` and the next pass tries again.
    async fn give_back(
        &mut self,
        services: &Services,
        event: &Event,
        epoch: u64,
        report: &mut TickReport,
    ) -> Result<()> {
        // Pushed until a push finds nothing new: a card read at the station while the last
        // one was in flight would otherwise be left on this machine when it lets go.
        let held = crate::held_reads::held(services, &event.slug).await?;
        for round in 0..5 {
            let mut payload = self
                .collect_local(services, &event.slug, Vec::new())
                .await?;
            // Card reads taken while handing back go up with the first push, recorded at the
            // cloud like any of this machine's own.
            if round == 0 {
                payload.readouts.extend(held.iter().cloned());
            }
            let ack = self
                .cloud
                .sync(&event.id, &self.identity.instance_id, epoch, &payload)
                .await
                .context("sending everything up before giving the race back")?;
            if let Some(position) = &payload.position
                && ack
                    .acknowledged
                    .as_ref()
                    .is_none_or(|a| a.session_id != position.session_id || a.seq < position.seq)
            {
                anyhow::bail!("the cloud has not confirmed everything this machine holds yet");
            }
            report.pushed += ack.written;
            let head = services
                .master
                .live_session(&event.slug)
                .await?
                .map(|s| s.last_seq);
            if head <= payload.position.as_ref().map(|p| p.seq) {
                break;
            }
        }
        self.cloud
            .release(&event.id, &self.identity.instance_id)
            .await
            .context("giving the race back")?;
        services
            .master
            .abandon(&event.slug, &Actor::system())
            .await?;
        crate::held_reads::forget(services, &event.slug, &held).await?;
        self.epoch = None;
        report.returned = true;
        tracing::info!(event = %event.slug, "gave the race back to the cloud");
        Ok(())
    }

    /// Starts this machine's copy of the race from what the cloud holds.
    ///
    /// The hole this fills, found by running three real machines: entries made in the web
    /// interface before race day live in the cloud, and nothing brought them down.
    /// `join` deliberately fetches only the event document, because race data is supposed
    /// to arrive by replication — but replication runs *from* the master, and a machine
    /// that has just claimed an unmastered event has no master to copy from. It is the
    /// master. So its copy stayed empty, every follower copied that emptiness, and the
    /// start list at the venue was blank for a race whose entries were all sitting in the
    /// cloud.
    ///
    /// Two rules keep it safe:
    ///
    /// * **Only what this machine is missing.** A machine re-claiming after a restart
    ///   mid-race has the race on it, and the cloud's copy is at best a few seconds old —
    ///   writing over it would replace fresher data with staler. So a document this machine
    ///   already holds is left exactly as it is, and only the ones it has never seen are
    ///   taken. The same rule the import's merge mode follows, for the same reason: what
    ///   arrives from elsewhere is older than what is here, so it may restore but never
    ///   overrule.
    ///
    ///   It used to be *all or nothing* — nothing was taken if anything was held — and that
    ///   is the hole this closes. A laptop that was off the network for ten minutes, and is
    ///   then the machine that picks the race up when the finish laptop dies, holds most of
    ///   the race and not the last ten minutes of it. Under the old rule it seeded nothing,
    ///   became the source of truth, and everything it had missed left the race for good.
    /// * **Only once per session, at the start of one.** A follower's cursor into a fresh
    ///   session is empty, so it snapshots rather than replaying the log; that is why
    ///   these writes need not be logged for followers, and why doing this later in a
    ///   session would be wrong.
    ///
    /// A failure is not fatal: the machine runs the race with what it has, and says so.
    /// The alternative — refusing to run a race because the internet is unhelpful — is
    /// the worse of the two.
    async fn seed_from_cloud(&mut self, services: &Services, event: &Event) -> Result<usize> {
        let file = self
            .cloud
            .export(&event.id)
            .await
            .context("fetching the event from the cloud")?;

        let mut seeded = 0usize;
        if let Some(plugins) = file.get("plugins").and_then(|p| p.as_object()) {
            for (plugin_id, collections) in plugins {
                let Some(collections) = collections.as_object() else {
                    continue;
                };
                for (collection, docs) in collections {
                    let Some(docs) = docs.as_array() else {
                        continue;
                    };
                    let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
                    for doc in docs {
                        let Some(id) = doc.get("id").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        // Held here already: whatever this machine has is the newer of the
                        // two, and is left alone.
                        if services
                            .events
                            .core()
                            .get::<serde_json::Value>(&ns, id)
                            .await?
                            .is_some()
                        {
                            continue;
                        }
                        services
                            .events
                            .core()
                            .set(
                                &ns,
                                id,
                                doc,
                                Actor::system().context_with(
                                    "seed_from_cloud",
                                    serde_json::json!({
                                        "plugin": plugin_id, "collection": collection,
                                    }),
                                ),
                            )
                            .await?;
                        seeded += 1;
                    }
                }
            }
        }
        if let Some(readouts) = file.get("readouts").and_then(|r| r.as_array()) {
            for readout in readouts {
                let Ok(readout) =
                    serde_json::from_value::<crate::readout::SiReadout>(readout.clone())
                else {
                    continue;
                };
                // `create_if_new` is already the same rule for card reads: a read whose
                // contents are here is not stored twice.
                let (_, stored) = services
                    .readouts
                    .create_if_new(&event.slug, readout, &Actor::system())
                    .await?;
                if stored {
                    seeded += 1;
                }
            }
        }
        Ok(seeded)
    }

    /// Copies the claim the cloud registered into this machine's own store.
    ///
    /// Done on every heartbeat, not only the first: it is also how the local lease's TTL
    /// is renewed, so a machine that stops hearing from the cloud stops considering
    /// itself the master after the same window everyone else does — rather than carrying
    /// on as the authority for a race that has moved to another laptop.
    async fn adopt(&self, services: &Services, event: &Event, state: &MasterState) -> Result<()> {
        let Some(info) = state
            .master
            .as_ref()
            .filter(|m| m.instance_id == self.identity.instance_id)
        else {
            return Ok(());
        };
        services
            .master
            .adopt(&event.slug, info, &Actor::system())
            .await?;
        Ok(())
    }

    /// Hands the event to another machine.
    ///
    /// Pushes first, deliberately. After the transfer this machine is fenced out, so
    /// anything it applied and had not sent would be stranded on it — and a handoff at
    /// the end of a race is exactly when that data matters most. A push that fails
    /// aborts the handoff rather than losing it quietly.
    pub async fn transfer_to(
        &mut self,
        services: &Services,
        event: &Event,
        to: &AgentIdentity,
    ) -> Result<()> {
        let Some(epoch) = self.epoch else {
            anyhow::bail!("this machine is not running that event, so it cannot hand it on");
        };

        let payload = self
            .collect_local(services, &event.slug, Vec::new())
            .await?;
        self.cloud
            .sync(&event.id, &self.identity.instance_id, epoch, &payload)
            .await
            .context("sending everything up before handing the event on")?;

        self.cloud
            .transfer(
                &event.id,
                &self.identity.instance_id,
                &ClaimRequest {
                    instance_id: to.instance_id.clone(),
                    instance_name: Some(to.instance_name.clone()),
                    lan_url: to.lan_url.clone(),
                    ttl_seconds: None,
                    // Carried across the handoff by the store, for the same reason.
                    accepts_cloud_changes: None,
                    take_over: false,
                },
            )
            .await
            .context("handing the event on")?;

        self.epoch = None;
        Ok(())
    }

    /// One pass: heartbeat, collect, apply, push.
    ///
    /// Never returns an error for "we lost the event" — that is an outcome, reported in
    /// [`TickReport::lost`]. A machine that has been taken off a race should stop
    /// writing and say so, not crash the loop that would otherwise notice it got the
    /// race back.
    #[tracing::instrument(
        level = "debug",
        name = "master_tick",
        skip_all,
        fields(event = %event.slug, instance = %self.identity.instance_id)
    )]
    pub async fn tick(&mut self, services: &Services, event: &Event) -> Result<TickReport> {
        let mut report = TickReport::default();

        // Two shapes of "not ours any more": the cloud refuses the heartbeat outright
        // because another machine took the race, or it accepts a claim that names someone
        // else. Both mean stop writing; neither is a failure of this loop.
        let mut phase = LeasePhase::Borrowed;
        // Set again once a push is answered: a pass that fails anywhere leaves the next one
        // catching up.
        let catching_up = std::mem::replace(&mut self.catching_up, true);
        // **Catching up with more than one change waiting** — cards read through a drop-out
        // whose push got no answer: the push goes out *beside* the heartbeat rather than
        // after it and the collection, so the backlog travels in the first round trip the link
        // allows. Fenced by the epoch it carries like any push — refused if the race has moved
        // — and the heartbeat answering beside it still decides everything else this pass does.
        let mut early: Option<(SyncPayload, Result<SyncAck>)> = None;
        let claimed = match self.epoch {
            Some(held) if catching_up && self.borrowing && catch_up_allowed() => {
                let payload = self.collect_local(services, &event.slug, Vec::new()).await?;
                if payload.documents.len() + payload.readouts.len() + payload.deleted_readouts.len() > 1 {
                    let request = self.claim_request();
                    let (claimed, pushed) = tokio::join!(
                        self.cloud.claim(&event.id, &request),
                        self.cloud.sync(&event.id, &self.identity.instance_id, held, &payload),
                    );
                    early = Some((payload, pushed));
                    claimed
                } else {
                    self.cloud.claim(&event.id, &self.claim_request()).await
                }
            }
            _ => self.cloud.claim(&event.id, &self.claim_request()).await,
        };
        let epoch = match claimed? {
            ClaimOutcome::Held(state) => {
                let ours = self.epoch_if_ours(&state);
                self.adopt(services, event, &state).await?;
                phase = phase_of(&state);
                ours
            }
            ClaimOutcome::Refused(why) => {
                report.lost_because = Some(why);
                None
            }
        };
        let Some(epoch) = epoch else {
            self.epoch = None;
            self.catching_up = false;
            self.borrowing = false;
            report.lost = true;
            // Loud, and at `warn`: an operator standing at the finish needs to know their
            // machine has stopped being the one in charge, and this is the only moment
            // anything can tell them.
            tracing::warn!(
                event = %event.slug,
                why = report.lost_because.as_deref().unwrap_or("the claim lapsed"),
                "this machine is no longer running the event"
            );
            // Stop answering LAN clients as the machine in charge. One that kept applying
            // their changes would be writing into a copy nobody will ever read again.
            services
                .master
                .abandon(&event.slug, &Actor::system())
                .await?;
            return Ok(report);
        };
        self.epoch = Some(epoch);
        report.epoch = Some(epoch);
        self.borrowing = phase == LeasePhase::Borrowed;

        // The backlog's push, answered beside the heartbeat.
        let mut sent_early = false;
        if let Some((payload, pushed)) = early {
            match pushed {
                Ok(ack) => {
                    self.after_push(services, event, &payload, &ack, &mut report).await?;
                    sent_early = true;
                    tracing::info!(event = %event.slug, pushed = ack.written, "caught up: the backlog went up beside the heartbeat");
                }
                Err(e) => tracing::debug!(event = %event.slug, "the catching-up push got no answer: {e:#}"),
            }
        }

        // Changing hands: copy the race down before anything is applied, or send it all
        // up and give it back. Neither collects new work.
        match phase {
            LeasePhase::Lending => match self.finish_lending(services, event, epoch).await {
                Ok(true) => {}
                Ok(false) => {
                    report.lending = true;
                    return Ok(report);
                }
                Err(e) => {
                    tracing::warn!(event = %event.slug, "could not copy the race down yet: {e:#}");
                    report.lending = true;
                    return Ok(report);
                }
            },
            LeasePhase::Returning => {
                self.give_back(services, event, epoch, &mut report).await?;
                return Ok(report);
            }
            LeasePhase::Borrowed => {}
        }

        // Read while the race was being copied down: this machine writes it now.
        report.applied += self.record_held_here(services, event).await?;

        // Answers people gave elsewhere, carried out first: a conflict somebody settled
        // in the web interface an hour ago should not wait behind this tick's new work.
        report.settled = self.carry_out_decisions(services, event).await?;

        // Catching up, the collection does not wait at the cloud: what is here goes up first.
        let pending = if self.wait_seconds > 0 && !catching_up {
            let asked = std::time::Instant::now();
            // A change made here ends the wait, so it goes up in this pass. The wait given up
            // is harmless: what the cloud handed out and this machine never received is still
            // pending there, and comes again with the next collection.
            //
            // **And the pass still collects**, without waiting. It used to take nothing when a
            // write ended the wait — and at a finish reading a card faster than the passes come
            // round, a write had always just happened, so the wait ended before the cloud had
            // answered on every pass and a change made at home was never collected at all
            // (`three_machines`, `sync_latency_during_a_busy_finish`, at a one-second interval).
            let written = crate::replication::written_here(&event.slug);
            let interrupted = tokio::select! {
                collected = self.cloud.pending_waiting(
                    &event.id,
                    &self.identity.instance_id,
                    epoch,
                    self.wait_seconds,
                ) => Some(collected?),
                () = written.notified() => None,
            };
            let pending = match interrupted {
                Some(collected) => collected,
                None => self.cloud.pending(&event.id, &self.identity.instance_id, epoch).await?,
            };
            report.again =
                asked.elapsed() + std::time::Duration::from_secs(1) < std::time::Duration::from_secs(self.wait_seconds);
            pending
        } else {
            self.cloud
                .pending(&event.id, &self.identity.instance_id, epoch)
                .await?
        };
        report.collected = pending.len();

        if !pending.is_empty() {
            tracing::info!(
                event = %event.slug,
                collected = pending.len(),
                "collected changes queued in the cloud"
            );
        }

        let mut outcomes = Vec::with_capacity(pending.len());
        for intent in &pending {
            // Already carried out here, under the same id. The submitter offered this
            // change twice — once through the cloud because it could not reach this
            // machine, once directly when its network came back — and the id is what says
            // those are one change. Applied again it would be a second competitor with the
            // same card, or a second edit of the same field.
            //
            // The outcome is reported onwards unchanged rather than made up: the cloud is
            // still holding this as pending and is entitled to the answer, and the answer
            // is the one this machine already gave.
            if let Some(known) = services.queue.get(&event.slug, &intent.id).await?
                && !known.is_pending()
                && !known.status.needs_a_decision()
            {
                outcomes.push(IntentOutcome {
                    id: known.id.clone(),
                    status: known.status,
                    result: known.result.clone(),
                    error: known.error.clone(),
                    position: known.applied_position.clone(),
                    conflict: known.conflict.clone(),
                    decision: known.decision.clone(),
                });
                continue;
            }

            let started = std::time::Instant::now();
            let outcome = apply_locally(services, event, intent, &self.refused_creates).await;
            crate::stats::background(
                Some(&event.id),
                "queue.apply",
                started.elapsed().as_secs_f64() * 1000.0,
                !matches!(outcome.status, IntentStatus::Applied | IntentStatus::Merged),
            );
            if outcome.status == IntentStatus::Rejected
                && let Some((plugin_id, collection, doc_id)) = intent.op.target()
                && intent.op.created_id().is_some()
            {
                self.refused_creates.insert(
                    crate::master_http::refusal_key(plugin_id, collection, doc_id),
                    intent.id.clone(),
                );
            }

            // Written into *this machine's* queue as well, settled, before anything else
            // happens to it.
            //
            // A change collected from the cloud was never submitted here, so this queue has
            // never heard of its id — and the id is the whole of what makes retrying a
            // change safe. The submitter is usually a laptop that could not reach this
            // machine when it typed the change, which is why the change went through the
            // cloud at all; when its network comes back it offers the same change again,
            // directly. With no local record that id looks new, and one entry typed once
            // becomes two competitors with the same card, on every machine, discovered in
            // the results.
            //
            // Best effort: a change that was applied and could not be *written down* must
            // not be reported as unapplied, which would apply it a second time on the next
            // tick — the very fault this prevents.
            if outcome.status != IntentStatus::Pending {
                let remember = async {
                    services
                        .queue
                        .submit(
                            &event.slug,
                            &intent.id,
                            intent.op.clone(),
                            &intent.submitted_by,
                            &Actor::system(),
                        )
                        .await?;
                    services
                        .queue
                        .resolve(&event.slug, &outcome, epoch, &Actor::system())
                        .await
                };
                if let Err(e) = remember.await {
                    tracing::warn!(
                        intent = %intent.id,
                        "applied a collected change but could not record it here: {e:#}"
                    );
                }
            }
            match outcome.status {
                IntentStatus::Applied => report.applied += 1,
                IntentStatus::Merged => {
                    report.applied += 1;
                    report.merged += 1;
                }
                IntentStatus::Rejected => report.rejected += 1,
                IntentStatus::Conflicted => report.conflicted += 1,
                IntentStatus::Pending | IntentStatus::Withdrawn => {}
            }
            outcomes.push(outcome);
        }

        if report.conflicted > 0 {
            // The one thing on this loop that a machine cannot settle by itself. Loud,
            // because until somebody answers it two people each believe they entered
            // something that is not there.
            tracing::warn!(
                event = %event.slug,
                conflicted = report.conflicted,
                "changes are waiting for a person to decide"
            );
        }

        // Switched offline while this pass waited at the cloud: what it applied stays here and
        // goes up with the next push once the machine is back online — a change collected and
        // not yet reported is collected again, and answered from this machine's own queue.
        if (self.offline)() {
            return Ok(report);
        }
        let payload = self.collect_local(services, &event.slug, outcomes).await?;
        let nothing_new = payload.documents.is_empty()
            && payload.readouts.is_empty()
            && payload.deleted_readouts.is_empty()
            && payload.outcomes.is_empty();
        if !(sent_early && nothing_new) {
            let started = std::time::Instant::now();
            let pushed = self.cloud.sync(&event.id, &self.identity.instance_id, epoch, &payload).await;
            crate::stats::background(Some(&event.id), "push.send", started.elapsed().as_secs_f64() * 1000.0, pushed.is_err());
            let ack = pushed?;
            self.after_push(services, event, &payload, &ack, &mut report).await?;
        }
        self.catching_up = false;

        // **What this machine counted, sent up** once a minute: race day happens here, and the
        // cloud's statistics see only its own traffic. Best effort — a figure lost is not a
        // race stopped.
        if self.stats_sent.is_none_or(|at| at.elapsed() >= STATS_EVERY) {
            self.stats_sent = Some(std::time::Instant::now());
            let core = services.events.core_handle_ref();
            match crate::stats::local_event_hours(core, &event.id, &crate::stats::upload_hours()).await {
                Ok(hours) if !hours.is_empty() => {
                    let body = crate::api::MachineStatsUpload { instance_id: self.identity.instance_id.clone(), hours };
                    if let Err(e) = self.cloud.upload_stats(&event.id, &body).await {
                        tracing::debug!(event = %event.slug, "could not send this machine's figures: {e:#}");
                    }
                }
                _ => {}
            }
        }

        Ok(report)
    }

    /// What an answered push means here: the cloud's place on this machine's follower roll,
    /// how far behind it is, and the log entries every follower now holds, dropped.
    async fn after_push(
        &self,
        services: &Services,
        event: &Event,
        payload: &SyncPayload,
        ack: &SyncAck,
        report: &mut TickReport,
    ) -> Result<()> {
        report.pushed += ack.written;

        // The cloud is a follower like any other, recorded on this machine's own roll —
        // from the answer to the push, never from anything the cloud asked for. That is
        // what keeps it out of the list of apps that pull, and what makes "is everybody
        // up to date?" a question with one answer.
        if let Some(position) = &ack.acknowledged {
            services
                .followers
                .ack(
                    &event.slug,
                    crate::follower::FollowerKind::Cloud,
                    CLOUD_FOLLOWER_ID,
                    "steel_online",
                    position,
                )
                .await?;
        }

        let session_id = payload.position.as_ref().map(|p| p.session_id.clone());
        if let Some(session_id) = session_id {
            let head = payload.position.as_ref().map(|p| p.seq).unwrap_or(0);
            let confirmed = services
                .followers
                .acknowledged_through(&event.slug, &session_id)
                .await?;
            report.cloud_behind = services
                .followers
                .get(
                    &event.slug,
                    crate::follower::FollowerKind::Cloud,
                    CLOUD_FOLLOWER_ID,
                )
                .await?
                .map(|cloud| cloud.behind(&session_id, head));

            // Only what every follower that still matters has confirmed. Below that
            // nobody can ask for an entry again; above it, somebody still can.
            if let Some(through) = confirmed {
                let pruned = services
                    .log
                    .prune(&event.slug, &session_id, through)
                    .await?;
                report.pruned += pruned;
                if pruned > 0 {
                    tracing::debug!(
                        event = %event.slug,
                        dropped = pruned,
                        through,
                        "dropped log entries every follower has confirmed"
                    );
                }
            }
            if let Some(behind) = report.cloud_behind.filter(|b| *b > 0) {
                // The one follower whose lag is everybody's problem: every client that is
                // not at the venue reads the race through it.
                tracing::warn!(event = %event.slug, behind, "the cloud copy is behind");
            }
        }
        Ok(())
    }

    /// Carries out the answers people have given to conflicts on this machine's queue.
    ///
    /// A decision made anywhere else is *recorded*, not applied — only the master writes
    /// race data — so this is where those answers become real. A single one failing is
    /// logged and skipped rather than abandoning the rest: one unanswerable conflict must
    /// not hold up every other decision somebody made.
    async fn carry_out_decisions(&self, services: &Services, event: &Event) -> Result<usize> {
        let mut settled = 0;
        for intent in services.queue.awaiting_decision(&event.slug).await? {
            let Some(decision) = intent.pending_decision.clone() else {
                continue;
            };
            match crate::master_http::carry_out_decision(
                services,
                event,
                &intent,
                &decision,
                &Actor::system(),
            )
            .await
            {
                Ok(settled_intent) => {
                    settled += 1;
                    tracing::info!(
                        event = %event.slug,
                        intent = %settled_intent.id,
                        status = ?settled_intent.status,
                        by = %decision.by,
                        "carried out a decision made elsewhere"
                    );
                }
                Err(e) => tracing::warn!(
                    event = %event.slug,
                    intent = %intent.id,
                    "could not carry out a decision: {}",
                    crate::master_http::error_text(e)
                ),
            }
        }
        Ok(settled)
    }

    /// The epoch from a claim response, if the claim is ours.
    fn epoch_if_ours(&self, state: &MasterState) -> Option<u64> {
        state
            .master
            .as_ref()
            .filter(|m| m.instance_id == self.identity.instance_id)
            .map(|m| m.epoch)
    }

    /// How many log entries one incremental push carries.
    ///
    /// A cap rather than a target. Beyond it the push covers only as far as the last entry
    /// it included and says so, so a machine that has been off the network for an hour
    /// drains over several ticks instead of building one enormous request that times out
    /// and is retried identically for ever.
    const INCREMENTAL_LIMIT: usize = 2_000;

    /// Everything this machine holds for the event, ready to push.
    ///
    /// Two shapes, and which one is used is decided by whether the cloud's own cursor can
    /// be trusted rather than by a setting. [`only_what_the_cloud_is_missing`] returns the
    /// changes after the position the cloud last acknowledged; when it cannot — no session,
    /// no acknowledgement yet, a cursor from a previous session, or a log pruned past it —
    /// this falls back to the whole of every collection.
    ///
    /// The fallback is the original behaviour and keeps its reasoning: a watermark is a
    /// thing that can be wrong, and being wrong here means a change that silently never
    /// reaches the cloud. What makes the incremental path safe to prefer is that it does
    /// not invent the watermark — the cloud says where it is, the log refuses a cursor it
    /// cannot honestly serve (`replication::Log::read` answers `reset` for every such
    /// case), and every one of those answers lands here as "send everything".
    ///
    /// [`only_what_the_cloud_is_missing`]: Self::only_what_the_cloud_is_missing
    async fn collect_local(
        &self,
        services: &Services,
        event_slug: &str,
        outcomes: Vec<IntentOutcome>,
    ) -> Result<SyncPayload> {
        // Taken first: a write that lands while the collections are being read gets a
        // higher position, so claiming it now would tell the cloud it holds something it
        // has not been sent. Being one push behind is right; being wrongly ahead is not.
        let position = services.master.live_session(event_slug).await?.map(|s| {
            crate::replication::LogPosition {
                session_id: s.id,
                seq: s.last_seq,
            }
        });

        if let Some(incremental) = self
            .only_what_the_cloud_is_missing(services, event_slug, position.as_ref())
            .await?
        {
            return Ok(SyncPayload {
                documents: incremental.documents,
                readouts: incremental.readouts,
                readout_origins: incremental.readout_origins,
                deleted_readouts: incremental.deleted_readouts,
                outcomes,
                position: Some(incremental.through),
            });
        }

        let mut documents = Vec::new();

        for format in crate::format_host::all() {
            for collection in format.collections() {
                let ns =
                    crate::format_host::data_namespace(event_slug, format.id(), &collection.name);
                for (_, doc) in services
                    .events
                    .core()
                    .get_by_prefix::<serde_json::Value>(&ns, "", "$")
                    .await?
                {
                    let Some(doc_id) = doc.get("id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    documents.push(SyncedDoc {
                        plugin_id: format.id().to_owned(),
                        collection: collection.name.clone(),
                        doc_id: doc_id.to_owned(),
                        doc: Some(doc.clone()),
                        origin: None,
                    });
                }
            }
        }

        Ok(SyncPayload {
            documents,
            readouts: services.readouts.list(event_slug).await?,
            readout_origins: Default::default(),
            deleted_readouts: Vec::new(),
            outcomes,
            position,
        })
    }

    /// Only what has changed since the cloud last said how far it had got.
    ///
    /// `None` means "there is no honest incremental answer here", and the caller sends
    /// everything. That is the answer in four situations, and each of them is a case where
    /// carrying on would skip changes nobody would learn were missing: this machine holds no
    /// live session, the cloud has never acknowledged anything on it, the cloud's cursor
    /// names a different session, or the log has been pruned past it. The last two are the
    /// log's own judgement (`reset`), not a second copy of the rule here.
    ///
    /// Two bounds are applied to what comes back, and they are the whole of the safety.
    /// Nothing after `head` is included, because `head` was read before this and a change
    /// that arrived since belongs to the next push. And what is claimed is the seq of the
    /// **last entry actually included** rather than `head` — so a page cut short by
    /// [`INCREMENTAL_LIMIT`] tells the cloud where it really is, and the next tick carries
    /// on from there. Claiming `head` while sending less than `head` is the one mistake in
    /// this direction that loses data silently.
    ///
    /// The documents are the log's own, not the store's. An entry carries the whole document
    /// as it was written, applying one twice is harmless, and folding the page by document
    /// means a competitor edited nine times this minute is sent once.
    ///
    /// [`INCREMENTAL_LIMIT`]: Self::INCREMENTAL_LIMIT
    async fn only_what_the_cloud_is_missing(
        &self,
        services: &Services,
        event_slug: &str,
        head: Option<&crate::replication::LogPosition>,
    ) -> Result<Option<IncrementalPush>> {
        let Some(head) = head else { return Ok(None) };
        let cloud = services
            .followers
            .get(
                event_slug,
                crate::follower::FollowerKind::Cloud,
                CLOUD_FOLLOWER_ID,
            )
            .await?;
        let Some(cursor) = cloud.and_then(|follower| follower.cursor) else {
            return Ok(None);
        };

        let page = services
            .log
            .read(
                event_slug,
                &head.session_id,
                Some(&cursor),
                Self::INCREMENTAL_LIMIT,
            )
            .await?;
        if page.reset {
            return Ok(None);
        }

        // Ordered by document rather than by entry, so the last write to each is what
        // travels. `BTreeMap` for a stable order, which makes a push reproducible and a
        // difference between two of them worth reading.
        let mut latest: std::collections::BTreeMap<
            (String, String, String),
            (Option<serde_json::Value>, crate::replication::ChangeOrigin),
        > = std::collections::BTreeMap::new();
        let mut readouts = Vec::new();
        let mut readout_origins = std::collections::BTreeMap::new();
        let mut deleted = std::collections::BTreeSet::new();
        let mut through_seq = cursor.seq;

        for entry in page
            .entries
            .into_iter()
            .filter(|entry| entry.seq <= head.seq)
        {
            through_seq = entry.seq;
            let origin = entry.origin();
            match entry.op {
                crate::replication::ReplicatedOp::DocWrite {
                    plugin_id,
                    collection,
                    doc_id,
                    doc,
                } => {
                    latest.insert((plugin_id, collection, doc_id), (Some(doc), origin));
                }
                crate::replication::ReplicatedOp::DocDelete {
                    plugin_id,
                    collection,
                    doc_id,
                } => {
                    latest.insert((plugin_id, collection, doc_id), (None, origin));
                }
                crate::replication::ReplicatedOp::Readout { readout } => {
                    deleted.remove(&readout.id);
                    readout_origins.insert(readout.id.clone(), origin);
                    readouts.push(readout)
                }
                crate::replication::ReplicatedOp::ReadoutDelete { readout_id } => {
                    // Whatever this page said about the read before, it is gone now.
                    readouts.retain(|r| r.id != readout_id);
                    readout_origins.insert(readout_id.clone(), origin);
                    deleted.insert(readout_id);
                }
            }
        }

        let documents = latest
            .into_iter()
            .map(|((plugin_id, collection, doc_id), (doc, origin))| SyncedDoc {
                plugin_id,
                collection,
                doc_id,
                doc,
                origin: Some(origin),
            })
            .collect();

        Ok(Some(IncrementalPush {
            deleted_readouts: deleted.into_iter().collect(),
            documents,
            readouts,
            readout_origins,
            through: crate::replication::LogPosition {
                session_id: head.session_id.clone(),
                seq: through_seq,
            },
        }))
    }
}

/// One incremental push: what changed, and how far it brings the cloud.
struct IncrementalPush {
    deleted_readouts: Vec<String>,
    documents: Vec<SyncedDoc>,
    readouts: Vec<crate::readout::SiReadout>,
    readout_origins: std::collections::BTreeMap<String, crate::replication::ChangeOrigin>,
    /// The position the cloud reaches by applying this, which is the last entry included
    /// rather than the master's head — they differ whenever a page was cut short.
    through: crate::replication::LogPosition,
}

/// Applies one intent to this machine's own database.
///
/// The same code the master reaches when a client hands it a change directly — see
/// [`crate::master_http::apply_intent_op`] — so a change queued in the cloud and one made
/// on the venue network are made in exactly the same way, attributed to whoever asked
/// for it. A refusal is an outcome to report, not an error to propagate.
async fn apply_locally(
    services: &Services,
    event: &Event,
    intent: &ChangeIntent,
    refused: &std::collections::HashMap<String, String>,
) -> IntentOutcome {
    crate::master_http::apply_intent_op_after(services, event, intent, Some(refused)).await
}

// ---- the real cloud ------------------------------------------------------------

/// [`CloudApi`] over HTTP, against a steel_online deployment.
pub struct HttpCloud {
    base_url: String,
    /// How the agent authenticates. A machine at a finish line runs unattended for
    /// hours, so this is a callback rather than a token: whatever supplies it can
    /// refresh in the background without the agent knowing.
    token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// The machine's WebSocket to this cloud, when it has one (`machine_socket`): every call
    /// goes over it while it is up, and over HTTP when it is not or gave no answer.
    tunnel: Option<std::sync::Arc<crate::machine_socket::Tunnel>>,
    /// Whether the cloud unpacks a gzipped body, as its `/api/version` said. Asked once, and
    /// only a real answer is kept: a cloud that could not be reached is asked again next push.
    takes_gzip: tokio::sync::OnceCell<bool>,
}

/// How often a machine sends what it counted.
const STATS_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// `STEEL_SYNC_CATCH_UP=off` keeps every pass in its ordinary order, backlog or not — to measure
/// what catching up buys, or to rule it out.
fn catch_up_allowed() -> bool {
    !std::env::var("STEEL_SYNC_CATCH_UP").is_ok_and(|v| v.eq_ignore_ascii_case("off"))
}

/// A push smaller than this goes as it is: a quiet pass is a few hundred bytes, and packing
/// those saves nothing worth the work.
const GZIP_FROM_BYTES: usize = 1024;

impl HttpCloud {
    pub fn new(
        base_url: impl Into<String>,
        token: impl Fn() -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_owned();
        let token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync> = std::sync::Arc::new(token);
        Self {
            tunnel: crate::machine_socket::shared(&base_url, token.clone()),
            base_url,
            token,
            takes_gzip: tokio::sync::OnceCell::new(),
        }
    }

    /// Sends `builder` over the WebSocket where it is up, else — or with no answer — over HTTP.
    async fn send(&self, builder: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        if let Some(tunnel) = self.tunnel.as_ref().filter(|t| t.is_up())
            && let Some(request) = builder.try_clone().and_then(|b| b.build().ok())
        {
            let url = request.url();
            let path = match url.query() {
                Some(query) => format!("{}?{query}", url.path()),
                None => url.path().to_owned(),
            };
            let headers = request
                .headers()
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_owned(), v.to_owned())))
                .collect();
            let body = request.body().and_then(|b| b.as_bytes()).map(<[u8]>::to_vec).unwrap_or_default();
            let timeout = request.timeout().copied().unwrap_or(std::time::Duration::from_secs(60));
            if let Some(answer) = tunnel.send(request.method().as_str(), &path, headers, body, timeout).await {
                let mut response = axum::http::Response::builder().status(answer.status);
                for (name, value) in &answer.headers {
                    response = response.header(name.as_str(), value.as_str());
                }
                return Ok(reqwest::Response::from(response.body(answer.body)?));
            }
            tracing::debug!(target: "steel_event::machine_socket", "no answer over the socket; sending over HTTP");
        }
        Ok(builder.send().await?)
    }

    /// Whether this cloud takes a gzipped request body (`VersionInfo::request_encodings`).
    async fn takes_gzip(&self) -> bool {
        if let Some(known) = self.takes_gzip.get() {
            return *known;
        }
        let asked = async {
            let res = crate::http_client::client()
                .get(format!("{}{}", self.base_url, crate::api::API_VERSION_PATH))
                .send()
                .await
                .ok()?;
            let info: crate::api::VersionInfo = res.error_for_status().ok()?.json().await.ok()?;
            Some(
                info.request_encodings
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case("gzip")),
            )
        };
        match asked.await {
            Some(answer) => *self.takes_gzip.get_or_init(|| async { answer }).await,
            None => false,
        }
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let builder = crate::http_client::client()
            .request(method, format!("{}{path}", self.base_url));
        match (self.token)() {
            Some(t) => builder.bearer_auth(t),
            None => builder,
        }
    }
}

/// `bytes`, gzipped.
fn gzip(bytes: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write as _;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?)
}

/// The body of a push, built once so the real client and the in-process test client
/// cannot describe the same push differently.
pub(crate) fn sync_body(instance_id: &str, epoch: u64, payload: &SyncPayload) -> serde_json::Value {
    serde_json::json!({
        "instance_id": instance_id,
        "epoch": epoch,
        "documents": payload.documents,
        "readouts": payload.readouts,
        "readout_origins": payload.readout_origins,
        "deleted_readouts": payload.deleted_readouts,
        "outcomes": payload.outcomes,
        "session_id": payload.position.as_ref().map(|p| &p.session_id),
        "through_seq": payload.position.as_ref().map(|p| p.seq),
    })
}

/// Turns a non-success response into an error carrying the server's own words.
///
/// The bodies matter here: a 409 says *why* the claim was refused, and swallowing it
/// would turn "another machine is running this event" into "request failed".
async fn ok_or_message(response: reqwest::Response, what: &str) -> Result<reqwest::Response> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    anyhow::bail!("{what} failed ({status}): {body}")
}

/// A request sent the way [`HttpCloud::send`] sends it: the WebSocket first, HTTP behind it.
trait Via {
    fn via(self, cloud: &HttpCloud) -> impl std::future::Future<Output = Result<reqwest::Response>> + Send;
}

impl Via for reqwest::RequestBuilder {
    async fn via(self, cloud: &HttpCloud) -> Result<reqwest::Response> {
        cloud.send(self).await
    }
}

impl CloudApi for HttpCloud {
    async fn upload_stats(&self, event_id: &str, body: &crate::api::MachineStatsUpload) -> Result<()> {
        let path = crate::api::EVENT_MACHINE_STATS_PATH.replace("{id}", event_id);
        let res = self.request(reqwest::Method::POST, &path).json(body).via(self).await?;
        ok_or_message(res, "sending this machine's figures").await?;
        Ok(())
    }

    async fn state(&self, event_id: &str) -> Result<MasterState> {
        let res = self
            .request(
                reqwest::Method::GET,
                &format!("/api/events/{event_id}/master"),
            )
            .via(self)
            .await?;
        Ok(ok_or_message(res, "asking who is running the event")
            .await?
            .json()
            .await?)
    }

    async fn claim(&self, event_id: &str, request: &ClaimRequest) -> Result<ClaimOutcome> {
        let res = self
            .request(
                reqwest::Method::PUT,
                &format!("/api/events/{event_id}/master"),
            )
            .json(request)
            .via(self)
            .await?;
        // 409 is the cloud saying another machine holds the event — the one refusal that
        // is an answer rather than a fault, and the reason it is read before the general
        // error path.
        if res.status() == reqwest::StatusCode::CONFLICT {
            let body: serde_json::Value = res.json().await.unwrap_or_default();
            let why = body["error"]
                .as_str()
                .unwrap_or("another machine is running this event")
                .to_owned();
            return Ok(ClaimOutcome::Refused(why));
        }
        Ok(ClaimOutcome::Held(
            ok_or_message(res, "claiming the event")
                .await?
                .json()
                .await?,
        ))
    }

    async fn pending(
        &self,
        event_id: &str,
        instance_id: &str,
        epoch: u64,
    ) -> Result<Vec<ChangeIntent>> {
        let res = self
            .request(
                reqwest::Method::GET,
                &format!("/api/events/{event_id}/queue?pending=true&instance_id={instance_id}&epoch={epoch}"),
            )
            .via(self)
            .await?;
        Ok(ok_or_message(res, "collecting queued changes")
            .await?
            .json()
            .await?)
    }

    async fn pending_waiting(
        &self,
        event_id: &str,
        instance_id: &str,
        epoch: u64,
        wait: u64,
    ) -> Result<Vec<ChangeIntent>> {
        let res = self
            .request(
                reqwest::Method::GET,
                &format!(
                    "/api/events/{event_id}/queue?pending=true&instance_id={instance_id}&epoch={epoch}&wait={wait}"
                ),
            )
            // Longer than the wait, or the client gives up on the answer it asked to be held.
            .timeout(std::time::Duration::from_secs(wait + 15))
            .via(self)
            .await?;
        Ok(ok_or_message(res, "collecting queued changes")
            .await?
            .json()
            .await?)
    }

    async fn sync(
        &self,
        event_id: &str,
        instance_id: &str,
        epoch: u64,
        payload: &SyncPayload,
    ) -> Result<SyncAck> {
        #[derive(Deserialize)]
        struct Response {
            written: usize,
            #[serde(default)]
            acknowledged: Option<crate::replication::LogPosition>,
        }
        // Packed when it is worth it and the cloud can unpack it: this is the request that
        // carries a race's card reads up from the finish, on whatever uplink the venue has.
        let body = serde_json::to_vec(&sync_body(instance_id, epoch, payload))?;
        let request = self
            .request(
                reqwest::Method::POST,
                &format!("/api/events/{event_id}/master/sync"),
            )
            .header(reqwest::header::CONTENT_TYPE, "application/json");
        let request = if body.len() >= GZIP_FROM_BYTES && self.takes_gzip().await {
            request
                .header(reqwest::header::CONTENT_ENCODING, "gzip")
                .body(gzip(&body)?)
        } else {
            request.body(body)
        };
        let res = request.via(self).await?;
        let parsed: Response = ok_or_message(res, "sending changes up")
            .await?
            .json()
            .await?;
        Ok(SyncAck {
            written: parsed.written,
            acknowledged: parsed.acknowledged,
        })
    }

    async fn export(&self, event_id: &str) -> Result<serde_json::Value> {
        let res = self
            .request(
                reqwest::Method::GET,
                &format!("/api/events/{event_id}/export"),
            )
            .via(self)
            .await?;
        Ok(ok_or_message(res, "fetching the event from the cloud")
            .await?
            .json()
            .await?)
    }

    async fn transfer(
        &self,
        event_id: &str,
        from_instance_id: &str,
        to: &ClaimRequest,
    ) -> Result<MasterState> {
        let res = self
            .request(
                reqwest::Method::POST,
                &format!("/api/events/{event_id}/master/transfer"),
            )
            .json(&serde_json::json!({
                "from_instance_id": from_instance_id,
                "instance_id": to.instance_id,
                "instance_name": to.instance_name,
                "lan_url": to.lan_url,
            }))
            .via(self)
            .await?;
        Ok(ok_or_message(res, "handing the event on")
            .await?
            .json()
            .await?)
    }

    async fn borrowed(&self, event_id: &str, instance_id: &str, epoch: u64) -> Result<MasterState> {
        let res = self
            .request(
                reqwest::Method::POST,
                &format!("/api/events/{event_id}/master/borrowed"),
            )
            .json(&serde_json::json!({ "instance_id": instance_id, "epoch": epoch }))
            .via(self)
            .await?;
        Ok(ok_or_message(res, "starting to run the race")
            .await?
            .json()
            .await?)
    }

    async fn release(&self, event_id: &str, instance_id: &str) -> Result<MasterState> {
        let res = self
            .request(
                reqwest::Method::DELETE,
                &format!("/api/events/{event_id}/master?instance_id={instance_id}"),
            )
            .via(self)
            .await?;
        Ok(ok_or_message(res, "giving the race back")
            .await?
            .json()
            .await?)
    }

    async fn submit(&self, event_id: &str, intent: &serde_json::Value) -> Result<ChangeIntent> {
        let res = self
            .request(
                reqwest::Method::POST,
                &format!("/api/events/{event_id}/queue"),
            )
            .json(intent)
            .via(self)
            .await?;
        Ok(ok_or_message(res, "handing on card reads")
            .await?
            .json()
            .await?)
    }

    async fn document(&self, event_id: &str) -> Result<Event> {
        let res = self
            .request(
                reqwest::Method::GET,
                &format!("/api/events/{event_id}/document"),
            )
            .via(self)
            .await?;
        Ok(ok_or_message(res, "reading the event document")
            .await?
            .json()
            .await?)
    }

    async fn org_roles(&self, event_id: &str) -> Result<Vec<crate::hosted_roles::HostedRole>> {
        let res = self
            .request(
                reqwest::Method::GET,
                &format!("/api/events/{event_id}/{}", crate::hosted_roles::ORG_ROLES_SUFFIX),
            )
            .via(self)
            .await?;
        // A cloud from before this has no such route: nothing to keep, not a failed pass.
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        Ok(ok_or_message(res, "reading the race's organisation members").await?.json().await?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::audit::Actor;
    use crate::master_http::tests::{entry_intent, ready_event, req, services_named};
    use crate::{EVENTS_NAMESPACE, Services};

    use axum::http::StatusCode;
    use serde_json::json;
    use std::sync::Arc;

    /// [`CloudApi`] against a real cloud router in this process.
    ///
    /// Not a hand-written fake of the four calls: it drives the actual handlers, so a
    /// change to what the cloud accepts or answers breaks these tests rather than being
    /// papered over by a stub that still agrees with the agent.
    pub(crate) struct RouterCloud {
        pub(crate) cloud: Arc<Services>,
        /// The person the machine is acting as — a real token, verified like any other.
        pub(crate) uid: String,
    }

    impl RouterCloud {
        async fn call<T: serde::de::DeserializeOwned>(
            &self,
            method: &str,
            uri: &str,
            body: Option<serde_json::Value>,
            what: &str,
        ) -> Result<T> {
            let (status, value) = req(&self.cloud, method, uri, Some(&self.uid), body).await;
            if !status.is_success() {
                anyhow::bail!("{what} failed ({status}): {value}");
            }
            Ok(serde_json::from_value(value)?)
        }
    }

    impl CloudApi for RouterCloud {
        async fn state(&self, event_id: &str) -> Result<MasterState> {
            self.call(
                "GET",
                &format!("/api/events/{event_id}/master"),
                None,
                "asking who is running the event",
            )
            .await
        }

        async fn claim(&self, event_id: &str, request: &ClaimRequest) -> Result<ClaimOutcome> {
            let (status, value) = req(
                &self.cloud,
                "PUT",
                &format!("/api/events/{event_id}/master"),
                Some(&self.uid),
                Some(serde_json::to_value(request)?),
            )
            .await;
            match status {
                StatusCode::CONFLICT => Ok(ClaimOutcome::Refused(
                    value["error"].as_str().unwrap_or("refused").to_owned(),
                )),
                s if s.is_success() => Ok(ClaimOutcome::Held(serde_json::from_value(value)?)),
                s => anyhow::bail!("claiming the event failed ({s}): {value}"),
            }
        }

        async fn pending(
            &self,
            event_id: &str,
            instance_id: &str,
            epoch: u64,
        ) -> Result<Vec<ChangeIntent>> {
            self.call(
                "GET",
                &format!("/api/events/{event_id}/queue?pending=true&instance_id={instance_id}&epoch={epoch}"),
                None,
                "collecting queued changes",
            )
            .await
        }

        async fn sync(
            &self,
            event_id: &str,
            instance_id: &str,
            epoch: u64,
            payload: &SyncPayload,
        ) -> Result<SyncAck> {
            let body = sync_body(instance_id, epoch, payload);
            let response: serde_json::Value = self
                .call(
                    "POST",
                    &format!("/api/events/{event_id}/master/sync"),
                    Some(body),
                    "sending changes up",
                )
                .await?;
            Ok(SyncAck {
                written: response["written"].as_u64().unwrap_or_default() as usize,
                acknowledged: serde_json::from_value(response["acknowledged"].clone())
                    .ok()
                    .flatten(),
            })
        }

        async fn export(&self, event_id: &str) -> Result<serde_json::Value> {
            self.call(
                "GET",
                &format!("/api/events/{event_id}/export"),
                None,
                "fetching the event from the cloud",
            )
            .await
        }

        async fn transfer(
            &self,
            event_id: &str,
            from_instance_id: &str,
            to: &ClaimRequest,
        ) -> Result<MasterState> {
            self.call(
                "POST",
                &format!("/api/events/{event_id}/master/transfer"),
                Some(json!({
                    "from_instance_id": from_instance_id,
                    "instance_id": to.instance_id,
                    "instance_name": to.instance_name,
                    "lan_url": to.lan_url,
                })),
                "handing the event on",
            )
            .await
        }

        async fn borrowed(
            &self,
            event_id: &str,
            instance_id: &str,
            epoch: u64,
        ) -> Result<MasterState> {
            self.call(
                "POST",
                &format!("/api/events/{event_id}/master/borrowed"),
                Some(json!({ "instance_id": instance_id, "epoch": epoch })),
                "starting to run the race",
            )
            .await
        }

        async fn release(&self, event_id: &str, instance_id: &str) -> Result<MasterState> {
            self.call(
                "DELETE",
                &format!("/api/events/{event_id}/master?instance_id={instance_id}"),
                None,
                "giving the race back",
            )
            .await
        }

        async fn submit(&self, event_id: &str, intent: &serde_json::Value) -> Result<ChangeIntent> {
            self.call(
                "POST",
                &format!("/api/events/{event_id}/queue"),
                Some(intent.clone()),
                "handing on card reads",
            )
            .await
        }

        async fn document(&self, event_id: &str) -> Result<Event> {
            self.call(
                "GET",
                &format!("/api/events/{event_id}/document"),
                None,
                "reading the event document",
            )
            .await
        }
    }

    fn identity(instance: &str) -> AgentIdentity {
        AgentIdentity {
            instance_id: instance.to_owned(),
            instance_name: format!("{instance} at the finish"),
            lan_url: Some("http://192.168.1.44:1421".to_owned()),
        }
    }

    /// A machine's own store, carrying the event it is about to run.
    ///
    /// Without the event record its writes have nothing to attribute to. In production it
    /// arrives by syncing down from the cloud; here it is placed directly, since what is
    /// under test is what happens *after* a machine is ready. The format needs no placing:
    /// it is in the binary.
    async fn machine_holding(
        event: &crate::Event,
        instance: &str,
    ) -> (Arc<Services>, tempfile::TempDir) {
        let (services, dir) = services_named(instance);
        services
            .events
            .core()
            .set(
                EVENTS_NAMESPACE,
                &event.id,
                event,
                Actor::system().context("test_seed"),
            )
            .await
            .unwrap();
        (services, dir)
    }

    /// The cloud, an event on it owned by `alice`, and that event's record.
    async fn cloud_with_event() -> (Arc<Services>, crate::Event, tempfile::TempDir) {
        let (cloud, dir) = services_named("cloud");
        let eid = ready_event(&cloud).await;
        let event = cloud.events.get(&eid).await.unwrap().unwrap();
        (cloud, event, dir)
    }

    /// What a client reading the cloud sees in a collection.
    async fn cloud_docs(
        cloud: &Arc<Services>,
        event: &crate::Event,
        collection: &str,
    ) -> Vec<serde_json::Value> {
        let (status, docs) = req(
            cloud,
            "GET",
            &format!(
                "/api/events/{}/plugins/multiday/data/{collection}",
                event.id
            ),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {docs}");
        docs.as_array().cloned().unwrap_or_default()
    }

    #[tokio::test]
    async fn a_tick_applies_what_the_cloud_queued_and_the_submitter_can_see_it() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;

        // A remote client queues an entry: it cannot reach the finish laptop, so the
        // cloud holds the change until that laptop comes and gets it.
        let (status, _) = req(
            &cloud,
            "POST",
            &format!("/api/events/{}/queue", event.id),
            Some("alice"),
            Some(entry_intent("i-1", "Anna")),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);

        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        assert_eq!(agent.claim(&master, &event).await.unwrap(), 1);

        let report = agent.tick(&master, &event).await.unwrap();
        assert_eq!(report.epoch, Some(1));
        assert_eq!(report.collected, 1);
        assert_eq!(report.applied, 1);
        assert_eq!(report.rejected, 0);
        assert_eq!(report.pushed, 1, "the applied document is mirrored up");
        assert!(!report.lost);

        // Applied on the machine actually running the race...
        let local = crate::format_host::data_namespace(&event.slug, "multiday", "competitors");
        let held = master
            .events
            .core()
            .get_by_prefix::<serde_json::Value>(&local, "", "$")
            .await
            .unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].1["name"], "Anna");

        // ...and visible to the person who submitted it, who reads the cloud. Without the
        // push they would be told "applied" and still not find their entry.
        let docs = cloud_docs(&cloud, &event, "competitors").await;
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0]["name"], "Anna");

        let (_, receipt) = req(
            &cloud,
            "GET",
            &format!("/api/events/{}/queue/i-1", event.id),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(receipt["status"], "applied");
        assert_eq!(receipt["applied_epoch"], 1);

        // A second tick has nothing to collect and nothing new to write.
        let quiet = agent.tick(&master, &event).await.unwrap();
        assert_eq!(quiet.collected, 0);
        assert_eq!(quiet.pushed, 0, "an unchanged document is not rewritten");
    }

    #[tokio::test]
    async fn a_machine_taken_off_the_race_stops_writing_and_says_so() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();

        // The owner moves the race to another machine while this one is mid-tick-cycle.
        let (status, _) = req(
            &cloud,
            "POST",
            &format!("/api/events/{}/master/transfer", event.id),
            Some("alice"),
            Some(json!({ "instance_id": "laptop-b", "force": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Losing the race is an outcome, not an error: a machine that keeps ticking is
        // the one that notices if it gets the race back.
        let report = agent.tick(&master, &event).await.unwrap();
        assert!(report.lost);
        assert_eq!(report.epoch, None);
        assert_eq!(report.collected, 0);
        assert_eq!(agent.epoch(), None);
        // And it can say why, in words the person watching this machine can read.
        assert!(
            report
                .lost_because
                .as_deref()
                .is_some_and(|w| w.contains("laptop-b")),
            "got {:?}",
            report.lost_because
        );

        // Asking it to start again is refused out loud — that one is somebody pressing a
        // button, not a background heartbeat.
        let err = agent
            .claim(&master, &event)
            .await
            .expect_err("laptop-b has it");
        assert!(
            err.to_string().contains("already running this event"),
            "got {err}"
        );

        // And it has not pushed anything on the way out.
        assert!(cloud_docs(&cloud, &event, "competitors").await.is_empty());
    }

    #[tokio::test]
    async fn handing_the_race_on_sends_up_what_only_this_machine_had() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();

        // A client on the venue's network writes straight to the master, so this document
        // exists nowhere else until the next push.
        crate::plugin_http::write_doc(
            &master,
            &event,
            "multiday",
            "competitors",
            None,
            json!({ "name": "Béla", "category_id": "cat-1" }),
            None,
            &Actor::user("alice"),
        )
        .await
        .expect("a client on the venue network writes straight to the master");
        assert!(cloud_docs(&cloud, &event, "competitors").await.is_empty());

        agent
            .transfer_to(&master, &event, &identity("laptop-b"))
            .await
            .unwrap();

        // The handoff pushed first, deliberately: after it this machine is fenced out and
        // anything it had not sent would be stranded on it.
        let docs = cloud_docs(&cloud, &event, "competitors").await;
        assert_eq!(docs.len(), 1, "got {docs:?}");
        assert_eq!(docs[0]["name"], "Béla");

        // It knows it is no longer in charge, and the cloud agrees.
        assert_eq!(agent.epoch(), None);
        let (_, state) = req(
            &cloud,
            "GET",
            &format!("/api/events/{}/master", event.id),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(state["master"]["instance_id"], "laptop-b");
        assert_eq!(state["master"]["epoch"], 2);

        // A machine that has handed the race on cannot hand it on again.
        let err = agent
            .transfer_to(&master, &event, &identity("laptop-c"))
            .await
            .expect_err("not ours to give");
        assert!(
            err.to_string().contains("not running that event"),
            "got {err}"
        );
    }
    #[tokio::test]
    async fn the_cloud_acknowledges_the_push_and_the_log_is_kept_only_until_it_does() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();

        crate::plugin_http::write_doc(
            &master,
            &event,
            "multiday",
            "competitors",
            None,
            json!({ "name": "Béla", "category_id": "cat-1" }),
            None,
            &Actor::user("alice"),
        )
        .await
        .unwrap();

        let session = master
            .master
            .live_session(&event.slug)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(session.last_seq, 1, "the write was logged for followers");

        let report = agent.tick(&master, &event).await.unwrap();
        assert_eq!(report.pushed, 1);
        // The cloud is a follower of this machine, on its own and not among the apps.
        let roll = master.followers.roll(&event.slug).await.unwrap();
        assert!(roll.apps.is_empty());
        let cloud_follower = roll.cloud.expect("the cloud acknowledged the push");
        assert_eq!(cloud_follower.cursor.as_ref().unwrap().seq, 1);
        assert_eq!(report.cloud_behind, Some(0));

        // And what it has confirmed is no longer worth keeping: nobody can ask for it.
        assert_eq!(report.pruned, 1);
        let at_start = crate::replication::LogPosition {
            session_id: session.id.clone(),
            seq: 0,
        };
        let page = master
            .log
            .read(&event.slug, &session.id, Some(&at_start), 100)
            .await
            .unwrap();
        assert!(page.entries.is_empty());
        assert_eq!(page.last_seq, 1, "the position it reached is still known");
    }

    /// A competitor, so a push has something to carry.
    async fn enter(services: &Services, event: &Event, name: &str) {
        crate::plugin_http::write_doc(
            services,
            event,
            "multiday",
            "competitors",
            None,
            json!({ "name": name, "category_id": "cat-1" }),
            None,
            &Actor::user("alice"),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_push_after_an_acknowledgement_carries_only_what_changed() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();

        enter(&master, &event, "Béla").await;
        agent.tick(&master, &event).await.unwrap();

        // Two more, after the cloud has said how far it got.
        enter(&master, &event, "Csaba").await;
        enter(&master, &event, "Dóra").await;

        let payload = agent
            .collect_local(&master, &event.slug, Vec::new())
            .await
            .unwrap();
        assert_eq!(
            payload.documents.len(),
            2,
            "only the two entered since the acknowledgement, not the whole start list"
        );
        let session = master
            .master
            .live_session(&event.slug)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(payload.position.as_ref().unwrap().seq, session.last_seq);
    }

    #[tokio::test]
    async fn the_same_competitor_edited_twice_travels_once() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();
        enter(&master, &event, "Béla").await;
        agent.tick(&master, &event).await.unwrap();

        // One person, corrected. The log holds both writes; the push holds the later one.
        let id = crate::plugin_http::write_doc(
            &master,
            &event,
            "multiday",
            "competitors",
            None,
            json!({ "name": "Csba", "category_id": "cat-1" }),
            None,
            &Actor::user("alice"),
        )
        .await
        .unwrap();
        let doc_id = id
            .doc
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_owned();
        crate::plugin_http::write_doc(
            &master,
            &event,
            "multiday",
            "competitors",
            Some(doc_id),
            json!({ "name": "Csaba", "category_id": "cat-1" }),
            None,
            &Actor::user("alice"),
        )
        .await
        .unwrap();

        let payload = agent
            .collect_local(&master, &event.slug, Vec::new())
            .await
            .unwrap();
        assert_eq!(payload.documents.len(), 1, "one document, not one per edit");
        assert_eq!(payload.documents[0].doc.as_ref().unwrap()["name"], "Csaba");
    }

    #[tokio::test]
    async fn a_cloud_that_has_acknowledged_nothing_is_sent_everything() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();
        enter(&master, &event, "Béla").await;
        enter(&master, &event, "Csaba").await;

        // Nothing has been pushed, so there is no cursor to be incremental against. The
        // whole of every collection goes, which is what stops a fresh cloud copy being
        // handed only today's changes on top of nothing.
        let payload = agent
            .collect_local(&master, &event.slug, Vec::new())
            .await
            .unwrap();
        // The two entries and the first stage the event was created with.
        assert_eq!(payload.documents.len(), 3);
    }

    #[tokio::test]
    async fn a_follower_that_has_stored_nothing_keeps_the_log_from_being_dropped() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();

        // A laptop on the venue network has asked for the log and not come back yet.
        master
            .followers
            .seen(
                &event.slug,
                crate::follower::FollowerKind::App,
                "laptop-b",
                "results laptop",
            )
            .await
            .unwrap();

        crate::plugin_http::write_doc(
            &master,
            &event,
            "multiday",
            "competitors",
            None,
            json!({ "name": "Béla", "category_id": "cat-1" }),
            None,
            &Actor::user("alice"),
        )
        .await
        .unwrap();

        let report = agent.tick(&master, &event).await.unwrap();
        // Dropping entries the cloud has confirmed would leave laptop-b with a gap it
        // could never detect, so nothing goes until it says where it has got to.
        assert_eq!(report.pruned, 0);
        let session = master
            .master
            .live_session(&event.slug)
            .await
            .unwrap()
            .unwrap();
        let at_start = crate::replication::LogPosition {
            session_id: session.id.clone(),
            seq: 0,
        };
        let page = master
            .log
            .read(&event.slug, &session.id, Some(&at_start), 100)
            .await
            .unwrap();
        assert_eq!(page.entries.len(), 1);
    }

    #[tokio::test]
    async fn taking_an_unmastered_race_starts_from_what_the_cloud_holds() {
        let (cloud, event, _cd) = cloud_with_event().await;
        // Entries made in the web interface, before anybody thought about race day. This
        // is the ordinary case: a club enters its competitors during the week.
        let (status, _) = req(
            &cloud,
            "POST",
            &format!("/api/events/{}/plugins/multiday/data/competitors", event.id),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": "cat-1" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        // A machine that has joined the event and holds nothing else — which is all
        // joining brings.
        let (master, _md) = machine_holding(&event, "laptop-a").await;
        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();
        agent.tick(&master, &event).await.unwrap();

        let held = crate::format_host::data_namespace(&event.slug, "multiday", "competitors");
        let docs = master
            .events
            .core()
            .get_by_prefix::<serde_json::Value>(&held, "", "$")
            .await
            .unwrap();
        assert_eq!(docs.len(), 1, "the race arrived with the claim");
        assert_eq!(docs[0].1["name"], "Anna");

        // And only once: the copy is what ends `Lending`, and a borrowed race is never
        // copied down again, so a second pass does not fetch the lot every ten seconds.
        let local = master.master.live(&event.slug).await.unwrap().unwrap();
        assert_eq!(local.phase, LeasePhase::Borrowed);
        let report = agent.tick(&master, &event).await.unwrap();
        assert!(!report.lending);
    }

    #[tokio::test]
    async fn what_this_machine_holds_is_kept_and_what_it_never_saw_is_recovered() {
        let (cloud, event, _cd) = cloud_with_event().await;
        let (master, _md) = machine_holding(&event, "laptop-a").await;

        // This machine has been running the race and is re-claiming after a restart. Its
        // copy is the fresher one; the cloud's is at best a few seconds behind.
        let ns = crate::format_host::data_namespace(&event.slug, "multiday", "competitors");
        master
            .events
            .core()
            .set(
                &ns,
                "local-1",
                &json!({ "id": "local-1", "name": "Bea" }),
                Actor::system().context("test"),
            )
            .await
            .unwrap();
        let (status, _) = req(
            &cloud,
            "POST",
            &format!("/api/events/{}/plugins/multiday/data/competitors", event.id),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": "cat-1" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let mut agent = MasterAgent::new(
            RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            identity("laptop-a"),
        );
        agent.claim(&master, &event).await.unwrap();
        agent.tick(&master, &event).await.unwrap();

        let docs = master
            .events
            .core()
            .get_by_prefix::<serde_json::Value>(&ns, "", "$")
            .await
            .unwrap();
        // Two things, and they are different things.
        //
        // Bea is *this machine's* copy and is untouched: the local one is the fresher of
        // the two and the cloud may never write over it. Anna exists only in the cloud —
        // she was entered somewhere else and reached it — and is taken, because a
        // competitor this machine has never seen is not a stale copy of anything. Under the
        // older all-or-nothing rule she was dropped, and a laptop that was briefly off the
        // network and then picked the race up took the whole race down to what it happened
        // to be holding.
        assert_eq!(
            docs.len(),
            2,
            "what the cloud had and this machine did not should arrive"
        );
        let names: Vec<&str> = docs
            .iter()
            .filter_map(|(_, d)| d["name"].as_str())
            .collect();
        assert!(
            names.contains(&"Bea"),
            "this machine's own copy must survive: {names:?}"
        );
        assert!(
            names.contains(&"Anna"),
            "and what only the cloud held must arrive: {names:?}"
        );
        let bea = docs
            .iter()
            .find(|(id, _)| id == "local-1")
            .expect("Bea is still under her id");
        assert_eq!(bea.1["name"], "Bea", "Bea was written over");
    }
}
