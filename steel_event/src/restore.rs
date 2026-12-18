//! Putting an event back to a backup file: `POST {EVENTS_PATH}/{eid}/restore`.
//!
//! The one way a file goes back *over* an event rather than beside it (`export_http`'s import
//! never overwrites, and its merges never delete). Afterwards the event holds exactly what the
//! file holds — every document the file has is written, every one it lacks is deleted, and the
//! card reads likewise — so work done since the file was taken is gone. Hence the guards:
//!
//! * **The file must be of this event** — the same id. A file of another race is refused, never
//!   poured into this one.
//! * **The same format.** An event migrated since the file was taken would get data written by
//!   one set of rules into an event read by another; that file goes back in as a new event.
//! * **Manager and above, and the race must be writable here** (`require_writable`): a race a
//!   venue machine is running is restored on that machine, or not at all.
//! * **One operation**, so the history shows it as one act and undoing it brings the event back
//!   to how it was a moment before.
//!
//! What the file does not decide: who may see and run the event (members, invitations,
//! organisation grants, visibility), its id, handle and creation, and whether it is a demo —
//! all of those stay as they are here. A collection the format has and the file lacks (one the
//! exporter could not read, or one added since) is left alone and named in the answer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::Json;
use serde::Serialize;

use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::export_http::{check_handles, read_file, EventImport};
use crate::http_error::{ApiError, ApiResult};
use crate::replication::ReplicatedOp;
use crate::services::Services;

/// Suffix on an event's path: `POST {EVENTS_PATH}/{eid}/restore`.
pub const RESTORE_SUFFIX: &str = "restore";

/// What a restore did.
#[derive(Debug, Serialize)]
pub struct Restored {
    /// The operation it was recorded as — the one to revert to undo it.
    pub operation: String,
    /// Documents written because the file's copy differed or was missing here.
    pub written: usize,
    /// Documents deleted because the file does not have them.
    pub deleted: usize,
    /// Documents already exactly as in the file.
    pub unchanged: usize,
    pub readouts_written: usize,
    pub readouts_deleted: usize,
    /// Whether the event's own settings (name, round options, the finish's round) changed.
    pub settings_changed: bool,
    /// Collections the format has and the file does not, left as they were.
    pub untouched: Vec<String>,
    /// Entries of the change log the file carried that this event did not have.
    pub history: usize,
}

pub(crate) async fn restore_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    operation: crate::audit::Operation,
    Path(eid): Path<String>,
    Json(mut file): Json<EventImport>,
) -> ApiResult<Json<Restored>> {
    let (here, role) = crate::events_http::authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let theirs = read_file(&mut file)?;
    if theirs.id != here.id {
        return Err(ApiError::Conflict(serde_json::json!({
            "error": format!(
                "this file is of another event ({:?}); only a file of this event can restore it",
                theirs.name
            ),
            "other_event": true,
        })));
    }
    let format_of = |e: &crate::event::Event| e.schema.as_ref().map(|s| s.plugin_id.clone());
    if format_of(&theirs).is_some() && format_of(&theirs) != format_of(&here) {
        return Err(ApiError::Conflict(serde_json::json!({
            "error": "this event has moved to another format since the file was taken; read the \
                      file in as a new event instead",
            "other_format": true,
        })));
    }
    crate::master_http::require_writable(&services, &here).await?;
    check_handles(&file, &here)?;

    let operation = operation.or_labelled("Restored the event from a backup file");
    let op_id = operation.id.clone();
    let actor = Actor::from_claims(&claims).during(operation);

    // The event's own settings, only the parts a race's day is made of.
    let mut event = here.clone();
    event.name = theirs.name.clone();
    if theirs.schema.is_some() {
        event.schema = theirs.schema.clone();
    }
    event.active_stage = theirs.active_stage.clone();
    event.accepting_readouts = theirs.accepting_readouts;
    let settings_changed = event != here;
    if settings_changed {
        services.events.import(event.clone(), &actor).await?;
    }

    let (mut written, mut deleted, mut unchanged) = (0usize, 0usize, 0usize);
    let mut untouched = Vec::new();
    for format in crate::format_host::all() {
        if crate::format_host::of_event(&event).map(|f| f.id()) != Some(format.id()) {
            continue;
        }
        let pid = format.id();
        let given = file.plugins.get(pid);
        for collection in format.collections() {
            let Some(docs) = given.and_then(|c| c.get(&collection.name)) else {
                untouched.push(collection.name.clone());
                continue;
            };
            let ns = crate::format_host::data_namespace(&event.slug, pid, &collection.name);
            let current: BTreeMap<String, serde_json::Value> = services
                .events
                .core()
                .get_by_prefix::<serde_json::Value>(&ns, "", "$")
                .await?
                .into_iter()
                .collect();
            let context = serde_json::json!({ "plugin": pid, "collection": collection.name });
            let mut kept = BTreeSet::new();
            for doc in docs {
                let doc_id = doc["id"].as_str().expect("checked").to_owned();
                kept.insert(doc_id.clone());
                if current.get(&doc_id) == Some(doc) {
                    unchanged += 1;
                    continue;
                }
                services
                    .events
                    .core()
                    .set(&ns, &doc_id, doc, actor.context_with("restore_document", context.clone()))
                    .await?;
                crate::replication::record(
                    &services,
                    &event,
                    ReplicatedOp::DocWrite {
                        plugin_id: pid.to_owned(),
                        collection: collection.name.clone(),
                        doc_id,
                        doc: doc.clone(),
                    },
                    None,
                    &actor,
                )
                .await?;
                written += 1;
            }
            for doc_id in current.keys().filter(|id| !kept.contains(*id)) {
                services
                    .events
                    .core()
                    .delete(&ns, doc_id, actor.context_with("restore_delete", context.clone()))
                    .await?;
                crate::replication::record(
                    &services,
                    &event,
                    ReplicatedOp::DocDelete {
                        plugin_id: pid.to_owned(),
                        collection: collection.name.clone(),
                        doc_id: doc_id.clone(),
                    },
                    None,
                    &actor,
                )
                .await?;
                deleted += 1;
            }
        }
    }

    let (mut readouts_written, mut readouts_deleted) = (0usize, 0usize);
    let current: BTreeMap<String, crate::readout::SiReadout> = services
        .readouts
        .list(&event.slug)
        .await?
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();
    let kept: BTreeSet<&str> = file.readouts.iter().map(|r| r.id.as_str()).collect();
    for readout in &file.readouts {
        if current.get(&readout.id) == Some(readout) {
            continue;
        }
        services.readouts.put(&event.slug, readout, &actor).await?;
        crate::replication::record(
            &services,
            &event,
            ReplicatedOp::Readout { readout: readout.clone() },
            None,
            &actor,
        )
        .await?;
        readouts_written += 1;
    }
    for id in current.keys().filter(|id| !kept.contains(id.as_str())) {
        services.readouts.delete(&event.slug, id, &actor).await?;
        readouts_deleted += 1;
    }

    // The history the file carried, where this event has lost some of its own: entries already
    // here are kept, so a file of this event mostly adds nothing.
    let history = crate::export_http::restore_history(&services, &event, &file.history).await?;

    #[cfg(feature = "auth")]
    crate::stats::wrote(&event.id);
    tracing::warn!(
        event = %event.slug,
        written,
        deleted,
        readouts_written,
        readouts_deleted,
        by = %claims.sub,
        "restored an event from a backup file"
    );
    Ok(Json(Restored {
        operation: op_id,
        written,
        deleted,
        unchanged,
        readouts_written,
        readouts_deleted,
        settings_changed,
        untouched,
        history,
    }))
}
