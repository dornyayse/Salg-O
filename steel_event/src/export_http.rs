//! One file holding a whole event.
//!
//! Every club's operating guide for every timing system ends the same way: save the competition
//! to a file and email it to somebody. Operators do it because a race is a day's work held on
//! one laptop and a laptop is a thing that gets dropped.
//!
//! **What is in it:** the event document, every format collection, and the card readouts —
//! enough to see what the event was and what happened at it. Deliberately not the replication
//! log, follower roll or change queue: machinery for getting data between machines, meaningless
//! in a file, and ten times the size for nothing. Not the audit trail either, which is the one
//! omission worth arguing about — it is the largest thing in the database, and a backup people
//! avoid taking because it is slow is worse than one holding slightly less.
//!
//! **Reading one back.** The import brings a file in as a *new* event, never over an existing
//! one: an import that could overwrite would be a way to destroy a race currently being timed,
//! from a laptop holding a morning-old copy, with one wrong click. Putting an event back to a
//! file of itself is a separate, guarded act on the event's own settings — `crate::restore`. The id and slug the file carries are
//! kept when this machine does not already have them — which is what makes a restore onto a
//! replacement laptop a real restore, addressable by the same handles — and the import is
//! refused outright when it does.
//!
//! Not restored, and why:
//!
//! * **Visibility** — a file saying "public" would silently republish an event to every
//!   signed-in user of whatever server it landed in. It comes back private: one toggle away, and
//!   the safe way to be wrong.
//! * **Organisation grants the importer could not make themselves** — refused everywhere else
//!   (`set_org_grant`), and a file is not a way round it.
//! * **The change trail** — the import writes the documents, so the trail records an import.
//!   Restoring writes that did not happen here would be a record of a race nobody ran.
//!
//! Membership *is* restored and the importer added as owner: the file is a copy of an event
//! whose staff should be able to open it again, and somebody has to be able to administer what
//! they just brought in.
//!
//! **Duplicating** (`POST {EVENTS_PATH}/{id}/duplicate`) reads the file back at once as a new,
//! private **demo** event to practise on, with its access on the import's terms (people,
//! invitations, the asker an owner, grants the asker could make), preset, slip and demo cards.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::EVENTS_PATH;
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// Suffix on an event's path: `GET {EVENTS_PATH}/{id}/export`.
pub const EXPORT_SUFFIX: &str = "export";

/// Suffix on an event's path: `POST {EVENTS_PATH}/{id}/duplicate`.
pub const DUPLICATE_SUFFIX: &str = "duplicate";

/// Path of the import route: `POST {EVENTS_PATH}/import`.
///
/// Not under an event id, because it is how an event that is on no machine gets onto one.
pub const IMPORT_SUFFIX: &str = "import";

/// The shape written into the file, so a reader can tell what it has.
const FORMAT: &str = "steel.event";
const FORMAT_VERSION: u32 = 1;

/// How large a file will be read.
///
/// Axum's default is 2 MB, which a season-long multi-day event exceeds without being
/// unusual. The number is a memory ceiling — the whole file is parsed at once — chosen to
/// be far above any real race and far below what would take a laptop down.
pub(crate) const MAX_IMPORT_BYTES: usize = 64 * 1024 * 1024;

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_export(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(&format!("{EVENTS_PATH}/{{eid}}/{EXPORT_SUFFIX}"), get(export_event))
        .route(
            &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}"),
            post(import_event).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .route(&format!("{EVENTS_PATH}/{{eid}}/{DUPLICATE_SUFFIX}"), post(duplicate_event))
        .route(
            &format!("{EVENTS_PATH}/{{eid}}/{}", crate::restore::RESTORE_SUFFIX),
            post(crate::restore::restore_event).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .with_state(services);
    router.merge(routes)
}

/// A whole event, as a file.
#[derive(Debug, Serialize)]
pub struct EventExport {
    /// What this is, so a file found on a memory stick in a year can be identified.
    pub format: &'static str,
    pub version: u32,
    /// Which steel wrote it. A file outliving the version that made it is the ordinary
    /// case, and knowing which one is the difference between reading it and guessing.
    pub steel_version: String,
    pub exported_at: String,
    pub event: crate::event::Event,
    /// Plugin id → collection name → documents.
    pub plugins: BTreeMap<String, BTreeMap<String, Vec<serde_json::Value>>>,
    pub readouts: Vec<crate::readout::SiReadout>,
    /// The event's change log, when it was asked for (`?history=true`): every recorded change
    /// to the event document, its collections and its card reads, as stored. Absent from an
    /// ordinary export — it is the largest thing in the database — and read back by every
    /// import that finds it ([`restore_history`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<HistoryEntry>>,
}

/// One recorded change, as a file carries it: where it was kept, its key, and the entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// `event`, `readouts` or `plugin` — which of the event's stores the change was made to.
    pub store: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// The change's key in that store, `_change:{document}:{time}:{seq}`.
    pub key: String,
    /// The change itself (`steel_core::ChangeEntry`), verbatim.
    pub entry: serde_json::Value,
}

/// `GET {EVENTS_PATH}/{eid}/export?history=true`.
#[derive(Debug, Default, Deserialize)]
pub struct ExportQuery {
    #[serde(default)]
    pub history: bool,
}

/// `GET {EVENTS_PATH}/{eid}/export` — the whole event as one downloadable file.
///
/// Manager and above, and only the collections that role could have listed: the file
/// carries documents verbatim, so it must not become a way to read what a plugin declared
/// private.
async fn export_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    axum::extract::Query(query): axum::extract::Query<ExportQuery>,
) -> ApiResult<axum::response::Response> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let mut export = export_of(&services, &event, role).await?;
    if query.history {
        export.history = Some(history_of(&services, &event, role).await?);
    }

    // Named for the event and the day, because these files end up in an inbox next to
    // five others and `export.json` tells nobody which race it was.
    let filename = format!(
        "{}-{}.steel.json",
        event.slug,
        chrono::Utc::now().format("%Y-%m-%d")
    );
    Ok((
        [(
            axum::http::header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )],
        Json(export),
    )
        .into_response())
}

