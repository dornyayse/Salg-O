//! Moving an event from one format to another, without going behind the application's back.
//!
//! A format's shape changes — two hardcoded rounds become rounds that are documents, a course
//! stops living on the class — and the events that ran on the old shape are still there. Until
//! this existed the answer was a script talking to `redis-cli`
//! (`scripts/migrate-orienteering-to-multiday.py`), which is wrong in a way that is invisible
//! until it costs a race: a write straight into the store is not seen by the change tracker, so
//! it appears in no history, is copied to no follower, and reaches a laptop mastering that event
//! never. The race carries on with the shape it had, and the two databases have quietly parted.
//!
//! So a migration is an ordinary act of the application: authorised, tracked, replicated, and
//! **undoable by the machinery that already undoes things**.
//!
//! # The three decisions
//!
//! **A migration is a pure function.** [`Migration::plan`] is handed what the event holds and
//! returns what should be written — no store, no clock, no ids of its own. That is what makes
//! the dry run and the real run the same code rather than two descriptions of one intention,
//! and what lets a migration be tested against a fixture the way a format's `compute` is.
//!
//! **It is additive, plus one flip.** The new documents go into the new format's namespace,
//! which is a different set of keys; the old ones are left exactly where they are. Then the
//! event's schema is flipped, and the old documents become invisible — not run, not exported,
//! not listed. Nothing is deleted, so a migration that turns out to be wrong has left the
//! evidence in place, and a second attempt starts from the same ground as the first.
//!
//! **The way back is an operation.** Every write is stamped with one [`Operation`], so the whole
//! migration is one line in the event's history and `POST .../operations/{id}/revert` puts it
//! back — refusing, as it always does, if anything it touched has been edited since. There is no
//! separate undo here because there should not be a second one.
//!
//! Ids are derived rather than generated ([`stable_id`]), so running a migration twice writes the
//! same documents rather than a second set of them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::audit::{Actor, Operation};
use crate::event::{Event, EventSchemaBinding};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// What the event holds, as a migration is told it.
///
/// Everything a plan may read and nothing else: no membership, no visibility, no lease. A
/// migration rearranges a race's data; who may see the race is not its business.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub event_id: String,
    pub event_name: String,
    /// The schema the event is on now, and the organiser's answers to it.
    pub schema: Option<EventSchemaBinding>,
    /// Collection name → documents, from the **old** format's namespace.
    pub documents: BTreeMap<String, Vec<Value>>,
    /// Every card read on this event, so a plan can re-stamp which round they belong to.
    pub readouts: Vec<ReadoutRef>,
    /// The preset the event has as its base, if any.
    pub preset: Option<crate::event::PresetRef>,
}

impl Source {
    /// One collection's documents, or nothing where the format never had it.
    pub fn collection(&self, name: &str) -> &[Value] {
        self.documents.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    /// One config answer as it was stored.
    pub fn config(&self, key: &str) -> Option<&Value> {
        self.schema.as_ref()?.config.get(key)
    }
}

/// A card read, as much of one as a plan needs to decide which round it belongs to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadoutRef {
    pub id: String,
    /// Absent on a read the station could not put a number to, which is a real state and
    /// not one a migration may drop: an unclaimed card is evidence of a run.
    pub card_number: Option<String>,
    /// Which round it is filed under now — one of the old format's stage ids.
    pub stage_id: Option<String>,
}

/// What a round's `starts_from` says when it is run as a chase.
///
/// The string `steel_formats::multiday::stage` reads. Repeated rather than imported because a
/// migration plan is this crate's and the format crate does not depend on it — and one word
/// in two places is cheaper than a dependency edge that points the wrong way.
pub const CHASE: &str = "chase";

/// One document the migration would write.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocWrite {
    pub collection: String,
    /// Derived rather than generated, so running twice writes this same document again
    /// instead of a second one. See [`stable_id`].
    pub id: String,
    pub doc: Value,
}

/// A card read the migration would file under a different round.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadoutStamp {
    pub readout_id: String,
    /// The round it should belong to afterwards, or `None` to unfile it.
    pub stage_id: Option<String>,
}

