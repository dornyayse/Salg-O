//! SI card readouts over HTTP.
//!
//! steel_app reads cards from real hardware at the finish and syncs them here, so the
//! cloud server never talks to a station itself — it receives what a desktop already
//! decoded. Ingest is gated on [`Role::can_record`](crate::Role::can_record), which is
//! exactly the tier this predicate was defined for: a timekeeper may record times
//! without being able to edit the event.
//!
//! Upserts are idempotent by readout id, so a desktop that re-syncs after a dropped
//! connection produces no duplicates.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::EVENTS_PATH;
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::readout::SiReadout;
use crate::services::Services;

/// Body of a sync: a batch of readouts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReadoutsRequest {
    pub readouts: Vec<SiReadout>,
}

/// What a sync did.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReadoutsResponse {
    pub stored: usize,
    /// Kept by this machine for whoever writes the race next, because it is changing hands
    /// or has gone back from here (`held_reads`). Not lost, and not to be sent again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub held: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Mount **before** [`attach_auth`](crate::http::attach_auth).
pub fn attach_readouts(router: Router, services: Arc<Services>) -> Router {
    let readouts = Router::new()
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts"),
            get(list_readouts).post(sync_readouts),
        )
        // One page of the card reads, sifted on the server. The same engine the plugin
        // collections use; the columns are declared here because a card read belongs to
        // the event rather than to any plugin.
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/query"),
            post(query_readouts),
        )
        // The cards read most recently — the same question the plugin collections answer
        // from their own change trail, for the one collection the host owns.
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/recent"),
            post(recent_readouts),
        )
        // How many cards have been read, for the number in the rail: counted from the
        // store, without the format annotating every read the way a page of the grid does.
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/count"),
            get(count_readouts),
        )
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/values"),
            post(readout_values),
        )
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/{{rid}}"),
            axum::routing::delete(delete_readout),
        )
        // Whose run a card is, when the number on it is not the answer.
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/{{rid}}/assign"),
            post(assign_readout),
        )
        // Which of two reads of one card in one round is the run.
        // A start or finish given by hand.
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/{{rid}}/punch"),
            post(punch_readout),
        )
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/{{rid}}/in-results"),
            post(decide_readout),
        )
        // An SI5 read put in the wrong half of the day, moved twelve hours by hand.
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/readouts/{{rid}}/half-day"),
            post(shift_readout),
        )
        .with_state(services);
    router.merge(readouts)
}

async fn list_readouts(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Vec<SiReadout>>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    Ok(Json(crate::snapshot::reads_of(&services, &event).await?.1.typed.iter().map(|read| (**read).clone()).collect()))
}

/// `GET /api/events/{eid}/readouts/count` — `{ "total": n }`.
async fn count_readouts(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    // Counted in the store's index: no read is fetched to say how many there are.
    let ns = crate::readout::SiReadoutStore::namespace(&event.slug);
    let total = services.events.core().count(&ns, "").await?;
    Ok(Json(serde_json::json!({ "total": total })))
}

/// The columns a grid of card reads has.
///
/// In Rust rather than a manifest because readouts are the host's: every event has them,
/// whatever format it runs, and a plugin declaring them would mean five declarations of
/// one thing. `punches` is deliberately absent — a card's punches are a list, not a cell,
/// and they belong in the detail view the row opens.
fn readout_columns(event: &crate::event::Event) -> Vec<steel_formats::ColumnSpec> {
    let mut columns: Vec<steel_formats::ColumnSpec> = serde_json::from_value(serde_json::json!([
        { "field": "card_number", "label": "Card", "kind": "text",
          "sortable": true, "filterable": true, "searchable": true, "priority": 2 },
        { "field": "stage_id", "label": "Stage", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "priority": 3 },
        // How many punches is a number that answers nothing on its own: a card either
        // matches its course or does not, and that is what the row says. Available in the
        // column chooser for somebody looking at a card that makes no sense.
        { "field": "punch_count", "label": "Punches", "kind": "number",
          "sortable": true, "default_hidden": true, "priority": 2 },
        { "field": "started_at", "label": "Start", "kind": "clock", "sortable": true,
          "priority": 4 },
        { "field": "finished_at", "label": "Finish", "kind": "clock", "sortable": true,
          "priority": 4 }
    ]))
    .expect("the readout columns are a literal and always parse");
    // And whatever the event's own format adds — whose card that was, what class, what the
    // run came to. The host cannot answer any of it, so the columns are the format's.
    //
    // **Before the card number**, because a grid renders its columns in the order they are
    // declared and that order is the reading order: the finish reads "who, and how did it
    // go", and the number is how the card was found, not what anybody looks for. The
    // mechanical facts of the read — the card, which round it was stamped with, how many
    // punches, when it started and finished — come after, which is also what decides what a
    // phone shows under the name.
    if let Some(format) = crate::format_host::of_event(event) {
        let extra = format.readout_columns();
        if !extra.is_empty() {
            columns.splice(0..0, extra.iter().cloned());
        }
    }
    columns
}