/// The whole event as one file, for whoever is going to write it somewhere.
///
/// Split out of the route so [`crate::backup`] can take the same file on a timer without
/// going through HTTP as itself — a machine backing itself up has no request to be the
/// caller of, and inventing one would mean inventing an identity for it too.
///
/// `role` is what the collections are filtered by, exactly as on the route: the file
/// carries documents verbatim, so it must not become a way to read what a plugin declared
/// private. The backup loop passes [`Role::Owner`], which is right — it is the machine
/// copying its own database, not a person reading somebody else's race.
pub async fn export_of(
    services: &Services,
    event: &crate::event::Event,
    role: crate::rbac::Role,
) -> ApiResult<EventExport> {
    let mut plugins: BTreeMap<String, BTreeMap<String, Vec<serde_json::Value>>> = BTreeMap::new();
    for format in crate::format_host::all() {
        // Only what this event actually runs. Every installed plugin has a namespace for
        // every event whether or not it is enabled, so exporting the lot filled a race's
        // file with the empty collections of three formats nobody chose.
        if crate::format_host::of_event(event).map(|f| f.id()) != Some(format.id()) {
            continue;
        }
        let mut collections: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
        for collection in format.collections() {
            if !collection.read.satisfied_by(role) {
                continue;
            }
            let ns =
                crate::format_host::data_namespace(&event.slug, format.id(), &collection.name);
            let docs: Vec<serde_json::Value> = services
                .events
                .core()
                .get_by_prefix::<serde_json::Value>(&ns, "", "$")
                .await?
                .into_iter()
                .map(|(_, doc)| doc)
                .collect();
            // Empty collections are kept: "there are no results yet" is information, and
            // a reader that has to guess whether a missing key means empty or means the
            // plugin was absent is a reader that will guess wrong.
            collections.insert(collection.name.clone(), docs);
        }
        if !collections.is_empty() {
            plugins.insert(format.id().to_owned(), collections);
        }
    }

    Ok(EventExport {
        format: FORMAT,
        version: FORMAT_VERSION,
        steel_version: crate::api::current_version().to_string(),
        exported_at: chrono::Utc::now().to_rfc3339(),
        readouts: services.readouts.list(&event.slug).await?,
        plugins,
        event: event.clone(),
        history: None,
    })
}

/// The event's change log, for a file: the event document's changes, every collection's the
/// caller may read, and the card reads'. Filtered by role exactly as the collections are,
/// because an entry carries the document it changed.
pub async fn history_of(
    services: &Services,
    event: &crate::event::Event,
    role: crate::rbac::Role,
) -> ApiResult<Vec<HistoryEntry>> {
    let core = services.events.core();
    let mut out = Vec::new();
    let mut take = |store: &str, plugin: Option<&str>, collection: Option<&str>, rows: Vec<(String, serde_json::Value)>| {
        for (key, entry) in rows {
            out.push(HistoryEntry {
                store: store.to_owned(),
                plugin: plugin.map(str::to_owned),
                collection: collection.map(str::to_owned),
                key,
                entry,
            });
        }
    };
    let own = format!("_change:{}:", event.id);
    take("event", None, None, core.get_by_prefix(crate::event::EVENTS_NAMESPACE, &own, "$").await?);
    let readouts = crate::readout::SiReadoutStore::namespace(&event.slug);
    take("readouts", None, None, core.get_by_prefix(&readouts, "_change:", "$").await?);
    for format in crate::format_host::all() {
        if crate::format_host::of_event(event).map(|f| f.id()) != Some(format.id()) {
            continue;
        }
        for collection in format.collections() {
            if !collection.read.satisfied_by(role) {
                continue;
            }
            let ns = crate::format_host::data_namespace(&event.slug, format.id(), &collection.name);
            take("plugin", Some(format.id()), Some(&collection.name), core.get_by_prefix(&ns, "_change:", "$").await?);
        }
    }
    Ok(out)
}

/// Puts a file's change log back: each entry the event's stores do not already hold, verbatim
/// and untracked — it is the record of what was done, not something being done now. Entries
/// already here (the same event's own history, a file read in twice) are left as they are.
///
/// Every entry is checked before any is written, as the rest of a file is: one of this event's
/// stores, a plugin the event runs, a change key and nothing else, and for the event document
/// only this event's own changes — the event store is shared by every event on the machine.
/// Returns how many were written.
pub async fn restore_history(
    services: &Services,
    event: &crate::event::Event,
    history: &[HistoryEntry],
) -> ApiResult<usize> {
    let own = format!("_change:{}:", event.id);
    let mut places = Vec::with_capacity(history.len());
    for item in history {
        let key_ok = item.key.starts_with("_change:")
            && item.key.len() <= 512
            && item.key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-' | '.' | '+'))
            && item.entry.is_object();
        let ns = match (item.store.as_str(), &item.plugin, &item.collection) {
            ("event", None, None) if item.key.starts_with(&own) => Some(crate::event::EVENTS_NAMESPACE.to_owned()),
            ("readouts", None, None) => Some(crate::readout::SiReadoutStore::namespace(&event.slug)),
            ("plugin", Some(plugin), Some(collection))
                if event.plugins.iter().any(|id| id == plugin) && is_safe_handle(plugin) && is_safe_handle(collection) =>
            {
                Some(crate::format_host::data_namespace(&event.slug, plugin, collection))
            }
            _ => None,
        };
        match ns {
            Some(ns) if key_ok => places.push((ns, item)),
            _ => {
                return Err(ApiError::BadRequest(format!(
                    "the file's history holds an entry this event cannot take: {} {}",
                    item.store, item.key
                )))
            }
        }
    }
    let core = services.events.core();
    let mut written = 0usize;
    for (ns, item) in places {
        let here: Option<serde_json::Value> = core.get(&ns, &item.key).await?;
        if here.is_none() {
            core.set_untracked(&ns, &item.key, &item.entry).await?;
            written += 1;
        }
    }
    Ok(written)
}

/// A file being read back in.
///
/// Deliberately its own type rather than `EventExport` with `Deserialize` bolted on: what
/// is written is decided here, what is accepted must be decided by what a *file* may
/// contain. Everything except the event itself defaults, so a file from a steel that did
/// not have readouts — or a hand-trimmed one — still loads.
#[derive(Debug, Deserialize)]
pub struct EventImport {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub event: Option<crate::event::Event>,
    #[serde(default)]
    pub plugins: BTreeMap<String, BTreeMap<String, Vec<serde_json::Value>>>,
    #[serde(default)]
    pub readouts: Vec<crate::readout::SiReadout>,
    /// The change log, when the file was saved with it.
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
}

