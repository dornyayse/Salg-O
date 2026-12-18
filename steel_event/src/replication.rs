//! The master's log of what it changed, in order, so followers can copy it.
//!
//! Every race-data write the master makes appends one entry here, numbered inside the current
//! [session](crate::session); a follower asks for everything after the position it last stored.
//!
//! **Why a second log.** steel_core already records every write with its `prev_value` under
//! `{namespace}:_change:{key}:{ts}:{seq}` — that is the audit trail, and it is the wrong index
//! for replication: spread over one namespace per collection and keyed by time, so "everything
//! after cursor X" means merging every namespace and sorting, which is what
//! [`event_changes`](crate::audit) does at a cost right for a paged history screen and wrong for
//! a poll every few seconds. This log is one namespace, dense positions, no `prev_value`, and
//! prunable once every follower has acknowledged past it.
//!
//! **It cannot be forgotten.** Every race-data write funnels through `plugin_http::write_doc`,
//! `plugin_http::delete_doc_inner` or [`record_readout`], and those three call
//! [`ReplicationLog::record`] themselves — a write that skipped the log would be a change no
//! follower ever hears about, and the only reliable way to prevent that is for there to be no
//! separate step to skip.
//!
//! **Only the master logs.** [`ReplicationLog::record`] asks whether this process holds the live
//! claim and does nothing otherwise, which keeps a follower from logging the entries it is
//! applying and offering them onwards as its own — and keeps steel_online, which applies the
//! push through a deliberately different path, out of it entirely.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::audit::Actor;
use crate::readout::SiReadout;
use crate::session::SessionStore;

/// Suffix appended to an event's slug to form its replication-log namespace.
pub const OPLOG_SUFFIX: &str = "oplog";

/// The namespace holding one event's replication log.
pub fn oplog_namespace(event_slug: &str) -> String {
    format!("{event_slug}:{OPLOG_SUFFIX}")
}

/// Widest position a key is padded to, so a prefix scan comes back in order on a backend
/// that sorts keys lexically. A race that produced 10^12 changes has other problems.
const SEQ_WIDTH: usize = 12;

/// The storage key of one entry: session first, so one session's log is a prefix.
fn entry_key(session_id: &str, seq: u64) -> String {
    format!("{session_id}:{seq:0SEQ_WIDTH$}")
}

/// How far a follower has copied, and of which run of the race.
///
/// Both halves are needed: a position alone is meaningless across a change of master,
/// because the next session starts numbering at 1 again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogPosition {
    pub session_id: String,
    pub seq: u64,
}

/// One change the master made, in the form a follower applies it.
///
/// Whole documents rather than diffs. A document is small, a follower may have missed
/// the entries a diff would be relative to, and applying a whole document twice is
/// harmless — which is what makes at-least-once delivery safe to build on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplicatedOp {
    /// A plugin document was created or replaced.
    DocWrite {
        plugin_id: String,
        collection: String,
        doc_id: String,
        doc: serde_json::Value,
    },
    /// A plugin document was deleted.
    DocDelete {
        plugin_id: String,
        collection: String,
        doc_id: String,
    },
    /// An SI card was read.
    Readout { readout: SiReadout },
    /// A card read was deleted — the one change to a read that is not the read itself.
    ReadoutDelete { readout_id: String },
}

/// One numbered entry in a session's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    pub session_id: String,
    pub seq: u64,
    /// The epoch the master held. A follower that is somehow reading an entry from an
    /// epoch older than the lease it can see is reading a log that has been superseded.
    pub epoch: u64,
    pub at: String,
    /// uid the change was made for, where there was one. `None` for machine writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_uid: Option<String>,
    /// The queued change this came from, when it came from one. Lets a follower
    /// recognise its own submission arriving back as replicated state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent_id: Option<String>,
    /// The act the change was part of — id, label, device — which a push carries up so the
    /// cloud's history records the change under it ([`ChangeOrigin`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<crate::audit::Operation>,
    pub op: ReplicatedOp,
}

/// **Where a pushed change came from**: who made it, as part of which act, from which queued
/// change, and when — what the machine running the race knows about a change and the cloud,
/// receiving only the document, otherwise would not. Carried beside each document and card
/// read of a push; the cloud writes the change under it, so its history lists the change as
/// it was made rather than as "synced".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangeOrigin {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<crate::audit::Operation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent_id: Option<String>,
    /// When it was made on the machine.
    pub at: String,
}

