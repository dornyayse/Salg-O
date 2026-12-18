//! Who changed what, and when — the audit trail for one event.
//!
//! [`steel_core`] already commits every write as a `ChangeEntry` in the same transaction as the
//! data, with the overwritten value as `prev_value`. Two things sit on top of that.
//!
//! **Who.** [`Actor`] is a required argument on every event-scoped tracked write — the event
//! document, its readouts, its format data — so an anonymous entry has to be *asked* for, by
//! passing [`Actor::system()`]. Writes that are not part of an event (organisations, cached user
//! profiles) are outside this trail and keep their own contexts.
//!
//! **Reading it back.** One event spans several namespaces — `events`, `{slug}:si_readout`, and
//! one per format collection — so the log for "this event" is their *merge*, re-sorted by commit
//! time. See [`event_changes`].
//!
//! It records writes that went through [`Core`](steel_core::Core); reads are not recorded. A
//! change with no actor was made by the server itself (seeding, a desktop app signed in to
//! nothing), not by an unknown user.

use serde::{Deserialize, Serialize};

/// Context field the actor's uid is recorded under, in every change entry.
///
/// Fixed here rather than spelled out at each write site: the reader
/// ([`ChangeRecord::from_entry`]) looks for exactly this key, and a typo at one write
/// site would silently produce an unattributed entry.
const ACTOR_FIELD: &str = "actor";

/// Context field carrying the semantic name of the operation (`rename_event`, …).
const OP_FIELD: &str = "op";

/// Context fields naming the operation a change belongs to: its id, and its label.
const OP_ID_FIELD: &str = "op_id";
const OP_LABEL_FIELD: &str = "op_label";
/// The device a change was made from, as the client named it — see [`DEVICE_HEADER`].
const DEVICE_FIELD: &str = "device";
/// The organisation the actor acted as, and their role in it (`docs/ACTING_AS.md`).
const ACTING_ORG_FIELD: &str = "acting_org";
const ACTING_ORG_ROLE_FIELD: &str = "acting_org_role";

/// One thing a person did, which may have taken any number of writes.
///
/// The unit git calls a commit: "regenerate the start list" is two hundred deletes and two
/// hundred creates, and a trail listing four hundred entries has buried the two hand edits
/// either side of it. What the trail groups by, and what a revert undoes as a whole.
///
/// The id comes from whoever *started* it. A single request makes its own, so nothing is
/// ungrouped; a client spanning several sends the same id with each. That is the only way to
/// group them — the server sees four hundred unrelated requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    /// Unique per operation. Client-supplied where an operation spans several requests.
    pub id: String,
    /// What to call it in the history — "Regenerated the start list". Absent for the
    /// ordinary single-request case, where the write's own `op` already says enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What it was done from — `app/windows`, `web/chrome/android` — as the client said
    /// ([`DEVICE_HEADER`]). Shown beside who did it; decides nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

impl Operation {
    /// A fresh operation, for one act nobody has named.
    pub fn new() -> Self {
        Self { id: uuid::Uuid::new_v4().simple().to_string(), label: None, device: None }
    }

    /// An operation with an id somebody else chose — a client grouping several requests.
    ///
    /// The id is *not* trusted beyond grouping: it names a set of changes in one event's
    /// history and confers nothing. Two clients colliding on one would merge two acts in
    /// the display, which is why it is generated rather than counted.
    pub fn identified(id: impl Into<String>, label: Option<String>) -> Self {
        Self {
            id: id.into(),
            label: label.filter(|l| !l.trim().is_empty()),
            device: None,
        }
    }

    /// Says what it was done from.
    pub fn from_device(mut self, device: Option<String>) -> Self {
        self.device = device;
        self
    }

    /// Names it, for the history.
    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Names it only if nobody has. What a route that knows what it is doing — an import,
    /// a recompute — offers when the client did not say; a client's own words are better,
    /// because they are the ones on the button the person pressed.
    pub fn or_labelled(mut self, label: impl Into<String>) -> Self {
        self.label = self.label.or_else(|| Some(label.into()));
        self
    }
}

impl Default for Operation {
    fn default() -> Self {
        Self::new()
    }
}

/// Who caused a change, and as part of what.
///
/// Passed to every tracked write in this crate. It is deliberately an argument rather
/// than something read from ambient state: the stores are also driven by tests, by
/// seeding and by the desktop app, and each of those has a genuinely different answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    who: Who,
    /// The organisation the person acted as, and their role in it, when they acted as one.
    acting: Option<(String, String)>,
    /// The operation these writes belong to, when one was established. `None` is a write
    /// that stands alone — seeding, a migration, a store driven by a test.
    operation: Option<Operation>,
}

/// The two kinds of party that write.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Who {
    /// A signed-in person, identified by their Firebase uid.
    User(String),
    /// The server itself — seeding built-in plugins, migrations, or the local
    /// single-event app running with nobody signed in.
    System,
}

impl Actor {
    /// A person, by uid.
    pub fn user(uid: impl Into<String>) -> Self {
        Self { who: Who::User(uid.into()), operation: None, acting: None }
    }

    /// The server, on nobody's behalf.
    pub fn system() -> Self {
        Self { who: Who::System, operation: None, acting: None }
    }

    /// The caller of an authenticated request.
    #[cfg(feature = "auth")]
    pub fn from_claims(claims: &crate::auth::FirebaseClaims) -> Self {
        let mut actor = Self::user(claims.sub.clone());
        actor.acting = claims.acting.as_ref().map(|a| {
            let role = if a.is_administrator() {
                crate::acting::ADMINISTRATOR.to_owned()
            } else {
                serde_json::to_value(a.role).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
            };
            (a.org_id.clone(), role)
        });
        actor
    }

    /// The organisation and role this actor acted as, if any.
    pub fn acting(&self) -> Option<(&str, &str)> {
        self.acting.as_ref().map(|(org, role)| (org.as_str(), role.as_str()))
    }

    /// The same actor, with every write from here on recorded as part of `operation`.
    pub fn during(mut self, operation: Operation) -> Self {
        self.operation = Some(operation);
        self
    }

    /// The operation these writes belong to, if any.
    pub fn operation(&self) -> Option<&Operation> {
        self.operation.as_ref()
    }

    /// The uid, or `None` for the server acting on nobody's behalf.
    pub fn uid(&self) -> Option<&str> {
        match &self.who {
            Who::User(uid) => Some(uid),
            Who::System => None,
        }
    }

    /// The change-log context for one operation: `{"op": …, "actor": …}`.
    pub fn context(&self, op: &str) -> serde_json::Value {
        self.context_with(op, serde_json::Value::Null)
    }

    /// Same, with operation-specific fields merged in (`{"uid": …}` on a membership
    /// change, and so on).
    ///
    /// `op`, the actor and the operation are written **last**, so a caller's extra fields
    /// cannot overwrite who did it, what it was, or what it belonged to.
    pub fn context_with(&self, op: &str, extra: serde_json::Value) -> serde_json::Value {
        let mut ctx = match extra {
            serde_json::Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        ctx.insert(OP_FIELD.to_owned(), serde_json::Value::String(op.to_owned()));
        if let Some(uid) = self.uid() {
            ctx.insert(ACTOR_FIELD.to_owned(), serde_json::Value::String(uid.to_owned()));
        }
        if let Some((org, role)) = &self.acting {
            ctx.insert(ACTING_ORG_FIELD.to_owned(), serde_json::Value::String(org.clone()));
            ctx.insert(ACTING_ORG_ROLE_FIELD.to_owned(), serde_json::Value::String(role.clone()));
        }
        if let Some(operation) = &self.operation {
            ctx.insert(OP_ID_FIELD.to_owned(), serde_json::Value::String(operation.id.clone()));
            if let Some(label) = &operation.label {
                ctx.insert(
                    OP_LABEL_FIELD.to_owned(),
                    serde_json::Value::String(label.clone()),
                );
            }
            if let Some(device) = &operation.device {
                ctx.insert(DEVICE_FIELD.to_owned(), serde_json::Value::String(device.clone()));
            }
        }
        serde_json::Value::Object(ctx)
    }
}

/// Header a client sends to say that several requests are one act.
///
/// The label is a second header rather than part of the id, so the id stays an opaque
/// token: a client that sends the same id with a different label has still made one
/// operation, and the first label it gave is the one the history keeps.
#[cfg(feature = "auth")]
pub const OPERATION_HEADER: &str = "x-steel-operation";

/// Header a client sends to say what it is: `app/windows`, `app/android`, `web/{browser}/{os}`,
/// `venue/{browser}/{os}` for a browser reaching a machine at the venue. Recorded with every
/// change of the request's operation so the history can say what a change was made from.
///
/// A client's own word and nothing more — it is shown, never checked — so it is cut to a
/// short run of plain characters: it lands in every entry of the operation.
#[cfg(feature = "auth")]
pub const DEVICE_HEADER: &str = "x-steel-device";

/// The device header as stored: lower case, `[a-z0-9/._-]`, at most 48 characters, or nothing.
#[cfg(feature = "auth")]
fn device_code(raw: &str) -> Option<String> {
    let code: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'))
        .take(48)
        .collect();
    (!code.is_empty()).then_some(code)
}
#[cfg(feature = "auth")]
pub const OPERATION_LABEL_HEADER: &str = "x-steel-operation-label";

/// Reads the operation off a request, or starts one for it.
///
/// Infallible on purpose: a request that says nothing is one operation of its own, so
/// every write is grouped and nothing has to opt in. What the headers buy is *joining*
/// requests together — which only a client can know about.
#[cfg(feature = "auth")]
/// A label as the browser sends it — percent-encoded, because a header carries Latin-1 at
/// most and a Hungarian label does not fit — back into text. Anything that does not decode to
/// UTF-8 is kept as it came, so a label from an older client still reads.
pub(crate) fn percent_decoded(label: &str) -> String {
    let bytes = label.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push(hi << 4 | lo);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| label.to_owned())
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Operation {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                // Room for a label percent-encoded, which is up to six characters for
                // each accented one; cut to its length once decoded, below.
                .map(|v| v.chars().take(720).collect::<String>())
        };
        // Long enough for a uuid and a readable label; anything beyond it is somebody using
        // a header as storage, and it would be copied into every entry of the operation.
        let short = |v: String| v.chars().take(120).collect::<String>();
        let device = header(DEVICE_HEADER).as_deref().and_then(device_code);
        Ok(match header(OPERATION_HEADER) {
            Some(id) => Operation::identified(
                short(id),
                header(OPERATION_LABEL_HEADER).map(|l| short(percent_decoded(&l))),
            ),
            None => Operation::new(),
        }
        .from_device(device))
    }
}

/// Which part of an event a change touched.
///
/// Tagged rather than a flat string because the plugin case carries two more ids, and a
/// client rendering "Competitors · multiday" needs them apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChangeSource {
    /// The event document itself: its name, membership, org grants, visibility.
    Event,
    /// SI card readouts synced up from a desktop at the finish.
    Readouts,
    /// A document in a plugin-owned collection.
    Plugin { plugin_id: String, collection: String },
}

/// How many changes one part of an event took on one UTC day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyChanges {
    /// `2026-10-14`.
    pub day: String,
    /// `event`, `readouts`, or the collection's name.
    pub source: String,
    pub changes: usize,
}

/// The person a change is attributed to, resolved to a display name where steel has
/// seen them sign in.
///
/// Carries no email: this list is visible to every manager of an event, which is a
/// wider audience than the organisation admins who can see invitation addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeActor {
    pub uid: String,
    pub name: Option<String>,
    pub picture: Option<String>,
}

/// One entry of the audit trail, as the API serves it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeRecord {
    /// Storage namespace the change was recorded in.
    pub namespace: String,
    /// Change-entry key *relative to the namespace*, i.e. `_change:{key}:{ts}:{seq}`.
    ///
    /// Together with `namespace` this is what [`Core::revert`](steel_core::Core::revert)
    /// takes, so a client can name an exact entry without the server inventing a second
    /// identifier scheme for it.
    pub change_key: String,
    /// When the change was committed. RFC3339 with nanoseconds, strictly monotonic.
    pub timestamp: String,
    /// When it was *applied*, which differs from `timestamp` only for changes staged
    /// out of order and replayed later. `None` means still pending.
    pub applied_at: Option<String>,
    /// Which part of the event this touched.
    pub source: ChangeSource,
    /// Key of the document that changed: the event id, a readout id, a plugin doc id.
    pub target: String,
    /// Storage-level operation — `set`, `set_path`, `delete`, `arr_append`, …
    pub method: String,
    /// JSONPath inside the document, for path-scoped writes.
    pub path: Option<String>,
    /// The semantic name the write site gave the operation, e.g. `rename_event`.
    /// `None` for writes made before this was recorded.
    pub op: Option<String>,
    /// Who did it, or `None` for a change the server made on nobody's behalf.
    pub actor: Option<ChangeActor>,
    /// What it was made from, as the client said ([`DEVICE_HEADER`]); `None` before this
    /// was recorded, and for changes no client made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The organisation the actor acted as, and their role in it (`docs/ACTING_AS.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting_org: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting_org_role: Option<String>,
    /// For a change a machine running the race made and sent up: which push brought it
    /// (`push`), from which machine (`from`), when it was made there (`at`) and the queued
    /// change it carried out (`intent`) — see `master_http::master_sync`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced: Option<serde_json::Value>,
    /// For a change made by undoing an act: which act it undid (`revert_operation`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverted_operation: Option<String>,
    /// The value at `path` immediately before the change; `None` if it did not exist.
    pub prev_value: Option<serde_json::Value>,
    /// The value the change wrote, where the method has one. Absent for deletes, and
    /// for read-modify-write ops it is the *parameters* (a delta, an index) rather than
    /// the resulting document.
    pub new_value: Option<serde_json::Value>,
}

/// One act, and the changes it made — the unit this history is read in.
///
/// Modelled on a commit, and the fields are the ones a commit has: who, when, what it was
/// called, and what it touched. The entries are a sample rather than the lot — an import
/// of nine hundred competitors is one operation and nobody wants nine hundred rows in a
/// list — with `changes` saying how many there really were and the flat view able to show
/// them all (`changes?operation={id}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationRecord {
    pub id: String,
    /// What the client called it, when it said. Absent for a single write that stands on
    /// its own, where the entries' own `op` already reads well enough.
    pub label: Option<String>,
    pub actor: Option<ChangeActor>,
    /// The organisation the actor acted as, and their role in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting_org: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting_org_role: Option<String>,
    /// What it was done from, as its changes recorded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// How it reached this server, when a machine running the race sent it up: the synced
    /// mark of its newest change ([`ChangeRecord::synced`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced: Option<serde_json::Value>,
    /// When the first and last of its changes were committed. Equal for the common case
    /// of one write; a long import spans seconds.
    pub started_at: String,
    pub ended_at: String,
    /// How many changes it made in total, including those not in `entries`.
    pub changes: usize,
    /// What it touched, deduplicated — "Competitors · multiday", "Readouts".
    pub sources: Vec<ChangeSource>,
    /// The first few of its changes, newest first.
    pub entries: Vec<ChangeRecord>,
    /// True when `entries` is a sample rather than all of them.
    pub truncated: bool,
}

