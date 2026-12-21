//! HTTP surface for the formats: what an event runs, storing its data, and calling its
//! logic.
//!
//! There is no registry any more and nothing to install: a format is in the binary. What is
//! left is the part that was always about the *event* — which format it runs, who may read
//! and write each of its collections, and the routes its screens work through.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_formats::Format;

use crate::api::{EventSchemaOption, EVENTS_PATH, EVENT_SCHEMAS_PATH, READINESS_SUFFIX};
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::format_host::{data_namespace, native, FormatSummary};
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_plugins(router: Router, services: Arc<Services>) -> Router {
    let for_sync = services.clone();
    let ev = EVENTS_PATH;
    let plugins = Router::new()
        // Every format this build carries. Read by the create-event form.
        .route(EVENT_SCHEMAS_PATH, get(list_event_schemas))
        // What this event runs.
        .route(&format!("{ev}/{{eid}}/plugins"), get(list_event_plugins))
        // What the event's own format says still needs doing.
        .route(&format!("{ev}/{{eid}}/{READINESS_SUFFIX}"), get(event_readiness))
        // Host facilities a format asked for, under the format that asked.
        .route(
            &format!("{ev}/{{eid}}/plugins/{{pid}}/features/category_import/plan"),
            post(plan_category_import),
        )
        .route(
            &format!("{ev}/{{eid}}/plugins/{{pid}}/features/category_import/apply"),
            post(apply_category_import),
        )
        // Format-owned data.
        .route(
            &format!("{ev}/{{eid}}/plugins/{{pid}}/data/{{collection}}"),
            get(list_docs).post(create_doc),
        )
        // One page of a collection, sifted here rather than in the browser. POST because
        // a query carries structured filters and is not a thing to cache.
        .route(
            &format!("{ev}/{{eid}}/plugins/{{pid}}/data/{{collection}}/query"),
            post(query_docs),
        )
        // What was changed most recently, which is a different question from any query
        // over the documents — it is answered from the change trail.
        .route(
            &format!("{ev}/{{eid}}/plugins/{{pid}}/data/{{collection}}/recent"),
            post(recent_docs),
        )
        // What is in a column, for the tick-box filter and for a column that suggests
        // what has been typed into it before.
        .route(
            &format!("{ev}/{{eid}}/plugins/{{pid}}/data/{{collection}}/values"),
            post(column_values),
        )
        .route(
            &format!("{ev}/{{eid}}/plugins/{{pid}}/data/{{collection}}/{{doc}}"),
            put(put_doc).patch(patch_doc).delete(delete_doc),
        )
        // Calling format logic.
        .route(&format!("{ev}/{{eid}}/plugins/{{pid}}/call/{{function}}"), post(call_function))
        .with_state(services);

    // The one request that brings a browser's copy of an event up to date — beside the routes
    // it replaces for the screens that use it, mounted wherever they are.
    crate::sync_http::attach_sync(router.merge(plugins), for_sync)
}

// ---- registry ---------------------------------------------------------------

/// `GET /api/event-schemas` — every format the installed plugins advertise.
///
/// Flattened across plugins because that is how it is chosen: an organiser picks a
/// format, not a plugin, and which bundle provides it is incidental. Only schemas whose
/// script actually compiled are listed — offering a format that cannot run would create
/// events that can never be operated.
async fn list_event_schemas(
    State(_services): State<Arc<Services>>,
    AuthUser(_claims): AuthUser,
) -> ApiResult<Json<Vec<EventSchemaOption>>> {
    let mut out = Vec::new();
    for format in crate::format_host::all() {
        for schema in format.event_schemas() {
            out.push(EventSchemaOption {
                plugin_id: format.id().to_owned(),
                plugin_name: format.name().to_owned(),
                // One version for every format, because there is one binary. It used to be
                // per bundle, when they could be installed and replaced one at a time.
                plugin_version: env!("CARGO_PKG_VERSION").to_owned(),
                id: schema.id.clone(),
                name: schema.name.clone(),
                description: schema.description.clone(),
                config: schema.config.iter().cloned().map(|f| served(f, *format)).collect(),
                default_access: format.default_access(),
                locales: vec!["hu".to_owned()],
                offer: schema.offer,
                steps: schema.steps.clone(),
                summary: schema.summary.clone(),
                rule_sets: schema.rule_sets.clone(),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(out))
}

/// A question as the form needs it: a `Registers` one offers the registers this build knows,
/// all ticked to begin with; a `Columns` one carries its grids' columns.
fn served(mut field: steel_formats::ConfigField, format: &'static dyn steel_formats::Format) -> steel_formats::ConfigField {
    if field.kind == steel_formats::ConfigFieldKind::Columns {
        field.grids = steel_formats::grids_of(&field, format.collections());
    }
    if field.kind == steel_formats::ConfigFieldKind::Registers {
        field.options = crate::registry::SOURCES
            .iter()
            .map(|s| steel_formats::ConfigOption {
                value: (*s).to_owned(),
                label: (*s).to_owned(),
                description: crate::registry::describe(s).map(str::to_owned),
                phrase: None,
            })
            .collect();
        field.default = Some(serde_json::json!(crate::registry::SOURCES));
    }
    field
}

// ---- readiness ---------------------------------------------------------------

/// `GET {EVENTS_PATH}/{eid}/readiness` — the plugin-declared conditions still firing.
///
/// Any role on the event may ask: the point is to be seen on the page an organiser
/// lands on. Checks over collections the caller cannot read are filtered out inside
/// [`crate::readiness::evaluate`], so a viewer learns nothing from the answer that they
/// could not already read directly.
async fn event_readiness(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Vec<crate::readiness::ReadinessItem>>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    Ok(Json(crate::readiness::evaluate(&services, &event, role).await?))
}

// ---- host features -----------------------------------------------------------

/// Body of `POST .../features/category_import/plan` — the course file, as text.
#[derive(Debug, Deserialize)]
struct PlanCategoryImportRequest {
    /// The IOF XML a course planner exported.
    xml: String,
}

/// Resolves the event, plugin and field map for a category import.
///
/// Both the feature's own capability *and* the target collection's write policy must be
/// satisfied. That ordering is deliberate: a manifest can make importing stricter than
/// hand entry, never looser, because the collection's declared policy still applies to
/// every document the import writes. A plugin that never asked for the feature has no
/// route here at all, which is what makes "appears when a plugin requests it" true of
/// the server and not only of the UI.
async fn category_import_context(
    services: &Services,
    eid: &str,
    pid: &str,
    claims: &crate::auth::FirebaseClaims,
) -> ApiResult<(
    crate::event::Event,
    String,
    steel_formats::CategoryFieldMap,
    Option<steel_formats::CourseFieldMap>,
)> {
    let (event, role, format) = plugin_context(services, eid, pid, claims).await?;
    let feature = format.host_feature("category_import").ok_or(ApiError::NotFound)?;
    let steel_formats::HostFeature::CategoryImport(spec) = feature;
    if !spec.capability.satisfied_by(role) {
        return Err(ApiError::Forbidden);
    }
    require(format, &spec.collection, Some(role), Op::Write)?;
    if let Some(courses) = &spec.courses {
        require(format, &courses.collection, Some(role), Op::Write)?;
    }
    Ok((event, spec.collection.clone(), spec.fields.clone(), spec.courses.clone()))
}

/// `POST .../features/category_import/plan` — what importing this file would change.
///
/// Nothing is written. A course file routinely disagrees with the event — a renamed
/// class, a course with no start marked — and only the organiser can judge that, so the
/// plan goes back to them first.
async fn plan_category_import(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, pid)): Path<(String, String)>,
    Json(body): Json<PlanCategoryImportRequest>,
) -> ApiResult<Json<crate::category_import::ImportPlan>> {
    let (event, collection, fields, _) =
        category_import_context(&services, &eid, &pid, &claims).await?;

    let data = crate::iof::parse_courses(&body.xml)
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    let existing = load_collection(&services, &event, &pid, &collection).await?;
    Ok(Json(crate::category_import::plan(&data, &existing, &fields)))
}

/// `POST .../features/category_import/apply` — writes the confirmed plan.
///
/// The client sends back the plan it showed, minus the rows the organiser unticked. The names
/// and courses are the organiser's decision and are honoured; which stored document each row
/// writes to is resolved again here, because a plan that sat in a browser while somebody renamed
/// a class must not overwrite the wrong one. Every row goes through the same `write_doc` as hand
/// entry, so `validate` runs and the trail attributes it to the importer.
///
/// **Which field the courses land in**: the format names one and a plan may name another with
/// `controls_field`, for a format with a course *per round* on its classes, both out of the same planner. The named field
/// must be a declared column, so this is a choice among the format's own fields rather than a way
/// to write anywhere.
async fn apply_category_import(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, pid)): Path<(String, String)>,
    Json(mut plan): Json<crate::category_import::ImportPlan>,
) -> ApiResult<Json<ImportResult>> {
    let (event, collection, mut fields, courses) =
        category_import_context(&services, &eid, &pid, &claims).await?;
    if let Some(courses) = courses {
        return apply_course_import(&services, &claims, operation, &event, &pid, &collection, &fields, &courses, plan)
            .await
            .map(Json);
    }

    if let Some(field) = plan.controls_field.clone() {
        let declared = native(&pid)
            .and_then(|format| format.collection(&collection))
            .is_some_and(|spec| spec.columns.iter().any(|c| c.field == field));
        if !declared {
            return Err(ApiError::BadRequest(format!(
                "{field} is not a column of {collection}"
            )));
        }
        fields.controls = field;
    }

    let existing = load_collection(&services, &event, &pid, &collection).await?;
    crate::category_import::rematch(&mut plan, &existing, &fields);

    // One import is one act, however many classes it creates: the history should say
    // "imported the courses" and let somebody open it, not list ninety creates.
    let actor = Actor::from_claims(&claims)
        .during(operation.or_labelled("Imported classes and courses"));
    let mut created = 0;
    let mut updated = 0;
    for (id, doc) in crate::category_import::apply(&plan, &existing, &fields) {
        let is_update = id.is_some();
        write_doc(&services, &event, &pid, &collection, id, doc, None, &actor).await?;
        if is_update {
            updated += 1;
        } else {
            created += 1;
        }
    }
    Ok(Json(ImportResult { created, updated, courses_created: 0, courses_updated: 0 }))
}

/// [`apply_category_import`] for a format whose courses are documents of their own, one per
/// course per stage (`CategoryImportSpec::courses`): the plan must say which stage, the classes
/// it names are created where the event lacks them and otherwise left alone, and that stage's
/// courses are written from the file. One operation, like the other.
#[allow(clippy::too_many_arguments)]
async fn apply_course_import(
    services: &Services,
    claims: &crate::auth::FirebaseClaims,
    operation: crate::audit::Operation,
    event: &crate::event::Event,
    pid: &str,
    collection: &str,
    fields: &steel_formats::CategoryFieldMap,
    courses: &steel_formats::CourseFieldMap,
    mut plan: crate::category_import::ImportPlan,
) -> ApiResult<ImportResult> {
    let stage_id = plan
        .stage_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("say which stage these courses are for".into()))?;
    let stages = native(pid)
        .and_then(|format| format.collection(&courses.collection))
        .and_then(|spec| spec.columns.iter().find(|c| c.field == courses.stage))
        .and_then(|column| column.reference.as_ref())
        .map(|reference| reference.collection.clone())
        .ok_or(ApiError::NotFound)?;
    if !load_collection(services, event, pid, &stages)
        .await?
        .iter()
        .any(|doc| doc["id"].as_str() == Some(stage_id.as_str()))
    {
        return Err(ApiError::BadRequest("that stage is not one of this event's".into()));
    }

    let existing = load_collection(services, event, pid, collection).await?;
    crate::category_import::rematch(&mut plan, &existing, fields);
    let actor = Actor::from_claims(claims).during(operation.or_labelled("Imported courses"));

    let mut class_ids = std::collections::HashMap::new();
    let mut created = 0;
    for category in &plan.categories {
        let id = match &category.existing_id {
            Some(id) => {
                // Put onto a class of another name by hand: that class remembers the file's.
                if category.mapped_to.is_some()
                    && let Some(doc) = existing.iter().find(|d| d["id"].as_str() == Some(id.as_str()))
                    && let Some(doc) = crate::category_import::remember_file_name(doc, &category.name, fields)
                {
                    write_doc(services, event, pid, collection, Some(id.clone()), doc, None, &actor).await?;
                }
                id.clone()
            }
            None => {
                let doc = serde_json::json!({ (fields.name.as_str()): category.name.trim() });
                let written = write_doc(services, event, pid, collection, None, doc, None, &actor).await?;
                created += 1;
                written.doc["id"].as_str().unwrap_or_default().to_owned()
            }
        };
        class_ids.insert(category.name.trim().to_lowercase(), id);
    }

    let stored = load_collection(services, event, pid, &courses.collection).await?;
    let (mut courses_created, mut courses_updated) = (0, 0);
    for (id, doc) in
        crate::category_import::apply_courses(&plan, &stage_id, &stored, &class_ids, courses)
    {
        if id.is_some() {
            courses_updated += 1;
        } else {
            courses_created += 1;
        }
        write_doc(services, event, pid, &courses.collection, id, doc, None, &actor).await?;
    }
    if let Some(positions) = courses.positions.as_ref().filter(|_| !plan.controls.is_empty()) {
        let doc = serde_json::json!({ "stage_id": stage_id, "controls": plan.controls });
        write_doc(services, event, pid, positions, Some(stage_id.clone()), doc, None, &actor).await?;
    }
    Ok(ImportResult { created, updated: 0, courses_created, courses_updated })
}

/// What an applied import did.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportResult {
    pub created: usize,
    pub updated: usize,
    /// Courses written as documents of their own, for a format that keeps them so.
    #[serde(default)]
    pub courses_created: usize,
    #[serde(default)]
    pub courses_updated: usize,
}

/// Every document currently in one of a plugin's collections.
async fn load_collection(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    collection: &str,
) -> ApiResult<Vec<serde_json::Value>> {
    let ns = data_namespace(&event.slug, pid, collection);
    let pairs = services
        .events
        .core()
        .get_by_prefix::<serde_json::Value>(&ns, "", "$")
        .await?;
    Ok(pairs.into_iter().map(|(_, v)| v).collect())
}

/// One collection's documents for a *read* — a list, a grid, a count, a lookup — from this
/// process's copy when nothing has been written to it since (`crate::snapshot::collection`).
///
/// Not for the checks a write makes, which use [`load_collection`]: those want exactly what
/// they named, read now.
async fn read_collection(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    collection: &str,
) -> ApiResult<Arc<Vec<serde_json::Value>>> {
    let ns = data_namespace(&event.slug, pid, collection);
    Ok(crate::snapshot::collection(services, &ns).await?.1)
}

// ---- per-event enablement ---------------------------------------------------

/// `GET .../plugins` — the plugins this event runs.
///
/// Open to the public on a public event, because the results page cannot render without
/// it: the manifest is what says which stages exist and which of them are publishable,
/// and the module URL is already served without a token. What a race is run on is not a
/// secret — it is printed on the entry form.
async fn list_event_plugins(
    State(services): State<Arc<Services>>,
    crate::auth::MaybeAuthUser(claims): crate::auth::MaybeAuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Vec<FormatSummary>>> {
    let (event, _access) =
        crate::events_http::authorize_public(&services, &eid, claims.as_ref()).await?;
    Ok(Json(event_plugins(&services, &event).await?))
}

/// The formats an event runs, as this event has them — its stages and its grids' columns.
pub(crate) async fn event_plugins(services: &Services, event: &crate::event::Event) -> ApiResult<Vec<FormatSummary>> {
    let mut out = Vec::new();
    for id in event_formats(event) {
        if let Some(format) = native(id) {
            let mut summary = FormatSummary::of(format);
            summary.manifest.routes_readouts_by_run_order =
                format.routes_readouts_by_run_order(event.schema.as_ref().map(|s| &s.config));
            summary.manifest.stages = shown_stages(services, event, id, summary.manifest.stages).await?;
            // The grids as this event has them: columns it turned off are not there at all.
            steel_formats::apply_setting_columns(&mut summary.manifest.collections, event.schema.as_ref().map(|s| &s.config));
            steel_formats::apply_columns(
                &mut summary.manifest.collections,
                crate::format_host::columns_answer(event, format),
            );
            out.push(summary);
        }
    }
    Ok(out)
}

/// The stages this event actually has a use for.
///
/// A stage may say it is only for events where some document says so — the chase's start
/// times are a page of a stage race whose last round is run as a chase, and a nonsense on
/// every other event. Which one it is cannot be known until somebody has said so on a round,
/// so it is answered here, against this event's own documents, on a route that is already
/// per event.
///
/// One read per conditional stage, and almost every format has none.
async fn shown_stages(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    stages: Vec<steel_formats::StageSpec>,
) -> ApiResult<Vec<steel_formats::StageSpec>> {
    let config = event.schema.as_ref().map(|s| &s.config);
    let Some(format) = native(pid) else { return Ok(stages) };
    let rounds = match format.rounds_collection() {
        Some(collection) => read_collection(services, event, pid, collection).await?,
        None => Default::default(),
    };
    let mut kept = Vec::with_capacity(stages.len());
    for stage in stages {
        // The decision kind first: an answer the organiser gave, rather than a document.
        if let Some((key, value)) = stage.hidden_when_setting.clone()
            && crate::format_host::answers_everywhere(format, config, &rounds, &key, &value)
        {
            continue;
        }
        // And the opposite: only where the answer is given, so an event without it lacks the page.
        if let Some((key, value)) = stage.shown_when_setting.clone()
            && !steel_formats::answers(config, &key, &value)
        {
            continue;
        }
        let Some((collection, field, value)) = stage.shown_when.clone() else {
            kept.push(stage);
            continue;
        };
        let says_so = read_collection(services, event, pid, &collection)
            .await?
            .iter()
            .any(|doc| {
                doc.get(&field).map(|held| match held {
                    serde_json::Value::String(s) => s.trim() == value,
                    // `seeded:{id}` and the like: the answer names something after a colon.
                    other => other.to_string().trim_matches('"') == value,
                }) == Some(true)
                    || doc
                        .get(&field)
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|s| s.split(':').next() == Some(value.as_str()))
            });
        if says_so {
            kept.push(stage);
        }
    }
    Ok(kept)
}

/// The formats an event runs.
///
/// Its schema's, first and foremost. `event.plugins` is what an event created under the
/// plugin system listed as *enabled*, and it is still read so those events open unchanged —
/// but nothing writes to it any more: with the formats in the binary there is nothing to
/// enable, and an event runs the one format its schema names.
pub(crate) fn event_formats(event: &crate::event::Event) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    if let Some(schema) = &event.schema {
        out.push(&schema.plugin_id);
    }
    for id in &event.plugins {
        if !out.contains(&id.as_str()) {
            out.push(id);
        }
    }
    out
}

// ---- format-owned data ------------------------------------------------------

/// Resolves the event, the caller's role, and the format — checking that the format is one
/// this event actually runs, so a request naming another cannot reach its data.
async fn plugin_context(
    services: &Services,
    eid: &str,
    pid: &str,
    claims: &crate::auth::FirebaseClaims,
) -> ApiResult<(crate::event::Event, crate::rbac::Role, &'static dyn Format)> {
    let (event, role) = authorize(services, eid, claims).await?;
    if !event.plugins.iter().any(|p| p == pid) {
        return Err(ApiError::NotFound);
    }
    Ok((event, role, native(pid).ok_or(ApiError::NotFound)?))
}

/// [`plugin_context`], for a route the public may also reach.
///
/// The [`Access`](crate::access::Access) it returns is `Public` only for a caller who is
/// not signed in, on an event that is. Everything downstream of it — the capability
/// check, the field filter — takes that value rather than asking again, so there is one
/// answer per request to the question of who this is.
#[allow(clippy::type_complexity)]
async fn plugin_context_public(
    services: &Services,
    eid: &str,
    pid: &str,
    claims: Option<&crate::auth::FirebaseClaims>,
) -> ApiResult<(crate::event::Event, crate::access::Access, &'static dyn Format)> {
    let (event, access) = crate::events_http::authorize_public(services, eid, claims).await?;
    if !event.plugins.iter().any(|p| p == pid) {
        return Err(ApiError::NotFound);
    }
    Ok((event, access, native(pid).ok_or(ApiError::NotFound)?))
}

/// Checks a declared capability, treating an undeclared collection as non-existent.
///
/// `role` is `None` for a caller who is not signed in, which only ever satisfies
/// [`Capability::Public`](crate::Capability::Public). One function for both so the read
/// rule cannot be written twice and drift; the anonymous case is a value passed in, not a
/// second code path.
fn require(
    format: &'static dyn Format,
    collection: &str,
    role: Option<crate::rbac::Role>,
    op: Op,
) -> ApiResult<()> {
    let spec = format.collection(collection).ok_or(ApiError::NotFound)?;
    let needed = match op {
        Op::Read => spec.read,
        Op::Write => spec.write,
        Op::Delete => spec.delete,
    };
    if needed.satisfied_by_caller(role) {
        Ok(())
    } else if role.is_some() {
        Err(ApiError::Forbidden)
    } else {
        // Not 403. To somebody who is not signed in, a collection they may not read is
        // indistinguishable from one that does not exist, and saying which would let an
        // anonymous caller map what a private event holds by asking for names.
        Err(ApiError::NotFound)
    }
}

#[derive(Clone, Copy)]
enum Op {
    Read,
    Write,
    Delete,
}

/// `GET .../plugins/{pid}/data/{collection}` — the collection's documents.
///
/// Reachable without signing in when the event is public **and** the bundle declared this
/// collection `read: public`, in which case every document leaves through the field
/// whitelist the same manifest declared. A collection that said nothing is not merely
/// filtered to nothing: it 404s, so an anonymous caller cannot learn which collections an
/// event has by watching empty arrays come back from some names and errors from others.
async fn list_docs(
    State(services): State<Arc<Services>>,
    crate::auth::MaybeAuthUser(claims): crate::auth::MaybeAuthUser,
    Path((eid, pid, collection)): Path<(String, String, String)>,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    let (event, access, format) =
        plugin_context_public(&services, &eid, &pid, claims.as_ref()).await?;
    require(format, &collection, access.role(), Op::Read)?;

    let mut docs = read_collection(&services, &event, &pid, &collection).await?.as_ref().clone();
    // In the order the collection declares (classes: their place, then their name), so every
    // list drawn from this — a picker of classes, say — is in the order the organiser set.
    if let Some(spec) = format.collection(&collection).filter(|spec| !spec.order.is_empty()) {
        let by = spec.order.clone();
        sort_by_fields(spec, &by, &mut docs);
    }
    let docs = std::sync::Arc::new(docs);

    if access.is_signed_in() {
        return Ok(Json(docs.as_ref().clone()));
    }
    // The published columns of each document, and nothing else. Read from the spec here
    // rather than carried down from `require`, so the fields that leave and the policy
    // that let the caller in are read off the same declaration in the same request.
    let fields = format.collection(&collection)
        .map(|spec| spec.public_fields.clone())
        .unwrap_or_default();
    Ok(Json(docs.iter().map(|doc| crate::public_view::public_document(doc, &fields)).collect()))
}

async fn create_doc(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, pid, collection)): Path<(String, String, String)>,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    let (event, role, format) = plugin_context(&services, &eid, &pid, &claims).await?;
    require(format, &collection, Some(role), Op::Write)?;
    // While another machine is running this event, it is the only writer of race data.
    // The 409 names it and says where to send the change instead.
    crate::master_http::require_writable(&services, &event).await?;
    crate::master_http::require_queued_write(&services, &event).await?;
    let actor = Actor::from_claims(&claims).during(operation);
    let written = write_doc(&services, &event, &pid, &collection, None, body, None, &actor).await?;
    Ok((StatusCode::CREATED, Json(written.doc)))
}