impl LogEntry {
    /// What a push says about where this entry's change came from.
    pub fn origin(&self) -> ChangeOrigin {
        ChangeOrigin {
            actor_uid: self.actor_uid.clone(),
            operation: self.operation.clone(),
            intent_id: self.intent_id.clone(),
            at: self.at.clone(),
        }
    }
}

impl ReplicatedOp {
    /// What kind of change this is, for a log line.
    pub fn kind(&self) -> &'static str {
        match self {
            ReplicatedOp::DocWrite { .. } => "write",
            ReplicatedOp::DocDelete { .. } => "delete",
            ReplicatedOp::Readout { .. } => "readout",
            ReplicatedOp::ReadoutDelete { .. } => "readout_delete",
        }
    }
}

impl LogEntry {
    /// Where this entry sits.
    pub fn position(&self) -> LogPosition {
        LogPosition {
            session_id: self.session_id.clone(),
            seq: self.seq,
        }
    }
}

/// What a follower gets back when it asks for everything after its cursor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogPage {
    /// The session these entries belong to, and the one a follower must be on.
    pub session_id: String,
    pub epoch: u64,
    pub entries: Vec<LogEntry>,
    /// The master's high-water mark, so a follower knows how far behind it still is
    /// after applying this page.
    pub last_seq: u64,
    /// The highest position this page *covers*, which is not always the position of its
    /// last entry.
    ///
    /// A follower acknowledges this rather than counting the entries it received,
    /// because entries it is not allowed to read are dropped from the page on the way
    /// out. Without it, a page whose whole tail was filtered away would look like "no
    /// progress" and the follower would ask for the same window forever.
    #[serde(default)]
    pub through_seq: u64,
    /// The follower's cursor is unusable — it names another session, or a position whose
    /// entries have been pruned — and it must take a snapshot instead. No entries come
    /// with a reset, because handing over a partial log would leave a gap nothing
    /// afterwards could detect.
    #[serde(default)]
    pub reset: bool,
}

/// Reading and writing one event's replication log.
pub struct ReplicationLog {
    core: Core,
    sessions: SessionStore,
}

impl ReplicationLog {
    pub fn new(core: Core) -> Self {
        Self {
            sessions: SessionStore::new(core.clone()),
            core,
        }
    }

    /// Appends one change to the open session's log.
    ///
    /// `session_id` and `epoch` come from the live lease, which the caller has already
    /// established belongs to this process. Returns where the entry landed, or `None`
    /// when the session has gone — a lease that lapsed mid-write, which is not an error
    /// worth failing the write over: the write itself is still this machine's truth, and
    /// the follower that misses it will snapshot when it discovers the new session.
    pub async fn append(
        &self,
        event_slug: &str,
        session_id: &str,
        epoch: u64,
        op: ReplicatedOp,
        actor_uid: Option<&str>,
        intent_id: Option<&str>,
        actor: &Actor,
    ) -> Result<Option<LogPosition>> {
        let Some(seq) = self
            .sessions
            .next_seq(event_slug, session_id, actor)
            .await?
        else {
            return Ok(None);
        };
        let entry = LogEntry {
            session_id: session_id.to_owned(),
            seq,
            epoch,
            at: chrono::Utc::now().to_rfc3339(),
            actor_uid: actor_uid.map(str::to_owned),
            intent_id: intent_id.map(str::to_owned),
            operation: actor.operation().cloned(),
            op,
        };
        // Untracked: the log is how a change is *delivered*, not what happened. The
        // change itself is already in the audit trail, with the value it replaced, and
        // recording the delivery as well would put two entries in the history for every
        // punch — one of them about the act of copying, which is not what anybody opens
        // the history to read.
        self.core
            .set_untracked(
                &oplog_namespace(event_slug),
                &entry_key(session_id, seq),
                &entry,
            )
            .await?;
        tracing::debug!(session = %session_id, seq, kind = entry.op.kind(), "logged for followers");
        Ok(Some(entry.position()))
    }

    /// Every entry in one session, oldest first.
    async fn entries(&self, event_slug: &str, session_id: &str) -> Result<Vec<LogEntry>> {
        let pairs = self
            .core
            .get_by_prefix::<LogEntry>(&oplog_namespace(event_slug), &format!("{session_id}:"), "$")
            .await?;
        let mut out: Vec<LogEntry> = pairs.into_iter().map(|(_, v)| v).collect();
        // Sorted here rather than trusted from the scan: the two backends do not promise
        // the same key order, and a page delivered out of order would apply an older
        // document over a newer one.
        out.sort_by_key(|e| e.seq);
        Ok(out)
    }