/// `POST /api/events/{eid}/readouts/query` — one page of the card reads.
///
/// The stored readout is flattened first: a grid sorts and filters on cells, and
/// `punches` is a list. `punch_count`, `started_at` and `finished_at` are derived here so
/// that "which cards have no finish" is a filter rather than something to eyeball.
async fn query_readouts(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(query): Json<ReadoutQuery>,
) -> ApiResult<Json<crate::grid_query::GridPage>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    // A grid that sorts and groups takes the rows as its own: a copy, on the route for it.
    let rows: Vec<serde_json::Value> = readout_rows(&services, &event).await?.iter().map(|row| (**row).clone()).collect();
    let mut page = crate::grid_query::run(rows, &readout_columns(&event), &query.grid)?;
    // **The detail of the page's own rows, made when asked for**: the punches and the legs of
    // the few reads of one card, not kept on every read of the race.
    if query.full
        && let Some(format) = crate::format_host::of_event(&event)
    {
        let snapshot = crate::snapshot::of(&services, &event, format).await?;
        let listed: Vec<&serde_json::Value> = page.rows.iter().collect();
        let full = snapshot.rows_in_full(&event, &listed).await;
        let by_id: std::collections::HashMap<&str, &serde_json::Value> =
            full.iter().filter_map(|row| Some((row.get("id")?.as_str()?, row))).collect();
        page.rows = page.rows.iter().map(|row| row.get("id").and_then(|id| id.as_str()).and_then(|id| by_id.get(id)).map_or_else(|| row.clone(), |full| (*full).clone())).collect();
    }
    // No format to read them: the reads as they are, punches and all.
    if query.full && crate::format_host::of_event(&event).is_none() {
        let reads = services.readouts.list(&event.slug).await?;
        for row in &mut page.rows {
            let id = row.get("id").and_then(|id| id.as_str()).map(str::to_owned);
            if let Some(read) = id.and_then(|id| reads.iter().find(|read| read.id == id)) {
                *row = row_of(read);
            }
        }
    }
    Ok(Json(page))
}

/// A page of the card reads, and whether each row should carry what only one read's detail
/// needs.
#[derive(Deserialize)]
struct ReadoutQuery {
    #[serde(flatten)]
    grid: crate::grid_query::GridQuery,
    /// The punches and the splits. Off for a grid, which shows neither; on for the few rows
    /// of one card that a slip or a punch list is made from.
    #[serde(default)]
    full: bool,
}

/// Fields a grid never shows and a row of one read needs: the card's punches, and the legs the
/// format worked out from them. Most of a row's size.
pub(crate) const DETAIL_FIELDS: [&str; 2] = ["punches", "splits"];

/// `POST /api/events/{eid}/readouts/recent` — the cards read most recently.
async fn recent_readouts(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(query): Json<crate::plugin_http::RecentQuery>,
) -> ApiResult<Json<crate::grid_query::GridPage>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    // Shared with every other desk asking, and never copied: only the page's rows are.
    let listed = readout_rows(&services, &event).await?;
    let columns = readout_columns(&event);
    let rows = crate::grid_query::narrow_borrowed(listed.iter().map(|row| &**row), &columns, query.q.as_deref(), &query.filters)?;
    let newest = match crate::format_host::of_event(&event) {
        Some(format) => crate::snapshot::of(&services, &event, format).await?.newest_reads(&services, &event).await?,
        None => {
            let ns = crate::readout::SiReadoutStore::namespace(&event.slug);
            Arc::new(crate::grid_query::newest_by_document(
                services.events.core().keys_by_prefix(&ns, "_change:").await?,
            ))
        }
    };
    Ok(Json(crate::grid_query::recent_borrowed(
        rows,
        &columns,
        &newest,
        query.page,
        query.size.unwrap_or(crate::grid_query::DEFAULT_SIZE),
    )))
}

