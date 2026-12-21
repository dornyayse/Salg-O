//! The event formats, in Rust.
//!
//! A format is what an organiser picks when they create an event: an ordinary race, a
//! relay, a stage race, a qualification-and-finals. It declares
//! the collections it stores data in and the screens it is operated through
//! ([`spec`]), and it computes the answers a race needs — the results, the start list, the
//! standings ([`Format::compute`]).
//!
//! **No HTTP, no storage.** A format is handed the documents it declared and the cards
//! that were read, and returns JSON. That is the whole contract, and it is what lets the
//! same code run on a laptop at a finish tent and on a server in a data centre without
//! either of them being mentioned here.
//!
//! ## Why this is a crate and not a plugin
//!
//! It used to be a plugin system: a Rhai script and an ES module in a zip, stored as a
//! document, compiled at start-up. The door it opened — a format installed without a
//! release — was never walked through by anybody but us, and the toll was paid on every
//! call. Producing one public results page cost 94 seconds and 3,793 documents handed
//! across the boundary, because *every* call materialised the whole event as script values
//! and converted the answer back. See `docs/DROPPING_RHAI.md`.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// `row` without the fields named.
pub fn without(mut row: Value, fields: &[&str]) -> Value {
    if let Some(object) = row.as_object_mut() {
        for field in fields {
            object.remove(*field);
        }
    }
    row
}

pub mod board;
pub mod helpers;
/// What a card read means on the screen it lands on — shared by every format.
pub mod exchange;
pub mod readouts;
pub mod invent;
pub mod iof;
pub mod multiday;
/// Working out again only what a change touched.
pub mod reuse;
pub mod roles;
pub mod spec;
#[cfg(feature = "testing")]
pub mod testing;

pub use roles::{OrgRole, Role};
pub use spec::{
    RuleSets, SettingStep, SummaryLine,
    Capability, CategoryFieldMap, CategoryImportSpec, CourseFieldMap, CheckCondition, CheckSeverity,
    CollectionSpec, ColumnCount, ColumnKind, ColumnLookup, ColumnOption, ColumnReference,
    ColumnSpec,
    ConfigField, ConfigFieldKind, ConfigOption, DefaultOrgGrant, EventSchema, FunctionSpec,
    EventDaysFrom, RoundInfo, SchemaOffer, SettingConsequence, ColumnState, GridColumn, GridColumns,
    answers, apply_columns, apply_setting_columns, grids_of, ORDER_KEY,
    HostFeature, ORIGINALS_FIELD, ReadinessCheck, StageSpec, is_ident, is_slug,
};

/// Why [`Format::validate`] refused a document: a sentence for whoever typed it, and the field
/// it is about when it is about one, so a form can put the sentence beside that box. Converts
/// from a bare sentence, which is a refusal of the document as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    pub message: String,
    pub field: Option<String>,
}

impl Invalid {
    /// Refused because of one field.
    pub fn at(field: &str, message: impl Into<String>) -> Self {
        Invalid { message: message.into(), field: Some(field.to_owned()) }
    }
}

impl From<String> for Invalid {
    fn from(message: String) -> Self {
        Invalid { message, field: None }
    }
}

impl From<&str> for Invalid {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl From<Invalid> for String {
    fn from(invalid: Invalid) -> Self {
        invalid.message
    }
}

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The event a call is about, as much of it as a format is told.
///
/// Deliberately four fields. A format ranks competitors and reads cards; it has no
/// business knowing who the members are or whether the event is published.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventRef {
    pub id: String,
    pub name: String,
    pub slug: String,
    /// The schema id the event was created on, when it has one.
    pub schema: Option<String>,
}