/// One page of operations, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationPage {
    pub operations: Vec<OperationRecord>,
    /// Acts in the whole history when the read reached its end; otherwise a lower bound
    /// that still says there is more (`offset + operations + 1`) — counting every act would
    /// mean reading every change, which is what the time index exists to avoid. See `more`.
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
    /// Whether older acts follow this page.
    #[serde(default)]
    pub more: bool,
}

/// How many of an operation's changes are carried in the grouped view.
pub const ENTRIES_PER_OPERATION: usize = 10;

/// Which changes to return — the equivalent of `git log`'s filters.
///
/// Every field narrows; they combine with AND. All of them are optional, and the empty
/// filter is the whole trail, which is what the route did before any of this existed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeFilter {
    /// Only this person's changes. `git log --author`.
    pub actor: Option<String>,
    /// Only changes committed at or after this RFC3339 instant. `--since`.
    pub since: Option<String>,
    /// Only changes committed at or before it. `--until`.
    pub until: Option<String>,
    /// Only this plugin's collections.
    pub plugin: Option<String>,
    /// Only this collection (of that plugin, when both are given).
    pub collection: Option<String>,
    /// Only changes to one document. `git log -- path`.
    pub target: Option<String>,
    /// Only the changes of one operation.
    pub operation: Option<String>,
    /// Only what was done acting as this organisation.
    pub org: Option<String>,
}

impl ChangeFilter {
    /// Whether this filter admits a change from `source`.
    ///
    /// Applied before the entries are read where it can be — a filter naming one plugin
    /// means the other plugins' namespaces need not be scanned at all, which is the
    /// difference between a cheap query and a full scan of a race's history.
    fn admits_source(&self, source: &ChangeSource) -> bool {
        match source {
            ChangeSource::Plugin { plugin_id, collection } => {
                self.plugin.as_ref().is_none_or(|p| p == plugin_id)
                    && self.collection.as_ref().is_none_or(|c| c == collection)
            }
            // A filter naming a plugin or a collection is asking about plugin data, and
            // the event document and the readouts are neither.
            _ => self.plugin.is_none() && self.collection.is_none(),
        }
    }
}


/// Who last changed each field of one document — `git blame`, for a competitor.
///
/// The question it answers is asked at every race and answered today by nobody: *this
/// start time is wrong; who put it there, and when?* The trail has always held the
/// answer, spread over every entry that touched the document, and reading it meant
/// scrolling a list and comparing values by eye.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Blame {
    /// The document this is about.
    pub target: String,
    pub source: ChangeSource,
    /// The document as it stands now, so a client can show value and attribution side by
    /// side without a second request.
    pub value: Option<serde_json::Value>,
    /// One line per top-level field, in the document's own key order.
    pub fields: Vec<BlameLine>,
}

/// Who last set one field, and to what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlameLine {
    pub field: String,
    pub value: serde_json::Value,
    /// `None` when the field's current value predates the trail — a document restored
    /// from a backup, or written before this event's history begins.
    pub actor: Option<ChangeActor>,
    pub timestamp: Option<String>,
    /// The act it was part of, so "who" can be followed to "as part of what".
    pub operation: Option<String>,
    pub operation_label: Option<String>,
    /// True when this field arrived with the document rather than being changed later.
    pub original: bool,
}

/// What changed between two moments, one document per entry.
///
/// The other question a race asks: *what happened between the start of the download and
/// now?* A flat list of writes answers it badly — a competitor edited five times is five
/// rows saying nearly the same thing — so this collapses each document to its two ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diff {
    pub since: Option<String>,
    pub until: Option<String>,
    pub documents: Vec<DocumentDiff>,
    /// How many changes were folded into the whole window's documents, not only this page's.
    pub changes: usize,
    /// Documents in the window before `offset`/`limit` were applied, so a client can offer
    /// "more" until it has them all.
    #[serde(default)]
    pub total: usize,
}

/// One document, as it was at the start of the window and at the end of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentDiff {
    pub target: String,
    pub source: ChangeSource,
    pub change: DiffKind,
    /// What it held when the window opened. `None` when it did not exist yet.
    pub before: Option<serde_json::Value>,
    /// What it held when the window closed. `None` when it was deleted.
    pub after: Option<serde_json::Value>,
    /// Top-level fields whose value differs between the two ends. Empty for an added or
    /// removed document, where the whole thing is the difference.
    pub fields: Vec<String>,
    /// Everybody who touched it in the window, newest first.
    pub actors: Vec<ChangeActor>,
    pub changes: usize,
}

/// What happened to a document across a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Added,
    Changed,
    Removed,
    /// Touched, and ended up exactly as it started — five edits and an undo. Worth
    /// saying rather than hiding: "nothing changed" and "nobody touched it" are
    /// different answers to "what happened here".
    Unchanged,
}

/// One page of the trail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangePage {
    pub entries: Vec<ChangeRecord>,
    /// Entries the caller may see in total, before `offset`/`limit` were applied — so a
    /// client can render "showing 1–50 of 312" and page to the end. Exact once the read
    /// reached the end of the history; until then a lower bound that still says there is
    /// more (`offset + entries + 1`). See `more`.
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
    /// Whether older entries follow this page.
    #[serde(default)]
    pub more: bool,
}

/// How much of the trail to return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub limit: usize,
    pub offset: usize,
}

/// Entries per page when the client does not say.
pub const DEFAULT_LIMIT: usize = 50;

/// Hard ceiling on a page, whatever the client asks for. Each entry can carry a whole
/// document snapshot in `prev_value`, so an unbounded page is an unbounded response.
pub const MAX_LIMIT: usize = 200;

impl Default for Page {
    fn default() -> Self {
        Self { limit: DEFAULT_LIMIT, offset: 0 }
    }
}

impl Page {
    /// Clamps a client's request into what the server will serve: a limit of `0` (or a
    /// missing one) means the default, and anything above [`MAX_LIMIT`] is capped
    /// rather than refused.
    pub fn new(limit: Option<usize>, offset: Option<usize>) -> Self {
        let limit = match limit {
            None | Some(0) => DEFAULT_LIMIT,
            Some(n) => n.min(MAX_LIMIT),
        };
        Self { limit, offset: offset.unwrap_or(0) }
    }
}

// ---- reading the log --------------------------------------------------------

#[cfg(feature = "auth")]
pub(crate) use read::trail_authors;

mod read {
    use std::collections::{HashMap, HashSet};

    use anyhow::Result;
    use steel_core::ChangeEntry;

    use super::*;
    use crate::event::{Event, EVENTS_NAMESPACE};
    use crate::format_host::data_namespace;
    use crate::rbac::Role;
    use crate::readout::SiReadoutStore;
    use crate::services::Services;

    /// Marker separating a document key from a change-log key within a namespace.
    /// Mirrors `steel_core`'s own key layout, which is `{ns}:_change:{key}:{ts}:{seq}`.
    const CHANGE_MARKER: &str = "_change:";

    /// One namespace worth scanning, and what it means.
    struct Source {
        kind: ChangeSource,
        namespace: String,
        /// Relative-key prefix within the namespace.
        prefix: String,
    }

    /// Every namespace holding history for `event` that `role` is allowed to read.
    ///
    /// The per-collection filter matters: a plugin can declare a collection readable
    /// only by owners, and the audit trail must not become the way a manager reads it
    /// anyway — `prev_value` is a verbatim copy of the document.
    async fn sources(event: &Event, role: Role) -> Result<Vec<Source>> {
        // The event document lives alongside every other event in one namespace, so
        // this prefix is scoped to the one id; the others are namespaced per event
        // already and take the whole log.
        let mut sources = vec![
            Source {
                kind: ChangeSource::Event,
                namespace: EVENTS_NAMESPACE.to_owned(),
                prefix: format!("{CHANGE_MARKER}{}:", event.id),
            },
            Source {
                kind: ChangeSource::Readouts,
                namespace: SiReadoutStore::namespace(&event.slug),
                prefix: CHANGE_MARKER.to_owned(),
            },
        ];

        // Every *installed* plugin, not only the ones currently enabled: turning a
        // plugin off hides its screens, it does not un-happen what it recorded.
        for format in crate::format_host::all() {
            for collection in format.collections() {
                if !collection.read.satisfied_by(role) {
                    continue;
                }
                sources.push(Source {
                    kind: ChangeSource::Plugin {
                        plugin_id: format.id().to_owned(),
                        collection: collection.name.clone(),
                    },
                    namespace: data_namespace(&event.slug, format.id(), &collection.name),
                    prefix: CHANGE_MARKER.to_owned(),
                });
            }
        }

        Ok(sources)
    }

    /// The event's whole trail, counted per day and per part, from the change keys alone.
    pub async fn daily_changes(services: &Services, event: &Event) -> Result<Vec<DailyChanges>> {
        let core = services.events.core();
        let mut counts: std::collections::BTreeMap<(String, String), usize> = Default::default();
        for source in sources(event, Role::Owner).await? {
            let label = match &source.kind {
                ChangeSource::Event => "event".to_owned(),
                ChangeSource::Readouts => "readouts".to_owned(),
                ChangeSource::Plugin { collection, .. } => collection.clone(),
            };
            for change_key in core.keys_by_prefix(&source.namespace, &source.prefix).await? {
                if let Some((ts, _)) = key_parts(&change_key) {
                    *counts.entry((ts[..10].to_owned(), label.clone())).or_default() += 1;
                }
            }
        }
        Ok(counts
            .into_iter()
            .map(|((day, source), changes)| DailyChanges { day, source, changes })
            .collect())
    }

    /// The audit trail for one event, newest first.
    ///
    /// Sorting happens across sources (each namespace is in commit order; "what happened to
    /// this event" interleaves them) and the count is what makes a page number meaningful, so
    /// the whole log is *looked at* on every request — but not *read*. The sort key and most
    /// filters are in the change key, so only the twenty entries returned are fetched.
    ///
    /// Reading them all pulled every `prev_value` — each a verbatim copy of a competitor —
    /// through serde to be dropped: 3,863 entries and 173 ms to answer with twenty rows.
    pub async fn event_changes(
        services: &Services,
        event: &Event,
        role: Role,
        page: Page,
        filter: &ChangeFilter,
    ) -> Result<ChangePage> {
        // Newest first through the time index, as far as this page and one entry beyond it —
        // an act's own changes (`operation` with its `since`/`until`) only that act's window.
        let wanted = page.offset + page.limit + 1;
        let (trail, exhausted) = gather_recent(services, event, role, filter, Stop::Entries(wanted)).await?;
        let more = !exhausted || trail.entries.len() > page.offset + page.limit;
        // Changes, unlike acts, can be counted without reading any: one ordered count of
        // `_change:` keys per source. Exact whenever the filter is by source alone; with any
        // other, a lower bound until the end is reached.
        let by_source_only = filter.actor.is_none()
            && filter.operation.is_none()
            && filter.since.is_none()
            && filter.until.is_none()
            && filter.target.is_none();
        let total = if exhausted {
            trail.entries.len()
        } else if by_source_only {
            count_changes(services, event, role, filter).await?
        } else {
            wanted
        };
        let sampled: Vec<&EntrySummary> = trail.entries.iter().skip(page.offset).take(page.limit).collect();
        let mut read = read_entries(services, &trail, &sampled).await?;
        let window: Vec<(String, ChangeSource, ChangeEntry)> = sampled
            .iter()
            .filter_map(|summary| {
                let entry = read.remove(&(summary.source, summary.change_key.clone()))?;
                Some((summary.change_key.clone(), trail.kind(summary).clone(), entry))
            })
            .collect();

        // Names are resolved for the page only, so a long trail does not turn into a
        // large user lookup.
        let uids: Vec<String> = window
            .iter()
            .filter_map(|(_, _, entry)| actor_uid(entry).map(str::to_owned))
            .collect();
        let names = resolve_actors(services, &uids).await?;

        let entries = window
            .into_iter()
            .map(|(change_key, kind, entry)| {
                ChangeRecord::from_entry(change_key, kind, entry, &names)
            })
            .collect();

        Ok(ChangePage { entries, total, limit: page.limit, offset: page.offset, more })
    }



    /// What grouping the trail into operations needs from an entry, and nothing else.
    ///
    /// Every field here comes either from the change key or from the entry's `context`,
    /// which is a handful of short strings. What it deliberately leaves out is
    /// `prev_value` and `new_value` — a verbatim copy of a document, twice, per entry —
    /// which is all of the weight and none of the grouping.
    pub(super) struct EntrySummary {
        pub(super) change_key: String,
        /// Which of the trail's sources this came from, rather than a copy of it.
        ///
        /// The namespace and the `ChangeSource` are per-source, not per-entry, and a
        /// `ChangeSource::Plugin` carries two `String`s of its own — so cloning them onto
        /// every summary was four allocations each across a race's whole history, to say
        /// the same thing a few dozen times.
        source: usize,
        timestamp: String,
        target: String,
        pub(super) operation: Option<String>,
        label: Option<String>,
        actor: Option<String>,
        device: Option<String>,
        acting_org: Option<String>,
    }

    /// The summaries of a trail, and the sources they point into.
    pub(super) struct TrailSummary {
        pub(super) entries: Vec<EntrySummary>,
        sources: Vec<Source>,
    }

    impl TrailSummary {
        fn kind(&self, summary: &EntrySummary) -> &ChangeSource {
            &self.sources[summary.source].kind
        }
    }

    /// Every change the role may see in the sources the filter admits, counted from the keys.
    async fn count_changes(services: &Services, event: &Event, role: Role, filter: &ChangeFilter) -> Result<usize> {
        let core = services.events.core();
        let mut total = 0;
        for source in sources(event, role).await? {
            if filter.admits_source(&source.kind) {
                total += core.count(&source.namespace, &source.prefix).await?;
            }
        }
        Ok(total)
    }

