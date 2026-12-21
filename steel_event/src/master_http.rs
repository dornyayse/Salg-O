//! HTTP surface for mastership and the change queue. `docs/RACE_DAY_SYNC.md` is the design.
//!
//! Mounted on **both** servers: steel_online registers a claim and queues remote clients'
//! changes, and steel_app answers the identical routes so a client on the venue network can
//! hand a change to the machine at the finish without a round trip to the internet. So a client
//! needs no second code path — it submits to whichever host it can reach and asks that host
//! what became of it. The master applies immediately; the cloud holds until the master
//! collects.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::{MasterInfo, MasterState, EVENTS_PATH, MASTER_SUFFIX, QUEUE_SUFFIX};
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::change_queue::{ChangeIntent, IntentOp, IntentOutcome, IntentStatus};
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::master::{ClaimRequest, LeasePhase, MasterLease};
use crate::services::Services;

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_master(router: Router, services: Arc<Services>) -> Router {
    let ev = EVENTS_PATH;
    let routes = Router::new()
        .route(
            &format!("{ev}/{{eid}}/{MASTER_SUFFIX}"),
            get(get_master).put(claim_master).delete(release_master),
        )
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/{MASTER_SUFFIX}/loans"),
            get(list_loans),
        )
        .route(
            &format!("{ev}/{{eid}}/{QUEUE_SUFFIX}"),
            get(list_queue).post(submit_intent),
        )
        // Outcomes before the `{iid}` route would be ambiguous in reverse, so the
        // literal path is registered as its own route and axum matches it first.
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/transfer"), post(transfer_master))
        // The two hand-over steps of a loan: the borrower has its copy, and somebody wants
        // the race back. `docs/BORROWING_MASTER.md`, *Changing hands*.
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/borrowed"), post(mark_borrowed))
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/return"), post(request_return))
        // Whether this race takes changes through the cloud at all. Its own route rather
        // than a field on the claim, because the people who decide it and the machine
        // that heartbeats are not the same party — see `set_cloud_changes`.
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/cloud_changes"), post(set_cloud_changes))
        // The master's periodic push: the applied documents, and what became of the
        // intents that produced them.
        // **A whole race in one body.** A machine that has just taken a race sends all of it
        // once, to be sure the cloud holds what it does (`master_agent::collect_local`); the
        // extractor's two megabytes is a race of about two thousand, and past it every push
        // was refused, so nothing read at the finish reached the cloud for as long as the
        // machine held the race. As much as an imported file may be.
        .route(
            &format!("{ev}/{{eid}}/{MASTER_SUFFIX}/sync"),
            post(master_sync).layer(axum::extract::DefaultBodyLimit::max(crate::export_http::MAX_IMPORT_BYTES)),
        )
        // What a follower on the venue network calls: the changes it has not seen, the
        // whole state when its cursor is no good, and what it has stored.
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/log"), get(read_log))
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/snapshot"), get(read_snapshot))
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/ack"), post(record_ack))
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/followers"), get(list_followers))
        .route(&format!("{ev}/{{eid}}/{MASTER_SUFFIX}/sessions"), get(list_sessions))
        .route(&format!("{ev}/{{eid}}/{QUEUE_SUFFIX}/outcomes"), post(report_outcomes))
        .route(&format!("{ev}/{{eid}}/{QUEUE_SUFFIX}/batch"), post(submit_batch))
        .route(&format!("{ev}/{{eid}}/{QUEUE_SUFFIX}/{{iid}}"), get(get_intent))
        // Settling a conflict: applied here when this *is* the machine running the
        // event, recorded for it to collect when it is not.
        .route(&format!("{ev}/{{eid}}/{QUEUE_SUFFIX}/{{iid}}/decide"), post(decide_intent))
        // The submitter's two acts on their own change: take it back while it waits, and
        // put a final answer away.
        .route(&format!("{ev}/{{eid}}/{QUEUE_SUFFIX}/{{iid}}/withdraw"), post(withdraw_intent))
        .route(&format!("{ev}/{{eid}}/{QUEUE_SUFFIX}/{{iid}}/dismiss"), post(dismiss_intent))
        .with_state(services);

    router.merge(routes)
}

/// Which races this machine is running right now: `GET /api/machine/races`.
pub const MACHINE_RACES_PATH: &str = "/api/machine/races";

/// One race this machine currently holds the lease on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaceRunningHere {
    pub id: String,
    pub name: String,
    pub slug: String,
}

/// What this machine is in the middle of.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RacesRunningHere {
    /// How many live leases this instance holds. The honest number, whoever is asking.
    pub total: usize,
    /// Of those, the ones this caller has a role on — so the answer can be shown as
    /// "Sunday's race is being run on this machine" rather than as a bare count. A caller
    /// with a role on none of them gets an empty list and a non-zero `total`, which is
    /// the correct pair: they may not be told the name, and they must not be told there
    /// is nothing going on.
    pub races: Vec<RaceRunningHere>,
}

/// `GET /api/machine/races` — the races this machine is the master of, this minute.
///
/// Venue machines only, for cost rather than secrecy: it walks every event asking for its
/// lease, which on a laptop is four reads and on the cloud would be a scan of the deployment
/// per call. Any signed-in caller, venue sign-ins included — the people standing at the machine
/// are the ones who need to know it is busy.
///
/// It exists for the updater (`docs/AUTO_UPDATE.md`): a restart mid-race keeps the lease (it
/// has a TTL and is re-claimed on the way back up) and loses the station connection, the queue
/// being applied and the window somebody is typing into. So an update is never taken by itself
/// while this is non-zero.
async fn races_running_here(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<RacesRunningHere>> {
    let mine: std::collections::HashSet<String> = services
        .events
        .list_for_user(&claims.sub)
        .await?
        .into_iter()
        .map(|(event, _role)| event.id)
        .collect();

    let mut out = RacesRunningHere::default();
    for event in races_held_here(&services).await? {
        out.total += 1;
        if mine.contains(&event.id) {
            out.races.push(RaceRunningHere {
                id: event.id,
                name: event.name,
                slug: event.slug,
            });
        }
    }
    Ok(Json(out))
}

/// Every event this instance holds a live lease on — what [`races_running_here`] answers, and
/// what an app keeps itself serving for (`steel_app`'s keep-running loop on a phone, its tray on
/// a desktop). The same walk over every event, so venue machines only.
pub async fn races_held_here(services: &Services) -> anyhow::Result<Vec<crate::event::Event>> {
    let mut held = Vec::new();
    for event in services.events.list().await? {
        if services.master.live(&event.slug).await?.is_some_and(|lease| lease.instance_id == services.instance_id) {
            held.push(event);
        }
    }
    Ok(held)
}

/// Mount **before** [`attach_auth`](crate::http::attach_auth). Venue machines only — see
/// [`races_running_here`] for why the cloud does not answer this.
pub fn attach_machine_races(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new().route(MACHINE_RACES_PATH, get(races_running_here)).with_state(services),
    )
}

// ---- mastership --------------------------------------------------------------

/// Turns a stored lease into what a client is told about it.
pub fn master_info(lease: &MasterLease) -> MasterInfo {
    MasterInfo {
        epoch: lease.epoch,
        session_id: lease.session_id.clone(),
        instance_id: lease.instance_id.clone(),
        instance_name: lease.instance_name.clone(),
        lan_url: lease.lan_url.clone(),
        accepts_cloud_changes: lease.accepts_cloud_changes,
        claimed_by: lease.claimed_by.clone(),
        claimed_by_name: lease.claimed_by_name.clone(),
        claimed_at: lease.claimed_at.clone(),
        expires_in_seconds: lease.expires_in_seconds(),
        awaiting_first_heartbeat: lease.awaiting_first_heartbeat,
        heard_seconds_ago: lease.heard_seconds_ago(),
        phase: lease.phase,
    }
}

/// The path clients submit changes to for this event.
fn queue_path(event_id: &str) -> String {
    format!("{EVENTS_PATH}/{event_id}/{QUEUE_SUFFIX}")
}

/// What every mastership route answers with: who is in charge, and how far they have got.
///
/// Built in one place because a client polls this to decide where to write *and* whether
/// its copy is stale, and the two answers disagreeing — one route carrying the position
/// and another not — would be a bug that only appears on the routes nobody looked at.
pub(crate) async fn master_state(
    services: &Services,
    event: &crate::event::Event,
    lease: Option<MasterLease>,
) -> ApiResult<MasterState> {
    let head_seq = match &lease {
        Some(lease) if !lease.session_id.is_empty() => services
            .master
            .sessions()
            .get(&event.slug, &lease.session_id)
            .await?
            .map(|s| s.last_seq)
            .unwrap_or(0),
        _ => 0,
    };
    let mut master = lease.as_ref().map(master_info);
    if let Some(info) = master.as_mut()
        && let Some(profile) = services.users.get(&info.claimed_by).await?
        && (profile.name.is_some() || profile.email.is_some())
    {
        info.claimed_by_name = Some(profile.display_name().to_owned());
    }
    let follows = match (&lease, services.cloud) {
        (None, false) => crate::sync::followed(services, &event.slug).await,
        _ => None,
    };
    Ok(MasterState {
        is_master: lease.as_ref().is_some_and(|l| l.instance_id == services.instance_id),
        master,
        queue_path: queue_path(&event.id),
        head_seq,
        follows,
    })
}

/// `GET {EVENTS_PATH}/{eid}/master` — who is running this event, if anyone.
///
/// Readable by any role, and cheap on purpose: this is what every client polls to learn
/// that a master appeared. A change of master has to reach clients that were mid-race
/// when it happened, and they have no other way to be told.
async fn get_master(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<MasterState>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    let lease = services.master.live(&event.slug).await?;
    Ok(Json(master_state(&services, &event, lease).await?))
}

/// `PUT {EVENTS_PATH}/{eid}/master` — claim the event, or say the claim is still alive.
///
/// The same call does both: an instance that already holds the lease renews it, and one
/// that does not takes it if it is free. Collapsing them means a master that restarts
/// re-claims with the identical request it was heartbeating with.
async fn claim_master(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<ClaimRequest>,
) -> ApiResult<Json<MasterState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    // Running the race is a manage-level act: it redirects everyone else's writes to
    // one machine, which is more than recording punches and less than owning the event.
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }

    let lease = services
        .master
        .claim(&event.slug, &body, &claims.sub, &Actor::from_claims(&claims))
        .await
        // A live claim held by someone else is a conflict, not a bad request: the
        // caller did nothing wrong and the answer says where to go instead.
        .map_err(|e| match services_conflict(&e) {
            true => ApiError::Conflict(serde_json::json!({ "error": e.to_string() })),
            false => ApiError::BadRequest(e.to_string()),
        })?;
    // A claim is also the heartbeat; only a new spell is somebody taking the race. A spell it
    // closes was never given back: that machine's lease lapsed, or it was taken over.
    let taken = crate::loans::taken(services.events.core(), &event.slug, &lease, &claims.sub).await?;
    if taken.began {
        crate::stats::lease_event(&event.id, "master.take", Some(&claims.sub));
    }
    for loan in &taken.closed {
        crate::stats::measure(Some(&event.id), "master.lapsed", 1.0);
        if let Some(minutes) = loan.minutes() {
            crate::stats::measure(Some(&event.id), "loan.minutes", minutes);
        }
    }

    Ok(Json(master_state(&services, &event, Some(lease)).await?))
}

/// Body of `POST {EVENTS_PATH}/{eid}/master/cloud_changes`.
#[derive(Debug, Deserialize)]
pub struct CloudChangesRequest {
    /// True: anyone with a role may queue changes at the cloud and the master collects
    /// them. False: the race takes changes only from the venue's own network.
    pub accepts: bool,
}

/// `POST {EVENTS_PATH}/{eid}/master/cloud_changes` — open or close the race to the internet.
///
/// Manager+, answerable **anywhere**: the setting lives on the lease, which every party already
/// reads, and the person throwing the switch is often not the one at the finish. A non-master
/// records it and the master sees it on its next heartbeat.
///
/// Deliberately *not* part of the claim — a heartbeat carrying the machine's own idea of the
/// setting would undo a manager's decision within one tick.
async fn set_cloud_changes(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<CloudChangesRequest>,
) -> ApiResult<Json<MasterState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    // The same level as claiming: it decides where everybody else's writes may come
    // from, which is the same kind of decision as deciding which machine they go to.
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let lease = services
        .master
        .set_accepts_cloud_changes(&event.slug, body.accepts, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    tracing::info!(
        event = %event.slug,
        accepts = body.accepts,
        by = %claims.sub,
        "changes through the cloud were turned on or off"
    );
    Ok(Json(master_state(&services, &event, Some(lease)).await?))
}

/// Whether this claim failure is "someone else has it" rather than a malformed request.
fn services_conflict(e: &anyhow::Error) -> bool {
    e.to_string().contains("already running this event")
}

/// Body of `POST {EVENTS_PATH}/{eid}/master/borrowed`.
#[derive(Debug, Deserialize)]
pub struct BorrowedRequest {
    pub instance_id: String,
    pub epoch: u64,
}

/// `POST {EVENTS_PATH}/{eid}/master/borrowed` — the borrower has copied the race down and
/// starts taking writes. Fenced by instance and epoch, like every master write.
async fn mark_borrowed(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<BorrowedRequest>,
) -> ApiResult<Json<MasterState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let lease = services
        .master
        .mark_borrowed(&event.slug, &body.instance_id, body.epoch, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::Conflict(serde_json::json!({ "error": e.to_string() })))?;
    Ok(Json(master_state(&services, &event, Some(lease)).await?))
}

/// `POST {EVENTS_PATH}/{eid}/master/return` — ask for the race back.
///
/// Manager+, from anywhere. Nothing is released here: the borrower sees the request on its
/// next pass, sends up everything it holds, and releases once the cloud has acknowledged
/// it. Until then nobody writes directly, and changes are queued. A borrower that never
/// answers is what `DELETE master?force=true`, and the lease's lapse, are for.
async fn request_return(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<MasterState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let lease = services
        .master
        .request_return(&event.slug, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    tracing::info!(event = %event.slug, by = %claims.sub, "the race was asked back");
    Ok(Json(master_state(&services, &event, lease).await?))
}

/// Applies what is still queued for a race nobody has borrowed any more.
///
/// The rule is that whoever is the race's single writer when a change is decided applies
/// it. With no live lease on the cloud, that is the cloud: changes left in the queue by a
/// return, a forced return or a lapse are applied here, in the order they were submitted,
/// through the same [`apply_intent`] a borrower uses. Run where the question comes up —
/// after a release, before a submission, while a receipt is being asked about — so a
/// lapse, which no request announces, is noticed by the next person to look.
pub(crate) async fn apply_leftovers(services: &Services, event: &crate::event::Event) -> ApiResult<usize> {
    if !services.cloud || event.local_only {
        return Ok(0);
    }
    let last = services.master.get(&event.slug).await?;
    if last.as_ref().is_some_and(MasterLease::is_live) {
        return Ok(0);
    }
    let epoch = last.map(|l| l.epoch).unwrap_or(0);
    let mut applied = 0;
    for intent in services.queue.pending(&event.slug).await? {
        if refuse_if_no_longer_allowed(services, event, &intent, epoch).await? {
            continue;
        }
        let actor = Actor::system();
        apply_intent(services, event, &intent, epoch, &actor).await?;
        applied += 1;
    }
    if applied > 0 {
        tracing::info!(event = %event.slug, applied, "applied changes left queued when the loan ended");
    }
    Ok(applied)
}

#[derive(Debug, Deserialize)]
pub struct ReleaseQuery {
    /// The instance giving the claim back. Omitted only with `force`.
    #[serde(default)]
    pub instance_id: Option<String>,
    /// Take the claim back from a machine that is still renewing it. Owner only.
    #[serde(default)]
    pub force: bool,
}

/// `DELETE {EVENTS_PATH}/{eid}/master` — give the event back to the cloud.
///
/// For stopping altogether. Handing the race to another machine is
/// [`transfer_master`] instead, and is not this call followed by a claim: that pair has
/// seconds in which nobody is in charge and every client silently falls back to writing
/// to the cloud.
async fn release_master(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Query(query): Query<ReleaseQuery>,
) -> ApiResult<Json<MasterState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    // Taking the race off a working machine mid-event is an owner's call. One that has gone
    // quiet is a manager's too, as taking it over onto another machine is: a borrow outlives
    // a day of silence, and a flat battery should not need the owner to be reachable.
    if query.force && !role.can_administer() {
        let quiet = services
            .master
            .live(&event.slug)
            .await?
            .is_some_and(|lease| lease.heard_seconds_ago() >= crate::master::TAKEOVER_AFTER_SECONDS as i64);
        if !quiet {
            return Err(ApiError::Forbidden);
        }
    }

    services
        .master
        .release(
            &event.slug,
            query.instance_id.as_deref(),
            query.force,
            &Actor::from_claims(&claims),
        )
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let closed = crate::loans::returned(services.events.core(), &event.slug).await?;
    if !closed.is_empty() {
        crate::stats::lease_event(&event.id, "master.return", Some(&claims.sub));
    }
    for loan in &closed {
        if let Some(minutes) = loan.minutes() {
            crate::stats::measure(Some(&event.id), "loan.minutes", minutes);
        }
    }
    apply_leftovers(&services, &event).await?;

    let lease = services.master.live(&event.slug).await?;
    Ok(Json(master_state(&services, &event, lease).await?))
}

/// Body of `POST {EVENTS_PATH}/{eid}/master/transfer`.
#[derive(Debug, Deserialize)]
pub struct TransferRequest {
    /// The machine giving the race away. Must be the holder unless `force`.
    #[serde(default)]
    pub from_instance_id: Option<String>,
    /// The machine taking it over.
    #[serde(flatten)]
    pub to: ClaimRequest,
    /// An owner reassigning the race rather than a holder handing it on.
    #[serde(default)]
    pub force: bool,
}