/// How to read a file back when the event it names is already here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportMode {
    /// Bring it in as a new event, and refuse if it is already on this machine. The
    /// default, and the safe one: nothing that exists is touched.
    #[default]
    New,
    /// Put back what is missing from an event that is already here, and leave everything
    /// else alone.
    ///
    /// The case this exists for: something was deleted by mistake this morning, and there
    /// is a file from last night. A file is always *older* than what it is being merged
    /// into — it was taken from this same event earlier — so what it can honestly do is
    /// restore what has gone, never overrule what has happened since. A document already
    /// here is left exactly as it is and counted, so the interface can say "eleven
    /// documents in the file differ from what is here and were kept as they are".
    Merge,
    /// As `Merge`, and where a document differs, the file's version wins.
    ///
    /// For the other half of the same morning: the deletion was not a mistake but the
    /// *edits* were, and last night's file is the good copy. Separate from `Merge` rather
    /// than a flag on it because it is the only mode that can lose work, and a mode is
    /// something you choose rather than forget to unset.
    MergeOverwriting,
}

/// What an import did, in the terms the person who pressed the button asked for it in.
#[derive(Debug, Serialize)]
pub struct Imported {
    pub id: String,
    pub slug: String,
    pub name: String,
    /// Plugin documents written, across every collection.
    pub documents: usize,
    /// Card readouts written.
    pub readouts: usize,
    /// Documents the file holds that are already here, unchanged by this import.
    ///
    /// Zero for a fresh import. On a merge it is the number worth saying out loud: those
    /// are the ones where the file and the machine disagreed, or agreed exactly, and
    /// either way nothing was written for them.
    #[serde(default)]
    pub kept: usize,
    /// Whether this went into an event that was already here.
    #[serde(default)]
    pub merged: bool,
    /// Entries of the change log the file carried that were put back.
    #[serde(default)]
    pub history: usize,
    /// Whether this build carries the format the event runs. An event whose format is
    /// missing still imports — the data is the irreplaceable part — and the interface can
    /// say which screen will not open until the machine is updated.
    pub plugins: crate::format_check::EnsureReport,
}

/// `POST {EVENTS_PATH}/import` — put a file back, as a new event.
///
/// Any signed-in user, exactly like creating one: an import *is* a creation, of an event
/// they end up owning, and there is nothing here a person who can press "new event"
/// cannot already do by hand.
#[derive(Debug, Default, Deserialize)]
pub struct ImportQuery {
    #[serde(default)]
    pub mode: ImportMode,
}

async fn import_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    _headers: HeaderMap,
    operation: crate::audit::Operation,
    axum::extract::Query(query): axum::extract::Query<ImportQuery>,
    Json(mut file): Json<EventImport>,
) -> ApiResult<(StatusCode, Json<Imported>)> {
    crate::rate_limit::IMPORTS.spend(&claims.sub)?;
    let mut event = read_file(&mut file)?;

    // Is it already here? That is the whole difference between the two things this route
    // does: bring an event in, or put back what is missing from one.
    let existing = services.events.get(&event.id).await?;
    let merging = match (query.mode, &existing) {
        (ImportMode::New, Some(_)) => {
            return Err(ApiError::Conflict(serde_json::json!({
                "error": "this event is already on this machine; merge the file into it, or \
                          delete it first if you mean to replace it",
                "event_id": event.id,
                "can_merge": true,
            })));
        }
        (ImportMode::New, None) => false,
        (_, Some(_)) => true,
        (_, None) => {
            // A merge into nothing is an import. Said rather than refused: somebody
            // pressing "merge" on a machine that has never seen this event wants the
            // event, and refusing on a technicality helps nobody.
            false
        }
    };

    // A slug collision is refused in every mode. Two events sharing one would share every
    // plugin collection and every readout, which is not a merge but a corruption.
    if !merging
        && services
            .events
            .list()
            .await?
            .iter()
            .any(|e| e.slug == event.slug && e.id != event.id)
    {
        return Err(ApiError::Conflict(serde_json::json!({
            "error": "another event on this machine already uses this event's handle",
            "slug": event.slug,
        })));
    }

    // One act, so a merge is one line in the history and can be undone as one — which is
    // exactly what somebody who has just merged the wrong file wants.
    let actor = Actor::from_claims(&claims).during(operation.or_labelled(match merging {
        true => "Merged a backup file",
        false => "Read in a backup file",
    }));

    if !merging {
        // Restored membership, plus the importer as an owner. Somebody has to be able to
        // administer what they have just brought in, and it must not depend on the file
        // happening to name them.
        event.members.insert(claims.sub.clone(), crate::rbac::Role::Owner);
        // You may only lend out access you actually have, here as everywhere else.
        let memberships =
            crate::access::OrgMemberships::load(&services.orgs, &claims.sub).await?;
        event.org_grants.retain(|grant| memberships.role_in(&grant.org_id).is_some());
        // Not restored: a file that says "public" would republish the event to every
        // signed-in user of this server without anyone choosing it.
        event.visibility = crate::org::Visibility::Private;
    }

    // Everything the file says is checked before anything is written. A refusal halfway
    // through would leave a half-restored event on the machine — which is the state a
    // person reaching for a backup is least able to deal with, and the hardest to notice
    // — so the whole file is read for sense first and stored second.
    check_handles(&file, &event)?;

    let event = match existing {
        // Merging into what is here: the event document is not the file's to rewrite.
        // Who may see this race, and who runs it, was decided on this machine.
        Some(here) if merging => {
            // Manager and above, like every other write to a race. A merge writes
            // documents into an event somebody else owns, so it needs what writing them
            // one at a time would need.
            let (_, role) = crate::events_http::authorize(&services, &here.id, &claims).await?;
            if !role.can_manage() {
                return Err(ApiError::Forbidden);
            }
            crate::master_http::require_writable(&services, &here).await?;
            here
        }
        _ => services.events.import(event, &actor).await?,
    };

    // Documents next. Written straight to the store rather than through `write_doc`:
    // there is no plugin validation to re-run (these documents were validated when they
    // were first written, possibly by a version of the format this machine does not have)
    // and no replication to record (a brand-new event has no master and no followers).
    let mut documents = 0usize;
    let mut kept = 0usize;
    for (plugin_id, collections) in &file.plugins {
        // Only formats the event actually runs. A file naming data for a plugin the event
        // never enabled would put documents where nothing will ever read them.
        if !event.plugins.iter().any(|id| id == plugin_id) {
            continue;
        }
        for (collection, docs) in collections {
            let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
            for doc in docs {
                let doc_id = doc["id"].as_str().expect("checked");
                if merging {
                    let here: Option<serde_json::Value> =
                        services.events.core().get(&ns, doc_id).await?;
                    if let Some(here) = here {
                        // Already on this machine. Left alone unless the caller asked for
                        // the file to win, and counted either way — "nine documents in the
                        // file are already here and were kept" is the sentence somebody
                        // merging a backup needs to see.
                        if query.mode != ImportMode::MergeOverwriting || &here == doc {
                            kept += 1;
                            continue;
                        }
                    }
                }
                services
                    .events
                    .core()
                    .set(
                        &ns,
                        doc_id,
                        doc,
                        actor.context_with(
                            "import_document",
                            serde_json::json!({ "plugin": plugin_id, "collection": collection }),
                        ),
                    )
                    .await?;
                documents += 1;
            }
        }
    }

    // The cards. Through the store, so a file carrying the same card twice stores it once
    // — the same rule a double read at the download tent gets.
    let mut readouts = 0usize;
    for readout in file.readouts {
        let (_, is_new) = services.readouts.create_if_new(&event.slug, readout, &actor).await?;
        if is_new {
            readouts += 1;
        }
    }

    // The history the file carried, if it was saved with it: what was done to the race before
    // the file was taken, put back beside what this import itself just recorded.
    let history = restore_history(&services, &event, &file.history).await?;

    // Last: whether this machine can open what it has just read in. The code the event runs
    // is the one part that is not in the file, and never was — so a restore is the moment to
    // notice this build does not have the format. See [`crate::format_check`].
    let plugins = crate::format_check::check_event(&event);

    tracing::info!(
        event = %event.slug,
        documents,
        readouts,
        kept,
        merged = merging,
        by = %claims.sub,
        "read an event back in from a file"
    );

    Ok((
        // A merge changed an event that was already here; only a fresh import created one.
        match merging {
            true => StatusCode::OK,
            false => StatusCode::CREATED,
        },
        Json(Imported {
            id: event.id,
            slug: event.slug,
            name: event.name,
            documents,
            readouts,
            kept,
            merged: merging,
            history,
            plugins,
        }),
    ))
}

