//! Formats that exist only to be tested against.
//!
//! Two things the host does are not exercised by any format a race actually runs, and both
//! are about *access*: publishing a collection to somebody with no account, and narrowing a
//! collection's write policy per column. The shipped formats publish a function and keep
//! every collection behind a role, so testing those paths against them would be testing that
//! nothing happens.
//!
//! Before, the tests built a synthetic bundle and installed it — a zip in memory with a
//! hand-written manifest. There is no installing now, so the same synthetic formats live
//! here, behind a feature that only a dev-dependency turns on. They are in
//! [`crate::all`] when it is on and absent when it is not, which is what keeps them out of a
//! real build.

use std::sync::LazyLock;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::spec::{
    Capability, CollectionSpec, ColumnKind, ColumnSpec, EventSchema, FunctionSpec, StageSpec,
};
use crate::{Format, Request};

/// A format that publishes some of itself and keeps the rest.
///
/// Both halves matter: what is published has to reach somebody with no account, and what is
/// not — sitting in the same format, on the same event — has to stay behind the role.
pub struct Publisher;

pub static PUBLISHER: Publisher = Publisher;

static PUBLISHER_COLLECTIONS: LazyLock<Vec<CollectionSpec>> = LazyLock::new(|| {
    vec![
        CollectionSpec::new("standings")
            .read(Capability::Public)
            .public_fields(&["name", "club", "place"]),
        // Everything a race actually holds about a person. Never published.
        CollectionSpec::new("entrants").write(Capability::Manage),
    ]
});

static PUBLISHER_FUNCTIONS: LazyLock<Vec<FunctionSpec>> = LazyLock::new(|| {
    vec![
        FunctionSpec::new("public_view", "What the race hands out.")
            .published(&["rows", "name", "place"]),
        FunctionSpec::new("private_view", "The same thing, for somebody with a role.")
            .capability(Capability::Read),
    ]
});

static PUBLISHER_STAGES: LazyLock<Vec<StageSpec>> = LazyLock::new(|| {
    vec![
        StageSpec::new("entrants", "Entries").collection("entrants"),
        StageSpec::new("standings", "Results").collection("standings").public(),
    ]
});

static PUBLISHER_SCHEMAS: LazyLock<Vec<EventSchema>> = LazyLock::new(|| {
    vec![EventSchema::new("published", "Published", "A race that hands something out.")]
});

impl Format for Publisher {
    fn id(&self) -> &'static str {
        "publisher"
    }

    fn name(&self) -> &'static str {
        "Publisher"
    }

    fn collections(&self) -> &'static [CollectionSpec] {
        &PUBLISHER_COLLECTIONS
    }

    fn functions(&self) -> &'static [FunctionSpec] {
        &PUBLISHER_FUNCTIONS
    }

    fn stages(&self) -> &'static [StageSpec] {
        &PUBLISHER_STAGES
    }

    fn event_schemas(&self) -> &'static [EventSchema] {
        &PUBLISHER_SCHEMAS
    }

    /// Both functions return the same thing, so any difference in what comes back is the
    /// host's filter and not the format.
    fn compute(&self, function: &str, _request: &Request<'_>) -> Result<Value> {
        match function {
            "public_view" | "private_view" => Ok(json!({
                "rows": [{ "name": "Anna", "place": 1, "si_card": "8012345" }],
                "internal": "not for the public",
            })),
            other => bail!("publisher has no function '{other}'"),
        }
    }
}

/// A format whose columns narrow what the collection allows.
///
/// A timekeeper at the finish may set a card number and nothing else; a place is computed and
/// nobody edits it; a count is the size of a set somewhere else.
pub struct Columned;

pub static COLUMNED: Columned = Columned;

static COLUMNED_COLLECTIONS: LazyLock<Vec<CollectionSpec>> = LazyLock::new(|| {
    vec![
        // The set a counting column counts. Its own grid is beside the point; what matters
        // is that documents here point at a runner.
        CollectionSpec::new("teams").delete(Capability::Manage),
        CollectionSpec::new("runners")
            .write(Capability::Record)
            .delete(Capability::Manage)
            .columns(vec![
                ColumnSpec::new("name", "Name")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .priority(0),
                ColumnSpec::new("si_card", "Card")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Record)
                    .sortable()
                    .filterable(),
                ColumnSpec::new("place", "Place").kind(ColumnKind::Number).sortable(),
                ColumnSpec::new("entries", "Entries")
                    .count_of("teams", "runner_id")
                    .sortable(),
                ColumnSpec::new("captaincies", "Captaincies")
                    .count_of("teams", "runner_id")
                    .counting_when("captain")
                    .sortable(),
            ]),
    ]
});

static COLUMNED_SCHEMAS: LazyLock<Vec<EventSchema>> = LazyLock::new(|| {
    vec![EventSchema::new("columned", "Columned", "A race whose columns say who may edit what.")]
});