/// `POST {EVENTS_PATH}/{eid}/master/transfer` — hand the race straight to another machine.
///
/// One step rather than release-then-claim: no interval in which nobody is in charge and every
/// client falls back to the cloud, and none in which two machines pass a fencing check.
///
/// The outgoing machine should push what it applied *before* calling this — afterwards its
/// pushes are fenced and refused, so anything it never sent is stranded on it.
async fn transfer_master(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<TransferRequest>,
) -> ApiResult<Json<MasterState>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    // Same rule as a forced release: taking the race off a machine that did not offer it
    // is an owner's call, not something any manager can do mid-event.
    if body.force && !role.can_administer() {
        return Err(ApiError::Forbidden);
    }

    let lease = services
        .master
        .transfer(
            &event.slug,
            body.from_instance_id.as_deref(),
            &body.to,
            &claims.sub,
            body.force,
            &Actor::from_claims(&claims),
        )
        .await
        .map_err(|e| ApiError::Conflict(serde_json::json!({ "error": e.to_string() })))?;
    let taken = crate::loans::taken(services.events.core(), &event.slug, &lease, &claims.sub).await?;
    if taken.began {
        crate::stats::lease_event(&event.id, "master.transfer", Some(&claims.sub));
    }
    for loan in &taken.closed {
        if let Some(minutes) = loan.minutes() {
            crate::stats::measure(Some(&event.id), "loan.minutes", minutes);
        }
    }

    Ok(Json(master_state(&services, &event, Some(lease)).await?))
}

/// `GET {EVENTS_PATH}/{eid}/master/loans` — every spell a machine held this race, oldest
/// first ([`crate::loans`]). Manager and up, as the history is.
async fn list_loans(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Vec<crate::loans::Loan>>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(crate::loans::list(services.events.core(), &event.slug).await?))
}

// ---- the master's push --------------------------------------------------------

/// One document the master has applied and is mirroring up.
#[derive(Debug, Clone, Deserialize)]
pub struct SyncedDoc {
    pub plugin_id: String,
    pub collection: String,
    pub doc_id: String,
    /// The stored document, or `None` when it was deleted on the master.
    #[serde(default)]
    pub doc: Option<serde_json::Value>,
    /// Who made its last change, as part of which act — see [`crate::replication::ChangeOrigin`].
    #[serde(default)]
    pub origin: Option<crate::replication::ChangeOrigin>,
}

/// Body of `POST {EVENTS_PATH}/{eid}/master/sync`.
#[derive(Debug, Deserialize)]
pub struct MasterSyncRequest {
    pub instance_id: String,
    pub epoch: u64,
    /// The session and position this push brings the cloud up to. Echoed back once
    /// everything in the push is stored, which is what the master records as the cloud's
    /// cursor — see [`crate::follower`].
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub through_seq: Option<u64>,
    #[serde(default)]
    pub documents: Vec<SyncedDoc>,
    #[serde(default)]
    pub readouts: Vec<crate::readout::SiReadout>,
    /// Where each card read came from, by its id.
    #[serde(default)]
    pub readout_origins: std::collections::BTreeMap<String, crate::replication::ChangeOrigin>,
    /// Card reads deleted on the master, by id.
    #[serde(default)]
    pub deleted_readouts: Vec<String>,
    /// What became of the intents these documents came from.
    #[serde(default)]
    pub outcomes: Vec<IntentOutcome>,
}

#[derive(Debug, Serialize)]
pub struct MasterSyncResponse {
    /// Documents that actually differed and were written.
    pub written: usize,
    /// Documents already identical in the cloud copy, so nothing was written.
    pub unchanged: usize,
    pub readouts: usize,
    /// Outcomes that matched a known intent, the same count `POST queue/outcomes`
    /// reports. An intent that was already resolved counts here too and is *not*
    /// rewritten — a retried push does not restamp what happened.
    pub resolved: usize,
    /// What this server now holds, when the push said where it was pushing from.
    ///
    /// The cloud's acknowledgement. Returned only after everything in the push has been
    /// applied, so a master that receives it knows the copy everybody off the venue
    /// network reads is current to that position — and a push whose response is lost
    /// simply is not acknowledged, and is sent again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acknowledged: Option<crate::replication::LogPosition>,
}

/// `POST {EVENTS_PATH}/{eid}/master/sync` — the master brings the cloud copy up to date.
///
/// Necessary, not an optimisation: clients read from whichever server they are talking to and
/// only writes are routed to the master, so without the push a change would be reported
/// `applied` while the list the submitter is reading — from the cloud — still did not have it.
///
/// Fenced by instance and epoch, which is what lets these writes past the mastership check that
/// refuses everyone else. Identical documents are skipped rather than rewritten, or the cloud's
/// audit trail would fill with thousands of writes that changed nothing.
async fn master_sync(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<MasterSyncRequest>,
) -> ApiResult<Json<MasterSyncResponse>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    services
        .master
        .authorize_master_write(&event.slug, &body.instance_id, body.epoch)
        .await
        .map_err(|e| ApiError::Conflict(serde_json::json!({ "error": e.to_string() })))?;

    let actor = Actor::from_claims(&claims);
    let mut written = 0;
    let mut unchanged = 0;

    // **The history records what was done, not that it was copied.** Each change is written
    // under the act it was part of on the machine, by whoever made it, and marked as synced —
    // which push, from which machine, made when — so the cloud's history lists the race day as
    // it happened. A change the push knows nothing about (a whole-race re-send) is written
    // under this push itself, one act per push, so even that reads as a sync rather than as
    // a hundred unrelated writes.
    let machine = services
        .master
        .get(&event.slug)
        .await?
        .map(|lease| lease.instance_name)
        .unwrap_or_default();
    let push = crate::audit::Operation::new().labelled(format!("Synced from {machine}"));
    // When each change queued here was asked for and when the machine collected it, for the
    // history's arrow from the online copy to the machine: the queue knows, the push does not.
    let mut collected: std::collections::HashMap<String, (Option<String>, Option<String>)> =
        std::collections::HashMap::new();
    let intent_ids = body
        .documents
        .iter()
        .filter_map(|entry| entry.origin.as_ref())
        .chain(body.readout_origins.values())
        .filter_map(|origin| origin.intent_id.clone());
    for id in intent_ids {
        if !collected.contains_key(&id) {
            let intent = services.queue.get(&event.slug, &id).await?;
            let times = intent.map(|i| (Some(i.submitted_at), i.collected_at)).unwrap_or_default();
            collected.insert(id, times);
        }
    }
    // **How long the race took to travel** (`stats::SYNC_METRICS`): a change asked for here,
    // until the machine collected it and until it came back done; and one made at the machine,
    // until it got here. Once per queued change, once per change made there.
    let now = chrono::Utc::now();
    let since = |at: &str| chrono::DateTime::parse_from_rfc3339(at).ok().map(|then| (now - then.with_timezone(&chrono::Utc)).num_milliseconds() as f64);
    for (submitted, picked) in collected.values() {
        let (Some(submitted), Some(picked)) = (submitted, picked) else { continue };
        if let (Some(asked), Some(taken)) = (since(submitted), since(picked)) {
            crate::stats::sync_delay(&event.id, "queued.collected", asked - taken);
            crate::stats::sync_delay(&event.id, "queued.confirmed", asked);
        }
    }
    let made_there = body
        .documents
        .iter()
        .filter_map(|entry| entry.origin.as_ref())
        .chain(body.readout_origins.values())
        .filter(|origin| origin.intent_id.as_ref().is_none_or(|id| !matches!(collected.get(id), Some((_, Some(_))))));
    for origin in made_there {
        if let Some(ms) = since(&origin.at) {
            crate::stats::sync_delay(&event.id, "pushed.delay", ms);
        }
    }
    let written_as = |origin: Option<&crate::replication::ChangeOrigin>| -> (Actor, serde_json::Value) {
        let intent = origin.and_then(|o| o.intent_id.clone());
        let mark = serde_json::json!({
            "push": push.id,
            "from": machine,
            "at": origin.map(|o| o.at.clone()),
            "submitted": intent.as_ref().and_then(|id| collected.get(id)).and_then(|t| t.0.clone()),
            "collected": intent.as_ref().and_then(|id| collected.get(id)).and_then(|t| t.1.clone()),
            "intent": intent,
        });
        let author = match origin.and_then(|o| o.actor_uid.as_deref()) {
            Some(uid) => Actor::user(uid),
            None => actor.clone(),
        };
        let author = match origin.and_then(|o| o.operation.clone()) {
            Some(operation) => author.during(operation),
            None => author.during(push.clone()),
        };
        (author, mark)
    };

    for entry in &body.documents {
        let (author, mark) = written_as(entry.origin.as_ref());
        crate::history_authors::note(services.events.core_handle_ref(), &event.id, &author).await;
        let ns = crate::format_host::data_namespace(&event.slug, &entry.plugin_id, &entry.collection);
        let current: Option<serde_json::Value> =
            services.events.core().get(&ns, &entry.doc_id).await?;

        match &entry.doc {
            Some(doc) => {
                if current.as_ref() == Some(doc) {
                    unchanged += 1;
                    continue;
                }
                // Straight to storage rather than through `write_doc`: the master has
                // already run the plugin's `validate` when it applied this locally, and
                // running it again here would let a cloud-side plugin version disagree
                // with the machine that actually holds the event.
                services
                    .events
                    .core()
                    .set(
                        &ns,
                        &entry.doc_id,
                        doc,
                        author.context_with(
                            "master_sync",
                            serde_json::json!({
                                "plugin": entry.plugin_id,
                                "collection": entry.collection,
                                "epoch": body.epoch,
                                "synced": mark,
                            }),
                        ),
                    )
                    .await?;
                written += 1;
            }
            None => {
                if current.is_none() {
                    unchanged += 1;
                    continue;
                }
                services
                    .events
                    .core()
                    .delete(
                        &ns,
                        &entry.doc_id,
                        author.context_with(
                            "master_sync_delete",
                            serde_json::json!({
                                "plugin": entry.plugin_id,
                                "collection": entry.collection,
                                "epoch": body.epoch,
                                "synced": mark,
                            }),
                        ),
                    )
                    .await?;
                written += 1;
            }
        }
    }
    let collections: std::collections::BTreeSet<(&str, &str)> =
        body.documents.iter().map(|d| (d.plugin_id.as_str(), d.collection.as_str())).collect();
    for (pid, collection) in collections {
        crate::event_days::touched(&services, &event, pid, collection).await;
    }

    let mut readouts = 0;
    for readout in &body.readouts {
        let (author, mark) = written_as(body.readout_origins.get(&readout.id));
        match services.readouts.get(&event.slug, &readout.id).await? {
            None => {
                crate::history_authors::note(services.events.core_handle_ref(), &event.id, &author).await;
                services.readouts.create_synced(&event.slug, readout.clone(), &author, mark).await?;
                readouts += 1;
            }
            // Held already: what the desk has said about it since — whose run it was — is
            // the part that moves (`carry_answers`).
            Some(held) => {
                if services.readouts.carry_answers(&event.slug, &held, readout, &author).await? {
                    crate::history_authors::note(services.events.core_handle_ref(), &event.id, &author).await;
                    readouts += 1;
                }
            }
        }
    }

    for readout_id in &body.deleted_readouts {
        if services.readouts.get(&event.slug, readout_id).await?.is_some() {
            let (author, _) = written_as(body.readout_origins.get(readout_id));
            services.readouts.delete(&event.slug, readout_id, &author).await?;
            readouts += 1;
        }
    }

    let mut resolved = 0;
    for outcome in &body.outcomes {
        if services.queue.resolve(&event.slug, outcome, body.epoch, &actor).await?.is_some() {
            resolved += 1;
            crate::stats::measure(Some(&event.id), &outcome_name(outcome), 1.0);
        }
    }
    // What one push carried — how a race day's traffic is shaped.
    crate::stats::measure(Some(&event.id), "push.documents", body.documents.len() as f64);
    crate::stats::measure(Some(&event.id), "push.readouts", body.readouts.len() as f64);

    let acknowledged = match (body.session_id, body.through_seq) {
        (Some(session_id), Some(seq)) => {
            // The cloud does not number this session — the master does — so its copy of
            // the record only learns how far the race has got from the push. Without
            // this it would tell every client the master had made no changes at all.
            services
                .master
                .sessions()
                .advance_to(&event.slug, &session_id, seq, &actor)
                .await?;
            Some(crate::replication::LogPosition { session_id, seq })
        }
        _ => None,
    };
    Ok(Json(MasterSyncResponse { written, unchanged, readouts, resolved, acknowledged }))
}

// ---- the queue ---------------------------------------------------------------

/// Body of `POST {EVENTS_PATH}/{eid}/queue`.
#[derive(Debug, Deserialize)]
pub struct SubmitIntentRequest {
    /// Client-generated id. Also the receipt the client follows the change by, and what
    /// makes a retry safe — see [`crate::change_queue`].
    pub id: String,
    #[serde(flatten)]
    pub op: IntentOp,
    /// The refused change this one sends again, when it is a retry.
    #[serde(default)]
    pub retry_of: Option<String>,
}

/// `POST {EVENTS_PATH}/{eid}/queue` — ask for a change to the event's race data.
///
/// On the cloud this records the intent and returns it pending. On the master it applies
/// it there and then and returns it applied, because the master *is* the authority and
/// queueing a change on the machine that would immediately dequeue it only adds a round
/// trip. Same request, same response shape, different latency.
async fn submit_intent(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path(eid): Path<String>,
    Json(body): Json<SubmitIntentRequest>,
) -> ApiResult<(StatusCode, Json<ChangeIntent>)> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    let lease = ready_to_queue(&services, &event).await?;
    let actor = Actor::from_claims(&claims).during(operation);
    let (status, intent) = submit_one(&services, &event, role, &claims, &actor, lease.as_ref(), body).await?;
    Ok((status, Json(intent)))
}

/// Body of `POST {EVENTS_PATH}/{eid}/queue/batch`.
#[derive(Debug, Deserialize)]
pub struct SubmitBatchRequest {
    pub changes: Vec<SubmitIntentRequest>,
}

/// The most changes one batch carries; a client sends more as several.
pub const BATCH_MAX: usize = 500;

/// `POST {EVENTS_PATH}/{eid}/queue/batch` — several changes in one request, in order.
///
/// What a bulk act sends during a loan instead of a request per document (gap 20): each change
/// is checked, queued and — on the borrower, or on the cloud with nobody borrowing — applied
/// exactly as [`submit_intent`] would, one after another, and the answer is their receipts in
/// the same order. A refusal of one is its receipt, not the batch's failure; a refusal of the
/// whole (closed, frozen, no role at all) is the same answer a single change gets.
async fn submit_batch(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path(eid): Path<String>,
    Json(body): Json<SubmitBatchRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.changes.len() > BATCH_MAX {
        return Err(ApiError::BadRequest(format!("at most {BATCH_MAX} changes in one batch")));
    }
    let (event, role) = authorize(&services, &eid, &claims).await?;
    let lease = ready_to_queue(&services, &event).await?;
    let actor = Actor::from_claims(&claims).during(operation);
    let mut receipts = Vec::with_capacity(body.changes.len());
    for change in body.changes {
        let id = change.id.clone();
        let op = change.op.clone();
        match submit_one(&services, &event, role, &claims, &actor, lease.as_ref(), change).await {
            Ok((_, intent)) => receipts.push(serde_json::to_value(intent).map_err(|e| ApiError::Internal(e.into()))?),
            // Not allowed to make this one: its receipt says so, and the rest go on.
            Err(ApiError::Forbidden) => receipts.push(serde_json::json!({
                "id": id, "op": op, "status": "rejected", "error": "not allowed",
                "submitted_by": claims.sub, "submitted_at": chrono::Utc::now().to_rfc3339(),
            })),
            Err(e) => return Err(e),
        }
    }
    Ok(Json(serde_json::json!({ "receipts": receipts })))
}

/// What every submission checks once, whatever it carries: the race is not closed to this
/// server, and not changing hands here. Applies what is left over when nobody borrows it, so
/// changes land in the order they were made. The live lease, if any.
async fn ready_to_queue(services: &Services, event: &crate::event::Event) -> ApiResult<Option<MasterLease>> {
    // A race the master has closed to the internet takes changes from the venue's own
    // network and nowhere else. Enforced here, on whatever server was asked, because
    // "the cloud" is not a single machine to the person typing: a follower app relaying
    // an outbox and a browser in another country reach this same route, and both are
    // equally not at the venue.
    refuse_if_closed_to_the_cloud(services, event).await?;

    let lease = services.master.live(&event.slug).await?;
    // The borrower while the race changes hands: it is about to stop being the writer, or
    // has not started, so it takes nothing. A queue entry here would be stranded on a
    // machine nobody collects from. The client sends it again, to whoever is writer then.
    if let Some(lease) = &lease
        && lease.instance_id == services.instance_id
        && lease.phase != LeasePhase::Borrowed
    {
        return Err(frozen(&event.id, lease));
    }
    // Nobody has borrowed it: anything older still queued goes first, so changes land in
    // the order they were made.
    if lease.is_none() {
        apply_leftovers(services, event).await?;
    }
    Ok(lease)
}

/// One change, taken: queued, and applied where this server is the writer.
async fn submit_one(
    services: &Services,
    event: &crate::event::Event,
    role: crate::rbac::Role,
    claims: &crate::auth::FirebaseClaims,
    actor: &Actor,
    lease: Option<&MasterLease>,
    body: SubmitIntentRequest,
) -> ApiResult<(StatusCode, ChangeIntent)> {
    // Submitting through the queue must need exactly what writing directly would have
    // needed. Otherwise the queue is a way to get a write done that the submitter was
    // not allowed to make.
    require_capability_for(services, &body.op, role).await?;

    let intent = services
        .queue
        .submit_as(&event.slug, &body.id, body.op, &claims.sub, Some(role), body.retry_of, actor)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    // Already dealt with — a retry after a lost response. Hand back what happened
    // rather than doing it again.
    if !intent.is_pending() {
        return Ok((StatusCode::OK, intent));
    }

    match lease {
        Some(lease) if lease.instance_id == services.instance_id => {
            let applied = apply_intent(services, event, &intent, lease.epoch, actor).await?;
            Ok((StatusCode::OK, applied))
        }
        // The cloud with nobody borrowing: it is the record, so it applies it like a
        // borrower would rather than queueing it for a machine that does not exist.
        None if services.cloud && !event.local_only => {
            let epoch = services.master.get(&event.slug).await?.map(|l| l.epoch).unwrap_or(0);
            let applied = apply_intent(services, event, &intent, epoch, actor).await?;
            Ok((StatusCode::OK, applied))
        }
        _ => Ok((StatusCode::ACCEPTED, intent)),
    }
}