/// What a migration would do, in full, before any of it is done.
///
/// This *is* the dry run: the route returns it unchanged, and applying it is walking it. A
/// summary computed separately would be a second description of one intention, free to
/// disagree with what actually happens.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Plan {
    pub writes: Vec<DocWrite>,
    pub readouts: Vec<ReadoutStamp>,
    /// What the event's schema becomes.
    pub schema: Option<EventSchemaBinding>,
    /// Things a person should know before pressing it — a course that could not be carried
    /// over, an entry with no class. Not errors: a plan that says nothing about what it could
    /// not do is how somebody finds out at a finish tent.
    #[serde(default)]
    pub notes: Vec<String>,
    /// What stops it: somebody has to change something by hand first. A plan with any is not
    /// applied, automatically or otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<String>,
    /// The preset the event gets as its base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<crate::event::PresetRef>,
}

/// One way from one shape to another.
///
/// Implementors live in [`crate::migrations`] — not beside their format, because
/// `steel_formats` does not depend on this crate.
pub trait Migration: Sync + Send {
    /// Stable, and part of the route — so it is written down once and never renamed.
    fn id(&self) -> &'static str;
    /// What to call it on the screen offering it.
    fn label(&self) -> &'static str;
    /// What it does and what it cannot carry over, for the person deciding.
    fn describe(&self) -> &'static str;
    /// The steel version that introduced it, for a migration that brings an event's data up to
    /// date rather than moving it to another format. Offered to an event whose data is older
    /// ([`Event::data_version`]) — and running it moves the event to this version. `None` for
    /// a move between formats, offered by schema alone.
    fn version(&self) -> Option<&'static str> {
        None
    }
    /// The format and schema an event must be on for this to be offered. `None` as the schema
    /// means any schema of that format.
    fn from(&self) -> (&'static str, Option<&'static str>);
    /// The format and schema it moves the event onto.
    fn to(&self) -> (&'static str, &'static str);
    /// Whether it is for this event, beyond its format and version. `today` is `YYYY-MM-DD`.
    fn applies(&self, _event: &Event, _today: &str) -> bool {
        true
    }
    /// Which of the **old** format's collections the plan needs to be given.
    fn reads(&self) -> &'static [&'static str];
    /// What should be written. Pure — see the module header.
    fn plan(&self, source: &Source) -> Result<Plan, String>;
}

/// Every migration this build knows.
///
/// A slice rather than a registry that can be added to at runtime: a migration is code that
/// rewrites somebody's race, and the set of them is a property of the version they are
/// running, which is a thing support can ask for over the phone.
pub fn all() -> &'static [&'static dyn Migration] {
    crate::migrations::all()
}

/// The migrations offered for one event, which is those whose `from` it matches.
pub fn offered_for(event: &Event) -> Vec<&'static dyn Migration> {
    let Some(schema) = event.schema.as_ref() else {
        return Vec::new();
    };
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    all()
        .iter()
        .copied()
        .filter(|m| {
            let (format, from_schema) = m.from();
            (format == ANY_FORMAT || schema.plugin_id == format)
                && from_schema.is_none_or(|want| schema.schema_id == want)
                && wanted(*m, event)
                && m.applies(event, &today)
        })
        .collect()
}

/// Whether an event still has `migration` to run: older data than the version that brought it — or a
/// format there is no staying on, whatever version the event was made by.
fn wanted(migration: &dyn Migration, event: &Event) -> bool {
    let (from, _) = migration.from();
    let leaves = from != ANY_FORMAT && from != migration.to().0;
    leaves || migration.version().is_none_or(|v| needs(event, v))
}

/// What [`Migration::from`] names for a migration offered to an event on any format.
pub const ANY_FORMAT: &str = "*";

/// Whether an event's data is older than `version`: made before it and not migrated to it.
/// An event that records no version predates them all.
pub fn needs(event: &Event, version: &str) -> bool {
    event.data_version().is_none_or(|have| version_lt(have, version))
}

/// `a < b` for `0.8.3`-style versions; a pre-release or build suffix is ignored.
pub fn version_lt(a: &str, b: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        v.split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect()
    }
    parts(a) < parts(b)
}

