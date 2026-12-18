//! Changes waiting for the machine that is running the event.
//!
//! While an event is mastered, its race data has exactly one writer: the app holding the
//! claim. Everyone else — the web interface, a phone at the start, a second laptop —
//! submits an *intent* instead of writing, and the master applies it.
//!
//! # One queue, two ways to reach it
//!
//! A client on the venue's network can post an intent straight to the master's own
//! server; a client on the far side of the internet posts it to steel_online, and the
//! master collects it next time it polls. Both are the same endpoint on the same code,
//! because steel_app and steel_online are the same [`crate::http`] router — so the only
//! difference is which host it went to.
//!
//! That is what makes verification uniform. Whichever route a change took, the client
//! holds one id and asks "has this been applied yet?", and the answer comes back in the
//! same shape. There is no separate story for LAN clients to get wrong.
//!
//! # The id is the client's, on purpose
//!
//! An intent is keyed by an id the *submitter* generates. That makes submission
//! idempotent: a client that loses its connection mid-request, retries, and lands on a
//! different transport does not enter its change twice. It is also the receipt — the
//! client knows what to ask about before the server has said anything.
//!
//! Without this, the interesting failure is unavoidable: a competitor is entered, the
//! response is lost, the operator retries, and the start list has them in it twice.
//!
//! # Applied means applied by the master
//!
//! [`IntentStatus::Applied`] is set by the master, carrying the epoch it held when it
//! applied it. A client that sees `applied` knows its change is in the authoritative
//! copy — not merely that a server accepted the request. That distinction is the whole
//! point of asking.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::audit::Actor;

/// Suffix appended to an event's slug to form its queue namespace.
pub const QUEUE_SUFFIX: &str = "queue";

/// The namespace holding one event's queued intents.
pub fn queue_namespace(event_slug: &str) -> String {
    format!("{event_slug}:{QUEUE_SUFFIX}")
}

/// What a client wants done to the event's race data.
///
/// A closed set mirroring the write routes a client would otherwise have called
/// directly, so the master replays an intent through exactly the same code path — the
/// plugin's `validate` runs, the write is audited, and nothing reaches storage by a
/// route that skipped a check. An open-ended "run this operation" would be a way to ask
/// the master to do something the submitter could not have done themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IntentOp {
    /// Create a document in one of a plugin's collections.
    PluginCreate {
        plugin_id: String,
        collection: String,
        doc: serde_json::Value,
    },
    /// Replace a document in one of a plugin's collections.
    PluginUpdate {
        plugin_id: String,
        collection: String,
        doc_id: String,
        doc: serde_json::Value,
        /// The document as the submitter last saw it.
        ///
        /// What makes a concurrent edit detectable rather than silently overwritten: with
        /// it the master can tell "they changed the name, I changed the start time" from
        /// "we both changed the start time". Optional, because a client that does not send
        /// one is doing what every client did before — and gets told so on its receipt.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<serde_json::Value>,
    },
    PluginDelete {
        plugin_id: String,
        collection: String,
        doc_id: String,
        /// The document as the submitter last saw it. A deletion is not mergeable, so
        /// this only answers one question: has anybody touched it since?
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<serde_json::Value>,
    },
    /// Hand SI card readouts to the master.
    ReadoutSync {
        readouts: Vec<crate::readout::SiReadout>,
    },
    /// Say whose run a card read was — the finish's dialog, for a race another machine is
    /// running. `competitor_id` `null` detaches it from everybody; `stage_id` absent leaves
    /// its round alone, empty clears it (the direct route's `AssignRequest`).
    ReadoutAssign {
        readout_id: String,
        #[serde(default)]
        competitor_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stage_id: Option<String>,
    },
    /// Whether a card read is the one its run's result comes from; `null` hands the
    /// question back to the round.
    ReadoutDecide {
        readout_id: String,
        #[serde(default)]
        in_results: Option<bool>,
    },
    /// A start or finish given by hand on a card read; `timestamp` `null` takes it away.
    ReadoutPunch {
        readout_id: String,
        control: String,
        #[serde(default)]
        timestamp: Option<crate::readout::PunchTime>,
    },
    /// Delete a card read. A manager's act, as the direct route is.
    ReadoutDelete { readout_id: String },
    /// Bulk work — a draw, invented entries, a selection removed — carried out by the
    /// machine running the race against its own current data, as one operation. What a
    /// client far away sends instead of the hundreds of documents it would have computed
    /// from a copy that may be minutes old.
    Job {
        request: crate::jobs_http::JobRequest,
    },
}