#[derive(Debug, Deserialize)]
pub struct QueueQuery {
    /// Seconds a collecting borrower is willing to wait for something to arrive: the
    /// answer comes the moment a change is queued, or when the race is asked back, or when
    /// the time is up with nothing. At most [`LONG_POLL_MAX_SECONDS`].
    #[serde(default)]
    pub wait: Option<u64>,
    /// Only the caller's own changes, whatever their role — what a person's outbox asks.
    #[serde(default)]
    pub mine: bool,
    /// Only what is still the person's to know about: waiting, to settle, or answered and
    /// not yet put away. A change that went in leaves after a quarter of an hour.
    #[serde(default)]
    pub open: bool,
    /// The instance collecting work. Present when the master is polling.
    #[serde(default)]
    pub instance_id: Option<String>,
    #[serde(default)]
    pub epoch: Option<u64>,
    /// Only what has not been applied yet. What a master polls with.
    #[serde(default)]
    pub pending: bool,
    /// Only the changes in one state — `conflicted` above all, which is the list
    /// somebody operating the race needs in front of them.
    #[serde(default)]
    pub status: Option<IntentStatus>,
}

/// `queue.applied`, `queue.rejected`… — what became of a change asked for online.
fn outcome_name(outcome: &crate::change_queue::IntentOutcome) -> String {
    let status = serde_json::to_value(&outcome.status).ok().and_then(|v| v.as_str().map(str::to_owned));
    format!("queue.{}", status.unwrap_or_else(|| "other".to_owned()))
}

/// `GET {EVENTS_PATH}/{eid}/queue` — what is waiting.
///
/// The master polls this to collect work. A manager reads the whole queue — "what is stuck" is
/// the question when a race is not updating. Anyone else reads **their own** changes rather
/// than being refused: the person who needs to know that what they typed has not arrived is the
/// person who typed it, and at a finish line that is a timekeeper, not a manager.
async fn list_queue(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Query(query): Query<QueueQuery>,
    waited: Option<axum::Extension<crate::stats::Waited>>,
) -> ApiResult<Json<Vec<ChangeIntent>>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    // A lapse announces itself to nobody; the next person asking about the queue is
    // where it gets noticed.
    apply_leftovers(&services, &event).await?;

    // A master identifies itself and is fenced; a manager sees everything; anybody else
    // sees what they submitted.
    let mine_only = match (&query.instance_id, query.epoch) {
        (Some(instance), Some(epoch)) => {
            services
                .master
                .authorize_master_write(&event.slug, instance, epoch)
                .await
                .map_err(|e| ApiError::Conflict(serde_json::json!({ "error": e.to_string() })))?;
            false
        }
        _ => !role.can_manage(),
    };

    let mut intents = if query.pending {
        services.queue.pending(&event.slug).await?
    } else {
        services.queue.list(&event.slug).await?
    };
    // A borrower's long poll: hold the answer until there is something to hand over. Only
    // for the fenced collection, never for a person's list.
    if let (Some(_), Some(epoch), true, Some(wait)) =
        (&query.instance_id, query.epoch, query.pending, query.wait)
    {
        let until = std::time::Instant::now()
            + std::time::Duration::from_secs(wait.min(LONG_POLL_MAX_SECONDS));
        // Woken the moment the race's queue or lease is written (`live::queue_waiter`), here or
        // on another server; the step is only the fallback for a notice lost on the way.
        let waiter = crate::live::queue_waiter(&event.slug);
        while intents.is_empty() && std::time::Instant::now() < until {
            let woken = waiter.notified();
            tokio::pin!(woken);
            woken.as_mut().enable();
            let step = std::time::Instant::now();
            tokio::select! {
                () = tokio::time::sleep(LONG_POLL_STEP) => {}
                () = woken => {}
            }
            if let Some(axum::Extension(waited)) = &waited {
                waited.add(step.elapsed().as_secs_f64() * 1000.0);
            }
            match services.master.live(&event.slug).await? {
                Some(lease) if lease.epoch == epoch && lease.phase == LeasePhase::Borrowed => {}
                // Asked back, handed on or lapsed: the borrower has something to do.
                _ => break,
            }
            intents = services.queue.pending(&event.slug).await?;
        }
    }
    // The borrower collecting: what it is handed has been asked once more whether its
    // submitter may still make it, here where the membership lives.
    if let (Some(_), Some(epoch), true) = (&query.instance_id, query.epoch, query.pending) {
        let mut kept = Vec::with_capacity(intents.len());
        for intent in intents {
            if !refuse_if_no_longer_allowed(&services, &event, &intent, epoch).await? {
                kept.push(intent);
            }
        }
        intents = kept;
        services
            .queue
            .mark_collected(&event.slug, &mut intents, epoch, &Actor::from_claims(&claims))
            .await?;
        // How many waited for each collection that found any — a long poll answers the moment
        // one arrives, so this is how bursty the changes asked for online are.
        if !intents.is_empty() {
            crate::stats::measure(Some(&event.id), "queue.batch", intents.len() as f64);
        }
    }
    let mine_only = mine_only || query.mine;
    let recently = (chrono::Utc::now() - chrono::Duration::minutes(15)).to_rfc3339();
    if query.open {
        intents.retain(|i| {
            i.dismissed_at.is_none()
                && (!i.status.is_in() || i.applied_at.as_deref().is_some_and(|at| at > recently.as_str()))
        });
    }
    Ok(Json(
        intents
            .into_iter()
            .filter(|i| !mine_only || i.submitted_by == claims.sub)
            .filter(|i| query.status.is_none_or(|status| i.status == status))
            .collect(),
    ))
}

/// `GET {EVENTS_PATH}/{eid}/queue/{iid}` — what became of one change.
///
/// The verification endpoint, and the reason the id is the client's: whichever host a
/// client handed its change to, it asks here and finds out whether the master has
/// actually applied it. A LAN client checks this against the master; a remote one checks
/// it against the cloud once the master has reported back.
async fn get_intent(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, iid)): Path<(String, String)>,
) -> ApiResult<Json<ChangeIntent>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    apply_leftovers(&services, &event).await?;
    let intent = services
        .queue
        .get(&event.slug, &iid)
        .await?
        .ok_or(ApiError::NotFound)?;

    // Your own change, or a manager looking at the queue. An intent carries the
    // document that was written, so it is not something to hand to any reader.
    if intent.submitted_by != claims.sub && !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(intent))
}

/// Body of `POST {EVENTS_PATH}/{eid}/queue/{iid}/decide`.
#[derive(Debug, Deserialize)]
pub struct DecideRequest {
    pub take: crate::change_queue::Take,
    /// The document to write, for `take: "edited"`.
    #[serde(default)]
    pub doc: Option<serde_json::Value>,
}

/// `POST {EVENTS_PATH}/{eid}/queue/{iid}/decide` — a person says which version is right.
///
/// Answerable from anywhere, since the manager who can settle "these two both set a start time"
/// is often not at the finish: carried out at once on the master, recorded elsewhere for it to
/// collect, so race data still has one writer. Needs what the original change needed — settling
/// writes the document, and must not be a way for somebody who could not make the change to get
/// it made.
async fn decide_intent(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, iid)): Path<(String, String)>,
    Json(body): Json<DecideRequest>,
) -> ApiResult<(StatusCode, Json<ChangeIntent>)> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    let intent = services.queue.get(&event.slug, &iid).await?.ok_or(ApiError::NotFound)?;
    require_capability_for(&services, &intent.op, role).await?;

    if !intent.status.needs_a_decision() {
        // Somebody else got there first, or it was never in dispute. Handing back what
        // happened is more use than an error.
        return Ok((StatusCode::OK, Json(intent)));
    }
    if body.take == crate::change_queue::Take::Edited && body.doc.is_none() {
        return Err(ApiError::BadRequest(
            "an edited resolution needs the document to write".into(),
        ));
    }
    // Settling a conflict writes a document, so a race closed to the internet refuses it
    // from off the venue for the same reason it refuses the original change. On the
    // master it is carried out as ever.
    refuse_if_closed_to_the_cloud(&services, &event).await?;

    let decision = crate::change_queue::Decision {
        take: body.take,
        doc: body.doc,
        by: claims.sub.clone(),
        at: chrono::Utc::now().to_rfc3339(),
    };
    let actor = Actor::from_claims(&claims);

    match services.master.live(&event.slug).await? {
        Some(lease) if lease.instance_id == services.instance_id => {
            let settled = carry_out_decision(&services, &event, &intent, &decision, &actor).await?;
            Ok((StatusCode::OK, Json(settled)))
        }
        _ => {
            let recorded = services
                .queue
                .request_decision(&event.slug, &iid, decision, &actor)
                .await?
                .ok_or(ApiError::NotFound)?;
            // 202: the answer is in, and the machine running the race will act on it.
            Ok((StatusCode::ACCEPTED, Json(recorded)))
        }
    }
}

/// `POST {EVENTS_PATH}/{eid}/queue/{iid}/withdraw` — take a change back while it waits.
///
/// The submitter's, and only before the machine running the race has collected it: once
/// collected it is that machine's, and the answer is coming. 409 with the change as found
/// when it is too late, so the person sees why.
async fn withdraw_intent(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, iid)): Path<(String, String)>,
) -> ApiResult<Json<ChangeIntent>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    match services
        .queue
        .withdraw(&event.slug, &iid, &claims.sub, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?
    {
        Ok(withdrawn) => Ok(Json(withdrawn)),
        Err(found) => Err(ApiError::Conflict(serde_json::json!({
            "error": if found.collected_at.is_some() && found.is_pending() {
                "the machine running the race already has this change"
            } else {
                "this change has already been answered"
            },
            "intent": found,
        }))),
    }
}

/// `POST {EVENTS_PATH}/{eid}/queue/{iid}/dismiss` — put an answered change away.
async fn dismiss_intent(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, iid)): Path<(String, String)>,
) -> ApiResult<Json<ChangeIntent>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    let intent = services
        .queue
        .dismiss(&event.slug, &iid, &claims.sub, &Actor::from_claims(&claims))
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(Json(intent))
}

/// Writes whichever version a person chose, and closes the intent.
///
/// Only ever called on the master, because it writes race data. Every branch ends with
/// the submitter being told something specific — "your version was used", "the start time
/// already entered was kept" — because a conflict that resolves silently leaves the
/// person who raised it with no idea which way it went.
pub(crate) async fn carry_out_decision(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
    decision: &crate::change_queue::Decision,
    actor: &Actor,
) -> ApiResult<ChangeIntent> {
    use crate::change_queue::Take;

    let report = intent.conflict.as_ref();
    let submitter = Actor::user(&intent.submitted_by);
    let from = Some(intent.id.as_str());

    // What to write, and what to tell the submitter. `None` means "write nothing".
    let (document, words) = match decision.take {
        Take::Mine => (
            proposed_document(&intent.op).cloned(),
            "your version was used".to_owned(),
        ),
        Take::Theirs => (None, "the version already entered was kept".to_owned()),
        Take::Merged => (
            report.map(|r| r.merged.clone()),
            "combined with the version already entered".to_owned(),
        ),
        Take::Edited => (
            decision.doc.clone(),
            "replaced with a version somebody typed to settle it".to_owned(),
        ),
    };

    let settled = match (&intent.op, document) {
        // A deletion insisted on: carry it out.
        (IntentOp::PluginDelete { plugin_id, collection, doc_id, .. }, _)
            if decision.take == Take::Mine =>
        {
            let position = crate::plugin_http::delete_doc_inner(
                services, event, plugin_id, collection, doc_id, from, &submitter,
            )
            .await?;
            (IntentStatus::Applied, None, position)
        }
        (op, Some(doc)) => {
            let (Some(plugin_id), Some(collection)) = (op.plugin_id(), op.collection()) else {
                return Err(ApiError::BadRequest(
                    "this kind of change is not settled by choosing a version".into(),
                ));
            };
            let written = crate::plugin_http::write_doc(
                services,
                event,
                plugin_id,
                collection,
                op.doc_id().map(str::to_owned),
                doc,
                from,
                &submitter,
            )
            .await?;
            (IntentStatus::Merged, Some(written.doc), written.position)
        }
        // Keeping what is there writes nothing; the submission is refused, out loud.
        (_, None) => (IntentStatus::Rejected, None, None),
    };

    let (status, result, position) = settled;
    services
        .queue
        .decide(
            &event.slug,
            &intent.id,
            status,
            result,
            position,
            &words,
            &decision.by,
            actor,
        )
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?
        .ok_or(ApiError::NotFound)
}

/// The document a change asked for, where it named one.
fn proposed_document(op: &IntentOp) -> Option<&serde_json::Value> {
    match op {
        IntentOp::PluginCreate { doc, .. } | IntentOp::PluginUpdate { doc, .. } => Some(doc),
        IntentOp::PluginDelete { .. }
        | IntentOp::ReadoutSync { .. }
        | IntentOp::ReadoutAssign { .. }
        | IntentOp::ReadoutDecide { .. }
        | IntentOp::ReadoutPunch { .. }
        | IntentOp::ReadoutDelete { .. }
        | IntentOp::Job { .. } => None,
    }
}

/// Body of `POST {EVENTS_PATH}/{eid}/queue/outcomes`.
#[derive(Debug, Deserialize)]
pub struct ReportOutcomesRequest {
    pub instance_id: String,
    /// The epoch the master believes it holds. Checked against the live lease, so a
    /// machine whose claim lapsed cannot report on work it did while it thought it was
    /// still in charge.
    pub epoch: u64,
    pub outcomes: Vec<IntentOutcome>,
}

#[derive(Debug, Serialize)]
pub struct ReportOutcomesResponse {
    /// How many intents moved out of pending as a result.
    pub resolved: usize,
    /// Ids the queue has never heard of, so a master can stop retrying them.
    pub unknown: Vec<String>,
}

/// `POST {EVENTS_PATH}/{eid}/queue/outcomes` — the master says what it did.
///
/// This is what closes the loop for a client that queued a change in the cloud: until
/// the master reports, the client polling its receipt correctly sees "pending", because
/// pending is the truth.
async fn report_outcomes(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<ReportOutcomesRequest>,
) -> ApiResult<Json<ReportOutcomesResponse>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    services
        .master
        .authorize_master_write(&event.slug, &body.instance_id, body.epoch)
        .await
        .map_err(|e| ApiError::Conflict(serde_json::json!({ "error": e.to_string() })))?;

    let actor = Actor::from_claims(&claims);
    let mut resolved = 0;
    let mut unknown = Vec::new();
    for outcome in &body.outcomes {
        match services.queue.resolve(&event.slug, outcome, body.epoch, &actor).await {
            Ok(Some(_)) => {
                resolved += 1;
                crate::stats::measure(Some(&event.id), &outcome_name(outcome), 1.0);
            }
            Ok(None) => unknown.push(outcome.id.clone()),
            Err(e) => return Err(ApiError::BadRequest(e.to_string())),
        }
    }
    Ok(Json(ReportOutcomesResponse { resolved, unknown }))
}

// ---- copying from the master --------------------------------------------------

/// The live lease, but only when it is *this* process's.
///
/// The guard on every route a follower calls. Asking the cloud for the master's log answers with
/// the same 409 a misdirected write gets, naming the machine to ask instead — so a follower that
/// was talking to the right host yesterday finds today's on its own.
async fn as_master(services: &Services, event: &crate::event::Event) -> ApiResult<MasterLease> {
    match services.master.live(&event.slug).await? {
        Some(lease) if lease.instance_id == services.instance_id => Ok(lease),
        Some(lease) => Err(ApiError::Conflict(serde_json::json!({
            "error": format!("{} is running this event", lease.instance_name),
            "master": master_info(&lease),
            "queue_path": queue_path(&event.id),
        }))),
        None => Err(ApiError::Conflict(serde_json::json!({
            "error": "no machine is running this event, so there is nothing to copy from",
            "queue_path": queue_path(&event.id),
        }))),
    }
}

/// Whether `role` may read a plugin collection, answered once per collection.
///
/// A follower copies whole collections, and a collection it could not have listed is one
/// it must not receive by another route — the log carries the documents verbatim, so
/// handing it over unfiltered would be a way to read data the plugin declared private.
struct Readable {
    allowed: std::collections::HashMap<(String, String), bool>,
}

impl Readable {
    async fn for_role(role: crate::rbac::Role) -> ApiResult<Self> {
        let mut allowed = std::collections::HashMap::new();
        for format in crate::format_host::all() {
            for collection in format.collections() {
                allowed.insert(
                    (format.id().to_owned(), collection.name.clone()),
                    collection.read.satisfied_by(role),
                );
            }
        }
        Ok(Self { allowed })
    }

    fn may(&self, plugin_id: &str, collection: &str) -> bool {
        // A collection nobody declared cannot be read: an entry naming one is either a
        // plugin that has been removed or a name that was never valid, and neither is
        // something to hand out.
        *self
            .allowed
            .get(&(plugin_id.to_owned(), collection.to_owned()))
            .unwrap_or(&false)
    }

