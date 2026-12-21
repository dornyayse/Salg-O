//! Reaching a native format from the host.
//!
//! A format that this binary carries ([`steel_formats`]) answers for itself: the host
//! loads the collections it declared, hands them over as a [`Request`] and takes the JSON
//! back. A format that does not exist here is still a Rhai bundle in the registry, and the
//! two funnels that call into format logic — validation on the way into the store, and
//! `call/{function}` — try native first and fall through.
//!
//! **The id is the key.** A native format carries the id of the bundle it replaces, so an
//! event created a year ago on `mikrosprint` finds Rust code today without its stored
//! documents moving an inch. That is the whole migration: `{slug}:plugin:{pid}:{collection}`
//! keeps meaning what it meant.

use std::sync::Arc;

use serde_json::{Map, Value};
use steel_formats::{EventRef, Format, Request};

use crate::event::Event;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// The native format with this id, if this build carries one.
pub fn native(pid: &str) -> Option<&'static dyn Format> {
    steel_formats::format(pid)
}

/// Whether the event's own format is one this build carries.
pub fn event_is_native(event: &Event) -> bool {
    event.schema.as_ref().is_some_and(|s| native(&s.plugin_id).is_some())
}

/// The event, as much of it as a format is told.
pub fn event_ref(event: &Event) -> EventRef {
    EventRef {
        id: event.id.clone(),
        name: event.name.clone(),
        slug: event.slug.clone(),
        schema: event.schema.as_ref().map(|s| s.schema_id.clone()),
    }
}

/// The event's stored schema config, but only for the format that owns that schema.
///
/// A second format enabled on the same event gets an empty object rather than another's
/// settings: config belongs to the schema that declared it.
pub fn schema_config(event: &Event, pid: &str) -> Map<String, Value> {
    match &event.schema {
        Some(s) if s.plugin_id == pid => {
            s.config.as_object().cloned().unwrap_or_default()
        }
        _ => Map::new(),
    }
}

/// The competitor registers an event uses, by source name.
///
/// Its format's `Registers` answer where it has one; every register the host knows where the
/// answer is absent (an event from before the question) or the format does not ask.
pub fn registers_of(event: &Event) -> Vec<String> {
    let all = || crate::registry::SOURCES.iter().map(|s| (*s).to_owned()).collect();
    let Some(binding) = event.schema.as_ref() else { return all() };
    let Some(field) = native(&binding.plugin_id)
        .and_then(|f| f.schema(&binding.schema_id))
        .and_then(|s| s.config.iter().find(|f| f.kind == steel_formats::ConfigFieldKind::Registers))
    else {
        return all();
    };
    match binding.config.get(&field.key).and_then(Value::as_array) {
        Some(chosen) => chosen.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        None => all(),
    }
}

/// `config` with its `Registers` answer written out in full, so a format comparing two answers
/// sees "every register" as the list it is rather than as nothing.
fn with_registers_in_full(event: &Event, format: &'static dyn Format, mut config: Map<String, Value>) -> Map<String, Value> {
    let Some(binding) = event.schema.as_ref() else { return config };
    if let Some(field) = format
        .schema(&binding.schema_id)
        .and_then(|s| s.config.iter().find(|f| f.kind == steel_formats::ConfigFieldKind::Registers))
        && !config.contains_key(&field.key)
    {
        config.insert(field.key.clone(), serde_json::json!(registers_of(event)));
    }
    config
}