impl IntentOp {
    /// The plugin this intent touches, when it touches one.
    pub fn plugin_id(&self) -> Option<&str> {
        match self {
            IntentOp::PluginCreate { plugin_id, .. }
            | IntentOp::PluginUpdate { plugin_id, .. }
            | IntentOp::PluginDelete { plugin_id, .. } => Some(plugin_id),
            IntentOp::Job { request } => Some(request.plugin_id()),
            IntentOp::ReadoutSync { .. }
            | IntentOp::ReadoutAssign { .. }
            | IntentOp::ReadoutDecide { .. }
            | IntentOp::ReadoutPunch { .. }
            | IntentOp::ReadoutDelete { .. } => None,
        }
    }

    /// The collection this intent writes to, when it writes to one.
    pub fn collection(&self) -> Option<&str> {
        match self {
            IntentOp::PluginCreate { collection, .. }
            | IntentOp::PluginUpdate { collection, .. }
            | IntentOp::PluginDelete { collection, .. } => Some(collection),
            IntentOp::ReadoutSync { .. }
            | IntentOp::ReadoutAssign { .. }
            | IntentOp::ReadoutDecide { .. }
            | IntentOp::ReadoutPunch { .. }
            | IntentOp::ReadoutDelete { .. }
            | IntentOp::Job { .. } => None,
        }
    }

    /// The document this intent addresses, where it names one.
    pub fn doc_id(&self) -> Option<&str> {
        match self {
            IntentOp::PluginUpdate { doc_id, .. } | IntentOp::PluginDelete { doc_id, .. } => {
                Some(doc_id)
            }
            IntentOp::PluginCreate { .. }
            | IntentOp::ReadoutSync { .. }
            | IntentOp::ReadoutAssign { .. }
            | IntentOp::ReadoutDecide { .. }
            | IntentOp::ReadoutPunch { .. }
            | IntentOp::ReadoutDelete { .. }
            | IntentOp::Job { .. } => None,
        }
    }

    /// Whether this is a delete, which is governed by a different capability than a write.
    pub fn is_delete(&self) -> bool {
        matches!(self, IntentOp::PluginDelete { .. })
    }

    /// The document a create brings into being, by the id its author gave it.
    pub fn created_id(&self) -> Option<&str> {
        match self {
            IntentOp::PluginCreate { doc, .. } => doc.get("id").and_then(|v| v.as_str()),
            _ => None,
        }
    }

    /// `(plugin, collection, id)` of the document this writes, created or addressed.
    pub fn target(&self) -> Option<(&str, &str, &str)> {
        Some((self.plugin_id()?, self.collection()?, self.created_id().or(self.doc_id())?))
    }
}

/// How a refusal for a refused dependency starts, followed by `: <that change's id>`. The
/// interface recognises it to name the earlier change instead of showing the words.
pub const DEPENDS_ON_REFUSED: &str = "depends on a refused change";

/// The refusal text for a change whose create `create_id` was refused or withdrawn.
pub fn depends_on_refused(create_id: &str) -> String {
    format!("{DEPENDS_ON_REFUSED}: {create_id}")
}

/// The create an edit or delete needs, when that create was refused or withdrawn and no
/// other create of the same document is in or still on its way.
///
/// A retry of the refused create (`retry_of`) is a create of the same id, so one still
/// waiting keeps the edit waiting with it rather than refusing it.
/// `docs/BORROWING_MASTER.md`, *Identity of what does not exist yet*.
pub fn refused_create<'a>(intents: &'a [ChangeIntent], op: &IntentOp) -> Option<&'a ChangeIntent> {
    if !matches!(op, IntentOp::PluginUpdate { .. } | IntentOp::PluginDelete { .. }) {
        return None;
    }
    let target = op.target()?;
    let creates: Vec<&ChangeIntent> = intents
        .iter()
        .filter(|i| i.op.created_id().is_some() && i.op.target() == Some(target))
        .collect();
    if creates.iter().any(|i| i.is_pending() || i.status.is_in() || i.status.needs_a_decision()) {
        return None;
    }
    creates
        .into_iter()
        .filter(|i| matches!(i.status, IntentStatus::Rejected | IntentStatus::Withdrawn))
        .max_by(|a, b| a.submitted_at.cmp(&b.submitted_at))
}