/// One document [`Format::delete_knock_on`] rewrites or removes.
#[derive(Debug, Clone, PartialEq)]
pub enum KnockOn {
    Write(&'static str, Value),
    Delete(&'static str, String),
}

/// Every collection the format declared, already loaded.
#[derive(Debug, Clone, Default)]
pub struct Collections(BTreeMap<String, std::sync::Arc<Vec<Value>>>);

impl Collections {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one collection's documents.
    pub fn insert(&mut self, name: impl Into<String>, docs: Vec<Value>) {
        self.0.insert(name.into(), std::sync::Arc::new(docs));
    }

    /// Adds one collection's documents that something else holds too — a host's cache —
    /// without copying them.
    pub fn insert_shared(&mut self, name: impl Into<String>, docs: std::sync::Arc<Vec<Value>>) {
        self.0.insert(name.into(), docs);
    }

    /// One collection as it is held, for telling an unchanged one apart without reading it
    /// ([`reuse`]).
    pub fn shared(&self, name: &str) -> Option<&std::sync::Arc<Vec<Value>>> {
        self.0.get(name)
    }

    /// One collection's documents, empty when the format declared none by that name.
    ///
    /// Empty rather than `None` because every caller wants to iterate: a race with nobody
    /// entered and a format with no such collection produce the same list of nobody, and
    /// making that distinction would put an `unwrap_or_default` at every use.
    pub fn get(&self, name: &str) -> &[Value] {
        self.0.get(name).map(|docs| docs.as_slice()).unwrap_or(&[])
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

impl FromIterator<(String, Vec<Value>)> for Collections {
    fn from_iter<T: IntoIterator<Item = (String, Vec<Value>)>>(iter: T) -> Self {
        Self(iter.into_iter().map(|(name, docs)| (name, std::sync::Arc::new(docs))).collect())
    }
}

/// One call into a format.
///
/// Built by the host: the caller's own input, plus every collection the format declared
/// and every card read on the event. That is what lets a format's functions stay pure —
/// they receive data rather than fetching it, and cannot reach anything they did not
/// declare.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub event: &'a EventRef,
    /// The organiser's answers to this event's schema config.
    pub config: &'a Map<String, Value>,
    /// Whatever the caller posted.
    pub input: &'a Value,
    pub data: &'a Collections,
    /// SI card readouts synced up from the finish.
    pub readouts: &'a [Value],
}

impl<'a> Request<'a> {
    /// The value a call should use for a tunable.
    ///
    /// The caller's `input` wins over the event's stored `config`. That order is what lets
    /// an organiser configure a race once and still override a value for a single run (a
    /// different seed, say) without every format re-implementing the same lookup.
    pub fn setting(&self, key: &str) -> Option<&Value> {
        self.input
            .get(key)
            .filter(|v| !v.is_null())
            .or_else(|| self.config.get(key).filter(|v| !v.is_null()))
    }

    pub fn setting_i64(&self, key: &str, fallback: i64) -> i64 {
        self.setting(key).and_then(helpers::integer).unwrap_or(fallback)
    }

    pub fn setting_bool(&self, key: &str, fallback: bool) -> bool {
        match self.setting(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => match s.trim() {
                "true" => true,
                "false" => false,
                _ => fallback,
            },
            _ => fallback,
        }
    }

    pub fn setting_str(&self, key: &str, fallback: &str) -> String {
        match self.setting(key) {
            Some(v) => {
                let s = helpers::text(v);
                if s.is_empty() { fallback.to_owned() } else { s }
            }
            None => fallback.to_owned(),
        }
    }

    /// The caller's input as an object, empty when they posted nothing.
    pub fn input_object(&self) -> &Map<String, Value> {
        static EMPTY: std::sync::LazyLock<Map<String, Value>> =
            std::sync::LazyLock::new(Map::new);
        self.input.as_object().unwrap_or(&EMPTY)
    }
}

/// One way of running an event.
///
/// The declarations were a bundle's `manifest.json` and are now `LazyLock` constants; the
/// computation was a Rhai script and is now [`compute`](Format::compute).
pub trait Format: Send + Sync {
    /// Stable identifier. Part of every storage key an event on this format writes, so it
    /// can never change without moving everybody's data.
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn description(&self) -> Option<&'static str> {
        None
    }

    fn collections(&self) -> &'static [CollectionSpec];
    fn functions(&self) -> &'static [FunctionSpec];
    fn stages(&self) -> &'static [StageSpec] {
        &[]
    }
    fn event_schemas(&self) -> &'static [EventSchema] {
        &[]
    }
    fn host_features(&self) -> &'static [HostFeature] {
        &[]
    }
    fn checks(&self) -> &'static [ReadinessCheck] {
        &[]
    }
    /// Documents a new event starts with, given its schema's config: `(collection, document)`
    /// pairs the host writes, as the creator, the moment the event exists. A competition with
    /// nothing in it is a page asking for its first stage before anything else can be done.
    fn starting_documents(&self, _config: &Map<String, Value>) -> Vec<(&'static str, Value)> {
        Vec::new()
    }
    /// What an event made as one of a federation's championships starts with beside its rounds —
    /// its categories, above all. `championship` is the one a template names; `side`, with the
    /// categories usually run beside it, which are no part of it.
    fn championship_documents(&self, _championship: &str, _rounds: &[Value], _side: bool) -> Vec<(&'static str, Value)> {
        Vec::new()
    }
    fn default_access(&self) -> Option<DefaultOrgGrant> {
        None
    }
    /// What a single round can be set to, asked on its own settings page and stored on the
    /// round's document. Empty while a format asks nothing per round.
    fn round_settings(&self) -> &'static [ConfigField] {
        &[]
    }
    /// Which documents say what days the event is run on. The host keeps the first and last
    /// of them on the event, for the lists that cannot read every event's rounds.
    fn event_days(&self) -> Option<EventDaysFrom> {
        None
    }
    /// The collection an event's rounds are kept in, for its public page — `None` for a format
    /// run in one go, whose page then lists no rounds. Read with [`Format::rounds`].
    fn rounds_collection(&self) -> Option<&'static str> {
        None
    }
    /// That collection's documents, with the event's settings, as rounds in the order they are
    /// run: a name, a day and an hour each.
    fn rounds(&self, _docs: &[Value], _config: &Map<String, Value>) -> Vec<RoundInfo> {
        Vec::new()
    }
    /// What saving `proposed` over the event's current settings (`request.config`) would do to
    /// what the event already holds, so the settings page can ask first. Empty when nothing
    /// changes meaning. Never a reason to refuse: the data stays either way.
    fn setting_consequences(
        &self,
        _request: &Request<'_>,
        _proposed: &Map<String, Value>,
        // What rounds are to answer for themselves, by round id.
        _rounds: &Map<String, Value>,
    ) -> Vec<SettingConsequence> {
        Vec::new()
    }

    /// Whether a card read finds its round from the **card**, rather than from a round
    /// somebody chose at the desk.
    ///
    /// False is the ordinary arrangement and the one the interface was built around: the
    /// organiser says "we are on the final now" and every read afterwards is stamped with
    /// it. That works because the rounds do not overlap — everybody runs the qualification,
    /// then everybody runs the final.
    ///
    /// True says the rounds **do** overlap, so there is no such thing as the round the
    /// finish is on: at any moment one runner is reading out a qualification while the
    /// runner behind them is reading out a final. A stamp would be wrong for one of them
    /// whichever way it was set, so nothing is stamped and the round is the run's position
    /// on the card — first run read is the qualification, second is the final.
    ///
    /// A format that says true gets no round selector and is never held up by the gate that
    /// asks for one; both read this. What makes that safe is that the position is decided
    /// from the card's own start punch rather than from the order reads arrived in, so a
    /// laptop syncing late or a busy finish reading two cards out of order still files them
    /// correctly.
    fn routes_readouts_by_run_order(&self, _config: Option<&Value>) -> bool {
        false
    }

    /// Accepts, refuses or normalises one document on its way into the store.
    ///
    /// `Err` is a refusal, and the message goes back to whoever wrote it. Mutating `doc`
    /// is the format normalising what it was given — composing a competitor's `name` from
    /// the two halves somebody actually types, say.
    ///
    /// This is the *only* schema check: the host deliberately has no opinion about what a
    /// competitor looks like. It runs on every road into the store — the row dialog, a
    /// single-cell `PATCH`, an import, a job — because a derived field has to be derived
    /// on all of them or a document arrives with a stale one.
    fn validate(&self, _collection: &str, _doc: &mut Value) -> Result<(), Invalid> {
        Ok(())
    }

    /// The collections [`check_change`](Format::check_change) needs to judge this write, given
    /// the stored document and the one arriving. Empty — the default, and the answer for any
    /// write that cannot break anything — and the host loads nothing and asks nothing, which is
    /// what keeps an import of four hundred entries from reading the event four hundred times.
    fn change_needs(
        &self,
        _collection: &str,
        _before: Option<&Value>,
        _after: &Value,
    ) -> &'static [&'static str] {
        &[]
    }

    /// Refuses a write that is fine on its own but not against the rest of the event — an
    /// entry moved to another class after the start list was drawn, say. `before` is the
    /// stored document (`None` for a new one), `after` what is about to be stored, and `data`
    /// the collections [`change_needs`](Format::change_needs) named. Runs after `validate`,
    /// on the same roads. `confirmed` is somebody having been warned and gone ahead: a format
    /// may let that through what it would otherwise refuse.
    fn check_change(
        &self,
        _collection: &str,
        _before: Option<&Value>,
        _after: &Value,
        _data: &Collections,
        _confirmed: bool,
    ) -> Result<(), String> {
        Ok(())
    }

    /// The collections [`knock_on`](Format::knock_on) needs for a write to `collection`.
    /// Empty — the default — and the host loads nothing and asks nothing.
    fn knock_on_needs(&self, _collection: &str) -> &'static [&'static str] {
        &[]
    }

    /// The other documents a stored write makes wrong, rewritten to fit it: a class put on
    /// one course is taken off the stage's others. `after` is what was stored, and `data`
    /// already holds it. The host writes each `(collection, document)` in the same operation
    /// and through the same funnel, so one undo takes back both halves.
    fn knock_on(
        &self,
        _collection: &str,
        _after: &Value,
        _data: &Collections,
    ) -> Vec<(&'static str, Value)> {
        Vec::new()
    }

    /// The collections [`check_delete`](Format::check_delete) and
    /// [`delete_knock_on`](Format::delete_knock_on) need to judge removing a document from
    /// `collection`. Empty — the default — and the host loads nothing and asks nothing.
    fn delete_needs(&self, _collection: &str) -> &'static [&'static str] {
        &[]
    }

    /// Refuses removing a document the rest of the event still leans on — a class with
    /// entries in it, say. `before` is the stored document.
    fn check_delete(
        &self,
        _collection: &str,
        _before: &Value,
        _data: &Collections,
    ) -> Result<(), String> {
        Ok(())
    }

    /// What removing `before` makes wrong elsewhere, as writes and removals the host makes
    /// in the same operation, so one undo brings all of it back.
    fn delete_knock_on(
        &self,
        _collection: &str,
        _before: &Value,
        _data: &Collections,
    ) -> Vec<KnockOn> {
        Vec::new()
    }

    /// Runs one of the format's declared functions.
    ///
    /// The caller has already checked the function's declared capability; this is the
    /// mechanics of calling, not the decision about who may.
    fn compute(&self, function: &str, request: &Request<'_>) -> anyhow::Result<Value>;

    /// [`compute`](Self::compute), with what the read log of **this same request** kept
    /// ([`annotate_readouts_shared`](Self::annotate_readouts_shared)) there to be used
    /// instead of worked out again. The same answer either way.
    fn compute_knowing(&self, function: &str, request: &Request<'_>, _kept: Option<&reuse::Memo>) -> anyhow::Result<Value> {
        self.compute(function, request)
    }

    /// Columns this format adds to the host's grid of card reads.
    ///
    /// The card reads belong to the host — every event has them, whatever it runs — but
    /// what a card *means* belongs to the format: which entry holds that number, which
    /// class they are in, and what the run comes to. The host cannot answer any of those,
    /// so it asks.
    ///
    /// Declared like any other columns, so they sort, filter and group with the rest.
    /// "Show me the cards no entry claims" is then a filter rather than something to read
    /// down a list looking for.
    fn readout_columns(&self) -> &'static [ColumnSpec] {
        &[]
    }

    /// Fills those columns in, on the host's rows.
    ///
    /// `rows` are the flattened card reads — one object per read, carrying at least `id`,
    /// `card_number`, `stage_id` and `punches`. A format writes its own fields onto them
    /// and leaves the host's alone.
    ///
    /// Every row is offered, not just the page being shown: the columns are filterable and
    /// sortable, and a grid cannot filter on a value that was only computed for the rows
    /// that survived the filter.
    fn annotate_readouts(&self, _request: &Request<'_>, _rows: &mut [Value]) -> anyhow::Result<()> {
        Ok(())
    }

    /// [`annotate_readouts`](Format::annotate_readouts), reusing what the same call kept last
    /// time (`previous`: that call's request and what it returned) for whatever has not moved
    /// since — see [`reuse`]. Returns what to keep for next time. A format that keeps nothing
    /// works it all out, which is always correct.
    fn annotate_readouts_reusing(
        &self,
        request: &Request<'_>,
        rows: &mut [Value],
        _previous: Option<(&Request<'_>, &reuse::Memo)>,
    ) -> anyhow::Result<Option<reuse::Memo>> {
        self.annotate_readouts(request, rows).map(|()| None)
    }

    /// [`annotate_readouts_reusing`](Format::annotate_readouts_reusing) for a host that keeps
    /// the rows: each card read's row comes back shared, and a row the format keeps from last
    /// time is *the same one* — not a copy of it. On a race with thousands of reads behind it
    /// a card read then costs the rows of one class, where copying every row for every card
    /// was megabytes a card.
    ///
    /// `ids` are the reads' ids in the order of `request.readouts`, and `row` makes the row
    /// of the read at a place in that order, before the format has said what it means — asked
    /// only for the rows that are worked out.
    ///
    /// **Without `detail`.** Those fields — a card's punches, the legs worked out from them —
    /// are most of a row and nothing a list shows, and kept on every row of a race with days
    /// behind it they were a third of a gigabyte. They are worked out with the row and left
    /// off what is kept; one read's are made again when somebody opens it
    /// ([`annotate_readouts_in_full`](Format::annotate_readouts_in_full)).
    fn annotate_readouts_shared(
        &self,
        request: &Request<'_>,
        ids: &[String],
        row: &dyn Fn(usize) -> Value,
        previous: Option<(&Request<'_>, &reuse::Memo)>,
        detail: &[&str],
    ) -> anyhow::Result<(Vec<std::sync::Arc<Value>>, Option<reuse::Memo>)> {
        let mut rows: Vec<Value> = (0..ids.len()).map(row).collect();
        let kept = self.annotate_readouts_reusing(request, &mut rows, previous)?;
        Ok((rows.into_iter().map(|row| std::sync::Arc::new(without(row, detail))).collect(), kept))
    }

    /// A few reads' rows with everything on them, for the ones somebody opens — `rows` as the
    /// host makes them, each already saying the round it was settled into. `kept` is what the
    /// last [`annotate_readouts_shared`](Format::annotate_readouts_shared) of this very
    /// request returned, so that nothing is worked out twice.
    fn annotate_readouts_in_full(&self, request: &Request<'_>, rows: &mut [Value], _kept: Option<&reuse::Memo>) -> anyhow::Result<()> {
        self.annotate_readouts(request, rows)
    }

    /// Whether nothing a round's results read has moved between two requests whose card reads
    /// are the same — so that what was worked out from the first (the annotated reads, a
    /// board's answer) is what would be worked out from the second, and is kept instead. A
    /// format that cannot tell says no, which is always correct.
    fn results_unmoved(&self, _previous: &Request<'_>, _current: &Request<'_>) -> bool {
        false
    }

    /// Fills a collection's [`computed`](ColumnSpec::computed) columns in, on the rows a grid
    /// is about to show. Every row is offered, for the reason
    /// [`annotate_readouts`](Format::annotate_readouts) gives; `request.input` carries the
    /// event's `active_stage`.
    fn annotate_rows(
        &self,
        _collection: &str,
        _request: &Request<'_>,
        _rows: &mut [Value],
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// The declared spec for `collection`, if it has one.
    fn collection(&self, name: &str) -> Option<&'static CollectionSpec> {
        self.collections().iter().find(|c| c.name == name)
    }

    /// The declared spec for `function`, if it has one.
    fn function(&self, name: &str) -> Option<&'static FunctionSpec> {
        self.functions().iter().find(|f| f.name == name)
    }

    /// The declared schema with this id, if it has one.
    fn schema(&self, id: &str) -> Option<&'static EventSchema> {
        self.event_schemas().iter().find(|s| s.id == id)
    }

    /// The declared spec for a host feature of this kind, if it asked for one.
    fn host_feature(&self, kind: &str) -> Option<&'static HostFeature> {
        self.host_features().iter().find(|f| f.kind() == kind)
    }

    /// Whether this format can start an event, rather than only accompany one.
    fn is_format(&self) -> bool {
        !self.event_schemas().is_empty()
    }
}

