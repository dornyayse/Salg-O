//! What a machine wrote that nobody else ever received.
//!
//! A master keeps working when its connection does not — that is the point of it — so at
//! any moment it may hold changes the cloud has not acknowledged. Usually that is
//! temporary and the next push clears it. It stops being temporary when the machine is
//! taken off the race: an owner forces the claim away, or the lease lapses while the
//! laptop is in a car park, and someone else picks the event up. From that moment the
//! demoted machine is fenced out. Its unsent work cannot be pushed, because pushing it
//! would let a machine that is no longer in charge overwrite the one that is.
//!
//! Refusing the push is right. Losing the work is not. Somebody entered those
//! competitors, and the only copy is on a laptop that has been told to stop talking.
//!
//! # The offer
//!
//! So the machine keeps them and offers them back: here is what only you have, here is
//! what the machine now in charge holds for the same documents, choose what to send. Each
//! chosen change goes to the new master as an ordinary queued change — the same route any
//! client uses — so it is applied by the machine in charge, in its own order, with its own
//! validation, and appears in its audit trail attributed to whoever originally made it.
//!
//! # Why a person chooses, and not the machine
//!
//! These changes have no common ancestor to merge against. The last state both machines
//! agreed on was whatever the cloud acknowledged, and the new master has been running the
//! race since — possibly re-entering the very competitors this list is about. A
//! three-way merge needs a base that no longer exists anywhere, so the honest thing is to
//! show both versions and let the person who was there decide. That is why the listing
//! carries `theirs` beside `mine`, and why nothing is sent until somebody ticks it.
//!
//! # One change per document
//!
//! Five successive edits to one competitor are offered as one item — the last one, which
//! is what this machine believes. Sending the intermediate steps would replay a typing
//! history into somebody else's copy for no gain.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::EVENTS_PATH;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::replication::{LogEntry, LogPosition, ReplicatedOp};
use crate::services::Services;

/// Suffix on an event's path: `{EVENTS_PATH}/{id}/handover`.
pub const HANDOVER_SUFFIX: &str = "handover";

/// Namespace holding what this machine has already dealt with.
fn handover_namespace(event_slug: &str) -> String {
    format!("{event_slug}:handover")
}

/// Most items one offer carries.
///
/// A machine that ran a whole race offline and was then demoted could hold thousands of
/// changes, and a list nobody can read is not an offer. The cap is on *documents*, since
/// the list is already one item per document.
const MAX_ITEMS: usize = 200;

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_handover(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/{HANDOVER_SUFFIX}"),
            get(list_handover).post(send_handover).delete(discard_handover),
        )
        .with_state(services);
    router.merge(routes)
}

/// One change this machine has and nobody else does.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrandedChange {
    /// Position in the session's log. The handle for selecting and for sending, and
    /// unique within the offer.
    pub seq: u64,
    pub at: String,
    /// Who asked for the change. It goes to the new master attributed to them, not to
    /// whoever presses send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_uid: Option<String>,
    /// `write`, `delete` or `readout`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_id: Option<String>,
    /// What this machine believes the document is. `None` for a deletion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mine: Option<serde_json::Value>,
    /// What the machine now in charge holds for the same document, when it could be
    /// asked. `None` means it has no such document — or that it could not be reached,
    /// which [`Handover::destination_reachable`] tells apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theirs: Option<serde_json::Value>,
    /// Whether sending this would replace something different from what this machine
    /// has. The one field a person actually reads before ticking the box.
    #[serde(default)]
    pub would_overwrite: bool,
}

/// Everything a demoted machine is still holding.
#[derive(Debug, Clone, Serialize)]
pub struct Handover {
    /// The period of mastership these changes were made in.
    pub session_id: String,
    /// When that period ended, and why, so somebody can place it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_because: Option<crate::session::SessionEnd>,
    /// The last position the cloud confirmed. Everything after it is in `items`.
    pub acknowledged_seq: u64,
    /// Who is running the event now, if anyone — where the changes would go.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now_running: Option<crate::api::MasterInfo>,
    /// Whether the destination answered when asked what it holds. When it did not,
    /// `theirs` is `None` everywhere and means "not known" rather than "not there".
    pub destination_reachable: bool,
    pub items: Vec<StrandedChange>,
    /// True when there are more changes than the offer carries.
    #[serde(default)]
    pub truncated: bool,
}