/// Where an intent has got to — and, once it is not pending, what was decided.
///
/// Four terminal answers rather than two, because "it did not simply apply" covers three
/// very different things and a submitter needs to be told which: their change went in on
/// top of somebody else's, it was refused, or nobody can apply it until a person says
/// which version is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentStatus {
    /// Accepted and waiting for the master to collect it.
    #[default]
    Pending,
    /// The master applied it, and nothing had moved underneath it.
    Applied,
    /// Applied, combined with somebody else's edit to the same document. The change
    /// exists — and so does theirs, which is the part worth saying out loud.
    Merged,
    /// The master tried and the write was refused — usually the plugin's own
    /// `validate`. The reason is in [`ChangeIntent::error`].
    Rejected,
    /// Somebody changed the same fields at the same time, so nothing was written and a
    /// person has to say which version is right. See [`ChangeIntent::conflict`].
    Conflicted,
    /// Taken back by its submitter before the machine running the race collected it.
    Withdrawn,
}

impl IntentStatus {
    /// Whether this status means the change is in the event's data.
    pub fn is_in(&self) -> bool {
        matches!(self, IntentStatus::Applied | IntentStatus::Merged)
    }

    /// Whether this is waiting on a person rather than on a machine.
    pub fn needs_a_decision(&self) -> bool {
        *self == IntentStatus::Conflicted
    }
}

/// One queued change, and everything a client needs to follow it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeIntent {
    /// Client-generated. The idempotency key and the receipt; see the module docs.
    pub id: String,
    pub op: IntentOp,
    /// uid of whoever submitted it. The master applies it *as them*, so the audit trail
    /// names the person who asked rather than the machine that carried it out.
    pub submitted_by: String,
    /// The act it was submitted as — its id, label and the device it came from — which the
    /// master applies it under, so the history names what was done and on what, not only who.
    /// Absent on changes queued before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<crate::audit::Operation>,
    pub submitted_at: String,
    #[serde(default)]
    pub status: IntentStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_at: Option<String>,
    /// Epoch of the lease the master held when it applied this. Lets a client tell an
    /// change applied by the current master from one applied by a previous one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_epoch: Option<u64>,
    /// Where the change landed in the master's replication log.
    ///
    /// Turns "it was applied" into something comparable: a client that also follows the
    /// log knows whether the copy in front of it already contains its own change, rather
    /// than having to trust that a copy fetched afterwards is fresh enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_position: Option<crate::replication::LogPosition>,
    /// What the write produced — the stored document, for a create or update — so a
    /// client learns the assigned id without a second request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Both sides of a disagreement, when the status is `conflicted`. Carried on the
    /// receipt so the person who submitted the change can see what they are up against
    /// without another request — and so whoever settles it has the two versions in front
    /// of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<crate::merge::ConflictReport>,
    /// Who settled a conflict, and when. Absent on anything a machine decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<String>,
    /// What was decided, in words for the submitter: "kept the start time already
    /// entered", "your version was used".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    /// A person's answer, waiting for the master to act on it. Set when the decision was
    /// made somewhere that cannot write race data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_decision: Option<Decision>,
    /// When the machine running the race collected it from the cloud, and under which
    /// epoch. "The machine has it" — what tells a borrower that is offline from one that is
    /// busy, and what ends the chance to withdraw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collected_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collected_epoch: Option<u64>,
    /// The refused change this one sends again. A retry is a new change with its own
    /// receipt; this is what links the two attempts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<String>,
    /// When its submitter put a final answer away — a refusal they have read, say — so it
    /// leaves their list of changes still to deal with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed_at: Option<String>,
    /// The role its submitter held where it was submitted, stamped by that server. What a
    /// queued job is planned under on the machine running the race, whose copy of the
    /// membership may be older than the cloud's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_role: Option<crate::rbac::Role>,
}

impl ChangeIntent {
    /// Whether the master still has to do something about this.
    pub fn is_pending(&self) -> bool {
        self.status == IntentStatus::Pending
    }
}