/// What to call a duplicate. The interface names it in the reader's language.
#[derive(Debug, Default, Deserialize)]
pub struct DuplicateRequest {
    #[serde(default)]
    pub name: Option<String>,
}

/// `POST {EVENTS_PATH}/{eid}/duplicate` — a copy of the whole race, as a new demo event.
///
/// Manager and above, like taking the file: a duplicate is the file, read back in at once.
/// **The race's people come with it** — its members and invitations, its organisation grants
/// that the caller could make themselves — so the staff practise on the copy with the roles
/// they will have on the day; the caller is an owner of it. Private, being a demo.
async fn duplicate_event(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    operation: crate::audit::Operation,
    body: axum::body::Bytes,
) -> ApiResult<(StatusCode, Json<Imported>)> {
    let (source, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let file = export_of(&services, &source, role).await?;

    // The body is optional: no name asked for is the default one.
    let asked: DuplicateRequest = if body.is_empty() {
        DuplicateRequest::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::BadRequest(e.to_string()))?
    };
    let name = asked
        .name
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("{} (demo)", source.name));
    let mut copy = crate::event::Event::new_owned_by(name, claims.sub.clone()).as_demo();
    copy.plugins = source.plugins.clone();
    copy.schema = source.schema.clone();
    copy.local_only = source.local_only;
    copy.active_stage = source.active_stage.clone();
    copy.accepting_readouts = source.accepting_readouts;
    // Access, on the import's terms: everybody's role, the caller an owner, and only the
    // organisation grants the caller could lend out themselves.
    for (uid, role) in &source.members {
        copy.members.entry(uid.clone()).or_insert(*role);
    }
    copy.members.insert(claims.sub.clone(), crate::rbac::Role::Owner);
    copy.invitations = source.invitations.clone();
    let memberships = crate::access::OrgMemberships::load(&services.orgs, &claims.sub).await?;
    copy.org_grants = source
        .org_grants
        .iter()
        .filter(|grant| memberships.role_in(&grant.org_id).is_some())
        .cloned()
        .collect();
    // What it was made from, and what it prints and rehearses with.
    copy.preset = source.preset.clone();
    copy.print_template = source.print_template.clone();
    copy.demo_cards = source.demo_cards.clone();
    copy.links = source.links.clone();
    copy.days = source.days.clone();

    let actor = Actor::from_claims(&claims)
        .during(operation.or_labelled("Duplicated an event as a demo"));
    let event = services.events.import(copy, &actor).await?;

    let mut documents = 0usize;
    for (plugin_id, collections) in &file.plugins {
        for (collection, docs) in collections {
            let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
            for doc in docs {
                let Some(doc_id) = doc["id"].as_str() else { continue };
                services
                    .events
                    .core()
                    .set(
                        &ns,
                        doc_id,
                        doc,
                        actor.context_with(
                            "import_document",
                            serde_json::json!({ "plugin": plugin_id, "collection": collection }),
                        ),
                    )
                    .await?;
                documents += 1;
            }
        }
    }
    let mut readouts = 0usize;
    for readout in file.readouts {
        if services.readouts.create_if_new(&event.slug, readout, &actor).await?.1 {
            readouts += 1;
        }
    }
    let plugins = crate::format_check::check_event(&event);
    tracing::info!(from = %source.slug, to = %event.slug, documents, readouts, by = %claims.sub, "duplicated an event as a demo");

    Ok((
        StatusCode::CREATED,
        Json(Imported {
            id: event.id,
            slug: event.slug,
            name: event.name,
            documents,
            readouts,
            kept: 0,
            merged: false,
            // A demo copy starts its own history: the original's is the original's.
            history: 0,
            plugins,
        }),
    ))
}

/// The event a file carries, once the file has been read for what it says it is: ours, of a
/// version this steel reads, with handles it could have written. Shared with the restore
/// (`crate::restore`), which reads the same files.
pub(crate) fn read_file(file: &mut EventImport) -> ApiResult<crate::event::Event> {
    if file.format != FORMAT {
        return Err(ApiError::BadRequest(format!(
            "not a steel event file: {:?}",
            file.format
        )));
    }
    // Newer files are refused rather than read partially. A version this build has never
    // heard of may mean fields whose absence changes what the data means, and half a race
    // restored is worse than a clear "this file is newer than this steel".
    if file.version > FORMAT_VERSION {
        return Err(ApiError::BadRequest(format!(
            "this file was written by a newer steel (format version {}, this one reads {FORMAT_VERSION})",
            file.version
        )));
    }
    let Some(event) = file.event.take() else {
        return Err(ApiError::BadRequest("the file carries no event".into()));
    };

    // The slug is half of every namespace this event's data is stored under, and the id
    // is a database key. A file is the one place either arrives from outside, so both are
    // checked against the shape this steel generates rather than trusted.
    if !is_safe_handle(&event.id) || !is_safe_handle(&event.slug) {
        return Err(ApiError::BadRequest(
            "the file's event id or handle is not one this steel could have written".into(),
        ));
    }

    Ok(event)
}