/// Lets the event's format say what each card read means, on the host's rows.
///
/// The card reads are the host's — every event has them — but *whose card that was* is a
/// question only the format can answer, because only it knows what an entry is. A format
/// that declares no readout columns is not asked, and an event with no native format is
/// left exactly as it was.
///
/// Failure is logged and swallowed: the grid of card reads is the screen the finish tent
/// is on, and it must keep showing the cards that arrived even if the round cannot be
/// worked out. What is lost is the annotation, which is the part that was not there before.
///
/// Handed a [`Snapshot`](crate::snapshot::Snapshot) rather than loading one, because it is
/// called from inside the snapshot, once per change — `Snapshot::read_rows`.
pub fn annotate_readouts_with(
    event: &Event,
    snapshot: &crate::snapshot::Snapshot,
    previous: Option<(&crate::snapshot::Snapshot, &steel_formats::reuse::Memo)>,
) -> (Vec<Arc<Value>>, Option<steel_formats::reuse::Memo>) {
    let typed = &snapshot.readouts.typed;
    let plain = || {
        typed
            .iter()
            .map(|read| Arc::new(steel_formats::without(crate::readout_http::row_of(read), &crate::readout_http::DETAIL_FIELDS)))
            .collect::<Vec<_>>()
    };
    let Some(format) = of_event(event) else { return (plain(), None) };
    if format.readout_columns().is_empty() || typed.is_empty() {
        return (plain(), None);
    }
    let ids: Vec<String> = typed.iter().map(|read| read.id.clone()).collect();
    let event_ref = event_ref(event);
    let config = schema_config(event, format.id());
    let input = Value::Null;
    let request = Request {
        event: &event_ref,
        config: &config,
        input: &input,
        data: &snapshot.data,
        readouts: &snapshot.readouts.values,
    };
    // The snapshot before, as the same event saw it: the snapshot cache only offers one whose
    // event settings are the same.
    let earlier = previous.map(|(was, memo)| {
        (
            Request { event: &event_ref, config: &config, input: &input, data: &was.data, readouts: &was.readouts.values },
            memo,
        )
    });
    // Timed under the format's own metric, like every other call into it.
    let function = if earlier.is_some() { "annotate_readouts_reusing" } else { "annotate_readouts" };
    let mut timer = crate::metrics::CallTimer::start(format.id(), function, snapshot.documents(format))
        .for_event(&event.id);
    let made = format.annotate_readouts_shared(
        &request,
        &ids,
        // Packed, as the format's own reads are: the punches are read to place a run in its
        // round and are not on the row that is kept.
        &|at| steel_formats::helpers::pack(crate::readout_http::row_of(&typed[at])),
        earlier.as_ref().map(|(r, m)| (r, *m)),
        &["punches", "splits", steel_formats::helpers::PACKED],
    );
    match made {
        Ok(made) => made,
        Err(e) => {
            timer.failed();
            tracing::warn!(event = %event.id, "the format could not read the cards: {e:#}");
            (plain(), None)
        }
    }
}

/// Rows with everything on them for a few reads — the ones somebody opens — made from the
/// reads themselves and what the snapshot kept of its classes. `settled` is each read's row
/// as the snapshot lists it, which says the round it was put in.
pub fn annotate_readouts_in_full(
    event: &Event,
    snapshot: &crate::snapshot::Snapshot,
    kept: Option<&steel_formats::reuse::Memo>,
    settled: &[&Value],
) -> Vec<Value> {
    let typed = &snapshot.readouts.typed;
    let mut rows: Vec<Value> = settled
        .iter()
        .filter_map(|listed| {
            let id = listed.get("id").and_then(Value::as_str)?;
            let read = typed.iter().find(|read| read.id == id)?;
            let mut row = crate::readout_http::row_of(read);
            if let (Some(stage), Some(object)) = (listed.get("stage_id").filter(|s| !s.is_null()), row.as_object_mut()) {
                object.insert("stage_id".to_owned(), stage.clone());
            }
            Some(row)
        })
        .collect();
    let Some(format) = of_event(event) else { return rows };
    if format.readout_columns().is_empty() || rows.is_empty() {
        return rows;
    }
    let event_ref = event_ref(event);
    let config = schema_config(event, format.id());
    let input = Value::Null;
    let request = Request { event: &event_ref, config: &config, input: &input, data: &snapshot.data, readouts: &snapshot.readouts.values };
    if let Err(e) = format.annotate_readouts_in_full(&request, &mut rows, kept) {
        tracing::warn!(event = %event.id, "the format could not read the cards in full: {e:#}");
    }
    rows
}