/// `POST /api/events/{eid}/readouts/values` — what one column of the card reads holds.
async fn readout_values(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(query): Json<crate::plugin_http::ValuesQuery>,
) -> ApiResult<Json<crate::plugin_http::ValuesResponse>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    let columns = readout_columns(&event);
    let column = columns
        .iter()
        .find(|c| c.field == query.field)
        .ok_or(ApiError::NotFound)?;
    if !column.filterable && !column.suggest {
        return Err(ApiError::BadRequest(format!(
            "{} does not offer its values",
            column.label
        )));
    }
    let rows: Vec<serde_json::Value> = readout_rows(&services, &event).await?.iter().map(|row| (**row).clone()).collect();
    Ok(Json(crate::plugin_http::ValuesResponse {
        values: crate::grid_query::distinct_values(
            &rows,
            &query.field,
            crate::grid_query::MAX_VALUES,
        ),
    }))
}

/// The card reads as grid rows, with the format's reading of each.
///
/// Every row, not the page: the format's columns filter and sort like any other, and a grid
/// cannot filter on a value computed only for the rows that survived the filter. Worked out
/// once per change of the event and shared by every caller — see `crate::snapshot`.
async fn readout_rows(
    services: &Services,
    event: &crate::event::Event,
) -> ApiResult<crate::snapshot::Rows> {
    match crate::format_host::of_event(event) {
        Some(format) => Ok(crate::snapshot::of(services, event, format).await?.read_rows(event).await),
        // No format to read them: the reads as they are.
        None => Ok(Arc::new(
            services.readouts.list(&event.slug).await?.iter().map(|read| Arc::new(steel_formats::without(row_of(read), &DETAIL_FIELDS))).collect(),
        )),
    }
}

/// One card read as a grid row, before the format has said what it means.
pub(crate) fn row_of(readout: &SiReadout) -> serde_json::Value {
    // The run, with a start or finish given by hand in place of the card's — the times the
    // round is worked out from. Which were given by hand rides along (`added_punches`).
    let readout = &readout.as_run();
    let punch_at = |code: &str| {
        readout
            .punches
            .iter()
            .find(|p| p.control == code)
            .map(|p| p.timestamp)
    };
    serde_json::json!({
        "id": readout.id,
        "card_number": readout.card_number,
        "stage_id": readout.stage_id,
        // Carried without a column of its own: it is an id, which is not a thing to
        // show anybody, and the format turns it into a name in the `competitor`
        // column. It has to be *on the row* all the same — the format reads it to
        // decide whose run this is, and the screen reads it to know who a picker
        // should open on.
        "competitor_id": readout.competitor_id,
        // The two the format needs to settle which of a card's reads is the run:
        // when this one arrived, and whether anybody has said. Carried without
        // columns of their own — one is an instant nobody reads off a grid, and the
        // other is a decision the format turns into a word in `result`.
        "read_at": readout.read_at,
        "in_results": readout.in_results,
        "punch_count": readout.punches.len(),
        "started_at": punch_at("START"),
        "finished_at": punch_at("FINISH"),
        // For the detail view and the slip, and dropped from a grid's page — see
        // `DETAIL_FIELDS`.
        "punches": readout.punches,
        "added_punches": readout.added_punches,
    })
}