/// Which version a person chose when they settled a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Take {
    /// The submitter's version, as they sent it. Their edit wins outright.
    Mine,
    /// What is already on the master. The submission is dropped, and the submitter is
    /// told so rather than left believing it went in.
    Theirs,
    /// The combination the master offered: everything that was not in dispute, with the
    /// master's value for the fields that were.
    Merged,
    /// A document the person typed themselves, because neither version was right.
    Edited,
}

/// A person's answer to a conflict, waiting for the machine that can act on it.
///
/// Recorded rather than applied when the answer arrives somewhere that is not the master
/// — a manager settling a conflict from the web interface is usually nowhere near the
/// venue. The master collects it on its next pass, exactly as it collects any other
/// queued change, so there is one path by which race data is written and it stays that
/// way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub take: Take,
    /// The document to write, for [`Take::Edited`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<serde_json::Value>,
    /// uid of whoever decided. The audit trail records the change against the original
    /// submitter; this records who settled the argument about it.
    pub by: String,
    pub at: String,
}

/// What the master reports back about one intent it has dealt with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntentOutcome {
    pub id: String,
    /// `Applied` or `Rejected`. Reporting `Pending` back is meaningless and refused.
    pub status: IntentStatus,
    #[serde(default)]
    pub result: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<String>,
    /// Where the master's own log recorded it, when it applied it.
    #[serde(default)]
    pub position: Option<crate::replication::LogPosition>,
    /// Both sides of the disagreement, when the status is `conflicted`.
    #[serde(default)]
    pub conflict: Option<crate::merge::ConflictReport>,
    /// What happened, in words the submitter can read.
    #[serde(default)]
    pub decision: Option<String>,
}

/// Reading and writing one event's queue.
pub struct ChangeQueue {
    core: Core,
}

impl ChangeQueue {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Records an intent, or returns the existing one with this id.
    ///
    /// Idempotent by id and deliberately *not* an error on a repeat: a client retrying
    /// after a lost response wants to be told where its change got to, not that it has
    /// already asked. Re-submitting an id that has already been applied returns the
    /// applied record untouched, so a retry can never re-apply the change.
    pub async fn submit(
        &self,
        event_slug: &str,
        id: &str,
        op: IntentOp,
        uid: &str,
        actor: &Actor,
    ) -> Result<ChangeIntent> {
        if id.trim().is_empty() {
            bail!("an intent needs an id, which is what makes retrying it safe");
        }
        if let Some(existing) = self.get(event_slug, id).await? {
            return Ok(existing);
        }

        let intent = ChangeIntent {
            id: id.to_owned(),
            op,
            submitted_by: uid.to_owned(),
            operation: actor.operation().cloned(),
            submitted_at: chrono::Utc::now().to_rfc3339(),
            status: IntentStatus::Pending,
            applied_at: None,
            applied_epoch: None,
            applied_position: None,
            result: None,
            error: None,
            conflict: None,
            decided_by: None,
            decided_at: None,
            decision: None,
            pending_decision: None,
            collected_at: None,
            collected_epoch: None,
            retry_of: None,
            dismissed_at: None,
            submitted_role: None,
        };
        self.store(event_slug, &intent, actor, "queue_submit").await?;
        Ok(intent)
    }

    /// [`submit`](Self::submit), saying which refused change this one sends again.
    pub async fn submit_retry(
        &self,
        event_slug: &str,
        id: &str,
        op: IntentOp,
        uid: &str,
        retry_of: Option<String>,
        actor: &Actor,
    ) -> Result<ChangeIntent> {
        self.submit_as(event_slug, id, op, uid, None, retry_of, actor).await
    }

    /// [`submit`](Self::submit), with the role the submitter holds here and the refusal it
    /// retries, when there is one. Neither is rewritten on a repeat of the same id.
    #[allow(clippy::too_many_arguments)]
    pub async fn submit_as(
        &self,
        event_slug: &str,
        id: &str,
        op: IntentOp,
        uid: &str,
        role: Option<crate::rbac::Role>,
        retry_of: Option<String>,
        actor: &Actor,
    ) -> Result<ChangeIntent> {
        let fresh = self.get(event_slug, id).await?.is_none();
        let mut intent = self.submit(event_slug, id, op, uid, actor).await?;
        if fresh && (retry_of.is_some() || role.is_some()) {
            intent.retry_of = retry_of;
            intent.submitted_role = role;
            self.store(event_slug, &intent, actor, "queue_submit").await?;
        }
        Ok(intent)
    }