    /// Every entry the filter admits, newest first, with the entries themselves — what
    /// [`gather`] returns, read through the time index: summaries walked, and only the
    /// admitted entries opened.
    pub(super) async fn gather_indexed(
        services: &Services,
        event: &Event,
        role: Role,
        filter: &ChangeFilter,
    ) -> Result<Vec<(String, ChangeSource, ChangeEntry)>> {
        let (trail, _) = gather_recent(services, event, role, filter, Stop::Entries(usize::MAX)).await?;
        let wanted: Vec<&EntrySummary> = trail.entries.iter().collect();
        let mut read = read_entries(services, &trail, &wanted).await?;
        Ok(trail
            .entries
            .iter()
            .filter_map(|summary| {
                let entry = read.remove(&(summary.source, summary.change_key.clone()))?;
                Some((summary.change_key.clone(), trail.kind(summary).clone(), entry))
            })
            .collect())
    }

    /// When [`gather_recent`] has read enough.
    #[derive(Debug, Clone, Copy)]
    pub(super) enum Stop {
        /// Once this many distinct acts are complete — at the first entry of the one after.
        Acts(usize),
        /// Once this many entries are in.
        Entries(usize),
    }

    /// How many changes one source is read at a time, newest first.
    const RECENT_BATCH: usize = 64;