/// `POST /api/events/{eid}/readouts` — bulk upsert from a desktop sync.
async fn sync_readouts(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path(eid): Path<String>,
    Json(body): Json<SyncReadoutsRequest>,
) -> ApiResult<Json<SyncReadoutsResponse>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    // The finish can be closed — between rounds, or when the day is over. Refused rather
    // than quietly dropped, because the machine at the finish has to be able to tell "we
    // are not taking cards" from "the card did not read".
    if !event.accepting_readouts {
        return Err(ApiError::BadRequest(
            "this event is not taking card reads at the moment".into(),
        ));
    }

    // A read offered while the race changes hands here, or after it went back from here, is
    // kept and handed on rather than refused: a station page does not post a refused card
    // again, so a refusal would leave the run only on the card.
    if crate::held_reads::should_hold(&services, &event).await? {
        let actor = Actor::from_claims(&claims).during(operation);
        crate::held_reads::hold(&services, &event, &body.readouts, &actor).await?;
        return Ok(Json(SyncReadoutsResponse { stored: 0, held: body.readouts.len() }));
    }
    // Punches are the race data above all others: while a machine is running this
    // event, they go to it.
    crate::master_http::require_writable(&services, &event).await?;

    let actor = Actor::from_claims(&claims).during(operation);
    let mut stored = 0;
    for readout in body.readouts {
        // Through the replicating funnel, so a punch recorded on the machine running the
        // event reaches every follower's copy. A card read at the finish that only exists
        // on the finish laptop is the failure this whole mechanism is for.
        crate::replication::record_readout(&services, &event, readout, None, &actor).await?;
        stored += 1;
    }
    Ok(Json(SyncReadoutsResponse { stored, held: 0 }))
}

/// Body of an assignment: the entry a card's run belongs to, or nobody.
#[derive(Debug, Deserialize)]
pub struct AssignRequest {
    /// The competitor id, or `null` for a read that belongs to no entry here.
    #[serde(default)]
    pub competitor_id: Option<String>,
    /// Which round the run was, when the caller says so.
    ///
    /// **Absent means "leave it alone"**, which is not what `competitor_id` means and is the
    /// reason this is its own field rather than a second meaning for that one: every caller
    /// that assigned a runner before this existed sends no stage, and must go on not
    /// touching one. An empty string clears the stamp, putting the read back under whatever
    /// rule the format applies to an unstamped one.
    #[serde(default)]
    pub stage_id: Option<String>,
}

/// `POST /api/events/{eid}/readouts/{rid}/assign` — whose run this card is.
///
/// A recording action, not a managing one: it is the same correction as typing somebody's
/// card number into their entry, made from the other end, and it is made at the finish
/// while the runner is still standing there. Deleting a card read is still manage — that
/// destroys evidence, and this does not touch a single punch.
async fn assign_readout(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, rid)): Path<(String, String)>,
    Json(body): Json<AssignRequest>,
) -> ApiResult<Json<SiReadout>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    // Whose run a card is belongs with the punches, and the punches go to the machine
    // running the event.
    crate::master_http::require_writable(&services, &event).await?;

    let competitor = body.competitor_id.as_deref().map(str::trim).filter(|id| !id.is_empty());
    let actor = Actor::from_claims(&claims).during(operation);
    let mut assigned =
        crate::replication::assign_readout(&services, &event, &rid, competitor, None, &actor)
            .await?
            .ok_or(ApiError::NotFound)?
            .0;

    // The round, when the caller named one. Two writes rather than one, and they read as
    // one line in the history because they share the request's `Operation` — which is what
    // that mechanism is for. Kept second so the read is already somebody's before it is
    // filed: a stage on a read belonging to nobody is a stage nothing will look up.
    if let Some(stage) = body.stage_id.as_deref().map(str::trim) {
        let wanted = (!stage.is_empty()).then_some(stage);
        assigned = crate::replication::stage_readout(&services, &event, &rid, wanted, None, &actor)
            .await?
            .ok_or(ApiError::NotFound)?
            .0;
    }
    Ok(Json(assigned))
}

/// Body of `POST /api/events/{eid}/readouts/{rid}/punch`.
#[derive(Debug, Deserialize)]
pub struct PunchRequest {
    /// `START`, `FINISH`, or a control's code.
    pub control: String,
    /// Seconds after midnight, or `null` to take the hand-given one away again.
    #[serde(default)]
    pub timestamp: Option<crate::readout::PunchTime>,
}