    /// The entries after `after_seq`, at most `limit` of them.
    ///
    /// A missing cursor, one on another session, or one pointing before what is still
    /// retained, all come back as a reset rather than as a page: each is a case where
    /// carrying on would silently skip changes the follower never learns it is missing.
    pub async fn read(
        &self,
        event_slug: &str,
        session_id: &str,
        cursor: Option<&LogPosition>,
        limit: usize,
    ) -> Result<LogPage> {
        let session = self.sessions.get(event_slug, session_id).await?;
        let (epoch, last_seq) = session.map(|s| (s.epoch, s.last_seq)).unwrap_or((0, 0));

        let on_this_session = cursor.filter(|c| c.session_id == session_id);
        let after_seq = on_this_session.map(|c| c.seq).unwrap_or(0);

        // A cursor naming a different session is not behind, it is elsewhere — and no
        // cursor at all is the same answer for a different reason: the log only holds
        // what changed *during this session*, so a follower holding nothing would be
        // handed today's changes on top of an empty database and never learn about
        // everything that was entered before the race started.
        if on_this_session.is_none() {
            return Ok(LogPage {
                session_id: session_id.to_owned(),
                epoch,
                entries: Vec::new(),
                last_seq,
                through_seq: 0,
                reset: true,
            });
        }

        let all = self.entries(event_slug, session_id).await?;
        // Everything up to the cursor has been pruned away *and* the cursor is not at the
        // head: the follower is asking for entries that no longer exist.
        let earliest = all.first().map(|e| e.seq);
        let pruned_past = match earliest {
            Some(first) => after_seq + 1 < first,
            None => after_seq > last_seq,
        };
        if pruned_past {
            return Ok(LogPage {
                session_id: session_id.to_owned(),
                epoch,
                entries: Vec::new(),
                last_seq,
                through_seq: 0,
                reset: true,
            });
        }

        let entries: Vec<LogEntry> = all
            .into_iter()
            .filter(|e| e.seq > after_seq)
            .take(limit)
            .collect();
        // A full page covers up to its last entry; a page that emptied the log covers
        // everything the master has, so a follower that receives nothing still learns it
        // is caught up.
        let through_seq = entries
            .last()
            .map(|e| e.seq)
            .unwrap_or(last_seq.max(after_seq));
        Ok(LogPage {
            session_id: session_id.to_owned(),
            epoch,
            entries,
            last_seq,
            through_seq,
            reset: false,
        })
    }

    /// Drops entries in one session up to and including `through_seq`.
    ///
    /// Called with a position every follower has acknowledged, so what is dropped is what
    /// nobody can still ask for. The log is a delivery mechanism, not a record — the
    /// audit trail keeps the history — and without this it grows for the length of the
    /// race and every follower's scan grows with it.
    pub async fn prune(
        &self,
        event_slug: &str,
        session_id: &str,
        through_seq: u64,
    ) -> Result<usize> {
        let mut dropped = 0;
        for entry in self.entries(event_slug, session_id).await? {
            if entry.seq > through_seq {
                break;
            }
            self.core
                .delete_untracked(
                    &oplog_namespace(event_slug),
                    &entry_key(session_id, entry.seq),
                )
                .await?;
            dropped += 1;
        }
        Ok(dropped)
    }
}

/// A write that happened, and where it landed in the log.
///
/// The position is `None` whenever this process is not the machine running the event —
/// which is most of the time, since the same code serves the cloud and every follower.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Written {
    pub doc: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<LogPosition>,
}

/// Appends one change to the log, if this process is the machine running the event.
///
/// The single guard, in one place, for the question every write path would otherwise
/// have to ask itself: *am I the master?* A follower applying replicated entries and the
/// cloud applying the master's push both reach storage by other routes, and neither is
/// the holder of the lease, so neither logs anything and there is no way for replicated
/// state to be replicated onwards.
#[cfg(feature = "auth")]
pub(crate) async fn record(
    services: &crate::services::Services,
    event: &crate::event::Event,
    op: ReplicatedOp,
    intent_id: Option<&str>,
    actor: &Actor,
) -> Result<Option<LogPosition>> {
    let Some(lease) = services.master.live(&event.slug).await? else {
        return Ok(None);
    };
    if lease.instance_id != services.instance_id || lease.session_id.is_empty() {
        return Ok(None);
    }
    let position = services
        .log
        .append(
            &event.slug,
            &lease.session_id,
            lease.epoch,
            op,
            actor.uid(),
            intent_id,
            actor,
        )
        .await?;
    written_here(&event.slug).notify_one();
    Ok(position)
}