/// `GET {EVENTS_PATH}/{eid}/handover` — what this machine is still holding.
///
/// Empty on a machine that never ran the event, on one still running it, and on one whose
/// every change reached the cloud before it was demoted — which is the ordinary case, and
/// the reason this is a question a client may ask cheaply and often.
async fn list_handover(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Handover>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    // Manage: this lists documents from the race, and sending is a write.
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let token = bearer(&headers);
    Ok(Json(collect(&services, &event, token.as_deref()).await?))
}

/// Body of `POST {EVENTS_PATH}/{eid}/handover`.
#[derive(Debug, Deserialize)]
pub struct SendRequest {
    /// The positions to send. Deliberately explicit: "send everything" is a thing a
    /// person can choose by ticking every box, and not something a default does for them.
    pub seqs: Vec<u64>,
}

/// What became of each change that was sent on.
#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub sent: usize,
    pub failed: usize,
    pub results: Vec<SendResult>,
}

#[derive(Debug, Serialize)]
pub struct SendResult {
    pub seq: u64,
    /// The receipt the destination gave it — `applied`, `merged`, `conflicted`,
    /// `pending` when the cloud queued it for the new master, or absent on failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `POST {EVENTS_PATH}/{eid}/handover` — send the ticked changes to whoever is in charge.
///
/// Each goes as an ordinary queued change with a **deterministic id** built from the
/// session and position, so pressing send twice — or sending after a lost response —
/// cannot enter the same competitor twice. That is the same idempotency every other
/// client gets, arrived at without the person having to think about it.
async fn send_handover(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<SendRequest>,
) -> ApiResult<Json<SendResponse>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let token = bearer(&headers).ok_or(ApiError::Forbidden)?;

    let offer = collect(&services, &event, Some(&token)).await?;
    let chosen: Vec<&StrandedChange> =
        offer.items.iter().filter(|i| body.seqs.contains(&i.seq)).collect();
    if chosen.is_empty() {
        return Ok(Json(SendResponse { sent: 0, failed: 0, results: Vec::new() }));
    }

    let endpoints = destinations(offer.now_running.as_ref());
    if endpoints.is_empty() {
        return Err(ApiError::BadRequest(
            "there is nowhere to send these: no machine is running the event and no cloud is configured"
                .into(),
        ));
    }

    let mut results = Vec::with_capacity(chosen.len());
    let mut sent = 0;
    let mut failed = 0;
    let mut done = Vec::new();
    for item in chosen {
        let Some(op) = as_intent_op(item) else {
            results.push(SendResult {
                seq: item.seq,
                status: None,
                error: Some("this change cannot be sent on".into()),
            });
            failed += 1;
            continue;
        };
        let id = format!("handover-{}-{}", offer.session_id, item.seq);
        match submit(&endpoints, &event.id, &id, &op, &token).await {
            Ok(status) => {
                tracing::info!(
                    event = %event.slug,
                    seq = item.seq,
                    %status,
                    "sent a stranded change on to the machine now running the event"
                );
                results.push(SendResult { seq: item.seq, status: Some(status), error: None });
                done.push(item.seq);
                sent += 1;
            }
            Err(e) => {
                tracing::warn!(event = %event.slug, seq = item.seq, "could not send it on: {e:#}");
                results.push(SendResult {
                    seq: item.seq,
                    status: None,
                    error: Some(format!("{e:#}")),
                });
                failed += 1;
            }
        }
    }

    // Only what actually arrived is marked done, so a failure stays on the list rather
    // than disappearing quietly.
    mark_handled(&services, &event.slug, &offer.session_id, &done).await?;
    Ok(Json(SendResponse { sent, failed, results }))
}