    /// Stamps what a borrower is being handed: it has them now, and they can no longer be
    /// withdrawn. Stamped again under a later epoch when a new writer collects what a dead
    /// one never answered.
    pub async fn mark_collected(
        &self,
        event_slug: &str,
        intents: &mut [ChangeIntent],
        epoch: u64,
        actor: &Actor,
    ) -> Result<()> {
        let now = chrono::Utc::now().to_rfc3339();
        for intent in intents.iter_mut() {
            if intent.collected_epoch == Some(epoch) {
                continue;
            }
            intent.collected_at = Some(now.clone());
            intent.collected_epoch = Some(epoch);
            self.store(event_slug, intent, actor, "queue_collect").await?;
        }
        Ok(())
    }

    /// Takes a change back, for its submitter, while nothing has collected it.
    ///
    /// `Err` carries the change as it was found — collected, or already answered — so the
    /// person sees why, rather than a bare refusal.
    pub async fn withdraw(
        &self,
        event_slug: &str,
        id: &str,
        uid: &str,
        actor: &Actor,
    ) -> Result<std::result::Result<ChangeIntent, ChangeIntent>> {
        let Some(mut intent) = self.get(event_slug, id).await? else {
            bail!("no such change");
        };
        if intent.submitted_by != uid {
            bail!("only the person who made a change can take it back");
        }
        if intent.status == IntentStatus::Withdrawn {
            return Ok(Ok(intent));
        }
        if !intent.is_pending() || intent.collected_at.is_some() {
            return Ok(Err(intent));
        }
        intent.status = IntentStatus::Withdrawn;
        intent.decided_at = Some(chrono::Utc::now().to_rfc3339());
        intent.decided_by = Some(uid.to_owned());
        self.store(event_slug, &intent, actor, "queue_withdraw").await?;
        Ok(Ok(intent))
    }

    /// Puts a final answer away for its submitter. A change still waiting, or a conflict
    /// still to settle, is not put away: it has not been answered.
    pub async fn dismiss(
        &self,
        event_slug: &str,
        id: &str,
        uid: &str,
        actor: &Actor,
    ) -> Result<ChangeIntent> {
        let Some(mut intent) = self.get(event_slug, id).await? else {
            bail!("no such change");
        };
        if intent.submitted_by != uid {
            bail!("only the person who made a change can put it away");
        }
        if intent.is_pending() || intent.status.needs_a_decision() {
            bail!("this change has not been answered yet");
        }
        if intent.dismissed_at.is_none() {
            intent.dismissed_at = Some(chrono::Utc::now().to_rfc3339());
            self.store(event_slug, &intent, actor, "queue_dismiss").await?;
        }
        Ok(intent)
    }

    pub async fn get(&self, event_slug: &str, id: &str) -> Result<Option<ChangeIntent>> {
        self.core.get(&queue_namespace(event_slug), id).await
    }

    /// Every intent on this event, oldest first.
    pub async fn list(&self, event_slug: &str) -> Result<Vec<ChangeIntent>> {
        // Polled by every open tab of a borrowed race and by the borrower, and holding every
        // change the venue made all day: read again only when one has been written.
        let pairs = crate::kept::listing::<ChangeIntent>(&self.core, &queue_namespace(event_slug)).await?;
        let mut out: Vec<ChangeIntent> = pairs.iter().map(|(_, v)| v.clone()).collect();
        // Submission order, because a queue that reorders changes is not a queue: two
        // edits to the same competitor must reach the master the way they were made.
        out.sort_by(|a, b| a.submitted_at.cmp(&b.submitted_at).then(a.id.cmp(&b.id)));
        Ok(out)
    }

    /// The intents the master has not dealt with yet, oldest first.
    pub async fn pending(&self, event_slug: &str) -> Result<Vec<ChangeIntent>> {
        Ok(self.list(event_slug).await?.into_iter().filter(ChangeIntent::is_pending).collect())
    }

    /// The changes waiting on a person rather than on a machine, oldest first.
    ///
    /// What the machine running the event shows whoever is operating it: these are not
    /// stuck, they are *asked*, and until somebody answers, two people each believe they
    /// entered something that is not there.
    pub async fn conflicted(&self, event_slug: &str) -> Result<Vec<ChangeIntent>> {
        Ok(self
            .list(event_slug)
            .await?
            .into_iter()
            .filter(|i| i.status.needs_a_decision())
            .collect())
    }