/// Raised by every change this machine records as a race's master, so the borrower's wait at
/// the cloud ends and the change goes up in that pass (`MasterAgent::tick`) — a card read at
/// the finish reaches the public results in about a second rather than at the end of a wait
/// of up to an interval. One per race, for the life of the process.
#[cfg(feature = "auth")]
pub(crate) fn written_here(event_slug: &str) -> std::sync::Arc<tokio::sync::Notify> {
    static SIGNALS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Notify>>>,
    > = std::sync::OnceLock::new();
    let mut signals = SIGNALS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    signals.entry(event_slug.to_owned()).or_default().clone()
}

/// Whether this event's format works out a read's round from the card rather than from a
/// round somebody chose.
///
/// An event with no format, or one this build does not carry, answers false — the same as
/// the arrangement everything had before this existed, which is the safe way to be wrong
/// about a machine that cannot open the event anyway.
#[cfg(feature = "auth")]
fn routes_readouts_by_run_order(event: &crate::event::Event) -> bool {
    event
        .schema
        .as_ref()
        .and_then(|binding| crate::format_host::native(&binding.plugin_id))
        .is_some_and(|format| format.routes_readouts_by_run_order(event.schema.as_ref().map(|s| &s.config)))
}

/// Stores an SI readout and replicates it.
///
/// The third write funnel, alongside `write_doc` and `delete_doc_inner`. It exists so
/// that recording a card and logging it for followers are one call rather than two
/// things a caller could do only half of — a punch that reached the master and no
/// follower is a competitor who has finished on one screen and not on another.
#[cfg(feature = "auth")]
pub(crate) async fn record_readout(
    services: &crate::services::Services,
    event: &crate::event::Event,
    mut readout: SiReadout,
    intent_id: Option<&str>,
    actor: &Actor,
) -> Result<(SiReadout, Option<LogPosition>)> {
    // Which round this card was read into, stamped now rather than worked out later. Both
    // callers are a card genuinely being recorded — the finish uploading, or a queued
    // change being carried out — and a follower copying somebody else's read does not come
    // through here at all, so it cannot be re-stamped with this machine's idea of the
    // round. One that already names its stage keeps it.
    //
    // Unless the format routes by run order, in which case there is deliberately no stamp:
    // its rounds overlap, so "the round the finish is on" is not a thing that exists and
    // any answer would be wrong for one of the two queues. The card's own start punch
    // decides instead — see `Format::routes_readouts_by_run_order`. Note this leaves a
    // stale `active_stage` on such an event harmless rather than needing to be cleared:
    // nothing reads it once nothing stamps from it.
    stamp_round(event, &mut readout);
    let (stored, is_new) = services
        .readouts
        .create_if_new(&event.slug, readout, actor)
        .await?;
    if !is_new {
        // The card had already been read. Nothing was stored, so there is nothing to
        // replicate — offering it onwards would put the same run into every follower's
        // copy a second time.
        return Ok((stored, None));
    }
    let position = record(
        services,
        event,
        ReplicatedOp::Readout {
            readout: stored.clone(),
        },
        intent_id,
        actor,
    )
    .await?;

    crate::stats::card_read(&event.id);
    // A card read is the most literal form of "this event is being worked on" there is.
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    if let Err(e) = crate::activity::touch(services.events.core_handle_ref(), &event.id).await {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    Ok((stored, position))
}

/// Files a read under the round the finish is on, as [`record_readout`] explains — also for a
/// read held to be recorded elsewhere (`held_reads`), whose round is the one it was read in.
#[cfg(feature = "auth")]
pub(crate) fn stamp_round(event: &crate::event::Event, readout: &mut SiReadout) {
    if readout.stage_id.is_none() && !routes_readouts_by_run_order(event) {
        readout.stage_id = event.active_stage.clone();
    }
}

/// Says whose run a card is, through the same funnel a card read goes through.
///
/// Replicated as the readout itself, because that is what a follower needs: the op already
/// carries the whole document, and a copy that has the card but not the correction is a
/// results table that disagrees with the desk about who won.
#[cfg(feature = "auth")]
pub(crate) async fn assign_readout(
    services: &crate::services::Services,
    event: &crate::event::Event,
    readout_id: &str,
    competitor: Option<&str>,
    intent_id: Option<&str>,
    actor: &Actor,
) -> Result<Option<(SiReadout, Option<LogPosition>)>> {
    let Some(stored) = services
        .readouts
        .assign(&event.slug, readout_id, competitor, actor)
        .await?
    else {
        return Ok(None);
    };
    let position = record(
        services,
        event,
        ReplicatedOp::Readout {
            readout: stored.clone(),
        },
        intent_id,
        actor,
    )
    .await?;
    #[cfg(feature = "auth")]
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    if let Err(e) = crate::activity::touch(services.events.core_handle_ref(), &event.id).await {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    Ok(Some((stored, position)))
}

/// Gives a start or finish by hand on a card read ([`SiReadout::added_punches`]), and
/// replicates the read like every other answer about it.
#[cfg(feature = "auth")]
pub(crate) async fn punch_readout(
    services: &crate::services::Services,
    event: &crate::event::Event,
    readout_id: &str,
    control: &str,
    timestamp: Option<crate::readout::PunchTime>,
    intent_id: Option<&str>,
    actor: &Actor,
) -> Result<Option<(SiReadout, Option<LogPosition>)>> {
    if !crate::readout::may_give_by_hand(control) {
        anyhow::bail!("only a start, a finish or a control code can be given by hand");
    }
    let Some(stored) = services.readouts.set_added_punch(&event.slug, readout_id, control, timestamp, actor).await? else {
        return Ok(None);
    };
    let position = record(services, event, ReplicatedOp::Readout { readout: stored.clone() }, intent_id, actor).await?;
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    Ok(Some((stored, position)))
}

/// Deletes a card read, and replicates the deletion. `None` when there was no such read.
#[cfg(feature = "auth")]
pub(crate) async fn delete_readout(
    services: &crate::services::Services,
    event: &crate::event::Event,
    readout_id: &str,
    intent_id: Option<&str>,
    actor: &Actor,
) -> Result<Option<Option<LogPosition>>> {
    if services.readouts.get(&event.slug, readout_id).await?.is_none() {
        return Ok(None);
    }
    services.readouts.delete(&event.slug, readout_id, actor).await?;
    let position = record(
        services,
        event,
        ReplicatedOp::ReadoutDelete { readout_id: readout_id.to_owned() },
        intent_id,
        actor,
    )
    .await?;
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    Ok(Some(position))
}

/// Files a card read under a round, and replicates it.
///
/// The mirror of [`assign_readout`] for the other half of the same question — see
/// [`ReadoutStore::set_stage`](crate::readout::ReadoutStore::set_stage). Both write the
/// whole readout into the log rather than a field, so a follower applies one document and
/// cannot end up with a read whose runner and whose round came from different moments.
pub(crate) async fn stage_readout(
    services: &crate::services::Services,
    event: &crate::event::Event,
    readout_id: &str,
    stage: Option<&str>,
    intent_id: Option<&str>,
    actor: &Actor,
) -> Result<Option<(SiReadout, Option<LogPosition>)>> {
    let Some(stored) = services
        .readouts
        .set_stage(&event.slug, readout_id, stage, actor)
        .await?
    else {
        return Ok(None);
    };
    let position = record(
        services,
        event,
        ReplicatedOp::Readout {
            readout: stored.clone(),
        },
        intent_id,
        actor,
    )
    .await?;
    #[cfg(feature = "auth")]
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    if let Err(e) = crate::activity::touch(services.events.core_handle_ref(), &event.id).await {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    Ok(Some((stored, position)))
}

/// Records which read a round's result comes from, and replicates it.
///
/// The third of the three things about a card read that only a person can settle, beside
/// [`assign_readout`] and [`stage_readout`] — and written the same way, as the whole
/// document, so a follower cannot end up with a read whose runner, round and verdict came
/// from three different moments.
pub(crate) async fn decide_readout(
    services: &crate::services::Services,
    event: &crate::event::Event,
    readout_id: &str,
    in_results: Option<bool>,
    intent_id: Option<&str>,
    actor: &Actor,
) -> Result<Option<(SiReadout, Option<LogPosition>)>> {
    // **One read of a run is chosen, never two.** A round takes the chosen read over every
    // other, and with two chosen it fell back to ranking them — so choosing the second after
    // the first changed nothing, and both rows went on offering a choice that did nothing.
    // Choosing this read hands the others back to the round, written and replicated like the
    // choice itself.
    if in_results == Some(true)
        && let Some(target) = services.readouts.get(&event.slug, readout_id).await?
    {
        for other in services.readouts.list(&event.slug).await? {
            if other.id != target.id && other.in_results == Some(true) && same_run(&other, &target)
            {
                if let Some(cleared) = services
                    .readouts
                    .set_in_results(&event.slug, &other.id, None, actor)
                    .await?
                {
                    record(
                        services,
                        event,
                        ReplicatedOp::Readout { readout: cleared },
                        intent_id,
                        actor,
                    )
                    .await?;
                }
            }
        }
    }
    let Some(stored) = services
        .readouts
        .set_in_results(&event.slug, readout_id, in_results, actor)
        .await?
    else {
        return Ok(None);
    };
    let position = record(
        services,
        event,
        ReplicatedOp::Readout {
            readout: stored.clone(),
        },
        intent_id,
        actor,
    )
    .await?;
    #[cfg(feature = "auth")]
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    if let Err(e) = crate::activity::touch(services.events.core_handle_ref(), &event.id).await {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    Ok(Some((stored, position)))
}

/// Whether two reads are reads of one run, for [`decide_readout`]: the same card, for the same
/// runner, in the same round — a read filed under no round may be any of them, so it counts.
fn same_run(a: &SiReadout, b: &SiReadout) -> bool {
    a.card_number.is_some()
        && a.card_number == b.card_number
        && a.competitor_id == b.competitor_id
        && (a.stage_id == b.stage_id || a.stage_id.is_none() || b.stage_id.is_none())
}

/// Moves an SI5 read half a day, and replicates it — the desk overruling which half of the
/// day the page put a twelve-hour card in ([`SiReadoutStore::shift_half_day`]). Written as the
/// whole document, like [`assign_readout`], so a follower takes the moved times and the rest
/// of the read together.
///
/// [`SiReadoutStore::shift_half_day`]: crate::readout::SiReadoutStore::shift_half_day
pub(crate) async fn shift_readout(
    services: &crate::services::Services,
    event: &crate::event::Event,
    readout_id: &str,
    forward: bool,
    actor: &Actor,
) -> Result<Option<(SiReadout, Option<LogPosition>)>> {
    let Some(stored) = services
        .readouts
        .shift_half_day(&event.slug, readout_id, forward, actor)
        .await?
    else {
        return Ok(None);
    };
    let position = record(
        services,
        event,
        ReplicatedOp::Readout {
            readout: stored.clone(),
        },
        None,
        actor,
    )
    .await?;
    #[cfg(feature = "auth")]
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    if let Err(e) = crate::activity::touch(services.events.core_handle_ref(), &event.id).await {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    Ok(Some((stored, position)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionStore;
    use serde_json::json;

    /// Which competitions let the card decide the stage, and which have a desk that says so.
    ///
    /// The stamp is what `record_readout` skips, so getting this wrong is a mikrosprint
    /// whose reads all land in whatever round was last chosen — or a single-race event
    /// that stops stamping and files every finish by guesswork.
    #[cfg(feature = "auth")]
    #[test]
    fn only_a_competition_whose_stages_overlap_lets_the_card_decide() {
        let with_format = |plugin_id: &str, config: serde_json::Value| {
            let mut event = crate::event::Event::new("Race");
            event.schema = Some(crate::event::EventSchemaBinding::new(
                plugin_id,
                "whatever",
                config,
            ));
            event
        };

        assert!(
            routes_readouts_by_run_order(&with_format("multiday", json!({ "rounds_overlap": true }))),
            "its stages overlap, so nothing stamps one"
        );
        assert!(
            !routes_readouts_by_run_order(&with_format("multiday", json!({}))),
            "an ordinary event still has a round the finish is on"
        );
        // An event with no format, and one naming a format this build does not carry, both
        // answer the way everything answered before this existed.
        assert!(!routes_readouts_by_run_order(&crate::event::Event::new(
            "Race"
        )));
        assert!(!routes_readouts_by_run_order(&with_format("nothing-here", json!({}))));
    }

    struct Fixture {
        log: ReplicationLog,
        sessions: SessionStore,
        _dir: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        Fixture {
            log: ReplicationLog::new(core.clone()),
            sessions: SessionStore::new(core),
            _dir: dir,
        }
    }

    fn actor() -> Actor {
        Actor::user("uid-anna")
    }

    /// **Choosing the other read of a run makes it the one.** Choosing one and then the other
    /// used to leave both chosen, and a round with two chosen reads ranks them — so the second
    /// choice changed nothing and could not be made. Another runner's choice, and another
    /// round's, are left alone.
    #[tokio::test]
    async fn choosing_a_read_hands_the_runs_other_choice_back() {
        let dir = tempfile::tempdir().unwrap();
        let services =
            crate::services::Services::new(Core::open(dir.path().join("db.redb")).unwrap());
        let event = services
            .events
            .create("Cup", &Actor::system())
            .await
            .unwrap();
        let read = |card: &str, runner: &str, stage: &str| {
            let mut r = SiReadout::new(Some(card.into()), Vec::new());
            r.competitor_id = Some(runner.into());
            r.stage_id = Some(stage.into());
            r
        };
        let first = read("2056180", "anna", "a");
        let second = read("2056180", "anna", "a");
        let other_runner = read("2056180", "bela", "a");
        let other_round = read("2056180", "anna", "b");
        for r in [&first, &second, &other_runner, &other_round] {
            services
                .readouts
                .put(&event.slug, r, &actor())
                .await
                .unwrap();
        }
        for r in [&first, &other_runner, &other_round] {
            decide_readout(&services, &event, &r.id, Some(true), None, &actor())
                .await
                .unwrap();
        }

        decide_readout(&services, &event, &second.id, Some(true), None, &actor())
            .await
            .unwrap();

        let chosen = |id: String| {
            let services = &services;
            let slug = event.slug.clone();
            async move {
                services
                    .readouts
                    .get(&slug, &id)
                    .await
                    .unwrap()
                    .unwrap()
                    .in_results
            }
        };
        assert_eq!(chosen(second.id.clone()).await, Some(true));
        assert_eq!(
            chosen(first.id.clone()).await,
            None,
            "the run's earlier choice is handed back"
        );
        assert_eq!(chosen(other_runner.id.clone()).await, Some(true));
        assert_eq!(chosen(other_round.id.clone()).await, Some(true));
    }

    fn write_of(name: &str) -> ReplicatedOp {
        ReplicatedOp::DocWrite {
            plugin_id: "multiday".into(),
            collection: "competitors".into(),
            doc_id: name.to_lowercase(),
            doc: json!({ "id": name.to_lowercase(), "name": name }),
        }
    }

    async fn append(f: &Fixture, session: &str, name: &str) -> Option<LogPosition> {
        f.log
            .append(
                "cup-1",
                session,
                1,
                write_of(name),
                Some("uid-anna"),
                None,
                &actor(),
            )
            .await
            .unwrap()
    }

    async fn open(f: &Fixture) -> String {
        f.sessions
            .open(
                "cup-1",
                1,
                "laptop-a",
                "finish laptop",
                "uid-anna",
                &actor(),
            )
            .await
            .unwrap()
            .id
    }

    #[tokio::test]
    async fn entries_are_numbered_and_come_back_in_order() {
        let f = fixture();
        let session = open(&f).await;
        for name in ["Anna", "Béla", "Csaba"] {
            append(&f, &session, name).await.unwrap();
        }

        let start = LogPosition {
            session_id: session.clone(),
            seq: 0,
        };
        let page = f
            .log
            .read("cup-1", &session, Some(&start), 100)
            .await
            .unwrap();
        assert!(!page.reset);
        assert_eq!(page.last_seq, 3);
        assert_eq!(
            page.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [1, 2, 3]
        );
    }

    #[tokio::test]
    async fn a_follower_gets_only_what_is_after_its_cursor() {
        let f = fixture();
        let session = open(&f).await;
        for name in ["Anna", "Béla", "Csaba"] {
            append(&f, &session, name).await.unwrap();
        }

        let cursor = LogPosition {
            session_id: session.clone(),
            seq: 2,
        };
        let page = f
            .log
            .read("cup-1", &session, Some(&cursor), 100)
            .await
            .unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].seq, 3);

        // Caught up: nothing to apply, and it can tell because the head matches.
        let head = LogPosition {
            session_id: session.clone(),
            seq: 3,
        };
        let page = f
            .log
            .read("cup-1", &session, Some(&head), 100)
            .await
            .unwrap();
        assert!(page.entries.is_empty());
        assert_eq!(page.last_seq, 3);
        assert!(!page.reset);
    }

    #[tokio::test]
    async fn a_page_is_limited_and_says_how_far_behind_the_follower_still_is() {
        let f = fixture();
        let session = open(&f).await;
        for i in 0..10 {
            append(&f, &session, &format!("R{i}")).await.unwrap();
        }
        let start = LogPosition {
            session_id: session.clone(),
            seq: 0,
        };
        let page = f
            .log
            .read("cup-1", &session, Some(&start), 4)
            .await
            .unwrap();
        assert_eq!(page.entries.len(), 4);
        assert_eq!(page.entries.last().unwrap().seq, 4);
        // Without the head the follower would think a short page meant it was caught up.
        assert_eq!(page.last_seq, 10);
    }

    #[tokio::test]
    async fn a_follower_holding_nothing_is_told_to_snapshot() {
        let f = fixture();
        let session = open(&f).await;
        append(&f, &session, "Anna").await.unwrap();

        // The log holds what changed *during* this session. A machine with an empty
        // database given only that would be missing every entry made before the race.
        let page = f.log.read("cup-1", &session, None, 100).await.unwrap();
        assert!(page.reset);
        assert!(page.entries.is_empty());
    }

    #[tokio::test]
    async fn a_cursor_from_another_session_is_a_reset() {
        let f = fixture();
        let first = open(&f).await;
        append(&f, &first, "Anna").await.unwrap();
        let second = open(&f).await;
        append(&f, &second, "Béla").await.unwrap();

        // A follower that was mid-race when the laptop handed over. Handing it entries
        // from the new session would leave it holding a mix of two runs of the race.
        let stale = LogPosition {
            session_id: first,
            seq: 1,
        };
        let page = f
            .log
            .read("cup-1", &second, Some(&stale), 100)
            .await
            .unwrap();
        assert!(page.reset);
        assert!(page.entries.is_empty());
    }

    #[tokio::test]
    async fn asking_for_entries_that_were_pruned_is_a_reset() {
        let f = fixture();
        let session = open(&f).await;
        for name in ["Anna", "Béla", "Csaba", "Dóra"] {
            append(&f, &session, name).await.unwrap();
        }
        assert_eq!(f.log.prune("cup-1", &session, 2).await.unwrap(), 2);

        // A follower that was switched off across the pruned window: what it asks for is
        // gone, so it must take a snapshot rather than resume with a hole in it.
        let old = LogPosition {
            session_id: session.clone(),
            seq: 0,
        };
        let page = f
            .log
            .read("cup-1", &session, Some(&old), 100)
            .await
            .unwrap();
        assert!(page.reset, "got {page:?}");

        // One that had already applied everything pruned carries on undisturbed.
        let kept = LogPosition {
            session_id: session.clone(),
            seq: 2,
        };
        let page = f
            .log
            .read("cup-1", &session, Some(&kept), 100)
            .await
            .unwrap();
        assert!(!page.reset);
        assert_eq!(
            page.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [3, 4]
        );
    }

    #[tokio::test]
    async fn appending_to_a_session_that_is_gone_does_not_fail_the_write() {
        let f = fixture();
        // The write still happened on this machine; it is only the log that cannot place
        // it, and refusing the write over that would lose the change entirely.
        assert!(append(&f, "no-such-session", "Anna").await.is_none());
    }

    #[tokio::test]
    async fn a_deletion_replicates_as_a_deletion() {
        let f = fixture();
        let session = open(&f).await;
        f.log
            .append(
                "cup-1",
                &session,
                1,
                ReplicatedOp::DocDelete {
                    plugin_id: "multiday".into(),
                    collection: "competitors".into(),
                    doc_id: "anna".into(),
                },
                Some("uid-anna"),
                Some("intent-7"),
                &actor(),
            )
            .await
            .unwrap();

        let start = LogPosition {
            session_id: session.clone(),
            seq: 0,
        };
        let page = f
            .log
            .read("cup-1", &session, Some(&start), 10)
            .await
            .unwrap();
        assert_eq!(page.entries[0].intent_id.as_deref(), Some("intent-7"));
        assert!(matches!(page.entries[0].op, ReplicatedOp::DocDelete { .. }));
    }
}