    /// The newest entries the filter admits, summarised, until `acts` distinct acts have
    /// been seen — read through each source's time index (`steel_core::Core::newest_changes`)
    /// and merged by time, rather than every entry of every source. Says whether every source
    /// ran out (so what was read is the whole history the filter admits).
    ///
    /// The event document's changes share a namespace with every other race's; they are
    /// read by their own prefix instead, which for one document is in time order already and
    /// is a race's few dozen keys at most.
    pub(super) async fn gather_recent(
        services: &Services,
        event: &Event,
        role: Role,
        filter: &ChangeFilter,
        stop: Stop,
    ) -> Result<(TrailSummary, bool)> {
        let core = services.events.core();
        let all = sources(event, role).await?;
        let field = |context: &serde_json::Value, name: &str| context.get(name).and_then(serde_json::Value::as_str).map(str::to_owned);

        // Per source: the summaries read and not yet merged, oldest last, and where to read
        // on from (`None` once it has run out).
        struct Cursor {
            ready: std::collections::VecDeque<EntrySummary>,
            next: Option<Option<String>>,
        }
        let mut cursors: Vec<Cursor> = Vec::with_capacity(all.len());
        for (index, source) in all.iter().enumerate() {
            if !filter.admits_source(&source.kind) {
                cursors.push(Cursor { ready: Default::default(), next: None });
                continue;
            }
            // One document's keys are in time order already: the event document's own (it shares
            // a namespace with every race), and any document a `target` names — read by their
            // prefix, never through the namespace's whole index.
            let by_prefix = match (&filter.target, source.prefix == CHANGE_MARKER) {
                (Some(target), true) => Some(format!("{CHANGE_MARKER}{target}:")),
                (Some(target), false) => (source.prefix == format!("{CHANGE_MARKER}{target}:")).then(|| source.prefix.clone()),
                (None, true) => None,
                (None, false) => Some(source.prefix.clone()),
            };
            if filter.target.is_some() && by_prefix.is_none() {
                cursors.push(Cursor { ready: Default::default(), next: None });
                continue;
            }
            if let Some(prefix) = by_prefix {
                let contexts = core
                    .get_by_prefix::<serde_json::Value>(&source.namespace, &prefix, "$.context")
                    .await?;
                let mut ready: Vec<EntrySummary> = contexts
                    .into_iter()
                    .filter_map(|(change_key, context)| {
                        let (timestamp, target) = key_parts(&change_key)?;
                        Some(EntrySummary {
                            timestamp: timestamp.to_owned(),
                            target: target.to_owned(),
                            operation: field(&context, OP_ID_FIELD),
                            label: field(&context, OP_LABEL_FIELD),
                            actor: field(&context, ACTOR_FIELD),
                            device: field(&context, DEVICE_FIELD),
                            acting_org: field(&context, ACTING_ORG_FIELD),
                            change_key,
                            source: index,
                        })
                    })
                    .collect();
                ready.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.change_key.cmp(&a.change_key)));
                cursors.push(Cursor { ready: ready.into(), next: None });
                continue;
            }
            // An `until` starts the read there rather than at the newest change: past every key
            // of that moment, whatever its sequence number and document.
            let start = filter.until.as_deref().map(|until| format!("{}{until}:\u{ff}", steel_core::time_index_marker()));
            cursors.push(Cursor { ready: Default::default(), next: Some(start) });
        }

        // Every indexed source made ready, together; a no-op once each is known complete.
        let mut ensured = tokio::task::JoinSet::new();
        for (index, cursor) in cursors.iter().enumerate() {
            if cursor.next.is_some() {
                let (store, namespace) = (services.events.core_handle(), all[index].namespace.clone());
                ensured.spawn(async move { store.ensure_time_index(&namespace).await });
            }
        }
        while let Some(done) = ensured.join_next().await {
            done??;
        }

        let mut found: Vec<EntrySummary> = Vec::new();
        let mut seen_acts: std::collections::HashSet<String> = std::collections::HashSet::new();
        loop {
            // Refill every source whose turn could come next and has more to give — all at
            // once: each is a round trip to the store, and one after another they added up to
            // most of the request.
            let mut asked = tokio::task::JoinSet::new();
            for (index, cursor) in cursors.iter().enumerate() {
                if !cursor.ready.is_empty() {
                    continue;
                }
                let Some(before) = cursor.next.clone() else { continue };
                let (store, namespace) = (services.events.core_handle(), all[index].namespace.clone());
                asked.spawn(async move { (index, store.newest_changes(&namespace, before.as_deref(), RECENT_BATCH).await) });
            }
            let mut pages = Vec::new();
            while let Some(done) = asked.join_next().await {
                let (index, page) = done?;
                pages.push((index, page?));
            }
            for (index, page) in pages {
                let cursor = &mut cursors[index];
                cursor.next = (page.len() == RECENT_BATCH).then(|| page.last().map(|(key, _)| key.clone())).flatten().map(Some);
                for (_, summary) in page {
                    let (Some(change_key), Some(timestamp), Some(target)) = (
                        summary.get("change").and_then(serde_json::Value::as_str),
                        summary.get("ts").and_then(serde_json::Value::as_str),
                        summary.get("target").and_then(serde_json::Value::as_str),
                    ) else {
                        continue;
                    };
                    let context = summary.get("context").cloned().unwrap_or_default();
                    cursor.ready.push_back(EntrySummary {
                        timestamp: timestamp.to_owned(),
                        target: target.to_owned(),
                        operation: field(&context, OP_ID_FIELD),
                        label: field(&context, OP_LABEL_FIELD),
                        actor: field(&context, ACTOR_FIELD),
                        device: field(&context, DEVICE_FIELD),
                        acting_org: field(&context, ACTING_ORG_FIELD),
                        change_key: change_key.to_owned(),
                        source: index,
                    });
                }
            }
            // The newest head of all of them.
            let newest = cursors
                .iter()
                .enumerate()
                .filter_map(|(index, cursor)| cursor.ready.front().map(|s| (index, s)))
                .max_by(|(_, a), (_, b)| a.timestamp.cmp(&b.timestamp).then_with(|| a.change_key.cmp(&b.change_key)))
                .map(|(index, _)| index);
            let Some(index) = newest else {
                return Ok((TrailSummary { entries: found, sources: all }, true));
            };
            let summary = cursors[index].ready.pop_front().expect("it was the front");
            // Older than the window asked for: nothing further back can be in it.
            if filter.since.as_deref().is_some_and(|since| summary.timestamp.as_str() < since) {
                return Ok((TrailSummary { entries: found, sources: all }, true));
            }
            if !admits_summary(filter, &summary) {
                continue;
            }
            match stop {
                Stop::Acts(acts) => {
                    let act = summary.operation.clone().unwrap_or_else(|| format!("change:{}", summary.change_key));
                    if !seen_acts.contains(&act) {
                        if seen_acts.len() == acts {
                            return Ok((TrailSummary { entries: found, sources: all }, false));
                        }
                        seen_acts.insert(act);
                    }
                    found.push(summary);
                }
                Stop::Entries(entries) => {
                    found.push(summary);
                    if found.len() == entries {
                        return Ok((TrailSummary { entries: found, sources: all }, false));
                    }
                }
            }
        }
    }

    /// Every entry the role may see that the filter admits, newest first — summarised.
    ///
    /// [`gather`]'s pass minus the reading: timestamp and target are in the key and everything
    /// else is in the entry's `context`, so both backends are asked for **the context alone** —
    /// Redis with `JSON.MGET $.context`, redb reading the same path out of the document it had
    /// open. So every filter is answerable here, actor and operation included, with no
    /// fallback.
    // The whole trail, read the way it was before the time index — kept as the reference
    // the indexed readers are tested against.
    #[cfg(test)]
    pub(super) async fn gather_summaries(
        services: &Services,
        event: &Event,
        role: Role,
        filter: &ChangeFilter,
    ) -> Result<TrailSummary> {
        let core = services.events.core();
        let mut found: Vec<EntrySummary> = Vec::new();
        let all = sources(event, role).await?;

        for (index, source) in all.iter().enumerate() {
            if !filter.admits_source(&source.kind) {
                continue;
            }
            let contexts = core
                .get_by_prefix::<serde_json::Value>(&source.namespace, &source.prefix, "$.context")
                .await?;
            for (change_key, context) in contexts {
                // A key whose timestamp cannot be read is one whose place in the order is
                // unknown, and an operation list is an ordering. `gather`'s own sort has
                // the same dependency, so this cannot silently disagree with it — it is
                // simply left out, as an entry no source claimed would be.
                let Some((timestamp, target)) = key_parts(&change_key) else {
                    continue;
                };
                let field = |name: &str| {
                    context.get(name).and_then(serde_json::Value::as_str).map(str::to_owned)
                };
                let summary = EntrySummary {
                    timestamp: timestamp.to_owned(),
                    target: target.to_owned(),
                    operation: field(OP_ID_FIELD),
                    label: field(OP_LABEL_FIELD),
                    actor: field(ACTOR_FIELD),
                    device: field(DEVICE_FIELD),
                    acting_org: field(ACTING_ORG_FIELD),
                    change_key,
                    source: index,
                };
                if admits_summary(filter, &summary) {
                    found.push(summary);
                }
            }
        }

        // The order `gather` produces, and for the same reasons.
        found.sort_by(|a, b| {
            b.timestamp.cmp(&a.timestamp).then_with(|| b.change_key.cmp(&a.change_key))
        });
        Ok(TrailSummary { entries: found, sources: all })
    }

    /// Every person-and-device pair in an event's whole trail, with when each last wrote —
    /// read once, to fill `history_authors` for an event whose writes began before it kept
    /// them. As an owner, because the pairs say who and from what, never what was written.
    pub(crate) async fn trail_authors(
        services: &Services,
        event: &Event,
    ) -> Result<Vec<(Option<String>, Option<String>, String)>> {
        let (trail, _) = gather_recent(services, event, Role::Owner, &ChangeFilter::default(), Stop::Entries(usize::MAX)).await?;
        Ok(trail
            .entries
            .into_iter()
            .map(|summary| (summary.actor, summary.device, summary.timestamp))
            .collect())
    }

    /// [`admits`], against a summary rather than an entry. The two must agree.
    fn admits_summary(filter: &ChangeFilter, summary: &EntrySummary) -> bool {
        if let Some(actor) = &filter.actor
            && summary.actor.as_deref() != Some(actor.as_str())
        {
            return false;
        }
        if let Some(since) = &filter.since
            && summary.timestamp.as_str() < since.as_str()
        {
            return false;
        }
        if let Some(until) = &filter.until
            && summary.timestamp.as_str() > until.as_str()
        {
            return false;
        }
        if let Some(target) = &filter.target
            && &summary.target != target
        {
            return false;
        }
        if let Some(operation) = &filter.operation
            && summary.operation.as_deref() != Some(operation.as_str())
        {
            return false;
        }
        if let Some(org) = &filter.org
            && summary.acting_org.as_deref() != Some(org.as_str())
        {
            return false;
        }
        true
    }

    /// The full entries behind some summaries, one request per namespace.
    async fn read_entries(
        services: &Services,
        trail: &TrailSummary,
        wanted: &[&EntrySummary],
    ) -> Result<HashMap<(usize, String), ChangeEntry>> {
        let core = services.events.core();
        let mut fetched = HashMap::new();
        for source in wanted.iter().map(|s| s.source).collect::<HashSet<_>>() {
            let namespace = &trail.sources[source].namespace;
            let keys: Vec<&str> = wanted
                .iter()
                .filter(|s| s.source == source)
                .map(|s| s.change_key.as_str())
                .collect();
            let entries = core.mget::<ChangeEntry>(namespace, &keys, "$").await?;
            for (key, entry) in keys.into_iter().zip(entries) {
                if let Some(entry) = entry {
                    fetched.insert((source, key.to_owned()), entry);
                }
            }
        }
        Ok(fetched)
    }

    /// The timestamp and target encoded in `_change:{target}:{ts}:{seq}`.
    ///
    /// Parsed from the right, because a document id may contain a colon and a timestamp
    /// certainly does. `seq` is ten digits and the timestamp is fixed-width RFC3339-nanos,
    /// which is what makes this readable at all — and both facts are asserted by the tests
    /// below, so a change to the key's shape fails here rather than quietly re-ordering
    /// somebody's history.
    pub(super) fn key_parts(rel_key: &str) -> Option<(&str, &str)> {
        /// `2026-08-13T07:39:26.733828000Z`
        const TS_LEN: usize = 30;
        const SEQ_LEN: usize = 10;

        let body = rel_key.strip_prefix(CHANGE_MARKER)?;
        let (head, seq) = body.rsplit_once(':')?;
        if seq.len() != SEQ_LEN || !seq.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // `{target}:{ts}`, and the target must be there — an empty one is not a key this
        // wrote.
        let split = head.len().checked_sub(TS_LEN + 1)?;
        if split == 0 || head.as_bytes()[split] != b':' {
            return None;
        }
        let ts = &head[split + 1..];
        if !ts.ends_with('Z') {
            return None;
        }
        Some((ts, &head[..split]))
    }

    /// Every change this role may see that the filter admits, newest first.
    ///
    /// Shared by the flat view and the grouped one, so "what a manager may read" and
    /// "what `--author` means" are decided once. The scan is still a full pass over the
    /// event's log, as it was before: the filters cut what is *returned* and, for a
    /// plugin or collection filter, which namespaces are opened at all.
    // The whole trail, read the way it was before the time index — kept as the reference
    // the indexed readers are tested against.
    #[cfg(test)]
    pub(super) async fn gather(
        services: &Services,
        event: &Event,
        role: Role,
        filter: &ChangeFilter,
    ) -> Result<Vec<(String, ChangeSource, ChangeEntry)>> {
        let core = services.events.core();
        let mut found: Vec<(String, ChangeSource, ChangeEntry)> = Vec::new();

        for source in sources(event, role).await? {
            if !filter.admits_source(&source.kind) {
                continue;
            }
            let entries = core
                .get_by_prefix::<ChangeEntry>(&source.namespace, &source.prefix, "$")
                .await?;
            for (change_key, entry) in entries {
                if admits(filter, &entry) {
                    found.push((change_key, source.kind.clone(), entry));
                }
            }
        }

        // Newest first. The timestamp is fixed-width RFC3339-nanos so it sorts
        // lexicographically, and the change key breaks ties by `seq` — which is what
        // orders two entries backdated to the same instant.
        found.sort_by(|(a_key, _, a), (b_key, _, b)| {
            b.timestamp.cmp(&a.timestamp).then_with(|| b_key.cmp(a_key))
        });
        Ok(found)
    }

    /// Whether one entry survives the filter.
    // The whole trail, read the way it was before the time index — kept as the reference
    // the indexed readers are tested against.
    #[cfg(test)]
    fn admits(filter: &ChangeFilter, entry: &ChangeEntry) -> bool {
        if let Some(actor) = &filter.actor
            && actor_uid(entry) != Some(actor.as_str())
        {
            return false;
        }
        // Lexicographic comparison of RFC3339-nanos timestamps, which is why they are
        // stored fixed-width: no parsing, and a prefix like `2026-08-09` works as a
        // bound on its own.
        if let Some(since) = &filter.since
            && entry.timestamp.as_str() < since.as_str()
        {
            return false;
        }
        if let Some(until) = &filter.until
            && entry.timestamp.as_str() > until.as_str()
        {
            return false;
        }
        if let Some(target) = &filter.target
            && &entry.key != target
        {
            return false;
        }
        if let Some(operation) = &filter.operation
            && operation_id(entry) != Some(operation.as_str())
        {
            return false;
        }
        true
    }

    /// The operation an entry belongs to, if it was recorded as part of one.
    pub(crate) fn operation_id(entry: &ChangeEntry) -> Option<&str> {
        entry.context.get(OP_ID_FIELD)?.as_str()
    }

    fn operation_label(entry: &ChangeEntry) -> Option<&str> {
        entry.context.get(OP_LABEL_FIELD)?.as_str()
    }

    /// The event's history as the acts that made it, newest first.
    ///
    /// The grouping is by operation id, and an entry without one is its own operation —
    /// which is what every write made before this existed looks like, and what a write by
    /// a client that says nothing looks like. So the view degrades to the flat one rather
    /// than hiding anything.
    pub async fn event_operations(
        services: &Services,
        event: &Event,
        role: Role,
        page: Page,
        filter: &ChangeFilter,
    ) -> Result<OperationPage> {
        // Newest first through each source's time index, as far as this page needs and one
        // act beyond it — never the whole history.
        let wanted = page.offset + page.limit + 1;
        let (mut trail, exhausted) = gather_recent(services, event, role, filter, Stop::Acts(wanted)).await?;
        let entries = std::mem::take(&mut trail.entries);

        // Insertion order is newest-first, and a HashMap would lose it. The vector is a
        // race's worth of operations; the linear lookup is over the *last* few, because
        // an operation's changes are adjacent in time.
        let mut order: Vec<String> = Vec::new();
        let mut grouped: HashMap<String, Vec<EntrySummary>> = HashMap::new();
        for summary in entries {
            let id = summary
                .operation
                .clone()
                // An entry with no operation is one act on its own. Keyed by its own
                // change key so two of them never merge.
                .unwrap_or_else(|| format!("change:{}", summary.change_key));
            if !grouped.contains_key(&id) {
                order.push(id.clone());
            }
            grouped.entry(id).or_default().push(summary);
        }

        let counted = order.len();
        // The act read last may be incomplete — its older changes not reached yet — so it is
        // only ever the extra one, never shown, unless the read reached the end.
        let more = !exhausted || counted > page.offset + page.limit;
        let total = if exhausted { counted } else { counted.max(page.offset + page.limit + 1) };
        let window: Vec<String> = order.into_iter().skip(page.offset).take(page.limit).collect();

        // The rows this page will actually show, which is the only thing read in full:
        // a handful per operation, however many changes the operation really made.
        let sampled: Vec<&EntrySummary> = window
            .iter()
            .filter_map(|id| grouped.get(id))
            .flat_map(|entries| entries.iter().take(ENTRIES_PER_OPERATION))
            .collect();
        let mut entries_by_key = read_entries(services, &trail, &sampled).await?;

        // Names for the page's actors only, as the flat view does.
        let uids: Vec<String> = window
            .iter()
            .filter_map(|id| grouped.get(id))
            .filter_map(|entries| entries.first())
            .filter_map(|summary| summary.actor.clone())
            .collect();
        let names = resolve_actors(services, &uids).await?;

        let operations = window
            .into_iter()
            .map(|id| {
                let summaries = grouped.remove(&id).unwrap_or_default();
                let changes = summaries.len();
                // Newest first within the operation, so the sample is its last actions —
                // which is what somebody scanning the list wants to see first.
                let started_at =
                    summaries.last().map(|s| s.timestamp.clone()).unwrap_or_default();
                let ended_at =
                    summaries.first().map(|s| s.timestamp.clone()).unwrap_or_default();
                let label = summaries.iter().find_map(|s| s.label.clone());
                let actor = summaries.first().and_then(|s| s.actor.as_deref()).map(|uid| {
                    names.get(uid).cloned().unwrap_or(ChangeActor {
                        uid: uid.to_owned(),
                        name: None,
                        picture: None,
                    })
                });
                let mut sources: Vec<ChangeSource> = Vec::new();
                for summary in &summaries {
                    let kind = trail.kind(summary);
                    if !sources.contains(kind) {
                        sources.push(kind.clone());
                    }
                }
                let truncated = changes > ENTRIES_PER_OPERATION;
                let entries = summaries
                    .into_iter()
                    .take(ENTRIES_PER_OPERATION)
                    .filter_map(|summary| {
                        let entry =
                            entries_by_key.remove(&(summary.source, summary.change_key.clone()))?;
                        let kind = trail.kind(&summary).clone();
                        Some(ChangeRecord::from_entry(summary.change_key, kind, entry, &names))
                    })
                    .collect::<Vec<ChangeRecord>>();
                let device = entries.iter().find_map(|entry| entry.device.clone());
                let synced = entries.iter().find_map(|entry| entry.synced.clone());
                let acting_org = entries.iter().find_map(|entry| entry.acting_org.clone());
                let acting_org_role = entries.iter().find_map(|entry| entry.acting_org_role.clone());
                OperationRecord {
                    id,
                    label,
                    actor,
                    acting_org,
                    acting_org_role,
                    device,
                    synced,
                    started_at,
                    ended_at,
                    changes,
                    sources,
                    entries,
                    truncated,
                }
            })
            .collect();

        Ok(OperationPage { operations, total, limit: page.limit, offset: page.offset, more })
    }


    /// What a revert did.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct RevertReport {
        /// The operation that was undone.
        pub operation: String,
        /// How many of its changes were reversed.
        pub reverted: usize,
        /// The new operation this revert was recorded as. It is in the history like any
        /// other act, and reverting *it* redoes the original — undo and redo are the same
        /// mechanism, as they are in `steel_core`.
        pub recorded_as: String,
    }

    /// Why a revert wrote nothing.
    ///
    /// Borrowed wholesale from git: a revert that would not apply cleanly is refused, and
    /// the refusal names what moved. Undoing an import on top of an hour of hand edits by
    /// somebody else is not "undo", it is a second, unrelated act of destruction wearing
    /// undo's clothes — and the person asking has no way to see that is what they are
    /// getting.
    #[derive(Debug)]
    pub struct RevertRefused {
        pub message: String,
        /// The documents that have changed since, by key — what to go and look at.
        pub moved_on: Vec<String>,
    }

    impl std::fmt::Display for RevertRefused {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.message)
        }
    }

    impl std::error::Error for RevertRefused {}

    /// Undoes every change one operation made, or nothing at all.
    ///
    /// Three rules, in this order:
    ///
    /// 1. **Only what this role could have done** — gathered through the same source filter as
    ///    reading, since `prev_value` would show a manager the contents of a collection they
    ///    may not read.
    /// 2. **Nothing may have moved since.** Every document must still hold what the operation
    ///    left it holding, or somebody has worked on top and undoing takes their work with it.
    /// 3. **Newest first**, or two changes to one document restore the older `prev_value` and
    ///    then overwrite it with the newer.
    pub async fn revert_operation(
        services: &Services,
        event: &Event,
        role: Role,
        op_id: &str,
        actor: &Actor,
    ) -> Result<RevertReport> {
        revert_operation_within(services, event, role, op_id, actor, (None, None)).await
    }

    /// [`revert_operation`], told the act's window — its first and last change, as the
    /// history showed them — so only that stretch of the history is read to find it.
    pub async fn revert_operation_within(
        services: &Services,
        event: &Event,
        role: Role,
        op_id: &str,
        actor: &Actor,
        within: (Option<String>, Option<String>),
    ) -> Result<RevertReport> {
        let filter = ChangeFilter { operation: Some(op_id.to_owned()), since: within.0, until: within.1, ..Default::default() };
        let found = gather_indexed(services, event, role, &filter).await?;
        if found.is_empty() {
            anyhow::bail!("no such operation on this event: {op_id}");
        }

        let core = services.events.core();

        // Rule 2. The check is "is the document still what this operation left?", which is
        // answerable for a write of a whole value or a delete — the two things every
        // race-data write actually is. A read-modify-write (an append, a counter) has no
        // recorded post-state, so an operation containing one is refused rather than
        // guessed at.
        let mut moved_on: Vec<String> = Vec::new();
        for (_, _, entry) in &found {
            if entry.path.is_some() {
                // A path write's post-state is a field, not the document; comparing the
                // whole document would refuse reverts that are perfectly clean. Left out
                // of the check deliberately, and named here so the omission is a decision
                // rather than an oversight — the entries this crate writes to plugin
                // collections are whole documents.
                continue;
            }
            let left_behind: Option<serde_json::Value> = match entry.method.as_str() {
                "set" => entry.params.as_ref().and_then(|p| p.get("value")).cloned(),
                "delete" => None,
                other => {
                    anyhow::bail!(
                        "this operation contains a {other}, which does not record what it \
                         left behind, so it cannot be undone as a whole"
                    )
                }
            };
            let current: Option<serde_json::Value> =
                core.get(&entry.namespace, &entry.key).await?;
            if current != left_behind && !moved_on.contains(&entry.key) {
                moved_on.push(entry.key.clone());
            }
        }
        if !moved_on.is_empty() {
            return Err(RevertRefused {
                message: format!(
                    "{} of the documents this changed have been edited since, so undoing it \
                     would take those edits with it",
                    moved_on.len()
                ),
                moved_on,
            }
            .into());
        }

        // `gather` returns newest first, which is the order rule 3 wants.
        let label = found
            .iter()
            .find_map(|(_, _, e)| operation_label(e))
            .map(str::to_owned);
        let mut reverted = 0usize;
        for (change_key, _, entry) in &found {
            core.revert(
                &entry.namespace,
                change_key,
                actor.context_with(
                    "revert_operation",
                    serde_json::json!({ "reverted_operation": op_id }),
                ),
            )
            .await?;
            reverted += 1;
        }

        let recorded_as = actor
            .operation()
            .map(|op| op.id.clone())
            .unwrap_or_else(|| op_id.to_owned());
        tracing::info!(
            event = %event.slug,
            operation = %op_id,
            label = label.as_deref().unwrap_or("(unnamed)"),
            reverted,
            "undid an operation"
        );

        Ok(RevertReport { operation: op_id.to_owned(), reverted, recorded_as })
    }

    /// Who last set each field of one document.
    ///
    /// Walks the document's entries newest first and stops asking about a field once somebody
    /// has answered for it, as `git blame` does with lines. Compared against each entry's own
    /// `prev_value`, so "changed it" means the value moved — a save that rewrote the document
    /// without altering a field does not claim it. Top-level fields only: a nested one would
    /// need a path language, and the question people ask is about the boxes on a form.
    pub async fn blame(
        services: &Services,
        event: &Event,
        role: Role,
        target: &str,
        filter: &ChangeFilter,
    ) -> Result<Blame> {
        let filter = ChangeFilter { target: Some(target.to_owned()), ..filter.clone() };
        let found = gather_indexed(services, event, role, &filter).await?;
        let Some((_, source, _)) = found.first() else {
            anyhow::bail!("nothing in this event's history has touched {target}");
        };
        let source = source.clone();
        let core = services.events.core();
        let namespace = found[0].2.namespace.clone();
        let value: Option<serde_json::Value> = core.get(&namespace, target).await?;

        let uids: Vec<String> = found
            .iter()
            .filter_map(|(_, _, entry)| actor_uid(entry).map(str::to_owned))
            .collect();
        let names = resolve_actors(services, &uids).await?;

        let mut fields = Vec::new();
        if let Some(serde_json::Value::Object(current)) = &value {
            for (field, field_value) in current {
                // Newest first: the first entry that moved this field is the one that
                // last set it.
                let culprit = found.iter().find(|(_, _, entry)| {
                    let wrote = written_value(entry);
                    let before = entry.prev_value.as_ref().and_then(|p| p.get(field));
                    let after = wrote.as_ref().and_then(|w| w.get(field));
                    after.is_some() && after != before
                });
                let (actor, timestamp, operation, operation_label, original) = match culprit {
                    Some((_, _, entry)) => (
                        actor_uid(entry).map(|uid| {
                            names.get(uid).cloned().unwrap_or(ChangeActor {
                                uid: uid.to_owned(),
                                name: None,
                                picture: None,
                            })
                        }),
                        Some(entry.timestamp.clone()),
                        operation_id(entry).map(str::to_owned),
                        operation_label(entry).map(str::to_owned),
                        // The document's own creation is the entry with no prior value at
                        // all: the field arrived with it rather than being changed later.
                        entry.prev_value.is_none(),
                    ),
                    // Nothing in the trail moved it: it came with a document restored from
                    // a file, or predates this history. Said rather than blamed on the
                    // last person to touch anything.
                    None => (None, None, None, None, true),
                };
                fields.push(BlameLine {
                    field: field.clone(),
                    value: field_value.clone(),
                    actor,
                    timestamp,
                    operation,
                    operation_label,
                    original,
                });
            }
        }

        Ok(Blame { target: target.to_owned(), source, value, fields })
    }

    /// The whole value a blind write put in place, where the entry records one.
    fn written_value(entry: &steel_core::ChangeEntry) -> Option<serde_json::Value> {
        match entry.method.as_str() {
            "set" => entry.params.as_ref().and_then(|p| p.get("value")).cloned(),
            _ => None,
        }
    }

    /// What changed between two moments, collapsed to one entry per document.
    ///
    /// The ends are taken from the trail itself rather than from the data: `before` is the
    /// `prev_value` of the *oldest* change in the window — what the document held when the
    /// window opened — and `after` is what the newest one wrote. So a diff is answerable
    /// about a window that closed hours ago, and is not disturbed by anything that has
    /// happened since.
    pub async fn diff(
        services: &Services,
        event: &Event,
        role: Role,
        filter: &ChangeFilter,
        page: Option<Page>,
    ) -> Result<Diff> {
        let found = gather_indexed(services, event, role, filter).await?;
        let changes = found.len();

        // Newest first from `gather`; grouped per document, keeping that order.
        let mut order: Vec<(String, String)> = Vec::new();
        let mut grouped: HashMap<(String, String), Vec<(ChangeSource, steel_core::ChangeEntry)>> =
            HashMap::new();
        for (_, source, entry) in found {
            let id = (entry.namespace.clone(), entry.key.clone());
            if !grouped.contains_key(&id) {
                order.push(id.clone());
            }
            grouped.entry(id).or_default().push((source, entry));
        }

        // Newest-touched first, so a page is the documents most recently changed. Only the
        // page is built: a long window's other documents cost a hash entry, not a snapshot
        // compared field by field and sent.
        let total = order.len();
        let order: Vec<_> = match page {
            Some(page) => order.into_iter().skip(page.offset).take(page.limit).collect(),
            None => order,
        };
        grouped.retain(|id, _| order.contains(id));

        let uids: Vec<String> = grouped
            .values()
            .flatten()
            .filter_map(|(_, entry)| actor_uid(entry).map(str::to_owned))
            .collect();
        let names = resolve_actors(services, &uids).await?;

        let mut documents = Vec::new();
        for id in order {
            let entries = grouped.remove(&id).unwrap_or_default();
            let (source, newest) = entries.first().expect("a group has an entry");
            let (_, oldest) = entries.last().expect("a group has an entry");

            let before = oldest.prev_value.clone();
            let after = match newest.method.as_str() {
                "delete" => None,
                _ => written_value(newest),
            };

            let change = match (&before, &after) {
                (None, Some(_)) => DiffKind::Added,
                (Some(_), None) => DiffKind::Removed,
                (a, b) if a == b => DiffKind::Unchanged,
                _ => DiffKind::Changed,
            };

            // Which boxes on the form differ, for a reader who does not want to compare
            // two documents by eye. Only meaningful when both ends exist.
            let mut fields = Vec::new();
            if let (Some(serde_json::Value::Object(a)), Some(serde_json::Value::Object(b))) =
                (&before, &after)
            {
                for key in a.keys().chain(b.keys()) {
                    if !fields.contains(key) && a.get(key) != b.get(key) {
                        fields.push(key.clone());
                    }
                }
                fields.sort();
            }

            let mut actors: Vec<ChangeActor> = Vec::new();
            for (_, entry) in &entries {
                if let Some(uid) = actor_uid(entry) {
                    let actor = names.get(uid).cloned().unwrap_or(ChangeActor {
                        uid: uid.to_owned(),
                        name: None,
                        picture: None,
                    });
                    if !actors.contains(&actor) {
                        actors.push(actor);
                    }
                }
            }

            documents.push(DocumentDiff {
                target: newest.key.clone(),
                source: source.clone(),
                change,
                before,
                after,
                fields,
                actors,
                changes: entries.len(),
            });
        }

        Ok(Diff {
            since: filter.since.clone(),
            until: filter.until.clone(),
            documents,
            changes,
            total,
        })
    }

    /// The uid recorded on an entry, if it names one.
    fn actor_uid(entry: &ChangeEntry) -> Option<&str> {
        entry.context.get(ACTOR_FIELD)?.as_str()
    }

    /// Looks the page's uids up in the local profile cache.
    ///
    /// Unknown uids are simply absent — steel only knows someone after they have signed
    /// in at least once — and the record then carries the bare uid.
    async fn resolve_actors(
        services: &Services,
        uids: &[String],
    ) -> Result<HashMap<String, ChangeActor>> {
        let mut unique: Vec<&str> = uids.iter().map(String::as_str).collect();
        unique.sort_unstable();
        unique.dedup();

        let profiles = services.users.get_many(&unique).await?;
        // The name a person typed in their profile, over the one their sign-in carried.
        let typed: HashMap<String, String> = crate::person::details_of(&services.core, &unique)
            .await?
            .into_iter()
            .filter_map(|(uid, details)| details.full_name().map(|name| (uid, name)))
            .collect();
        Ok(profiles
            .into_iter()
            .map(|profile| {
                (
                    profile.uid.clone(),
                    ChangeActor {
                        name: typed.get(&profile.uid).cloned().or(profile.name),
                        uid: profile.uid,
                        picture: profile.picture,
                    },
                )
            })
            .collect())
    }

    impl ChangeRecord {
        /// Renders one stored entry for the API.
        fn from_entry(
            change_key: String,
            source: ChangeSource,
            entry: ChangeEntry,
            names: &HashMap<String, ChangeActor>,
        ) -> Self {
            let actor = actor_uid(&entry).map(|uid| {
                names.get(uid).cloned().unwrap_or(ChangeActor {
                    uid: uid.to_owned(),
                    name: None,
                    picture: None,
                })
            });
            let op = entry
                .context
                .get(OP_FIELD)
                .and_then(|v| v.as_str())
                .map(str::to_owned);

            Self {
                namespace: entry.namespace,
                change_key,
                timestamp: entry.timestamp,
                applied_at: entry.applied_at,
                source,
                target: entry.key,
                method: entry.method,
                path: entry.path,
                op,
                actor,
                device: entry.context.get(DEVICE_FIELD).and_then(|v| v.as_str()).map(str::to_owned),
                acting_org: entry.context.get(ACTING_ORG_FIELD).and_then(|v| v.as_str()).map(str::to_owned),
                acting_org_role: entry.context.get(ACTING_ORG_ROLE_FIELD).and_then(|v| v.as_str()).map(str::to_owned),
                synced: entry.context.get("synced").filter(|v| v.is_object()).cloned(),
                reverted_operation: entry
                    .context
                    .get("reverted_operation")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
                prev_value: entry.prev_value,
                // Blind writes carry the written value under `value`; read-modify-write
                // ops carry their arguments instead, and those are what actually
                // describe the change (`{"delta": 1}` says more than the array would).
                new_value: entry.params.map(|params| match params.get("value") {
                    Some(value) => value.clone(),
                    None => params,
                }),
            }
        }
    }
}