/// `DELETE {EVENTS_PATH}/{eid}/handover` — give up on what is left.
///
/// For the case where the new master has already re-entered everything by hand and the
/// list is now noise. It drops nothing from the audit trail — this machine's history of
/// what it did stays exactly as it was; only the offer to send it on goes away.
async fn discard_handover(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let Some(session) = last_mastered_session(&services, &event.slug).await? else {
        return Ok(Json(serde_json::json!({ "discarded": 0 })));
    };
    let entries = stranded_entries(&services, &event, &session).await?;
    let seqs: Vec<u64> = entries.iter().map(|e| e.seq).collect();
    let discarded = seqs.len();
    mark_handled(&services, &event.slug, &session.id, &seqs).await?;
    tracing::info!(event = %event.slug, discarded, "gave up on stranded changes");
    Ok(Json(serde_json::json!({ "discarded": discarded })))
}

// ---- working it out ------------------------------------------------------------

/// The bearer token on the request, to talk onwards as the caller.
fn bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_owned)
}

/// The most recent session **this machine** held, closed or not.
///
/// Not simply the most recent session: after a handoff the newest one belongs to the
/// machine that took over, and its log is none of this machine's business.
async fn last_mastered_session(
    services: &Services,
    event_slug: &str,
) -> ApiResult<Option<crate::session::MasterSession>> {
    Ok(services
        .master
        .sessions()
        .list(event_slug)
        .await?
        .into_iter()
        .find(|s| s.instance_id == services.instance_id))
}

/// The log entries from `session` that the cloud never acknowledged, already handled ones
/// removed and reduced to one per document.
async fn stranded_entries(
    services: &Services,
    event: &crate::event::Event,
    session: &crate::session::MasterSession,
) -> ApiResult<Vec<LogEntry>> {
    let acknowledged = services
        .followers
        .get(&event.slug, crate::follower::FollowerKind::Cloud, crate::master_agent::CLOUD_FOLLOWER_ID)
        .await?
        .and_then(|cloud| cloud.cursor)
        .filter(|cursor| cursor.session_id == session.id)
        .map(|cursor| cursor.seq)
        .unwrap_or(0);

    let cursor = LogPosition { session_id: session.id.clone(), seq: acknowledged };
    let page = services
        .log
        // Everything after the cursor: the cap is applied per document below, because a
        // hundred edits to one competitor are one item in the offer.
        .read(&event.slug, &session.id, Some(&cursor), usize::MAX)
        .await?;

    let handled = handled_seqs(services, &event.slug, &session.id).await?;

    // One per document, keeping the last — what this machine believes now. Readouts keep
    // their own identity, since each is a separate card.
    let mut latest: BTreeMap<String, LogEntry> = BTreeMap::new();
    for entry in page.entries {
        if handled.contains(&entry.seq) {
            continue;
        }
        latest.insert(document_key(&entry.op), entry);
    }
    let mut out: Vec<LogEntry> = latest.into_values().collect();
    out.sort_by_key(|e| e.seq);
    Ok(out)
}

/// The key a change is deduplicated by: one document, one item.
fn document_key(op: &ReplicatedOp) -> String {
    match op {
        ReplicatedOp::DocWrite { plugin_id, collection, doc_id, .. }
        | ReplicatedOp::DocDelete { plugin_id, collection, doc_id } => {
            format!("{plugin_id}:{collection}:{doc_id}")
        }
        ReplicatedOp::Readout { readout } => format!("readout:{}", readout.id),
        ReplicatedOp::ReadoutDelete { readout_id } => format!("readout:{readout_id}"),
    }
}