    /// Stores a person's answer for the master to act on.
    ///
    /// Used where the decision was made — a manager in the web interface — but the race
    /// data lives on a machine at the venue. Answering twice replaces the answer, because
    /// the second person to look is the one who has just looked.
    pub async fn request_decision(
        &self,
        event_slug: &str,
        id: &str,
        decision: Decision,
        actor: &Actor,
    ) -> Result<Option<ChangeIntent>> {
        let Some(mut intent) = self.get(event_slug, id).await? else {
            return Ok(None);
        };
        if !intent.status.needs_a_decision() {
            return Ok(Some(intent));
        }
        intent.pending_decision = Some(decision);
        self.store(event_slug, &intent, actor, "queue_request_decision").await?;
        Ok(Some(intent))
    }

    /// Conflicts a person has answered, waiting for the master to carry the answer out.
    pub async fn awaiting_decision(&self, event_slug: &str) -> Result<Vec<ChangeIntent>> {
        Ok(self
            .list(event_slug)
            .await?
            .into_iter()
            .filter(|i| i.status.needs_a_decision() && i.pending_decision.is_some())
            .collect())
    }

    /// Records a person's decision on a conflicted change.
    ///
    /// Separate from [`resolve`](Self::resolve), which only moves a *pending* intent and
    /// deliberately ignores anything already settled — that rule is what stops a retrying
    /// master restamping history, and it must not also stop a human from settling the one
    /// case that was left for them.
    pub async fn decide(
        &self,
        event_slug: &str,
        id: &str,
        status: IntentStatus,
        result: Option<serde_json::Value>,
        position: Option<crate::replication::LogPosition>,
        decision: &str,
        uid: &str,
        actor: &Actor,
    ) -> Result<Option<ChangeIntent>> {
        if status == IntentStatus::Pending || status == IntentStatus::Conflicted {
            bail!("a decision has to settle the change");
        }
        let Some(mut intent) = self.get(event_slug, id).await? else {
            return Ok(None);
        };
        if !intent.status.needs_a_decision() {
            // Two people pressed the button. The first answer stands, and the second
            // person is shown it rather than told they were too slow.
            return Ok(Some(intent));
        }

        intent.status = status;
        intent.result = result;
        intent.applied_position = position;
        intent.applied_at = Some(chrono::Utc::now().to_rfc3339());
        intent.decided_by = Some(uid.to_owned());
        intent.decided_at = Some(chrono::Utc::now().to_rfc3339());
        intent.decision = Some(decision.to_owned());
        // The answer has been carried out; leaving it set would have the master do it
        // again on its next pass.
        intent.pending_decision = None;
        intent.error = match status {
            IntentStatus::Rejected => Some(decision.to_owned()),
            _ => None,
        };

        self.store(event_slug, &intent, actor, "queue_decide").await?;
        tracing::info!(
            intent = %intent.id,
            status = ?status,
            by = %uid,
            "a person settled a conflicting change"
        );
        Ok(Some(intent))
    }

    /// Records what the master did with one intent.
    ///
    /// Only a pending intent moves: reporting on one that is already resolved is a
    /// duplicate report from a retrying master, and the first answer stands.
    pub async fn resolve(
        &self,
        event_slug: &str,
        outcome: &IntentOutcome,
        epoch: u64,
        actor: &Actor,
    ) -> Result<Option<ChangeIntent>> {
        if outcome.status == IntentStatus::Pending {
            bail!("an outcome must say what became of the change");
        }
        let Some(mut intent) = self.get(event_slug, &outcome.id).await? else {
            return Ok(None);
        };
        // A settled intent stays settled — that is what keeps a retrying master from
        // restamping what happened. A *conflicted* one is not settled: it is a question,
        // and the answer arriving is the whole point.
        // Withdrawn and then applied anyway: taken back in the instant between the borrower
        // reading the queue and stamping what it read. The change *is* in, and the receipt
        // must say so rather than keep a withdrawal that did not happen.
        let withdrawn_too_late = intent.status == IntentStatus::Withdrawn && outcome.status.is_in();
        if !intent.is_pending() && !intent.status.needs_a_decision() && !withdrawn_too_late {
            return Ok(Some(intent));
        }

        intent.status = outcome.status;
        intent.applied_at = Some(chrono::Utc::now().to_rfc3339());
        intent.applied_epoch = Some(epoch);
        intent.applied_position = outcome.position.clone();
        intent.result = outcome.result.clone();
        intent.error = outcome.error.clone();
        intent.conflict = outcome.conflict.clone();
        intent.decision = outcome.decision.clone();

        self.store(event_slug, &intent, actor, "queue_resolve").await?;
        tracing::info!(
            intent = %intent.id,
            status = ?intent.status,
            submitter = %intent.submitted_by,
            decision = intent.decision.as_deref().unwrap_or(""),
            "change decided"
        );
        Ok(Some(intent))
    }