#[cfg(feature = "auth")]
pub use read::{daily_changes, event_changes};

// ---- HTTP -------------------------------------------------------------------

#[cfg(feature = "auth")]
mod http {
    use std::sync::Arc;

    use axum::extract::{Path, Query, State};
    use axum::routing::get;
    use axum::{Json, Router};
    use serde::Deserialize;

    use super::*;
    use crate::api::{CHANGES_SUFFIX, EVENTS_PATH};
    use crate::auth::AuthUser;
    use crate::events_http::authorize;
    use crate::http_error::{ApiError, ApiResult};
    use crate::services::Services;

    /// Query string of the changes and operations routes. Every part is optional; see
    /// [`Page::new`] for what a missing or oversized `limit` becomes, and
    /// [`ChangeFilter`] for what the rest narrow.
    #[derive(Debug, Default, Deserialize)]
    #[serde(default)]
    pub struct ChangesQuery {
        pub limit: Option<usize>,
        pub offset: Option<usize>,
        pub actor: Option<String>,
        pub since: Option<String>,
        pub until: Option<String>,
        pub plugin: Option<String>,
        pub collection: Option<String>,
        pub target: Option<String>,
        pub operation: Option<String>,
        /// Only what was done acting as this organisation.
        pub org: Option<String>,
    }

    impl ChangesQuery {
        fn filter(&self) -> ChangeFilter {
            let some = |v: &Option<String>| v.clone().filter(|s| !s.trim().is_empty());
            ChangeFilter {
                actor: some(&self.actor),
                since: some(&self.since),
                until: some(&self.until),
                plugin: some(&self.plugin),
                collection: some(&self.collection),
                target: some(&self.target),
                operation: some(&self.operation),
                org: some(&self.org),
            }
        }
    }

    /// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other
    /// routers — see [`attach_events`](crate::attach_events) for why the order matters.
    pub fn attach_audit(router: Router, services: Arc<Services>) -> Router {
        let audit = Router::new()
            .route(
                &format!("{EVENTS_PATH}/{{eid}}/{CHANGES_SUFFIX}"),
                get(list_changes),
            )
            // The same history read as the acts that made it, which is how a person
            // reads it — see [`OperationRecord`].
            .route(
                &format!("{EVENTS_PATH}/{{eid}}/{OPERATIONS_SUFFIX}"),
                get(list_operations),
            )
            .route(
                &format!("{EVENTS_PATH}/{{eid}}/{OPERATIONS_SUFFIX}/{{op_id}}/revert"),
                axum::routing::post(revert_operation),
            )
            // Who last set each field of one document, and what changed across a window.
            .route(&format!("{EVENTS_PATH}/{{eid}}/{BLAME_SUFFIX}/{{target}}"), get(blame_document))
            .route(&format!("{EVENTS_PATH}/{{eid}}/{DIFF_SUFFIX}"), get(diff_window))
            // Who has changed the event, from what — the changes page's filter.
            .route(&format!("{EVENTS_PATH}/{{eid}}/{HISTORY_AUTHORS_SUFFIX}"), get(list_history_authors))
            .with_state(services);
        router.merge(audit)
    }

    /// `GET /api/events/{eid}/changes` — the event's audit trail, newest first.
    ///
    /// Manager and above. The trail quotes the data it changed (`prev_value` is a
    /// verbatim pre-image), so reading it is at least as revealing as reading the event,
    /// and it names who did what — which is exactly the information a viewer or a
    /// timekeeper has no business collecting. Managers are the tier that can already
    /// edit the event, so it tells them nothing they could not also cause.
    async fn list_changes(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path(eid): Path<String>,
        Query(query): Query<ChangesQuery>,
    ) -> ApiResult<Json<ChangePage>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        let page = Page::new(query.limit, query.offset);
        Ok(Json(event_changes(&services, &event, role, page, &query.filter()).await?))
    }

    /// `GET /api/events/{eid}/operations` — the same history, grouped into the acts that
    /// made it. Manager and above, for the same reasons as the flat view.
    async fn list_operations(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path(eid): Path<String>,
        Query(query): Query<ChangesQuery>,
    ) -> ApiResult<Json<OperationPage>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        let page = Page::new(query.limit, query.offset);
        Ok(Json(event_operations(&services, &event, role, page, &query.filter()).await?))
    }

    /// `GET /api/events/{eid}/history/authors` — every person-and-device pair behind the
    /// history, most recent first (`history_authors`). Manager and above, as the history is.
    async fn list_history_authors(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path(eid): Path<String>,
    ) -> ApiResult<Json<Vec<crate::history_authors::Author>>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        Ok(Json(crate::history_authors::list(&services, &event).await?))
    }

    /// `GET /api/events/{eid}/blame/{target}` — who last set each field of one document.
    ///
    /// Manager and above, like the rest of the trail: it quotes the document and names
    /// the people who wrote it.
    async fn blame_document(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path((eid, target)): Path<(String, String)>,
        Query(query): Query<ChangesQuery>,
    ) -> ApiResult<Json<Blame>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        super::read::blame(&services, &event, role, &target, &query.filter())
            .await
            .map(Json)
            // A document nothing in the trail has touched is a document this caller
            // cannot see or one that never existed; both are "not found" here, as
            // everywhere else in this API.
            .map_err(|_| ApiError::NotFound)
    }

    /// `GET /api/events/{eid}/diff?since=&until=&limit=&offset=` — what changed across a
    /// window. Without `limit`, every document in it, as before paging existed.
    async fn diff_window(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path(eid): Path<String>,
        Query(query): Query<ChangesQuery>,
    ) -> ApiResult<Json<Diff>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        let page = query.limit.map(|limit| Page::new(Some(limit), query.offset));
        Ok(Json(super::read::diff(&services, &event, role, &query.filter(), page).await?))
    }

    /// The act's window an undo may be told (`?since=&until=`, its first and last change),
    /// so only that stretch of the history is read to find it.
    #[derive(Debug, Default, Deserialize)]
    pub struct RevertWithin {
        #[serde(default)]
        pub since: Option<String>,
        #[serde(default)]
        pub until: Option<String>,
    }

    /// `POST /api/events/{eid}/operations/{op_id}/revert` — undo one act.
    ///
    /// Manager and above, and refused while another machine is running the race: this
    /// writes race data, so it goes where every other write goes.
    async fn revert_operation(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        operation: Operation,
        Path((eid, op_id)): Path<(String, String)>,
        Query(within): Query<RevertWithin>,
    ) -> ApiResult<Json<RevertReport>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        crate::master_http::require_writable(&services, &event).await?;
        let actor = Actor::from_claims(&claims).during(operation);
        crate::history_authors::note(services.events.core_handle_ref(), &event.id, &actor).await;
        super::read::revert_operation_within(&services, &event, role, &op_id, &actor, (within.since, within.until))
            .await
            .map(Json)
            .map_err(|e| match e.downcast::<RevertRefused>() {
                Ok(refused) => ApiError::Conflict(serde_json::json!({
                    "error": refused.to_string(),
                    "moved_on": refused.moved_on,
                })),
                Err(other) => ApiError::Internal(other),
            })
    }
}

#[cfg(feature = "auth")]
pub use http::{attach_audit, ChangesQuery};
#[cfg(feature = "auth")]
pub use read::{blame, diff, event_operations, revert_operation, revert_operation_within, RevertRefused, RevertReport};

/// Suffix of the grouped history: `GET {EVENTS_PATH}/{id}/operations`.
pub const OPERATIONS_SUFFIX: &str = "operations";
/// `GET {EVENTS_PATH}/{id}/history/authors` — see `history_authors`.
pub const HISTORY_AUTHORS_SUFFIX: &str = "history/authors";
/// Who last set each field of one document: `GET {EVENTS_PATH}/{id}/blame/{target}`.
pub const BLAME_SUFFIX: &str = "blame";
/// What changed across a window: `GET {EVENTS_PATH}/{id}/diff`.
pub const DIFF_SUFFIX: &str = "diff";