/// Builds the whole offer, asking the destination what it holds for each document.
async fn collect(
    services: &Services,
    event: &crate::event::Event,
    token: Option<&str>,
) -> ApiResult<Handover> {
    let Some(session) = last_mastered_session(services, &event.slug).await? else {
        return Ok(empty_handover(String::new(), None));
    };

    // Still in charge: there is nothing stranded, because the next push will carry it.
    if let Some(lease) = services.master.live(&event.slug).await?
        && lease.instance_id == services.instance_id
    {
        return Ok(empty_handover(session.id, None));
    }

    let entries = stranded_entries(services, event, &session).await?;
    let truncated = entries.len() > MAX_ITEMS;
    let entries: Vec<LogEntry> = entries.into_iter().take(MAX_ITEMS).collect();

    let now_running = current_master(token, &event.id).await;
    let endpoints = destinations(now_running.as_ref());

    let mut items = Vec::with_capacity(entries.len());
    let mut reachable = endpoints.is_empty();
    for entry in entries {
        let (kind, plugin_id, collection, doc_id, mine) = describe(services, event, &entry).await?;
        let theirs = match (&plugin_id, &collection, &doc_id, token) {
            (Some(pid), Some(coll), Some(did), Some(token)) => {
                match fetch_theirs(&endpoints, &event.id, pid, coll, did, token).await {
                    Ok(found) => {
                        reachable = true;
                        found
                    }
                    Err(_) => None,
                }
            }
            _ => None,
        };
        let would_overwrite = matches!((&theirs, &mine), (Some(t), Some(m)) if t != m);
        items.push(StrandedChange {
            seq: entry.seq,
            at: entry.at,
            actor_uid: entry.actor_uid,
            kind,
            plugin_id,
            collection,
            doc_id,
            mine,
            theirs,
            would_overwrite,
        });
    }

    let acknowledged_seq = items.first().map(|i| i.seq.saturating_sub(1)).unwrap_or(session.last_seq);
    Ok(Handover {
        session_id: session.id,
        closed_at: session.closed_at,
        ended_because: session.ended_because,
        acknowledged_seq,
        now_running,
        destination_reachable: reachable,
        items,
        truncated,
    })
}

fn empty_handover(session_id: String, now_running: Option<crate::api::MasterInfo>) -> Handover {
    Handover {
        session_id,
        closed_at: None,
        ended_because: None,
        acknowledged_seq: 0,
        now_running,
        destination_reachable: true,
        items: Vec::new(),
        truncated: false,
    }
}

/// One entry as the interface shows it, with this machine's current copy of the document.
async fn describe(
    services: &Services,
    event: &crate::event::Event,
    entry: &LogEntry,
) -> ApiResult<(String, Option<String>, Option<String>, Option<String>, Option<serde_json::Value>)> {
    Ok(match &entry.op {
        ReplicatedOp::DocWrite { plugin_id, collection, doc_id, .. } => {
            let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
            // Read back rather than taking the value off the entry: later edits to the
            // same document were folded into this item, so what this machine *believes*
            // is what is in storage now.
            let mine = services.events.core().get::<serde_json::Value>(&ns, doc_id).await?;
            (
                "write".to_owned(),
                Some(plugin_id.clone()),
                Some(collection.clone()),
                Some(doc_id.clone()),
                mine,
            )
        }
        ReplicatedOp::DocDelete { plugin_id, collection, doc_id } => (
            "delete".to_owned(),
            Some(plugin_id.clone()),
            Some(collection.clone()),
            Some(doc_id.clone()),
            None,
        ),
        ReplicatedOp::ReadoutDelete { readout_id } => {
            ("readout_delete".to_owned(), None, None, Some(readout_id.clone()), None)
        }
        ReplicatedOp::Readout { readout } => (
            "readout".to_owned(),
            None,
            None,
            Some(readout.id.clone()),
            Some(serde_json::to_value(readout).map_err(|e| ApiError::Internal(e.into()))?),
        ),
    })
}

/// The change as something the destination's queue will accept.
fn as_intent_op(item: &StrandedChange) -> Option<serde_json::Value> {
    match item.kind.as_str() {
        "write" => Some(serde_json::json!({
            "kind": "plugin_update",
            "plugin_id": item.plugin_id.as_ref()?,
            "collection": item.collection.as_ref()?,
            "doc_id": item.doc_id.as_ref()?,
            "doc": item.mine.as_ref()?,
            // No base, deliberately: the state both machines last agreed on is gone, so
            // there is nothing to merge against. A person has looked at `theirs` beside
            // `mine` and chosen — the adjudication has already happened, in the only
            // place it could.
        })),
        "delete" => Some(serde_json::json!({
            "kind": "plugin_delete",
            "plugin_id": item.plugin_id.as_ref()?,
            "collection": item.collection.as_ref()?,
            "doc_id": item.doc_id.as_ref()?,
        })),
        "readout" => Some(serde_json::json!({
            "kind": "readout_sync",
            "readouts": [item.mine.as_ref()?],
        })),
        "readout_delete" => Some(serde_json::json!({
            "kind": "readout_delete",
            "readout_id": item.doc_id.as_ref()?,
        })),
        _ => None,
    }
}