    /// Drops resolved intents older than `keep_hours`.
    ///
    /// The queue is a delivery mechanism, not a record — the audit trail already holds
    /// what actually happened. Without this it would grow for the life of the event, and
    /// every poll would page through changes applied hours ago. Pending intents are
    /// never dropped however old: an unapplied change is not rubbish, it is a change the
    /// master has not got to.
    pub async fn prune(&self, event_slug: &str, keep_hours: i64, actor: &Actor) -> Result<usize> {
        let cutoff = chrono::Utc::now() - chrono::Duration::hours(keep_hours);
        let mut dropped = 0;
        for intent in self.list(event_slug).await? {
            if intent.is_pending() {
                continue;
            }
            let applied = intent
                .applied_at
                .as_deref()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
            if applied.is_some_and(|t| t.with_timezone(&chrono::Utc) < cutoff) {
                let _ = actor;
                self.core.delete_untracked(&queue_namespace(event_slug), &intent.id).await?;
                crate::kept::stamp(&self.core, &queue_namespace(event_slug)).await?;
                self.core.announce(&queue_namespace(event_slug));
                dropped += 1;
            }
        }
        Ok(dropped)
    }

    /// **Untracked** (`docs/ARCHIVING.md`, *Part 1*): a change intent is the sync's bookkeeping,
    /// and a change history of it — a third of a race day's memory — was read by nothing. Who
    /// asked and what became of it are on the intent itself. Announced, because a queued change
    /// is what wakes a borrower's held collection (`live::queue_waiter`).
    async fn store(
        &self,
        event_slug: &str,
        intent: &ChangeIntent,
        _actor: &Actor,
        _op: &str,
    ) -> Result<()> {
        let namespace = queue_namespace(event_slug);
        self.core.set_untracked(&namespace, &intent.id, intent).await?;
        crate::kept::stamp(&self.core, &namespace).await?;
        self.core.announce(&namespace);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use steel_core::Core;

    fn queue() -> (ChangeQueue, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (ChangeQueue::new(core), dir)
    }

    fn entry(name: &str) -> IntentOp {
        IntentOp::PluginCreate {
            plugin_id: "multiday".into(),
            collection: "competitors".into(),
            doc: json!({ "name": name }),
        }
    }

    fn actor() -> Actor {
        Actor::user("uid-anna")
    }

    #[tokio::test]
    async fn a_submitted_intent_starts_pending() {
        let (queue, _dir) = queue();
        let intent = queue
            .submit("cup-1", "intent-1", entry("Anna"), "uid-anna", &actor())
            .await
            .unwrap();
        assert_eq!(intent.status, IntentStatus::Pending);
        assert_eq!(queue.pending("cup-1").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn resubmitting_the_same_id_does_not_enter_it_twice() {
        let (queue, _dir) = queue();
        queue.submit("cup-1", "intent-1", entry("Anna"), "uid-anna", &actor()).await.unwrap();
        // The retry a client makes when it never saw the first response — over a
        // different transport, quite possibly.
        queue.submit("cup-1", "intent-1", entry("Anna"), "uid-anna", &actor()).await.unwrap();
        assert_eq!(queue.list("cup-1").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_retry_after_it_was_applied_returns_the_applied_record() {
        let (queue, _dir) = queue();
        queue.submit("cup-1", "intent-1", entry("Anna"), "uid-anna", &actor()).await.unwrap();
        queue
            .resolve(
                "cup-1",
                &IntentOutcome {
                    id: "intent-1".into(),
                    status: IntentStatus::Applied,
                    result: Some(json!({ "id": "c-1", "name": "Anna" })),
                    error: None,
                    position: None,
                    conflict: None,
                    decision: None,
                },
                3,
                &actor(),
            )
            .await
            .unwrap();

        let again = queue
            .submit("cup-1", "intent-1", entry("Anna"), "uid-anna", &actor())
            .await
            .unwrap();
        // The competitor must not be entered a second time by a retry.
        assert_eq!(again.status, IntentStatus::Applied);
        assert_eq!(again.result.unwrap()["id"], "c-1");
        assert!(queue.pending("cup-1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn applying_records_the_epoch_that_did_it() {
        let (queue, _dir) = queue();
        queue.submit("cup-1", "intent-1", entry("Anna"), "uid-anna", &actor()).await.unwrap();
        let resolved = queue
            .resolve(
                "cup-1",
                &IntentOutcome {
                    id: "intent-1".into(),
                    status: IntentStatus::Applied,
                    result: None,
                    error: None,
                    position: None,
                    conflict: None,
                    decision: None,
                },
                7,
                &actor(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resolved.applied_epoch, Some(7));
        assert!(resolved.applied_at.is_some());
    }

    #[tokio::test]
    async fn a_second_outcome_for_the_same_intent_is_ignored() {
        let (queue, _dir) = queue();
        queue.submit("cup-1", "intent-1", entry("Anna"), "uid-anna", &actor()).await.unwrap();
        let applied = IntentOutcome {
            id: "intent-1".into(),
            status: IntentStatus::Applied,
            result: None,
            error: None,
            position: None,
            conflict: None,
            decision: None,
        };
        queue.resolve("cup-1", &applied, 1, &actor()).await.unwrap();

        // A master that resends its report — because the ack was lost — must not turn
        // an applied change into a rejected one.
        let second = queue
            .resolve(
                "cup-1",
                &IntentOutcome {
                    id: "intent-1".into(),
                    status: IntentStatus::Rejected,
                    result: None,
                    error: Some("stale".into()),
                    position: None,
                    conflict: None,
                    decision: None,
                },
                1,
                &actor(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.status, IntentStatus::Applied);
        assert!(second.error.is_none());
    }

    #[tokio::test]
    async fn a_rejection_carries_why() {
        let (queue, _dir) = queue();
        queue.submit("cup-1", "intent-1", entry(" "), "uid-anna", &actor()).await.unwrap();
        let resolved = queue
            .resolve(
                "cup-1",
                &IntentOutcome {
                    id: "intent-1".into(),
                    status: IntentStatus::Rejected,
                    result: None,
                    error: Some("a competitor needs a name".into()),
                    position: None,
                    conflict: None,
                    decision: None,
                },
                1,
                &actor(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resolved.status, IntentStatus::Rejected);
        assert_eq!(resolved.error.as_deref(), Some("a competitor needs a name"));
    }

    #[tokio::test]
    async fn intents_come_back_in_the_order_they_were_made() {
        let (queue, _dir) = queue();
        for i in 0..5 {
            queue
                .submit("cup-1", &format!("intent-{i}"), entry(&format!("R{i}")), "uid-anna", &actor())
                .await
                .unwrap();
        }
        let ids: Vec<String> = queue.pending("cup-1").await.unwrap().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["intent-0", "intent-1", "intent-2", "intent-3", "intent-4"]);
    }

    #[tokio::test]
    async fn pruning_drops_old_resolved_work_and_never_pending_work() {
        let (queue, _dir) = queue();
        queue.submit("cup-1", "old", entry("Anna"), "uid-anna", &actor()).await.unwrap();
        queue.submit("cup-1", "waiting", entry("Béla"), "uid-anna", &actor()).await.unwrap();

        let mut applied = queue.get("cup-1", "old").await.unwrap().unwrap();
        applied.status = IntentStatus::Applied;
        applied.applied_at = Some((chrono::Utc::now() - chrono::Duration::hours(48)).to_rfc3339());
        queue.store("cup-1", &applied, &actor(), "queue_resolve").await.unwrap();

        assert_eq!(queue.prune("cup-1", 24, &actor()).await.unwrap(), 1);
        let left: Vec<String> = queue.list("cup-1").await.unwrap().into_iter().map(|i| i.id).collect();
        // An intent nobody has applied is not rubbish, however long it has waited.
        assert_eq!(left, ["waiting"]);
    }
}
