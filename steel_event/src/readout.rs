use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;
use steel_si::{Punch, PunchKind, SiCard};

use crate::audit::Actor;
use uuid::Uuid;

/// Suffix appended to an event's slug to form the SI-readout namespace:
/// `{event_slug}:si_readout`.
pub const SI_READOUT_SUFFIX: &str = "si_readout";

/// Seconds since midnight (`0..86_400`), mirroring `steel_si`'s
/// [`Punch::time_of_day`](steel_si::Punch).
///
/// `steel_si` does not produce absolute datetimes — that needs the event's zero-hour
/// and is left to the caller — so a punch time is stored as raw seconds-of-day.
pub type PunchTime = u32;

/// One punch inside an [`SiReadout`]: when it happened and which control.
///
/// `control` is a string: either a numeric control code (e.g. `"31"`) or one of the
/// special markers `"START"`, `"CHECK"`, `"CLEAR"`, `"FINISH"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadoutPunch {
    /// Seconds since midnight; see [`PunchTime`].
    pub timestamp: PunchTime,
    /// Control code or special marker.
    pub control: String,
}

impl ReadoutPunch {
    /// Builds a punch from a `steel_si` [`Punch`], mapping its kind/code to a control
    /// string. Returns `None` when the source punch carries no time.
    pub fn from_si(p: &Punch) -> Option<Self> {
        let timestamp = p.time_of_day?;
        Some(Self { timestamp, control: control_string(p.kind, p.code) })
    }
}

/// Maps a `steel_si` [`PunchKind`] (+ control code) to a readout control string.
///
/// Control punches become their numeric code; the special kinds become their marker.
fn control_string(kind: PunchKind, code: u16) -> String {
    match kind {
        PunchKind::Control => code.to_string(),
        PunchKind::Start => "START".to_owned(),
        PunchKind::Check => "CHECK".to_owned(),
        PunchKind::Clear => "CLEAR".to_owned(),
        PunchKind::Finish => "FINISH".to_owned(),
    }
}

/// A single SI card readout, belonging to one event.
///
/// Stored as one JSON document under the `{event_slug}:si_readout` namespace, keyed
/// by [`id`](SiReadout::id).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiReadout {
    /// Generated UUID (v4), simple/un-hyphenated form. Also the storage key.
    pub id: String,
    /// The card number, as a string. Optional.
    pub card_number: Option<String>,
    /// Punches in the order they appear on the card.
    pub punches: Vec<ReadoutPunch>,
    /// Which stage this card was read into, from the event's active stage at the moment it
    /// was recorded.
    ///
    /// Stamped once, when the card is read, rather than worked out later: one card carries
    /// a competitor's qualification and their final, and which is which is a fact about
    /// the afternoon rather than something to infer from the punches. `None` for a
    /// single-stage event, and for reads taken before anybody chose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_id: Option<String>,
    /// Whose run this card is, when a person has said so rather than leaving it to the
    /// number on the card.
    ///
    /// A card read normally finds its runner by its number: whoever registered that stick
    /// owns what it recorded. That fails in both directions on any real race day — a hire
    /// card handed out and never written down, a borrowed stick, two people who swapped —
    /// and the desk is the only thing that knows. So this is the desk's answer, and it beats
    /// the number.
    ///
    /// Three states, which is why it is an `Option<String>` and not an id:
    ///
    /// * **Absent** — nobody has said anything, so the card number decides. Every read
    ///   before this existed is in this state, and so is almost every read.
    /// * **A competitor id** — this run is theirs, whatever stick it was recorded on.
    /// * **[`NOBODY`]** — somebody has looked at this read and said it belongs to no
    ///   entry here. Deliberately *not* the same as absent: leaving it absent would let the
    ///   card number hand it straight back to the person it was just taken from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub competitor_id: Option<String>,
    /// Whether this read is the one the round's result comes from, when somebody has said.
    ///
    /// A card read into one round **twice, with different punches** is the case. Identical
    /// punches never get here — [`create_if_new`](SiReadoutStore::create_if_new) recognises
    /// the same read held to the station again and stores nothing — so two reads under one
    /// round are always two different sets of punches, and which of them is the run is a
    /// question only a person can answer: a partial first read that has to be replaced, a
    /// stick somebody else borrowed, or a genuine second run.
    ///
    /// Three states, like [`competitor_id`](Self::competitor_id) and for the same reason:
    ///
    /// * **Absent** — nobody has said, so the round decides. That is every read there has
    ///   ever been.
    /// * **`Some(true)`** — this is the run. It beats whatever the round would have chosen.
    /// * **`Some(false)`** — ignore it. It stays on the log, because it happened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_results: Option<bool>,
    /// When the card was read, as an RFC 3339 instant.
    ///
    /// **Which read came first is a fact about the race**, and it was recoverable only from
    /// the change trail — which a format never sees, and which says when a document was last
    /// *touched* rather than when the card was held to the station. A round that takes the
    /// first read as the run (see `several_runs` in `steel_formats`) needs to know which one
    /// that was, and it has to keep giving the same answer when the row is assigned to
    /// somebody an hour later.
    ///
    /// Absent on every read stored before this existed; the format falls back to the start
    /// punch and then to the id, which is stable if arbitrary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    /// A start or a finish somebody gave **by hand**, in place of the card's own or where it
    /// has none: a free start whose runner forgot to punch the start, a finish unit that was
    /// not there yet. Kept beside [`punches`](Self::punches) rather than written into them —
    /// those are what the card said, and the history of a read should show both. What a
    /// round reads is [`as_run`](Self::as_run). At most one per control, `START` or `FINISH`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_punches: Vec<ReadoutPunch>,
    /// A SIAC's battery as the card reported it at this read — shown on the readout and the
    /// slip so the runner hears about it at the finish rather than at the next race.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_battery: Option<CardBatteryRead>,
}