/// A fingerprint of this crate's sources (`build.rs`): equal in two builds means the same formats.
pub const SOURCES_HASH: &str = env!("STEEL_FORMATS_SOURCES_HASH");

/// Every format this build carries.
///
/// A `const` list rather than a registry read from anywhere: which formats exist is
/// decided when the binary is built, which is the whole point of the exercise. A venue
/// machine that cannot open a race is one that needs updating, and it can say so.
pub fn all() -> &'static [&'static dyn Format] {
    static ALL: &[&dyn Format] = &[
        &multiday::MULTIDAY,
    ];
    #[cfg(feature = "testing")]
    {
        static WITH_TESTING: std::sync::LazyLock<Vec<&'static dyn Format>> =
            std::sync::LazyLock::new(|| {
                ALL.iter().copied().chain(testing::all().iter().copied()).collect()
            });
        return &WITH_TESTING;
    }
    #[cfg(not(feature = "testing"))]
    ALL
}

/// The format with this id, if this build carries it.
pub fn format(id: &str) -> Option<&'static dyn Format> {
    all().iter().copied().find(|f| f.id() == id)
}

/// The format that declares the schema with this id.
///
/// An organiser picks a format, not a crate module, and which one provides it is
/// incidental — so this is how a newly created event finds its code.
pub fn by_schema(schema_id: &str) -> Option<&'static dyn Format> {
    all().iter().copied().find(|f| f.schema(schema_id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_format_declares_names_a_storage_key_can_hold() {
        for format in all() {
            assert!(is_slug(format.id()), "{}", format.id());
            for collection in format.collections() {
                assert!(is_ident(&collection.name), "{}", collection.name);
                for column in &collection.columns {
                    assert!(is_ident(&column.field), "{}", column.field);
                }
            }
            for function in format.functions() {
                assert!(is_ident(&function.name), "{}", function.name);
            }
            for schema in format.event_schemas() {
                assert!(is_ident(&schema.id), "{}", schema.id);
            }
        }
    }

    /// Every declaration that names a collection has to name one the format has, or the
    /// grid renders raw ids and nobody can say why.
    #[test]
    fn declarations_point_at_collections_that_exist() {
        for format in all() {
            let has = |name: &str| format.collection(name).is_some();
            for collection in format.collections() {
                for column in &collection.columns {
                    if let Some(reference) = &column.reference {
                        assert!(has(&reference.collection), "{}", reference.collection);
                    }
                    if let Some(count) = &column.count_of {
                        assert!(has(&count.collection), "{}", count.collection);
                    }
                    if let Some(lookup) = &column.lookup {
                        assert!(has(&lookup.collection), "{}", lookup.collection);
                        // The id it follows and the flag that picks the alternative both
                        // have to be columns of *this* collection: a lookup through a
                        // field nothing declares reads `null` on every row and looks like
                        // an empty column rather than a mistake.
                        let here = |field: &str| {
                            collection.columns.iter().any(|c| c.field == field)
                        };
                        assert!(here(&lookup.via), "{}", lookup.via);
                        assert_eq!(
                            lookup.alternate.is_some(),
                            lookup.when.is_some(),
                            "column {} of {}",
                            column.field,
                            format.id()
                        );
                        for field in [&lookup.when, &lookup.blank_when].into_iter().flatten()
                        {
                            assert!(here(field), "{field}");
                        }
                    }
                }
            }
            for check in format.checks() {
                assert!(has(&check.collection), "{}", check.collection);
            }
            for feature in format.host_features() {
                assert!(has(feature.collection()), "{}", feature.collection());
            }
            for stage in format.stages() {
                if let Some(collection) = &stage.collection {
                    assert!(has(collection), "{collection}");
                }
            }
        }
    }

    /// The two halves of publishing something have to agree: `public` with nothing listed
    /// publishes a page with every column removed, and a list without `public` is one
    /// somebody wrote believing it had opened something.
    #[test]
    fn publishing_needs_both_halves_declared() {
        for format in all() {
            for collection in format.collections() {
                assert_eq!(
                    collection.read == Capability::Public,
                    !collection.public_fields.is_empty(),
                    "collection {} of {}",
                    collection.name,
                    format.id()
                );
                assert_ne!(collection.write, Capability::Public);
                assert_ne!(collection.delete, Capability::Public);
                for column in &collection.columns {
                    assert_ne!(column.edit, Some(Capability::Public));
                }
            }
            for function in format.functions() {
                assert_eq!(
                    function.capability == Capability::Public,
                    !function.public_fields.is_empty(),
                    "function {} of {}",
                    function.name,
                    format.id()
                );
            }
        }
    }

    /// Groups are drawn as headings over a run of stages, so a format that leaves a group
    /// and comes back to it would silently produce the heading twice.
    #[test]
    fn stage_groups_are_declared_in_one_run() {
        for format in all() {
            let mut finished: Vec<&str> = Vec::new();
            let mut current: Option<&str> = None;
            for stage in format.stages() {
                let group = stage.group.as_deref();
                if group == current {
                    continue;
                }
                if let Some(group) = group {
                    assert!(!finished.contains(&group), "{group} declared in two runs");
                } else {
                    assert!(current.is_none(), "ungrouped stage after a grouped one");
                }
                if let Some(previous) = current {
                    finished.push(previous);
                }
                current = group;
            }
        }
    }

    #[test]
    fn a_setting_from_the_caller_beats_the_events_configuration() {
        let event = EventRef::default();
        let config: Map<String, Value> =
            json!({ "seed": 1, "penalty": 30 }).as_object().unwrap().clone();
        let input = json!({ "seed": 7 });
        let data = Collections::new();
        let request =
            Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] };
        assert_eq!(request.setting_i64("seed", 0), 7);
        assert_eq!(request.setting_i64("penalty", 0), 30);
        assert_eq!(request.setting_i64("absent", 42), 42);
    }
}