    fn keeps(&self, op: &crate::replication::ReplicatedOp) -> bool {
        use crate::replication::ReplicatedOp;
        match op {
            ReplicatedOp::DocWrite { plugin_id, collection, .. }
            | ReplicatedOp::DocDelete { plugin_id, collection, .. } => {
                self.may(plugin_id, collection)
            }
            // Punches are readable by anyone who can see the event, like the readout
            // route itself.
            ReplicatedOp::Readout { .. } | ReplicatedOp::ReadoutDelete { .. } => true,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct LogQuery {
    /// The session the follower believes it is on. Omitted on a first pull.
    #[serde(default)]
    pub session_id: Option<String>,
    /// The last position it stored. Omitted means "from the beginning".
    #[serde(default)]
    pub after_seq: Option<u64>,
    #[serde(default)]
    pub limit: Option<usize>,
    /// Who is asking. Recorded on the follower roll so the master knows who is copying.
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_name: Option<String>,
}

/// Most entries one pull carries. Enough that a follower catching up after a long gap
/// gets there in a few round trips, small enough that one response is not a race's worth
/// of documents in memory on both machines.
const LOG_PAGE_LIMIT: usize = 500;

/// `GET {EVENTS_PATH}/{eid}/master/log` — everything after a follower's cursor.
///
/// The pull half of replication, and the reason a client on the venue network never has
/// to go through the cloud to have a current copy: it asks the machine that is making the
/// changes, directly, for the changes it has not seen.
async fn read_log(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Query(query): Query<LogQuery>,
) -> ApiResult<Json<crate::replication::LogPage>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    let lease = as_master(&services, &event).await?;

    let cursor = query.session_id.as_ref().map(|session_id| crate::replication::LogPosition {
        session_id: session_id.clone(),
        seq: query.after_seq.unwrap_or(0),
    });
    let limit = query.limit.unwrap_or(LOG_PAGE_LIMIT).clamp(1, LOG_PAGE_LIMIT);

    let mut page = services
        .log
        .read(&event.slug, &lease.session_id, cursor.as_ref(), limit)
        .await?;

    let readable = Readable::for_role(role).await?;
    page.entries.retain(|entry| readable.keeps(&entry.op));

    // Recorded only once the page is built, so a request that failed on the way is not a
    // follower the master then waits for.
    if let Some(client_id) = query.client_id.as_deref().filter(|c| !c.trim().is_empty()) {
        services
            .followers
            .seen(
                &event.slug,
                crate::follower::FollowerKind::App,
                client_id,
                query.client_name.as_deref().unwrap_or(client_id),
            )
            .await?;
    }

    Ok(Json(page))
}

/// One document in a snapshot, in the same shape the master pushes to the cloud.
#[derive(Debug, Clone, Serialize)]
pub struct SnapshotDoc {
    pub plugin_id: String,
    pub collection: String,
    pub doc_id: String,
    pub doc: serde_json::Value,
}

/// Everything the master holds for an event, and the position it is current as of.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub session_id: String,
    pub epoch: u64,
    /// Apply this snapshot, then pull the log from here. Read *before* the documents,
    /// deliberately: a write that lands while the snapshot is being assembled gets a
    /// higher position and is therefore delivered again by the log. The reverse order
    /// would leave a write that landed mid-read in neither the snapshot nor the pull.
    pub position: crate::replication::LogPosition,
    pub documents: Vec<SnapshotDoc>,
    pub readouts: Vec<crate::readout::SiReadout>,
}

/// `GET {EVENTS_PATH}/{eid}/master/snapshot` — where a follower starts, and restarts.
///
/// Two situations that are one: a follower that has never copied this event, and one whose
/// cursor was invalidated by a change of master or by pruning. Both need the whole state and a
/// position to continue from, and a follower made to tell them apart would get the interesting
/// one wrong.
async fn read_snapshot(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Snapshot>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    let lease = as_master(&services, &event).await?;

    let session = services
        .master
        .sessions()
        .get(&event.slug, &lease.session_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    // Taken first; see the note on `Snapshot::position`.
    let position = crate::replication::LogPosition {
        session_id: session.id.clone(),
        seq: session.last_seq,
    };

    let readable = Readable::for_role(role).await?;
    let mut documents = Vec::new();
    for format in crate::format_host::all() {
        for collection in format.collections() {
            if !readable.may(format.id(), &collection.name) {
                continue;
            }
            let ns = crate::format_host::data_namespace(&event.slug, format.id(), &collection.name);
            for (_, doc) in services
                .events
                .core()
                .get_by_prefix::<serde_json::Value>(&ns, "", "$")
                .await?
            {
                let Some(doc_id) = doc.get("id").and_then(|v| v.as_str()).map(str::to_owned) else {
                    continue;
                };
                documents.push(SnapshotDoc {
                    plugin_id: format.id().to_owned(),
                    collection: collection.name.clone(),
                    doc_id,
                    doc,
                });
            }
        }
    }

    Ok(Json(Snapshot {
        session_id: session.id,
        epoch: session.epoch,
        position,
        documents,
        readouts: services.readouts.list(&event.slug).await?,
    }))
}

/// Body of `POST {EVENTS_PATH}/{eid}/master/ack`.
#[derive(Debug, Deserialize)]
pub struct AckRequest {
    pub client_id: String,
    #[serde(default)]
    pub client_name: Option<String>,
    pub session_id: String,
    pub seq: u64,
}

/// `POST {EVENTS_PATH}/{eid}/master/ack` — a follower says what it has stored.
///
/// What the delivery mechanism rests on: the master re-sends anything unacknowledged, so a
/// follower that reads a page and dies before writing it gets the same entries again, and it
/// prunes only below what *everyone* has confirmed.
///
/// Always registered as an app — the cloud's cursor is written by the master's own push path,
/// and nothing arriving here may claim to be it.
async fn record_ack(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<AckRequest>,
) -> ApiResult<Json<crate::follower::Follower>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    as_master(&services, &event).await?;

    let follower = services
        .followers
        .ack(
            &event.slug,
            crate::follower::FollowerKind::App,
            &body.client_id,
            body.client_name.as_deref().unwrap_or(&body.client_id),
            &crate::replication::LogPosition { session_id: body.session_id, seq: body.seq },
        )
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(Json(follower))
}

/// One follower as the interface shows it: what it is, and how far behind.
#[derive(Debug, Clone, Serialize)]
pub struct FollowerStatus {
    #[serde(flatten)]
    pub follower: crate::follower::Follower,
    /// Changes this follower has not confirmed yet.
    pub behind: u64,
    /// Whether it has said anything recently enough to still be waited for. The cloud
    /// always is.
    pub live: bool,
}

/// Who is copying this event, with the cloud kept out of the list.
#[derive(Debug, Clone, Serialize)]
pub struct FollowersResponse {
    pub session_id: String,
    /// The master's high-water position, which every `behind` is measured against.
    pub head_seq: u64,
    /// steel_online. Its lag is the one that means everybody not at the venue is looking
    /// at a stale copy, which is why it is a field of its own and not a row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud: Option<FollowerStatus>,
    pub apps: Vec<FollowerStatus>,
}

/// `GET {EVENTS_PATH}/{eid}/master/followers` — who has what, and who is behind.
async fn list_followers(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<FollowersResponse>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }

    let session = services.master.live_session(&event.slug).await?;
    let (session_id, head_seq) =
        session.map(|s| (s.id, s.last_seq)).unwrap_or_else(|| (String::new(), 0));
    let roll = services.followers.roll(&event.slug).await?;
    let now = chrono::Utc::now();
    let status = |follower: crate::follower::Follower| FollowerStatus {
        behind: follower.behind(&session_id, head_seq),
        live: follower.is_live_at(now),
        follower,
    };

    let cloud = roll.cloud.map(&status);
    let apps = roll.apps.into_iter().map(&status).collect();
    Ok(Json(FollowersResponse { session_id, head_seq, cloud, apps }))
}

/// `GET {EVENTS_PATH}/{eid}/master/sessions` — the periods this event has been run in.
///
/// Newest first, closed ones included. What answers "who was in charge when this went
/// wrong, and how much did they change" after the fact — the log itself is prunable, but
/// the session record is the summary that outlives it.
async fn list_sessions(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<Vec<crate::session::MasterSession>>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(services.master.sessions().list(&event.slug).await?))
}

// ---- applying ----------------------------------------------------------------

/// Replays one intent through the ordinary write path and records what happened.
///
/// Deliberately the same `write_doc` a direct request reaches, so the format's `validate` runs
/// and the trail records it attributed to whoever submitted the intent, not to the machine
/// replaying it — otherwise the trail becomes a record of which transport was used. A refused
/// write is not an error to the caller: the intent is marked rejected with the reason.
pub(crate) async fn apply_intent(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
    epoch: u64,
    actor: &Actor,
) -> ApiResult<ChangeIntent> {
    let report = apply_intent_op(services, event, intent).await;
    Ok(services
        .queue
        .resolve(&event.slug, &report, epoch, actor)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?
        .unwrap_or_else(|| intent.clone()))
}

/// Carries out one intent and says what became of it, without touching any queue.
///
/// Split from [`apply_intent`] because the master reaches it from two directions resolving
/// different queues — a change handed over the venue network resolves in its own, one collected
/// from the cloud is reported back up — and *how the change is made* must not differ.
pub(crate) async fn apply_intent_op(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
) -> IntentOutcome {
    apply_intent_op_after(services, event, intent, None).await
}