/// Reads the whole file for sense, before a byte of it is stored.
///
/// Every name in it ends up inside a storage key, and the file is the one place such a
/// name arrives from outside this machine. Checking them all up front is what makes a
/// refusal leave nothing behind.
pub(crate) fn check_handles(file: &EventImport, event: &crate::event::Event) -> ApiResult<()> {
    for (plugin_id, collections) in &file.plugins {
        if !is_safe_handle(plugin_id) {
            return Err(ApiError::BadRequest(format!(
                "the file names a format this steel could not have written: {plugin_id:?}"
            )));
        }
        if !event.plugins.iter().any(|id| id == plugin_id) {
            continue;
        }
        for (collection, docs) in collections {
            if !is_safe_handle(collection) {
                return Err(ApiError::BadRequest(format!(
                    "the file names a collection this steel could not have written: {collection:?}"
                )));
            }
            for doc in docs {
                let Some(doc_id) = doc.get("id").and_then(|v| v.as_str()) else {
                    return Err(ApiError::BadRequest(format!(
                        "a document in {collection:?} has no id"
                    )));
                };
                if !is_safe_handle(doc_id) {
                    return Err(ApiError::BadRequest(format!(
                        "a document in {collection:?} has an id this steel could not have written"
                    )));
                }
            }
        }
    }
    for readout in &file.readouts {
        if !is_safe_handle(&readout.id) {
            return Err(ApiError::BadRequest(
                "a readout in the file has an id this steel could not have written".into(),
            ));
        }
    }
    Ok(())
}

/// Whether a handle out of a file is one this steel could have written.
///
/// Slugs, plugin ids, collection names and document ids are all built here from
/// alphanumerics with `-` and `_`, and all of them end up inside storage keys of the form
/// `{namespace}:{key}` — where `:` separates a namespace from a key and `_change:` marks
/// the audit trail. A handle carrying either could reach documents belonging to something
/// else, so the charset is checked rather than the individual escapes.
fn is_safe_handle(handle: &str) -> bool {
    !handle.is_empty()
        && handle.len() <= 128
        && handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}


#[cfg(test)]
mod tests {
    use super::IMPORT_SUFFIX;
    use crate::api::EVENTS_PATH;
    use crate::master_http::tests::{req, ready_event, services_named};
    use axum::http::StatusCode;
    use serde_json::{json, Value};