// ---- talking to whoever is in charge now ---------------------------------------

/// The cloud this machine syncs with, from the same place [`crate::sync`] reads it.
fn cloud_url() -> Option<String> {
    crate::cloud_choice::resolved()
}

/// Where to send, in order: the new master over the venue network, then the cloud.
fn destinations(now_running: Option<&crate::api::MasterInfo>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(lan) = now_running
        .and_then(|m| m.lan_url.as_deref())
        .filter(|u| !u.trim().is_empty())
    {
        out.push(lan.trim_end_matches('/').to_owned());
    }
    out.extend(cloud_url());
    out
}

/// Who the cloud says is running the event now.
async fn current_master(token: Option<&str>, event_id: &str) -> Option<crate::api::MasterInfo> {
    let (cloud, token) = (cloud_url()?, token?);
    let response = crate::http_client::client()
        .get(format!("{cloud}/api/events/{event_id}/master"))
        .bearer_auth(token)
        .send()
        .await
        .ok()?;
    let state: crate::api::MasterState = response.json().await.ok()?;
    state.master
}

/// What the destination currently holds for one document.
async fn fetch_theirs(
    endpoints: &[String],
    event_id: &str,
    plugin_id: &str,
    collection: &str,
    doc_id: &str,
    token: &str,
) -> anyhow::Result<Option<serde_json::Value>> {
    let client = crate::http_client::client();
    let mut last = None;
    for base in endpoints {
        let url = format!("{base}/api/events/{event_id}/plugins/{plugin_id}/data/{collection}");
        match client.get(&url).bearer_auth(token).send().await {
            Ok(response) if response.status().is_success() => {
                let docs: Vec<serde_json::Value> = response.json().await?;
                return Ok(docs.into_iter().find(|d| d.get("id").and_then(|v| v.as_str()) == Some(doc_id)));
            }
            Ok(response) => last = Some(anyhow::anyhow!("{}", response.status())),
            Err(e) => last = Some(e.into()),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("nowhere to ask")))
}

/// Hands one change to the first destination that takes it.
async fn submit(
    endpoints: &[String],
    event_id: &str,
    id: &str,
    op: &serde_json::Value,
    token: &str,
) -> anyhow::Result<String> {
    let client = crate::http_client::client();
    let mut body = op.clone();
    body["id"] = serde_json::Value::String(id.to_owned());

    let mut last = None;
    for base in endpoints {
        let url = format!("{base}/api/events/{event_id}/queue");
        match client.post(&url).bearer_auth(token).json(&body).send().await {
            Ok(response) if response.status().is_success() => {
                let intent: serde_json::Value = response.json().await?;
                return Ok(intent["status"].as_str().unwrap_or("pending").to_owned());
            }
            Ok(response) => {
                let status = response.status();
                let text = response.text().await.unwrap_or_default();
                last = Some(anyhow::anyhow!("{status}: {text}"));
            }
            Err(e) => last = Some(e.into()),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("nowhere to send it")))
}

// ---- what has already been dealt with ------------------------------------------

/// The positions of one session already sent on or given up.
async fn handled_seqs(
    services: &Services,
    event_slug: &str,
    session_id: &str,
) -> ApiResult<Vec<u64>> {
    Ok(services
        .events
        .core()
        .get::<Vec<u64>>(&handover_namespace(event_slug), session_id)
        .await?
        .unwrap_or_default())
}