/// [`apply_intent_op`], told which creates were refused earlier in the same batch.
pub(crate) async fn apply_intent_op_after(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
    refused: Option<&std::collections::HashMap<String, String>>,
) -> IntentOutcome {
    match refused_dependency(services, event, intent, refused).await {
        Ok(Some(why)) => {
            return IntentOutcome {
                id: intent.id.clone(),
                status: IntentStatus::Rejected,
                result: None,
                error: Some(why),
                position: None,
                conflict: None,
                decision: None,
            };
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(intent = %intent.id, error = ?e, "could not check what this change depends on"),
    }
    // Attributed to the submitter: they asked for it, the master only carried it out — and
    // under the act they submitted it as, so the history keeps its name and its device.
    let submitter = match &intent.operation {
        Some(operation) => Actor::user(&intent.submitted_by).during(operation.clone()),
        None => Actor::user(&intent.submitted_by),
    };
    let from = Some(intent.id.as_str());

    let outcome = match &intent.op {
        IntentOp::PluginCreate { plugin_id, collection, doc } => {
            create_with_its_id(services, event, plugin_id, collection, doc, from, &submitter).await
        }
        IntentOp::Job { request } => run_queued_job(services, event, intent, request).await,
        IntentOp::PluginUpdate { plugin_id, collection, doc_id, doc, base } => {
            match merged_document(services, event, plugin_id, collection, doc_id, doc, base.as_ref())
                .await
            {
                Ok(Ok((document, status, decision))) => crate::plugin_http::write_doc(
                    services,
                    event,
                    plugin_id,
                    collection,
                    Some(doc_id.clone()),
                    document,
                    from,
                    &submitter,
                )
                .await
                .map(|w| Decided::in_data(status, Some(w.doc), w.position, decision)),
                // Not an error: a change nobody can apply without a person saying which
                // version is right is a *question*, and it is answered by asking it.
                Ok(Err(report)) => Ok(Decided::conflict(report)),
                Err(e) => Err(e),
            }
        }
        IntentOp::PluginDelete { plugin_id, collection, doc_id, base } => {
            let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
            match services.events.core().get::<serde_json::Value>(&ns, doc_id).await {
                Ok(current) => match crate::merge::delete_is_safe(base.as_ref(), current.as_ref()) {
                    Ok(()) => crate::plugin_http::delete_doc_inner(
                        services, event, plugin_id, collection, doc_id, from, &submitter,
                    )
                    .await
                    .map(|position| Decided::in_data(IntentStatus::Applied, None, position, None)),
                    Err(report) => Ok(Decided::conflict(report)),
                },
                Err(e) => Err(ApiError::Internal(e)),
            }
        }
        // What the desk says about a read, carried out here as the direct routes would:
        // replicated, under the submitter's name. A read the queue has not brought here yet
        // is refused by name — its own `readout_sync` was submitted first and is applied first.
        IntentOp::ReadoutAssign { readout_id, competitor_id, stage_id } => {
            let competitor = competitor_id.as_deref().map(str::trim).filter(|id| !id.is_empty());
            match crate::replication::assign_readout(services, event, readout_id, competitor, from, &submitter).await {
                Ok(Some((mut read, mut position))) => {
                    let mut failed = None;
                    if let Some(stage) = stage_id.as_deref().map(str::trim) {
                        let wanted = (!stage.is_empty()).then_some(stage);
                        match crate::replication::stage_readout(services, event, readout_id, wanted, from, &submitter).await {
                            Ok(Some((filed, at))) => {
                                read = filed;
                                position = at.or(position);
                            }
                            Ok(None) => failed = Some(ApiError::NotFound),
                            Err(e) => failed = Some(ApiError::Internal(e)),
                        }
                    }
                    match failed {
                        Some(e) => Err(e),
                        None => Ok(Decided::in_data(IntentStatus::Applied, serde_json::to_value(&read).ok(), position, None)),
                    }
                }
                Ok(None) => Err(ApiError::BadRequest(format!("no card read {readout_id} here"))),
                Err(e) => Err(ApiError::Internal(e)),
            }
        }
        IntentOp::ReadoutDecide { readout_id, in_results } => {
            match crate::replication::decide_readout(services, event, readout_id, *in_results, from, &submitter).await {
                Ok(Some((read, position))) => {
                    Ok(Decided::in_data(IntentStatus::Applied, serde_json::to_value(&read).ok(), position, None))
                }
                Ok(None) => Err(ApiError::BadRequest(format!("no card read {readout_id} here"))),
                Err(e) => Err(ApiError::Internal(e)),
            }
        }
        IntentOp::ReadoutPunch { readout_id, control, timestamp } => {
            match crate::replication::punch_readout(services, event, readout_id, control, *timestamp, from, &submitter).await {
                Ok(Some((read, position))) => {
                    Ok(Decided::in_data(IntentStatus::Applied, serde_json::to_value(&read).ok(), position, None))
                }
                Ok(None) => Err(ApiError::BadRequest(format!("no card read {readout_id} here"))),
                Err(e) => Err(ApiError::BadRequest(e.to_string())),
            }
        }
        IntentOp::ReadoutDelete { readout_id } => {
            match crate::replication::delete_readout(services, event, readout_id, from, &submitter).await {
                Ok(Some(position)) => Ok(Decided::in_data(IntentStatus::Applied, None, position, None)),
                // Already gone is what was asked for.
                Ok(None) => Ok(Decided::in_data(IntentStatus::Applied, None, None, None)),
                Err(e) => Err(ApiError::Internal(e)),
            }
        }
        IntentOp::ReadoutSync { readouts } => {
            let mut stored = 0;
            let mut last = None;
            let mut failure = None;
            for readout in readouts {
                match crate::replication::record_readout(
                    services,
                    event,
                    readout.clone(),
                    from,
                    &submitter,
                )
                .await
                {
                    Ok((_, position)) => {
                        stored += 1;
                        // The last punch of the batch: a client waiting on the receipt
                        // needs one position to compare, and the batch is not complete
                        // until its final entry is in the log.
                        last = position.or(last);
                    }
                    Err(e) => {
                        failure = Some(ApiError::BadRequest(e.to_string()));
                        break;
                    }
                }
            }
            match failure {
                Some(e) => Err(e),
                None => Ok(Decided::in_data(
                    IntentStatus::Applied,
                    Some(serde_json::json!({ "stored": stored })),
                    last,
                    None,
                )),
            }
        }
    };

    match outcome {
        Ok(decided) => IntentOutcome {
            id: intent.id.clone(),
            status: decided.status,
            result: decided.result,
            error: None,
            position: decided.position,
            conflict: decided.conflict,
            decision: decided.decision,
        },
        Err(e) => IntentOutcome {
            id: intent.id.clone(),
            status: IntentStatus::Rejected,
            result: None,
            error: Some(error_text(e)),
            position: None,
            conflict: None,
            decision: None,
        },
    }
}

/// What applying one intent concluded, before it becomes an [`IntentOutcome`].
struct Decided {
    status: IntentStatus,
    result: Option<serde_json::Value>,
    position: Option<crate::replication::LogPosition>,
    conflict: Option<crate::merge::ConflictReport>,
    /// What happened, in words the submitter can read. `None` where the status says it
    /// all — "applied" needs no gloss.
    decision: Option<String>,
}

impl Decided {
    fn in_data(
        status: IntentStatus,
        result: Option<serde_json::Value>,
        position: Option<crate::replication::LogPosition>,
        decision: Option<String>,
    ) -> Self {
        Self { status, result, position, conflict: None, decision }
    }

    fn conflict(report: crate::merge::ConflictReport) -> Self {
        Self {
            status: IntentStatus::Conflicted,
            result: None,
            position: None,
            decision: Some(report.describe()),
            conflict: Some(report),
        }
    }
}

/// The document an update should actually write, given what is there now.
///
/// The outer `Result` is a failure to read; the inner one is the answer: a document to
/// write, or a disagreement for a person to settle. Two levels because they are genuinely
/// different — one is this machine failing, the other is this machine working correctly
/// and declining to guess.
/// A job somebody queued, worked out against this machine's current data and run to its
/// end before the receipt is written, so the receipt says how it went. Planned under the
/// role stamped where it was submitted — this machine's membership may be older.
async fn run_queued_job(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
    request: &crate::jobs_http::JobRequest,
) -> ApiResult<Decided> {
    let Some(role) = intent.submitted_role else {
        return Err(ApiError::BadRequest("this job carries no role to run it under".into()));
    };
    let job = crate::jobs_http::plan_job(services, event, role, &intent.submitted_by, request).await?;
    let job = services.jobs.run_inline(services, job).await?;
    let summary = serde_json::to_value(&job).unwrap_or(serde_json::Value::Null);
    match job.status {
        crate::jobs::JobStatus::Done => Ok(Decided::in_data(IntentStatus::Applied, Some(summary), None, None)),
        _ => Err(ApiError::BadRequest(
            job.error.unwrap_or_else(|| "the job did not finish".to_owned()),
        )),
    }
}

/// A queued create, under the id its submitter chose when it names one.
///
/// The id is what lets a client edit, or link to, a document it created while the change was
/// still waiting (`docs/BORROWING_MASTER.md`, *Identity of what does not exist yet*). A create
/// naming an id that is already taken is refused, not turned into an overwrite — unless what
/// is there already says everything the create says, which is the same create applied once
/// before (a borrower that applied it and died before reporting, say), and is an answer
/// rather than a second document.
async fn create_with_its_id(
    services: &Services,
    event: &crate::event::Event,
    plugin_id: &str,
    collection: &str,
    doc: &serde_json::Value,
    from: Option<&str>,
    submitter: &Actor,
) -> ApiResult<Decided> {
    let id = doc.get("id").and_then(|v| v.as_str()).filter(|id| !id.is_empty());
    if let Some(id) = id {
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || id.len() > 128 {
            return Err(ApiError::BadRequest("a document id is letters, digits, - and _".into()));
        }
        let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
        if let Some(existing) = services.events.core().get::<serde_json::Value>(&ns, id).await? {
            let same = doc
                .as_object()
                .is_some_and(|fields| fields.iter().all(|(k, v)| existing.get(k) == Some(v)));
            return if same {
                Ok(Decided::in_data(IntentStatus::Applied, Some(existing), None, None))
            } else {
                Err(ApiError::BadRequest(format!("there is already a document with the id {id}")))
            };
        }
    }
    crate::plugin_http::write_doc(
        services,
        event,
        plugin_id,
        collection,
        id.map(str::to_owned),
        doc.clone(),
        from,
        submitter,
    )
    .await
    .map(|w| Decided::in_data(IntentStatus::Applied, Some(w.doc), w.position, None))
}

/// Whether the person who submitted a change may still make it, asked of this server's
/// copy of the race at the moment it is about to be applied.
///
/// A change can wait: in the cloud's queue for a borrower, or in it for the cloud after a
/// loan. A helper whose role was taken away meanwhile does not get it applied. Asked where
/// the change waited, because that server holds the membership it was submitted against —
/// a borrower's copy follows the cloud's only once a minute (`MasterAgent::refresh_access`).
pub(crate) async fn still_allowed(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
) -> ApiResult<Result<(), String>> {
    let role = crate::events_http::role_of_uid(services, event, &intent.submitted_by).await?;
    let refusal = "the role this change was submitted under no longer allows it".to_owned();
    let Some(role) = role else {
        return Ok(Err(refusal));
    };
    Ok(match require_capability_for(services, &intent.op, role).await {
        Ok(()) => Ok(()),
        Err(ApiError::Forbidden) => Err(refusal),
        Err(e) => return Err(e),
    })
}

/// Why this change cannot apply because the create it addresses was refused or withdrawn, if
/// so: asked of this server's queue, and of `also` — creates refused in the batch being
/// applied, which the borrower knows of before the cloud does. Only for a document that does
/// not exist here, so an edit of something that came into being another way still applies.
pub(crate) async fn refused_dependency(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
    also: Option<&std::collections::HashMap<String, String>>,
) -> ApiResult<Option<String>> {
    let Some((plugin_id, collection, doc_id)) = intent.op.target() else {
        return Ok(None);
    };
    if intent.op.created_id().is_some() {
        return Ok(None);
    }
    let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
    if services.events.core().get::<serde_json::Value>(&ns, doc_id).await?.is_some() {
        return Ok(None);
    }
    if let Some(create) = also.and_then(|m| m.get(&refusal_key(plugin_id, collection, doc_id))) {
        return Ok(Some(crate::change_queue::depends_on_refused(create)));
    }
    let intents = services.queue.list(&event.slug).await?;
    Ok(crate::change_queue::refused_create(&intents, &intent.op)
        .map(|create| crate::change_queue::depends_on_refused(&create.id)))
}

/// The key [`refused_dependency`]'s `also` is looked up by.
pub(crate) fn refusal_key(plugin_id: &str, collection: &str, doc_id: &str) -> String {
    format!("{plugin_id}/{collection}/{doc_id}")
}

/// Rejects, where it waited, a change its submitter may no longer make, or one whose create
/// was refused. `true` when it did.
async fn refuse_if_no_longer_allowed(
    services: &Services,
    event: &crate::event::Event,
    intent: &ChangeIntent,
    epoch: u64,
) -> ApiResult<bool> {
    let why = match still_allowed(services, event, intent).await? {
        Err(why) => why,
        Ok(()) => match refused_dependency(services, event, intent, None).await? {
            Some(why) => why,
            None => return Ok(false),
        },
    };
    let outcome = IntentOutcome {
        id: intent.id.clone(),
        status: IntentStatus::Rejected,
        result: None,
        error: Some(why),
        position: None,
        conflict: None,
        decision: None,
    };
    services
        .queue
        .resolve(&event.slug, &outcome, epoch, &Actor::system())
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(true)
}

/// Refuses a direct write on the machine running the race: during a loan every change is a
/// queued one, here as anywhere, so it gets the base, the merge, the order and the receipt.
/// `use_queue` tells the client to send the same change to the queue on this same server.
/// `docs/BORROWING_MASTER.md`, *The rule: one door*.
pub async fn require_queued_write(services: &Services, event: &crate::event::Event) -> ApiResult<()> {
    if let Some(lease) = services.master.live(&event.slug).await?
        && lease.instance_id == services.instance_id
        && lease.phase == LeasePhase::Borrowed
    {
        return Err(ApiError::Conflict(serde_json::json!({
            "error": "while this machine is running the race, changes go through its queue",
            "use_queue": true,
            "master": master_info(&lease),
            "queue_path": queue_path(&event.id),
        })));
    }
    Ok(())
}

async fn merged_document(
    services: &Services,
    event: &crate::event::Event,
    plugin_id: &str,
    collection: &str,
    doc_id: &str,
    proposed: &serde_json::Value,
    base: Option<&serde_json::Value>,
) -> ApiResult<Result<(serde_json::Value, IntentStatus, Option<String>), crate::merge::ConflictReport>>
{
    let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
    let current: Option<serde_json::Value> = services.events.core().get(&ns, doc_id).await?;

    Ok(match crate::merge::three_way(base, current.as_ref(), proposed) {
        crate::merge::Merge::Clean(doc) => Ok((doc, IntentStatus::Applied, None)),
        crate::merge::Merge::Unchecked(doc) => Ok((
            doc,
            IntentStatus::Applied,
            // Said out loud rather than passed over: this one was not checked against
            // anything, so it may have overwritten an edit nobody will now find.
            current.is_some().then(|| {
                "applied without checking what it replaced — the change carried no base"
                    .to_owned()
            }),
        )),
        crate::merge::Merge::Merged { doc, kept, applied } => {
            tracing::info!(
                event = %event.slug,
                collection,
                doc = %doc_id,
                ?kept,
                ?applied,
                "merged a concurrent edit"
            );
            let decision = if kept.is_empty() {
                None
            } else {
                Some(format!(
                    "combined with somebody else's edit; theirs kept: {}",
                    kept.join(", ")
                ))
            };
            Ok((doc, IntentStatus::Merged, decision))
        }
        crate::merge::Merge::Conflict(report) => {
            tracing::warn!(
                event = %event.slug,
                collection,
                doc = %doc_id,
                fields = ?report.fields,
                "a change needs a person to decide"
            );
            Err(report)
        }
    })
}

/// A failed write as a sentence the submitter can read.
pub(crate) fn error_text(e: ApiError) -> String {
    match e {
        ApiError::BadRequest(msg) | ApiError::TooManyRequests(msg) => msg,
        ApiError::Invalid(invalid) => invalid.message,
        ApiError::Forbidden => "not allowed".to_owned(),
        ApiError::PasswordRequired { .. } => "the event's password is needed".to_owned(),
        ApiError::NotFound => "no such collection".to_owned(),
        ApiError::Conflict(body) => body.to_string(),
        ApiError::Internal(e) => format!("{e:#}"),
    }
}

/// Checks the submitter could have made this write themselves.
async fn require_capability_for(
    _services: &Services,
    op: &IntentOp,
    role: crate::rbac::Role,
) -> ApiResult<()> {
    if let IntentOp::Job { request } = op {
        return crate::jobs_http::job_allowed(request, role);
    }
    // Deleting timing data is an edit to the record of the race, as on the direct route.
    if let IntentOp::ReadoutDelete { .. } = op {
        return if role.can_manage() { Ok(()) } else { Err(ApiError::Forbidden) };
    }
    let (Some(plugin_id), Some(collection)) = (op.plugin_id(), op.collection()) else {
        // A readout sync, which is the recording capability — the same bar the direct
        // readout route applies.
        return if role.can_record() { Ok(()) } else { Err(ApiError::Forbidden) };
    };

    let spec = crate::format_host::native(plugin_id)
        .and_then(|format| format.collection(collection))
        .ok_or(ApiError::NotFound)?;
    let needed = if op.is_delete() { spec.delete } else { spec.write };
    if needed.satisfied_by(role) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

// ---- enforcement -------------------------------------------------------------

/// Refuses a write to an event that belongs to another machine.
///
/// Three outcomes:
///
/// * no live claim — the cloud is authoritative, write normally;
/// * a live claim held by *this* process — this is the master, write normally;
/// * a live claim held by another — 409 naming the holder and where to send it instead.
///
/// # The lock on a mastered event, and what it does not cover
///
/// While a machine holds the lease the deployment is a **mirror**: every write belonging to the
/// race is refused — format data, readouts, readout routing, jobs, an import — which is what
/// makes the machine's copy authoritative rather than merely usual.
///
/// Administration of the event *document* still works: renaming, visibility, membership, org
/// grants. Nothing there is replicated (the push carries documents and readouts, never the
/// event), so there is no conflict to prevent — and locking membership would be a deadlock, a
/// helper needing a role before they can reach the machine at all.
///
/// Deleting is the exception and goes through this: it destroys a race somebody is running, and
/// the machine would discover it by its next push failing.
///
/// A refusal carries `master` and `queue_path`, so a client knows the machine to ask and the
/// queue it drains.
pub async fn require_writable(
    services: &Services,
    event: &crate::event::Event,
) -> ApiResult<()> {
    let Some(lease) = services.master.live(&event.slug).await? else {
        return Ok(());
    };
    // Changing hands: nobody writes directly, the borrower included — see `LeasePhase`.
    // Asked first, so the holder hears it too.
    if lease.phase != LeasePhase::Borrowed {
        return Err(frozen(&event.id, &lease));
    }
    if lease.instance_id == services.instance_id {
        return Ok(());
    }
    // Two different refusals wear the same 409: "send it to that machine instead", and
    // "that machine is not taking anything from out here". Saying which spares the client
    // a second round trip to the queue only to be refused there.
    if !lease.accepts_cloud_changes {
        return Err(ApiError::Conflict(serde_json::json!({
            "error": format!(
                "{} is running this event on the venue's own network, and is not taking \
                 changes over the internet.",
                lease.instance_name
            ),
            "offline_only": true,
            "master": master_info(&lease),
            "queue_path": queue_path(&event.id),
        })));
    }
    Err(ApiError::Conflict(serde_json::json!({
        "error": format!("{} is running this event", lease.instance_name),
        "master": master_info(&lease),
        "queue_path": queue_path(&event.id),
    })))
}

/// The longest a borrower's collection is held open.
pub const LONG_POLL_MAX_SECONDS: u64 = 25;
/// How often a held collection looks again when nothing woke it — the fallback behind
/// `live::queue_waiter`. A queue read is one prefix scan.
const LONG_POLL_STEP: std::time::Duration = std::time::Duration::from_millis(1000);

/// The refusal while a race changes hands. `retry: true` because the window is seconds
/// long and the same change, sent again, will be taken.
fn frozen(event_id: &str, lease: &MasterLease) -> ApiError {
    let error = match lease.phase {
        LeasePhase::Lending => format!("the race is moving to {}; try again in a moment", lease.instance_name),
        _ => format!("{} is handing the race back; try again in a moment", lease.instance_name),
    };
    ApiError::Conflict(serde_json::json!({
        "error": error,
        "frozen": lease.phase,
        "retry": true,
        "master": master_info(lease),
        "queue_path": queue_path(event_id),
    }))
}

/// Refuses a change offered to a server that is not the master, for a race whose master
/// takes changes only from the venue's own network.
///
/// The master itself is never refused — it is the machine the change was going to — nor is a
/// server with no live lease, where the cloud is the record. The refusal carries `offline_only`
/// so a client can tell it from the ordinary "somebody else is running this event" conflict,
/// which is an instruction to queue rather than a refusal to take anything.
async fn refuse_if_closed_to_the_cloud(
    services: &Services,
    event: &crate::event::Event,
) -> ApiResult<()> {
    let Some(lease) = services.master.live(&event.slug).await? else {
        return Ok(());
    };
    if lease.instance_id == services.instance_id || lease.accepts_cloud_changes {
        return Ok(());
    }
    Err(ApiError::Conflict(serde_json::json!({
        "error": format!(
            "{} is running this event on the venue's own network, and is not taking \
             changes over the internet. Changes have to be made from a machine on that \
             network.",
            lease.instance_name
        ),
        "offline_only": true,
        "master": master_info(&lease),
        "queue_path": queue_path(&event.id),
    })))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::master::HANDOFF_GRACE_SECONDS;
    use crate::{attach_events, attach_plugins, attach_readouts, http, SuperAdmins};
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";
    const ROOT: &str = "root-uid";

    pub(crate) fn app(services: Arc<Services>) -> Router {
        let r = attach_events(http::router(), services.clone());
        let r = attach_plugins(r, services.clone());
        let r = attach_readouts(r, services.clone());
        let r = attach_master(r, services.clone());
        // Mounted here too, so the tests exercise the routes as they are actually
        // served rather than a subset that happens to be enough.
        let r = crate::handover::attach_handover(r, services.clone());
        let r = crate::export_http::attach_export(r, services.clone());
        let r = crate::venue_http::attach_venue(r, services.clone());
        // Mounted exactly as steel_app mounts it, so the tests see the venue policy —
        // "only the machine running the race hands plugins out" — and not a laxer one.
        // The history, which several of these tests read back — and which both binaries
        // mount, so leaving it out here would test a router nothing actually serves.
        let r = crate::attach_audit(r, services.clone());
        http::attach_auth(
            r,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        )
    }

    pub(crate) fn token(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10, "exp": now + 3600,
        }))
    }

    /// Services standing in for one machine, with a known instance id so a test can say
    /// "this process is the master" or "another one is".
    pub(crate) fn services_named(instance: &str) -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = SuperAdmins::new([ROOT.to_owned()], []);
        let mut s = Services::with_super_admins(core, admins);
        s.instance_id = instance.to_owned();
        (Arc::new(s), dir)
    }

    /// [`services_named`] as steel_online: the record of a race nobody has borrowed, so a
    /// change queued with no lease is applied here rather than left waiting.
    pub(crate) fn cloud_named(instance: &str) -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = SuperAdmins::new([ROOT.to_owned()], []);
        let mut s = Services::with_super_admins(core, admins);
        s.instance_id = instance.to_owned();
        s.cloud = true;
        (Arc::new(s), dir)
    }

    /// One request, as a client that follows `use_queue` the way the format host does: a
    /// direct write the machine running the race refuses is sent again, as the same change,
    /// to its queue, and answered in the shape the direct route would have used. A test
    /// about the refusal itself calls [`req_raw`].
    pub(crate) async fn req(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let (status, answer) = req_raw(services, method, uri, uid, body.clone()).await;
        if status != StatusCode::CONFLICT || answer["use_queue"] != true {
            return (status, answer);
        }
        // `/api/events/{eid}/plugins/{pid}/data/{collection}[/{id}]`
        let parts: Vec<&str> = uri.split('?').next().unwrap_or(uri).split('/').collect();
        let (eid, pid, collection, id) =
            (parts[3], parts[5], parts[7], parts.get(8).map(|s| s.to_string()));
        let mut op = match (method, id) {
            ("POST", None) => json!({ "kind": "plugin_create", "doc": body.unwrap_or_default() }),
            ("PUT" | "PATCH", Some(id)) => {
                let mut doc = body.unwrap_or_default();
                if method == "PATCH" {
                    let ns = crate::format_host::data_namespace(
                        &services.events.get(eid).await.unwrap().unwrap().slug,
                        pid,
                        collection,
                    );
                    let mut current: serde_json::Value =
                        services.events.core().get(&ns, &id).await.unwrap().unwrap_or_default();
                    if let (Some(c), Some(d)) = (current.as_object_mut(), doc.as_object()) {
                        c.extend(d.clone());
                    }
                    doc = current;
                }
                json!({ "kind": "plugin_update", "doc_id": id, "doc": doc })
            }
            ("DELETE", Some(id)) => json!({ "kind": "plugin_delete", "doc_id": id }),
            _ => return (status, answer),
        };
        op["id"] = json!(uuid::Uuid::new_v4().simple().to_string());
        op["plugin_id"] = json!(pid);
        op["collection"] = json!(collection);
        let (queued, intent) =
            req_raw(services, "POST", &format!("{EVENTS_PATH}/{eid}/queue"), uid, Some(op)).await;
        if !queued.is_success() {
            return (queued, intent);
        }
        match intent["status"].as_str() {
            Some("applied" | "merged") => match method {
                "POST" => (StatusCode::CREATED, intent["result"].clone()),
                "DELETE" => (StatusCode::NO_CONTENT, serde_json::Value::Null),
                _ => (StatusCode::OK, intent["result"].clone()),
            },
            Some("conflicted") => (StatusCode::CONFLICT, intent),
            _ => (StatusCode::BAD_REQUEST, json!({ "error": intent["error"] })),
        }
    }

    /// One request, exactly as answered.
    pub(crate) async fn req_raw(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        req_with(services, method, uri, uid, body, &[]).await
    }

    /// [`req_raw`] with headers of its own — an act's label, a device.
    pub(crate) async fn req_with(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<serde_json::Value>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, serde_json::Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        if let Some(uid) = uid {
            builder = builder.header("authorization", format!("Bearer {}", token(uid)));
        }
        builder = builder.header("content-type", "application/json");
        let request = match body {
            Some(v) => builder.body(Body::from(v.to_string())).unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(request).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    /// An event owned by `alice`, running the orienteering format.
    pub(crate) async fn ready_event(services: &Arc<Services>) -> String {
        let (status, event) = req(
            services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Cup",
                "schema": {
                    "plugin_id": "multiday",
                    "schema_id": "individual",
                    "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
                },
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        event["id"].as_str().unwrap().to_owned()
    }

    /// A claim that **opens** the race to changes made through the cloud.
    ///
    /// Said explicitly because a fresh claim is closed (`accepts_by_default`) and almost every
    /// test below is about the queue, which describes a race somebody has opened. Tests about a
    /// *closed* race close it explicitly; [`a_fresh_claim_is_closed_to_the_internet`] holds the
    /// default itself.
    pub(crate) fn claim_body(instance: &str) -> serde_json::Value {
        json!({
            "instance_id": instance,
            "instance_name": "finish laptop",
            "lan_url": "http://192.168.1.44:1421",
            "accepts_cloud_changes": true,
        })
    }

    /// Claims as a machine does and finishes the loan: `PUT master`, then `POST
    /// master/borrowed` when the claim was granted to `body`'s instance. What a test that is
    /// about a running race means by "claim"; one about the hand-over itself calls the two
    /// routes separately. Answers with the claim's status and the state after both.
    pub(crate) async fn borrow(
        services: &Arc<Services>,
        url: &str,
        uid: &str,
        body: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        let (status, state) = req(services, "PUT", url, Some(uid), Some(body.clone())).await;
        if !status.is_success() || state["master"]["instance_id"] != body["instance_id"] {
            return (status, state);
        }
        let (_, borrowed) = req(
            services,
            "POST",
            &format!("{url}/borrowed"),
            Some(uid),
            Some(json!({ "instance_id": body["instance_id"], "epoch": state["master"]["epoch"] })),
        )
        .await;
        (status, if borrowed["master"].is_object() { borrowed } else { state })
    }

    /// The same claim, left as it comes: shut to anything not on the venue's network.
    pub(crate) fn plain_claim_body(instance: &str) -> serde_json::Value {
        json!({
            "instance_id": instance,
            "instance_name": "finish laptop",
            "lan_url": "http://192.168.1.44:1421",
        })
    }

    pub(crate) fn entry_intent(id: &str, name: &str) -> serde_json::Value {
        json!({
            "id": id,
            "kind": "plugin_create",
            "plugin_id": "multiday",
            "collection": "competitors",
            "doc": { "name": name, "category_id": "cat-1" },
        })
    }

    #[tokio::test]
    async fn an_unmastered_event_says_so_and_takes_writes_directly() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;

        let (status, state) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/master"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(state["master"].is_null(), "nobody is running it yet");
        assert_eq!(state["is_master"], false);

        let url = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let (status, _) = req(&services, "POST", &url, Some("alice"), Some(json!({ "name": "M21" }))).await;
        assert_eq!(status, StatusCode::CREATED, "the cloud is authoritative");
    }

    #[tokio::test]
    async fn claiming_needs_manage_and_announces_the_holder() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let url = format!("{EVENTS_PATH}/{eid}/master");

        // A viewer added to the event cannot take the race off the people running it.
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/wanda"),
            Some("alice"),
            Some(json!({ "role": "viewer" })),
        )
        .await;
        let (status, _) = borrow(&services, &url, "wanda", claim_body("laptop-a")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "forbidden is answered as not found");

        let (status, state) = borrow(&services, &url, "alice", claim_body("laptop-a")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["master"]["instance_id"], "laptop-a");
        assert_eq!(state["master"]["epoch"], 1);
        // Everyone asking who is in charge now gets the same answer, which is how a
        // client that was mid-race finds out a master appeared.
        let (_, seen) = req(&services, "GET", &url, Some("wanda"), None).await;
        assert_eq!(seen["master"]["instance_name"], "finish laptop");
        assert_eq!(seen["master"]["lan_url"], "http://192.168.1.44:1421");
    }

    #[tokio::test]
    async fn a_mastered_event_refuses_race_writes_and_says_where_to_send_them() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;

        let url = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let (status, body) = req(&services, "POST", &url, Some("alice"), Some(json!({ "name": "M21" }))).await;
        assert_eq!(status, StatusCode::CONFLICT);
        // The refusal has to be actionable: who has it, and where the change goes.
        assert_eq!(body["master"]["instance_id"], "laptop-a");
        assert_eq!(body["master"]["lan_url"], "http://192.168.1.44:1421");
        assert_eq!(body["queue_path"], format!("{EVENTS_PATH}/{eid}/queue"));

        // Punches are race data too.
        let (status, _) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            Some("alice"),
            Some(json!({ "readouts": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn administering_the_event_still_works_while_it_is_mastered() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;

        // Mastership is about race data, not about who owns the event. None of this is
        // replicated — the push carries plugin documents and readouts, never the event —
        // so there is nothing for a later push to overwrite, and locking membership would
        // be a deadlock: a helper needs a role before they can reach the machine at all.
        let (status, _) = req(
            &services,
            "PATCH",
            &format!("{EVENTS_PATH}/{eid}"),
            Some("alice"),
            Some(json!({ "name": "Cup, renamed" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/bela"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Deleting is the one that does not. It destroys a race a machine is in the middle
        // of running, and that machine would find out by its next push failing.
        let (status, body) =
            req(&services, "DELETE", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            body["master"]["instance_id"] == "laptop-a",
            "the refusal names the machine to go to: {body}"
        );

        // And once the race is given back, it can be deleted like anything else.
        req(
            &services,
            "DELETE",
            &format!("{EVENTS_PATH}/{eid}/master?instance_id=laptop-a"),
            Some("alice"),
            None,
        )
        .await;
        let (status, _) =
            req(&services, "DELETE", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn a_queued_change_waits_for_the_master_and_can_be_followed() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;

        let queue = format!("{EVENTS_PATH}/{eid}/queue");
        let (status, intent) =
            req(&services, "POST", &queue, Some("alice"), Some(entry_intent("i-1", "Anna"))).await;
        // 202: accepted, not done. The distinction is the point of the whole mechanism.
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(intent["status"], "pending");

        // The client follows its own receipt.
        let (status, seen) =
            req(&services, "GET", &format!("{queue}/i-1"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(seen["status"], "pending");

        // The master collects it, fenced by the epoch it holds.
        let (status, pending) = req(
            &services,
            "GET",
            &format!("{queue}?pending=true&instance_id=laptop-a&epoch=1"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(pending.as_array().unwrap().len(), 1);
        assert_eq!(pending[0]["id"], "i-1");

        // ...applies it, and reports back.
        let (status, report) = req(
            &services,
            "POST",
            &format!("{queue}/outcomes"),
            Some("alice"),
            Some(json!({
                "instance_id": "laptop-a",
                "epoch": 1,
                "outcomes": [{ "id": "i-1", "status": "applied", "result": { "id": "c-9" } }],
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(report["resolved"], 1);

        // Only now does the submitter's verification say the change exists.
        let (_, verified) = req(&services, "GET", &format!("{queue}/i-1"), Some("alice"), None).await;
        assert_eq!(verified["status"], "applied");
        assert_eq!(verified["applied_epoch"], 1);
        assert_eq!(verified["result"]["id"], "c-9");
    }

    #[tokio::test]
    async fn submitting_to_the_master_itself_applies_immediately() {
        // This process *is* the machine holding the claim — the LAN case, where a client
        // hands the change straight to the finish-line laptop.
        let (services, _dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;

        let (status, state) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/master"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["is_master"], true, "this server knows it holds the claim");

        // Not even its own interface writes directly: during a loan the queue is the only
        // door, so the venue's changes get the merge and the receipt too.
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let (status, refused) =
            req_raw(&services, "POST", &data, Some("alice"), Some(json!({ "name": "M21" }))).await;
        assert_eq!(status, StatusCode::CONFLICT, "got {refused}");
        assert_eq!(refused["use_queue"], true);
        // Sent again to the queue, as the client does, it is applied in the same request.
        let (status, category) =
            req(&services, "POST", &data, Some("alice"), Some(json!({ "name": "M21" }))).await;
        assert_eq!(status, StatusCode::CREATED);
        let cat_id = category["id"].as_str().unwrap().to_owned();

        let queue = format!("{EVENTS_PATH}/{eid}/queue");
        let (status, intent) = req(
            &services,
            "POST",
            &queue,
            Some("alice"),
            Some(json!({
                "id": "i-lan",
                "kind": "plugin_create",
                "plugin_id": "multiday",
                "collection": "competitors",
                "doc": { "name": "Anna", "category_id": cat_id },
            })),
        )
        .await;
        // 200 and applied, not 202 and pending: queueing on the machine that would
        // immediately dequeue it only adds a round trip.
        assert_eq!(status, StatusCode::OK);
        assert_eq!(intent["status"], "applied");
        assert!(intent["result"]["id"].is_string(), "the assigned id comes straight back");

        // And it really landed in the plugin's collection.
        let (_, competitors) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(competitors.as_array().unwrap().len(), 1);
        assert_eq!(competitors[0]["name"], "Anna");
    }

    #[tokio::test]
    async fn a_rejected_change_comes_back_with_the_reason() {
        let (services, _dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;

        // A blank name is refused by the plugin's own validate, and the submitter has to
        // learn that rather than watch a change sit pending forever.
        let (status, intent) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(json!({
                "id": "i-bad",
                "kind": "plugin_create",
                "plugin_id": "multiday",
                "collection": "categories",
                "doc": { "name": "  " },
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(intent["status"], "rejected");
        assert!(intent["error"].as_str().is_some_and(|e| !e.is_empty()), "got {intent}");
    }

    #[tokio::test]
    async fn retrying_a_submission_does_not_enter_it_twice() {
        let (services, _dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;

        let queue = format!("{EVENTS_PATH}/{eid}/queue");
        req(&services, "POST", &queue, Some("alice"), Some(entry_intent("i-1", "Anna"))).await;
        // The retry a client makes when it never saw the first response.
        let (status, again) =
            req(&services, "POST", &queue, Some("alice"), Some(entry_intent("i-1", "Anna"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again["status"], "applied");

        let (_, competitors) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(competitors.as_array().unwrap().len(), 1, "entered exactly once");
    }

    #[tokio::test]
    async fn a_stale_master_cannot_collect_or_report() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        let queue = format!("{EVENTS_PATH}/{eid}/queue");

        borrow(&services, &master, "alice", claim_body("laptop-a")).await;
        req(&services, "POST", &queue, Some("alice"), Some(entry_intent("i-1", "Anna"))).await;

        // The race moves to another machine: released, then claimed afresh at epoch 2.
        req(&services, "DELETE", &format!("{master}?instance_id=laptop-a"), Some("alice"), None).await;
        let (_, state) = borrow(&services, &master, "alice", claim_body("laptop-b")).await;
        assert_eq!(state["master"]["epoch"], 2);

        // The old machine comes back believing it is still in charge. This is the write
        // that must not land.
        let (status, _) = req(
            &services,
            "GET",
            &format!("{queue}?pending=true&instance_id=laptop-a&epoch=1"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        let (status, _) = req(
            &services,
            "POST",
            &format!("{queue}/outcomes"),
            Some("alice"),
            Some(json!({
                "instance_id": "laptop-a",
                "epoch": 1,
                "outcomes": [{ "id": "i-1", "status": "applied" }],
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // The change is still pending, waiting for the machine that actually holds it.
        let (_, seen) = req(&services, "GET", &format!("{queue}/i-1"), Some("alice"), None).await;
        assert_eq!(seen["status"], "pending");
    }

    #[tokio::test]
    async fn giving_it_back_returns_the_event_to_the_cloud() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;

        let (status, state) = req(
            &services,
            "DELETE",
            &format!("{master}?instance_id=laptop-a"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(state["master"].is_null());

        // Direct writes work again immediately.
        let url = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let (status, _) = req(&services, "POST", &url, Some("alice"), Some(json!({ "name": "M21" }))).await;
        assert_eq!(status, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn only_an_owner_takes_the_race_off_a_live_machine() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;

        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/mo"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;

        // A manager may run a race and give their own machine back, but taking it off
        // someone else's working machine mid-event is an owner's call.
        let (status, _) = req(&services, "DELETE", &format!("{master}?force=true"), Some("mo"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, state) =
            req(&services, "DELETE", &format!("{master}?force=true"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(state["master"].is_null());
    }

    #[tokio::test]
    async fn a_manager_takes_the_race_back_off_a_machine_that_has_gone_quiet() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;
        req(&services, "PUT", &format!("{EVENTS_PATH}/{eid}/members/mo"), Some("alice"), Some(json!({ "role": "manager" })))
            .await;

        // The laptop in the car park, six minutes since it last said anything.
        let slug = services.events.get(&eid).await.unwrap().unwrap().slug;
        let mut lease = services.master.get(&slug).await.unwrap().unwrap();
        lease.heartbeat_at = (chrono::Utc::now() - chrono::Duration::minutes(6)).to_rfc3339();
        services
            .core
            .set(&crate::master::master_namespace(&slug), "lease", &lease, Actor::system().context("test"))
            .await
            .unwrap();

        let (status, state) = req(&services, "DELETE", &format!("{master}?force=true"), Some("mo"), None).await;
        assert_eq!(status, StatusCode::OK, "got {state}");
        assert!(state["master"].is_null());
    }

    #[tokio::test]
    async fn a_second_machine_is_told_who_already_has_it() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;

        let (status, body) = borrow(&services, &master, "alice", claim_body("laptop-b")).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            body["error"].as_str().is_some_and(|e| e.contains("already running")),
            "got {body}"
        );
    }

    #[tokio::test]
    async fn queueing_needs_what_writing_directly_would_have_needed() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/wanda"),
            Some("alice"),
            Some(json!({ "role": "viewer" })),
        )
        .await;

        // The orienteering bundle declares `categories` as manage-to-write. The queue
        // must not be a way around that.
        let (status, _) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("wanda"),
            Some(json!({
                "id": "i-sneaky",
                "kind": "plugin_create",
                "plugin_id": "multiday",
                "collection": "categories",
                "doc": { "name": "M21" },
            })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "forbidden is answered as not found");
    }

    #[tokio::test]
    async fn one_persons_change_is_not_readable_by_another_non_manager() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/tk"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;

        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-1", "Anna")),
        )
        .await;

        // An intent carries the document that was written, so it is not public reading.
        let (status, _) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/queue/i-1"),
            Some("tk"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn handing_the_race_on_never_leaves_it_unmastered() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;

        let (status, state) = req(
            &services,
            "POST",
            &format!("{master}/transfer"),
            Some("alice"),
            Some(json!({ "from_instance_id": "laptop-a", "instance_id": "laptop-b",
                         "instance_name": "results machine" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["master"]["instance_id"], "laptop-b");
        assert_eq!(state["master"]["epoch"], 2);

        // Never "nobody is in charge": a client polling across the handoff always sees a
        // master, which is the entire reason this is not a release plus a claim.
        let (_, seen) = req(&services, "GET", &master, Some("alice"), None).await;
        assert_eq!(seen["master"]["instance_id"], "laptop-b");
        assert_eq!(seen["master"]["awaiting_first_heartbeat"], true);
        assert!(
            seen["master"]["expires_in_seconds"].as_i64().unwrap() <= HANDOFF_GRACE_SECONDS as i64,
            "a handoff nobody picks up must lapse in seconds, got {seen}"
        );

        // And the old machine is fenced out from the instant the transfer returned.
        let queue = format!("{EVENTS_PATH}/{eid}/queue");
        let (status, _) = req(
            &services,
            "GET",
            &format!("{queue}?pending=true&instance_id=laptop-a&epoch=1"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // The new holder's first heartbeat is what confirms it actually picked the race
        // up, and puts the claim back on a full lease.
        let (_, state) = borrow(&services, &master, "alice", claim_body("laptop-b")).await;
        assert_eq!(state["master"]["epoch"], 2, "picking it up is a renewal");
        assert_eq!(state["master"]["awaiting_first_heartbeat"], false);
        let (status, _) = req(
            &services,
            "GET",
            &format!("{queue}?pending=true&instance_id=laptop-b&epoch=2"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn only_an_owner_reassigns_a_race_that_was_not_offered() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/mo"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;

        // Same rule as a forced release: a manager runs races, an owner takes one off a
        // machine that is still working.
        let transfer = format!("{master}/transfer");
        let forced = json!({ "instance_id": "laptop-b", "force": true });
        let (status, _) = req(&services, "POST", &transfer, Some("mo"), Some(forced.clone())).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "forbidden is answered as not found");

        // A manager cannot get there by lying about who is handing it on, either.
        let (status, _) = req(
            &services,
            "POST",
            &transfer,
            Some("mo"),
            Some(json!({ "from_instance_id": "laptop-x", "instance_id": "laptop-b" })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        let (status, state) = req(&services, "POST", &transfer, Some("alice"), Some(forced)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["master"]["instance_id"], "laptop-b");
    }

    /// **A machine that has just taken a large race sends all of it in one push**, which is
    /// megabytes: past the extractor's two, every push was refused with 413 for as long as the
    /// machine held the race, and nothing read at the finish reached the cloud.
    #[tokio::test]
    async fn a_whole_large_race_fits_in_one_push() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;
        let documents: Vec<serde_json::Value> = (0..4000)
            .map(|n| {
                json!({
                    "plugin_id": "multiday", "collection": "competitors", "doc_id": format!("c-{n}"),
                    "doc": { "id": format!("c-{n}"), "name": format!("Runner {n}"), "category_id": "cat-1", "club": "x".repeat(700) },
                })
            })
            .collect();
        let push = json!({ "instance_id": "laptop-a", "epoch": 1, "documents": documents, "outcomes": [] });
        assert!(push.to_string().len() > 3 * 1024 * 1024, "larger than a request is by default");
        let (status, report) = req(&services, "POST", &format!("{master}/sync"), Some("alice"), Some(push)).await;
        assert_eq!((status, &report["written"]), (StatusCode::OK, &json!(4000)), "{report}");
    }

    #[tokio::test]
    async fn the_masters_push_lands_in_the_cloud_copy_and_repeats_cost_nothing() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;

        // A change queued in the cloud, applied on the master, coming back up.
        let (_, intent) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-1", "Anna")),
        )
        .await;
        assert_eq!(intent["status"], "pending");

        let push = json!({
            "instance_id": "laptop-a",
            "epoch": 1,
            "documents": [{
                "plugin_id": "multiday", "collection": "competitors", "doc_id": "c-9",
                "doc": { "id": "c-9", "name": "Anna", "category_id": "cat-1" },
            }],
            "outcomes": [{ "id": "i-1", "status": "applied", "result": { "id": "c-9" } }],
        });
        let (status, report) = req(&services, "POST", &format!("{master}/sync"), Some("alice"), Some(push.clone())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(report["written"], 1);
        assert_eq!(report["unchanged"], 0);
        assert_eq!(report["resolved"], 1);

        // The point of the push: the submitter reads the cloud, and the entry they were
        // told was applied is now actually there to see.
        let (status, docs) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(docs.as_array().unwrap().len(), 1);
        assert_eq!(docs[0]["name"], "Anna");

        let receipt = format!("{EVENTS_PATH}/{eid}/queue/i-1");
        let (_, first) = req(&services, "GET", &receipt, Some("alice"), None).await;
        assert_eq!(first["status"], "applied");
        assert_eq!(first["applied_epoch"], 1);

        // The master pushes everything it holds every tick, so an unchanged document must
        // not become another entry in the event's history.
        let (_, again) = req(&services, "POST", &format!("{master}/sync"), Some("alice"), Some(push)).await;
        assert_eq!(again["written"], 0);
        assert_eq!(again["unchanged"], 1);

        // Nor does a retried push restamp an intent that was already resolved.
        let (_, second) = req(&services, "GET", &receipt, Some("alice"), None).await;
        assert_eq!(second["applied_at"], first["applied_at"]);

        // A deletion on the master is a `null` document, and mirrors as a delete.
        let (_, deleted) = req(
            &services,
            "POST",
            &format!("{master}/sync"),
            Some("alice"),
            Some(json!({
                "instance_id": "laptop-a", "epoch": 1,
                "documents": [{ "plugin_id": "multiday", "collection": "competitors",
                                "doc_id": "c-9", "doc": null }],
            })),
        )
        .await;
        assert_eq!(deleted["written"], 1);
        let (_, docs) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert!(docs.as_array().unwrap().is_empty(), "got {docs}");
    }

    /// **A read deleted at the machine running the race is deleted in the cloud.** It used to
    /// be deleted there only: no replicated change said so, and the public results went on
    /// counting a read the finish had thrown away. And deleting one in the cloud while a
    /// machine holds the race is refused like every other change to a read, so the two copies
    /// cannot disagree — it goes through the queue instead.
    #[tokio::test]
    async fn a_read_deleted_on_the_machine_is_deleted_in_the_cloud() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let slug = services.events.get(&eid).await.unwrap().unwrap().slug;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;
        let read = json!({ "id": "r-1", "card_number": "2090003", "punches": [] });
        req(&services, "POST", &format!("{master}/sync"), Some("alice"),
            Some(json!({ "instance_id": "laptop-a", "epoch": 1, "readouts": [read] }))).await;
        assert!(services.readouts.get(&slug, "r-1").await.unwrap().is_some());

        let (status, _) = req(&services, "DELETE", &format!("{EVENTS_PATH}/{eid}/readouts/r-1"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::CONFLICT, "the cloud is a mirror while the race is held");

        let (_, report) = req(&services, "POST", &format!("{master}/sync"), Some("alice"),
            Some(json!({ "instance_id": "laptop-a", "epoch": 1, "deleted_readouts": ["r-1"] }))).await;
        assert_eq!(report["readouts"], 1, "{report}");
        assert!(services.readouts.get(&slug, "r-1").await.unwrap().is_none());
    }

    /// Deleting a read is a queued change too, carried out by the machine running the race.
    #[tokio::test]
    async fn deleting_a_read_is_a_queued_change() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let read = crate::readout::SiReadout::new(Some("5".into()), Vec::new());
        let rid = read.id.clone();
        services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap();
        let op: IntentOp = serde_json::from_value(json!({ "kind": "readout_delete", "readout_id": rid })).unwrap();
        let intent = services.queue.submit(&event.slug, "d-1", op, "alice", &Actor::user("alice")).await.unwrap();
        let outcome = apply_intent_op(&services, &event, &intent).await;
        assert_eq!(outcome.status, IntentStatus::Applied, "{:?}", outcome.error);
        assert!(services.readouts.get(&event.slug, &rid).await.unwrap().is_none());
    }

    /// **What the desk says about a read can wait in a queue like the read itself.** A card
    /// read on a page that cannot reach the machine running the race is queued; naming its
    /// runner, deciding it counts and giving it a start by hand are three more changes behind
    /// it, carried out by the machine in that order.
    #[tokio::test]
    async fn naming_deciding_and_a_hand_start_are_queued_changes() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let read = crate::readout::SiReadout::new(Some("2090003".into()), vec![
            crate::readout::ReadoutPunch { timestamp: 36_100, control: "31".into() },
            crate::readout::ReadoutPunch { timestamp: 36_700, control: "FINISH".into() },
        ]);
        let rid = read.id.clone();
        services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap();
        let apply = |id: &'static str, op: serde_json::Value| {
            let services = services.clone();
            let event = event.clone();
            async move {
                let op: IntentOp = serde_json::from_value(op).unwrap();
                let intent = services.queue.submit(&event.slug, id, op, "alice", &Actor::user("alice")).await.unwrap();
                apply_intent_op(&services, &event, &intent).await
            }
        };

        let named = apply("i-1", json!({ "kind": "readout_assign", "readout_id": rid, "competitor_id": "c-9" })).await;
        assert_eq!(named.status, IntentStatus::Applied, "{:?}", named.error);
        let decided = apply("i-2", json!({ "kind": "readout_decide", "readout_id": rid, "in_results": true })).await;
        assert_eq!(decided.status, IntentStatus::Applied, "{:?}", decided.error);
        let started = apply("i-3", json!({ "kind": "readout_punch", "readout_id": rid, "control": "START", "timestamp": 36_000 })).await;
        assert_eq!(started.status, IntentStatus::Applied, "{:?}", started.error);

        let held = services.readouts.get(&event.slug, &rid).await.unwrap().unwrap();
        assert_eq!(held.competitor_id.as_deref(), Some("c-9"));
        assert_eq!(held.in_results, Some(true));
        assert_eq!(held.punches.len(), 2, "the card's own punches are left as the card said");
        let run = held.as_run();
        assert_eq!((run.punches[0].control.as_str(), run.punches[0].timestamp), ("START", 36_000));

        // A start, a finish or a control code — nothing else — and a read the queue has not
        // brought is named, not lost.
        let control = apply("i-4", json!({ "kind": "readout_punch", "readout_id": rid, "control": "CLEAR", "timestamp": 1 })).await;
        assert_eq!(control.status, IntentStatus::Rejected);
        let missing = apply("i-5", json!({ "kind": "readout_assign", "readout_id": "nope", "competitor_id": "c-9" })).await;
        assert_eq!(missing.status, IntentStatus::Rejected);
        assert!(missing.error.unwrap_or_default().contains("nope"));

        // Taken away again: back to what the card says.
        apply("i-6", json!({ "kind": "readout_punch", "readout_id": rid, "control": "START", "timestamp": null })).await;
        let held = services.readouts.get(&event.slug, &rid).await.unwrap().unwrap();
        assert!(held.added_punches.is_empty());
    }

    /// **What the desk says about a read reaches the cloud.** The read goes up once; naming its
    /// runner afterwards sends the same read again, and the cloud — which already held it —
    /// used to skip it, so a runner assigned on the machine running the race never appeared
    /// in the cloud's results.
    #[tokio::test]
    async fn a_runner_named_after_the_read_went_up_reaches_the_cloud() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;
        let push = |readout: serde_json::Value| {
            json!({ "instance_id": "laptop-a", "epoch": 1, "readouts": [readout] })
        };
        let read = json!({ "id": "r-1", "card_number": "2090003", "punches": [] });
        let (status, _) = req(&services, "POST", &format!("{master}/sync"), Some("alice"), Some(push(read.clone()))).await;
        assert_eq!(status, StatusCode::OK);

        let mut named = read.clone();
        named["competitor_id"] = json!("c-9");
        named["stage_id"] = json!("day-1");
        let (_, report) = req(&services, "POST", &format!("{master}/sync"), Some("alice"), Some(push(named.clone()))).await;
        assert_eq!(report["readouts"], 1, "{report}");
        let held = services.readouts.get(&services.events.get(&eid).await.unwrap().unwrap().slug, "r-1").await.unwrap().unwrap();
        assert_eq!(held.competitor_id.as_deref(), Some("c-9"));
        assert_eq!(held.stage_id.as_deref(), Some("day-1"));

        // The same answer again moves nothing, and an absence never unnames anybody.
        let (_, again) = req(&services, "POST", &format!("{master}/sync"), Some("alice"), Some(push(named))).await;
        assert_eq!(again["readouts"], 0);
        let mut silent = read;
        silent["stage_id"] = json!("day-1");
        req(&services, "POST", &format!("{master}/sync"), Some("alice"), Some(push(silent))).await;
        let held = services.readouts.get(&services.events.get(&eid).await.unwrap().unwrap().slug, "r-1").await.unwrap().unwrap();
        assert_eq!(held.competitor_id.as_deref(), Some("c-9"));
    }

    #[tokio::test]
    async fn a_machine_that_has_handed_the_race_on_cannot_push() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let master = format!("{EVENTS_PATH}/{eid}/master");
        borrow(&services, &master, "alice", claim_body("laptop-a")).await;
        req(
            &services,
            "POST",
            &format!("{master}/transfer"),
            Some("alice"),
            Some(json!({ "from_instance_id": "laptop-a", "instance_id": "laptop-b" })),
        )
        .await;

        // This is the write that must not land: the outgoing machine would otherwise
        // overwrite the cloud copy behind the back of the machine now in charge.
        let (status, _) = req(
            &services,
            "POST",
            &format!("{master}/sync"),
            Some("alice"),
            Some(json!({
                "instance_id": "laptop-a", "epoch": 1,
                "documents": [{ "plugin_id": "multiday", "collection": "competitors",
                                "doc_id": "c-9", "doc": { "id": "c-9", "name": "Stale" } }],
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        let (_, docs) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert!(docs.as_array().unwrap().is_empty(), "got {docs}");
    }
    // ---- copying from the master ---------------------------------------------

    /// A master with one category in it, and the id of its event.
    async fn mastered_event(services: &Arc<Services>, instance: &str) -> (String, String) {
        let eid = ready_event(services).await;
        let (status, _) =
            borrow(services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body(instance)).await;
        assert_eq!(status, StatusCode::OK);

        let (status, category) = req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        (eid, category["id"].as_str().unwrap().to_owned())
    }

    #[tokio::test]
    async fn a_write_on_the_master_is_logged_for_followers_to_copy() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, _cat) = mastered_event(&services, "laptop-a").await;

        // A follower holding nothing is told to start again — the log only covers this
        // session, and handing it over to an empty database would leave out everything
        // entered before the race.
        let (status, empty_handed) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/master/log"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {empty_handed}");
        assert_eq!(empty_handed["reset"], true);
        let session = empty_handed["session_id"].as_str().unwrap().to_owned();

        let (status, page) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/master/log?session_id={session}&after_seq=0"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {page}");
        assert_eq!(page["entries"].as_array().unwrap().len(), 1);
        assert_eq!(page["entries"][0]["op"]["kind"], "doc_write");
        assert_eq!(page["entries"][0]["op"]["collection"], "categories");
        assert_eq!(page["entries"][0]["seq"], 1);
        assert_eq!(page["last_seq"], 1);
        assert_eq!(page["reset"], false);

        // The state a follower carries: the session it is on, and how far it has got.
        let (_, state) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/master"), Some("alice"), None).await;
        assert_eq!(state["head_seq"], 1);
        assert_eq!(state["master"]["session_id"], page["session_id"]);
    }

    #[tokio::test]
    async fn a_follower_pulls_only_what_is_new_and_acknowledges_it() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, cat) = mastered_event(&services, "laptop-a").await;
        let log = format!("{EVENTS_PATH}/{eid}/master/log");

        // First contact: no cursor, so it is told to snapshot, and it comes back with a
        // position to carry on from.
        let (_, greeting) = req(
            &services,
            "GET",
            &format!("{log}?client_id=laptop-b&client_name=results%20laptop"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(greeting["reset"], true);
        let session = greeting["session_id"].as_str().unwrap().to_owned();

        let (_, first) = req(
            &services,
            "GET",
            &format!("{log}?session_id={session}&after_seq=0&client_id=laptop-b"),
            Some("alice"),
            None,
        )
        .await;
        let through = first["through_seq"].as_u64().unwrap();

        let (status, follower) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/ack"),
            Some("alice"),
            Some(json!({ "client_id": "laptop-b", "session_id": session, "seq": through })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {follower}");
        assert_eq!(follower["cursor"]["seq"], through);
        // Registered as an app, whatever it might have preferred to call itself.
        assert_eq!(follower["kind"], "app");

        // A change made after that ack, and nothing else, comes back on the next pull.
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": cat })),
        )
        .await;

        let (_, next) = req(
            &services,
            "GET",
            &format!("{log}?session_id={session}&after_seq={through}&client_id=laptop-b"),
            Some("alice"),
            None,
        )
        .await;
        let entries = next["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1, "got {next}");
        assert_eq!(entries[0]["op"]["doc"]["name"], "Anna");

        // And the master knows who is copying it, and how far behind they are.
        let (status, roll) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/master/followers"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(roll["apps"].as_array().unwrap().len(), 1);
        assert_eq!(roll["apps"][0]["client_id"], "laptop-b");
        assert_eq!(roll["apps"][0]["behind"], 1, "it has not acknowledged the entry it just read");
        // steel_online is not one of the apps; its cursor is written by the push path.
        assert!(roll["cloud"].is_null());
    }

    #[tokio::test]
    async fn a_cursor_from_the_previous_master_asks_the_follower_to_start_again() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, _cat) = mastered_event(&services, "laptop-a").await;

        let (_, before) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/master/log"),
            Some("alice"),
            None,
        )
        .await;
        let old_session = before["session_id"].as_str().unwrap().to_owned();

        // The race is handed on and handed back, which is two new sessions.
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/transfer"),
            Some("alice"),
            Some(json!({ "instance_id": "laptop-b", "force": true })),
        )
        .await;
        // Back to this machine, and an owner has to force it: laptop-b's claim is live
        // until the handoff grace runs out, and taking it is not a thing a claim does.
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/transfer"),
            Some("alice"),
            Some(json!({ "instance_id": "laptop-a", "force": true })),
        )
        .await;

        let (status, page) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/master/log?session_id={old_session}&after_seq=1"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // Handing over entries from the new session would leave the follower holding a
        // mix of two runs of the race, so it is told to snapshot instead.
        assert_eq!(page["reset"], true, "got {page}");
        assert!(page["entries"].as_array().unwrap().is_empty());

        let (status, snapshot) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/master/snapshot"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {snapshot}");
        assert_eq!(snapshot["session_id"], page["session_id"]);
        // The state is whole even though the log of the session it was written in is gone.
        let docs = snapshot["documents"].as_array().unwrap();
        let mut collections: Vec<&str> =
            docs.iter().map(|d| d["collection"].as_str().unwrap()).collect();
        collections.sort();
        // The category, and the first stage the event was created with.
        assert_eq!(collections, ["categories", "stages"]);
        assert_eq!(snapshot["position"]["session_id"], page["session_id"]);
    }

    #[tokio::test]
    async fn a_machine_that_is_not_the_master_says_who_to_ask_instead() {
        // The cloud, with the race held by a laptop somewhere else.
        let (cloud, _dir) = services_named("cloud");
        let eid = ready_event(&cloud).await;
        borrow(&cloud, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;

        for path in ["master/log", "master/snapshot"] {
            let (status, body) =
                req(&cloud, "GET", &format!("{EVENTS_PATH}/{eid}/{path}"), Some("alice"), None).await;
            assert_eq!(status, StatusCode::CONFLICT, "{path} got {body}");
            // Not merely refused: the answer says where the current copy lives.
            assert_eq!(body["master"]["instance_id"], "laptop-a");
            assert_eq!(body["master"]["lan_url"], "http://192.168.1.44:1421");
        }
    }

    #[tokio::test]
    async fn a_follower_is_never_handed_a_collection_it_could_not_have_listed() {
        let (services, _dir) = services_named("laptop-a");
        let _ = mastered_event(&services, "laptop-a").await;

        // Replication hands over documents verbatim, so the filter is the same question
        // the data routes ask — and a collection nobody declared is not readable by
        // anyone, which is what a log entry from an uninstalled plugin looks like.
        let filter = Readable::for_role(crate::rbac::Role::Viewer).await.unwrap();
        assert!(filter.may("multiday", "competitors"));
        assert!(!filter.may("multiday", "nothing_declared_this"));
        assert!(!filter.may("a_plugin_that_was_removed", "competitors"));

        assert!(filter.keeps(&crate::replication::ReplicatedOp::DocWrite {
            plugin_id: "multiday".into(),
            collection: "competitors".into(),
            doc_id: "c-1".into(),
            doc: json!({ "id": "c-1" }),
        }));
        assert!(!filter.keeps(&crate::replication::ReplicatedOp::DocDelete {
            plugin_id: "multiday".into(),
            collection: "nothing_declared_this".into(),
            doc_id: "c-1".into(),
        }));
        // Punches are readable by anyone who can see the event, like the readout route.
        assert!(filter.keeps(&crate::replication::ReplicatedOp::Readout {
            readout: crate::readout::SiReadout::new(Some("123456".into()), Vec::new()),
        }));
    }

    #[tokio::test]
    async fn everybody_can_see_what_they_themselves_are_waiting_on() {
        // The cloud, with the race held by a laptop, so submissions queue rather than
        // apply — which is the state this is about.
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/uid-tk"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // A timekeeper hands in a card at the finish. It is queued, not applied.
        let (status, _) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("uid-tk"),
            Some(json!({
                "id": "i-tk",
                "kind": "readout_sync",
                "readouts": [{ "id": "r-1", "card_number": "123456", "punches": [] }],
            })),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);

        // And can see that it has not arrived — they are the person who needs to know.
        let (status, mine) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("uid-tk"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {mine}");
        assert_eq!(mine.as_array().unwrap().len(), 1);
        assert_eq!(mine[0]["id"], "i-tk");

        // Somebody else's change is not theirs to read: an intent carries the document.
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-alice", "Anna")),
        )
        .await;
        let (_, mine) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("uid-tk"),
            None,
        )
        .await;
        assert_eq!(mine.as_array().unwrap().len(), 1, "still only their own: {mine}");

        // The manager sees the lot, which is what makes "why is nothing updating"
        // answerable.
        let (_, all) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(all.as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn copying_the_race_does_not_get_written_into_its_history() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, _cat) = mastered_event(&services, "laptop-a").await;
        let event = services.events.get(&eid).await.unwrap().unwrap();

        // A follower turns up, reads the log and acknowledges it — several times, as one
        // does for the length of a race.
        let log = format!("{EVENTS_PATH}/{eid}/master/log?client_id=laptop-b");
        for _ in 0..3 {
            let (_, page) = req(&services, "GET", &log, Some("alice"), None).await;
            let session = page["session_id"].as_str().unwrap().to_owned();
            req(
                &services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/master/ack"),
                Some("alice"),
                Some(json!({ "client_id": "laptop-b", "session_id": session, "seq": 1 })),
            )
            .await;
        }

        // The history is still the history of the race: one category was created, and
        // that is the one thing that happened.
        let page = crate::audit::event_changes(
            &services,
            &event,
            crate::rbac::Role::Owner,
            crate::audit::Page { limit: 50, offset: 0 },
            &crate::audit::ChangeFilter::default(),
        )
        .await
        .unwrap();
        // Three: the event being created with its first stage, and the category being
        // entered. Nothing about the copying, however many times it went round.
        assert_eq!(page.total, 3, "got {:?}", page.entries);
        let ops: Vec<&str> = page.entries.iter().filter_map(|e| e.op.as_deref()).collect();
        assert_eq!(ops, ["plugin_write", "plugin_write", "create_event"]);

        // And the machinery leaves no change entries of its own to page through.
        for ns in [
            crate::replication::oplog_namespace(&event.slug),
            crate::follower::follower_namespace(&event.slug),
        ] {
            let entries = services
                .events
                .core()
                .get_by_prefix::<serde_json::Value>(&ns, "_change:", "$")
                .await
                .unwrap();
            assert!(entries.is_empty(), "{ns} recorded {} changes", entries.len());
        }
    }

    #[tokio::test]
    async fn the_sessions_of_an_event_are_readable_after_the_fact() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, _cat) = mastered_event(&services, "laptop-a").await;
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/transfer"),
            Some("alice"),
            Some(json!({ "instance_id": "laptop-b", "force": true })),
        )
        .await;

        let (status, sessions) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/master/sessions"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let sessions = sessions.as_array().unwrap();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0]["instance_id"], "laptop-b", "newest first");
        assert_eq!(sessions[1]["ended_because"], "transferred");
        // The summary outlives the log: one change was made while laptop-a had it.
        assert_eq!(sessions[1]["last_seq"], 1.0);
    }
    // ---- concurrent edits ------------------------------------------------------

    /// A competitor on a mastered event, with the id of the event and of the competitor.
    async fn competitor_on_master(services: &Arc<Services>) -> (String, String, serde_json::Value) {
        let (eid, cat) = mastered_event(services, "laptop-a").await;
        let (status, competitor) = req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": cat })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "got {competitor}");
        (eid, competitor["id"].as_str().unwrap().to_owned(), competitor)
    }

    /// One competitor as the master holds it now. The data routes serve collections
    /// rather than single documents, so this is how a test reads one back.
    async fn stored_competitor(
        services: &Arc<Services>,
        eid: &str,
        doc_id: &str,
    ) -> Option<serde_json::Value> {
        let (status, docs) = req(
            services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {docs}");
        docs.as_array()?.iter().find(|d| d["id"] == doc_id).cloned()
    }

    /// One client's change to a competitor, made against `base`.
    fn update(id: &str, doc_id: &str, doc: serde_json::Value, base: &serde_json::Value) -> serde_json::Value {
        json!({
            "id": id,
            "kind": "plugin_update",
            "plugin_id": "multiday",
            "collection": "competitors",
            "doc_id": doc_id,
            "doc": doc,
            "base": base,
        })
    }

    #[tokio::test]
    async fn two_people_editing_different_things_do_not_overwrite_each_other() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, doc_id, base) = competitor_on_master(&services).await;

        // Registration corrects the name directly on the master.
        let mut corrected = base.clone();
        corrected["name"] = json!("Anna Kovács");
        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{doc_id}"),
            Some("alice"),
            Some(corrected),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // The start tent, still looking at the copy it fetched earlier, sets a start time.
        let mut mine = base.clone();
        mine["start_time"] = json!("10:04");
        let (status, receipt) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(update("i-1", &doc_id, mine, &base)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {receipt}");

        // Merged, not applied: the submitter is told their change went in *with*
        // somebody else's rather than over it.
        assert_eq!(receipt["status"], "merged");
        assert!(
            receipt["decision"].as_str().unwrap_or_default().contains("name"),
            "got {receipt}"
        );
        assert_eq!(receipt["result"]["name"], "Anna Kovács", "the correction survived");
        assert_eq!(receipt["result"]["start_time"], "10:04", "and so did the start time");
    }

    #[tokio::test]
    async fn the_same_field_changed_twice_waits_for_a_person_and_writes_nothing() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, doc_id, base) = competitor_on_master(&services).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{doc_id}");

        let mut theirs = base.clone();
        theirs["start_time"] = json!("10:04");
        req(&services, "PUT", &data, Some("alice"), Some(theirs)).await;

        let mut mine = base.clone();
        mine["start_time"] = json!("10:06");
        let (status, receipt) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(update("i-1", &doc_id, mine, &base)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {receipt}");
        assert_eq!(receipt["status"], "conflicted");
        assert_eq!(receipt["conflict"]["fields"][0], "start_time");
        // Both versions are on the receipt, so whoever settles it can see the question.
        assert_eq!(receipt["conflict"]["current"]["start_time"], "10:04");
        assert_eq!(receipt["conflict"]["proposed"]["start_time"], "10:06");

        // Nothing was written: the master's copy is untouched while the question stands.
        let stored = stored_competitor(&services, &eid, &doc_id).await.unwrap();
        assert_eq!(stored["start_time"], "10:04");

        // And it is on the list somebody operating the race is shown.
        let (_, waiting) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/queue?status=conflicted"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(waiting.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_person_settles_a_conflict_and_the_submitter_is_told_which_way() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, doc_id, base) = competitor_on_master(&services).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{doc_id}");

        let mut theirs = base.clone();
        theirs["start_time"] = json!("10:04");
        req(&services, "PUT", &data, Some("alice"), Some(theirs)).await;
        let mut mine = base.clone();
        mine["start_time"] = json!("10:06");
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(update("i-1", &doc_id, mine, &base)),
        )
        .await;

        let (status, settled) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue/i-1/decide"),
            Some("alice"),
            Some(json!({ "take": "mine" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {settled}");
        assert_eq!(settled["status"], "merged");
        assert_eq!(settled["decided_by"], "alice");
        assert_eq!(settled["decision"], "your version was used");

        let stored = stored_competitor(&services, &eid, &doc_id).await.unwrap();
        assert_eq!(stored["start_time"], "10:06");

        // Settling it twice does not undo it: the first answer stands and the second
        // person is shown it.
        let (_, again) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue/i-1/decide"),
            Some("alice"),
            Some(json!({ "take": "theirs" })),
        )
        .await;
        assert_eq!(again["status"], "merged");
    }

    #[tokio::test]
    async fn keeping_the_other_version_refuses_the_change_out_loud() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, doc_id, base) = competitor_on_master(&services).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{doc_id}");

        let mut theirs = base.clone();
        theirs["start_time"] = json!("10:04");
        req(&services, "PUT", &data, Some("alice"), Some(theirs)).await;
        let mut mine = base.clone();
        mine["start_time"] = json!("10:06");
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(update("i-1", &doc_id, mine, &base)),
        )
        .await;

        let (_, settled) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue/i-1/decide"),
            Some("alice"),
            Some(json!({ "take": "theirs" })),
        )
        .await;
        // Refused, and the submitter is told why rather than left believing it went in.
        assert_eq!(settled["status"], "rejected");
        assert_eq!(settled["error"], "the version already entered was kept");

        let stored = stored_competitor(&services, &eid, &doc_id).await.unwrap();
        assert_eq!(stored["start_time"], "10:04");
    }

    #[tokio::test]
    async fn a_decision_made_away_from_the_race_is_recorded_for_the_master() {
        // The cloud, with the race held by a laptop it cannot write through.
        let (cloud, _dir) = services_named("cloud");
        let eid = ready_event(&cloud).await;
        borrow(&cloud, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        let event = cloud.events.get(&eid).await.unwrap().unwrap();

        // A conflicted change, as the master's push would have left it in the cloud copy.
        cloud
            .queue
            .submit(
                &event.slug,
                "i-1",
                crate::change_queue::IntentOp::PluginUpdate {
                    plugin_id: "multiday".into(),
                    collection: "competitors".into(),
                    doc_id: "c-1".into(),
                    doc: json!({ "id": "c-1", "start_time": "10:06" }),
                    base: Some(json!({ "id": "c-1", "start_time": "10:00" })),
                },
                "alice",
                &Actor::user("alice"),
            )
            .await
            .unwrap();
        cloud
            .queue
            .resolve(
                &event.slug,
                &IntentOutcome {
                    id: "i-1".into(),
                    status: IntentStatus::Conflicted,
                    result: None,
                    error: None,
                    position: None,
                    conflict: Some(crate::merge::ConflictReport {
                        fields: vec!["start_time".into()],
                        base: json!({ "id": "c-1", "start_time": "10:00" }),
                        current: json!({ "id": "c-1", "start_time": "10:04" }),
                        proposed: json!({ "id": "c-1", "start_time": "10:06" }),
                        merged: json!({ "id": "c-1", "start_time": "10:04" }),
                    }),
                    decision: Some("changed at the same time as somebody else".into()),
                },
                1,
                &Actor::system(),
            )
            .await
            .unwrap();

        // The race is on another machine, so the cloud takes the answer down rather than
        // acting on it — race data has one writer and this is not it.
        let (status, recorded) = req(
            &cloud,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue/i-1/decide"),
            Some("alice"),
            Some(json!({ "take": "merged" })),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "got {recorded}");
        assert_eq!(recorded["status"], "conflicted", "still unsettled until the master acts");
        assert_eq!(recorded["pending_decision"]["take"], "merged");
        assert_eq!(recorded["pending_decision"]["by"], "alice");

        // And it is on the list the master collects.
        let waiting = cloud.queue.awaiting_decision(&event.slug).await.unwrap();
        assert_eq!(waiting.len(), 1);
    }

    #[tokio::test]
    async fn deleting_something_edited_since_asks_before_it_removes_it() {
        let (services, _dir) = services_named("laptop-a");
        let (eid, doc_id, base) = competitor_on_master(&services).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{doc_id}");

        let mut theirs = base.clone();
        theirs["start_time"] = json!("10:04");
        req(&services, "PUT", &data, Some("alice"), Some(theirs)).await;

        let (status, receipt) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(json!({
                "id": "i-del",
                "kind": "plugin_delete",
                "plugin_id": "multiday",
                "collection": "competitors",
                "doc_id": doc_id,
                "base": base,
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {receipt}");
        // Somebody gave this competitor a start time while the deletion was in flight;
        // removing them anyway would throw that away with nothing to show for it.
        assert_eq!(receipt["status"], "conflicted");
        assert!(
            stored_competitor(&services, &eid, &doc_id).await.is_some(),
            "the competitor is still there"
        );

        // Insisting removes them.
        let (_, settled) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue/i-del/decide"),
            Some("alice"),
            Some(json!({ "take": "mine" })),
        )
        .await;
        assert_eq!(settled["status"], "applied");
        assert!(stored_competitor(&services, &eid, &doc_id).await.is_none());
    }
    // ---- open or closed to the internet -------------------------------------

    /// The cloud's view of an event a *different* machine is running.
    ///
    /// `services_named("cloud")` is not the holder of `laptop-a`'s claim, so every route
    /// here answers as steel_online answers a client that is not at the venue.
    async fn cloud_with_a_master_elsewhere() -> (Arc<Services>, tempfile::TempDir, String) {
        let (services, dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let (status, state) = borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        assert_eq!(status, StatusCode::OK);
        // A race is open to the internet unless somebody says otherwise: the ordinary
        // case is a club whose helpers are on their phones.
        assert_eq!(state["master"]["accepts_cloud_changes"], true);
        (services, dir, eid)
    }

    async fn set_cloud_changes(
        services: &Arc<Services>,
        eid: &str,
        uid: &str,
        accepts: bool,
    ) -> (StatusCode, serde_json::Value) {
        req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/cloud_changes"),
            Some(uid),
            Some(json!({ "accepts": accepts })),
        )
        .await
    }

    #[tokio::test]
    async fn a_fresh_claim_is_open_to_the_internet_and_names_who_took_it() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        services.users.record(&crate::auth::FirebaseClaims {
            sub: "alice".into(),
            email: Some("alice@example.com".into()),
            email_verified: Some(true),
            name: Some("Alice Kovács".into()),
            picture: None,
            exp: 0,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        })
        .await
        .unwrap();
        let (status, state) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/master"),
            Some("alice"),
            // The claim a machine actually sends: it says nothing about the switch.
            Some(plain_claim_body("laptop-a")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["master"]["accepts_cloud_changes"], true, "open unless closed");
        assert_eq!(state["master"]["claimed_by_name"], "Alice Kovács");

        let (status, _) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-1", "Bea")),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn a_race_closed_to_the_internet_takes_no_changes_through_the_cloud() {
        let (services, _dir, eid) = cloud_with_a_master_elsewhere().await;

        // Open: the cloud takes the change and holds it for the master to collect.
        let (status, intent) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-open", "Anna")),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "got {intent}");

        let (status, state) = set_cloud_changes(&services, &eid, "alice", false).await;
        assert_eq!(status, StatusCode::OK, "got {state}");
        assert_eq!(state["master"]["accepts_cloud_changes"], false);

        // Closed: refused, and told why in a way an interface can act on.
        let (status, refusal) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-closed", "Bea")),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "got {refusal}");
        assert_eq!(refusal["offline_only"], true);
        assert!(refusal["error"].as_str().unwrap().contains("venue"));

        // Nothing was recorded, so the master cannot collect it later either. A change
        // that was refused must not turn up in the race an hour afterwards.
        let (_, waiting) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/queue"), Some("alice"), None).await;
        let ids: Vec<&str> =
            waiting.as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["i-open"], "the one taken while open is still waiting");

        // And back: the switch is not one-way, because a connection coming back is the
        // ordinary end of the reason for throwing it.
        let (status, state) = set_cloud_changes(&services, &eid, "alice", true).await;
        assert_eq!(status, StatusCode::OK, "got {state}");
        let (status, _) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-reopened", "Csilla")),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn the_machine_running_the_race_still_takes_changes_when_it_is_closed() {
        // This process *is* the master: a browser on the venue network, or the app's own
        // window, reaches exactly this server. Closing the race to the internet must not
        // close it to the people standing at the finish.
        let (services, _dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        let (status, _) = set_cloud_changes(&services, &eid, "alice", false).await;
        assert_eq!(status, StatusCode::OK);

        let (status, intent) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/queue"),
            Some("alice"),
            Some(entry_intent("i-venue", "Dóra")),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {intent}");
        assert_eq!(intent["status"], "applied", "applied on the spot, as ever");
    }

    #[tokio::test]
    async fn closing_the_race_off_is_a_managers_decision_and_survives_a_heartbeat() {
        let (services, _dir, eid) = cloud_with_a_master_elsewhere().await;

        // A viewer cannot decide where everybody else may write from.
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/wanda"),
            Some("alice"),
            Some(json!({ "role": "viewer" })),
        )
        .await;
        let (status, _) = set_cloud_changes(&services, &eid, "wanda", false).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "forbidden is answered as not found");

        let (status, _) = set_cloud_changes(&services, &eid, "alice", false).await;
        assert_eq!(status, StatusCode::OK);

        // The master heartbeats every few seconds and says nothing about this setting.
        // If a beat reset it, the decision would last less than one tick.
        let (status, state) = borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", plain_claim_body("laptop-a")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["master"]["accepts_cloud_changes"], false, "the beat kept it");

        // And a handoff carries it: the race is the same race a moment later.
        let (status, handed) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/transfer"),
            Some("alice"),
            Some(json!({
                "from_instance_id": "laptop-a",
                "instance_id": "laptop-b",
                "instance_name": "results laptop",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {handed}");
        assert_eq!(handed["master"]["accepts_cloud_changes"], false);
    }

    #[tokio::test]
    async fn with_no_master_the_switch_means_nothing_and_says_so() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        // The cloud is the record. Refusing changes "for the master" would refuse
        // everything, so there is nothing here to close off.
        let (status, _) = set_cloud_changes(&services, &eid, "alice", false).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // ---- events to practise on ----------------------------------------------

    #[tokio::test]
    async fn a_demo_event_starts_private_and_says_so_when_published() {
        let (services, _dir) = services_named("cloud");
        // The plugin has to be installed for a schema to be on offer at all.
        ready_event(&services).await;

        let (status, event) = req(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Practice",
                "demo": true,
                "schema": {
                    "plugin_id": "multiday",
                    "schema_id": "individual",
                    "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
                },
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "got {event}");
        assert_eq!(event["demo"], true);
        assert_eq!(event["visibility"], "private");

        // It *can* be published now — an organiser demonstrating the software to a club
        // has a real reason to. What must not happen is publishing one quietly.
        let eid = event["id"].as_str().unwrap();
        let (status, published) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/visibility"),
            Some("alice"),
            Some(json!({ "visibility": "public" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {published}");
        assert_eq!(published["visibility"], "public");

        // ...and the directory says what it is, which is what replaced refusing. A
        // spectator must never have to guess whether the results in front of them belong
        // to a race anybody ran.
        let (status, directory) = req(&services, "GET", crate::api::PUBLIC_EVENTS_PATH, None, None).await;
        assert_eq!(status, StatusCode::OK);
        let listed = directory
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == eid)
            .expect("a published demo event is in the directory");
        assert_eq!(listed["demo"], true, "and is marked as one");

        // Back to private, so the route is not one-way.
        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/visibility"),
            Some("alice"),
            Some(json!({ "visibility": "private" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn an_ordinary_event_is_not_a_demo_and_can_still_be_published() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;

        let (_, event) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(event["demo"], false, "nothing becomes a demo by accident");

        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/visibility"),
            Some("alice"),
            Some(json!({ "visibility": "public" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
}