/// Whether nothing the event's results read moved from `was` to `now` — the format's own
/// answer ([`Format::results_unmoved`]), asked only where the card reads are the very same.
pub fn results_unmoved(event: &Event, was: &crate::snapshot::Snapshot, now: &crate::snapshot::Snapshot) -> bool {
    let Some(format) = of_event(event) else { return false };
    if !Arc::ptr_eq(&was.readouts, &now.readouts) {
        return false;
    }
    let event_ref = event_ref(event);
    let config = schema_config(event, format.id());
    let input = Value::Null;
    let previous = Request { event: &event_ref, config: &config, input: &input, data: &was.data, readouts: &was.readouts.values };
    let current = Request { event: &event_ref, config: &config, input: &input, data: &now.data, readouts: &now.readouts.values };
    format.results_unmoved(&previous, &current)
}

/// Lets the format fill in a collection's computed columns, on the rows a grid reads.
///
/// Only for a collection that declares one, so every other grid costs nothing. Failure is
/// logged and swallowed, for the reason [`annotate_readouts_with`] gives: the column is
/// blank, the screen still works.
pub async fn annotate_rows(
    services: &Services,
    event: &Event,
    format: &'static dyn Format,
    collection: &str,
    rows: &mut [Value],
) {
    let declares = format
        .collection(collection)
        .is_some_and(|spec| spec.columns.iter().any(|c| c.computed));
    if !declares || rows.is_empty() {
        return;
    }
    let snapshot = match crate::snapshot::of(services, event, format).await {
        Ok(snapshot) => snapshot,
        Err(e) => {
            tracing::warn!(event = %event.id, collection, "could not load the format's data: {e:?}");
            return;
        }
    };
    let event_ref = event_ref(event);
    let config = schema_config(event, format.id());
    let input = serde_json::json!({ "active_stage": event.active_stage });
    let request = Request {
        event: &event_ref,
        config: &config,
        input: &input,
        data: &snapshot.data,
        readouts: &snapshot.readouts.values,
    };
    let mut timer = crate::metrics::CallTimer::start(format.id(), "annotate_rows", snapshot.documents(format))
        .for_event(&event.id);
    if let Err(e) = format.annotate_rows(collection, &request, rows) {
        timer.failed();
        tracing::warn!(event = %event.id, collection, "the format could not fill its columns: {e:#}");
    }
}