/// `?confirmed=true`: the writer was warned about this change and went ahead.
#[derive(Debug, Default, Deserialize)]
pub struct Confirm {
    #[serde(default)]
    pub confirmed: bool,
}

async fn put_doc(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, pid, collection, doc_id)): Path<(String, String, String, String)>,
    axum::extract::Query(confirm): axum::extract::Query<Confirm>,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Json<serde_json::Value>> {
    let (event, role, format) = plugin_context(&services, &eid, &pid, &claims).await?;
    require(format, &collection, Some(role), Op::Write)?;
    crate::master_http::require_writable(&services, &event).await?;
    crate::master_http::require_queued_write(&services, &event).await?;
    let actor = Actor::from_claims(&claims).during(operation);
    let written = write_doc_confirmed(
        &services, &event, &pid, &collection, Some(doc_id), body, None, &actor, confirm.confirmed,
    )
    .await?;
    Ok(Json(written.doc))
}

/// `POST .../data/{collection}/query` — one page of a collection.
///
/// The collection's own `read` capability gates it, exactly as the list route is gated:
/// this is a way to read less, not a way to read something else. What may be sorted,
/// filtered, grouped and searched comes from the manifest's columns, and
/// [`grid_query::run`](crate::grid_query::run) refuses anything they did not allow.
async fn query_docs(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, pid, collection)): Path<(String, String, String)>,
    Json(query): Json<crate::grid_query::GridQuery>,
) -> ApiResult<Json<crate::grid_query::GridPage>> {
    let (event, role, format) = plugin_context(&services, &eid, &pid, &claims).await?;
    require(format, &collection, Some(role), Op::Read)?;

    let spec = format.collection(&collection)
        .ok_or(ApiError::NotFound)?;

    let mut docs = read_collection(&services, &event, &pid, &collection).await?.as_ref().clone();
    fill_counts(&services, &event, &pid, &spec.columns, &mut docs).await?;
    fill_lookups(&services, &event, &pid, &spec.columns, &mut docs).await?;
    crate::format_host::annotate_rows(&services, &event, format, &collection, &mut docs).await;

    let order = group_order(&services, &event, &pid, &spec.columns, &query).await?;
    let mut page = crate::grid_query::run_grouped(docs, &spec.columns, &query, order.as_deref())?;
    // The columns the grid draws are the event's: one it turned off is not drawn. What may be
    // filtered and sorted stays what the format declared, so a screen that filters on a field
    // nobody shows still works.
    let mut shaped = [spec.clone()];
    steel_formats::apply_setting_columns(&mut shaped, event.schema.as_ref().map(|s| &s.config));
    steel_formats::apply_columns(&mut shaped, crate::format_host::columns_answer(&event, format));
    let [spec] = shaped;
    page.columns = spec.columns;
    Ok(Json(page))
}

/// The ids of the grouping column's own collection, in that collection's order.
///
/// Only when grouping by a reference, and only one extra read: the collection being pointed
/// at, sorted by the fields it declared (`CollectionSpec::order`), falling back to the label
/// field so a collection that declared nothing still groups by something readable rather than
/// by a uuid. `None` for everything else, which leaves the grouping exactly as it was.
async fn group_order(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    columns: &[steel_formats::ColumnSpec],
    query: &crate::grid_query::GridQuery,
) -> ApiResult<Option<Vec<String>>> {
    // The first field named; a grouping by several is ordered by the first, then by kind.
    let Some(field) = query.group.as_deref().and_then(|g| g.split(',').next()).map(str::trim)
    else {
        return Ok(None);
    };
    let Some(column) = columns.iter().find(|c| c.field == field) else { return Ok(None) };
    // The column that points at another collection — `reference` for the one-id kind that
    // `stage_id` is, which is the case grouping actually uses.
    let Some(reference) = column.reference.as_ref() else { return Ok(None) };
    let Some(format) = native(pid) else { return Ok(None) };
    let Some(spec) = format.collection(&reference.collection) else { return Ok(None) };

    let mut docs = read_collection(services, event, pid, &reference.collection).await?.as_ref().clone();

    let by: Vec<String> = if spec.order.is_empty() {
        vec![reference.label_field.clone()]
    } else {
        spec.order.clone()
    };
    sort_by_fields(spec, &by, &mut docs);
    Ok(Some(
        docs.iter()
            .map(|doc| doc.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_owned())
            .collect(),
    ))
}

/// Sorts documents of `spec` by the fields named, the way a collection's declared order means
/// them: numbers as numbers (or day 10 comes before day 2), an unfilled number after the filled
/// ones — a class given no place yet goes to the end, not ahead of the first.
fn sort_by_fields(spec: &steel_formats::CollectionSpec, by: &[String], docs: &mut [serde_json::Value]) {
    let numeric = |f: &str| {
        spec.columns.iter().any(|c| c.field == f && c.kind == steel_formats::ColumnKind::Number)
    };
    let key = |doc: &serde_json::Value| -> Vec<String> {
        by.iter()
            .map(|f| match doc.get(f) {
                None | Some(serde_json::Value::Null) if numeric(f) => format!("{:020}", i64::MAX),
                Some(serde_json::Value::Number(n)) => format!("{:020}", n.as_i64().unwrap_or(0)),
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => String::new(),
            })
            .collect()
    };
    docs.sort_by_key(key);
}

/// Fills in the [`count_of`](steel_formats::ColumnSpec::count_of) columns.
///
/// The collection doing the pointing, from this process's copy, then a tally in memory. Deliberately computed here rather than stored: a count written into a
/// document is wrong from the next entry onwards, and every screen that showed it would be
/// showing a number nobody can see is stale.
async fn fill_counts(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    columns: &[steel_formats::ColumnSpec],
    docs: &mut [serde_json::Value],
) -> ApiResult<()> {
    for column in columns {
        let Some(count) = &column.count_of else { continue };
        // The pointing collection as this process already holds it — the same copy every
        // grid of it is drawn from, read again only when somebody has written to it.
        let others = read_collection(services, event, pid, &count.collection).await?;
        let mut tally: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for other in others.iter() {
            // A narrowed count — "how many of them are vacant" — counts only the flagged.
            if let Some(when) = &count.when
                && other.get(when).and_then(serde_json::Value::as_bool) != Some(true)
            {
                continue;
            }
            if let Some(id) = other.get(&count.field).and_then(serde_json::Value::as_str) {
                *tally.entry(id.to_owned()).or_insert(0) += 1;
            }
        }
        for doc in docs.iter_mut() {
            let id = doc.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
            if let Some(object) = doc.as_object_mut() {
                object.insert(
                    column.field.clone(),
                    serde_json::Value::from(tally.get(&id).copied().unwrap_or(0)),
                );
            }
        }
    }
    Ok(())
}

/// Fills in the [`lookup`](steel_formats::ColumnSpec::lookup) columns.
///
/// One extra read per collection looked into, then a join in memory — [`fill_counts`]'s bargain,
/// for its reason: the value belongs to the other document, so a copy written onto this one is
/// wrong from the moment that document changes. Computing it here is also what makes it sortable
/// and filterable, the grid query running over what this function has finished with.
///
/// Both fields of a lookup are read in one pass, because the choice between them is per row: two
/// entries in one class pay different prices, and a third tick can empty the column outright — a
/// fee already paid is not owed. Decided here rather than in the interface, so the number that
/// sorts is the number on the screen.
async fn fill_lookups(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    columns: &[steel_formats::ColumnSpec],
    docs: &mut [serde_json::Value],
) -> ApiResult<()> {
    for column in columns {
        let Some(lookup) = &column.lookup else { continue };
        let others = read_collection(services, event, pid, &lookup.collection).await?;
        let by_id: std::collections::HashMap<String, serde_json::Value> = others
            .iter()
            .filter_map(|doc| {
                let id = doc.get("id")?.as_str()?.to_owned();
                Some((id, doc.clone()))
            })
            .collect();

        let ticked = |doc: &serde_json::Value, field: &str| {
            doc.get(field).and_then(serde_json::Value::as_bool).unwrap_or(false)
        };

        for doc in docs.iter_mut() {
            // A row that has answered the question this column asks shows nothing at all —
            // an entry whose fee is paid owes no more of it. Before the lookup rather than
            // after, so a blanked row costs no read and, more to the point, so it stays
            // blank in a class nobody has priced instead of depending on which of the two
            // reasons for emptiness got there first.
            if lookup.blank_when.as_deref().is_some_and(|field| ticked(doc, field)) {
                if let Some(object) = doc.as_object_mut() {
                    object.insert(column.field.clone(), serde_json::Value::Null);
                }
                continue;
            }
            let target = doc
                .get(&lookup.via)
                .and_then(|v| v.as_str())
                .and_then(|id| by_id.get(id));
            // Which of the two fields this row is on. `when` is a boolean on *this*
            // document; absent counts as false, the way the format normalises it on the way
            // in — a row that predates the tick is on the ordinary price.
            let field = match (&lookup.alternate, &lookup.when) {
                (Some(alternate), Some(when)) if ticked(doc, when) => alternate.as_str(),
                _ => lookup.field.as_str(),
            };
            // `null` where the row points nowhere, or points at a document with no price
            // set. The grid draws that as a dash, which is the honest answer: nobody has
            // said what this class costs.
            let value = target
                .and_then(|other| other.get(field))
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            if let Some(object) = doc.as_object_mut() {
                object.insert(column.field.clone(), value);
            }
        }
    }
    Ok(())
}

/// The fields of a collection that the server computes as it answers, and therefore never
/// stores.
///
/// They go out on every document a grid reads, so an editor that saves a whole row sends
/// them straight back — and without this they would be written, freezing a count or a fee
/// at whatever it happened to be when somebody opened the row. Dropped on the way in rather
/// than refused, because the request is not wrong: it is echoing what it was given.
fn computed_fields(columns: &[steel_formats::ColumnSpec]) -> Vec<&str> {
    columns
        .iter()
        .filter(|column| column.count_of.is_some() || column.lookup.is_some() || column.computed)
        .map(|column| column.field.as_str())
        .collect()
}

/// For each [`keeps_original`](steel_formats::ColumnSpec::keeps_original) column this write
/// changes, keeps the value it replaces under [`ORIGINALS_FIELD`](steel_formats::ORIGINALS_FIELD)
/// — once, so a second correction still shows what the source said rather than the first
/// correction.
///
/// Nothing is kept when the stored value was empty (there was nothing to be original), when
/// one is already kept, or when the writer set the field's original itself: that is an import
/// saying what its source now says, and its value is the original rather than an edit of one.
fn keep_originals(
    columns: &[steel_formats::ColumnSpec],
    before: Option<&serde_json::Value>,
    body: &mut serde_json::Value,
) {
    let Some(before) = before else { return };
    let key = steel_formats::ORIGINALS_FIELD;
    let blank = |v: Option<&serde_json::Value>| {
        v.is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()))
    };
    for column in columns.iter().filter(|c| c.keeps_original) {
        let field = column.field.as_str();
        let was = before.get(field);
        if blank(was) || body.get(field) == was {
            continue;
        }
        let kept_before = before.get(key).and_then(|o| o.get(field));
        let kept_now = body.get(key).and_then(|o| o.get(field));
        if kept_before.is_some() || kept_now != kept_before {
            continue;
        }
        let Some(object) = body.as_object_mut() else { return };
        let originals = object
            .entry(key)
            .or_insert_with(|| serde_json::Value::Object(Default::default()));
        if !originals.is_object() {
            *originals = serde_json::Value::Object(Default::default());
        }
        if let (Some(originals), Some(was)) = (originals.as_object_mut(), was) {
            originals.insert(field.to_owned(), was.clone());
        }
    }
}

/// Fills each [`numbered_within`](steel_formats::ColumnSpec::numbered_within) column a
/// document arrives without — the number it already had, or one past the highest in its
/// group — and refuses one that is not a whole number from 1 or that another document in
/// the group already carries. Here rather than in the browser so an import, a job and the
/// row dialog all number alike.
async fn number_what_is_unnumbered(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    collection: &str,
    columns: &[steel_formats::ColumnSpec],
    body: &mut serde_json::Value,
) -> ApiResult<()> {
    let numbered: Vec<_> = columns
        .iter()
        .filter_map(|c| c.numbered_within.as_deref().map(|group| (c.field.as_str(), group)))
        .collect();
    if numbered.is_empty() {
        return Ok(());
    }
    let id = body["id"].clone();
    let siblings = load_collection(services, event, pid, collection).await?;
    for (field, group) in numbered {
        let others = || {
            siblings
                .iter()
                .filter(|d| d["id"] != id && d.get(group) == body.get(group))
                .filter_map(|d| d.get(field).and_then(number_of))
        };
        let number = if unset(body.get(field)) {
            let previous = siblings.iter().find(|d| d["id"] == id).and_then(|d| d.get(field));
            match previous.and_then(number_of) {
                Some(kept) if !others().any(|n| n == kept) => kept,
                _ => others().max().unwrap_or(0) + 1,
            }
        } else {
            let given = body.get(field).and_then(number_of).filter(|n| *n >= 1).ok_or_else(|| {
                ApiError::BadRequest(format!("{field} must be a whole number from 1"))
            })?;
            if others().any(|n| n == given) {
                return Err(ApiError::BadRequest(format!("{field} {given} is already taken")));
            }
            given
        };
        body[field] = serde_json::json!(number);
    }
    Ok(())
}

fn unset(value: Option<&serde_json::Value>) -> bool {
    value.is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()))
}

/// A whole number, from a number or the text of one. `2.5` is not one.
fn number_of(value: &serde_json::Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
}

/// What a recent page asks for. No sort, no group, no filter, no search — see
/// [`grid_query::recent`](crate::grid_query::recent) for why it is a route of its own.
#[derive(Debug, Default, Deserialize)]
pub struct RecentQuery {
    #[serde(default)]
    pub page: usize,
    #[serde(default)]
    pub size: Option<usize>,
    /// Free text, matched against `searchable` columns — as on a query.
    ///
    /// A recent list has no sort to choose and nothing to group by, but it is still a
    /// working screen: a round's page is the cards coming in, and "which card was 203457"
    /// is the question somebody at the desk actually has.
    #[serde(default)]
    pub q: Option<String>,
    /// What the page *is*, and what the reader ticked — both, as on a query.
    #[serde(default)]
    pub filters: Vec<crate::grid_query::Filter>,
}

/// `POST .../data/{collection}/recent` — one page of what was changed most recently.
///
/// Gated by the collection's `read` capability like the query route. Two scans: the
/// documents, and the *keys* of the change trail — the entries are read with a scalar path
/// so what crosses the wire from Redis is a timestamp per write rather than a copy of every
/// document that has ever been written.
async fn recent_docs(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, pid, collection)): Path<(String, String, String)>,
    Json(query): Json<RecentQuery>,
) -> ApiResult<Json<crate::grid_query::GridPage>> {
    let (event, role, format) = plugin_context(&services, &eid, &pid, &claims).await?;
    require(format, &collection, Some(role), Op::Read)?;

    let spec = format.collection(&collection)
        .ok_or(ApiError::NotFound)?;

    let ns = data_namespace(&event.slug, &pid, &collection);
    let core = services.events.core();
    let mut docs = read_collection(&services, &event, &pid, &collection).await?.as_ref().clone();
    fill_counts(&services, &event, &pid, &spec.columns, &mut docs).await?;
    fill_lookups(&services, &event, &pid, &spec.columns, &mut docs).await?;
    crate::format_host::annotate_rows(&services, &event, format, &collection, &mut docs).await;
    let mut newest = crate::grid_query::newest_by_document(
        // Keys only: the time is in the key.
        core.keys_by_prefix(&ns, "_change:").await?,
    );
    // A change to a document that belongs to one of these is a change to it — see
    // `CollectionSpec::touched_by`. Its time goes to the document its field names, if that is
    // later. A related document since deleted names nobody any more and is left out.
    for (related, field) in &spec.touched_by {
        let related_ns = data_namespace(&event.slug, &pid, related);
        let times = crate::grid_query::newest_by_document(core.keys_by_prefix(&related_ns, "_change:").await?);
        if times.is_empty() {
            continue;
        }
        for doc in read_collection(&services, &event, &pid, related).await?.iter() {
            let (Some(id), Some(owner)) = (
                doc.get("id").and_then(serde_json::Value::as_str),
                doc.get(field).and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            if let Some(at) = times.get(id) {
                let held = newest.entry(owner.to_owned()).or_default();
                if at > held {
                    *held = at.clone();
                }
            }
        }
    }

    let docs = crate::grid_query::narrow(docs, &spec.columns, query.q.as_deref(), &query.filters)?;
    Ok(Json(crate::grid_query::recent(
        docs,
        &spec.columns,
        &newest,
        query.page,
        query.size.unwrap_or(crate::grid_query::DEFAULT_SIZE),
    )))
}

/// What a column's own values are asked for by.
#[derive(Debug, Deserialize)]
pub struct ValuesQuery {
    pub field: String,
}

#[derive(Debug, serde::Serialize)]
pub struct ValuesResponse {
    pub values: Vec<crate::grid_query::ValueCount>,
}

/// `POST .../data/{collection}/values` — every distinct value of one column, with counts.
///
/// Two callers, one answer: the tick-box filter on a column heading, and the editor of a
/// `suggest` column offering what has been typed before. The column has to have declared
/// itself filterable or suggesting — otherwise this is a way to read a column's contents
/// in bulk that the manifest never opened.
async fn column_values(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, pid, collection)): Path<(String, String, String)>,
    Json(query): Json<ValuesQuery>,
) -> ApiResult<Json<ValuesResponse>> {
    let (event, role, format) = plugin_context(&services, &eid, &pid, &claims).await?;
    require(format, &collection, Some(role), Op::Read)?;

    let spec = format.collection(&collection)
        .ok_or(ApiError::NotFound)?;
    let column = spec
        .columns
        .iter()
        .find(|c| c.field == query.field)
        .ok_or(ApiError::NotFound)?;
    if !column.filterable && !column.suggest {
        return Err(ApiError::BadRequest(format!(
            "{} does not offer its values",
            column.label
        )));
    }

    let mut docs = read_collection(&services, &event, &pid, &collection).await?.as_ref().clone();
    // A computed column is a column, and its filter box is the same tick list as any
    // other's. Without these the heading of a looked-up fee offered no values at all, while
    // the column beside it was full of them — which reads as the filter being broken rather
    // than as the field being absent from what was read.
    fill_counts(&services, &event, &pid, &spec.columns, &mut docs).await?;
    fill_lookups(&services, &event, &pid, &spec.columns, &mut docs).await?;
    crate::format_host::annotate_rows(&services, &event, format, &collection, &mut docs).await;

    Ok(Json(ValuesResponse {
        values: crate::grid_query::distinct_values(
            &docs,
            &query.field,
            crate::grid_query::MAX_VALUES,
        ),
    }))
}

/// What a `PATCH` carries: one field of one document.
#[derive(Debug, Deserialize)]
pub struct PatchField {
    pub field: String,
    pub value: serde_json::Value,
}