/// What a SIAC said about its battery when it was read ([`steel_si::card::CardBattery`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardBatteryRead {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub millivolts: Option<u16>,
    /// At or below the card's own threshold.
    pub low: bool,
}

/// The controls a start or a finish can be given by hand for — see
/// [`SiReadout::added_punches`].
pub const HAND_PUNCHES: [&str; 2] = ["START", "FINISH"];

/// What may be given by hand: a start, a finish, or a control by its code (1–1023) — the
/// punch a control's own memory shows and the card does not.
pub fn may_give_by_hand(control: &str) -> bool {
    HAND_PUNCHES.contains(&control) || control.parse::<u16>().is_ok_and(|code| (1..=1023).contains(&code))
}

/// [`SiReadout::competitor_id`] for a read somebody has said belongs to nobody.
///
/// The empty string rather than a word, so it cannot collide with an id and needs no
/// escaping anywhere it is compared.
pub const NOBODY: &str = "";

impl SiReadout {
    /// Builds a new readout with a fresh id. Does not touch the database — see
    /// [`SiReadoutStore::create`].
    pub fn new(card_number: Option<String>, punches: Vec<ReadoutPunch>) -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            card_number,
            punches,
            stage_id: None,
            competitor_id: None,
            in_results: None,
            // Now, because this *is* now: `new` is called as the card comes off the station.
            // A read arriving from a follower keeps the stamp it was made with, since that
            // travels in the document.
            read_at: Some(chrono::Utc::now().to_rfc3339()),
            added_punches: Vec::new(),
            card_battery: None,
        }
    }

    /// The run as a round reads it — [`steel_formats::readouts::as_run`], the one rule for
    /// the server and the browser.
    pub fn as_run(&self) -> SiReadout {
        if self.added_punches.is_empty() {
            return self.clone();
        }
        serde_json::to_value(self)
            .ok()
            .and_then(|read| serde_json::from_value(steel_formats::readouts::as_run(&read)).ok())
            .unwrap_or_else(|| self.clone())
    }

    /// A stable fingerprint of what was on the card: the number and every punch.
    ///
    /// Two reads with the same fingerprint are the *same read of the same card*, however
    /// many times the operator held it to the station and whatever ids were generated in
    /// between. Two reads with different fingerprints are two runs — the card was cleared
    /// and used again, or the first read was partial — and both are kept.
    ///
    /// This is the distinction the rest of the orienteering world draws too: identical
    /// data means "already downloaded, print the splits again", different data means a
    /// second competitor on the same card.
    ///
    /// The id is deliberately not part of it. The id says which record this is; the
    /// fingerprint says which *read* it is, and a re-read after a lost response produces a
    /// new id for a read that already happened.
    pub fn fingerprint(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.card_number.hash(&mut hasher);
        for punch in &self.punches {
            punch.timestamp.hash(&mut hasher);
            punch.control.hash(&mut hasher);
        }
        format!("{:016x}", hasher.finish())
    }

    /// Builds a readout from a decoded `steel_si` [`SiCard`]: card number stringified,
    /// and every timed punch (clear, check, start, controls, finish) collected in card
    /// order.
    pub fn from_card(card: &SiCard) -> Self {
        let mut punches = Vec::new();
        for p in [&card.clear, &card.check, &card.start] {
            if let Some(p) = p.as_ref().and_then(ReadoutPunch::from_si) {
                punches.push(p);
            }
        }
        punches.extend(card.punches.iter().filter_map(ReadoutPunch::from_si));
        if let Some(p) = card.finish.as_ref().and_then(ReadoutPunch::from_si) {
            punches.push(p);
        }
        let mut read = Self::new(Some(card.number.to_string()), punches);
        read.card_battery = card.battery.map(|b| CardBatteryRead { millivolts: b.millivolts, low: b.low });
        read
    }
}