/// Runs one of a native format's functions, on the event's current data.
///
/// The mirror of `plugin_http::invoke` for the scripted side, and deliberately the same
/// shape: same collections, same readouts, same config. The caller has already checked the
/// function's declared capability.
///
/// **A function anybody may read is answered once per change.** `Read` and `Public` ones are
/// functions of the event's data alone — the `invent_*` tools, which are random, need more
/// than reading — so the second caller at the same revision gets the first one's answer.
/// One that says otherwise (`FunctionSpec::volatile`, an export stamped with the time it
/// was made) and everything else runs every time.
pub async fn invoke(
    services: &Services,
    format: &'static dyn Format,
    event: &Event,
    function: &str,
    input: Value,
) -> ApiResult<Value> {
    // An archived race answers from its file (`crate::archive`): the same functions, the same
    // results, with nothing of it in the store.
    #[cfg(feature = "auth")]
    let snapshot = if event.archived.is_some() {
        crate::archive::snapshot(event, format).await.map_err(ApiError::Internal)?
    } else {
        crate::snapshot::of(services, event, format).await?
    };
    #[cfg(not(feature = "auth"))]
    let snapshot = crate::snapshot::of(services, event, format).await?;
    let input = with_register_clubs(services, format, event, function, input).await;
    // **A board is worked out whole and handed out by class** (`steel_formats::board`): the
    // question the format is asked leaves out which class, so one answer serves them all.
    let spec = format.functions().iter().find(|f| f.name == function);
    let by_class = spec.is_some_and(|f| f.by_class);
    let asked = input;
    let input = if by_class { steel_formats::board::whole_input(&asked) } else { asked.clone() };
    let event_ref = event_ref(event);
    let config = schema_config(event, format.id());
    let request = Request {
        event: &event_ref,
        config: &config,
        input: &input,
        data: &snapshot.data,
        readouts: &snapshot.readouts.values,
    };
    // **A board is made from the results the read log keeps**, class by class, one brought
    // up to date per card — not from every class worked out again. So the read log is made
    // first (itself only what moved), and what it kept goes with the question.
    let known = if by_class {
        snapshot.read_rows(event).await;
        snapshot.kept()
    } else {
        None
    };
    let run = || {
        // Timed only when it runs: a cached answer is not a call into the format.
        let mut timer = crate::metrics::CallTimer::start(format.id(), function, snapshot.documents(format))
            .for_event(&event.id);
        let answer = format
            .compute_knowing(function, &request, known)
            .map_err(|e| ApiError::BadRequest(format!("{e:#}")));
        if answer.is_err() {
            timer.failed();
        }
        // Checked where tests run: an answer is for a page, and a page knows punches one way.
        #[cfg(debug_assertions)]
        if let Ok(answer) = &answer {
            assert!(!says_packed(answer), "{function} answered with a read's punches still packed");
        }
        answer
    };
    let readable = format.functions().iter().any(|f| {
        f.name == function
            && !f.volatile
            && matches!(f.capability, steel_formats::Capability::Read | steel_formats::Capability::Public)
    });
    if !readable {
        return run();
    }
    if !by_class {
        return snapshot.answer(function, &input, run).await;
    }
    let whole = snapshot.answer_shared(function, &input, run).await?;
    if asked == input {
        return Ok(steel_formats::board::narrow(&asked, &whole));
    }
    // Kept under the question as it was asked, so a class is cut out once per change.
    snapshot.answer(&format!("{function}@class"), &asked, || Ok(steel_formats::board::narrow(&asked, &whole))).await
}

/// What saving `proposed` as the event's settings would do to what it holds
/// (`Format::setting_consequences`), on the event's current data.
pub async fn setting_consequences(
    services: &Services,
    format: &'static dyn Format,
    event: &Event,
    proposed: &Map<String, Value>,
    rounds: &Map<String, Value>,
) -> ApiResult<Vec<steel_formats::SettingConsequence>> {
    let snapshot = crate::snapshot::of(services, event, format).await?;
    let event_ref = event_ref(event);
    let config = with_registers_in_full(event, format, schema_config(event, format.id()));
    let input = Value::Null;
    let request = Request {
        event: &event_ref,
        config: &config,
        input: &input,
        data: &snapshot.data,
        readouts: &snapshot.readouts.values,
    };
    let mut consequences = format.setting_consequences(&request, proposed, rounds);
    consequences.extend(columns_turned_off(format, event, &snapshot.data, &config, proposed));
    Ok(consequences)
}

/// Whether the event answers `value` for `key` **everywhere it is asked**: in every round, where
/// rounds may answer for themselves (`ConfigField::per_stage`), else in its settings. What takes
/// a page away — one round with start times is reason enough for the start list to be there.
pub fn answers_everywhere(format: &dyn Format, config: Option<&Value>, rounds: &[Value], key: &str, value: &str) -> bool {
    let says = |held: Option<&Value>| {
        held.filter(|v| !v.is_null()).map(|held| match held {
            Value::String(text) => text.trim() == value,
            // A yes-or-no setting is stored as a boolean: `false` is the answer "false".
            other => other.to_string() == value,
        })
    };
    let for_all = says(config.and_then(|c| c.get(key))).unwrap_or(false);
    let per_stage = format.round_settings().iter().any(|f| f.key == key && f.per_stage);
    if !per_stage || rounds.is_empty() {
        return for_all;
    }
    rounds.iter().all(|round| says(round.get(key).filter(|v| v.as_str() != Some(""))).unwrap_or(for_all))
}