impl Format for Columned {
    fn id(&self) -> &'static str {
        "columned"
    }

    fn name(&self) -> &'static str {
        "Columned"
    }

    fn collections(&self) -> &'static [CollectionSpec] {
        &COLUMNED_COLLECTIONS
    }

    fn functions(&self) -> &'static [FunctionSpec] {
        &[]
    }

    fn event_schemas(&self) -> &'static [EventSchema] {
        &COLUMNED_SCHEMAS
    }

    fn compute(&self, function: &str, _request: &Request<'_>) -> Result<Value> {
        bail!("columned has no function '{function}'")
    }
}

/// A format that declares no event schema: a companion, not a way of running an event.
///
/// The distinction an event's "one format" rule turns on, and the thing an event can be
/// without.
pub struct Companion;

pub static COMPANION: Companion = Companion;

static COMPANION_COLLECTIONS: LazyLock<Vec<CollectionSpec>> =
    LazyLock::new(|| vec![CollectionSpec::new("notes").write(Capability::Manage)]);

impl Format for Companion {
    fn id(&self) -> &'static str {
        "companion"
    }

    fn name(&self) -> &'static str {
        "Companion"
    }

    fn collections(&self) -> &'static [CollectionSpec] {
        &COMPANION_COLLECTIONS
    }

    fn functions(&self) -> &'static [FunctionSpec] {
        &[]
    }

    fn compute(&self, function: &str, _request: &Request<'_>) -> Result<Value> {
        bail!("companion has no function '{function}'")
    }
}

/// A format with a bulk flow and somewhere to put it.
///
/// What the job runner is tested against: a function that returns many rows, and two
/// collections whose *delete* policies differ, because replacing a collection wholesale is
/// the one job that needs the stricter of the two.
pub struct Bulk;

pub static BULK: Bulk = Bulk;

static BULK_COLLECTIONS: LazyLock<Vec<CollectionSpec>> = LazyLock::new(|| {
    vec![
        CollectionSpec::new("start_list").delete(Capability::Manage),
        CollectionSpec::new("locked").delete(Capability::Administer),
    ]
});

static BULK_FUNCTIONS: LazyLock<Vec<FunctionSpec>> = LazyLock::new(|| {
    vec![
        FunctionSpec::new("draw", "Rows to write."),
        FunctionSpec::new("peek", "The same shape, for somebody who may only read.")
            .capability(Capability::Read),
    ]
});

static BULK_SCHEMAS: LazyLock<Vec<EventSchema>> =
    LazyLock::new(|| vec![EventSchema::new("bulk_race", "Bulk race", "A race to write a lot to.")]);

impl Format for Bulk {
    fn id(&self) -> &'static str {
        "bulk"
    }

    fn name(&self) -> &'static str {
        "Bulk"
    }

    fn collections(&self) -> &'static [CollectionSpec] {
        &BULK_COLLECTIONS
    }

    fn functions(&self) -> &'static [FunctionSpec] {
        &BULK_FUNCTIONS
    }

    fn event_schemas(&self) -> &'static [EventSchema] {
        &BULK_SCHEMAS
    }

    fn compute(&self, function: &str, request: &Request<'_>) -> Result<Value> {
        match function {
            "draw" => {
                let n = request.setting_i64("count", 3);
                Ok(Value::Array(
                    (0..n)
                        .map(|i| json!({ "competitor_id": format!("c{i}"), "start_minute": i * 2 }))
                        .collect(),
                ))
            }
            "peek" => Ok(json!([])),
            other => bail!("bulk has no function '{other}'"),
        }
    }
}

/// A format with a collection only an owner may read.
///
/// The audit trail quotes the documents it changed, so a collection a role may not read must
/// not be readable through the trail either. No shipped format seals a collection that
/// tightly, so the check needs one that does.
pub struct Secretive;

pub static SECRETIVE: Secretive = Secretive;

static SECRETIVE_COLLECTIONS: LazyLock<Vec<CollectionSpec>> = LazyLock::new(|| {
    vec![
        CollectionSpec::new("public_notes").write(Capability::Manage),
        CollectionSpec::new("sealed").read(Capability::Administer).write(Capability::Manage),
    ]
});

static SECRETIVE_SCHEMAS: LazyLock<Vec<EventSchema>> =
    LazyLock::new(|| vec![EventSchema::new("plain", "Plain", "A race with something sealed.")]);

impl Format for Secretive {
    fn id(&self) -> &'static str {
        "secretive"
    }

    fn name(&self) -> &'static str {
        "Secretive"
    }

    fn collections(&self) -> &'static [CollectionSpec] {
        &SECRETIVE_COLLECTIONS
    }

    fn functions(&self) -> &'static [FunctionSpec] {
        &[]
    }

    fn event_schemas(&self) -> &'static [EventSchema] {
        &SECRETIVE_SCHEMAS
    }

    fn compute(&self, function: &str, _request: &Request<'_>) -> Result<Value> {
        bail!("secretive has no function '{function}'")
    }
}

/// The test formats, added to the registry when this feature is on.
pub fn all() -> &'static [&'static dyn Format] {
    static ALL: &[&dyn Format] = &[&PUBLISHER, &COLUMNED, &COMPANION, &BULK, &SECRETIVE];
    ALL
}