/// A thin store for [`SiReadout`] documents, scoped per event by the event slug.
///
/// Every write is tracked by `steel_core`, so creates/deletes are recorded in the
/// change log and are revertible.
pub struct SiReadoutStore {
    core: Core,
}

impl SiReadoutStore {
    /// Wraps an open [`Core`].
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Borrow the underlying [`Core`].
    pub fn core(&self) -> &Core {
        &self.core
    }

    /// The namespace for an event's readouts: `{event_slug}:si_readout`.
    pub fn namespace(event_slug: &str) -> String {
        format!("{event_slug}:{SI_READOUT_SUFFIX}")
    }

    /// The index from a card's contents to the readout already holding them.
    ///
    /// Separate from the readouts themselves so that finding a duplicate is one lookup
    /// rather than a scan of every card read so far — and the scan would happen at the
    /// finish line, at the busiest moment of the day.
    fn fingerprint_namespace(event_slug: &str) -> String {
        format!("{event_slug}:{SI_READOUT_SUFFIX}_fp")
    }

    /// The readout already holding this card's contents, if there is one.
    pub async fn identical(
        &self,
        event_slug: &str,
        readout: &SiReadout,
    ) -> Result<Option<SiReadout>> {
        let Some(id) = self
            .core
            .get::<String>(&Self::fingerprint_namespace(event_slug), &readout.fingerprint())
            .await?
        else {
            return Ok(None);
        };
        // The index can outlive what it points at — a readout deleted by a manager leaves
        // its fingerprint behind — so the answer is only a duplicate if the record is
        // still there.
        self.get(event_slug, &id).await
    }

    /// Persists a readout under `event_slug`. Returns the stored document.
    ///
    /// **A card whose contents are already stored is not stored again**: the existing
    /// readout comes back instead. An operator who holds the same card to the station
    /// twice — because the first read did not appear to take, or because a response was
    /// lost and the change was retried — has not produced a second run, and recording one
    /// would put the competitor in the results twice with no way to tell which is real.
    ///
    /// The same card with *different* punches is a different read and is stored: the card
    /// was cleared and used again, which at a training event is routine.
    pub async fn create(
        &self,
        event_slug: &str,
        readout: SiReadout,
        actor: &Actor,
    ) -> Result<SiReadout> {
        Ok(self.create_if_new(event_slug, readout, actor).await?.0)
    }

    /// As [`create`](Self::create), and says whether anything was actually stored.
    ///
    /// The flag is what stops a duplicate read from being replicated to every follower
    /// and written into the audit trail as if a competitor had finished twice.
    pub async fn create_if_new(
        &self,
        event_slug: &str,
        readout: SiReadout,
        actor: &Actor,
    ) -> Result<(SiReadout, bool)> {
        self.create_noted(event_slug, readout, actor, serde_json::Value::Null).await
    }

    /// As [`create`](Self::create), for a read a machine running the race sent up: recorded
    /// under its own author and act, with the push it came in (`synced`) beside them — see
    /// `master_http::master_sync`.
    pub async fn create_synced(
        &self,
        event_slug: &str,
        readout: SiReadout,
        actor: &Actor,
        synced: serde_json::Value,
    ) -> Result<SiReadout> {
        Ok(self.create_noted(event_slug, readout, actor, serde_json::json!({ "synced": synced })).await?.0)
    }