#[cfg(test)]
mod tests {
    #[test]
    fn a_label_comes_back_from_percent_encoding() {
        use super::percent_decoded;
        assert_eq!(
            percent_decoded("Versenyz%C5%91%20felv%C3%A9tele%20a%20c%C3%A9lban"),
            "Versenyző felvétele a célban"
        );
        assert_eq!(percent_decoded("Plain label"), "Plain label");
        // Not UTF-8 once decoded, or not an escape at all: kept as sent.
        assert_eq!(percent_decoded("50%"), "50%");
        assert_eq!(percent_decoded("%FF%FE"), "%FF%FE");
    }

    use super::*;

    /// **What a change was made from rides with its operation**: the client's word, cut to
    /// plain characters, in every entry's context — and nothing when nothing was said.
    #[cfg(feature = "auth")]
    #[test]
    fn the_device_a_change_was_made_from_is_recorded_plainly() {
        assert_eq!(device_code(" Web/Chrome/Windows "), Some("web/chrome/windows".to_owned()));
        assert_eq!(device_code("app/windows\n<script>"), Some("app/windowsscript".to_owned()));
        assert_eq!(device_code("   "), None);
        assert_eq!(device_code(&"x".repeat(100)).unwrap().len(), 48);

        let actor = Actor::user("anna").during(Operation::new().from_device(Some("app/android".into())));
        assert_eq!(actor.context("set_doc")[DEVICE_FIELD], "app/android");
        let silent = Actor::user("anna").during(Operation::new());
        assert!(silent.context("set_doc").get(DEVICE_FIELD).is_none());
    }
    use serde_json::json;

    /// The change key's shape is load-bearing now: the trail is ordered by a timestamp
    /// read straight out of it. If the format moves, this fails rather than the history
    /// quietly coming back in a different order.
    #[cfg(feature = "auth")]
    #[test]
    fn a_change_key_carries_its_timestamp_and_its_target() {
        let key = "_change:comp-42:2026-08-13T07:39:26.733828000Z:0000000007";
        assert_eq!(super::read::key_parts(key), Some(("2026-08-13T07:39:26.733828000Z", "comp-42")));
    }

    #[cfg(feature = "auth")]
    #[test]
    fn a_target_containing_a_colon_is_still_read_whole() {
        // Document ids are charset-checked, but the event log also keys on things this
        // module does not own — so parse from the right rather than assume.
        let key = "_change:a:b:c:2026-08-13T07:39:26.733828000Z:0000000001";
        assert_eq!(super::read::key_parts(key).map(|(_, t)| t), Some("a:b:c"));
    }

    #[cfg(feature = "auth")]
    #[test]
    fn a_key_this_cannot_read_is_refused_rather_than_guessed() {
        // Each of these would sort or attribute wrongly if it were half-parsed, and the
        // caller's contract is to fall back to reading the entries when it gets `None`.
        for bad in [
            "_change:comp:2026-08-13T07:39:26.733828000Z:123",   // seq not ten digits
            "_change:comp:not-a-timestamp-at-all-here:0000000001", // no trailing Z
            "_change::2026-08-13T07:39:26.733828000Z:0000000001", // no target
            "_change:2026-08-13T07:39:26.733828000Z:0000000001",  // no target at all
            "competitors:abc",                                    // not a change key
        ] {
            assert_eq!(super::read::key_parts(bad), None, "read {bad} as a change key");
        }
    }

    #[test]
    fn context_names_the_actor() {
        assert_eq!(
            Actor::user("alice").context("rename_event"),
            json!({ "op": "rename_event", "actor": "alice" })
        );
    }

    #[test]
    fn system_changes_carry_no_actor() {
        let ctx = Actor::system().context("seed_plugin");
        assert_eq!(ctx, json!({ "op": "seed_plugin" }));
        assert!(ctx.get("actor").is_none());
    }

    #[test]
    fn extra_fields_are_merged_but_cannot_forge_the_actor() {
        let ctx = Actor::user("alice")
            .context_with("set_member", json!({ "uid": "bob", "actor": "mallory" }));
        assert_eq!(ctx["uid"], "bob");
        assert_eq!(ctx["actor"], "alice");
        assert_eq!(ctx["op"], "set_member");
    }

    #[test]
    fn non_object_extra_is_ignored() {
        assert_eq!(
            Actor::user("a").context_with("op", json!("nonsense")),
            json!({ "op": "op", "actor": "a" })
        );
    }

    #[test]
    fn page_clamps_to_the_ceiling_and_defaults() {
        assert_eq!(Page::new(None, None), Page { limit: DEFAULT_LIMIT, offset: 0 });
        assert_eq!(Page::new(Some(0), Some(5)), Page { limit: DEFAULT_LIMIT, offset: 5 });
        assert_eq!(Page::new(Some(10_000), None).limit, MAX_LIMIT);
        assert_eq!(Page::new(Some(10), Some(20)), Page { limit: 10, offset: 20 });
    }

    #[test]
    fn source_kinds_serialise_tagged() {
        assert_eq!(
            serde_json::to_value(ChangeSource::Event).unwrap(),
            json!({ "kind": "event" })
        );
        assert_eq!(
            serde_json::to_value(ChangeSource::Plugin {
                plugin_id: "multiday".into(),
                collection: "competitors".into(),
            })
            .unwrap(),
            json!({ "kind": "plugin", "plugin_id": "multiday", "collection": "competitors" })
        );
    }
}

#[cfg(all(test, feature = "auth", feature = "local"))]
mod http_tests {
    //! End-to-end tests over the real router: what a manager sees, what a viewer does
    //! not, and that the trail really is the merge of every namespace an event owns.

    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::Router;
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt; // oneshot

    use super::*;
    use crate::api::{CHANGES_SUFFIX, EVENTS_PATH, ME_PATH};
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::{attach_audit, attach_events, attach_plugins, attach_readouts, http, Services, SuperAdmins};

    const PROJECT: &str = "steel-test-project";
    const ROOT: &str = "root-uid";

    /// The application as steel_online assembles it, audit route included.
    fn app(services: Arc<Services>) -> Router {
        let r = attach_events(http::router(), services.clone());
        let r = attach_plugins(r, services.clone());
        let r = attach_readouts(r, services.clone());
        let r = attach_audit(r, services.clone());
        http::attach_auth(
            r,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        )
    }