/// The event's answer to its format's `Columns` question, if it has one.
pub fn columns_answer<'a>(event: &'a Event, format: &'static dyn Format) -> Option<&'a Value> {
    let binding = event.schema.as_ref()?;
    let field = format
        .schema(&binding.schema_id)?
        .config
        .iter()
        .find(|f| f.kind == steel_formats::ConfigFieldKind::Columns)?;
    binding.config.get(&field.key)
}

/// A column that stops existing: said with how many rows hold something in it, which stays.
fn columns_turned_off(
    format: &'static dyn Format,
    event: &Event,
    data: &steel_formats::Collections,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
) -> Vec<steel_formats::SettingConsequence> {
    let Some(binding) = event.schema.as_ref() else { return Vec::new() };
    let Some(field) = format
        .schema(&binding.schema_id)
        .and_then(|s| s.config.iter().find(|f| f.kind == steel_formats::ConfigFieldKind::Columns))
    else {
        return Vec::new();
    };
    let off = |config: &Map<String, Value>, collection: &str, column: &str| {
        config.get(&field.key).and_then(|g| g.get(collection)).and_then(|c| c.get(column)).and_then(Value::as_str)
            == Some("off")
    };
    let mut out = Vec::new();
    for grid in steel_formats::grids_of(field, format.collections()) {
        for column in &grid.columns {
            if column.locked || off(before, &grid.collection, &column.field) || !off(after, &grid.collection, &column.field) {
                continue;
            }
            let held = data
                .get(&grid.collection)
                .iter()
                .filter(|doc| doc.get(&column.field).is_some_and(|v| !v.is_null() && v != "" && v != &Value::Array(vec![])))
                .count();
            if held == 0 {
                continue;
            }
            out.push(steel_formats::SettingConsequence {
                key: field.key.clone(),
                message: "{grid}: the column {column} will no longer exist. {count} rows hold something in it; it is kept, and comes back with the column.".into(),
                values: [
                    ("grid".to_owned(), Value::String(grid.label.clone())),
                    ("column".to_owned(), Value::String(column.label.clone())),
                    ("count".to_owned(), serde_json::json!(held)),
                ]
                .into_iter()
                .collect(),
            });
        }
    }
    out
}

/// `input` with the register's club names added, for a function that declared it wants them
/// (`FunctionSpec::register_clubs`). A register that cannot be read — none on this machine —
/// is no names rather than a failed export: the function names clubs as the entries do.
async fn with_register_clubs(
    services: &Services,
    format: &'static dyn Format,
    event: &Event,
    function: &str,
    mut input: Value,
) -> Value {
    if !format.functions().iter().any(|f| f.name == function && f.register_clubs) {
        return input;
    }
    let sources = registers_of(event);
    let clubs = match crate::registry::club_names_in(services.events.core_handle_ref(), Some(&sources)).await {
        Ok(clubs) => clubs,
        Err(error) => {
            tracing::warn!(%error, "the register's club names could not be read");
            Default::default()
        }
    };
    if !input.is_object() {
        input = Value::Object(Default::default());
    }
    input["register_clubs"] = serde_json::json!(clubs);
    input
}

// ---- the registry -----------------------------------------------------------

/// Every format this build carries.
pub fn all() -> &'static [&'static dyn Format] {
    steel_formats::all()
}

/// The format that declares the schema with this id.
pub fn by_schema(schema_id: &str) -> Option<&'static dyn Format> {
    steel_formats::by_schema(schema_id)
}

/// The format an event runs, when it runs one this build carries.
pub fn of_event(event: &Event) -> Option<&'static dyn Format> {
    event.schema.as_ref().and_then(|s| native(&s.plugin_id))
}