    /// [`create_if_new`](Self::create_if_new), with `extra` in the change's context.
    async fn create_noted(
        &self,
        event_slug: &str,
        mut readout: SiReadout,
        actor: &Actor,
        extra: serde_json::Value,
    ) -> Result<(SiReadout, bool)> {
        // **Stamped here, not only where a card comes off a station.** A read arrives three
        // ways — a station sync, a run typed in by hand, a demo event's invented field — and
        // only the first goes through `SiReadout::new`; the other two are deserialised from
        // whatever the caller posted, which carries no stamp. Without this the round's rule
        // for "which read came first" fell through to the ids, which is stable and arbitrary,
        // and a hand-entered correction could take over the result it was meant to be asked
        // about. A read that already has one keeps it: that is a read replicated from another
        // machine, and when *it* was read is a fact about the race, not about this server.
        if readout.read_at.is_none() {
            readout.read_at = Some(chrono::Utc::now().to_rfc3339());
        }
        if let Some(existing) = self.identical(event_slug, &readout).await? {
            tracing::debug!(
                card = existing.card_number.as_deref().unwrap_or("(none)"),
                readout = %existing.id,
                "this card has already been read; keeping the first read"
            );
            return Ok((existing, false));
        }

        self.core
            .set(
                &Self::namespace(event_slug),
                &readout.id,
                &readout,
                actor.context_with("create_si_readout", extra),
            )
            .await?;
        // Indexed after the readout exists, so a crash between the two leaves an index
        // that is merely incomplete — the next identical read stores a second copy, which
        // is the old behaviour — rather than one pointing at nothing.
        self.core
            .set_untracked(
                &Self::fingerprint_namespace(event_slug),
                &readout.fingerprint(),
                &readout.id,
            )
            .await?;
        Ok((readout, true))
    }

    /// Fetches a readout by id, or `None` if it does not exist.
    pub async fn get(&self, event_slug: &str, id: &str) -> Result<Option<SiReadout>> {
        self.core.get(&Self::namespace(event_slug), id).await
    }

    /// Lists every readout for `event_slug`. Order is unspecified.
    pub async fn list(&self, event_slug: &str) -> Result<Vec<SiReadout>> {
        let pairs = self
            .core
            .get_by_prefix::<SiReadout>(&Self::namespace(event_slug), "", "$")
            .await?;
        Ok(pairs.into_iter().map(|(_, r)| r).collect())
    }

    /// Says whose run a card is, or that it is nobody's.
    ///
    /// `competitor` is the entry it belongs to, or `None` for [`NOBODY`] — a read somebody
    /// has looked at and detached. There is deliberately no way back to "let the card
    /// number decide": once a person has answered the question the number does not get to
    /// overrule them, and putting a read back where it was is assigning it to that person
    /// again.
    ///
    /// The punches are not touched and cannot be. What a card recorded is what happened;
    /// this is only about whose afternoon it was.
    pub async fn assign(
        &self,
        event_slug: &str,
        id: &str,
        competitor: Option<&str>,
        actor: &Actor,
    ) -> Result<Option<SiReadout>> {
        if self.get(event_slug, id).await?.is_none() {
            return Ok(None);
        }
        let value = competitor.unwrap_or(NOBODY).to_owned();
        self.core
            .set_path(
                &Self::namespace(event_slug),
                id,
                "$.competitor_id",
                &value,
                actor.context_with(
                    "assign_si_readout",
                    serde_json::json!({ "competitor_id": value }),
                ),
            )
            .await?;
        self.get(event_slug, id).await
    }

    /// Says which round of the event a card's run was, when somebody at the desk knows.
    ///
    /// Separate from [`assign`](Self::assign) because they are separate answers to separate
    /// questions — *whose* run and *which* run — and a read routinely gets one without the
    /// other: a card that matches an entry perfectly well can still be the wrong round, and
    /// a card belonging to nobody has no round to work out until it belongs to somebody.
    ///
    /// `None` clears the stamp, which puts the read back under whatever rule the format
    /// applies to an unstamped one — for the formats that decide by the run's position on
    /// the card, that is the position deciding again. That is deliberately *not* the same as
    /// [`assign`](Self::assign), where there is no way back to letting the number decide:
    /// a stage is a filing decision and filing decisions are reversible, while saying whose
    /// run it was is a person's answer about a person.
    pub async fn set_stage(
        &self,
        event_slug: &str,
        id: &str,
        stage: Option<&str>,
        actor: &Actor,
    ) -> Result<Option<SiReadout>> {
        if self.get(event_slug, id).await?.is_none() {
            return Ok(None);
        }
        let value = stage.map(str::to_owned);
        self.core
            .set_path(
                &Self::namespace(event_slug),
                id,
                "$.stage_id",
                &value,
                actor.context_with(
                    "stage_si_readout",
                    serde_json::json!({ "stage_id": value }),
                ),
            )
            .await?;
        self.get(event_slug, id).await
    }