    /// A token that also carries a display name, so the trail has something to resolve.
    fn token(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10, "exp": now + 3600,
            "name": format!("{uid} the tester"),
        }))
    }

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let admins = SuperAdmins::new([ROOT.to_owned()], []);
        (Arc::new(Services::with_super_admins(core, admins)), dir)
    }

    async fn call(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(uid) = uid {
            b = b.header("authorization", format!("Bearer {}", token(uid)));
        }
        let request = match body {
            Some(v) => b
                .header("content-type", "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(request).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    /// An event owned by `alice`.
    ///
    /// It names a schema because every event does: an event cannot exist without one, and
    /// with the formats in the binary there is always one on offer.
    async fn event_owned_by_alice(services: &Arc<Services>) -> String {
        let (status, event) = call(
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
        assert_eq!(status, StatusCode::CREATED, "{event}");
        event["id"].as_str().unwrap().to_owned()
    }

    async fn changes(
        services: &Arc<Services>,
        eid: &str,
        uid: &str,
        query: &str,
    ) -> (StatusCode, serde_json::Value) {
        let uri = format!("{EVENTS_PATH}/{eid}/{CHANGES_SUFFIX}{query}");
        call(services, "GET", &uri, Some(uid), None).await
    }

    #[tokio::test]
    async fn the_trail_says_what_changed_and_who_changed_it() {
        let (services, _dir) = services();
        // Recording a profile is what lets a uid be shown as a name; it happens when the
        // frontend calls /api/me, so the test does the same.
        call(&services, "GET", ME_PATH, Some("alice"), None).await;
        let eid = event_owned_by_alice(&services).await;

        call(
            &services,
            "PATCH",
            &format!("{EVENTS_PATH}/{eid}"),
            Some("alice"),
            Some(json!({ "name": "Renamed Cup" })),
        )
        .await;

        let (status, page) = changes(&services, &eid, "alice", "").await;
        assert_eq!(status, StatusCode::OK);

        let entries = page["entries"].as_array().unwrap();
        // Newest first: the rename, the first stage the format starts it with, then the create.
        assert_eq!(entries[0]["op"], "rename_event");
        assert_eq!(entries[0]["method"], "set_path");
        assert_eq!(entries[0]["path"], "$.name");
        assert_eq!(entries[0]["source"]["kind"], "event");
        assert_eq!(entries[0]["target"], eid);
        // What it was, and what it became.
        assert_eq!(entries[0]["prev_value"], "Cup");
        assert_eq!(entries[0]["new_value"], "Renamed Cup");
        // And who did it, resolved to a display name.
        assert_eq!(entries[0]["actor"]["uid"], "alice");
        assert_eq!(entries[0]["actor"]["name"], "alice the tester");

        assert_eq!(entries[1]["new_value"]["name"], "2026-08-15");
        assert_eq!(entries[1]["actor"]["uid"], "alice");

        assert_eq!(entries[2]["op"], "create_event");
        assert_eq!(entries[2]["method"], "set");
        assert_eq!(entries[2]["actor"]["uid"], "alice");
        // The event did not exist before it was created.
        assert!(entries[2]["prev_value"].is_null());
    }

    #[tokio::test]
    async fn an_unknown_uid_is_still_attributed() {
        // bob never called /api/me, so steel has no profile for him — the entry must
        // still name him rather than losing the attribution.
        let (services, _dir) = services();
        let eid = event_owned_by_alice(&services).await;
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;
        call(
            &services,
            "PATCH",
            &format!("{EVENTS_PATH}/{eid}"),
            Some("bob"),
            Some(json!({ "name": "Bob's Cup" })),
        )
        .await;

        let (_, page) = changes(&services, &eid, "alice", "").await;
        let newest = &page["entries"][0];
        assert_eq!(newest["op"], "rename_event");
        assert_eq!(newest["actor"]["uid"], "bob");
        assert!(newest["actor"]["name"].is_null());
    }

    #[tokio::test]
    async fn membership_changes_name_both_people() {
        let (services, _dir) = services();
        let eid = event_owned_by_alice(&services).await;
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/carol"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;

        let (_, page) = changes(&services, &eid, "alice", "").await;
        let newest = &page["entries"][0];
        assert_eq!(newest["op"], "set_member");
        // Who was granted the role is on the path, and who granted it is the actor.
        assert_eq!(newest["path"], "$.members.carol");
        assert_eq!(newest["new_value"], "timekeeper");
        assert_eq!(newest["actor"]["uid"], "alice");
    }

    #[tokio::test]
    async fn only_managers_and_above_can_read_the_trail() {
        let (services, _dir) = services();
        let eid = event_owned_by_alice(&services).await;
        for (uid, role) in [("viewer", "viewer"), ("keeper", "timekeeper"), ("mgr", "manager")] {
            call(
                &services,
                "PUT",
                &format!("{EVENTS_PATH}/{eid}/members/{uid}"),
                Some("alice"),
                Some(json!({ "role": role })),
            )
            .await;
        }

        // Refused as "not found", like every other unauthorized read in this API: the
        // trail's existence is not something a viewer should be able to confirm.
        assert_eq!(changes(&services, &eid, "viewer", "").await.0, StatusCode::NOT_FOUND);
        assert_eq!(changes(&services, &eid, "keeper", "").await.0, StatusCode::NOT_FOUND);
        // A stranger cannot see it either.
        assert_eq!(changes(&services, &eid, "nobody", "").await.0, StatusCode::NOT_FOUND);

        assert_eq!(changes(&services, &eid, "mgr", "").await.0, StatusCode::OK);
        assert_eq!(changes(&services, &eid, "alice", "").await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_public_event_does_not_publish_its_trail() {
        // Public grants Viewer, and Viewer is below the bar — otherwise making an event
        // public would quietly publish who did what to it.
        let (services, _dir) = services();
        let eid = event_owned_by_alice(&services).await;
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/visibility"),
            Some("alice"),
            Some(json!({ "visibility": "public" })),
        )
        .await;

        assert_eq!(changes(&services, &eid, "stranger", "").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn the_trail_needs_a_token() {
        let (services, _dir) = services();
        let eid = event_owned_by_alice(&services).await;
        let uri = format!("{EVENTS_PATH}/{eid}/{CHANGES_SUFFIX}");
        assert_eq!(call(&services, "GET", &uri, None, None).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn pages_are_newest_first_and_the_total_counts_everything() {
        let (services, _dir) = services();
        let eid = event_owned_by_alice(&services).await;
        for n in 1..=5 {
            call(
                &services,
                "PATCH",
                &format!("{EVENTS_PATH}/{eid}"),
                Some("alice"),
                Some(json!({ "name": format!("Cup {n}") })),
            )
            .await;
        }

        // 5 renames, the first stage and the create.
        let (_, first) = changes(&services, &eid, "alice", "?limit=2").await;
        assert_eq!(first["total"], 7);
        assert_eq!(first["limit"], 2);
        assert_eq!(first["offset"], 0);
        let page = first["entries"].as_array().unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(page[0]["new_value"], "Cup 5");
        assert_eq!(page[1]["new_value"], "Cup 4");

        // Paging does not repeat or skip an entry.
        let (_, second) = changes(&services, &eid, "alice", "?limit=2&offset=2").await;
        assert_eq!(second["total"], 7);
        let page = second["entries"].as_array().unwrap();
        assert_eq!(page[0]["new_value"], "Cup 3");
        assert_eq!(page[1]["new_value"], "Cup 2");

        // The last page is short rather than padded, and past the end is empty.
        let (_, last) = changes(&services, &eid, "alice", "?limit=2&offset=6").await;
        assert_eq!(last["entries"].as_array().unwrap().len(), 1);
        let (_, beyond) = changes(&services, &eid, "alice", "?offset=99").await;
        assert_eq!(beyond["entries"].as_array().unwrap().len(), 0);
        assert_eq!(beyond["total"], 7);
    }

    #[tokio::test]
    async fn an_oversized_page_is_capped_rather_than_refused() {
        let (services, _dir) = services();
        let eid = event_owned_by_alice(&services).await;
        let (status, page) = changes(&services, &eid, "alice", "?limit=100000").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["limit"], MAX_LIMIT);
    }

    #[tokio::test]
    async fn readouts_and_plugin_data_land_in_the_same_trail() {
        let (services, _dir) = services();        let (_, event) = call(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Spring Cup",
                "schema": {
                    "plugin_id": "multiday",
                    "schema_id": "individual",
                    "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
                },
            })),
        )
        .await;
        let eid = event["id"].as_str().unwrap().to_owned();

        // A category, written through the plugin's own data route.
        let (status, category) = call(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{category}");

        // And a card read at the finish, synced by a timekeeper.
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/keeper"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        call(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/readouts"),
            Some("keeper"),
            Some(json!({ "readouts": [{
                "id": "r1", "card_number": "1001",
                "punches": [{ "control": "START", "timestamp": 600 }],
            }]})),
        )
        .await;

        let (_, page) = changes(&services, &eid, "alice", "").await;
        let entries = page["entries"].as_array().unwrap();

        let readout = entries
            .iter()
            .find(|e| e["source"]["kind"] == "readouts")
            .expect("the readout sync is in the trail");
        assert_eq!(readout["op"], "create_si_readout");
        assert_eq!(readout["target"], "r1");
        // Recorded against the person who synced it, not the event's owner.
        assert_eq!(readout["actor"]["uid"], "keeper");

        let plugin_write = entries
            .iter()
            .find(|e| e["source"]["kind"] == "plugin")
            .expect("the plugin write is in the trail");
        assert_eq!(plugin_write["op"], "plugin_write");
        assert_eq!(plugin_write["source"]["plugin_id"], "multiday");
        assert_eq!(plugin_write["source"]["collection"], "categories");
        assert_eq!(plugin_write["new_value"]["name"], "M21");
        assert_eq!(plugin_write["actor"]["uid"], "alice");

        // The whole trail is one merged, ordered list — the readout was last.
        assert_eq!(entries[0]["source"]["kind"], "readouts");
    }

    #[tokio::test]
    async fn a_collection_the_caller_cannot_read_is_left_out() {
        // The trail quotes the documents it changed, so a collection a role may not read
        // must not be readable through the audit log either.
        let (services, _dir) = services();
        let (_, event) = call(
            &services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Cup",
                "schema": { "plugin_id": "secretive", "schema_id": "plain", "config": {} },
            })),
        )
        .await;
        let eid = event["id"].as_str().unwrap().to_owned();

        for collection in ["public_notes", "sealed"] {
            let (status, body) = call(
                &services,
                "POST",
                &format!("{EVENTS_PATH}/{eid}/plugins/secretive/data/{collection}"),
                Some("alice"),
                Some(json!({ "text": "written" })),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{collection}: {body}");
        }

        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/mgr"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;

        let collections_seen = |page: &serde_json::Value| -> Vec<String> {
            page["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|e| e["source"]["collection"].as_str().map(str::to_owned))
                .collect()
        };

        let (_, as_manager) = changes(&services, &eid, "mgr", "").await;
        let seen = collections_seen(&as_manager);
        assert!(seen.contains(&"public_notes".to_owned()));
        assert!(!seen.contains(&"sealed".to_owned()), "manager saw an owner-only collection");

        // The owner, who *can* read it, still sees both.
        let (_, as_owner) = changes(&services, &eid, "alice", "").await;
        let seen = collections_seen(&as_owner);
        assert!(seen.contains(&"public_notes".to_owned()));
        assert!(seen.contains(&"sealed".to_owned()));
    }

    #[tokio::test]
    async fn one_events_trail_does_not_include_another() {
        let (services, _dir) = services();
        let mine = event_owned_by_alice(&services).await;
        let (_, other) = call(
            &services,
            "POST",
            EVENTS_PATH,
            Some("bob"),
            Some(json!({
                "name": "Bob",
                "schema": {
                    "plugin_id": "multiday",
                    "schema_id": "individual",
                    "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
                },
            })),
        )
        .await;
        let theirs = other["id"].as_str().unwrap().to_owned();

        let (_, page) = changes(&services, &mine, "alice", "").await;
        let entries = page["entries"].as_array().unwrap();
        // Its own creation and its own first stage, and nothing of Bob's — his has a first
        // stage too.
        assert_eq!(entries.len(), 2, "{entries:?}");
        let targets: Vec<&str> = entries.iter().map(|e| e["target"].as_str().unwrap()).collect();
        assert!(targets.contains(&mine.as_str()));
        assert!(!targets.contains(&theirs.as_str()));

        // And Alice cannot ask for Bob's.
        assert_eq!(changes(&services, &theirs, "alice", "").await.0, StatusCode::NOT_FOUND);
    }

    // ---- history as the acts that made it ------------------------------------

    /// Like [`call`], but saying which act these requests are part of — what a client
    /// does when one thing a person pressed takes many requests.
    async fn call_during(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: &str,
        op: (&str, &str),
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {}", token(uid)))
            .header(OPERATION_HEADER, op.0)
            .header(OPERATION_LABEL_HEADER, op.1);
        if body.is_some() {
            b = b.header("content-type", "application/json");
        }
        let request = match body {
            Some(v) => b.body(Body::from(v.to_string())).unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(request).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    /// An event running the orienteering format, ready to be written to.
    async fn event_with_a_format(services: &Arc<Services>) -> String {
        let (_, event) = call(
            services,
            "POST",
            EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Spring Cup",
                "schema": {
                    "plugin_id": "multiday",
                    "schema_id": "individual",
                    "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
                },
            })),
        )
        .await;
        event["id"].as_str().unwrap().to_owned()
    }

    async fn operations(
        services: &Arc<Services>,
        eid: &str,
        uid: &str,
        query: &str,
    ) -> (StatusCode, serde_json::Value) {
        let uri = format!("{EVENTS_PATH}/{eid}/{OPERATIONS_SUFFIX}{query}");
        call(services, "GET", &uri, Some(uid), None).await
    }

    async fn add_competitor(
        services: &Arc<Services>,
        eid: &str,
        name: &str,
        op: Option<(&str, &str)>,
    ) -> serde_json::Value {
        let uri = format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors");
        let body = json!({ "name": name, "category_id": "cat-1" });
        let (status, doc) = match op {
            Some(op) => call_during(services, "POST", &uri, "alice", op, Some(body)).await,
            None => call(services, "POST", &uri, Some("alice"), Some(body)).await,
        };
        assert_eq!(status, StatusCode::CREATED, "{doc}");
        doc
    }

    /// Who has changed an event is kept as it happens — one pair per person and device, a
    /// repeat writing nothing new — and an event from before it was kept is filled from its
    /// trail the first time it is asked for.
    #[tokio::test]
    async fn who_changed_an_event_is_kept_and_filled_from_the_trail_once() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        add_competitor(&services, &eid, "Anna", None).await;
        add_competitor(&services, &eid, "Bea", None).await;
        let uri = format!("{EVENTS_PATH}/{eid}/{HISTORY_AUTHORS_SUFFIX}");
        let (status, authors) = call(&services, "GET", &uri, Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK, "got {authors}");
        let alice: Vec<_> = authors.as_array().unwrap().iter().filter(|a| a["uid"] == "alice").collect();
        assert_eq!(alice.len(), 1, "one pair however often she wrote: {authors}");

        // As an event from before the list was kept: nothing noted, nothing filled.
        services
            .events
            .core_handle_ref()
            .set_untracked("history_authors", &eid, &json!({ "complete": false, "authors": [] }))
            .await
            .unwrap();
        let (_, filled) = call(&services, "GET", &uri, Some("alice"), None).await;
        assert!(
            filled.as_array().unwrap().iter().any(|a| a["uid"] == "alice" && a["last_at"].is_string()),
            "filled from the trail: {filled}"
        );
    }

    /// An undo told the act's window undoes all of it, as one told nothing does.
    #[tokio::test]
    async fn an_undo_within_the_acts_window_undoes_all_of_it() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        add_competitor(&services, &eid, "Stays", None).await;
        for name in ["A", "B", "C"] {
            add_competitor(&services, &eid, name, Some(("op-undo", "Three at once"))).await;
        }
        let (_, acts) = operations(&services, &eid, "alice", "?limit=10").await;
        let act = acts["operations"].as_array().unwrap().iter().find(|o| o["id"] == "op-undo").unwrap().clone();
        let uri = format!(
            "{EVENTS_PATH}/{eid}/{OPERATIONS_SUFFIX}/op-undo/revert?since={}&until={}",
            act["started_at"].as_str().unwrap(),
            act["ended_at"].as_str().unwrap()
        );
        let (status, report) = call(&services, "POST", &uri, Some("alice"), None).await;
        assert_eq!(status, StatusCode::OK, "{report}");
        assert_eq!(report["reverted"], 3);
        let (_, left) = call(&services, "GET", &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"), Some("alice"), None).await;
        let names: Vec<_> = left.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["Stays"]);
    }

    /// One act's changes, asked within the act's own window as the details dialog asks:
    /// every one of them, and nothing of the acts around it.
    #[tokio::test]
    async fn an_acts_changes_come_back_whole_within_its_window() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        add_competitor(&services, &eid, "Before", None).await;
        for name in ["A", "B", "C"] {
            add_competitor(&services, &eid, name, Some(("op-three", "Three at once"))).await;
        }
        add_competitor(&services, &eid, "After", None).await;
        let (_, acts) = operations(&services, &eid, "alice", "?limit=10").await;
        let act = acts["operations"].as_array().unwrap().iter().find(|o| o["id"] == "op-three").unwrap().clone();
        let query = format!(
            "?operation=op-three&since={}&until={}&limit=200",
            act["started_at"].as_str().unwrap(),
            act["ended_at"].as_str().unwrap()
        );
        let (status, page) = changes(&services, &eid, "alice", &query).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let names: Vec<_> = page["entries"].as_array().unwrap().iter().map(|e| e["new_value"]["name"].as_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["C", "B", "A"], "the act's own, newest first");
        assert_eq!(page["more"], false);
    }

    /// The time index reads the same history as reading everything did: paged in sevens
    /// through acts of one change and of several, over the event document and a collection,
    /// the order and the grouping are the full read's, and `more` is true until the end.
    #[tokio::test]
    async fn the_time_index_reads_the_same_history_as_the_full_trail() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        for n in 0..12 {
            let op = format!("op-{n}");
            let label = format!("Act {n}");
            add_competitor(&services, &eid, &format!("A{n}"), (n % 3 == 0).then_some((op.as_str(), label.as_str()))).await;
            if n % 3 == 0 {
                add_competitor(&services, &eid, &format!("B{n}"), Some((op.as_str(), label.as_str()))).await;
            }
        }
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let everything = read::gather_summaries(&services, &event, crate::rbac::Role::Owner, &ChangeFilter::default()).await.unwrap();
        let mut expected: Vec<String> = Vec::new();
        for summary in &everything.entries {
            let id = summary.operation.clone().unwrap_or_else(|| format!("change:{}", summary.change_key));
            if !expected.contains(&id) {
                expected.push(id);
            }
        }

        let mut paged: Vec<String> = Vec::new();
        for offset in (0..expected.len() + 7).step_by(7) {
            let (_, page) = operations(&services, &eid, "alice", &format!("?limit=7&offset={offset}")).await;
            let ids: Vec<String> = page["operations"].as_array().unwrap().iter().map(|o| o["id"].as_str().unwrap().to_owned()).collect();
            let more = page["more"].as_bool().unwrap();
            assert_eq!(more, offset + 7 < expected.len(), "more at {offset}: {page}");
            paged.extend(ids);
        }
        assert_eq!(paged, expected, "the same acts, in the same order");
        let (_, whole) = operations(&services, &eid, "alice", "?limit=200").await;
        assert_eq!(whole["total"], expected.len(), "the end reached, the total is exact");
        let grouped = whole["operations"].as_array().unwrap().iter().find(|o| o["id"] == "op-3").unwrap();
        assert_eq!(grouped["changes"], 2, "an act's changes together");
    }

    /// Paging from the keys and paging from the entries must be the same history.
    ///
    /// Two implementations of "what happened to this event", and drift between them is not an
    /// error but a history whose order or total depends on which filter somebody typed. Run
    /// against each other over a trail spanning the event document, several competitors and
    /// more than one page.
    #[tokio::test]
    async fn the_fast_and_slow_paths_are_the_same_history() {
        let (services, _dir) = services();
        call(&services, "GET", ME_PATH, Some("alice"), None).await;
        let eid = event_with_a_format(&services).await;
        for name in ["Anna", "Bea", "Csilla", "Dóra", "Eszter"] {
            add_competitor(&services, &eid, name, None).await;
        }
        let anna = add_competitor(&services, &eid, "Anna II", None).await;
        let anna_id = anna["id"].as_str().unwrap().to_owned();

        let event = services.events.get(&eid).await.unwrap().unwrap();
        let slow = |page: Page, filter: ChangeFilter| {
            let services = services.clone();
            let event = event.clone();
            async move {
                let found = super::read::gather(&services, &event, crate::rbac::Role::Owner, &filter)
                    .await
                    .unwrap();
                let total = found.len();
                let keys: Vec<String> = found
                    .into_iter()
                    .skip(page.offset)
                    .take(page.limit)
                    .map(|(key, _, _)| key)
                    .collect();
                (total, keys)
            }
        };

        for (what, filter) in [
            ("no filter", ChangeFilter::default()),
            ("a target", ChangeFilter { target: Some(anna_id), ..Default::default() }),
            (
                "a since bound",
                ChangeFilter { since: Some("2020-01-01T00:00:00.000000000Z".into()), ..Default::default() },
            ),
            (
                "an until bound that admits nothing",
                ChangeFilter { until: Some("2020-01-01T00:00:00.000000000Z".into()), ..Default::default() },
            ),
            ("an actor", ChangeFilter { actor: Some("alice".into()), ..Default::default() }),
            (
                "one collection",
                ChangeFilter {
                    plugin: Some("multiday".into()),
                    collection: Some("competitors".into()),
                    ..Default::default()
                },
            ),
        ] {
            for page in [Page { limit: 3, offset: 0 }, Page { limit: 3, offset: 3 }, Page { limit: 50, offset: 0 }] {
                let fast = super::read::event_changes(&services, &event, crate::rbac::Role::Owner, page, &filter).await.unwrap();
                let (total, keys) = slow(page, filter.clone()).await;
                let got: Vec<String> = fast.entries.iter().map(|e| e.change_key.clone()).collect();
                assert_eq!(got, keys, "{what}, {page:?}");
                assert_eq!(fast.more, page.offset + page.limit < total, "{what}, {page:?}: more");
                if !fast.more {
                    assert_eq!(fast.total, total, "{what}, {page:?}: the total, once at the end");
                }
            }
        }
    }

    /// The summarised pass must admit and order exactly what the reading pass does.
    ///
    /// The operations view groups from the change keys and each entry's `context`, never
    /// reading `prev_value` — so "which changes are in this window" is now decided twice,
    /// by `admits` over an entry and `admits_summary` over a summary. If they drift, an
    /// operation quietly loses changes, its `changes` count stops matching the flat view,
    /// and nothing anywhere reports an error.
    #[tokio::test]
    async fn summarising_the_trail_admits_exactly_what_reading_it_does() {
        let (services, _dir) = services();
        call(&services, "GET", ME_PATH, Some("alice"), None).await;
        let eid = event_with_a_format(&services).await;
        for name in ["Anna", "Bea", "Csilla"] {
            add_competitor(&services, &eid, name, None).await;
        }
        let op = ("op-import-9", "Imported the entry list");
        for name in ["Dóra", "Eszter"] {
            add_competitor(&services, &eid, name, Some(op)).await;
        }
        let last = add_competitor(&services, &eid, "Flóra", None).await;
        let target = last["id"].as_str().unwrap().to_owned();

        let event = services.events.get(&eid).await.unwrap().unwrap();
        for (what, filter) in [
            ("no filter", ChangeFilter::default()),
            ("an actor", ChangeFilter { actor: Some("alice".into()), ..Default::default() }),
            (
                "an actor nobody is",
                ChangeFilter { actor: Some("mallory".into()), ..Default::default() },
            ),
            (
                "one operation",
                ChangeFilter { operation: Some("op-import-9".into()), ..Default::default() },
            ),
            ("a target", ChangeFilter { target: Some(target), ..Default::default() }),
            (
                "a since bound",
                ChangeFilter {
                    since: Some("2020-01-01T00:00:00.000000000Z".into()),
                    ..Default::default()
                },
            ),
            (
                "an until bound that admits nothing",
                ChangeFilter {
                    until: Some("2020-01-01T00:00:00.000000000Z".into()),
                    ..Default::default()
                },
            ),
            (
                "one collection",
                ChangeFilter {
                    plugin: Some("multiday".into()),
                    collection: Some("competitors".into()),
                    ..Default::default()
                },
            ),
        ] {
            let read: Vec<String> =
                super::read::gather(&services, &event, crate::rbac::Role::Owner, &filter)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|(key, _, _)| key)
                    .collect();
            let summarised: Vec<String> = super::read::gather_summaries(
                &services,
                &event,
                crate::rbac::Role::Owner,
                &filter,
            )
            .await
            .unwrap()
            .entries
            .into_iter()
            .map(|summary| summary.change_key)
            .collect();
            assert_eq!(summarised, read, "the two passes disagreed on {what}");
        }
    }

    #[tokio::test]
    async fn many_requests_for_one_act_read_as_one_act() {
        let (services, _dir) = services();
        call(&services, "GET", ME_PATH, Some("alice"), None).await;
        let eid = event_with_a_format(&services).await;

        // What a start-list regenerate looks like from the server's side: a burst of
        // requests that are one thing somebody pressed.
        let op = ("op-import-1", "Imported the entry list");
        for name in ["Anna", "Bea", "Csilla"] {
            add_competitor(&services, &eid, name, Some(op)).await;
        }

        let (status, page) = operations(&services, &eid, "alice", "?limit=5").await;
        assert_eq!(status, StatusCode::OK, "got {page}");
        let ops = page["operations"].as_array().unwrap();
        let import = &ops[0];
        assert_eq!(import["id"], "op-import-1");
        assert_eq!(import["label"], "Imported the entry list");
        assert_eq!(import["changes"], 3, "three writes, one act");
        assert_eq!(import["actor"]["uid"], "alice");
        assert_eq!(import["actor"]["name"], "alice the tester");
        assert_eq!(import["sources"][0]["collection"], "competitors");
        // The flat view still has every one of them, for somebody who wants the detail.
        let (_, flat) = changes(&services, &eid, "alice", "?operation=op-import-1").await;
        assert_eq!(flat["entries"].as_array().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_request_that_says_nothing_is_an_act_of_its_own() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        add_competitor(&services, &eid, "Anna", None).await;
        add_competitor(&services, &eid, "Bea", None).await;

        // Nothing has to opt in: two unrelated entries are two acts, which is what they
        // were. Grouping is for clients that know better, not a requirement to be legible.
        let (_, page) = operations(&services, &eid, "alice", "?limit=20").await;
        let ops = page["operations"].as_array().unwrap();
        let competitor_ops: Vec<_> = ops
            .iter()
            .filter(|op| op["sources"][0]["collection"] == "competitors")
            .collect();
        assert_eq!(competitor_ops.len(), 2);
        assert!(competitor_ops.iter().all(|op| op["changes"] == 1));
    }

    #[tokio::test]
    async fn undoing_an_act_undoes_all_of_it_and_is_itself_in_the_history() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        let op = ("op-import-2", "Imported the entry list");
        for name in ["Anna", "Bea", "Csilla"] {
            add_competitor(&services, &eid, name, Some(op)).await;
        }

        let (status, report) = call(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/{OPERATIONS_SUFFIX}/op-import-2/revert"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {report}");
        assert_eq!(report["reverted"], 3);

        // All three are gone — not the last one, or the first.
        let (_, left) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert!(left.as_array().unwrap().is_empty(), "got {left}");

        // The undo is an act like any other: in the history, attributed, and itself
        // undoable — which is how redo works, here as in steel_core.
        let (_, page) = operations(&services, &eid, "alice", "?limit=5").await;
        let newest = &page["operations"][0];
        assert_eq!(newest["changes"], 3);
        assert_eq!(newest["entries"][0]["op"], "revert_operation");
        assert_eq!(newest["entries"][0]["reverted_operation"], "op-import-2", "names what it undid");
        assert_eq!(newest["id"], report["recorded_as"]);
    }

    #[tokio::test]
    async fn an_act_somebody_has_worked_on_top_of_is_refused_rather_than_undone() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        let op = ("op-import-3", "Imported the entry list");
        let anna = add_competitor(&services, &eid, "Anna", Some(op)).await;
        add_competitor(&services, &eid, "Bea", Some(op)).await;

        // Somebody has since given Anna a start time. Undoing the import would take that
        // with it, silently — which is not undo, it is a second act of destruction.
        let anna_id = anna["id"].as_str().unwrap();
        let (status, _) = call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{anna_id}"),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": "cat-1", "start_minute": 12 })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, refusal) = call(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/{OPERATIONS_SUFFIX}/op-import-3/revert"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "got {refusal}");
        assert_eq!(refusal["moved_on"][0], anna_id);

        // And nothing was written: all of it, or none of it.
        let (_, left) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(left.as_array().unwrap().len(), 2, "got {left}");
    }

    #[tokio::test]
    async fn the_trail_narrows_the_way_a_log_should() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;
        let anna = add_competitor(&services, &eid, "Anna", None).await;
        let anna_id = anna["id"].as_str().unwrap().to_owned();

        let (_, bobs) = call(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors"),
            Some("bob"),
            Some(json!({ "name": "Bea", "category_id": "cat-1" })),
        )
        .await;
        assert!(bobs["id"].is_string(), "got {bobs}");

        // By who did it.
        let (_, mine) = changes(&services, &eid, "alice", "?actor=bob").await;
        let entries = mine["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["actor"]["uid"], "bob");

        // By what it touched — one document, and one collection.
        let (_, one_doc) =
            changes(&services, &eid, "alice", &format!("?target={anna_id}")).await;
        assert_eq!(one_doc["entries"].as_array().unwrap().len(), 1);
        let (_, competitors) =
            changes(&services, &eid, "alice", "?plugin=multiday&collection=competitors").await;
        assert_eq!(competitors["entries"].as_array().unwrap().len(), 2);
        // A collection filter is asking about plugin data, so the event document's own
        // history — the membership grant above — is not in it.
        assert!(competitors["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["source"]["kind"] == "plugin"));

        // And by when. A bound in the future leaves nothing.
        let (_, none) = changes(&services, &eid, "alice", "?since=2999-01-01").await;
        assert_eq!(none["total"], 0);
        let (_, all) = changes(&services, &eid, "alice", "?since=2000-01-01").await;
        assert!(all["total"].as_u64().unwrap() >= 3);
    }

    #[tokio::test]
    async fn undoing_is_a_managers_job_and_needs_an_operation_that_exists() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        add_competitor(&services, &eid, "Anna", Some(("op-1", "Entered a competitor"))).await;

        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/keeper"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;
        let (status, _) = call(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/{OPERATIONS_SUFFIX}/op-1/revert"),
            Some("keeper"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "forbidden is answered as not found");

        let (status, _) = call(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/{OPERATIONS_SUFFIX}/never-happened/revert"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    }

    // ---- blame and diff ------------------------------------------------------

    #[tokio::test]
    async fn blame_says_who_last_set_each_field() {
        let (services, _dir) = services();
        call(&services, "GET", ME_PATH, Some("alice"), None).await;
        call(&services, "GET", ME_PATH, Some("bob"), None).await;
        let eid = event_with_a_format(&services).await;
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/bob"),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;

        let anna = add_competitor(&services, &eid, "Anna", None).await;
        let id = anna["id"].as_str().unwrap().to_owned();

        // Bob gives her a start time and nothing else.
        let (status, _) = call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{id}"),
            Some("bob"),
            Some(json!({ "name": "Anna", "category_id": "cat-1", "start_minute": 12 })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, blame) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/{BLAME_SUFFIX}/{id}"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {blame}");

        let line = |field: &str| -> serde_json::Value {
            blame["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["field"] == field)
                .cloned()
                .unwrap_or(serde_json::Value::Null)
        };
        // The question a race actually asks: this start time is wrong, who put it there?
        assert_eq!(line("start_minute")["actor"]["uid"], "bob");
        assert_eq!(line("start_minute")["value"], 12);
        assert_eq!(line("start_minute")["original"], false);
        // And the fields Bob's save rewrote without altering are still Alice's.
        assert_eq!(line("name")["actor"]["uid"], "alice");
        assert_eq!(line("name")["original"], true, "it arrived with the document");
    }

    #[tokio::test]
    async fn a_diff_collapses_a_window_to_one_line_per_document() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;

        // Bea is entered before the window opens, so the window contains her removal and
        // not her arrival — which is the case somebody asking "what happened during the
        // download" actually has.
        let bea = add_competitor(&services, &eid, "Bea", None).await;
        let bea_id = bea["id"].as_str().unwrap().to_owned();
        let before_window = chrono::Utc::now().to_rfc3339();
        let anna = add_competitor(&services, &eid, "Anna", None).await;
        let anna_id = anna["id"].as_str().unwrap().to_owned();

        // Anna is edited twice and Bea is removed. Five writes; three things happened.
        for minute in [5, 9] {
            call(
                &services,
                "PUT",
                &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{anna_id}"),
                Some("alice"),
                Some(json!({ "name": "Anna", "category_id": "cat-1", "start_minute": minute })),
            )
            .await;
        }
        call(
            &services,
            "DELETE",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{bea_id}"),
            Some("alice"),
            None,
        )
        .await;

        let (status, diff) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/{DIFF_SUFFIX}?since={before_window}&collection=competitors&plugin=multiday"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "got {diff}");

        let docs = diff["documents"].as_array().unwrap();
        assert_eq!(docs.len(), 2, "two documents, not five writes: {diff}");
        let of = |target: &str| -> serde_json::Value {
            docs.iter().find(|d| d["target"] == target).cloned().unwrap()
        };
        // Anna was added inside the window and ended up with a start time.
        assert_eq!(of(&anna_id)["change"], "added");
        assert_eq!(of(&anna_id)["after"]["start_minute"], 9);
        assert_eq!(of(&anna_id)["changes"], 3);
        // Bea was here when the window opened and is gone: the window shows what she
        // held, which is the only place that survives her deletion.
        assert_eq!(of(&bea_id)["change"], "removed");
        assert_eq!(of(&bea_id)["before"]["name"], "Bea");
        assert!(of(&bea_id)["after"].is_null());
    }

    #[tokio::test]
    async fn a_diff_names_the_fields_that_moved() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        let anna = add_competitor(&services, &eid, "Anna", None).await;
        let id = anna["id"].as_str().unwrap().to_owned();

        // The window opens after she exists, so both ends of it have a document.
        let opened = chrono::Utc::now().to_rfc3339();
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/competitors/{id}"),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": "cat-1", "si_card": "123456" })),
        )
        .await;

        let (_, diff) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/{DIFF_SUFFIX}?since={opened}"),
            Some("alice"),
            None,
        )
        .await;
        let doc = &diff["documents"][0];
        assert_eq!(doc["change"], "changed");
        assert_eq!(doc["fields"], json!(["si_card"]), "got {doc}");
    }

    #[tokio::test]
    async fn a_diff_pages_newest_touched_first() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        let opened = chrono::Utc::now().to_rfc3339();
        let mut ids = Vec::new();
        for name in ["Anna", "Bea", "Cili"] {
            let doc = add_competitor(&services, &eid, name, None).await;
            ids.push(doc["id"].as_str().unwrap().to_owned());
        }

        let page = |offset: usize| {
            let services = services.clone();
            let eid = eid.clone();
            let opened = opened.clone();
            async move {
                call(
                    &services,
                    "GET",
                    &format!("{EVENTS_PATH}/{eid}/{DIFF_SUFFIX}?since={opened}&collection=competitors&plugin=multiday&limit=2&offset={offset}"),
                    Some("alice"),
                    None,
                )
                .await
                .1
            }
        };
        let first = page(0).await;
        assert_eq!(first["total"], 3, "got {first}");
        let targets: Vec<_> = first["documents"].as_array().unwrap().iter().map(|d| d["target"].clone()).collect();
        assert_eq!(targets, [json!(ids[2]), json!(ids[1])], "the last entered comes first");
        let rest = page(2).await;
        assert_eq!(rest["documents"].as_array().unwrap().len(), 1);
        assert_eq!(rest["documents"][0]["target"], json!(ids[0]));
    }

    #[tokio::test]
    async fn blame_and_diff_are_a_managers_view() {
        let (services, _dir) = services();
        let eid = event_with_a_format(&services).await;
        let anna = add_competitor(&services, &eid, "Anna", None).await;
        let id = anna["id"].as_str().unwrap().to_owned();
        call(
            &services,
            "PUT",
            &format!("{EVENTS_PATH}/{eid}/members/keeper"),
            Some("alice"),
            Some(json!({ "role": "timekeeper" })),
        )
        .await;

        // Both quote the documents and name the people who wrote them, so both sit
        // behind the same door as the trail itself.
        let (status, _) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/{BLAME_SUFFIX}/{id}"),
            Some("keeper"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/{DIFF_SUFFIX}"),
            Some("keeper"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // And a document nobody has ever touched is not found rather than empty.
        let (status, _) = call(
            &services,
            "GET",
            &format!("{EVENTS_PATH}/{eid}/{BLAME_SUFFIX}/never-existed"),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