/// `PATCH .../data/{collection}/{doc}` — change one field.
///
/// The point is the check a whole-document `PUT` cannot make: **the column's own `edit`
/// capability**. A timekeeper may set a card number and not a class, which is enforceable per
/// column and not per document.
///
/// The write still goes through `write_doc`, so `validate` sees a whole document, replication
/// records it, and `blame` and `diff` work — both compare top-level fields between `prev_value`
/// and `new_value`, which a merged write produces exactly as a replaced one does.
async fn patch_doc(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, pid, collection, doc_id)): Path<(String, String, String, String)>,
    axum::extract::Query(confirm): axum::extract::Query<Confirm>,
    Json(patch): Json<PatchField>,
) -> ApiResult<Json<serde_json::Value>> {
    let (event, role, format) = plugin_context(&services, &eid, &pid, &claims).await?;
    // The collection's write policy first, then the column's — a caller has to pass both,
    // and the column can only ever narrow what the collection already allowed.
    require(format, &collection, Some(role), Op::Write)?;
    crate::master_http::require_writable(&services, &event).await?;
    crate::master_http::require_queued_write(&services, &event).await?;

    let spec = format.collection(&collection)
        .ok_or(ApiError::NotFound)?;
    let column = spec
        .columns
        .iter()
        .find(|c| c.field == patch.field)
        // A field no column declares cannot be written this way at all. Otherwise the
        // route would be a way to set anything at all under the collection's own
        // capability, which is the thing per-column permission exists to prevent.
        .ok_or_else(|| {
            ApiError::BadRequest(format!("there is no column called {:?}", patch.field))
        })?;
    let Some(needed) = column.edit else {
        return Err(ApiError::BadRequest(format!("{} cannot be edited", column.label)));
    };
    if !needed.satisfied_by(role) {
        return Err(ApiError::Forbidden);
    }

    let ns = data_namespace(&event.slug, &pid, &collection);
    let mut doc: serde_json::Value = services
        .events
        .core()
        .get(&ns, &doc_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let object = doc.as_object_mut().ok_or(ApiError::NotFound)?;
    object.insert(patch.field.clone(), patch.value);

    let actor = Actor::from_claims(&claims).during(operation);
    let written = write_doc_confirmed(
        &services, &event, &pid, &collection, Some(doc_id), doc, None, &actor, confirm.confirmed,
    )
    .await?;
    Ok(Json(written.doc))
}

/// Stores a document, assigning an id and offering the plugin a chance to reject or
/// normalise it.
///
/// The format's `validate` is the *only* schema check — the host has no opinion about what a
/// competitor looks like, the schema being the format's.
///
/// A **non-empty string** refuses, and the message goes back to whoever wrote it; nothing accepts
/// as it stands; a **map** is the document to store instead, the format normalising what it was
/// given. That third case exists because a derived field has to be derived on *every* road into
/// the store — the row dialog, a single-cell `PATCH`, an import, a job — and composing a
/// competitor's `name` in the browser would mean composing it in four places. The id is assigned
/// after this, so a format cannot use it to write somewhere it was not asked to.
pub(crate) async fn write_doc(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    collection: &str,
    id: Option<String>,
    body: serde_json::Value,
    intent_id: Option<&str>,
    actor: &Actor,
) -> ApiResult<crate::replication::Written> {
    write_doc_confirmed(services, event, pid, collection, id, body, intent_id, actor, false).await
}

/// [`write_doc`], for somebody who was warned and went ahead (`?confirmed=true`): the
/// format's [`check_change`](steel_formats::Format::check_change) is told so.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn write_doc_confirmed(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    collection: &str,
    id: Option<String>,
    mut body: serde_json::Value,
    intent_id: Option<&str>,
    actor: &Actor,
    confirmed: bool,
) -> ApiResult<crate::replication::Written> {
    if !body.is_object() {
        return Err(ApiError::BadRequest("document must be a JSON object".into()));
    }

    // What the server works out for itself never comes back in. A grid hands the whole row
    // to the editor and the editor saves the whole row, so a count or a looked-up fee would
    // arrive here as an ordinary field and be stored — freezing it at whatever it read when
    // the row was opened, on a document whose whole point is that it does not hold it.
    // Before `validate`, so a format never sees a field it does not own.
    if let Some(format) = native(pid)
        && let Some(spec) = format.collection(collection)
        && let Some(object) = body.as_object_mut()
    {
        for field in computed_fields(&spec.columns) {
            object.remove(field);
        }
    }

    // The format's own schema check, and the only one there is: the host deliberately has no
    // opinion about what a competitor looks like. It may also rewrite the document — a
    // competitor's `name` composed from the two halves somebody typed — which is why every
    // road into the store comes through here rather than each of them remembering.
    if let Some(format) = native(pid) {
        format.validate(collection, &mut body).map_err(ApiError::Invalid)?;
    }

    let doc_id = id.unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    body["id"] = serde_json::Value::String(doc_id.clone());

    let ns = data_namespace(&event.slug, pid, collection);

    if let Some(format) = native(pid)
        && let Some(spec) = format.collection(collection)
    {
        number_what_is_unnumbered(services, event, pid, collection, &spec.columns, &mut body)
            .await?;
    }

    let before = services.events.core().get::<serde_json::Value>(&ns, &doc_id).await?;

    if let Some(format) = native(pid)
        && let Some(spec) = format.collection(collection)
    {
        keep_originals(&spec.columns, before.as_ref(), &mut body);
    }

    // Checks against the rest of the event, where the format asked for them — on a create
    // too, with nothing stored to compare against: a second class called F21 is refused
    // whether it is typed into a new row or renamed into an old one.
    if let Some(format) = native(pid) {
        let needs = format.change_needs(collection, before.as_ref(), &body);
        if !needs.is_empty() {
            let mut data = steel_formats::Collections::new();
            for name in needs {
                data.insert(*name, load_collection(services, event, pid, name).await?);
            }
            format
                .check_change(collection, before.as_ref(), &body, &data, confirmed)
                .map_err(ApiError::BadRequest)?;
        }
    }

    // **A write that changes nothing is not a change.**
    //
    // A grid cell opened and closed, a form saved untouched, a bulk edit setting fifty rows to
    // what forty-nine already said: each would otherwise leave a history entry, a line in
    // "recently changed", a row in the diff and something for a follower to copy, all describing
    // an edit nobody made. The cost is not storage but a trail where "who put this start time
    // here" is buried under saves that put nothing anywhere.
    //
    // Compared after `validate`, which decides what the document *is* (a format composing `name`
    // from two halves would see a difference in the input that does not exist in the result),
    // and after the id is set, so a create is never mistaken for a no-op. One read against the
    // local store saves one write, one log entry, one replicated op and one activity touch.
    if let Ok(Some(existing)) = services.events.core().get::<serde_json::Value>(&ns, &doc_id).await
        && existing == body
    {
        tracing::debug!(
            event = %event.slug,
            collection,
            doc = %doc_id,
            "a save that changed nothing; nothing recorded"
        );
        return Ok(crate::replication::Written { doc: body, position: None });
    }

    services
        .events
        .core()
        .set(
            &ns,
            &doc_id,
            &body,
            actor.context_with(
                "plugin_write",
                serde_json::json!({ "plugin": pid, "collection": collection }),
            ),
        )
        .await?;

    // Logged here rather than by each caller, so a write that no follower hears about is
    // not something a new route can forget to prevent.
    let position = crate::replication::record(
        services,
        event,
        crate::replication::ReplicatedOp::DocWrite {
            plugin_id: pid.to_owned(),
            collection: collection.to_owned(),
            doc_id,
            doc: body.clone(),
        },
        intent_id,
        actor,
    )
    .await?;

    // What this write makes wrong elsewhere — a class put on one course, still on another —
    // written straight after it, in the same operation, so one undo takes back both. Each goes
    // through this funnel, so it is validated, replicated and may knock on in turn.
    if let Some(format) = native(pid) {
        let needs = format.knock_on_needs(collection);
        if !needs.is_empty() {
            let mut data = steel_formats::Collections::new();
            for name in needs {
                data.insert(*name, load_collection(services, event, pid, name).await?);
            }
            for (other, doc) in format.knock_on(collection, &body, &data) {
                let other_id = doc.get("id").and_then(|v| v.as_str()).map(str::to_owned);
                Box::pin(write_doc_confirmed(
                    services, event, pid, other, other_id, doc, None, actor, confirmed,
                ))
                .await?;
            }
        }
    }

    // The event was worked on, which is what an "ordered by recent" list needs and what
    // nothing was recording — the event document changes when it is renamed, not when
    // somebody enters a competitor. Logged and swallowed on failure: a race must not stop
    // because a list could not be re-sorted.
    #[cfg(feature = "auth")]
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    if let Err(e) = crate::activity::touch(services.events.core_handle_ref(), &event.id).await {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    crate::event_days::touched(services, event, pid, collection).await;

    Ok(crate::replication::Written { doc: body, position })
}

async fn delete_doc(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, pid, collection, doc_id)): Path<(String, String, String, String)>,
) -> ApiResult<StatusCode> {
    let (event, role, format) = plugin_context(&services, &eid, &pid, &claims).await?;
    require(format, &collection, Some(role), Op::Delete)?;
    crate::master_http::require_writable(&services, &event).await?;
    crate::master_http::require_queued_write(&services, &event).await?;

    delete_doc_inner(
        &services,
        &event,
        &pid,
        &collection,
        &doc_id,
        None,
        &Actor::from_claims(&claims).during(operation),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes one plugin document. Shared with the queue, so a deletion replayed by the
/// master lands in the audit trail exactly as a direct one does.
pub(crate) async fn delete_doc_inner(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    collection: &str,
    doc_id: &str,
    intent_id: Option<&str>,
    actor: &Actor,
) -> ApiResult<Option<crate::replication::LogPosition>> {
    let ns = data_namespace(&event.slug, pid, collection);

    // What the format says about removing it — refused while the event still leans on it,
    // and what else goes with it, worked out against the event as it was before.
    let mut knock_on = Vec::new();
    if let Some(format) = native(pid) {
        let needs = format.delete_needs(collection);
        if !needs.is_empty()
            && let Some(before) =
                services.events.core().get::<serde_json::Value>(&ns, doc_id).await?
        {
            let mut data = steel_formats::Collections::new();
            for name in needs {
                data.insert(*name, load_collection(services, event, pid, name).await?);
            }
            format.check_delete(collection, &before, &data).map_err(ApiError::BadRequest)?;
            knock_on = format.delete_knock_on(collection, &before, &data);
        }
    }

    services
        .events
        .core()
        .delete(
            &ns,
            doc_id,
            actor.context_with(
                "plugin_delete",
                serde_json::json!({ "plugin": pid, "collection": collection }),
            ),
        )
        .await?;

    let deleted = crate::replication::record(
        services,
        event,
        crate::replication::ReplicatedOp::DocDelete {
            plugin_id: pid.to_owned(),
            collection: collection.to_owned(),
            doc_id: doc_id.to_owned(),
        },
        intent_id,
        actor,
    )
    .await?;

    // In the same operation and through the same funnels, so one undo brings all of it back.
    for knock in knock_on {
        match knock {
            steel_formats::KnockOn::Write(other, doc) => {
                let other_id = doc.get("id").and_then(|v| v.as_str()).map(str::to_owned);
                Box::pin(write_doc(services, event, pid, other, other_id, doc, None, actor))
                    .await?;
            }
            steel_formats::KnockOn::Delete(other, other_id) => {
                Box::pin(delete_doc_inner(services, event, pid, other, &other_id, None, actor))
                    .await?;
            }
        }
    }

    #[cfg(feature = "auth")]
    crate::stats::wrote(&event.id);
    crate::history_authors::note(services.events.core_handle_ref(), &event.id, actor).await;
    if let Err(e) = crate::activity::touch(services.events.core_handle_ref(), &event.id).await {
        tracing::debug!(event = %event.id, "could not record activity: {e}");
    }
    crate::event_days::touched(services, event, pid, collection).await;
    Ok(deleted)
}

// ---- calling plugin logic ---------------------------------------------------

/// `POST .../call/{function}` — runs a declared function and returns its JSON result.
///
/// The host assembles the argument: the caller's body plus every collection the format declared,
/// already loaded. That is what keeps format functions pure — they receive data rather than
/// fetching it, and cannot reach anything they did not declare.
///
/// **Without signing in**, a function declared `capability: public` runs for anybody on a public
/// event, and **the argument is unchanged** — whole documents, every card read — because a
/// results function cannot rank people it may not see, and a filtered input would give a wrong
/// answer rather than a smaller one. None of that reaches the caller: the only thing leaving this
/// handler is the returned value, which for an anonymous caller goes through the function's own
/// field whitelist on the way out.
async fn call_function(
    State(services): State<Arc<Services>>,
    crate::auth::MaybeAuthUser(claims): crate::auth::MaybeAuthUser,
    Path((eid, pid, function)): Path<(String, String, String)>,
    body: Option<Json<serde_json::Value>>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let mut input = body.map(|Json(v)| v).unwrap_or(serde_json::Value::Null);
    // The tag of the answer the caller holds, which is not part of the question.
    let known = input
        .as_object_mut()
        .and_then(|o| o.remove("known"))
        .and_then(|k| k.as_str().map(str::to_owned));

    // **Said once for everybody asking in the same moment** (`public_answers`): what the public
    // may read, kept as it is sent. Somebody with no account and no password is answered from
    // it before the race is even looked up.
    let kept_key = native(&pid)
        .and_then(|f| f.function(&function))
        .filter(|f| matches!(f.capability, steel_formats::Capability::Public) && !f.volatile && !f.card_memory)
        .map(|_| crate::public_answers::key(&eid, &pid, &function, &input));
    let nobody = claims.is_none() && crate::event_password::presented().is_none();
    if let Some(answer) = kept_key.as_deref().filter(|_| nobody).and_then(|key| crate::public_answers::find(key, true)) {
        return Ok(crate::public_answers::respond(&answer, known.as_deref()));
    }

    let (event, access, format) =
        plugin_context_public(&services, &eid, &pid, claims.as_ref()).await?;

    let spec = format.function(&function).ok_or(ApiError::NotFound)?;
    if !spec.capability.satisfied_by_caller(access.role()) {
        // 404 to the public, for the reason `require` gives: the names of an event's
        // functions are not something an anonymous caller gets to enumerate.
        return Err(if access.is_signed_in() { ApiError::Forbidden } else { ApiError::NotFound });
    }

    // Let in, and with no role: the same answer anybody else with none was given.
    if !access.is_signed_in()
        && let Some(answer) = kept_key.as_deref().and_then(|key| crate::public_answers::find(key, false))
    {
        return Ok(crate::public_answers::respond(&answer, known.as_deref()));
    }

    // **For the public, a board by class is cut from a whole one that stands a moment**
    // (`public_answers::whole`): the classes asked for after a card read are then one
    // working-out between them, and a busy finish is one every second or two, not one a card.
    let result = match kept_key.as_deref().filter(|_| !access.is_signed_in() && spec.by_class) {
        Some(_) => {
            // Under the question with the class taken out: the one board every class is cut from.
            let whole_input = steel_formats::board::whole_input(&input);
            let whole_key = format!("{}|whole", crate::public_answers::key(&eid, &pid, &function, &whole_input));
            let whole = crate::public_answers::whole(&whole_key, invoke(&services, &event, &pid, &function, whole_input)).await?;
            steel_formats::board::narrow(&input, &whole)
        }
        None => invoke(&services, &event, &pid, &function, input).await?,
    };

    let result = if spec.card_memory { with_card_memory(result) } else { result };
    if access.is_signed_in() {
        return Ok(Json(result).into_response());
    }
    let public = crate::public_view::public_json(&result, &spec.public_fields);
    match kept_key {
        Some(key) => Ok(crate::public_answers::respond(&crate::public_answers::keep(key, nobody, &public), known.as_deref())),
        None => Ok(Json(public).into_response()),
    }
}

/// An invented read's answer with the card behind it: `memory`, the bytes a station would
/// read off a card holding that run (`steel_si::card::encode_card`) — `{family, number, si5}`
/// or `{family, number, blocks: [{block, data}]}`, hex, as the page's own station sends them
/// to be read. Left out for a card no station reads (a tCard, a number in no range).
fn with_card_memory(mut answer: serde_json::Value) -> serde_json::Value {
    use steel_si::card::{CardFamily, Punch, PunchKind, SiCard, encode_card};
    let Some(readout) = answer.get("readout") else { return answer };
    let Some(number) = readout.get("card_number").and_then(|n| n.as_str().map(str::to_owned).or_else(|| n.as_u64().map(|n| n.to_string()))).and_then(|n| n.parse::<u32>().ok()) else {
        return answer;
    };
    let mut card = SiCard::empty(number, CardFamily::from_number(number));
    for punch in readout.get("punches").and_then(|p| p.as_array()).into_iter().flatten() {
        let (Some(control), Some(at)) = (punch.get("control").and_then(|c| c.as_str()), punch.get("timestamp").and_then(|t| t.as_u64())) else {
            continue;
        };
        let at = Some((at % 86_400) as u32);
        let mark = |kind| Some(Punch::new(kind, 0, at, Some(0)));
        match control {
            "START" => card.start = mark(PunchKind::Start),
            "FINISH" => card.finish = mark(PunchKind::Finish),
            "CHECK" => card.check = mark(PunchKind::Check),
            "CLEAR" => card.clear = mark(PunchKind::Clear),
            code => {
                if let Ok(code) = code.parse() {
                    card.punches.push(Punch::new(PunchKind::Control, code, at, Some(0)));
                }
            }
        }
    }
    let Ok(memory) = encode_card(&card) else { return answer };
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let family = match card.family {
        CardFamily::Si5 => "si5",
        CardFamily::Si6 => "si6",
        _ => "si8",
    };
    let mut out = serde_json::json!({ "family": family, "number": number });
    match &memory.si5 {
        Some(image) => out["si5"] = hex(image).into(),
        None => {
            out["blocks"] = memory
                .blocks
                .iter()
                .map(|(block, data)| serde_json::json!({ "block": block, "data": hex(data) }))
                .collect();
        }
    }
    if let Some(object) = answer.as_object_mut() {
        object.insert("memory".into(), out);
    }
    answer
}

/// Runs one of a format's functions with the argument the host assembles.
///
/// Extracted so a **job** runs the identical call the HTTP route does: same collections, same
/// readouts, same config. Two assemblies of this argument would be two definitions of what a
/// format can see, and they would drift the first time one grew a field.
///
/// The caller checks the capability. This is deliberately below that line — it is the
/// mechanics of calling, not the decision about who may.
pub(crate) async fn invoke(
    services: &Services,
    event: &crate::event::Event,
    pid: &str,
    function: &str,
    input: serde_json::Value,
) -> ApiResult<serde_json::Value> {
    let format = native(pid).ok_or(ApiError::NotFound)?;
    crate::format_host::invoke(services, format, event, function, input).await
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::{attach_events, attach_readouts, http, Services, SuperAdmins};
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";
    const ROOT: &str = "root-uid";

    /// An id from an entry list corrected by hand keeps what the list said; a second
    /// correction does not replace it; an import, which writes the original itself, keeps
    /// nothing; and a field that was empty has no original to keep.
    #[test]
    fn a_corrected_id_keeps_what_its_source_said() {
        let columns = vec![
            steel_formats::ColumnSpec::new("person_id", "Entry id").keeps_original(),
            steel_formats::ColumnSpec::new("club", "Club"),
        ];
        let stored = json!({ "person_id": "100", "club": "A" });

        let mut edit = json!({ "person_id": "200", "club": "B" });
        keep_originals(&columns, Some(&stored), &mut edit);
        assert_eq!(edit["originals"], json!({ "person_id": "100" }), "only the declared column");

        let mut again = json!({ "person_id": "300", "originals": { "person_id": "100" } });
        keep_originals(&columns, Some(&edit), &mut again);
        assert_eq!(again["originals"], json!({ "person_id": "100" }));

        let mut import = json!({ "person_id": "150", "originals": { "person_id": "150" } });
        keep_originals(&columns, Some(&stored), &mut import);
        assert_eq!(import["originals"], json!({ "person_id": "150" }));

        let mut filled = json!({ "person_id": "100" });
        keep_originals(&columns, Some(&json!({ "person_id": "" })), &mut filled);
        assert!(filled.get("originals").is_none());

        let mut created = json!({ "person_id": "100" });
        keep_originals(&columns, None, &mut created);
        assert!(created.get("originals").is_none());
    }

    fn app(services: Arc<Services>) -> Router {
        let r = attach_events(http::router(), services.clone());
        let r = attach_plugins(r, services.clone());
        let r = attach_readouts(r, services.clone());
        // The history, so a test can ask what a save actually recorded.
        let r = crate::audit::attach_audit(r, services.clone());
        // Archiving, with its gate outermost as at the serving edge.
        let r = crate::archive::attach(r, services.clone());
        let r = http::attach_auth(
            r,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        );
        crate::archive::guard(r, services)
    }

    fn token(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10, "exp": now + 3600,
        }))
    }

    /// The documents a start-list draw would create.
    ///
    /// It answers with an operation plan now — the deletes for that stage and then the
    /// creates — so a redraw is one interruptible job rather than eight hundred requests
    /// from a browser tab. The tests care about the rows it would write.
    fn drawn_rows(plan: &serde_json::Value) -> Vec<serde_json::Value> {
        plan["operations"]
            .as_array()
            .expect("an operation plan")
            .iter()
            .filter(|op| op["op"] == "create")
            .map(|op| op["doc"].clone())
            .collect()
    }

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = SuperAdmins::new([ROOT.to_owned()], []);
        (Arc::new(Services::with_super_admins(core, admins)), dir)
    }

    async fn req(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<Vec<u8>>,
        content_type: &str,
    ) -> (StatusCode, serde_json::Value) {
        let (status, bytes) = raw_req(services, method, uri, uid, body, content_type).await;
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    /// The body as sent, for the API errors that are plain text rather than JSON.
    async fn raw_req(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<Vec<u8>>,
        content_type: &str,
    ) -> (StatusCode, Vec<u8>) {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(uid) = uid {
            b = b.header("authorization", format!("Bearer {}", token(uid)));
        }
        let request = match body {
            Some(bytes) => b.header("content-type", content_type).body(Body::from(bytes)).unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(request).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, bytes.to_vec())
    }

    /// POSTs a create-event body and returns the status with the message as text.
    async fn create_event_text(
        services: &Arc<Services>,
        uid: &str,
        body: serde_json::Value,
    ) -> (StatusCode, String) {
        let (status, bytes) = raw_req(
            services,
            "POST",
            EVENTS_PATH,
            Some(uid),
            Some(body.to_string().into_bytes()),
            "application/json",
        )
        .await;
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn json_req(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        req(
            services,
            method,
            uri,
            uid,
            body.map(|v| v.to_string().into_bytes()),
            "application/json",
        )
        .await
    }


    /// A create-event body naming the bundle's single-race schema.
    ///
    /// Once a schema-bearing plugin is installed, creating an event without choosing a
    /// schema is refused — which is what every test here would otherwise trip over.
    fn create_body(name: &str) -> serde_json::Value {
        json!({
            "name": name,
            "schema": {
                "plugin_id": "multiday",
                "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
            },
        })
    }

    /// An event owned by `alice`, running the multiday format.
    async fn ready_event(services: &Arc<Services>) -> String {
        let (_, event) = json_req(
            services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(create_body("Spring Cup")),
        )
        .await;
        let eid = event["id"].as_str().unwrap().to_owned();
        eid
    }

    /// A public event running the publishing format, one document in each of its
    /// collections.
    async fn published_event(services: &Arc<Services>) -> String {
        let (_, event) = json_req(
            services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Spring Cup",
                "schema": { "plugin_id": "publisher", "schema_id": "published", "config": {} },
            })),
        )
        .await;
        let eid = event["id"].as_str().unwrap().to_owned();
        for (collection, doc) in [
            ("standings", json!({ "id": "s1", "name": "Anna", "club": "DSE", "place": 1, "si_card": "8012345" })),
            ("entrants", json!({ "id": "e1", "name": "Anna", "si_card": "8012345", "phone": "+36 30 000 0000" })),
        ] {
            let (status, _) = json_req(
                services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/{collection}"),
                Some("alice"),
                Some(doc),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "seeding {collection}");
        }
        assert_eq!(
            json_req(services, "PUT", &format!("{EVENTS_PATH}/{eid}/visibility"), Some("alice"), Some(json!({ "visibility": "public" }))).await.0,
            StatusCode::OK
        );
        eid
    }

    #[tokio::test]
    async fn a_published_collection_reaches_somebody_with_no_account() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;

        let (status, rows) = json_req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/standings"),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // The published columns, the id the store assigned, and nothing else — the card
        // number was on the document and is not in the answer.
        let row = rows[0].as_object().unwrap();
        assert_eq!(row["name"], "Anna");
        assert_eq!(row["club"], "DSE");
        assert_eq!(row["place"], 1);
        assert!(row.contains_key("id"));
        assert_eq!(row.len(), 4, "unpublished keys came back: {row:?}");
    }

    #[tokio::test]
    async fn a_collection_that_published_nothing_is_not_there_at_all() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;

        // Not 403: to somebody with no account, a collection they may not read must be
        // indistinguishable from one that does not exist, or the error itself is a way to
        // enumerate what an event holds.
        let (status, _) = json_req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/entrants"),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // The member who owns it still reads it whole, card number and phone included.
        let (status, rows) = json_req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/entrants"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(rows[0]["phone"], "+36 30 000 0000");
    }

    #[tokio::test]
    async fn a_private_event_does_not_admit_that_it_exists() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;

        for path in [
            format!("{EVENTS_PATH}/{eid}/plugins"),
            format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            format!("{EVENTS_PATH}/{eid}/public"),
        ] {
            let (status, _) = json_req(&services, "GET", &path, None, None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[tokio::test]
    async fn publishing_an_event_does_not_publish_the_format_it_runs() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;

        // The multiday bundle declares nothing public, and being enabled on a public
        // event does not change that: opting in is per collection, in the manifest.
        for collection in ["competitors", "results", "start_list"] {
            let (status, _) = json_req(
                &services,
                "GET",
                &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/{collection}"),
                None,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{collection}");
        }
    }

    #[tokio::test]
    async fn a_public_function_is_filtered_on_the_way_out() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;
        let path = format!("{EVENTS_PATH}/{eid}/plugins/publisher/call/public_view");

        let (status, mut result) = json_req(&services, "POST", &path, None, Some(json!({}))).await;
        assert_eq!(status, StatusCode::OK);
        // With the answer's fingerprint, which the public is sent to hand back (`public_answers`).
        let tag = result.as_object_mut().and_then(|o| o.remove("tag")).and_then(|t| t.as_str().map(str::to_owned));
        assert!(tag.is_some(), "{result}");
        // The same script ran; the card number one level down and the top-level note both
        // failed to be listed, so neither left.
        assert_eq!(result, json!({ "rows": [{ "name": "Anna", "place": 1 }] }));

        // **Somebody who holds that answer is told so in a line**, and a wrong tag is the answer.
        let (_, same) = json_req(&services, "POST", &path, None, Some(json!({ "known": tag }))).await;
        assert_eq!(same, json!({ "unchanged": true, "tag": tag }));
        let (_, other) = json_req(&services, "POST", &path, None, Some(json!({ "known": "0000" }))).await;
        assert_eq!(other["rows"], json!([{ "name": "Anna", "place": 1 }]));

        // A member gets what the function actually returned.
        let (status, result) = json_req(&services, "POST", &path, Some("alice"), Some(json!({}))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["rows"][0]["si_card"], "8012345");
        assert_eq!(result["internal"], "not for the public");
    }

    #[tokio::test]
    async fn a_function_that_did_not_ask_to_be_public_cannot_be_called() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;

        let (status, _) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/publisher/call/private_view"),
            None,
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_save_that_changes_nothing_is_not_a_change() {
        // A grid cell opened and closed again, a form saved with nothing touched. The
        // document is returned as if written — the client asked to save and the save is
        // honoured — but the trail must not gain a line describing an edit nobody made.
        let (services, _dir) = services();
        let eid = published_event(&services).await;
        let path = format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/entrants");

        let (status, made) = json_req(
            &services,
            "POST",
            &path,
            Some("alice"),
            Some(json!({ "name": "Bea", "si_card": "8099999" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "got {made}");
        let doc_id = made["id"].as_str().unwrap().to_owned();

        let history = |services: Arc<Services>, eid: String| async move {
            let (_, page) = json_req(
                &services,
                "GET",
                &format!("{EVENTS_PATH}/{eid}/changes?limit=100"),
                Some("alice"),
                None,
            )
            .await;
            page["total"].as_u64().unwrap_or(0) as usize
        };
        let after_creating = history(services.clone(), eid.clone()).await;
        assert!(after_creating > 0, "creating it is a change");

        // Saved again, unchanged. Sent whole, exactly as a grid sends a row back.
        let (status, again) = json_req(
            &services,
            "PUT",
            &format!("{path}/{doc_id}"),
            Some("alice"),
            Some(made.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again, made, "it answers with the document, as a save does");
        assert_eq!(
            history(services.clone(), eid.clone()).await,
            after_creating,
            "nothing changed, so nothing was recorded"
        );

        // And a save that *does* change something still is one.
        let (status, _) = json_req(
            &services,
            "PUT",
            &format!("{path}/{doc_id}"),
            Some("alice"),
            Some(json!({ "id": doc_id, "name": "Bea Kovács", "si_card": "8099999" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            history(services.clone(), eid.clone()).await > after_creating,
            "a real edit is still recorded"
        );
    }

    /// A course file brought in on the courses screen of a multiday event: one stage's courses,
    /// each naming the classes that run it, the start left off, the classes made where the event
    /// lacks them — and importing it again updates those courses rather than adding more.
    #[tokio::test]
    async fn a_course_file_becomes_one_stages_courses() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/features/category_import");
        let post = |collection: &str, doc: serde_json::Value| {
            let (services, path) = (services.clone(), format!("{data}/{collection}"));
            async move {
                let (status, made) = json_req(&services, "POST", &path, Some("alice"), Some(doc)).await;
                assert_eq!(status, StatusCode::CREATED, "got {made}");
                made["id"].as_str().unwrap().to_owned()
            }
        };
        let list = |collection: &str| {
            let (services, path) = (services.clone(), format!("{data}/{collection}"));
            async move {
                let (_, docs) = json_req(&services, "GET", &path, Some("alice"), None).await;
                docs.as_array().cloned().unwrap_or_default()
            }
        };
        let day1 = post("stages", json!({ "name": "Day 1" })).await;
        let day2 = post("stages", json!({ "name": "Day 2" })).await;
        let f21 = post("categories", json!({ "name": "F21B" })).await;

        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<CourseData xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0" creator="OCAD 2020.8.6.4935">
  <Event><Name>Salgo_kupa_2026</Name></Event>
  <RaceCourseData>
    <Course><Name>1</Name><Length>3890</Length><Climb>0</Climb>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>45</Control></CourseControl>
      <CourseControl type="Control"><Control>100</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course><Name>5</Name><Length>8570</Length>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>31</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <ClassCourseAssignment><ClassName>F10D</ClassName><CourseName>1</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>N10D</ClassName><CourseName>1</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>F21B</ClassName><CourseName>5</CourseName></ClassCourseAssignment>
  </RaceCourseData>
</CourseData>"#;
        let (status, plan) =
            json_req(&services, "POST", &format!("{base}/plan"), Some("alice"), Some(json!({ "xml": xml }))).await;
        assert_eq!(status, StatusCode::OK, "got {plan}");
        assert_eq!(plan["start_leads_the_controls"], json!(false));

        // Without a stage there is nowhere for the courses to go.
        let (status, _) =
            json_req(&services, "POST", &format!("{base}/apply"), Some("alice"), Some(plan.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let mut chosen = plan.clone();
        chosen["stage_id"] = json!(day1);
        let (status, done) =
            json_req(&services, "POST", &format!("{base}/apply"), Some("alice"), Some(chosen.clone())).await;
        assert_eq!(status, StatusCode::OK, "got {done}");
        assert_eq!(done["created"], json!(2), "F10D and N10D are new, F21B is kept: {done}");
        assert_eq!(done["courses_created"], json!(2));

        let categories = list("categories").await;
        assert_eq!(categories.len(), 3);
        let id_of = |name: &str| {
            categories.iter().find(|c| c["name"] == name).unwrap()["id"].as_str().unwrap().to_owned()
        };
        let courses = list("courses").await;
        assert_eq!(courses.len(), 2);
        let one = courses.iter().find(|c| c["course_name"] == "1").unwrap();
        assert_eq!(one["stage_id"], json!(day1));
        assert_eq!(one["number"], json!(1));
        assert_eq!(one["controls"], json!(["45", "100"]), "no start among a course's controls");
        assert_eq!(one["category_ids"], json!([id_of("F10D"), id_of("N10D")]));
        assert_eq!(one["length_m"], json!(3890.0));
        let five = courses.iter().find(|c| c["course_name"] == "5").unwrap();
        assert_eq!(five["number"], json!(5));
        assert_eq!(five["controls"], json!(["31"]), "a second start is no control either");
        assert_eq!(five["category_ids"], json!([f21]));

        // Somebody counts the maps; then the planner re-exports with a changed course.
        let id = one["id"].as_str().unwrap();
        let mut counted = one.clone();
        counted["maps_printed"] = json!(12);
        let (status, _) =
            json_req(&services, "PUT", &format!("{data}/courses/{id}"), Some("alice"), Some(counted)).await;
        assert_eq!(status, StatusCode::OK);
        let (_, again) = json_req(
            &services,
            "POST",
            &format!("{base}/plan"),
            Some("alice"),
            Some(json!({ "xml": xml.replace("<Control>45</Control>", "<Control>46</Control>") })),
        )
        .await;
        let mut again = again;
        again["stage_id"] = json!(day1);
        let (_, done) = json_req(&services, "POST", &format!("{base}/apply"), Some("alice"), Some(again)).await;
        assert_eq!(done["created"], json!(0));
        assert_eq!(done["courses_created"], json!(0), "got {done}");
        assert_eq!(done["courses_updated"], json!(2));
        let courses = list("courses").await;
        assert_eq!(courses.len(), 2);
        let one = courses.iter().find(|c| c["id"] == id).unwrap();
        assert_eq!(one["controls"], json!(["46", "100"]));
        assert_eq!(one["maps_printed"], json!(12), "what the file does not speak to is kept");

        // The same file for the second day is that day's courses, beside the first day's —
        // with its F10D put by hand onto a class of another name, which keeps that name.
        let kids = post("categories", json!({ "name": "Gyerek" })).await;
        let (_, plan) =
            json_req(&services, "POST", &format!("{base}/plan"), Some("alice"), Some(json!({ "xml": xml }))).await;
        let names: Vec<&str> = plan["existing"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, vec!["F10D", "F21B", "Gyerek", "N10D"], "the preview is told the event's classes");
        let mut chosen = plan;
        chosen["stage_id"] = json!(day2);
        chosen["categories"][0]["mapped_to"] = json!(kids);
        let (_, done) = json_req(&services, "POST", &format!("{base}/apply"), Some("alice"), Some(chosen)).await;
        assert_eq!(done["courses_created"], json!(2), "got {done}");
        assert_eq!(done["created"], json!(0));
        let courses = list("courses").await;
        assert_eq!(courses.len(), 4);
        let one = courses.iter().find(|c| c["stage_id"] == json!(day2) && c["course_name"] == "1").unwrap();
        assert_eq!(one["category_ids"], json!([kids, id_of("N10D")]));
        let categories = list("categories").await;
        assert_eq!(categories.len(), 4);
        let kids_doc = categories.iter().find(|c| c["id"] == json!(kids)).unwrap();
        assert_eq!(kids_doc["name"], "Gyerek");
        assert_eq!(kids_doc["file_names"], json!(["F10D"]), "the choice is remembered");
    }

    #[tokio::test]
    async fn a_course_is_numbered_within_its_stage() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let path = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/courses");
        let add = |doc: serde_json::Value| {
            let (services, path) = (services.clone(), path.clone());
            async move {
                let (status, made) = json_req(&services, "POST", &path, Some("alice"), Some(doc)).await;
                assert_eq!(status, StatusCode::CREATED, "got {made}");
                made
            }
        };

        let first = add(json!({ "stage_id": "a" })).await;
        let second = add(json!({ "stage_id": "a" })).await;
        let elsewhere = add(json!({ "stage_id": "b" })).await;
        assert_eq!(first["number"], json!(1));
        assert_eq!(second["number"], json!(2));
        assert_eq!(elsewhere["number"], json!(1), "each stage counts from one");

        // A number somebody chose is kept, and the next one follows it.
        assert_eq!(add(json!({ "stage_id": "a", "number": 7 })).await["number"], json!(7));
        assert_eq!(add(json!({ "stage_id": "a" })).await["number"], json!(8));

        // Saved again without its number — a write by hand — it keeps the one it had.
        let id = second["id"].as_str().unwrap();
        let (status, saved) = json_req(
            &services,
            "PUT",
            &format!("{path}/{id}"),
            Some("alice"),
            Some(json!({ "stage_id": "a", "controls": ["31"] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {saved}");
        assert_eq!(saved["number"], json!(2));

        // Unique within the stage, and from 1.
        for refused in [json!(1), json!(0), json!(-3), json!(2.5), json!("x")] {
            let (status, answer) = json_req(
                &services,
                "POST",
                &path,
                Some("alice"),
                Some(json!({ "stage_id": "a", "number": refused })),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{refused} was accepted: {answer}");
        }
        let (status, answer) = json_req(
            &services,
            "PUT",
            &format!("{path}/{id}"),
            Some("alice"),
            Some(json!({ "stage_id": "a", "number": 1 })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "renumbered onto a taken one: {answer}");
        // The same number in another stage is somebody else's.
        assert_eq!(add(json!({ "stage_id": "b", "number": 2 })).await["number"], json!(2));
    }

    #[tokio::test]
    async fn a_drawn_entry_changes_class_only_onto_the_same_course() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");
        let post = |collection: &str, doc: serde_json::Value| {
            let (services, path) = (services.clone(), format!("{base}/{collection}"));
            async move {
                let (status, made) = json_req(&services, "POST", &path, Some("alice"), Some(doc)).await;
                assert_eq!(status, StatusCode::CREATED, "got {made}");
                made["id"].as_str().unwrap().to_owned()
            }
        };
        let stage = post("stages", json!({ "name": "Day 1", "day": 1 })).await;
        let a = post("categories", json!({ "name": "F21" })).await;
        let b = post("categories", json!({ "name": "F21B" })).await;
        let c = post("categories", json!({ "name": "M21" })).await;
        post("courses", json!({ "stage_id": stage, "category_ids": [a, b], "controls": ["31", "100"] })).await;
        post("courses", json!({ "stage_id": stage, "category_ids": [c], "controls": ["32", "100"] })).await;
        let anna = post("competitors", json!({ "name": "Anna", "category_id": a })).await;
        let put = |doc: serde_json::Value| {
            let (services, path) = (services.clone(), format!("{base}/competitors/{anna}"));
            async move { json_req(&services, "PUT", &path, Some("alice"), Some(doc)).await }
        };

        // Not drawn yet: any class will do.
        assert_eq!(put(json!({ "name": "Anna", "category_id": c })).await.0, StatusCode::OK);
        assert_eq!(put(json!({ "name": "Anna", "category_id": a })).await.0, StatusCode::OK);

        post("start_list", json!({ "stage_id": stage, "competitor_id": anna, "category_id": a, "start_minute": 4 })).await;
        let (status, answer) = put(json!({ "name": "Anna", "category_id": c })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "moved onto another course: {answer}");
        // The same course is fine, and so is an edit that leaves the class alone.
        assert_eq!(put(json!({ "name": "Anna", "category_id": b })).await.0, StatusCode::OK);
        assert_eq!(put(json!({ "name": "Anna Kiss", "category_id": b })).await.0, StatusCode::OK);

        // Warned and going ahead: either road takes it.
        let path = format!("{base}/competitors/{anna}?confirmed=true");
        let patch = json!({ "field": "category_id", "value": c });
        let (status, answer) = json_req(&services, "PATCH", &path, Some("alice"), Some(patch)).await;
        assert_eq!(status, StatusCode::OK, "confirmed: {answer}");
        assert_eq!(answer["category_id"], c);
        let doc = json!({ "name": "Anna Kiss", "category_id": a });
        assert_eq!(json_req(&services, "PUT", &path, Some("alice"), Some(doc)).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_class_name_is_used_once_per_event() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let post = |doc: serde_json::Value| {
            let (services, path) = (services.clone(), base.clone());
            async move { json_req(&services, "POST", &path, Some("alice"), Some(doc)).await }
        };
        let (status, f21) = post(json!({ "name": "F21" })).await;
        assert_eq!(status, StatusCode::CREATED);
        let (status, answer) = post(json!({ "name": " f21 " })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "a second F21: {answer}");
        let (status, m21) = post(json!({ "name": "M21" })).await;
        assert_eq!(status, StatusCode::CREATED);

        // Renamed onto another class's name: refused. Saved under its own: fine.
        let path = format!("{base}/{}", m21["id"].as_str().unwrap());
        let put = |doc: serde_json::Value| {
            let (services, path) = (services.clone(), path.clone());
            async move { json_req(&services, "PUT", &path, Some("alice"), Some(doc)).await.0 }
        };
        assert_eq!(put(json!({ "name": "F21" })).await, StatusCode::BAD_REQUEST);
        assert_eq!(put(json!({ "name": "M21", "free_start": true })).await, StatusCode::OK);
        assert_eq!(f21["name"], "F21");
    }

    #[tokio::test]
    async fn a_class_put_on_a_course_leaves_the_stages_other_course() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");
        let post = |collection: &str, doc: serde_json::Value| {
            let (services, path) = (services.clone(), format!("{base}/{collection}"));
            async move {
                let (status, made) = json_req(&services, "POST", &path, Some("alice"), Some(doc)).await;
                assert_eq!(status, StatusCode::CREATED, "got {made}");
                made["id"].as_str().unwrap().to_owned()
            }
        };
        let day1 = post("stages", json!({ "name": "Day 1", "day": 1 })).await;
        let day2 = post("stages", json!({ "name": "Day 2", "day": 2 })).await;
        let a = post("categories", json!({ "name": "F21" })).await;
        let b = post("categories", json!({ "name": "M21" })).await;
        let one = post("courses", json!({ "stage_id": day1, "category_ids": [a, b] })).await;
        let other_day = post("courses", json!({ "stage_id": day2, "category_ids": [a, b] })).await;
        // Created onto a class another course of the stage holds, and edited onto one.
        let two = post("courses", json!({ "stage_id": day1, "category_ids": [b] })).await;
        let get = |id: String| {
            let (services, path) = (services.clone(), format!("{base}/courses"));
            async move {
                let (_, all) = json_req(&services, "GET", &path, Some("alice"), None).await;
                all.as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone()
            }
        };
        assert_eq!(get(one.clone()).await["category_ids"], json!([a]));
        let path = format!("{base}/courses/{two}?confirmed=true");
        let patch = json!({ "field": "category_ids", "value": [a, b] });
        assert_eq!(json_req(&services, "PATCH", &path, Some("alice"), Some(patch)).await.0, StatusCode::OK);
        assert_eq!(get(one).await["category_ids"], json!([]));
        // Another stage's course is another question.
        assert_eq!(get(other_day).await["category_ids"], json!([a, b]));
    }

    #[tokio::test]
    async fn a_class_is_removed_empty_and_undrawn_and_leaves_no_trace() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");
        let post = |collection: &str, doc: serde_json::Value| {
            let (services, path) = (services.clone(), format!("{base}/{collection}"));
            async move {
                let (status, made) = json_req(&services, "POST", &path, Some("alice"), Some(doc)).await;
                assert_eq!(status, StatusCode::CREATED, "got {made}");
                made["id"].as_str().unwrap().to_owned()
            }
        };
        let list = |collection: &str| {
            let (services, path) = (services.clone(), format!("{base}/{collection}"));
            async move {
                let (_, all) = json_req(&services, "GET", &path, Some("alice"), None).await;
                all.as_array().unwrap().clone()
            }
        };
        let remove = |collection: &str, id: &str| {
            let (services, path) = (services.clone(), format!("{base}/{collection}/{id}"));
            async move { json_req(&services, "DELETE", &path, Some("alice"), None).await.0 }
        };
        let day = post("stages", json!({ "name": "Day 1", "day": 1 })).await;
        let a = post("categories", json!({ "name": "F21" })).await;
        let b = post("categories", json!({ "name": "M21" })).await;
        let course = post("courses", json!({ "stage_id": day, "category_ids": [a, b] })).await;
        let anna = post("competitors", json!({ "name": "Anna Kiss", "category_id": a })).await;
        post("competitors", json!({ "category_id": a, "vacant": true })).await;

        // An entry still in it: refused, until it is moved.
        assert_eq!(remove("categories", &a).await, StatusCode::BAD_REQUEST);
        let path = format!("{base}/competitors/{anna}");
        let moved = json!({ "name": "Anna Kiss", "category_id": b });
        assert_eq!(json_req(&services, "PUT", &path, Some("alice"), Some(moved)).await.0, StatusCode::OK);
        assert_eq!(remove("categories", &a).await, StatusCode::NO_CONTENT);

        // Off the course, and its vacant place gone with it; the moved entry stays.
        let courses = list("courses").await;
        let course = courses.iter().find(|c| c["id"] == course).unwrap();
        assert_eq!(course["category_ids"], json!([b]));
        let competitors = list("competitors").await;
        assert_eq!(competitors.len(), 1);
        assert_eq!(competitors[0]["id"], anna);

        // Drawn: stays, whoever is in it.
        post("start_list", json!({ "stage_id": day, "category_id": b, "competitor_id": anna, "start_minute": 3 })).await;
        assert_eq!(remove("categories", &b).await, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn the_public_may_read_a_published_event_and_never_write_it() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/standings");

        for (method, body) in [
            ("POST", Some(json!({ "id": "s2", "name": "Béla" }))),
            ("PUT", Some(json!({ "id": "s1", "name": "Béla" }))),
        ] {
            let uri = if method == "PUT" { format!("{data}/s1") } else { data.clone() };
            let (status, _) = json_req(&services, method, &uri, None, body).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        }
        let (status, _) = json_req(&services, "DELETE", &format!("{data}/s1"), None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // And nothing was written by any of them.
        let (_, rows) = json_req(&services, "GET", &data, None, None).await;
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["name"], "Anna");
    }

    #[tokio::test]
    async fn making_an_event_private_again_closes_its_public_face() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/standings");
        assert_eq!(json_req(&services, "GET", &data, None, None).await.0, StatusCode::OK);

        assert_eq!(
            json_req(&services, "PUT", &format!("{EVENTS_PATH}/{eid}/visibility"), Some("alice"), Some(json!({ "visibility": "private" }))).await.0,
            StatusCode::OK
        );
        // From the very next request, and with the same URL somebody may have bookmarked.
        assert_eq!(json_req(&services, "GET", &data, None, None).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn an_expired_token_is_refused_rather_than_treated_as_the_public() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;

        let now = jsonwebtoken::get_current_timestamp();
        let stale = mint(&json!({
            "sub": "alice", "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 7200, "exp": now - 3600,
        }));
        let request = Request::builder()
            .method("GET")
            .uri(format!("{EVENTS_PATH}/{eid}/plugins/publisher/data/standings"))
            .header("authorization", format!("Bearer {stale}"))
            .body(Body::empty())
            .unwrap();
        let res = app(services.clone()).oneshot(request).await.unwrap();
        // Not a quietly stripped-down page: somebody whose session lapsed must be told,
        // or they report the missing columns as data having disappeared.
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn the_public_face_of_an_event_says_what_it_runs_and_no_more() {
        let (services, _dir) = services();
        let eid = published_event(&services).await;

        let (status, event) =
            json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/public"), None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(event["name"], "Spring Cup");
        assert_eq!(event["schema"]["plugin_id"], "publisher");
        // The membership roll is every person with a role on the race, by uid. It is on
        // the summary a member gets and must not be on this one.
        assert!(event.get("members").is_none());
        assert!(event.get("org_grants").is_none());
        assert!(event.get("role").is_none());

        let (status, listed) =
            json_req(&services, "GET", crate::api::PUBLIC_EVENTS_PATH, None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["id"], eid);
    }

    #[tokio::test]
    async fn the_directory_lists_only_what_was_published() {
        let (services, _dir) = services();
        // One private event, and no published one.
        let _private = ready_event(&services).await;
        let (status, listed) =
            json_req(&services, "GET", crate::api::PUBLIC_EVENTS_PATH, None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed, json!([]));
    }

    /// An event running the columned format — whose columns spell out who may edit what,
    /// the thing a whole-document PUT cannot express, with three runners and a timekeeper on it.
    async fn columned_event(services: &Arc<Services>) -> String {
        let (_, event) = json_req(
            services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Columns",
                "schema": { "plugin_id": "columned", "schema_id": "columned", "config": {} },
            })),
        )
        .await;
        let eid = event["id"].as_str().unwrap().to_owned();
        json_req(
            services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/tk"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        for (name, card) in [("Cara", 3), ("anna", 1), ("Béla", 2)] {
            json_req(
                services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners"),
                Some("alice"),
                Some(json!({ "name": name, "si_card": card })),
            )
            .await;
        }
        eid
    }

    async fn query(
        services: &Arc<Services>,
        eid: &str,
        uid: &str,
        body: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        json_req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/query"),
            Some(uid),
            Some(body),
        )
        .await
    }

    #[tokio::test]
    async fn a_query_returns_one_page_and_the_true_total() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;

        let (status, page) = query(&services, &eid, "alice", json!({ "size": 2 })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["rows"].as_array().unwrap().len(), 2, "one page");
        // The count the interface shows is the whole match, not what fitted.
        assert_eq!(page["total"], 3);
    }

    #[tokio::test]
    async fn a_query_sorts_and_searches_by_the_declared_columns() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;

        let (_, sorted) = query(
            &services,
            &eid,
            "alice",
            json!({ "sort": [{ "field": "name", "dir": "asc" }] }),
        )
        .await;
        let names: Vec<&str> =
            sorted["rows"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names, vec!["anna", "Béla", "Cara"], "case-insensitive");

        let (_, found) = query(&services, &eid, "alice", json!({ "q": "él" })).await;
        assert_eq!(found["total"], 1, "search looks at the searchable column");
    }

    /// The recent list is the change trail's order, not the store's: a document edited
    /// after the others heads it, whatever it is called and whenever it was created.
    #[tokio::test]
    async fn recent_puts_what_was_just_edited_first() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;

        // Whatever came back first, edit it — its id is what should head the list next.
        let (_, page) = query(&services, &eid, "alice", json!({})).await;
        let edited = page["rows"][2]["id"].as_str().unwrap().to_owned();
        json_req(
            &services,
            "PATCH",
            &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/{edited}"),
            Some("alice"),
            Some(json!({ "field": "name", "value": "Dóra" })),
        )
        .await;

        let (status, recent) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/recent"),
            Some("alice"),
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(recent["rows"][0]["id"].as_str().unwrap(), edited);
        assert_eq!(recent["total"], 3, "every document, ordered — not only the edited one");
        // The row carries when it was changed, which is what the list shows beside it.
        assert!(recent["rows"][0]["_modified_at"].is_string());
        // And the columns come back with it, as they do for a query.
        assert!(recent["columns"].as_array().unwrap().len() >= 2);
    }

    /// A late start is a start check, not an edit of the entry — and it is still the entry
    /// that changed, so the entries' recent list has to put it first.
    #[tokio::test]
    async fn a_change_stored_beside_an_entry_makes_it_recent() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");
        let mut ids = Vec::new();
        for name in ["Anna", "Béla"] {
            let (status, made) = json_req(
                &services,
                "POST",
                &format!("{base}/competitors"),
                Some("alice"),
                Some(json!({ "name": name, "category_id": "h21" })),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{made}");
            ids.push(made["id"].as_str().unwrap().to_owned());
        }
        let recent = || async {
            let (_, page) = json_req(&services, "POST", &format!("{base}/competitors/recent"), Some("alice"), Some(json!({}))).await;
            page["rows"][0]["id"].as_str().unwrap_or_default().to_owned()
        };
        assert_eq!(recent().await, ids[1], "the one entered last");

        let (status, check) = json_req(
            &services,
            "POST",
            &format!("{base}/start_checks"),
            Some("alice"),
            Some(json!({ "stage_id": "day1", "competitor_id": ids[0], "status": "late", "start_minute": 12 })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{check}");
        assert_eq!(recent().await, ids[0], "a late start moved Anna, so Anna heads the list");
    }

    /// "How many are entered in this class" is the size of a set somewhere else, so the
    /// server counts it as it answers — and it sorts like any other column.
    #[tokio::test]
    async fn a_counting_column_counts_the_other_collection() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;

        let (_, page) = query(&services, &eid, "alice", json!({})).await;
        let runners = page["rows"].as_array().unwrap().clone();
        let first = runners[0]["id"].as_str().unwrap().to_owned();
        let second = runners[1]["id"].as_str().unwrap().to_owned();

        // Nothing points anywhere yet, so every count is zero rather than absent — a blank
        // where a number belongs reads as "not loaded", which is a different fact.
        assert!(runners.iter().all(|r| r["entries"] == json!(0)));

        for (runner, captain) in [(&first, json!(true)), (&first, json!(false)), (&second, json!(null))] {
            json_req(
                &services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/teams"),
                Some("alice"),
                Some(json!({ "runner_id": runner, "captain": captain })),
            )
            .await;
        }

        let (_, page) = query(
            &services,
            &eid,
            "alice",
            json!({ "sort": [{ "field": "entries", "dir": "desc" }] }),
        )
        .await;
        let rows = page["rows"].as_array().unwrap();
        assert_eq!(rows[0]["id"].as_str().unwrap(), first);
        assert_eq!(rows[0]["entries"], json!(2));
        assert_eq!(rows[1]["entries"], json!(1));
        assert_eq!(rows[2]["entries"], json!(0));
        // A narrowed count takes only the documents whose flag is true — a `false` and a
        // `null` are both not.
        assert_eq!(rows[0]["captaincies"], json!(1));
        assert_eq!(rows[1]["captaincies"], json!(0));
    }

    /// What the tick-box filter lists, and what a suggesting column offers as it is typed
    /// into: the same answer, from the same route.
    #[tokio::test]
    async fn a_column_offers_its_own_values_with_counts() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;

        let (status, body) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/values"),
            Some("alice"),
            Some(json!({ "field": "si_card" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let values = body["values"].as_array().unwrap();
        assert_eq!(values.len(), 3, "three runners, three distinct cards");
        assert!(values.iter().all(|v| v["count"] == 1));

        // A column that never said it could be filtered does not hand its contents over in
        // bulk: that would be a way to read a column the manifest never opened.
        let (status, _) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/values"),
            Some("alice"),
            Some(json!({ "field": "name" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// A recent page is a working screen: it takes a search and filters, and refuses a
    /// column that never offered itself, exactly as a query does.
    #[tokio::test]
    async fn a_recent_page_can_be_searched_and_filtered() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;

        let recent = |body: serde_json::Value| {
            let services = services.clone();
            let eid = eid.clone();
            async move {
                json_req(
                    &services,
                    "POST",
                    &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/recent"),
                    Some("alice"),
                    Some(body),
                )
                .await
            }
        };

        let (status, page) = recent(json!({ "q": "él" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 1, "search looks at the searchable column");

        let (_, page) = recent(json!({ "filters": [{ "field": "si_card", "op": "in", "value": [1, 3] }] })).await;
        assert_eq!(page["total"], 2);

        // `name` is searchable but not filterable, and saying so is better than a filter
        // that quietly does nothing.
        let (status, _) = recent(json!({ "filters": [{ "field": "name", "op": "eq", "value": "anna" }] })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// Reading the recent list is reading the collection, and needs the same capability —
    /// somebody with no role at all is refused here exactly as they are on a query.
    #[tokio::test]
    async fn recent_is_gated_by_the_collections_read_capability() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;

        let (status, _) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/recent"),
            Some("stranger"),
            Some(json!({})),
        )
        .await;
        // 404 rather than 403: `Forbidden` renders as not-found so a refusal does not
        // disclose what exists.
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_query_refuses_a_column_that_did_not_offer_itself() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;
        // `place` is sortable but not filterable, and nothing is groupable here. A silent
        // ignore would show a list somebody believes is filtered.
        let (status, _) = query(
            &services,
            &eid,
            "alice",
            json!({ "filters": [{ "field": "place", "op": "eq", "value": 1 }] }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn reading_a_page_still_needs_the_collections_own_capability() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;
        // Somebody with no role at all: the query route is a way to read *less*, never a
        // way round who may read.
        let (status, _) = query(&services, &eid, "stranger", json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    async fn patch(
        services: &Arc<Services>,
        eid: &str,
        uid: &str,
        doc: &str,
        field: &str,
        value: serde_json::Value,
    ) -> StatusCode {
        json_req(
            services,
            "PATCH",
            &format!("{EVENTS_PATH}/{eid}/plugins/columned/data/runners/{doc}"),
            Some(uid),
            Some(json!({ "field": field, "value": value })),
        )
        .await
        .0
    }

    async fn first_runner(services: &Arc<Services>, eid: &str) -> String {
        let (_, page) = query(services, eid, "alice", json!({})).await;
        page["rows"][0]["id"].as_str().unwrap().to_owned()
    }

    /// The whole point of the column: a timekeeper may set the card and not the name,
    /// even though the *collection* lets them write.
    #[tokio::test]
    async fn a_column_narrows_what_the_collection_allowed() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;
        let id = first_runner(&services, &eid).await;

        assert_eq!(
            patch(&services, &eid, "tk", &id, "si_card", json!(9001)).await,
            StatusCode::OK,
            "a timekeeper may set a card"
        );
        assert_eq!(
            patch(&services, &eid, "tk", &id, "name", json!("Renamed")).await,
            StatusCode::NOT_FOUND,
            "and may not rename anybody (403 renders as 404)"
        );
        assert_eq!(
            patch(&services, &eid, "alice", &id, "name", json!("Renamed")).await,
            StatusCode::OK,
            "a manager may"
        );
    }

    #[tokio::test]
    async fn a_column_with_no_edit_capability_is_read_only_for_everybody() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;
        let id = first_runner(&services, &eid).await;
        // Even the owner: a computed place is not somebody's to type.
        assert_eq!(
            patch(&services, &eid, "alice", &id, "place", json!(1)).await,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn a_field_no_column_declares_cannot_be_patched_at_all() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;
        let id = first_runner(&services, &eid).await;
        // Otherwise this route would set anything under the collection's own capability,
        // which is exactly what per-column permission exists to prevent.
        assert_eq!(
            patch(&services, &eid, "alice", &id, "secret_note", json!("x")).await,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn patching_leaves_the_rest_of_the_document_alone() {
        let (services, _dir) = services();
        let eid = columned_event(&services).await;
        let id = first_runner(&services, &eid).await;

        assert_eq!(patch(&services, &eid, "tk", &id, "si_card", json!(4242)).await, StatusCode::OK);
        let (_, page) = query(&services, &eid, "alice", json!({})).await;
        let row = page["rows"].as_array().unwrap().iter().find(|r| r["id"] == id.as_str()).unwrap();
        assert_eq!(row["si_card"], 4242);
        assert!(row["name"].is_string(), "the name is still there");
    }

    #[tokio::test]
    async fn the_plugin_validates_its_own_documents() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let url = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");

        let (status, body) =
            json_req(&services, "POST", &url, Some("alice"), Some(json!({ "name": "  " }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // The message comes from the format, not from the host.
        assert!(body.is_null() || body.to_string().contains("category"));

        assert_eq!(
            json_req(&services, "POST", &url, Some("alice"), Some(json!({ "name": "M21" }))).await.0,
            StatusCode::CREATED
        );
    }

    #[tokio::test]
    async fn declared_capabilities_are_enforced_against_event_roles() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;

        for (uid, role) in [("viewer", "viewer"), ("keeper", "timekeeper")] {
            json_req(
                &services,
                "PUT",
                &format!("{EVENTS_PATH}/{eid}/members/{uid}"),
                Some("alice"),
                Some(json!({ "role": role })),
            )
            .await;
        }

        let categories = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let competitors = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors");

        // Everyone with a role can read.
        assert_eq!(json_req(&services, "GET", &categories, Some("viewer"), None).await.0, StatusCode::OK);

        // Categories are declared `manage`: a timekeeper cannot reshape the courses...
        assert_eq!(
            json_req(&services, "POST", &categories, Some("keeper"), Some(json!({ "name": "W21" }))).await.0,
            StatusCode::NOT_FOUND
        );
        json_req(&services, "POST", &categories, Some("alice"), Some(json!({ "name": "M21" }))).await;
        let (_, cats) = json_req(&services, "GET", &categories, Some("alice"), None).await;
        let cat_id = cats[0]["id"].as_str().unwrap().to_owned();

        // ...but competitors are declared `record`, so the timekeeper *can* enter runners.
        let entry = json!({ "name": "Late Entry", "category_id": cat_id });
        assert_eq!(
            json_req(&services, "POST", &competitors, Some("keeper"), Some(entry.clone())).await.0,
            StatusCode::CREATED
        );
        // A viewer still cannot.
        assert_eq!(
            json_req(&services, "POST", &competitors, Some("viewer"), Some(entry)).await.0,
            StatusCode::NOT_FOUND
        );
    }

    /// **An archived race** (`docs/ARCHIVING.md`): every key of it into a file and out of the
    /// store; its results answered from the file to anybody holding no role, exactly as before,
    /// and its data refused to them; brought back, key for key, by the first request of somebody
    /// holding one. Then the bin: deleted, its data into a file, restored whole — and a demo
    /// deleted for good.
    #[tokio::test]
    async fn an_archived_race_answers_the_public_from_the_file_and_comes_back_for_its_organiser() {
        let (services, _dir) = services();
        let files_dir = crate::archive::test_store();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday");
        let (_, stage) =
            json_req(&services, "POST", &format!("{base}/data/stages"), Some("alice"), Some(json!({ "name": "Race", "day": 1 }))).await;
        let (_, class) =
            json_req(&services, "POST", &format!("{base}/data/categories"), Some("alice"), Some(json!({ "name": "M21" }))).await;
        for i in 0..3 {
            let (st, body) = json_req(
                &services,
                "POST",
                &format!("{base}/data/competitors"),
                Some("alice"),
                Some(json!({ "name": format!("Runner {i}"), "category_id": class["id"], "si_card": format!("200{i}") })),
            )
            .await;
            assert_eq!(st, StatusCode::CREATED, "{body}");
        }
        services.events.set_visibility(&eid, crate::org::Visibility::Public, &Actor::user("alice")).await.unwrap();
        let round = stage["id"].clone();
        let results = |uid: Option<&'static str>| {
            let (services, base, round) = (services.clone(), base.clone(), round.clone());
            async move {
                let (status, mut answer) = json_req(&services, "POST", &format!("{base}/call/public_view"), uid, Some(json!({ "round": round }))).await;
                // The fingerprint a live race's answer carries is not part of what it says.
                if let Some(object) = answer.as_object_mut() {
                    object.remove("tag");
                }
                (status, answer)
            }
        };
        let (st, before) = results(None).await;
        assert_eq!(st, StatusCode::OK, "{before}");
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let prefix = format!("{{{}:", event.slug);
        let stored = services.events.core().export_prefix(&prefix).await.unwrap();
        assert!(stored.len() > 3, "{stored:?}");
        let files_held = || std::fs::read_dir(files_dir.join(&eid)).map(|d| d.count()).unwrap_or(0);

        // Only an administrator archives by hand, and doing so does not bring it straight back.
        let (st, _) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/archive"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "refused, as this API refuses");
        let (st, summary) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/archive"), Some(ROOT), None).await;
        assert_eq!(st, StatusCode::OK, "{summary}");
        assert_eq!(summary["archived"]["keys"].as_u64(), Some(stored.len() as u64), "{summary}");
        assert!(services.events.core().export_prefix(&prefix).await.unwrap().is_empty(), "nothing left in the store");
        assert_eq!(files_held(), 1);

        // The public, and a signed-in visitor of a public race, read its results from the file and
        // are refused its data — and neither brings it back.
        assert_eq!(results(None).await, (StatusCode::OK, before.clone()), "the results, from the file");
        assert_eq!(results(Some("bob")).await, (StatusCode::OK, before.clone()));
        let (st, refused) = json_req(&services, "GET", &format!("{base}/data/competitors"), None, None).await;
        assert_eq!((st, refused["archived"].as_bool()), (StatusCode::CONFLICT, Some(true)), "{refused}");
        let (st, refused) = json_req(&services, "GET", &format!("{base}/data/competitors"), Some("bob"), None).await;
        assert_eq!((st, refused["archived"].as_bool()), (StatusCode::CONFLICT, Some(true)), "{refused}");
        assert!(services.events.get(&eid).await.unwrap().unwrap().archived.is_some(), "still archived");

        // Its organiser reading its results, or the race itself, is not organising it: answered
        // from the archive, and still archived.
        assert_eq!(results(Some("alice")).await, (StatusCode::OK, before.clone()));
        let (st, race) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(race["archived"].is_object(), "{race}");
        assert!(services.events.get(&eid).await.unwrap().unwrap().archived.is_some(), "an organiser reading is not one organising");

        // Something left under it meanwhile — a listing's key index, in Redis — does not survive.
        services
            .events
            .core()
            .import_raw(&[(format!("{prefix}x}}:__keys"), steel_core::RawValue::Json { v: json!({}) })])
            .await
            .unwrap();

        // Its organiser asks for its entries — organising it: it comes back on the way, key for key,
        // and its file goes — the next archive writes a new one.
        let (st, list) = json_req(&services, "GET", &format!("{base}/data/competitors"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::OK, "{list}");
        assert_eq!(list.as_array().map(Vec::len), Some(3), "{list}");
        assert_eq!(services.events.core().export_prefix(&prefix).await.unwrap(), stored, "key for key");
        assert!(services.events.get(&eid).await.unwrap().unwrap().archived.is_none());
        assert_eq!(files_held(), 0);
        assert_eq!(results(None).await.1, before);

        // Deleted: gone from the events, kept in the bin, its data into a file and out of the store.
        let (st, _) = json_req(&services, "DELETE", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let (st, _) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, bin) = json_req(&services, "GET", &format!("{EVENTS_PATH}/bin"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::OK, "{bin}");
        assert!(bin.as_array().unwrap().iter().any(|b| b["id"] == eid.as_str() && b["purge_at"].is_string()), "{bin}");
        let (_, theirs) = json_req(&services, "GET", &format!("{EVENTS_PATH}/bin"), Some("bob"), None).await;
        assert!(!theirs.as_array().unwrap().iter().any(|b| b["id"] == eid.as_str()), "not bob's to restore: {theirs}");
        for _ in 0..100 {
            if services.events.core().export_prefix(&prefix).await.unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(services.events.core().export_prefix(&prefix).await.unwrap().is_empty(), "its data went to a file");
        assert_eq!(files_held(), 1);
        let (st, _) = json_req(&services, "POST", &format!("{EVENTS_PATH}/bin/{eid}/restore"), Some("bob"), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, back) = json_req(&services, "POST", &format!("{EVENTS_PATH}/bin/{eid}/restore"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::OK, "{back}");
        assert_eq!(services.events.core().export_prefix(&prefix).await.unwrap(), stored, "restored whole");
        assert_eq!(results(None).await.1, before);
        let (_, bin) = json_req(&services, "GET", &format!("{EVENTS_PATH}/bin"), Some("alice"), None).await;
        assert!(!bin.as_array().unwrap().iter().any(|b| b["id"] == eid.as_str()), "{bin}");

        // A demo skips the bin.
        services
            .events
            .core_handle_ref()
            .set_path(crate::event::EVENTS_NAMESPACE, &eid, "$.demo", &true, Actor::user("alice").context("t"))
            .await
            .unwrap();
        let (st, _) = json_req(&services, "DELETE", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let (_, bin) = json_req(&services, "GET", &format!("{EVENTS_PATH}/bin"), Some("alice"), None).await;
        assert!(!bin.as_array().unwrap().iter().any(|b| b["id"] == eid.as_str()), "{bin}");
        assert!(services.events.core().export_prefix(&prefix).await.unwrap().is_empty(), "deleted for good");
    }

    /// Two replicas archiving one race at once — every replica sweeps — leave one file, and the
    /// race comes back whole from it. They once wrote one file under one name, and the replica
    /// that stood down deleted it.
    #[tokio::test]
    async fn two_archiving_one_race_at_once_leave_one_good_file() {
        let (services, _dir) = services();
        let files = crate::archive::test_store();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday");
        for name in ["M21", "W21"] {
            json_req(&services, "POST", &format!("{base}/data/categories"), Some("alice"), Some(json!({ "name": name }))).await;
        }
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let prefix = format!("{{{}:", event.slug);
        let stored = services.events.core().export_prefix(&prefix).await.unwrap();
        let (one, two) = tokio::join!(
            crate::archive::archive(&services, &event, "a"),
            crate::archive::archive(&services, &event, "b"),
        );
        let (one, two) = (one.unwrap(), two.unwrap());
        assert_eq!(one.archived, two.archived, "both answer the one archive");
        assert_eq!(std::fs::read_dir(files.join(&eid)).unwrap().count(), 1, "one file");
        let (st, list) = json_req(&services, "GET", &format!("{base}/data/categories"), Some("alice"), None).await;
        assert_eq!((st, list.as_array().map(Vec::len)), (StatusCode::OK, Some(2)), "{list}");
        assert_eq!(services.events.core().export_prefix(&prefix).await.unwrap(), stored);
    }

    /// Two of its organisers opening an archived race at once bring it back once, together.
    #[tokio::test]
    async fn an_archived_race_asked_for_twice_at_once_comes_back_once() {
        let (services, _dir) = services();
        crate::archive::test_store();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday");
        for name in ["M21", "W21", "M35"] {
            json_req(&services, "POST", &format!("{base}/data/categories"), Some("alice"), Some(json!({ "name": name }))).await;
        }
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let prefix = format!("{{{}:", event.slug);
        let stored = services.events.core().export_prefix(&prefix).await.unwrap();
        crate::archive::archive(&services, &event, "test").await.unwrap();
        let path = format!("{base}/data/categories");
        let ask = || json_req(&services, "GET", &path, Some("alice"), None);
        let ((a, one), (b, two)) = tokio::join!(ask(), ask());
        assert_eq!((a, b), (StatusCode::OK, StatusCode::OK), "{one} {two}");
        assert_eq!(one.as_array().map(Vec::len), Some(3), "{one}");
        assert_eq!(two.as_array().map(Vec::len), Some(3), "{two}");
        assert_eq!(services.events.core().export_prefix(&prefix).await.unwrap(), stored);
    }

    #[tokio::test]
    async fn generating_a_start_list_runs_the_plugin_over_stored_data() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday");

        // One round, two classes on one start row, as in the worked example.
        let (_, stage) = json_req(
            &services,
            "POST",
            &format!("{base}/data/stages"),
            Some("alice"),
            Some(json!({ "name": "Race", "day": 1 })),
        )
        .await;
        let round = stage["id"].as_str().unwrap().to_owned();

        let mut ids = Vec::new();
        for name in ["M21", "W21"] {
            let (st, c) = json_req(
                &services,
                "POST",
                &format!("{base}/data/categories"),
                Some("alice"),
                Some(json!({ "name": name, "vacant_places": 0 })),
            )
            .await;
            assert_eq!(st, StatusCode::CREATED, "category {name}: {c}");
            ids.push(c["id"].as_str().unwrap().to_owned());
        }

        for (i, cat) in [(0, &ids[0]), (1, &ids[0]), (2, &ids[0]), (3, &ids[1])] {
            let (st, body) = json_req(
                &services,
                "POST",
                &format!("{base}/data/competitors"),
                Some("alice"),
                Some(json!({ "name": format!("Runner {i}"), "category_id": cat,
                             "si_card": format!("100{i}") })),
            )
            .await;
            assert_eq!(st, StatusCode::CREATED, "competitor {i}: {body}");
        }

        // A start row is one start line: the classes on it go off in the row's order, in one
        // continuous sequence. Which classes share a line is the row's to say — a class no
        // longer carries a start code that could be read for it.
        let (st, row) = json_req(
            &services,
            "POST",
            &format!("{base}/data/start_rows"),
            Some("alice"),
            Some(json!({ "stage_id": round, "name": "Start 1", "offset_minutes": 2,
                         "interval_minutes": 3, "category_ids": [ids[0], ids[1]] })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "start row: {row}");

        let (status, entries) = json_req(
            &services,
            "POST",
            &format!("{base}/call/generate_stage_start_list"),
            Some("alice"),
            Some(json!({ "stage_id": round })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{entries}");

        let drawn = drawn_rows(&entries);
        let minutes: Vec<i64> = drawn
            .iter()
            .map(|e| e["start_minute"].as_i64().unwrap())
            .collect();
        // Three in M21 then one in W21: 2, 5, 8, 11 — the worked example, end to end.
        assert_eq!(minutes, vec![2, 5, 8, 11]);

        // A timekeeper may not draw the start list.
        json_req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/keeper"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        assert_eq!(
            json_req(
                &services,
                "POST",
                &format!("{base}/call/generate_stage_start_list"),
                Some("keeper"),
                Some(json!({ "stage_id": round }))
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }

    /// A run typed in by hand lands in the stage the desk chose, and is scored there — also where the
    /// stages overlap (`rounds_overlap`) and no other read is stamped with one: somebody types a run
    /// in precisely when the other half of the sequence is missing.
    #[tokio::test]
    async fn a_read_entered_by_hand_is_scored_in_the_stage_it_names() {
        let (services, _dir) = services();
        let (_, event) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(json!({
            "name": "Mikro", "schema": { "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "rounds_overlap": true, "use_start_times": false, "several_runs": true } },
            "stages": [{ "name": "Selejtező", "date": "2026-08-15", "day": 1 }, { "name": "Döntő", "date": "2026-08-15", "day": 2, "penalty_seconds": 30 }]
        }))).await;
        let eid = event["id"].as_str().unwrap_or_else(|| panic!("no event: {event}")).to_owned();
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        assert_eq!(plugins[0]["manifest"]["routes_readouts_by_run_order"], true);
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");
        let (_, stages) = json_req(&services, "GET", &format!("{data}/stages"), Some("alice"), None).await;
        let last = stages.as_array().unwrap().iter().find(|s| s["name"] == "Döntő").unwrap()["id"].clone();
        let (_, class) = json_req(&services, "POST", &format!("{data}/categories"), Some("alice"), Some(json!({ "name": "F21" }))).await;
        for stage in stages.as_array().unwrap() {
            json_req(&services, "POST", &format!("{data}/courses"), Some("alice"),
                Some(json!({ "stage_id": stage["id"], "category_ids": [class["id"]], "controls": ["31", "32"] }))).await;
        }
        for (name, card) in [("Anna", "1001"), ("Béla", "1002")] {
            json_req(&services, "POST", &format!("{data}/competitors"), Some("alice"), Some(json!({ "name": name, "category_id": class["id"], "si_card": card }))).await;
        }
        let run = |id: &str, card: &str, stage: serde_json::Value| json!({ "id": id, "card_number": card, "stage_id": stage, "punches": [
            { "control": "START", "timestamp": 36000 }, { "control": "31", "timestamp": 36030 }, { "control": "47", "timestamp": 36045 },
            { "control": "32", "timestamp": 36060 }, { "control": "FINISH", "timestamp": 36090 }] });
        let (status, said) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/readouts"), Some("alice"),
            Some(json!({ "readouts": [run("by-hand", "1001", last.clone()), run("by-card", "1002", json!(null))] }))).await;
        assert_eq!(status, StatusCode::OK, "{said}");
        let board = async |stage: &serde_json::Value| {
            json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/plugins/multiday/call/public_view"), Some("alice"), Some(json!({ "stage": "stage_results", "stage_id": stage }))).await.1
        };
        let time = |board: &serde_json::Value, name: &str| board["rows"].as_array().unwrap().iter().find(|r| r["name"] == name).map(|r| (r["time_seconds"].clone(), r["penalty_seconds"].clone()));
        let first = stages.as_array().unwrap().iter().find(|s| s["name"] == "Selejtező").unwrap()["id"].clone();
        let (q, f) = (board(&first).await, board(&last).await);
        assert_eq!(time(&f, "Anna"), Some((json!(120), json!(30))), "ninety seconds and thirty for control 47: {f}");
        assert_eq!(time(&q, "Béla"), Some((json!(90), json!(null))), "a first run with no stage said is the first stage's: {q}");
        assert_eq!(time(&q, "Anna"), Some((json!(null), json!(null))), "and what was said to be the final is not both");
    }

    /// Card reads synced up from the finish are stored, a re-sync of the same cards does not
    /// duplicate them, and a viewer cannot push timing data. Ranking them is the format's
    /// (`compute_stage`, and steel_formats' own tests).
    #[tokio::test]
    async fn readouts_sync_up_once_and_only_from_who_may_record() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday");

        let (_, cat) = json_req(
            &services,
            "POST",
            &format!("{base}/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21", "controls": ["33", "31", "32"] })),
        )
        .await;
        let cat_id = cat["id"].as_str().unwrap().to_owned();

        for (name, card) in [("Fast", "1001"), ("Slow", "1002")] {
            json_req(
                &services,
                "POST",
                &format!("{base}/data/competitors"),
                Some("alice"),
                Some(json!({ "name": name, "category_id": cat_id, "si_card": card })),
            )
            .await;
        }

        // A timekeeper syncs cards up from the finish — this is what can_record is for.
        let readouts = json!({ "readouts": [
            { "id": "r1", "card_number": "1001", "punches": [
                { "control": "START", "timestamp": 600 },
                { "control": "31", "timestamp": 700 },
                { "control": "32", "timestamp": 900 },
                { "control": "FINISH", "timestamp": 1200 }]},
            { "id": "r2", "card_number": "1002", "punches": [
                { "control": "START", "timestamp": 600 },
                { "control": "31", "timestamp": 800 },
                { "control": "32", "timestamp": 1000 },
                { "control": "FINISH", "timestamp": 1500 }]}
        ]});
        json_req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/keeper"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        let (status, synced) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            Some("keeper"),
            Some(readouts.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(synced["stored"], 2);

        // Re-syncing the same cards must not duplicate them.
        json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            Some("keeper"),
            Some(readouts),
        )
        .await;
        let (_, all) =
            json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/readouts"), Some("alice"), None)
                .await;
        assert_eq!(all.as_array().unwrap().len(), 2, "upsert is idempotent by readout id");

        // A viewer cannot push timing data.
        json_req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/viewer"),
            Some("alice"),
            Some(json!({ "role": "viewer" })),
        )
        .await;
        assert_eq!(
            json_req(
                &services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/readouts"),
                Some("viewer"),
                Some(json!({ "readouts": [] }))
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );

    }

    #[tokio::test]
    async fn one_plugin_cannot_reach_another_events_data() {
        let (services, _dir) = services();
        let first = ready_event(&services).await;

        // Bob's own event, with the same plugin enabled.
        let (_, other) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("bob"),
            Some(create_body("Other Cup")),
        )
        .await;
        let second = other["id"].as_str().unwrap().to_owned();
        json_req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{second}/plugins/multiday"),
            Some("bob"),
            Some(json!({ "enabled": true })),
        )
        .await;

        json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{first}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "Alice only" })),
        )
        .await;

        // Storage is namespaced per event, so Bob sees an empty collection...
        let (_, bobs) = json_req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{second}/plugins/multiday/data/categories"),
            Some("bob"),
            None,
        )
        .await;
        assert_eq!(bobs.as_array().unwrap().len(), 0);

        // ...and cannot read Alice's event at all.
        assert_eq!(
            json_req(
                &services,
                "GET",
                &format!("{EVENTS_PATH}/{first}/plugins/multiday/data/categories"),
                Some("bob"),
                None
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn schemas_are_listed_across_plugins_and_carry_their_config() {
        let (services, _dir) = services();

        let (status, listed) =
            json_req(&services, "GET", crate::api::EVENT_SCHEMAS_PATH, Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);

        let schemas = listed.as_array().unwrap();
        let single = schemas
            .iter()
            .find(|s| s["id"] == "individual")
            .expect("the bundle advertises a single-race schema");
        assert_eq!(single["plugin_id"], "multiday");
        // The form is drawn from this, so the fields have to come with it.
        let fields = single["config"].as_array().unwrap();
        // Creating an event asks what the event *is* and nothing about rounds that do not
        // exist yet — the zero time and what a wrong control costs are a round's, and are
        // asked on the round. See `multiday::shared_config`.
        assert!(fields.iter().any(|f| f["key"] == "start_date" && f["kind"] == "date"));
        assert!(
            !fields.iter().any(|f| f["key"] == "zero_time"),
            "the zero time belongs to a round now"
        );
        // The date seeds the first round and is not kept: the days are the rounds'.
        let start = fields.iter().find(|f| f["key"] == "start_date").unwrap();
        assert_eq!(start["creation_only"], true);
        assert!(!fields.iter().any(|f| f["key"] == "end_date" || f["key"] == "several_days"));
    }

    #[tokio::test]
    async fn creating_an_event_binds_it_to_a_schema_and_validates_the_config() {
        let (services, _dir) = services();

        // No schema at all, when the deployment offers one.
        let (status, _) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Cup" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // A schema the plugin does not offer.
        let (status, _) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Cup", "schema": {
                "plugin_id": "multiday", "schema_id": "made_up", "config": {}
            }})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // A required field left blank.
        let (status, message) = create_event_text(
            &services,
            "alice",
            json!({ "name": "Cup", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "zero_time": "10:00" }
            }}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("Date of the first round"), "the message names the field: {message}");

        // A malformed answer to a question the format does actually ask.
        let (status, _) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Cup", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "the fifteenth" }
            }})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let (status, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Cup", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": {
                    "start_date": "2026-08-15",
                    // Numbers arrive from HTML inputs as strings; the server coerces.
                    "draw_seed": "3",
                    // Undeclared keys are dropped rather than stored — including the ones
                    // creating an event used to ask for and no longer does.
                    "sneaky": "value",
                    "zero_time": "10:00"
                }
            }})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created["schema"]["schema_id"], "individual");
        assert_eq!(created["schema"]["config"]["draw_seed"], 3.0);
        // The date made the first round and is the event's days; it is not kept as an answer.
        assert!(created["schema"]["config"].get("start_date").is_none());
        assert_eq!(created["days"], json!({ "first": "2026-08-15", "last": "2026-08-15" }));
        assert_eq!(created["date"], "2026-08-15");
        assert_eq!(created["created_version"], env!("CARGO_PKG_VERSION"));
        assert!(created["schema"]["config"].get("sneaky").is_none());
        assert!(
            created["schema"]["config"].get("zero_time").is_none(),
            "a round's question is not the event's, however it arrives"
        );
    }

    /// Settings saved as they were write nothing, so the history has no change to show for it.
    #[tokio::test]
    async fn settings_saved_as_they_were_leave_no_change_behind() {
        let (services, _dir) = services();
        let (_, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Same", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "draw_seed": 7 }
            }})),
        )
        .await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let stored = created["schema"]["config"].as_object().unwrap().clone();
        let changes = || async {
            let (_, page) =
                json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/changes?limit=1"), Some("alice"), None).await;
            page["total"].as_u64().unwrap()
        };
        let before = changes().await;
        services.events.set_schema_config(&eid, stored.clone(), &Actor::system()).await.unwrap();
        assert_eq!(changes().await, before, "the same settings again are no change");
        let mut moved = stored;
        moved.insert("draw_seed".into(), json!(8));
        services.events.set_schema_config(&eid, moved, &Actor::system()).await.unwrap();
        assert_eq!(changes().await, before + 1);
    }

    /// Settings merge over what is stored: a key the schema does not declare stays, and the
    /// question asked only at creation is neither required nor stored.
    #[tokio::test]
    async fn settings_merge_over_what_is_stored() {
        let (services, _dir) = services();
        let (_, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Settled", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "draw_seed": 7 }
            }})),
        )
        .await;
        let eid = created["id"].as_str().unwrap().to_owned();
        // A key stored by an older schema, which no settings page shows.
        let mut stored = created["schema"]["config"].as_object().unwrap().clone();
        stored.insert("zero_time".into(), json!("10:00"));
        services.events.set_schema_config(&eid, stored, &Actor::system()).await.unwrap();

        let path = format!("{EVENTS_PATH}/{eid}/settings");
        let body = json!({ "config": { "draw_seed": 9 } });
        let (status, check) =
            json_req(&services, "POST", &format!("{path}/check"), Some("alice"), Some(body.clone())).await;
        assert_eq!(status, StatusCode::OK, "{check}");
        assert_eq!(check["consequences"], json!([]));
        let (status, saved) = json_req(&services, "PUT", &path, Some("alice"), Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["schema"]["config"]["draw_seed"], 9.0);
        assert_eq!(saved["schema"]["config"]["zero_time"], "10:00", "an undeclared key is kept");

        // A save that does not mention the seed keeps it: a generated answer is not re-drawn.
        let (_, kept) = json_req(
            &services,
            "PUT",
            &path,
            Some("alice"),
            Some(json!({ "config": { "registers": "MTFSZ" } })),
        )
        .await;
        assert_eq!(kept["schema"]["config"]["draw_seed"], 9.0, "{kept}");
        assert!(saved["schema"]["config"].get("start_date").is_none());
        assert_eq!(saved["date"], "2026-08-15", "the days are the rounds'");
    }

    /// A deployment starts with its presets; one keeps only what are settings, and creating
    /// an event from it fills them in and remembers which it was.
    #[tokio::test]
    async fn an_event_made_from_a_preset_takes_its_settings() {
        let (services, _dir) = services();
        let core = services.events.core_handle_ref();
        let (_, listed) = json_req(&services, "GET", crate::api::PRESETS_PATH, Some("alice"), None).await;
        let names: Vec<&str> = listed.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "Egyfordulós verseny", "Többfordulós verseny", "Selejtező és döntő", "Kieséses sprint", "Mikrosprint",
                "Csapatverseny, összesített", "Váltó", "Pontbegyűjtő csapatverseny",
                "Edzőverseny", "Népszerűsítő verseny",
                "Szenior Ultra Hosszútávú OB (UOB)", "Hosszútávú OB (HOB)", "Középtávú OB (KOB)", "Éjszakai OB (ÉOB)", "Rövidtávú OB (ROB)",
                "Csapatbajnokság (OCSB)", "Váltóbajnokság (OVB)", "Egyesületi Váltóbajnokság (OEVB)", "Pontbegyűjtő Csapatbajnokság (PCSB)",
                "Rövidtávú Váltóbajnokság (ORVB)", "Országos Diákolimpia (OD)", "Megyei diákolimpia",
                "EYOC sprint", "EYOC long distance", "EYOC relay",
                "JWOC sprint", "JWOC middle distance", "JWOC long distance", "JWOC relay", "JWOC sprint relay",
                "EOC sprint", "EOC knock-out sprint", "EOC middle distance", "EOC long distance", "EOC relay", "EOC sprint relay",
                "WOC sprint", "WOC knock-out sprint", "WOC middle distance", "WOC long distance", "WOC relay", "WOC sprint relay",
                "WMOC sprint", "WMOC middle and long distance", "Üres"
            ],
            "in the order they are offered, the empty one last"
        );

        let saved = crate::presets::save(
            core,
            crate::presets::Preset {
                id: "club_night".into(),
                name: " Club night ".into(),
                description: String::new(),
                plugin_id: "multiday".into(),
                schema_id: "individual".into(),
                // The date and the seed are an event's own, never a preset's.
                config: json!({ "registers": [], "start_date": "2026-08-15", "draw_seed": 4 })
                    .as_object()
                    .cloned()
                    .unwrap(),
                updated_at: String::new(),
                print_template: None,
                stages: None,
                org: None,
                championship: None,
                series: None,
                side_categories: Vec::new(),
                categories: Vec::new(),
            },
            &Actor::system(),
        )
        .await
        .unwrap();
        assert_eq!(saved.name, "Club night");
        assert_eq!(serde_json::Value::Object(saved.config), json!({ "registers": [] }));
        crate::presets::delete(core, "individual_promotional", &Actor::system()).await.unwrap();
        assert_eq!(crate::presets::list(core).await.unwrap().len(), 45, "a deleted starting preset stays deleted");
        assert!(crate::presets::delete(core, crate::presets::EMPTY, &Actor::system()).await.is_err());

        let (status, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Tuesday", "preset_id": "club_night", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15" }
            }})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        assert_eq!(created["registers"], json!([]));
        assert_eq!(created["preset"], json!({ "id": "club_night", "name": "Club night" }));
    }

    /// An event's column choices reshape its grids: an off column is gone from what the screens
    /// are told, a hidden one starts hidden; turning off one that holds data asks first.
    #[tokio::test]
    async fn an_events_column_choices_reshape_its_grids() {
        let (services, _dir) = services();
        let (_, schemas) = json_req(&services, "GET", EVENT_SCHEMAS_PATH, Some("alice"), None).await;
        let field = schemas.as_array().unwrap().iter().find(|s| s["id"] == "individual")
            .and_then(|s| s["config"].as_array().unwrap().iter().find(|f| f["key"] == "columns")).cloned().unwrap();
        let entries = field["grids"].as_array().unwrap().iter().find(|g| g["collection"] == "competitors").unwrap();
        assert!(entries["columns"].as_array().unwrap().iter().any(|c| c["field"] == "email" && c["default_hidden"] == true));

        let (_, created) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(json!({ "name": "Grid", "schema": {
            "plugin_id": "multiday", "schema_id": "individual",
            "config": { "start_date": "2026-08-15", "columns": { "competitors": { "email": "off", "club": "hidden" } } }
        }}))).await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        let competitors = plugins[0]["manifest"]["collections"].as_array().unwrap().iter()
            .find(|c| c["name"] == "competitors").unwrap()["columns"].as_array().unwrap().clone();
        assert!(!competitors.iter().any(|c| c["field"] == "email"), "an off column is not there");
        assert!(competitors.iter().any(|c| c["field"] == "club" && c["default_hidden"] == true));
        let (_, page) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/query"),
            Some("alice"), Some(json!({}))).await;
        let drawn = page["columns"].as_array().unwrap();
        assert!(!drawn.iter().any(|c| c["field"] == "email"), "nor in what the grid draws");
        assert!(drawn.iter().any(|c| c["field"] == "club" && c["default_hidden"] == true));

        let (_, class) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"), Some("alice"),
            Some(json!({ "name": "M21" }))).await;
        let (status, entry) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"), Some("alice"),
            Some(json!({ "last_name": "Kovács", "first_name": "Anna", "club": "SDS", "category_id": class["id"] }))).await;
        assert!(status.is_success(), "{entry}");
        let off = json!({ "config": { "columns": { "competitors": { "email": "off", "club": "off" } } } });
        let (_, check) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/settings/check"), Some("alice"), Some(off)).await;
        assert_eq!(check["consequences"][0]["key"], "columns", "{check}");
        assert_eq!(check["consequences"][0]["values"]["count"], 1);
        assert_eq!(check["consequences"].as_array().unwrap().len(), 1, "email was off already and holds nothing");

        // Every column back as the format has it: the empty answer the editor sends then.
        let (status, saved) = json_req(&services, "PUT", &format!("{EVENTS_PATH}/{eid}/settings"), Some("alice"),
            Some(json!({ "config": { "columns": "" } }))).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["schema"]["config"]["columns"], json!({}), "reset, not ignored");
    }

    /// A template brings its rounds, on the days they fall from the first; rounds given in the
    /// request are used instead, with what each answers for itself.
    #[tokio::test]
    async fn a_competition_starts_with_the_rounds_of_its_template_or_the_ones_given() {
        let (services, _dir) = services();
        // A deployment from when there were two presets, one of them deleted since.
        let core = services.events.core_handle_ref();
        core.set_untracked("presets", "_seeded", &json!(true)).await.unwrap();
        let ids: Vec<String> = crate::presets::list(core).await.unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            ["individual_multi_day", "individual_qualification_final", "individual_knockout_sprint", "individual_mikrosprint",
             "team_summed_times", "relay_combinations", "team_collecting_controls", "individual_training",
             "individual_championship_uob", "individual_championship_hob", "individual_championship_kob", "individual_championship_eob", "individual_championship_rob",
             "team_championship_ocsb", "relay_championship_ovb", "relay_championship_oevb", "team_championship_pcsb", "relay_championship_orvb", "individual_championship_od", "individual_championship_county_od",
             "individual_championship_eyoc_sprint", "individual_championship_eyoc_long", "relay_championship_eyoc_relay", "individual_championship_jwoc_sprint", "individual_championship_jwoc_middle", "individual_championship_jwoc_long", "relay_championship_jwoc_relay", "relay_championship_jwoc_sprint_relay", "individual_championship_eoc_sprint", "individual_championship_eoc_knockout", "individual_championship_eoc_middle", "individual_championship_eoc_long", "relay_championship_eoc_relay", "relay_championship_eoc_sprint_relay", "individual_championship_woc_sprint", "individual_championship_woc_knockout", "individual_championship_woc_middle", "individual_championship_woc_long", "relay_championship_woc_relay", "relay_championship_woc_sprint_relay", "individual_championship_wmoc_sprint", "individual_championship_wmoc_forest", "empty"],
            "the new ones are brought, the deleted stay deleted"
        );
        assert_eq!(crate::presets::list(core).await.unwrap().len(), 43, "once");

        let made = async |extra: serde_json::Value| {
            let mut body = json!({ "name": "Spring", "preset_id": "individual_multi_day", "schema": {
                "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2027-04-30" } } });
            body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let (status, created) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(body)).await;
            assert_eq!(status, StatusCode::CREATED, "{created}");
            let path = format!("{EVENTS_PATH}/{}/plugins/multiday/data/stages", created["id"].as_str().unwrap());
            let (_, rounds) = json_req(&services, "GET", &path, Some("alice"), None).await;
            let mut rounds = rounds.as_array().unwrap().clone();
            rounds.sort_by_key(|r| r["date"].as_str().unwrap_or_default().to_owned());
            rounds
        };
        let days: Vec<_> = made(json!({})).await.iter().map(|r| r["date"].as_str().unwrap().to_owned()).collect();
        assert_eq!(days, ["2027-04-30", "2027-05-01"]);

        let own = made(json!({ "stages": [{ "name": "Final", "date": "2027-06-01", "use_maps": false }] })).await;
        assert_eq!(own.len(), 1);
        assert_eq!((own[0]["name"].clone(), own[0]["use_maps"].clone()), (json!("Final"), json!(false)));
    }

    /// Start times and maps can be switched off: their stages leave the event's list, nothing
    /// is asked, and switching back brings them.
    #[tokio::test]
    async fn start_times_and_maps_switched_off_leave_the_rail() {
        let (services, _dir) = services();
        let (_, created) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(json!({ "name": "Club night", "schema": {
            "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" }
        }}))).await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let stages = |plugins: &serde_json::Value| -> Vec<String> {
            plugins[0]["manifest"]["stages"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect()
        };
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        assert!(stages(&plugins).iter().any(|s| s == "start_rows") && stages(&plugins).iter().any(|s| s == "maps"));

        let warned = |readiness: &serde_json::Value| {
            readiness.as_array().unwrap().iter().any(|r| r["check_id"] == "no_entries")
        };
        let (_, readiness) =
            json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/{READINESS_SUFFIX}"), Some("alice"), None).await;
        assert!(warned(&readiness), "with start times, no entries is worth saying: {readiness}");

        let path = format!("{EVENTS_PATH}/{eid}/settings");
        let off = json!({ "config": { "use_start_times": "false", "use_maps": "false", "use_exchange": "false" } });
        let (_, check) = json_req(&services, "POST", &format!("{path}/check"), Some("alice"), Some(off.clone())).await;
        assert_eq!(check["consequences"], json!([]), "nothing to confirm: nothing changes but the rail");
        json_req(&services, "PUT", &path, Some("alice"), Some(off)).await;
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        let left = stages(&plugins);
        for gone in ["start_rows", "start_list", "start_check", "maps", "exchange"] {
            assert!(!left.iter().any(|s| s == gone), "{gone}: {left:?}");
        }
        assert!(left.iter().any(|s| s == "competitors"), "the entries stay");
        let (_, readiness) =
            json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/{READINESS_SUFFIX}"), Some("alice"), None).await;
        assert!(!warned(&readiness), "no start list to draw, so nothing to warn about: {readiness}");

        // One round with start times is reason enough for their pages; the maps stay away.
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/stages");
        let (_, rounds) = json_req(&services, "GET", &data, Some("alice"), None).await;
        let mut round = rounds[0].clone();
        round["use_start_times"] = json!(true);
        let one = format!("{data}/{}", round["id"].as_str().unwrap());
        json_req(&services, "PUT", &one, Some("alice"), Some(round.clone())).await;
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        assert!(stages(&plugins).iter().any(|s| s == "start_list") && !stages(&plugins).iter().any(|s| s == "maps"));
        round["use_start_times"] = json!(null);
        json_req(&services, "PUT", &one, Some("alice"), Some(round)).await;

        json_req(&services, "PUT", &path, Some("alice"), Some(json!({ "config": { "use_start_times": "true", "use_maps": "true", "use_exchange": "true" } }))).await;
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        assert!(stages(&plugins).iter().any(|s| s == "start_rows") && stages(&plugins).iter().any(|s| s == "maps"));
    }

    /// Teams are asked for, not assumed: an event — and every event made before the setting —
    /// has no Teams page; choosing Teams puts it just above the Starters; a starter points at
    /// one team; choosing Individual again takes the page away and keeps the teams.
    #[tokio::test]
    async fn the_teams_page_is_there_only_for_a_competition_run_in_teams() {
        let (services, _dir) = services();
        let (_, created) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(json!({ "name": "Club cup", "schema": {
            "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-12-12" }
        }}))).await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let stages = |plugins: &serde_json::Value| -> Vec<String> {
            plugins[0]["manifest"]["stages"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect()
        };
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        assert!(!stages(&plugins).iter().any(|s| s == "teams"), "no answer is individual: {:?}", stages(&plugins));

        let path = format!("{EVENTS_PATH}/{eid}/settings");
        json_req(&services, "PUT", &path, Some("alice"), Some(json!({ "config": { "use_teams": "true" } }))).await;
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        let shown = stages(&plugins);
        let teams = shown.iter().position(|s| s == "teams").expect("the Teams page");
        assert_eq!(shown.get(teams + 1).map(String::as_str), Some("competitors"), "just above the Starters: {shown:?}");

        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");
        let (status, team) = json_req(&services, "POST", &format!("{data}/teams"), Some("alice"), Some(json!({ "name": "Dornyay A" }))).await;
        assert_eq!(status, StatusCode::CREATED, "{team}");
        let (_, class) = json_req(&services, "POST", &format!("{data}/categories"), Some("alice"), Some(json!({ "name": "N21" }))).await;
        let (status, runner) = json_req(&services, "POST", &format!("{data}/competitors"), Some("alice"),
            Some(json!({ "last_name": "Kovács", "first_name": "Anna", "category_id": class["id"], "team_id": team["id"] }))).await;
        assert_eq!(status, StatusCode::CREATED, "{runner}");
        assert_eq!(runner["team_id"], team["id"]);

        json_req(&services, "PUT", &path, Some("alice"), Some(json!({ "config": { "use_teams": "false" } }))).await;
        let (_, plugins) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins"), Some("alice"), None).await;
        assert!(!stages(&plugins).iter().any(|s| s == "teams"));
        let (_, kept) = json_req(&services, "GET", &format!("{data}/teams"), Some("alice"), None).await;
        assert_eq!(kept.as_array().map(Vec::len), Some(1), "the teams are kept: {kept}");
    }

    /// A competition kept as an organisation's template: made by its staff, offered to its members,
    /// corrected by saving it again under its name.
    #[tokio::test]
    async fn an_organisation_keeps_templates_of_its_own() {
        let (services, _dir) = services();
        let org = services.orgs.create("Dornyay SE", crate::org::Visibility::Private, "alice").await.unwrap();
        let path = crate::api::PRESETS_PATH;
        let template = |name: &str, kind: &str| json!({ "id": "", "name": name, "org": org.id, "plugin_id": "multiday", "schema_id": "individual",
            "config": { "use_teams": kind, "start_date": "2026-08-15" },
            "stages": [{ "name": "Váltó", "day": 0, "zero_time": "11:00", "settings": { "restart": "yes" } }] });
        let (status, _) = json_req(&services, "POST", path, Some("mallory"), Some(template("Háziváltó", "relay"))).await;
        assert!(status.is_client_error(), "{status}");
        let (status, saved) = json_req(&services, "POST", path, Some("alice"), Some(template("Háziváltó", "relay"))).await;
        assert_eq!(status, StatusCode::CREATED, "{saved}");
        assert_eq!(saved["config"], json!({ "use_teams": "relay" }), "its settings, not its day");
        let (_, again) = json_req(&services, "POST", path, Some("alice"), Some(template("háziváltó", "sum"))).await;
        assert_eq!(again["id"], saved["id"]);

        let listed = async |uid: &str| {
            let (_, list) = json_req(&services, "GET", path, Some(uid), None).await;
            list.as_array().unwrap().iter().filter(|p| p["org"] == json!(org.id)).count()
        };
        assert_eq!((listed("alice").await, listed("bob").await), (1, 0));
        let make = json!({ "name": "Idei", "preset_id": saved["id"], "schema": { "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2027-04-30" } } });
        let (status, _) = json_req(&services, "POST", EVENTS_PATH, Some("bob"), Some(make.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "nobody else's");
        let (status, event) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(make)).await;
        assert_eq!(status, StatusCode::CREATED, "{event}");
        assert_eq!(event["schema"]["config"]["use_teams"], "sum");
        let (_, stages) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{}/plugins/multiday/data/stages", event["id"].as_str().unwrap()), Some("alice"), None).await;
        assert_eq!((&stages[0]["name"], &stages[0]["restart"]), (&json!("Váltó"), &json!("yes")));
        let one = format!("{path}/{}", saved["id"].as_str().unwrap());
        assert!(json_req(&services, "DELETE", &one, Some("bob"), None).await.0.is_client_error());
        assert_eq!(json_req(&services, "DELETE", &one, Some("alice"), None).await.0, StatusCode::NO_CONTENT);
        assert_eq!(listed("alice").await, 0);
    }

    /// The race mikrosprint.hu shows, on a format this build no longer has: the first spectator to ask
    /// for it finds it moved, and its board answering, without anybody having signed in.
    #[tokio::test]
    async fn a_mikrosprint_is_moved_by_whoever_asks_for_its_results_first() {
        let (services, _dir) = services();
        let actor = Actor::system();
        let mut event = crate::event::Event::new_owned_by("Mikro", "alice");
        event.visibility = crate::org::Visibility::Public;
        event.schema = Some(crate::event::EventSchemaBinding::new("mikrosprint", "mikrosprint", json!({ "race_date": "2026-08-19", "punishment_seconds": 30 })));
        event.plugins = vec!["mikrosprint".into()];
        let event = services.events.import(event, &actor).await.unwrap();
        let core = services.events.core_handle_ref();
        let put = async |collection: &str, id: &str, doc: serde_json::Value| {
            core.set(&data_namespace(&event.slug, "mikrosprint", collection), &id.to_owned(), &doc, actor.context("t")).await.unwrap();
        };
        put("categories", "c1", json!({ "id": "c1", "name": "Férfi", "fee_full": 1500, "controls_qualification": ["31"], "controls_final": ["41"] })).await;
        put("competitors", "p1", json!({ "id": "p1", "name": "Anna", "category_id": "c1", "si_card": "1001", "paid": true })).await;

        let (status, public) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{}/public", event.id), None, None).await;
        assert_eq!((status, &public["schema"]["plugin_id"]), (StatusCode::OK, &json!("multiday")), "{public}");
        let (status, board) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{}/plugins/multiday/call/public_view", event.id), None, Some(json!({ "stage": "stage_results", "stage_id": "final" }))).await;
        assert_eq!(status, StatusCode::OK, "{board}");
        assert_eq!((&board["stage_name"], &board["rows"][0]["name"]), (&json!("Döntő"), &json!("Anna")));
    }

    /// An event on a format there is no more making: opening it moves it.
    #[tokio::test]
    async fn opening_a_relay_moves_it_to_a_competition_of_teams() {
        let (services, _dir) = services();
        let actor = Actor::system();
        let mut event = crate::event::Event::new_owned_by("Régi váltó", "alice");
        event.schema = Some(crate::event::EventSchemaBinding::new("relay", "relay", json!({ "race_date": "2025-05-10", "mass_start_time": "11:00" })));
        event.plugins = vec!["relay".into()];
        let event = services.events.import(event, &actor).await.unwrap();
        let eid = event.id.clone();
        let core = services.events.core_handle_ref();
        let put = async |collection: &str, id: &str, doc: serde_json::Value| {
            core.set(&data_namespace(&event.slug, "relay", collection), &id.to_owned(), &doc, actor.context("t")).await.unwrap();
        };
        put("categories", "c1", json!({ "id": "c1", "name": "F21", "legs": 2, "leg_forks": [[["31"]], [["41"], ["42"]]] })).await;
        put("teams", "t1", json!({ "id": "t1", "name": "DSE", "category_id": "c1", "members": [
            { "leg": 1, "name": "Kovács Béla", "si_card": "1000" }, { "leg": 2, "name": "Nagy Pál", "si_card": "1001" }] })).await;

        let (_, opened) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(opened["schema"]["plugin_id"], "multiday", "{opened}");
        let (_, board) = json_req(&services, "POST", &format!("{EVENTS_PATH}/{eid}/plugins/multiday/call/public_view"), Some("alice"), Some(json!({ "stage": "stage_results" }))).await;
        let team = &board["teams"][0];
        assert_eq!((&team["name"], team["members"].as_array().map(Vec::len)), (&json!("DSE"), Some(2)), "{board:#}");
        let (_, courses) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/courses"), Some("alice"), None).await;
        assert_eq!(courses.as_array().map(Vec::len), Some(2), "{courses}");
    }

    /// A starting preset nobody edited follows the build's version of it; an edited one stays.
    #[tokio::test]
    async fn an_unedited_starting_preset_follows_the_build_and_an_edited_one_stays() {
        let (services, _dir) = services();
        let core = services.events.core_handle_ref();
        crate::presets::list(core).await.unwrap();
        // As an older build seeded it.
        let mut old = crate::presets::get(core, "individual_promotional").await.unwrap().unwrap();
        old.name = "Mátrix".into();
        core.set("presets", "individual_promotional", &old, Actor::system().context("t")).await.unwrap();
        assert_eq!(crate::presets::get(core, "individual_promotional").await.unwrap().unwrap().name, "Népszerűsítő verseny");

        let mut mine = crate::presets::get(core, "individual_one_round").await.unwrap().unwrap();
        mine.name = "A mi versenyünk".into();
        crate::presets::save(core, mine, &Actor::system()).await.unwrap();
        assert_eq!(crate::presets::get(core, "individual_one_round").await.unwrap().unwrap().name, "A mi versenyünk");
    }

    /// A championship's template brings its categories, and the start row of one run from a mass start.
    #[tokio::test]
    async fn a_championship_starts_with_its_categories() {
        let (services, _dir) = services();
        let made = async |preset: &str| {
            let body = json!({ "name": preset, "preset_id": preset,
                "schema": { "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2027-05-01" } } });
            let (status, event) = json_req(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(body)).await;
            assert_eq!(status, StatusCode::CREATED, "{event}");
            services.events.get(event["id"].as_str().unwrap()).await.unwrap().unwrap()
        };
        let docs = async |event: &crate::event::Event, collection: &str| -> Vec<serde_json::Value> {
            let ns = data_namespace(&event.slug, "multiday", collection);
            services.events.core().get_by_prefix::<serde_json::Value>(&ns, "", "$").await.unwrap().into_iter().map(|(_, d)| d).collect()
        };
        let kob = made("individual_championship_kob").await;
        // With the eight usually run beside it, which nobody has to ask for.
        let beside = |all: &[serde_json::Value]| all.iter().filter(|c| !c["standing"].is_null()).count();
        let all = docs(&kob, "categories").await;
        assert_eq!((all.len(), beside(&all)), (39, 8));
        let (_, bare) = json_req(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(json!({ "name": "KOB", "preset_id": "individual_championship_kob",
            "side_categories": false, "schema": { "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2027-05-01" } } }))).await;
        let bare = services.events.get(bare["id"].as_str().unwrap()).await.unwrap().unwrap();
        assert_eq!(docs(&bare, "categories").await.len(), 31, "the championship's own alone, where somebody says so");
        assert!(docs(&kob, "start_rows").await.is_empty());
        let rob = made("individual_championship_rob").await;
        assert_eq!(docs(&rob, "categories").await.iter().filter(|c| c["final_only"] == true).count(), 18);
        // What its rulebook settles is settled, though only the template was named.
        let config = &rob.schema.as_ref().unwrap().config;
        assert_eq!((&config["finals_rule"], &config["heat_size"], &config["unplaced"]), (&json!("half"), &json!(40), &json!("unranked")));

        let ocsb = made("team_championship_ocsb").await;
        let (stages, rows, categories) = (docs(&ocsb, "stages").await, docs(&ocsb, "start_rows").await, docs(&ocsb, "categories").await);
        assert_eq!((rows.len(), categories.len()), (1, 21));
        assert_eq!((&rows[0]["stage_id"], &rows[0]["interval_minutes"]), (&stages[0]["id"], &json!(0)));
        assert_eq!(rows[0]["category_ids"].as_array().unwrap().len(), 21);
        assert!(docs(&made("individual_one_round").await, "categories").await.is_empty());

        let forest = made("individual_championship_wmoc_forest").await;
        assert_eq!((docs(&forest, "categories").await.len(), docs(&forest, "start_rows").await.len()), (24, 0));
        let mut stages = docs(&forest, "stages").await;
        stages.sort_by_key(|s| s["date"].to_string());
        assert_eq!(stages.iter().map(|s| (s["date"].as_str().unwrap(), s["finals_from"].as_str())).collect::<Vec<_>>(), [("2027-05-01", None), ("2027-05-02", None), ("2027-05-04", Some("final"))]);
        assert_eq!(docs(&made("relay_championship_eyoc_relay").await, "start_rows").await.iter().filter(|r| r["interval_minutes"] == 0).count(), 4);
    }

    /// The starting presets' ids were changed: a deployment's own edits go with them, one deleted
    /// stays deleted, and an event made from one finds it under either name.
    #[tokio::test]
    async fn a_renamed_preset_keeps_its_edits_and_its_events() {
        let (services, _dir) = services();
        let core = services.events.core_handle_ref();
        let actor = || Actor::system().context("t");
        // As production had it: two, the first edited, the second deleted.
        let mut mine = crate::presets::get(core, "individual_one_round").await.unwrap().unwrap();
        for preset in crate::presets::list(core).await.unwrap().iter().filter(|p| p.id != "empty") {
            core.delete("presets", &preset.id, actor()).await.unwrap();
        }
        mine.id = "official_hungarian".into();
        mine.name = "A mi versenyünk".into();
        mine.updated_at = "2026-12-01T10:00:00Z".into();
        core.set("presets", "official_hungarian", &mine, actor()).await.unwrap();
        core.set_untracked("presets", "_seeded", &json!(["official_hungarian", "matrix"])).await.unwrap();

        let ids: Vec<String> = crate::presets::list(core).await.unwrap().into_iter().map(|p| p.id).collect();
        assert!(ids.contains(&"individual_one_round".to_owned()) && !ids.contains(&"official_hungarian".to_owned()), "{ids:?}");
        assert!(!ids.contains(&"individual_promotional".to_owned()), "deleted under its old name: {ids:?}");
        // Two stages in a day became the race of several stages: one template, and an event made from
        // the other is one made from it.
        assert!(!ids.iter().any(|id| id.contains("two_rounds")), "{ids:?}");
        assert_eq!(["two_rounds", "individual_two_rounds_one_day"].map(crate::presets::canonical), ["individual_multi_day"; 2]);
        for id in ["official_hungarian", "individual_one_round"] {
            assert_eq!(crate::presets::get(core, id).await.unwrap().unwrap().name, "A mi versenyünk", "{id}");
        }
        assert_eq!(ids, crate::presets::list(core).await.unwrap().into_iter().map(|p| p.id).collect::<Vec<_>>(), "once");

        // An event from before, opened now.
        let (_, made) = json_req(&services, "POST", crate::api::EVENTS_PATH, Some("alice"), Some(json!({
            "name": "Régi", "preset_id": "official_hungarian",
            "schema": { "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-11-21" } } }))).await;
        let id = made["id"].as_str().unwrap().to_owned();
        let old = crate::event::PresetRef { id: "official_hungarian".into(), name: "Egyfordulós verseny".into() };
        services.events.set_preset(&id, old, &Actor::system()).await.unwrap();
        let (_, shown) = json_req(&services, "GET", &format!("{}/{id}", crate::api::EVENTS_PATH), Some("alice"), None).await;
        assert_eq!(shown["preset"]["id"], "individual_one_round");
    }

    /// A collection is listed in the order it declares — classes by their place, then name —
    /// so every picker drawn from the list is in the organiser's order.
    #[tokio::test]
    async fn a_collection_is_listed_in_its_declared_order() {
        let (services, _dir) = services();
        let (_, created) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(json!({ "name": "Order", "schema": {
            "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" }
        }}))).await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let path = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        for (name, position) in [("B", json!(2)), ("A", json!(3)), ("C", json!(1)), ("D", serde_json::Value::Null)] {
            json_req(&services, "POST", &path, Some("alice"), Some(json!({ "name": name, "position": position }))).await;
        }
        let (_, listed) = json_req(&services, "GET", &path, Some("alice"), None).await;
        let names: Vec<&str> = listed.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["C", "B", "A", "D"], "by place, an unplaced one last");
    }

    /// A competition starts with its preset's slip, may edit it, and changing its preset moves a
    /// slip still as the old preset had it — never one somebody edited.
    #[tokio::test]
    async fn a_competition_starts_with_its_presets_slip_and_keeps_its_own_edits() {
        let (services, _dir) = services();
        let core = services.events.core_handle_ref();
        crate::presets::list(core).await.unwrap();
        let slip = |html: &str| crate::event::SlipTemplate { html: html.into(), doc: None };
        for (id, html) in [("individual_one_round", "<p>official</p>"), ("individual_promotional", "<p>popular</p>")] {
            let mut preset = crate::presets::get(core, id).await.unwrap().unwrap();
            preset.print_template = Some(slip(html));
            crate::presets::save(core, preset, &Actor::system()).await.unwrap();
        }
        let create = |name: &'static str| {
            json!({ "name": name, "preset_id": "official_hungarian", "schema": {
                "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" }
            }})
        };
        let (_, plain) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(create("Plain"))).await;
        assert_eq!(plain["print_template"]["html"], "<p>official</p>", "copied from the preset");
        let (_, edited) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(create("Edited"))).await;
        let edited_id = edited["id"].as_str().unwrap().to_owned();
        let (status, _) = json_req(&services, "PUT", &format!("{EVENTS_PATH}/{edited_id}/print-template"), Some("alice"),
            Some(json!({ "html": "<p>ours</p>" }))).await;
        assert_eq!(status, StatusCode::OK);

        for (id, expected) in [(plain["id"].as_str().unwrap().to_owned(), "<p>popular</p>"), (edited_id, "<p>ours</p>")] {
            let (_, saved) = json_req(&services, "PUT", &format!("{EVENTS_PATH}/{id}/settings"), Some("alice"),
                Some(json!({ "config": {}, "preset_id": "matrix" }))).await;
            assert_eq!(saved["print_template"]["html"], expected, "{saved}");
        }

        // DELETE puts it back on the format's template.
        let (_, cleared) = json_req(&services, "DELETE", &format!("{EVENTS_PATH}/{}/print-template", plain["id"].as_str().unwrap()),
            Some("alice"), None).await;
        assert!(cleared.get("print_template").is_none(), "{cleared}");
    }

    /// The cards the demo hands round live on the event, so every device rehearsing it draws
    /// from one list: trimmed, deduplicated, numbers only, and not for a viewer.
    #[tokio::test]
    async fn the_cards_that_go_round_are_kept_on_the_event() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let path = format!("{EVENTS_PATH}/{eid}/demo-cards");
        let (status, saved) = json_req(&services, "PUT", &path, Some("alice"), Some(json!([" 8001", "8002", "8001"]))).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["demo_cards"], json!(["8001", "8002"]));
        let (_, event) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(event["demo_cards"], json!(["8001", "8002"]), "read back by anybody opening it");

        let (status, _) = json_req(&services, "PUT", &path, Some("alice"), Some(json!(["80a1"]))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = json_req(&services, "PUT", &path, Some("mallory"), Some(json!(["1"]))).await;
        assert!(status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND, "{status}");

        let (_, cleared) = json_req(&services, "PUT", &path, Some("alice"), Some(json!([]))).await;
        assert!(cleared.get("demo_cards").is_none(), "{cleared}");
    }

    /// An invented read comes with the card behind it, and the station's decoder reads that
    /// card back as the same run — an SIAC in blocks, an SI5 as one image.
    #[test]
    fn an_invented_read_comes_with_a_card_that_reads_back_as_it() {
        use steel_si::card::plan::{Answer, Memory, next_step};
        let unhex = |h: &str| (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        for card in ["8123456", "881"] {
            let answer = with_card_memory(json!({ "readout": { "card_number": card, "punches": [
                { "control": "START", "timestamp": 36000 },
                { "control": "31", "timestamp": 36200 },
                { "control": "45", "timestamp": 36500 },
                { "control": "FINISH", "timestamp": 37000 },
            ]}}));
            let memory = &answer["memory"];
            let mut read = Memory {
                family: memory["family"].as_str().unwrap().to_owned(),
                number: memory["number"].as_u64().map(|n| n as u32),
                si5: memory["si5"].as_str().map(unhex),
                blocks: Vec::new(),
                unreadable: Vec::new(),
            };
            let decoded = loop {
                match next_step(&read).unwrap() {
                    Answer::Card(card) => break card,
                    Answer::Need(need) => {
                        for block in need {
                            // An invented card carries no battery block; a station would refuse it.
                            match memory["blocks"].as_array().unwrap().iter().find(|b| b["block"] == block) {
                                Some(data) => read.blocks.push((block, unhex(data["data"].as_str().unwrap()))),
                                None => read.unreadable.push(block),
                            }
                        }
                    }
                }
            };
            assert_eq!(decoded.number.to_string(), card);
            assert_eq!(decoded.start.unwrap().time_of_day, Some(36000));
            assert_eq!(decoded.finish.unwrap().time_of_day, Some(37000));
            assert_eq!(decoded.punches.iter().map(|p| (p.code, p.time_of_day)).collect::<Vec<_>>(), vec![(31, Some(36200)), (45, Some(36500))]);
        }
        let none = with_card_memory(json!({ "readout": { "card_number": "6100000", "punches": [] } }));
        assert!(none.get("memory").is_none(), "a tCard is not read");
    }

    /// One sync request carries an event to a browser and then only what changed: everything
    /// the first time, nothing when nothing moved, a written document as itself, a deleted
    /// one as its id.
    #[tokio::test]
    async fn a_sync_sends_everything_once_and_then_only_what_changed() {
        let (services, _dir) = services();
        let (_, created) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(json!({ "name": "Sync", "schema": {
            "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" }
        }}))).await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let sync = format!("{EVENTS_PATH}/{eid}/sync");
        let cats = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        for name in ["M21", "F21"] {
            json_req(&services, "POST", &cats, Some("alice"), Some(json!({ "name": name }))).await;
        }

        let (status, first) = json_req(&services, "POST", &sync, Some("alice"), Some(json!({}))).await;
        assert_eq!(status, StatusCode::OK, "{first}");
        assert_eq!(first["collections"]["categories"]["full"].as_array().unwrap().len(), 2);
        assert!(first["collections"]["stages"]["full"].is_array(), "every collection the first time");
        assert!(first["collections"]["@readouts"]["full"].is_array());
        assert!(first["event"]["id"].is_string() && first["plugins"].is_array() && first["readiness"].is_array());
        let cursors: serde_json::Map<String, serde_json::Value> = first["collections"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, change)| (name.clone(), change["cursor"].clone()))
            .collect();
        let tag = first["event_tag"].clone();
        assert!(first["master"].is_object(), "who runs the race, the first time: {first}");
        let master_tag = first["tags"]["master"].clone();
        let ask = |cursors: &serde_json::Map<String, serde_json::Value>| json!({ "cursors": cursors, "event_tag": tag, "master_tag": master_tag });

        let (_, quiet) = json_req(&services, "POST", &sync, Some("alice"), Some(ask(&cursors))).await;
        assert_eq!(quiet["collections"], json!({}), "nothing moved: {quiet}");
        assert!(quiet.get("master").is_none(), "and nobody took the race: {quiet}");
        assert!(quiet.get("event").is_none() && quiet.get("readiness").is_none());

        let (_, added) = json_req(&services, "POST", &cats, Some("alice"), Some(json!({ "name": "N10" }))).await;
        let added_id = added["id"].as_str().unwrap().to_owned();
        let (_, moved) = json_req(&services, "POST", &sync, Some("alice"), Some(ask(&cursors))).await;
        let change = &moved["collections"]["categories"];
        assert!(change.get("full").is_none(), "a delta, not the collection: {moved}");
        // The new one, and at most the one written at the cursor's own instant.
        let upserts = change["upserts"].as_array().unwrap();
        assert!(upserts.iter().any(|c| c["name"] == "N10") && upserts.len() <= 2, "{moved}");
        assert_eq!(moved["collections"].as_object().unwrap().len(), 1, "only what moved");
        assert!(moved["readiness"].is_array());

        let mut cursors = cursors;
        cursors.insert("categories".into(), change["cursor"].clone());
        json_req(&services, "DELETE", &format!("{cats}/{added_id}"), Some("alice"), None).await;
        let (_, gone) = json_req(&services, "POST", &sync, Some("alice"), Some(ask(&cursors))).await;
        assert_eq!(gone["collections"]["categories"]["deletes"], json!([added_id]), "{gone}");
    }

    /// The twenty-first race somebody makes in an hour is refused, and nobody else's is.
    #[tokio::test]
    async fn so_many_races_an_hour_and_no_more() {
        crate::rate_limit::enforced(async {
            let (services, _dir) = services();
            let make = |who: &'static str, n: usize| {
                let services = services.clone();
                async move { json_req(&services, "POST", EVENTS_PATH, Some(who), Some(json!({ "name": format!("Race {n}"), "schema": {
                    "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" }
                }}))).await.0 }
            };
            for n in 0..20 {
                assert_eq!(make("hoarder", n).await, StatusCode::CREATED, "race {n}");
            }
            assert_eq!(make("hoarder", 20).await, StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(make("somebody-else", 0).await, StatusCode::CREATED);
        })
        .await;
    }

    /// A delta longer than one step back through the time index still carries every change.
    #[tokio::test]
    async fn a_long_delta_carries_every_change() {
        let (services, _dir) = services();
        let (_, created) = json_req(&services, "POST", EVENTS_PATH, Some("alice"), Some(json!({ "name": "Long", "schema": {
            "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" }
        }}))).await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let sync = format!("{EVENTS_PATH}/{eid}/sync");
        let cats = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        json_req(&services, "POST", &cats, Some("alice"), Some(json!({ "name": "First" }))).await;
        let (_, first) = json_req(&services, "POST", &sync, Some("alice"), Some(json!({}))).await;
        let cursors: serde_json::Map<String, serde_json::Value> = first["collections"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, change)| (name.clone(), change["cursor"].clone()))
            .collect();
        for n in 0..300 {
            json_req(&services, "POST", &cats, Some("alice"), Some(json!({ "name": format!("C{n}") }))).await;
        }
        let (_, moved) = json_req(&services, "POST", &sync, Some("alice"), Some(json!({ "cursors": cursors, "event_tag": first["event_tag"] }))).await;
        let change = &moved["collections"]["categories"];
        assert!(change.get("full").is_none(), "still a delta");
        // Every new one, and — as always — whatever was written within the overlap before the
        // cursor (here the first category).
        let names: std::collections::HashSet<String> =
            change["upserts"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_owned()).collect();
        assert!((0..300).all(|n| names.contains(&format!("C{n}"))), "every one of the three hundred");
        assert!(names.len() <= 301);
    }

    /// Turning the register off is confirmed first, then every lookup on the event stops.
    #[tokio::test]
    async fn turning_the_register_off_is_confirmed_and_then_holds() {
        let (services, _dir) = services();
        let (_, schemas) = json_req(&services, "GET", EVENT_SCHEMAS_PATH, Some("alice"), None).await;
        let field = schemas
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "individual")
            .and_then(|s| s["config"].as_array().unwrap().iter().find(|f| f["key"] == "registers"))
            .cloned()
            .expect("the individual competition asks which registers");
        assert_eq!(field["kind"], "registers");
        assert_eq!(field["options"][0]["value"], "MTFSZ");
        assert_eq!(field["default"], json!(["MTFSZ"]));

        let (_, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Club night", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15" }
            }})),
        )
        .await;
        let eid = created["id"].as_str().unwrap().to_owned();
        assert_eq!(created["registers"], json!(["MTFSZ"]), "unanswered is every register");

        let path = format!("{EVENTS_PATH}/{eid}/settings");
        let off = json!({ "config": { "registers": "" } });
        let (_, check) = json_req(&services, "POST", &format!("{path}/check"), Some("alice"), Some(off.clone())).await;
        assert_eq!(check["consequences"][0]["key"], "registers", "{check}");
        assert_eq!(check["consequences"][0]["values"]["sources"], "MTFSZ");
        let (status, _) = json_req(&services, "PUT", &path, Some("alice"), Some(off)).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, saved) = json_req(
            &services,
            "PUT",
            &path,
            Some("alice"),
            Some(json!({ "config": { "registers": "" }, "confirmed": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["registers"], json!([]));
        assert_eq!(saved["schema"]["config"]["registers"], json!([]));

        // And back on: nothing to confirm.
        let (status, saved) =
            json_req(&services, "PUT", &path, Some("alice"), Some(json!({ "config": { "registers": "MTFSZ" } }))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(saved["registers"], json!(["MTFSZ"]));
    }

    /// An event made before 0.8.3, opened: its undated round is given the date it was run on,
    /// and the event records the migration and its new version.
    #[tokio::test]
    async fn opening_an_old_event_migrates_it_and_records_it() {
        let (services, _dir) = services();
        let (_, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Old", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15" }
            }})),
        )
        .await;
        let eid = created["id"].as_str().unwrap().to_owned();
        let round = undated_old_event(&services, &eid, Some("2026-08-15")).await;

        let (_, opened) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(opened["migrated_version"], "0.8.6", "the newest migration's version, {opened}");
        assert_eq!(opened["migrations"][0]["id"], "v0_8_3_dates_on_rounds");
        assert_eq!(opened["migrations"][1]["id"], "v0_8_6_every_event_has_a_preset");
        assert_eq!(opened["preset"]["id"], "empty");
        assert_eq!(opened["migrations"][0]["by"], "");
        assert_eq!(opened["days"], json!({ "first": "2026-08-15", "last": "2026-08-16" }));
        assert!(opened.get("migration_blocked").is_none());
        let ns = crate::format_host::data_namespace(opened["slug"].as_str().unwrap(), "multiday", "stages");
        let dated: serde_json::Value = services.events.core().get(&ns, &round).await.unwrap().unwrap();
        assert_eq!(dated["date"], "2026-08-16", "day two of a race on the 15th");

        // Once is enough: opening it again runs nothing.
        let (_, again) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(again["migrations"].as_array().unwrap().len(), 2);
    }

    /// A round nobody can date blocks the migration: nothing is written, and the event says why.
    #[tokio::test]
    async fn a_migration_that_needs_a_person_waits_for_one() {
        let (services, _dir) = services();
        let (_, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Older", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15" }
            }})),
        )
        .await;
        let eid = created["id"].as_str().unwrap().to_owned();
        undated_old_event(&services, &eid, None).await;

        let (_, opened) = json_req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert!(opened.get("migrated_version").is_none(), "{opened}");
        assert_eq!(opened["migration_blocked"][0]["id"], "v0_8_3_dates_on_rounds");
        assert!(opened["migration_blocked"][0]["reasons"][0].as_str().unwrap().contains("Day 2"));
    }

    /// Turns a fresh event into one stored before 0.8.3: no version, the race date in its
    /// config (or none), and a second round with no date. Returns that round's id.
    async fn undated_old_event(services: &Arc<Services>, eid: &str, race_date: Option<&str>) -> String {
        let mut event = services.events.get(eid).await.unwrap().unwrap();
        event.created_version = None;
        event.preset = None;
        if let (Some(date), Some(schema)) = (race_date, event.schema.as_mut()) {
            schema.config["start_date"] = json!(date);
        }
        services.events.import(event, &Actor::system()).await.unwrap();
        let (_, round) = json_req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/stages"),
            Some("alice"),
            Some(json!({ "name": "Day 2", "day": 2 })),
        )
        .await;
        round["id"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn the_stored_config_reaches_the_plugin_on_every_call() {
        let (services, _dir) = services();

        // A mass start, which is a start line with a zero interval — it used to be a schema
        // of its own, answered before the event existed.
        let (status, created) = json_req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({ "name": "Gun Start", "schema": {
                "plugin_id": "multiday", "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "zero_time": "11:30" }
            }})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let eid = created["id"].as_str().unwrap().to_owned();

        // One round. A single race is a series with one of them, so there is still a round
        // for the start list and the export to be *of*.
        let (_, stage) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/stages"),
            Some("alice"),
            // The round carries the zero time now, which is what the export reads.
            Some(json!({ "name": "Race", "day": 1, "date": "2026-08-15", "zero_time": "11:30" })),
        )
        .await;
        let round = stage["id"].as_str().unwrap().to_owned();

        let (_, category) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        let cat = category["id"].as_str().unwrap().to_owned();

        // The start line everybody leaves from together.
        json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/start_rows"),
            Some("alice"),
            Some(json!({
                "name": "Mass start", "stage_id": round, "category_ids": [cat],
                "offset_minutes": 0, "interval_minutes": 0
            })),
        )
        .await;

        for name in ["Runner A", "Runner B"] {
            json_req(
                &services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
                Some("alice"),
                Some(json!({ "name": name, "category_id": cat })),
            )
            .await;
        }

        let (status, entries) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/call/generate_stage_start_list"),
            Some("alice"),
            Some(json!({ "stage_id": round })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{entries}");
        let entries = drawn_rows(&entries);
        assert_eq!(entries.len(), 2);
        // Everyone leaves together, and the list says that is what it is.
        assert!(entries.iter().all(|e| e["start_minute"] == 0));
        assert!(entries.iter().all(|e| e["method"] == "mass"));

        // The plugin computed the list; storing it is the caller's job, exactly as it is
        // in the UI. The export below reads what was stored.
        for entry in entries {
            json_req(
                &services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/start_list"),
                Some("alice"),
                Some(entry.clone()),
            )
            .await;
        }

        // And the config is what an export reads its times from.
        let (status, xml) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/call/export_start_list"),
            Some("alice"),
            Some(json!({ "stage_id": round })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{xml}");
        let xml = xml.as_str().unwrap();
        assert!(
            xml.contains("<StartTime>2026-08-15T11:30:00+02:00</StartTime>"),
            "the date and the zero time come from the round: {xml}"
        );
        let parsed = crate::iof::parse(xml).unwrap();
        assert_eq!(parsed.kind, Some(crate::iof::IofListKind::StartList));
        assert_eq!(parsed.classes[0].people.len(), 2);
    }

    #[tokio::test]
    async fn a_second_entry_list_updates_the_people_already_entered() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday");
        let (_, class) = json_req(
            &services,
            "POST",
            &format!("{base}/data/categories"),
            Some("alice"),
            Some(json!({ "name": "N21" })),
        )
        .await;
        // Entered by hand: the card the file will carry, a club spelled differently, and a
        // status the desk set — which the file has no say over.
        let (status, anna) = json_req(
            &services,
            "POST",
            &format!("{base}/data/competitors"),
            Some("alice"),
            Some(json!({ "last_name": "Kovács", "first_name": "Anna", "club": "DSE",
                         "si_card": "8012345", "category_id": class["id"], "status": "DNS" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "got {anna}");

        let xml = r#"<EntryList iofVersion="3.0">
  <PersonEntry>
    <Person sex="F"><Id>77</Id><Name><Family>Kovács</Family><Given>Anna</Given></Name>
      <BirthDate>1990-05-01</BirthDate></Person>
    <Organisation><Name>Dornyay SE</Name></Organisation>
    <ControlCard>8012345</ControlCard>
    <Class><Name>N21</Name></Class>
  </PersonEntry>
  <PersonEntry>
    <Person sex="M"><Name><Family>Nagy</Family><Given>Béla</Given></Name></Person>
    <ControlCard>8099999</ControlCard>
    <Class><Name>F21</Name></Class>
  </PersonEntry>
</EntryList>"#;
        let (status, plan) = json_req(
            &services,
            "POST",
            &format!("{base}/call/import_entries"),
            Some("alice"),
            Some(json!({ "xml": xml })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {plan}");
        // Béla is new, and so is his class; Anna is the one already here.
        assert_eq!(plan["categories"], json!([{ "name": "F21" }]));
        assert_eq!(plan["create"].as_array().unwrap().len(), 1);
        assert_eq!(plan["create"][0]["last_name"], "Nagy");
        let update = plan["update"].as_array().unwrap();
        assert_eq!(update.len(), 1, "got {plan}");
        assert_eq!(update[0]["id"], anna["id"]);
        let changes = &update[0]["changes"];
        assert_eq!(changes["club"], "Dornyay SE");
        assert_eq!(changes["sex"], "F");
        assert_eq!(changes["birth_year"], 1990);
        assert_eq!(changes["person_id"], "77");
        assert!(changes.get("status").is_none(), "the desk's DNS stands; got {changes}");
        assert!(update[0].get("category_name").is_none(), "same class");
    }

    #[tokio::test]
    async fn an_iof_entry_list_imports_into_categories_and_competitors() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;

        let xml = r#"<EntryList iofVersion="3.0">
  <PersonEntry>
    <Person><Name><Family>Kovács</Family><Given>Anna</Given></Name></Person>
    <Organisation><Name>Dornyay SE</Name></Organisation>
    <ControlCard>8012345</ControlCard>
    <Class><Name>W21</Name></Class>
  </PersonEntry>
  <PersonEntry>
    <Person><Name><Family>Nagy</Family><Given>Béla</Given></Name></Person>
    <Class><Name>M21</Name></Class>
  </PersonEntry>
  <PersonEntry>
    <Id>272419</Id>
    <Person sex="M"><Id>1140118SD</Id>
      <Name><Family>Szilágyi</Family><Given>Dániel</Given></Name>
      <BirthDate>2014-01-18</BirthDate>
      <Contact type="EmailAddress">someone@example.com</Contact>
    </Person>
    <Organisation><Id>10289</Id><Name>Törekvés Sport Egyesület</Name></Organisation>
    <ControlCard>8070317</ControlCard>
    <Class><Id>21216</Id><Name>F12C</Name><ShortName>F12C</ShortName></Class>
    <AssignedFee>
      <Fee><Name>Nevezési díj / entry fee</Name><Amount currency="HUF">1800</Amount></Fee>
      <Id>21216</Id><Name>F12C</Name>
    </AssignedFee>
  </PersonEntry>
</EntryList>"#;

        let (status, plan) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/call/import_entries"),
            Some("alice"),
            Some(json!({ "xml": xml })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let categories = plan["categories"].as_array().unwrap();
        assert_eq!(categories.len(), 3);
        let competitors = plan["create"].as_array().unwrap();
        assert_eq!(competitors[0]["last_name"], "Kovács");
        assert_eq!(competitors[0]["first_name"], "Anna");
        assert_eq!(competitors[0]["club"], "Dornyay SE");
        assert_eq!(competitors[0]["si_card"], "8012345");
        assert_eq!(competitors[0]["category_name"], "W21");
        // A runner entered without a card still imports.
        assert_eq!(competitors[1]["si_card"], "");
        // e-nevezés writes the gender and the whole birth date; an entry keeps the year, and
        // the fee's copy of the class name is not read as a second class.
        let daniel = &competitors[2];
        assert_eq!(daniel["category_name"], "F12C", "got {plan}");
        assert_eq!(daniel["sex"], "M");
        assert_eq!(daniel["birth_year"], 2014);
        assert_eq!(daniel["club"], "Törekvés Sport Egyesület");
        assert_eq!(daniel["person_id"], "1140118SD");
        assert_eq!(competitors[0]["sex"], "");
        assert!(competitors[0]["birth_year"].is_null());
        // The email is kept, for the lists that go back out; nobody else's contact is.
        let emails: Vec<&str> =
            competitors.iter().filter_map(|c| c["email"].as_str()).filter(|e| !e.is_empty()).collect();
        assert_eq!(emails, vec!["someone@example.com"], "got {plan}");


        // Nothing was stored: the plugin is pure, so importing returns a plan and the
        // caller writes it through the ordinary data routes.
        let (_, stored) = json_req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert!(stored.as_array().unwrap().is_empty());

        // Malformed XML is a bad request, not a server error.
        let (status, _) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/call/import_entries"),
            Some("alice"),
            Some(json!({ "xml": "<CourseData/>" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// A race with two priced classes and four entries: one on the full fee, one
    /// discounted, one who has paid, and one in the class nobody has priced yet.
    async fn priced_event(services: &Arc<Services>) -> (String, String) {
        let (_, event) = json_req(
            services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Mikro",
                "schema": {
                    "plugin_id": "multiday",
                    "schema_id": "individual",
                    "config": { "start_date": "2026-08-15" },
                },
            })),
        )
        .await;
        let eid = event["id"].as_str().unwrap().to_owned();
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");

        let mut classes = Vec::new();
        for body in [
            json!({ "name": "Férfi felnőtt", "fee_full": 2200, "fee_discounted": 1500 }),
            json!({ "name": "Gyerek" }),
        ] {
            let (status, made) = json_req(services, "POST", &format!("{base}/categories"), Some("alice"), Some(body)).await;
            assert_eq!(status, StatusCode::CREATED, "seeding a class: {made}");
            classes.push(made["id"].as_str().unwrap().to_owned());
        }

        for body in [
            json!({ "last_name": "Kovács", "first_name": "Anna", "category_id": classes[0] }),
            json!({
                "last_name": "Nagy", "first_name": "Béla", "category_id": classes[0],
                "discounted": true,
            }),
            json!({
                "last_name": "Szabó", "first_name": "Dóra", "category_id": classes[0],
                "paid": true,
            }),
            json!({ "last_name": "Tóth", "first_name": "Cili", "category_id": classes[1] }),
        ] {
            let (status, made) = json_req(services, "POST", &format!("{base}/competitors"), Some("alice"), Some(body)).await;
            assert_eq!(status, StatusCode::CREATED, "seeding an entry: {made}");
        }
        (eid, classes.remove(0))
    }

    /// **What an entry still owes is read off its class as the page is answered.** The full
    /// fee by default, the discounted one where the entry says so, nothing once it is paid,
    /// and nothing in a class nobody has priced — the last two drawn the same way, as a
    /// dash, because in both cases there is no money to ask anybody for.
    #[tokio::test]
    async fn the_fee_due_is_looked_up_from_the_class_and_the_discount_tick() {
        let (services, _dir) = services();
        let (eid, _) = priced_event(&services).await;

        let (status, page) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/query"),
            Some("alice"),
            Some(json!({ "sort": [{ "field": "last_name", "dir": "asc" }] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let rows = page["rows"].as_array().unwrap();

        assert_eq!(rows[0]["last_name"], "Kovács");
        assert_eq!(rows[0]["fee_due"], json!(2200), "the full fee, by default");
        assert_eq!(rows[1]["last_name"], "Nagy");
        assert_eq!(rows[1]["fee_due"], json!(1500), "the discounted one, because they ticked it");
        assert_eq!(rows[2]["last_name"], "Szabó");
        assert_eq!(
            rows[2]["fee_due"],
            serde_json::Value::Null,
            "paid, so there is nothing left to ask them for — not a 0, which reads as a \
             class that costs nothing and sorts in among the prices"
        );
        assert_eq!(rows[3]["last_name"], "Tóth");
        assert_eq!(
            rows[3]["fee_due"],
            serde_json::Value::Null,
            "a class with no price owes nothing yet"
        );

        // And it sorts as a number, like any column the server fills in — `2200` above
        // `1500` rather than below it, which a text sort gets the other way round. The
        // unpriced entry leads a descending sort because a blank sorts last ascending and
        // the whole order is reversed; that is the grid's rule for every column and not
        // something a computed one gets to differ on.
        let (_, page) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/query"),
            Some("alice"),
            Some(json!({ "sort": [{ "field": "fee_due", "dir": "desc" }] })),
        )
        .await;
        let fees: Vec<&serde_json::Value> =
            page["rows"].as_array().unwrap().iter().map(|r| &r["fee_due"]).collect();
        let blank = &serde_json::Value::Null;
        assert_eq!(fees, vec![blank, blank, &json!(2200), &json!(1500)]);
    }

    /// **A looked-up fee is never stored.** The grid hands the whole row to the editor and
    /// the editor saves the whole row, so without stripping it the number would be written
    /// onto the entry and frozen there — still reading 2200 after the class was corrected to
    /// 2500, on a document whose whole point is that it does not hold a price.
    #[tokio::test]
    async fn a_computed_fee_that_comes_back_in_a_save_is_not_written() {
        let (services, _dir) = services();
        let (eid, class) = priced_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");

        let (_, page) = json_req(
            &services,
            "POST",
            &format!("{base}/competitors/query"),
            Some("alice"),
            Some(json!({ "sort": [{ "field": "last_name", "dir": "asc" }] })),
        )
        .await;
        let row = page["rows"][0].clone();
        assert_eq!(row["fee_due"], json!(2200));
        let id = row["id"].as_str().unwrap().to_owned();

        // Saved back exactly as it was read, which is what an editor does.
        let (status, _) = json_req(
            &services,
            "PUT",
            &format!("{base}/competitors/{id}"),
            Some("alice"),
            Some(row),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (_, stored) = json_req(
            &services,
            "GET",
            &format!("{base}/competitors/{id}"),
            Some("alice"),
            None,
        )
        .await;
        assert!(stored.get("fee_due").is_none(), "the entry holds no price: {stored}");

        // The proof it matters: the class's price changes and the entry follows it.
        json_req(
            &services,
            "PATCH",
            &format!("{base}/categories/{class}"),
            Some("alice"),
            Some(json!({ "field": "fee_full", "value": 2500 })),
        )
        .await;
        let (_, page) = json_req(
            &services,
            "POST",
            &format!("{base}/competitors/query"),
            Some("alice"),
            Some(json!({ "sort": [{ "field": "last_name", "dir": "asc" }] })),
        )
        .await;
        assert_eq!(page["rows"][0]["fee_due"], json!(2500), "the new price, not the saved one");
    }

    /// **Ticking "paid" empties the money.** The column is what is left to collect, so a
    /// settled entry shows nothing rather than a number somebody at the desk has to check a
    /// second column beside before they know whether to ask for it — and what remains adds
    /// up to the outstanding total on its own.
    #[tokio::test]
    async fn paying_empties_what_the_entry_owes() {
        let (services, _dir) = services();
        let (eid, _) = priced_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data");

        /// Every entry by name, and what the fee column adds up to across them.
        async fn owed(
            services: &Arc<Services>,
            base: &str,
        ) -> (Vec<serde_json::Value>, i64) {
            let (_, page) = json_req(
                services,
                "POST",
                &format!("{base}/competitors/query"),
                Some("alice"),
                Some(json!({ "sort": [{ "field": "last_name", "dir": "asc" }] })),
            )
            .await;
            let rows = page["rows"].as_array().unwrap().clone();
            let total: i64 = rows.iter().filter_map(|r| r["fee_due"].as_i64()).sum();
            (rows, total)
        }

        let (rows, total) = owed(&services, &base).await;
        assert_eq!(total, 3700, "2200 from Kovács and 1500 from Nagy, and nothing else");
        let anna = rows[0]["id"].as_str().unwrap().to_owned();
        assert_eq!(rows[0]["fee_due"], json!(2200));

        // The desk takes her money.
        let (status, _) = json_req(
            &services,
            "PATCH",
            &format!("{base}/competitors/{anna}"),
            Some("alice"),
            Some(json!({ "field": "paid", "value": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (rows, total) = owed(&services, &base).await;
        assert_eq!(rows[0]["fee_due"], serde_json::Value::Null, "nothing left to ask for");
        assert_eq!(rows[0]["paid"], json!(true), "and the tick says why");
        assert_eq!(total, 1500, "what is still to collect, which is the whole point");
    }

    /// The tick list on a computed column's heading is the same tick list as any other's.
    /// It read empty before the values route filled these in, which looks like a broken
    /// filter rather than an absent field.
    #[tokio::test]
    async fn a_looked_up_column_offers_its_values_to_the_filter() {
        let (services, _dir) = services();
        let (eid, _) = priced_event(&services).await;

        let (status, body) = json_req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/values"),
            Some("alice"),
            Some(json!({ "field": "fee_due" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let values = body["values"].as_array().unwrap();
        // Text, like every other column's tick list: the route answers what to *show* on a
        // box, and a number formats to one string.
        let seen: Vec<&str> = values.iter().filter_map(|v| v["value"].as_str()).collect();
        assert!(seen.contains(&"2200"), "the full fee is offered: {values:?}");
        assert!(seen.contains(&"1500"), "and the discounted one: {values:?}");
        // The unpriced class is a box of its own — "no fee set" is as much a thing to tick
        // as a price is.
        assert!(seen.contains(&""), "and the class nobody priced: {values:?}");
    }

    #[tokio::test]
    async fn undeclared_collections_and_functions_do_not_exist() {
        let (services, _dir) = services();
        let eid = ready_event(&services).await;
        let base = format!("{EVENTS_PATH}/{eid}/plugins/multiday");

        // A collection the manifest never declared has no policy, so it has no route.
        assert_eq!(
            json_req(&services, "GET", &format!("{base}/data/secrets"), Some("alice"), None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            json_req(&services, "POST", &format!("{base}/call/rm_rf"), Some("alice"), Some(json!({})))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }
}