    /// Says whether this read is the one a round's result comes from, or clears the answer.
    ///
    /// The mirror of [`assign`](Self::assign) and [`set_stage`](Self::set_stage) for the
    /// third thing only a person can settle — see [`SiReadout::in_results`]. `None` puts the
    /// question back to the round.
    pub async fn set_in_results(
        &self,
        event_slug: &str,
        id: &str,
        wanted: Option<bool>,
        actor: &Actor,
    ) -> Result<Option<SiReadout>> {
        if self.get(event_slug, id).await?.is_none() {
            return Ok(None);
        }
        self.core
            .set_path(
                &Self::namespace(event_slug),
                id,
                "$.in_results",
                &wanted,
                actor.context_with(
                    "decide_si_readout",
                    serde_json::json!({ "in_results": wanted }),
                ),
            )
            .await?;
        self.get(event_slug, id).await
    }

    /// Brings a read this copy already holds up to the one another machine sent: the answers
    /// a desk gives about a read after it lands — whose run it was, which round it is filed
    /// in, whether it counts, a start or finish given by hand. The punches are what the card
    /// said and never change, so a copy that skipped a read it already had kept the card and
    /// lost every answer given about it afterwards: the runner named at the finish never
    /// reached the cloud's results.
    ///
    /// Whose run travels only as a statement (`Some`): an absence is "nobody has said", and
    /// copying it over a name would turn "this is Anna's" into "this is nobody's". The round
    /// and the decision travel as they are — clearing either is itself a decision a desk makes.
    /// Answers whether anything moved.
    pub async fn carry_answers(&self, event_slug: &str, held: &SiReadout, sent: &SiReadout, actor: &Actor) -> Result<bool> {
        let mut moved = false;
        if sent.competitor_id.is_some() && held.competitor_id != sent.competitor_id {
            self.assign(event_slug, &held.id, sent.competitor_id.as_deref(), actor).await?;
            moved = true;
        }
        if held.stage_id != sent.stage_id {
            self.set_stage(event_slug, &held.id, sent.stage_id.as_deref(), actor).await?;
            moved = true;
        }
        if held.in_results != sent.in_results {
            self.set_in_results(event_slug, &held.id, sent.in_results, actor).await?;
            moved = true;
        }
        if held.added_punches != sent.added_punches {
            self.set_added_punches(event_slug, &held.id, &sent.added_punches, actor.context("punch_si_readout")).await?;
            moved = true;
        }
        Ok(moved)
    }

    /// Gives a start, a finish or a control by hand, replacing the one given before for that
    /// control; `None` takes it away again, back to what the card says. See
    /// [`SiReadout::added_punches`].
    pub async fn set_added_punch(
        &self,
        event_slug: &str,
        id: &str,
        control: &str,
        timestamp: Option<PunchTime>,
        actor: &Actor,
    ) -> Result<Option<SiReadout>> {
        let Some(held) = self.get(event_slug, id).await? else {
            return Ok(None);
        };
        let mut added: Vec<ReadoutPunch> = held.added_punches.into_iter().filter(|p| p.control != control).collect();
        if let Some(timestamp) = timestamp {
            added.push(ReadoutPunch { timestamp, control: control.to_owned() });
        }
        added.sort_by_key(|p| (p.control != "START", p.control == "FINISH", p.timestamp));
        self.set_added_punches(event_slug, id, &added, actor.context_with(
            "punch_si_readout",
            serde_json::json!({ "control": control, "timestamp": timestamp }),
        ))
        .await
    }

    async fn set_added_punches(
        &self,
        event_slug: &str,
        id: &str,
        added: &[ReadoutPunch],
        context: serde_json::Value,
    ) -> Result<Option<SiReadout>> {
        self.core.set_path(&Self::namespace(event_slug), id, "$.added_punches", &added, context).await?;
        self.get(event_slug, id).await
    }

    /// Moves every punch on an SI5 read by twelve hours, back or forward — for when the half of
    /// the day the page placed it in was wrong. An SI5 keeps a 12-hour clock with no AM/PM, and
    /// the page decides the half (`steel_ui/src/api/stationReads.ts`); this is the person at
    /// the desk overruling it. Times stay times of day, so 22:00 forward is 10:00.
    ///
    /// The card's fingerprint is left as it was taken, so reading the same card again is still
    /// the same read rather than a second run. `Err` for any card but an SI5: no other family
    /// can be twelve hours out, since each punch carries its own AM/PM.
    pub async fn shift_half_day(
        &self,
        event_slug: &str,
        id: &str,
        forward: bool,
        actor: &Actor,
    ) -> Result<Option<SiReadout>> {
        let Some(readout) = self.get(event_slug, id).await? else {
            return Ok(None);
        };
        let card = readout.card_number.as_deref().and_then(|n| n.trim().parse::<u32>().ok());
        if !card.is_some_and(|n| steel_si::CardFamily::from_number(n) == steel_si::CardFamily::Si5) {
            anyhow::bail!("only an SI5 keeps twelve-hour times; card {} cannot be twelve hours out",
                readout.card_number.as_deref().unwrap_or("—"));
        }
        let punches = shifted_half_day(&readout.punches, forward);
        self.core
            .set_path(
                &Self::namespace(event_slug),
                id,
                "$.punches",
                &punches,
                actor.context_with(
                    "shift_si_readout",
                    serde_json::json!({ "hours": if forward { 12 } else { -12 } }),
                ),
            )
            .await?;
        self.get(event_slug, id).await
    }