    #[tokio::test]
    async fn an_event_comes_out_as_one_file_that_says_what_it_is() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let (status, category) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let cat = category["id"].as_str().unwrap().to_owned();
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": cat })),
        )
        .await;
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            Some("alice"),
            Some(json!({ "readouts": [
                { "id": "r-1", "card_number": "123456",
                  "punches": [{ "timestamp": 100, "control": "31" }] }
            ] })),
        )
        .await;

        let (status, file) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/export"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {file}");

        // A file found on a memory stick in a year has to be identifiable.
        assert_eq!(file["format"], "steel.event");
        assert_eq!(file["version"], 1);
        assert!(file["steel_version"].is_string());
        assert!(file["exported_at"].is_string());

        // What the event was...
        assert_eq!(file["event"]["name"], "Cup");
        assert!(file["event"]["slug"].is_string());
        // ...how it was set up...
        assert_eq!(file["plugins"]["multiday"]["categories"][0]["name"], "M21");
        assert_eq!(file["plugins"]["multiday"]["competitors"][0]["name"], "Anna");
        // ...and what happened at it.
        assert_eq!(file["readouts"][0]["card_number"], "123456");

        // An empty collection of an enabled plugin is kept, so a reader never has to
        // guess whether a missing key means "none" or means the data was withheld.
        assert!(file["plugins"]["multiday"]["stage_results"].is_array());
        // A format this event does not run is absent altogether, rather than present as a
        // page of empty lists.
        assert!(file["plugins"]["relay"].is_null(), "got {file}");
    }

    #[tokio::test]
    async fn taking_a_copy_of_the_race_is_a_managers_job() {
        let (services, _dir) = services_named("cloud");
        let eid = ready_event(&services).await;
        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/uid-tk"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // The file carries every document verbatim, so it cannot be a way round what a
        // plugin declared private. Refusals answer "not found" throughout this API.
        let (status, _) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/export"),
            Some("uid-tk"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    // ---- reading one back ---------------------------------------------------

    /// An event with a class, a competitor, a card and a second member, exported.
    async fn a_race_in_a_file(services: &std::sync::Arc<crate::services::Services>) -> Value {
        let eid = ready_event(services).await;
        let (_, category) = req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        let cat = category["id"].as_str().unwrap().to_owned();
        req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": cat })),
        )
        .await;
        req(
            services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            Some("alice"),
            Some(json!({ "readouts": [
                { "id": "r-1", "card_number": "123456",
                  "punches": [{ "timestamp": 100, "control": "31" }] }
            ] })),
        )
        .await;
        req(
            services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/uid-tk"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;

        let (status, file) =
            req(services, "GET", &format!("{EVENTS_PATH}/{eid}/export"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK, "got {file}");
        file
    }

    /// **A duplicate is the whole race again, as a demo, and the race is untouched.** New
    /// handles, the caller its only member, nothing published, and the copy's documents are
    /// its own: changing one leaves the race as it was.
    #[tokio::test]
    async fn a_race_duplicated_into_a_demo_is_a_copy_of_its_own() {
        let (services, _dir) = services_named("cloud");
        let file = a_race_in_a_file(&services).await;
        let eid = file["event"]["id"].as_str().unwrap().to_owned();

        // A timekeeper may not: a duplicate is the file, and the file is a manager's.
        let path = format!("{EVENTS_PATH}/{eid}/{}", super::DUPLICATE_SUFFIX);
        let (status, _) = req(&services, "POST", &path, Some("uid-tk"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, copy) =
            req(&services, "POST", &path, Some("alice"), Some(json!({ "name": "Cup (demó)" }))).await;
        assert_eq!(status, StatusCode::CREATED, "got {copy}");
        assert_eq!(copy["name"], "Cup (demó)");
        assert_eq!(copy["documents"], 3);
        assert_eq!(copy["readouts"], 1);
        let cid = copy["id"].as_str().unwrap().to_owned();
        assert_ne!(cid, eid);
        assert_ne!(copy["slug"], file["event"]["slug"]);

        let (_, event) = req(&services, "GET", &format!("{EVENTS_PATH}/{cid}"), Some("alice"), None).await;
        assert_eq!(event["demo"], true, "got {event}");
        assert_eq!(event["visibility"], "private");
        assert_eq!(event["schema"], file["event"]["schema"]);
        // The race's people come with it, in the roles they have on it.
        let (status, as_tk) = req(&services, "GET", &format!("{EVENTS_PATH}/{cid}"), Some("uid-tk"), None).await;
        assert_eq!(status, StatusCode::OK, "the timekeeper practises on the copy: {as_tk}");
        assert_eq!(as_tk["role"], "timekeeper");
        assert_eq!(event["role"], "owner", "and the asker owns it");
        assert_eq!(event["preset"], file["event"]["preset"], "made from the same preset");

        // The copy's entry is its own.
        let data = |id: &str| format!("{EVENTS_PATH}/{id}/plugins/multiday/data/competitors");
        let (_, listed) = req(&services, "GET", &data(&cid), Some("alice"), None).await;
        let entry = listed.as_array().map(|a| a[0].clone()).unwrap_or_else(|| listed["items"][0].clone());
        let doc = entry["id"].as_str().unwrap().to_owned();
        let mut renamed = entry.clone();
        renamed["name"] = json!("Bea");
        let (status, _) =
            req(&services, "PUT", &format!("{}/{doc}", data(&cid)), Some("alice"), Some(renamed)).await;
        assert!(status.is_success(), "{status}");
        let (_, copied) = req(&services, "GET", &data(&cid), Some("alice"), None).await;
        assert!(copied.to_string().contains("Bea"), "got {copied}");
        let (_, original) = req(&services, "GET", &data(&eid), Some("alice"), None).await;
        assert!(original.to_string().contains("Anna") && !original.to_string().contains("Bea"), "got {original}");
    }

    /// **A file saved with its history brings the history with it**: on another machine the
    /// race's change log is there, beside the import's own line; reading the file in again adds
    /// nothing; and an entry naming another event's document is refused, not written.
    #[tokio::test]
    async fn a_file_saved_with_its_history_brings_the_history_back() {
        let (source, _a) = services_named("history-source");
        let plain = a_race_in_a_file(&source).await;
        let eid = plain["event"]["id"].as_str().unwrap().to_owned();
        assert!(plain.get("history").is_none(), "an ordinary file carries no history");
        let (status, file) =
            req(&source, "GET", &format!("{EVENTS_PATH}/{eid}/export?history=true"), Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK, "got {file}");
        let entries = file["history"].as_array().unwrap().len();
        assert!(entries >= 4, "the event, a class, an entry and a card: got {entries}");
        let stores: std::collections::BTreeSet<&str> =
            file["history"].as_array().unwrap().iter().map(|e| e["store"].as_str().unwrap()).collect();
        assert_eq!(stores, ["event", "plugin", "readouts"].into_iter().collect());

        let count = |services: std::sync::Arc<crate::services::Services>| {
            let eid = eid.clone();
            async move {
                let (_, page) =
                    req(&services, "GET", &format!("{EVENTS_PATH}/{eid}/changes?limit=1"), Some("bob"), None).await;
                page["total"].as_u64().unwrap()
            }
        };
        let (target, _b) = services_named("history-target");
        let (status, imported) =
            req(&target, "POST", &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}"), Some("bob"), Some(file.clone())).await;
        assert_eq!(status, StatusCode::CREATED, "got {imported}");
        assert_eq!(imported["history"], entries);
        let after_import = count(target.clone()).await;
        assert!(after_import as usize > entries, "the file's history and the import's own changes");

        let (_, merged) =
            req(&target, "POST", &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}?mode=merge"), Some("bob"), Some(file.clone())).await;
        assert_eq!(merged["history"], 0, "already here: got {merged}");

        let mut forged = file.clone();
        forged["history"] = json!([{ "store": "event", "key": "_change:someone-else:2026:1", "entry": {} }]);
        let (status, _) =
            req(&target, "POST", &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}?mode=merge"), Some("bob"), Some(forged)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_file_read_back_on_another_machine_is_the_race_again() {
        let (source, _a) = services_named("the-laptop-that-was-dropped");
        let file = a_race_in_a_file(&source).await;

        // A different machine, with the format installed and a race of its own already on
        // it: importing must add an event, not replace what is here.
        let (target, _b) = services_named("the-replacement");
        let existing = ready_event(&target).await;

        let (status, imported) = req(
            &target,
            "POST",
            &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}"),
            Some("bob"),
            Some(file.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "got {imported}");
        // The class, the entry, and the first stage the event was created with.
        assert_eq!(imported["documents"], 3);
        assert_eq!(imported["readouts"], 1);
        // The same handles as before: a restore is only a restore if everything that
        // addressed the event still addresses it.
        assert_eq!(imported["id"], file["event"]["id"]);
        assert_eq!(imported["slug"], file["event"]["slug"]);
        assert_ne!(imported["id"], Value::String(existing.clone()));

        // Exported again from the machine that read it in, it is the same race: the
        // strongest statement of "read back" there is.
        let eid = imported["id"].as_str().unwrap();
        let (status, again) =
            req(&target, "GET", &format!("{EVENTS_PATH}/{eid}/export"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::OK, "got {again}");
        assert_eq!(again["plugins"], file["plugins"]);
        assert_eq!(again["readouts"], file["readouts"]);
        assert_eq!(again["event"]["name"], file["event"]["name"]);
        assert_eq!(again["event"]["schema"], file["event"]["schema"]);

        // And the race is operable, not just present: the format's own routes read it.
        let (status, competitors) = req(
            &target,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("bob"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(competitors[0]["name"], "Anna");
    }

    #[tokio::test]
    async fn the_importer_owns_it_and_the_staff_it_had_keep_their_roles() {
        let (source, _a) = services_named("source");
        let file = a_race_in_a_file(&source).await;

        let (target, _b) = services_named("target");
        ready_event(&target).await;
        let (status, imported) = req(
            &target,
            "POST",
            &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}"),
            Some("bob"),
            Some(file),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let eid = imported["id"].as_str().unwrap();
        let (status, event) =
            req(&target, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("bob"), None).await;
        assert_eq!(status, StatusCode::OK, "got {event}");
        assert_eq!(event["role"], "owner", "whoever brought it in can administer it");
        let members = event["members"].as_array().unwrap();
        // The people who ran the race can still open it...
        assert!(members
            .iter()
            .any(|m| m["uid"] == "uid-tk" && m["role"] == "timekeeper"));
        assert!(members.iter().any(|m| m["uid"] == "alice" && m["role"] == "owner"));
        // ...and it is not published to the whole server by a line in a file.
        assert_eq!(event["visibility"], "private");
    }

    #[tokio::test]
    async fn an_import_never_lands_on_top_of_an_event_that_is_already_here() {
        let (source, _a) = services_named("source");
        let file = a_race_in_a_file(&source).await;

        let (target, _b) = services_named("target");
        ready_event(&target).await;
        let path = format!("{EVENTS_PATH}/{IMPORT_SUFFIX}");
        let (status, _) = req(&target, "POST", &path, Some("bob"), Some(file.clone())).await;
        assert_eq!(status, StatusCode::CREATED);

        // The second attempt is the dangerous one: a morning-old copy landing on a race
        // being timed right now. It writes nothing and says why.
        let (status, refusal) = req(&target, "POST", &path, Some("bob"), Some(file.clone())).await;
        assert_eq!(status, StatusCode::CONFLICT, "got {refusal}");
        assert!(refusal["error"].as_str().unwrap().contains("already on this machine"));

        // Data written by the import that stayed is untouched, rather than half-replaced.
        let eid = file["event"]["id"].as_str().unwrap();
        let (status, competitors) = req(
            &target,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("bob"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(competitors.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_file_this_steel_could_not_have_written_is_refused() {
        let (source, _a) = services_named("source");
        let file = a_race_in_a_file(&source).await;
        let (target, _b) = services_named("target");
        ready_event(&target).await;
        let path = format!("{EVENTS_PATH}/{IMPORT_SUFFIX}");

        // Not one of ours at all.
        let (status, _) = req(
            &target,
            "POST",
            &path,
            Some("bob"),
            Some(json!({ "format": "some.other.thing", "version": 1 })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Written by a steel that knows things this one does not.
        let mut newer = file.clone();
        newer["version"] = json!(99);
        let (status, _) = req(&target, "POST", &path, Some("bob"), Some(newer)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // A handle carrying the separator that divides a namespace from a key: it would
        // reach another event's documents, or the audit trail, so it is refused rather
        // than escaped.
        let mut forged = file.clone();
        forged["event"]["slug"] = json!("cup:plugin:multiday");
        let (status, _) = req(&target, "POST", &path, Some("bob"), Some(forged)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let mut forged = file.clone();
        forged["plugins"]["multiday"]["competitors"][0]["id"] = json!("../_change");
        let (status, _) = req(&target, "POST", &path, Some("bob"), Some(forged)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Nothing was created by any of them.
        let (status, events) = req(&target, "GET", EVENTS_PATH, Some("bob"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(events.as_array().unwrap().is_empty(), "got {events}");
    }

    #[tokio::test]
    async fn a_grant_the_importer_could_not_make_by_hand_does_not_come_out_of_a_file() {
        let (source, _a) = services_named("source");
        let mut file = a_race_in_a_file(&source).await;
        // A club the importer is not in. Lending out access through one is refused on the
        // ordinary route, and a file is not a way round that check.
        file["event"]["org_grants"] = json!([
            { "org_id": "some-club", "min_org_role": "staff", "event_role": "manager" }
        ]);

        let (target, _b) = services_named("target");
        ready_event(&target).await;
        let (status, imported) = req(
            &target,
            "POST",
            &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}"),
            Some("bob"),
            Some(file),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let eid = imported["id"].as_str().unwrap();
        let (_, event) = req(&target, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("bob"), None).await;
        assert!(event["org_grants"].as_array().unwrap().is_empty(), "got {event}");
    }

    // ---- merging a file into a race that is already here ---------------------

    /// Puts `file` back into `target`, in the given mode.
    async fn import_into(
        target: &std::sync::Arc<crate::services::Services>,
        file: &Value,
        mode: &str,
    ) -> (StatusCode, Value) {
        req(
            target,
            "POST",
            &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}?mode={mode}"),
            Some("alice"),
            Some(file.clone()),
        )
        .await
    }

    async fn competitor_names(
        services: &std::sync::Arc<crate::services::Services>,
        eid: &str,
    ) -> Vec<String> {
        let (status, docs) = req(
            services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {docs}");
        let mut names: Vec<String> = docs
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn a_merge_puts_back_what_was_lost_without_touching_what_was_not() {
        let (services, _dir) = services_named("cloud");
        let file = a_race_in_a_file(&services).await;
        let eid = file["event"]["id"].as_str().unwrap().to_owned();
        let anna_id = file["plugins"]["multiday"]["competitors"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();

        // The morning after the backup: Anna is deleted by mistake, and Bea is entered.
        req(
            &services,
            "DELETE",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{anna_id}"),
            Some("alice"),
            None,
        )
        .await;
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            Some(json!({ "name": "Bea", "category_id": "cat-1" })),
        )
        .await;
        assert_eq!(competitor_names(&services, &eid).await, vec!["Bea"]);

        // Without a mode the file is refused, and the refusal offers the way out.
        let (status, refusal) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{IMPORT_SUFFIX}"),
            Some("alice"),
            Some(file.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "got {refusal}");
        assert_eq!(refusal["can_merge"], true);

        let (status, merged) = import_into(&services, &file, "merge").await;
        assert_eq!(status, StatusCode::OK, "got {merged}");
        assert_eq!(merged["merged"], true);
        // Anna is back, and this morning's work is untouched.
        assert_eq!(competitor_names(&services, &eid).await, vec!["Anna", "Bea"]);
        // The class was already here and identical, so nothing was written for it.
        assert!(merged["kept"].as_u64().unwrap() >= 1, "got {merged}");
    }

    #[tokio::test]
    async fn a_merge_leaves_a_document_that_has_moved_on_unless_told_otherwise() {
        let (services, _dir) = services_named("cloud");
        let file = a_race_in_a_file(&services).await;
        let eid = file["event"]["id"].as_str().unwrap().to_owned();
        let anna_id = file["plugins"]["multiday"]["competitors"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();

        // Anna has been given a start time since the backup was taken.
        let (status, _) = req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{anna_id}"),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": "cat-1", "start_minute": 21 })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // A merge is older than what it is merged into, so it restores and never
        // overrules: the start time stays.
        let (status, merged) = import_into(&services, &file, "merge").await;
        assert_eq!(status, StatusCode::OK, "got {merged}");
        let (_, anna) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(anna[0]["start_minute"], 21, "this morning's work survived");

        // Unless that is exactly what was wanted, which is its own mode.
        let (status, overwritten) = import_into(&services, &file, "merge_overwriting").await;
        assert_eq!(status, StatusCode::OK, "got {overwritten}");
        let (_, anna) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert!(anna[0]["start_minute"].is_null(), "the file won this time");
    }

    #[tokio::test]
    async fn a_merge_is_one_act_in_the_history_and_can_be_undone_as_one() {
        let (services, _dir) = services_named("cloud");
        let file = a_race_in_a_file(&services).await;
        let eid = file["event"]["id"].as_str().unwrap().to_owned();
        let anna_id = file["plugins"]["multiday"]["competitors"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        req(
            &services,
            "DELETE",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{anna_id}"),
            Some("alice"),
            None,
        )
        .await;

        let (status, _) = import_into(&services, &file, "merge").await;
        assert_eq!(status, StatusCode::OK);

        // Merging the wrong file is a thing people do, so it is one line in the history
        // with the way back attached.
        let (_, page) = req(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/operations?limit=5"),
            Some("alice"),
            None,
        )
        .await;
        let newest = &page["operations"][0];
        assert_eq!(newest["label"], "Merged a backup file", "got {page}");

        let op_id = newest["id"].as_str().unwrap();
        let (status, report) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/operations/{op_id}/revert"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {report}");
        assert_eq!(competitor_names(&services, &eid).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_merge_does_not_reopen_who_may_see_the_race() {
        let (services, _dir) = services_named("cloud");
        let mut file = a_race_in_a_file(&services).await;
        let eid = file["event"]["id"].as_str().unwrap().to_owned();

        // A file claiming the event is public, and that a stranger owns it.
        file["event"]["visibility"] = json!("public");
        file["event"]["members"] = json!({ "mallory": "owner" });

        let (status, merged) = import_into(&services, &file, "merge").await;
        assert_eq!(status, StatusCode::OK, "got {merged}");

        let (_, event) =
            req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(event["visibility"], "private", "a file cannot publish a race");
        let members = event["members"].as_array().unwrap();
        assert!(!members.iter().any(|m| m["uid"] == "mallory"), "got {event}");
    }

    async fn restore(
        services: &std::sync::Arc<crate::services::Services>,
        eid: &str,
        who: &str,
        file: &Value,
    ) -> (StatusCode, Value) {
        req(services, "POST", &format!("{EVENTS_PATH}/{eid}/restore"), Some(who), Some(file.clone()))
            .await
    }

    async fn card_numbers(services: &std::sync::Arc<crate::services::Services>, eid: &str) -> Vec<String> {
        let (_, reads) =
            req(services, "GET", &format!("{EVENTS_PATH}/{eid}/readouts"), Some("alice"), None).await;
        let mut cards: Vec<String> = reads
            .as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .map(|r| r["card_number"].as_str().unwrap_or_default().to_owned())
            .collect();
        cards.sort();
        cards
    }

    #[tokio::test]
    async fn a_restore_puts_the_whole_event_back_and_one_undo_takes_it_away() {
        let (services, _dir) = services_named("cloud");
        let file = a_race_in_a_file(&services).await;
        let eid = file["event"]["id"].as_str().unwrap().to_owned();
        let anna_id = file["plugins"]["multiday"]["competitors"][0]["id"].as_str().unwrap().to_owned();
        let cat = file["plugins"]["multiday"]["categories"][0]["id"].as_str().unwrap().to_owned();

        // After the backup: Anna renamed, Bea entered, a second card read, the race renamed.
        req(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{anna_id}"),
            Some("alice"),
            Some(json!({ "id": anna_id, "name": "Anna Changed", "category_id": cat })),
        )
        .await;
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            Some(json!({ "name": "Bea", "category_id": cat })),
        )
        .await;
        req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            Some("alice"),
            Some(json!({ "readouts": [
                { "id": "r-2", "card_number": "777777",
                  "punches": [{ "timestamp": 200, "control": "31" }] }
            ] })),
        )
        .await;
        req(&services, "PATCH", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), Some(json!({ "name": "Renamed" })))
            .await;

        // Only a manager may, and only with this event's own file.
        let (status, _) = restore(&services, &eid, "uid-tk", &file).await;
        // Refusals answer "not found" throughout this API.
        assert_eq!(status, StatusCode::NOT_FOUND);
        let mut other = file.clone();
        other["event"]["id"] = json!("someotherevent");
        let (status, refused) = restore(&services, &eid, "alice", &other).await;
        assert_eq!(status, StatusCode::CONFLICT, "got {refused}");
        assert_eq!(refused["other_event"], true);
        assert_eq!(competitor_names(&services, &eid).await, vec!["Anna Changed", "Bea"]);

        let (status, restored) = restore(&services, &eid, "alice", &file).await;
        assert_eq!(status, StatusCode::OK, "got {restored}");
        assert_eq!(competitor_names(&services, &eid).await, vec!["Anna"]);
        assert_eq!(card_numbers(&services, &eid).await, vec!["123456"]);
        assert_eq!(restored["written"], 1, "Anna back as she was; got {restored}");
        assert_eq!(restored["deleted"], 1, "Bea gone; got {restored}");
        assert_eq!(restored["readouts_deleted"], 1);
        assert_eq!(restored["settings_changed"], true);
        let (_, event) = req(&services, "GET", &format!("{EVENTS_PATH}/{eid}"), Some("alice"), None).await;
        assert_eq!(event["name"], "Cup", "got {event}");
        // Who runs the race was decided here, not by the file.
        let members = event["members"].as_array().unwrap();
        assert!(members.iter().any(|m| m["uid"] == "uid-tk" && m["role"] == "timekeeper"), "got {event}");

        // Restoring the same file again changes nothing.
        let (_, again) = restore(&services, &eid, "alice", &file).await;
        assert_eq!(again["written"], 0, "got {again}");
        assert_eq!(again["deleted"], 0);
        assert_eq!(again["settings_changed"], false);

        // The first restore is one act in the history, and undoing it brings the day back.
        let op_id = restored["operation"].as_str().unwrap();
        let (status, report) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/operations/{op_id}/revert"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {report}");
        assert_eq!(competitor_names(&services, &eid).await, vec!["Anna Changed", "Bea"]);
        assert_eq!(card_numbers(&services, &eid).await, vec!["123456", "777777"]);
    }
}