/// `POST /api/events/{eid}/readouts/{rid}/punch` — a start or finish given by hand
/// ([`SiReadout::added_punches`]).
async fn punch_readout(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, rid)): Path<(String, String)>,
    Json(body): Json<PunchRequest>,
) -> ApiResult<Json<SiReadout>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    if !crate::readout::may_give_by_hand(&body.control) {
        return Err(ApiError::BadRequest("only a start, a finish or a control code (1-1023) can be given by hand".into()));
    }
    if body.timestamp.is_some_and(|t| t >= 24 * 3600) {
        return Err(ApiError::BadRequest("a time of day is under 24 hours".into()));
    }
    crate::master_http::require_writable(&services, &event).await?;
    let actor = Actor::from_claims(&claims).during(operation);
    let stored = crate::replication::punch_readout(&services, &event, &rid, &body.control, body.timestamp, None, &actor)
        .await
        .map_err(ApiError::Internal)?
        .ok_or(ApiError::NotFound)?
        .0;
    Ok(Json(stored))
}

/// Body of a half-day move: `true` for twelve hours later, `false` for twelve earlier.
#[derive(Debug, Deserialize)]
pub struct HalfDayRequest {
    pub forward: bool,
}

/// `POST /api/events/{eid}/readouts/{rid}/half-day` — move an SI5 read twelve hours.
///
/// An SI5 keeps a 12-hour clock with no AM/PM and the page decides the half of the day when it
/// reads the card; this is for when it decided wrong. A recording action, like assigning a
/// read, and for the same reason. Refused for any other family: their punches carry their own
/// AM/PM, so they are never twelve hours out.
async fn shift_readout(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, rid)): Path<(String, String)>,
    Json(body): Json<HalfDayRequest>,
) -> ApiResult<Json<SiReadout>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    // The punches go to the machine running the event.
    crate::master_http::require_writable(&services, &event).await?;

    let read = services.readouts.get(&event.slug, &rid).await?.ok_or(ApiError::NotFound)?;
    let si5 = read
        .card_number
        .as_deref()
        .and_then(|n| n.trim().parse::<u32>().ok())
        .is_some_and(|n| steel_si::CardFamily::from_number(n) == steel_si::CardFamily::Si5);
    if !si5 {
        return Err(ApiError::BadRequest(
            "only an SI5 keeps twelve-hour times; this card's punches carry their own AM/PM".to_owned(),
        ));
    }
    let actor = Actor::from_claims(&claims).during(operation);
    let moved = crate::replication::shift_readout(&services, &event, &rid, body.forward, &actor)
        .await?
        .ok_or(ApiError::NotFound)?
        .0;
    Ok(Json(moved))
}

/// Body of a decision: whether this read is the one the round's result comes from.
#[derive(Debug, Deserialize)]
pub struct DecideRequest {
    /// `true` to use it, `false` to ignore it, `null` to hand the question back to the round.
    #[serde(default)]
    pub in_results: Option<bool>,
}

/// `POST /api/events/{eid}/readouts/{rid}/in-results` — which read is the run.
///
/// A recording action, like assigning a read to a runner and for the same reason: it is a
/// thing the desk settles while the runner is standing there, and sending them to find a
/// manager loses the answer. It changes no punch — the read that loses stays on the log,
/// because it happened.
async fn decide_readout(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path((eid, rid)): Path<(String, String)>,
    Json(body): Json<DecideRequest>,
) -> ApiResult<Json<SiReadout>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_record() {
        return Err(ApiError::Forbidden);
    }
    // Which read counts belongs with the punches, and the punches go to the machine
    // running the event.
    crate::master_http::require_writable(&services, &event).await?;

    let actor = Actor::from_claims(&claims).during(operation);
    let decided =
        crate::replication::decide_readout(&services, &event, &rid, body.in_results, None, &actor)
            .await?
            .ok_or(ApiError::NotFound)?
            .0;
    Ok(Json(decided))
}

async fn delete_readout(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, rid)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    // Deleting timing data is an edit to the record of the race, not a recording action.
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    // To the machine running the race, like every other change to a read: deleted only here,
    // the copy that machine keeps would go on counting it, and its next push never mentions it.
    crate::master_http::require_writable(&services, &event).await?;
    crate::replication::delete_readout(&services, &event, &rid, None, &Actor::from_claims(&claims))
        .await
        .map_err(ApiError::Internal)?;
    Ok(StatusCode::NO_CONTENT)
}