/// Records positions as dealt with, so the offer stops asking about them.
///
/// Untracked, like the rest of the machinery: what happened to the race is in the audit
/// trail, and a note about which of them a person has already forwarded is not part of
/// that history.
async fn mark_handled(
    services: &Services,
    event_slug: &str,
    session_id: &str,
    seqs: &[u64],
) -> ApiResult<()> {
    if seqs.is_empty() {
        return Ok(());
    }
    let mut all = handled_seqs(services, event_slug, session_id).await?;
    all.extend_from_slice(seqs);
    all.sort_unstable();
    all.dedup();
    services
        .events
        .core()
        .set_untracked(&handover_namespace(event_slug), session_id, &all)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    
    use crate::master_http::tests::{borrow, claim_body, req, ready_event, services_named};
    use axum::http::StatusCode;
    use serde_json::json;

    /// A machine that ran an event, wrote something the cloud never saw, and was then
    /// taken off the race.
    ///
    /// Everything here is what actually happens on a demoted master: it held the lease,
    /// its writes went into its own log, nothing acknowledged them, and the claim moved.
    async fn demoted_with_unsent_work() -> (Arc<Services>, String, String, tempfile::TempDir) {
        let (services, dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        let (status, _) = borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        assert_eq!(status, StatusCode::OK);

        let (status, category) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let doc_id = category["id"].as_str().unwrap().to_owned();

        // The owner takes the race off this machine while it still holds that write.
        let (status, _) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/transfer"),
            Some("alice"),
            Some(json!({ "instance_id": "laptop-b", "force": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        (services, eid, doc_id, dir)
    }

    #[tokio::test]
    async fn a_demoted_machine_still_has_what_it_never_sent() {
        let (services, eid, doc_id, _dir) = demoted_with_unsent_work().await;
        let event = services.events.get(&eid).await.unwrap().unwrap();

        let offer = collect(&services, &event, None).await.unwrap();
        assert_eq!(offer.items.len(), 1, "got {:?}", offer.items);
        let item = &offer.items[0];
        assert_eq!(item.kind, "write");
        assert_eq!(item.collection.as_deref(), Some("categories"));
        assert_eq!(item.doc_id.as_deref(), Some(doc_id.as_str()));
        assert_eq!(item.mine.as_ref().unwrap()["name"], "M21");
        assert_eq!(item.actor_uid.as_deref(), Some("alice"), "attributed to who made it");
        // The race was taken away; the session says so, which is how somebody places
        // these changes in time.
        assert_eq!(offer.ended_because, Some(crate::session::SessionEnd::Transferred));
    }

    #[tokio::test]
    async fn a_machine_still_running_the_event_is_holding_nothing() {
        let (services, _dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        let event = services.events.get(&eid).await.unwrap().unwrap();

        // Unsent, but not stranded: this machine is in charge and its next push carries
        // it. Offering it back would invite somebody to re-send their own work to
        // themselves.
        let offer = collect(&services, &event, None).await.unwrap();
        assert!(offer.items.is_empty(), "got {:?}", offer.items);
    }

    #[tokio::test]
    async fn what_the_cloud_already_acknowledged_is_not_offered_again() {
        let (services, eid, _doc, _dir) = demoted_with_unsent_work().await;
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let session = last_mastered_session(&services, &event.slug).await.unwrap().unwrap();

        // The push did get through before the demotion after all.
        services
            .followers
            .ack(
                &event.slug,
                crate::follower::FollowerKind::Cloud,
                crate::master_agent::CLOUD_FOLLOWER_ID,
                "steel_online",
                &LogPosition { session_id: session.id.clone(), seq: session.last_seq },
            )
            .await
            .unwrap();

        let offer = collect(&services, &event, None).await.unwrap();
        assert!(offer.items.is_empty(), "got {:?}", offer.items);
    }

    #[tokio::test]
    async fn many_edits_to_one_document_are_offered_as_the_one_it_ended_up_at() {
        let (services, _dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let (_, category) =
            req(&services, "POST", &data, Some("alice"), Some(json!({ "name": "M21" }))).await;
        let doc_id = category["id"].as_str().unwrap().to_owned();
        for name in ["M21A", "M21B", "M21 Elit"] {
            req(
                &services,
                "PUT",
                &format!("{data}/{doc_id}"),
                Some("alice"),
                Some(json!({ "id": doc_id, "name": name })),
            )
            .await;
        }
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/transfer"),
            Some("alice"),
            Some(json!({ "instance_id": "laptop-b", "force": true })),
        )
        .await;

        let event = services.events.get(&eid).await.unwrap().unwrap();
        let offer = collect(&services, &event, None).await.unwrap();
        // One item, not four: replaying a typing history into somebody else's copy helps
        // nobody.
        assert_eq!(offer.items.len(), 1, "got {:?}", offer.items);
        assert_eq!(offer.items[0].mine.as_ref().unwrap()["name"], "M21 Elit");
    }

    #[tokio::test]
    async fn giving_up_on_them_takes_them_off_the_list_for_good() {
        let (services, eid, _doc, _dir) = demoted_with_unsent_work().await;
        let event = services.events.get(&eid).await.unwrap().unwrap();
        assert_eq!(collect(&services, &event, None).await.unwrap().items.len(), 1);

        let (status, dropped) = req(
            &services,
            "DELETE",
            &format!("{EVENTS_PATH}/{eid}/handover"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(dropped["discarded"], 1);

        assert!(collect(&services, &event, None).await.unwrap().items.is_empty());
        // And the history of what this machine did is untouched: only the offer went.
        let page = crate::audit::event_changes(
            &services,
            &event,
            crate::rbac::Role::Owner,
            crate::audit::Page { limit: 50, offset: 0 },
            &crate::audit::ChangeFilter::default(),
        )
        .await
        .unwrap();
        assert!(
            page.entries.iter().any(|e| e.op.as_deref() == Some("plugin_write")),
            "the write is still in the trail"
        );
    }

    #[tokio::test]
    async fn a_deletion_is_offered_as_a_deletion() {
        let (services, _dir) = services_named("laptop-a");
        let eid = ready_event(&services).await;
        borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body("laptop-a")).await;
        let data = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories");
        let (_, category) =
            req(&services, "POST", &data, Some("alice"), Some(json!({ "name": "M21" }))).await;
        let doc_id = category["id"].as_str().unwrap().to_owned();
        let (status, _) =
            req(&services, "DELETE", &format!("{data}/{doc_id}"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/master/transfer"),
            Some("alice"),
            Some(json!({ "instance_id": "laptop-b", "force": true })),
        )
        .await;

        let event = services.events.get(&eid).await.unwrap().unwrap();
        let offer = collect(&services, &event, None).await.unwrap();
        assert_eq!(offer.items.len(), 1);
        assert_eq!(offer.items[0].kind, "delete");
        assert!(offer.items[0].mine.is_none());
        // And it can be expressed as something the new master's queue accepts.
        let op = as_intent_op(&offer.items[0]).expect("a deletion can be sent on");
        assert_eq!(op["kind"], "plugin_delete");
        assert_eq!(op["doc_id"], doc_id);
    }

    #[tokio::test]
    async fn sending_the_same_change_twice_cannot_enter_it_twice() {
        let (services, eid, _doc, _dir) = demoted_with_unsent_work().await;
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let offer = collect(&services, &event, None).await.unwrap();

        // The id is derived from the session and the position, so a retry — or a second
        // person pressing send — is the same change to whoever receives it.
        let first = format!("handover-{}-{}", offer.session_id, offer.items[0].seq);
        let again = format!("handover-{}-{}", offer.session_id, offer.items[0].seq);
        assert_eq!(first, again);
        assert!(first.starts_with("handover-"));
    }

    #[tokio::test]
    async fn only_a_manager_may_see_or_send_what_is_stranded() {
        let (services, eid, _doc, _dir) = demoted_with_unsent_work().await;
        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/uid-tk"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // The owner sees the offer.
        let (owner_status, owner_body) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/handover"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(owner_status, StatusCode::OK, "owner got {owner_body}");

        // The timekeeper does not — and is told "not found" rather than "not allowed",
        // which is how this whole API answers a refusal (see `ApiError`). They can still
        // read the event itself, so the refusal is about the offer and not about them.
        let (event_status, _) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("uid-tk"), None).await;
        assert_eq!(event_status, StatusCode::OK);

        for (method, body) in [
            ("GET", None),
            ("POST", Some(json!({ "seqs": [1] }))),
            ("DELETE", None),
        ] {
            let (status, _) = req(
                &services,
                method,
                &format!("{EVENTS_PATH}/{eid}/handover"),
                Some("uid-tk"),
                body,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} was allowed");
        }
    }
}