/// A document id derived from what it is, rather than invented.
///
/// Two properties, and the second is the one that matters: a dry run and the run after it
/// name the same documents, and **running a migration twice writes the same documents rather
/// than a second set of them**. A generated id would make the second attempt at a
/// half-finished migration produce two of every round.
///
/// Hex of a hash, so it is charset-safe in a storage key the way every other id here is.
pub fn stable_id(parts: &[&str]) -> String {
    // FNV-1a, 128-bit. Not a cryptographic question: this needs to be stable across builds
    // and machines and to not collide within one event, and a named hash from a dependency
    // would be a dependency for one property.
    let mut hash: u128 = 0x6c62272e07bb014262b821756295c58d;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= u128::from(*byte);
            hash = hash.wrapping_mul(0x0000000001000000000000000000013b);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000000001000000000000000000013b);
    }
    format!("{hash:032x}")
}

/// What the event holds, read out of the store for a migration to be planned against.
pub async fn source_of(
    services: &Services,
    event: &Event,
    migration: &dyn Migration,
) -> ApiResult<Source> {
    let (from_format, _) = migration.from();
    let mut documents = BTreeMap::new();
    for collection in migration.reads() {
        let ns = crate::format_host::data_namespace(&event.slug, from_format, collection);
        let docs: Vec<Value> = services
            .events
            .core()
            .get_by_prefix::<Value>(&ns, "", "$")
            .await?
            .into_iter()
            .map(|(_, doc)| doc)
            .collect();
        documents.insert((*collection).to_owned(), docs);
    }

    let readouts = services
        .readouts
        .list(&event.slug)
        .await?
        .into_iter()
        .map(|r| ReadoutRef {
            id: r.id.clone(),
            card_number: r.card_number.clone(),
            stage_id: r.stage_id.clone(),
        })
        .collect();

    Ok(Source {
        event_id: event.id.clone(),
        event_name: event.name.clone(),
        schema: event.schema.clone(),
        documents,
        readouts,
        preset: event.preset.clone(),
    })
}

/// What a migration would do to this event, having read what it holds.
pub async fn plan_for(
    services: &Services,
    event: &Event,
    migration: &dyn Migration,
) -> ApiResult<Plan> {
    let source = source_of(services, event, migration).await?;
    migration.plan(&source).map_err(ApiError::BadRequest)
}

/// What a migration did.
#[derive(Debug, Clone, Serialize)]
pub struct Applied {
    /// The operation every write carries, which is also how to undo the whole thing.
    pub operation_id: String,
    pub documents_written: usize,
    pub readouts_filed: usize,
    pub schema: Option<EventSchemaBinding>,
    pub notes: Vec<String>,
}

/// Carries the plan out, as one operation.
///
/// Order is deliberate and is the safety: **the documents first, the event's schema last**.
/// Until that last write the event is still running the old format off the old documents,
/// which are untouched — so a migration that fails halfway has added some unreachable
/// documents to a namespace nobody is reading and changed nothing anybody can see.
pub async fn apply(
    services: &Services,
    event: &Event,
    migration: &dyn Migration,
    actor: &Actor,
) -> ApiResult<Applied> {
    let plan = plan_for(services, event, migration).await?;
    if !plan.blocked.is_empty() {
        return Err(ApiError::Conflict(serde_json::json!({ "blocked": plan.blocked })));
    }
    let (to_format, _) = migration.to();

    // One operation for the whole migration, so the history says "moved onto the individual
    // format" once rather than four hundred times, and one press puts it back.
    let operation = Operation::identified(
        uuid::Uuid::new_v4().simple().to_string(),
        Some(format!("Migration: {}", migration.label())),
    );
    let operation_id = operation.id.clone();
    let actor = actor.clone().during(operation);

    for write in &plan.writes {
        crate::plugin_http::write_doc(
            services,
            event,
            to_format,
            &write.collection,
            Some(write.id.clone()),
            write.doc.clone(),
            None,
            &actor,
        )
        .await?;
    }

    for stamp in &plan.readouts {
        services
            .readouts
            .set_stage(&event.slug, &stamp.readout_id, stamp.stage_id.as_deref(), &actor)
            .await?;
    }

    // The history, and the version it is on now — written with the flip where there is one, so
    // the operation touches the event document once and undoes cleanly.
    let record = crate::event::MigrationRecord {
        id: migration.id().to_owned(),
        label: migration.label().to_owned(),
        changelog: migration.describe().to_owned(),
        version: migration.version().map(str::to_owned),
        from_version: event.data_version().map(str::to_owned),
        run_by_version: env!("CARGO_PKG_VERSION").to_owned(),
        at: steel_core::now_ts(),
        by: actor.uid().unwrap_or_default().to_owned(),
        operation_id: operation_id.clone(),
        documents_written: plan.writes.len(),
        notes: plan.notes.clone(),
    };
    // The flip. Everything above is invisible until this lands, and everything the event ran
    // on before it stays where it is.
    if let Some(schema) = plan.schema.clone() {
        let mut moved = services.events.get(&event.id).await?.unwrap_or_else(|| event.clone());
        moved.schema = Some(schema);
        if let Some(preset) = plan.preset.clone() {
            moved.preset = Some(preset);
        }
        moved.add_migration(record);
        if !moved.plugins.iter().any(|p| p == to_format) {
            moved.plugins.push(to_format.to_owned());
            moved.plugins.sort();
        }
        services.events.import(moved, &actor).await?;
    } else {
        services.events.record_migration(&event.id, record, plan.preset.clone(), &actor).await?;
    }

    Ok(Applied {
        operation_id,
        documents_written: plan.writes.len(),
        readouts_filed: plan.readouts.len(),
        schema: plan.schema,
        notes: plan.notes,
    })
}