/// What a format looks like to the frontend.
///
/// The same shape the plugin registry served, because the browser's half of this — the
/// grids, the stage rail, the readiness notices — reads exactly these fields and does not
/// care where they came from. `loaded` is always true: a format is in the binary or it is
/// not, and one that is not is not in this list either.
#[derive(Debug, Clone, serde::Serialize)]
pub struct FormatSummary {
    pub id: &'static str,
    pub name: &'static str,
    pub description: Option<&'static str>,
    /// What it declares: collections, columns, functions, stages, schemas, checks.
    pub manifest: Declarations,
    /// Kept so a client written against the plugin registry keeps working unchanged.
    pub loaded: bool,
}

/// A format's declarations, as the frontend receives them.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Declarations {
    pub id: &'static str,
    pub name: &'static str,
    pub description: Option<&'static str>,
    /// Owned, because an event's own `Columns` setting reshapes them — see `list_event_plugins`.
    pub collections: Vec<steel_formats::CollectionSpec>,
    pub functions: &'static [steel_formats::FunctionSpec],
    pub event_schemas: &'static [steel_formats::EventSchema],
    pub host_features: &'static [steel_formats::HostFeature],
    pub default_access: Option<steel_formats::DefaultOrgGrant>,
    pub checks: &'static [steel_formats::ReadinessCheck],
    /// What a single round can be set to (`Format::round_settings`).
    pub round_settings: &'static [steel_formats::ConfigField],
    /// Owned rather than borrowed from the format, because a stage may be conditional and
    /// the condition is about *this* event — see `StageSpec::shown_when` and
    /// `list_event_plugins`, which is where it is evaluated.
    pub stages: Vec<steel_formats::StageSpec>,
    /// Whether a card read finds its round from the card rather than from a round somebody
    /// chose. True hides the round selector and the gate that asks for one — see
    /// `Format::routes_readouts_by_run_order`.
    pub routes_readouts_by_run_order: bool,
    /// Languages the *frontend* ships a catalogue for. Served for compatibility; the
    /// browser bundles its own now, so nothing fetches one.
    pub locales: &'static [&'static str],
}

impl FormatSummary {
    pub fn of(format: &'static dyn Format) -> Self {
        Self {
            id: format.id(),
            name: format.name(),
            description: format.description(),
            manifest: Declarations {
                id: format.id(),
                name: format.name(),
                description: format.description(),
                collections: format.collections().to_vec(),
                round_settings: format.round_settings(),
                functions: format.functions(),
                event_schemas: format.event_schemas(),
                host_features: format.host_features(),
                default_access: format.default_access(),
                checks: format.checks(),
                stages: format.stages().to_vec(),
                routes_readouts_by_run_order: format.routes_readouts_by_run_order(None),
                locales: &["hu"],
            },
            loaded: true,
        }
    }
}

/// The namespace a format's collection is stored under, derived by the host.
///
/// The format never names this: it supplies only a collection name, already restricted to
/// `[a-z0-9_]`, and the event and format ids come from the request path. That is what keeps
/// one format's data out of another's, and out of the core namespaces.
///
/// **The word `plugin` stays in the key.** Every event ever created has its documents under
/// `{slug}:plugin:{id}:{collection}`, and renaming the segment would move all of them. A
/// small embarrassment in a storage key is cheaper than a migration of everybody's data.
pub fn data_namespace(event_slug: &str, format_id: &str, collection: &str) -> String {
    format!("{event_slug}:plugin:{format_id}:{collection}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_storage_key_still_says_plugin() {
        assert_eq!(
            super::data_namespace("spring-cup-1234abcd", "multiday", "competitors"),
            "spring-cup-1234abcd:plugin:multiday:competitors"
        );
    }
}

/// Whether `value` carries a read's punches packed (`steel_formats::helpers::PACKED`) anywhere
/// in it — the server's own form, which no answer may hold.
#[cfg(debug_assertions)]
fn says_packed(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.contains_key(steel_formats::helpers::PACKED) || fields.values().any(says_packed),
        Value::Array(items) => items.iter().any(says_packed),
        _ => false,
    }
}