    /// Stores a readout exactly as given, over whatever holds its id — for putting an event
    /// back to a backup (`crate::restore`), where the file's copy is the one wanted, its
    /// runner and round included. Indexed like a fresh read, so the same card read again
    /// afterwards is still recognised.
    pub async fn put(&self, event_slug: &str, readout: &SiReadout, actor: &Actor) -> Result<()> {
        self.core
            .set(
                &Self::namespace(event_slug),
                &readout.id,
                readout,
                actor.context("restore_si_readout"),
            )
            .await?;
        self.core
            .set_untracked(
                &Self::fingerprint_namespace(event_slug),
                &readout.fingerprint(),
                &readout.id,
            )
            .await
    }

    /// Deletes a readout by id. Deleting an absent readout is a no-op.
    pub async fn delete(&self, event_slug: &str, id: &str, actor: &Actor) -> Result<()> {
        self.core
            .delete(
                &Self::namespace(event_slug),
                id,
                actor.context("delete_si_readout"),
            )
            .await
    }
}

/// Every punch twelve hours later (`forward`) or earlier, wrapped round midnight — see
/// [`SiReadoutStore::shift_half_day`].
pub fn shifted_half_day(punches: &[ReadoutPunch], forward: bool) -> Vec<ReadoutPunch> {
    const DAY: i64 = 24 * 60 * 60;
    const HALF: i64 = DAY / 2;
    punches
        .iter()
        .map(|p| ReadoutPunch {
            timestamp: (i64::from(p.timestamp) + if forward { HALF } else { -HALF }).rem_euclid(DAY) as PunchTime,
            control: p.control.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_string_mapping() {
        assert_eq!(control_string(PunchKind::Control, 31), "31");
        assert_eq!(control_string(PunchKind::Start, 0), "START");
        assert_eq!(control_string(PunchKind::Check, 0), "CHECK");
        assert_eq!(control_string(PunchKind::Clear, 0), "CLEAR");
        assert_eq!(control_string(PunchKind::Finish, 0), "FINISH");
    }

    fn punch(kind: PunchKind, code: u16, time_of_day: Option<u32>) -> Punch {
        Punch { kind, code, time_of_day, day_of_week: None }
    }

    #[test]
    fn from_si_skips_timeless_punch() {
        let timed = punch(PunchKind::Control, 45, Some(3_600));
        let timeless = punch(PunchKind::Control, 45, None);
        assert_eq!(
            ReadoutPunch::from_si(&timed),
            Some(ReadoutPunch { timestamp: 3_600, control: "45".to_owned() })
        );
        assert_eq!(ReadoutPunch::from_si(&timeless), None);
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn the_same_card_read_twice_is_one_read() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("readouts.redb")).unwrap();
        let store = SiReadoutStore::new(core);
        let slug = "cup-1";
        let punches = vec![
            ReadoutPunch { timestamp: 100, control: "START".to_owned() },
            ReadoutPunch { timestamp: 200, control: "31".to_owned() },
            ReadoutPunch { timestamp: 300, control: "FINISH".to_owned() },
        ];

        let (first, is_new) = store
            .create_if_new(slug, SiReadout::new(Some("123456".into()), punches.clone()), &Actor::system())
            .await
            .unwrap();
        assert!(is_new);

        // The operator holds the card to the station again, because the first read did
        // not appear to take. A fresh id, the same card: not a second run.
        let (again, is_new) = store
            .create_if_new(slug, SiReadout::new(Some("123456".into()), punches.clone()), &Actor::system())
            .await
            .unwrap();
        assert!(!is_new, "a re-read is not a new run");
        assert_eq!(again.id, first.id, "and it is the same record");
        assert_eq!(store.list(slug).await.unwrap().len(), 1);
    }

    /// The desk saying which round a read was, and taking it back.
    ///
    /// Clearing has to work, and that is the difference from [`SiReadoutStore::assign`]:
    /// filing a read under a round is a decision about paperwork, and paperwork decisions
    /// are reversible. Where a format works the round out from the run's position on the
    /// card, clearing the stamp is what hands it back to that rule.
    #[cfg(feature = "local")]
    #[tokio::test]
    async fn a_read_can_be_filed_under_a_round_and_taken_back_out() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("readouts.redb")).unwrap();
        let store = SiReadoutStore::new(core);
        let slug = "cup-1";
        let (stored, _) = store
            .create_if_new(
                slug,
                SiReadout::new(
                    Some("123456".into()),
                    vec![ReadoutPunch { timestamp: 100, control: "START".to_owned() }],
                ),
                &Actor::system(),
            )
            .await
            .unwrap();
        assert_eq!(stored.stage_id, None, "nothing files a read on its way in");

        let filed = store
            .set_stage(slug, &stored.id, Some("final"), &Actor::system())
            .await
            .unwrap()
            .expect("the read is there");
        assert_eq!(filed.stage_id.as_deref(), Some("final"));

        let cleared = store
            .set_stage(slug, &stored.id, None, &Actor::system())
            .await
            .unwrap()
            .expect("still there");
        assert_eq!(cleared.stage_id, None, "and the format decides again");

        // The punches are not the round's business in either direction.
        assert_eq!(cleared.punches.len(), 1);
        assert!(
            store.set_stage(slug, "no-such-read", Some("final"), &Actor::system())
                .await
                .unwrap()
                .is_none(),
            "a read that is not there is not created by filing it",
        );
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn the_same_card_with_different_punches_is_a_second_run() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("readouts.redb")).unwrap();
        let store = SiReadoutStore::new(core);
        let slug = "cup-1";

        store
            .create(
                slug,
                SiReadout::new(
                    Some("123456".into()),
                    vec![ReadoutPunch { timestamp: 100, control: "31".to_owned() }],
                ),
                &Actor::system(),
            )
            .await
            .unwrap();
        // Cleared and used again by the next person — routine at a training event, and
        // the one case where two records for one card number are right.
        let (second, is_new) = store
            .create_if_new(
                slug,
                SiReadout::new(
                    Some("123456".into()),
                    vec![ReadoutPunch { timestamp: 900, control: "31".to_owned() }],
                ),
                &Actor::system(),
            )
            .await
            .unwrap();
        assert!(is_new);
        assert_eq!(store.list(slug).await.unwrap().len(), 2);
        assert!(store.identical(slug, &second).await.unwrap().is_some());
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn a_deleted_readout_does_not_block_the_card_being_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("readouts.redb")).unwrap();
        let store = SiReadoutStore::new(core);
        let slug = "cup-1";
        let punches = vec![ReadoutPunch { timestamp: 100, control: "31".to_owned() }];

        let first = store
            .create(slug, SiReadout::new(Some("123456".into()), punches.clone()), &Actor::system())
            .await
            .unwrap();
        store.delete(slug, &first.id, &Actor::system()).await.unwrap();

        // The index still names the deleted record. A card that has to be read again
        // after somebody removed the first read must go in, or the deletion would be
        // permanent by accident.
        let (again, is_new) = store
            .create_if_new(slug, SiReadout::new(Some("123456".into()), punches), &Actor::system())
            .await
            .unwrap();
        assert!(is_new);
        assert_eq!(store.list(slug).await.unwrap().len(), 1);
        assert_ne!(again.id, first.id);
    }

    #[test]
    fn a_fingerprint_is_about_the_card_and_not_the_record() {
        let punches = vec![ReadoutPunch { timestamp: 100, control: "31".to_owned() }];
        let a = SiReadout::new(Some("123456".into()), punches.clone());
        let b = SiReadout::new(Some("123456".into()), punches.clone());
        assert_ne!(a.id, b.id, "two records");
        assert_eq!(a.fingerprint(), b.fingerprint(), "one read");

        let other_card = SiReadout::new(Some("654321".into()), punches);
        assert_ne!(a.fingerprint(), other_card.fingerprint());
        let other_time = SiReadout::new(
            Some("123456".into()),
            vec![ReadoutPunch { timestamp: 101, control: "31".to_owned() }],
        );
        assert_ne!(a.fingerprint(), other_time.fingerprint());
    }

    #[test]
    fn a_half_day_wraps_round_midnight() {
        let punches = vec![
            ReadoutPunch { timestamp: 600, control: "START".to_owned() },
            ReadoutPunch { timestamp: 50_000, control: "31".to_owned() },
        ];
        let forward = shifted_half_day(&punches, true);
        assert_eq!(forward.iter().map(|p| p.timestamp).collect::<Vec<_>>(), vec![43_800, 6_800]);
        assert_eq!(shifted_half_day(&forward, false), punches, "back again is where it started");
        assert_eq!(forward[1].control, "31");
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn an_si5_moves_half_a_day_and_stays_the_same_read() {
        let dir = tempfile::tempdir().unwrap();
        let store = SiReadoutStore::new(Core::open(dir.path().join("readouts.redb")).unwrap());
        let slug = "alpha-cup-1a2b3c4d";
        let actor = Actor::user("test-actor");
        let read = |card: &str| {
            SiReadout::new(
                Some(card.to_owned()),
                vec![
                    ReadoutPunch { timestamp: 300, control: "START".to_owned() },
                    ReadoutPunch { timestamp: 900, control: "FINISH".to_owned() },
                ],
            )
        };

        let (stored, _) = store.create_if_new(slug, read("12345"), &actor).await.unwrap();
        let moved = store.shift_half_day(slug, &stored.id, true, &actor).await.unwrap().unwrap();
        assert_eq!(moved.punches.iter().map(|p| p.timestamp).collect::<Vec<_>>(), vec![43_500, 44_100]);
        assert_eq!(moved.card_number, stored.card_number);

        // The card read once more, as it comes off the card: still the read that was moved.
        let (again, is_new) = store.create_if_new(slug, read("12345"), &actor).await.unwrap();
        assert!(!is_new, "a second run appeared");
        assert_eq!(again.id, stored.id);

        // Any other family carries its own AM/PM and is refused.
        let (si8, _) = store.create_if_new(slug, read("2100100"), &actor).await.unwrap();
        assert!(store.shift_half_day(slug, &si8.id, true, &actor).await.is_err());
        assert!(store.shift_half_day(slug, "nope", true, &actor).await.unwrap().is_none());
    }

    #[test]
    fn namespace_format() {
        assert_eq!(SiReadoutStore::namespace("alpha-cup-1a2b3c4d"), "alpha-cup-1a2b3c4d:si_readout");
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn create_get_list_delete_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("readouts.redb")).unwrap();
        let store = SiReadoutStore::new(core);
        let slug = "alpha-cup-1a2b3c4d";

        let r = store
            .create(
                slug,
                SiReadout::new(
                    Some("123456".to_owned()),
                    vec![
                        ReadoutPunch { timestamp: 100, control: "START".to_owned() },
                        ReadoutPunch { timestamp: 200, control: "31".to_owned() },
                    ],
                ),
                &Actor::user("test-actor"),
            )
            .await
            .unwrap();

        assert_eq!(store.get(slug, &r.id).await.unwrap().as_ref(), Some(&r));
        assert!(store.get("other-event", &r.id).await.unwrap().is_none());
        assert_eq!(store.list(slug).await.unwrap(), vec![r.clone()]);

        store.delete(slug, &r.id, &Actor::user("test-actor")).await.unwrap();
        assert!(store.get(slug, &r.id).await.unwrap().is_none());
        assert!(store.list(slug).await.unwrap().is_empty());
    }

    #[test]
    fn from_card_collects_timed_punches_in_order() {
        let card = SiCard {
            number: 654321,
            family: steel_si::CardFamily::Si8,
            clear: Some(punch(PunchKind::Clear, 0, Some(10))),
            check: Some(punch(PunchKind::Check, 0, Some(20))),
            start: Some(punch(PunchKind::Start, 0, Some(30))),
            punches: vec![
                punch(PunchKind::Control, 31, Some(40)),
                punch(PunchKind::Control, 32, None), // timeless → skipped
                punch(PunchKind::Control, 33, Some(50)),
            ],
            finish: Some(punch(PunchKind::Finish, 0, Some(60))),
            battery: None,
        };

        let r = SiReadout::from_card(&card);
        assert_eq!(r.card_number, Some("654321".to_owned()));
        let controls: Vec<&str> = r.punches.iter().map(|p| p.control.as_str()).collect();
        assert_eq!(controls, ["CLEAR", "CHECK", "START", "31", "33", "FINISH"]);
        let times: Vec<u32> = r.punches.iter().map(|p| p.timestamp).collect();
        assert_eq!(times, [10, 20, 30, 40, 50, 60]);
    }
}