/// A versioned migration that could not run by itself, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocked {
    pub id: String,
    pub label: String,
    pub describe: String,
    pub reasons: Vec<String>,
}

/// Brings an event's data up to this build's version: every versioned migration it needs,
/// oldest first, as the system. Stops at the first that cannot run by itself — the later ones
/// may lean on it — and says why. Only where this machine may write to the race; elsewhere the
/// machine running it does this when it opens it.
#[cfg(feature = "auth")]
pub async fn auto(services: &Services, event: Event) -> ApiResult<(Event, Vec<Blocked>)> {
    let mut pending: Vec<&dyn Migration> =
        offered_for(&event).into_iter().filter(|m| m.version().is_some()).collect();
    if pending.is_empty() || crate::master_http::require_writable(services, &event).await.is_err() {
        return Ok((event, Vec::new()));
    }
    pending.sort_by(|a, b| {
        let (a, b) = (a.version().unwrap_or(""), b.version().unwrap_or(""));
        if version_lt(a, b) { std::cmp::Ordering::Less } else if version_lt(b, a) { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal }
    });
    // One at a time per event in this process: two people opening it together must not run it twice.
    static RUNNING: std::sync::LazyLock<tokio::sync::Mutex<()>> =
        std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));
    let _guard = RUNNING.lock().await;
    let mut event = services.events.get(&event.id).await?.unwrap_or(event);
    for migration in pending {
        if !offered_for(&event).iter().any(|m| m.id() == migration.id()) {
            continue;
        }
        let plan = plan_for(services, &event, migration).await?;
        if !plan.blocked.is_empty() {
            return Ok((
                event,
                vec![Blocked {
                    id: migration.id().to_owned(),
                    label: migration.label().to_owned(),
                    describe: migration.describe().to_owned(),
                    reasons: plan.blocked,
                }],
            ));
        }
        apply(services, &event, migration, &Actor::system()).await?;
        event = services.events.get(&event.id).await?.unwrap_or(event);
    }
    Ok((event, Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rbac::Role;
    use crate::{Services, SuperAdmins};
    use serde_json::json;
    use std::sync::Arc;
    use steel_core::Core;

    const OWNER: &str = "owner-uid";

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (Arc::new(Services::with_super_admins(core, SuperAdmins::new([OWNER.to_owned()], []))), dir)
    }

    /// A migration that does one of each thing the engine can do.
    ///
    /// Deliberately over `multiday`, a format that is really in the binary: `write_doc` runs
    /// the format's own `validate`, so a migration planned against an invented format would
    /// prove the engine works on documents nothing would accept.
    struct AddARound;

    impl Migration for AddARound {
        fn id(&self) -> &'static str {
            "test_add_a_round"
        }
        fn label(&self) -> &'static str {
            "Add a round"
        }
        fn describe(&self) -> &'static str {
            "Gives a single race the round every series hangs off."
        }
        fn from(&self) -> (&'static str, Option<&'static str>) {
            ("multiday", Some("test_old_shape"))
        }
        fn to(&self) -> (&'static str, &'static str) {
            ("multiday", "individual")
        }
        fn reads(&self) -> &'static [&'static str] {
            &["stages"]
        }
        fn plan(&self, source: &Source) -> Result<Plan, String> {
            let id = stable_id(&[&source.event_id, "stage", "1"]);
            Ok(Plan {
                writes: vec![DocWrite {
                    collection: "stages".to_owned(),
                    id: id.clone(),
                    doc: json!({ "day": 1, "name": source.event_name, "counts": true }),
                }],
                readouts: source
                    .readouts
                    .iter()
                    .map(|r| ReadoutStamp { readout_id: r.id.clone(), stage_id: Some(id.clone()) })
                    .collect(),
                schema: Some(EventSchemaBinding::new(
                    "multiday",
                    "individual",
                    source.schema.as_ref().map(|s| s.config.clone()).unwrap_or(json!({})),
                )),
                notes: vec!["The round is named after the event.".to_owned()],
                blocked: Vec::new(),
                preset: None,
            })
        }
    }

    async fn an_event(services: &Arc<Services>) -> Event {
        services
            .events
            .create_owned_by_with_schema(
                "Spring Cup",
                OWNER,
                // Straight into the store rather than through the create route: this is an
                // event on a schema the build no longer offers, which is exactly the state a
                // migration exists for and one the route rightly refuses to create.
                Some(EventSchemaBinding::new("multiday", "test_old_shape", json!({}))),
                &Actor::system(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_migration_writes_files_and_flips_in_one_operation() {
        let (services, _dir) = services();
        let event = an_event(&services).await;
        let read = services
            .readouts
            .create(
                &event.slug,
                crate::readout::SiReadout::new(Some("1001".to_owned()), vec![]),
                &Actor::system(),
            )
            .await
            .unwrap();

        let applied =
            apply(&services, &event, &AddARound, &Actor::user(OWNER)).await.unwrap();
        assert_eq!(applied.documents_written, 1);
        assert_eq!(applied.readouts_filed, 1);

        // The document is in the new format's namespace, under the id the plan named.
        let ns = crate::format_host::data_namespace(&event.slug, "multiday", "stages");
        let stored = services.events.core().get::<Value>(&ns, &stable_id(&[&event.id, "stage", "1"]))
            .await
            .unwrap()
            .expect("the round was written");
        assert_eq!(stored["name"], json!("Spring Cup"));

        // The read is filed under it, and the event now runs the new schema.
        let filed = services.readouts.get(&event.slug, &read.id).await.unwrap().unwrap();
        assert_eq!(filed.stage_id, Some(stable_id(&[&event.id, "stage", "1"])));
        let moved = services.events.get(&event.id).await.unwrap().unwrap();
        assert_eq!(moved.schema.as_ref().unwrap().schema_id, "individual");
    }

    /// The property that makes a half-finished migration safe to simply run again.
    #[tokio::test]
    async fn running_it_twice_writes_the_same_round_rather_than_a_second_one() {
        let (services, _dir) = services();
        let event = an_event(&services).await;

        apply(&services, &event, &AddARound, &Actor::user(OWNER)).await.unwrap();
        let moved = services.events.get(&event.id).await.unwrap().unwrap();
        apply(&services, &moved, &AddARound, &Actor::user(OWNER)).await.unwrap();

        let ns = crate::format_host::data_namespace(&event.slug, "multiday", "stages");
        let rounds = services
            .events
            .core()
            .get_by_prefix::<Value>(&ns, "", "$")
            .await
            .unwrap();
        assert_eq!(rounds.len(), 1, "the same round, not a second one");
    }

    /// The way back, and the reason this facility has no undo of its own.
    #[tokio::test]
    async fn the_operation_it_left_behind_undoes_the_whole_thing() {
        let (services, _dir) = services();
        let event = an_event(&services).await;

        let applied =
            apply(&services, &event, &AddARound, &Actor::user(OWNER)).await.unwrap();
        let moved = services.events.get(&event.id).await.unwrap().unwrap();

        crate::audit::revert_operation(
            &services,
            &moved,
            Role::Owner,
            &applied.operation_id,
            &Actor::user(OWNER),
        )
        .await
        .expect("the migration comes back out");

        let back = services.events.get(&event.id).await.unwrap().unwrap();
        assert_eq!(
            back.schema.as_ref().unwrap().schema_id,
            "test_old_shape",
            "the event is on the schema it started on"
        );
    }

    /// **The property that makes deleting a format safe.**
    ///
    /// An event on a format this build no longer carries cannot be opened — it has no screens
    /// and nothing to compute it. What it must still be able to do is *leave*, and every step
    /// of that runs without the old format existing: the migration is matched by the id
    /// stored on the event, its documents are read out of a namespace by name, and everything
    /// it writes goes to the format it is moving onto.
    ///
    /// Without this, deleting a format would strand any event still on it with no way off.
    #[tokio::test]
    async fn an_event_whose_format_this_build_does_not_carry_can_still_leave_it() {
        let (services, _dir) = services();
        let event = services
            .events
            .create_owned_by_with_schema(
                "Old Shape",
                OWNER,
                Some(EventSchemaBinding::new("no_such_format", "gone", json!({}))),
                &Actor::system(),
            )
            .await
            .unwrap();

        // Nothing in the binary answers to it.
        assert!(crate::format_host::of_event(&event).is_none());

        struct OffAFormatThatIsGone;
        impl Migration for OffAFormatThatIsGone {
            fn id(&self) -> &'static str {
                "off_a_deleted_format"
            }
            fn label(&self) -> &'static str {
                "Off it"
            }
            fn describe(&self) -> &'static str {
                "Carries the one document across."
            }
            fn from(&self) -> (&'static str, Option<&'static str>) {
                ("no_such_format", None)
            }
            fn to(&self) -> (&'static str, &'static str) {
                ("multiday", "individual")
            }
            fn reads(&self) -> &'static [&'static str] {
                &["stages"]
            }
            fn plan(&self, source: &Source) -> Result<Plan, String> {
                Ok(Plan {
                    writes: vec![DocWrite {
                        collection: "stages".to_owned(),
                        id: "kept".to_owned(),
                        doc: json!({ "day": 1, "name": source.event_name }),
                    }],
                    schema: Some(EventSchemaBinding::new("multiday", "individual", json!({}))),
                    ..Default::default()
                })
            }
        }

        // Reading what it holds, planning, and carrying it out: none of it consults the
        // format the event is on.
        let plan = plan_for(&services, &event, &OffAFormatThatIsGone).await.unwrap();
        assert_eq!(plan.writes.len(), 1);
        apply(&services, &event, &OffAFormatThatIsGone, &Actor::user(OWNER)).await.unwrap();

        let moved = services.events.get(&event.id).await.unwrap().unwrap();
        assert_eq!(moved.schema.as_ref().unwrap().plugin_id, "multiday");
        assert!(crate::format_host::of_event(&moved).is_some(), "and now it opens");
    }

    #[test]
    fn a_derived_id_is_the_same_every_time_and_different_per_round() {
        assert_eq!(stable_id(&["e1", "stage", "1"]), stable_id(&["e1", "stage", "1"]));
        assert_ne!(stable_id(&["e1", "stage", "1"]), stable_id(&["e1", "stage", "2"]));
        assert_ne!(stable_id(&["e1", "stage", "1"]), stable_id(&["e2", "stage", "1"]));
        // The separator is not a character somebody could put in a name.
        assert_ne!(stable_id(&["a", "b"]), stable_id(&["ab"]));
        assert_eq!(stable_id(&["e1", "stage"]).len(), 32);
    }

    #[test]
    fn only_a_migration_whose_from_matches_is_offered() {
        let on_new = Event::new_owned_by("x", OWNER)
            .with_schema(EventSchemaBinding::new("multiday", "individual", json!({})));
        let on_relay = Event::new_owned_by("x", OWNER)
            .with_schema(EventSchemaBinding::new("relay", "relay", json!({})));
        // An event already on the new shape has nowhere to go.
        assert!(offered_for(&on_new).is_empty());
        assert_eq!(offered_for(&on_relay).iter().map(|m| m.id()).collect::<Vec<_>>(), ["v0_11_0_relay"]);
        assert!(offered_for(&Event::new_owned_by("x", OWNER)).is_empty());
    }
}
