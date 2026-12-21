//! What a format declares about itself.
//!
//! The structs that used to be a bundle's `manifest.json`, still the contract between a format
//! and the host: the collections it stores data in and, for each, **the event role required to
//! read or write it**. A format *describes* its access policy and never enforces it —
//! enforcement stays in the host against the event roles that already exist, which is what stops
//! a format granting itself more than the event model allows.
//!
//! **The serde derives stay** even though nothing parses a manifest any more: the same
//! declaration the server enforces per-column write permission against is the one it serves to
//! the browser, and two copies of that list is the drift this crate exists to end.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::roles::{OrgRole, Role};

/// The event capability a collection operation needs.
///
/// Deliberately a small closed set rather than free text: a format cannot invent a
/// permission, only pick one the host already knows how to check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Nobody at all — readable without signing in, on a public event.
    ///
    /// The only capability an anonymous caller ever satisfies, and it is checked through
    /// [`Capability::satisfied_by_caller`] rather than [`Capability::satisfied_by`], so a
    /// route has to have been opened deliberately for this to mean anything. Anything a
    /// format marks `public` is published to the internet the moment its event is made
    /// public: see `public_fields` on [`CollectionSpec`] and [`FunctionSpec`] for the
    /// second half of that decision, which is *what* leaves rather than *who* may ask.
    Public,
    /// Any role on the event, including `Viewer`.
    Read,
    /// `Role::can_record` — timekeeper and above.
    Record,
    /// `Role::can_manage` — manager and above.
    Manage,
    /// `Role::can_administer` — owner only.
    Administer,
}

impl Capability {
    /// Whether `role` satisfies this capability.
    pub fn satisfied_by(self, role: Role) -> bool {
        match self {
            // Holding any role at all is already the read bar; reaching this code means
            // the caller resolved to some role on the event.
            Capability::Public | Capability::Read => true,
            Capability::Record => role.can_record(),
            Capability::Manage => role.can_manage(),
            Capability::Administer => role.can_administer(),
        }
    }

    /// As [`Capability::satisfied_by`], for a caller who may not be anybody.
    ///
    /// `None` is nobody signed in. A separate entrypoint rather than a widened
    /// `satisfied_by`, so opening a route to the public is a deliberate edit at that route and
    /// no existing call site starts admitting anonymous callers because something here changed.
    /// Not a bottom rung of [`Role`] either — a rung below `Viewer` would quietly join every
    /// `>=` comparison in the access checks.
    pub fn satisfied_by_caller(self, role: Option<Role>) -> bool {
        match role {
            Some(role) => self.satisfied_by(role),
            None => self == Capability::Public,
        }
    }

    fn read() -> Self {
        Capability::Read
    }
    fn manage() -> Self {
        Capability::Manage
    }
    fn administer() -> Self {
        Capability::Administer
    }
}

/// One collection of format-owned documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionSpec {
    /// Collection name. Becomes part of the storage namespace, so it is restricted to
    /// `[a-z0-9_]` — see [`is_ident`].
    pub name: String,
    /// Capability needed to list or fetch documents.
    #[serde(default = "Capability::read")]
    pub read: Capability,
    /// Capability needed to create or update documents.
    #[serde(default = "Capability::manage")]
    pub write: Capability,
    /// Capability needed to delete documents.
    #[serde(default = "Capability::administer")]
    pub delete: Capability,
    /// The document keys that leave the server for a caller with no role at all.
    ///
    /// Only consulted when `read` is [`Capability::Public`], and required there. A
    /// whitelist rather than a list of things to hide, because a field added to a
    /// collection next year must not publish itself by nobody having remembered to
    /// exclude it. `id` is always included, since a row nothing can be keyed by is not a
    /// row anything can render.
    #[serde(default)]
    pub public_fields: Vec<String>,
    /// The fields this collection shows, in the order a grid shows them.
    ///
    /// Declared here rather than in the frontend because **per-column write permission is only
    /// real if the server enforces it**, and the server cannot enforce what the browser made
    /// up. A column also says whether it may be sorted, filtered, grouped or searched, and the
    /// query route refuses to do any of those to a field that did not say so — so a client
    /// cannot turn a list route into a full-table scan.
    ///
    /// Empty means "no grid": a stored results blob or a fork allocation lists nothing.
    #[serde(default)]
    pub columns: Vec<ColumnSpec>,
    /// The order this collection's own documents are in, as fields to compare in turn.
    ///
    /// **What it is for is grouping.** A grid grouped by a reference had its groups ordered
    /// by the *key* — a uuid — so stages came out in whatever order their ids happened to
    /// sort in, differently on every event. The right order is the referenced collection's
    /// own, and which that is belongs to the format: a stage is ordered by its day and the
    /// hour it starts, a class by its name, and nothing outside the format could know either.
    ///
    /// Empty falls back to the label field, so a collection that says nothing still groups by
    /// something a person can read rather than by an id.
    #[serde(default)]
    pub order: Vec<String>,
    /// Other collections whose documents belong to one of these, and the field naming which —
    /// `("start_checks", "competitor_id")`. A change to one of those is a change to the
    /// document it names as far as "recently modified" goes: a late start given at the start
    /// is stored as a start check, and the entry it moved has to rise in the entries' recent
    /// list, which otherwise only hears of writes to the entry itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched_by: Vec<(String, String)>,
}

/// What a column holds, which decides how it is shown and how it is edited.
///
/// A small closed set, like [`Capability`]: a format picks an editor the host already
/// knows how to draw rather than describing one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnKind {
    #[default]
    Text,
    Number,
    /// Seconds, shown as `m:ss` — a race time or a split. Never reformatted by the
    /// reader's clock preference: a duration means the same everywhere.
    Duration,
    /// Seconds past midnight, shown as a time of day and *is* subject to the reader's
    /// 12/24-hour choice.
    Clock,
    /// A calendar day, stored as `2026-11-22` — which sorts as text in date order.
    Date,
    Boolean,
    /// One of `options`.
    Select,
    /// An id pointing at another collection; shown as that document's label field.
    Reference,
    /// **Several** ids pointing at another collection, stored as an array of strings.
    ///
    /// A [`Reference`](ColumnKind::Reference) says which one thing this document belongs to;
    /// this says which set belongs to *it*, from the other end. The case it exists for is a
    /// course and the classes that run it: a course is a set of controls in the terrain and
    /// several classes run the same one, so the list belongs on the course. Writing it the
    /// other way — a course field on each class — needs one such field per round, and the
    /// rounds of a stage race are documents somebody added this morning.
    ///
    /// Shown as the label fields joined, edited as a tick-list of the whole (small) target
    /// collection, and filtered as "the set contains this one".
    References,
    /// An ordered list of short codes, stored as an array of strings.
    ///
    /// A course is the case: a class's controls are a *sequence*, and the order carries as
    /// much meaning as the codes — `31 32 33` and `33 32 31` are two different courses. It
    /// is typed as text (separated by spaces or commas, which is how a course is written on
    /// paper) and kept as an array, so nothing downstream has to parse a string back into a
    /// course.
    List,
}

/// One choice of a [`ColumnKind::Select`] column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnOption {
    pub value: String,
    /// One of the format's own strings.
    pub label: String,
}

/// Where a [`ColumnKind::Reference`] column points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnReference {
    /// A collection this same format declares.
    pub collection: String,
    /// The field of that collection to show instead of the id. Defaults to `name`.
    #[serde(default = "default_label_field")]
    pub label_field: String,
    /// What an id whose document has been removed is called — "deleted category" — so a
    /// row still pointing at one says so rather than showing an id nobody can read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<String>,
    /// What a document with nothing in `label_field` is called — "vacant place" for an
    /// entry nobody holds yet — so the cell names what it is rather than showing its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unnamed: Option<String>,
    /// For [`ColumnKind::References`]: the order of the ids is the field's meaning — a start
    /// row's classes leave one after another in it — so the editor lets it be arranged and
    /// keeps it, rather than putting the set back in the target collection's order.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ordered: bool,
    /// Documents with something in this field are named where they are held and never offered:
    /// the heats a class was divided into are no class to enter somebody in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_with: Option<String>,
}

fn default_label_field() -> String {
    "name".to_owned()
}

/// One field of a collection, as a grid shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnSpec {
    /// The document key. `[a-z0-9_]`, like a collection name.
    pub field: String,
    /// What to call it. One of the format's own strings, so it is translated against the
    /// format's catalogue rather than the application's.
    pub label: String,
    #[serde(default)]
    pub kind: ColumnKind,
    /// Capability needed to change this field, or `None` for a column nobody edits — a
    /// computed place, an elapsed time, an id.
    ///
    /// **This is the access control.** The grid hides an editor the caller may not use,
    /// but that is only the courtesy; the write route checks this again, so a request
    /// made by hand cannot set a field the interface did not offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<Capability>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sortable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filterable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub groupable: bool,
    /// Whether free-text search looks here.
    ///
    /// Opt-in rather than "every text column", because a search that also matches an
    /// internal note or a card number returns rows whose reason for matching is invisible
    /// — the reader sees a name that does not contain what they typed and concludes the
    /// search is broken.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub searchable: bool,
    /// Whether this column keeps its value for the next new record.
    ///
    /// The registration desk: entries arrive in class order, so the class stays put while
    /// the name and the card are typed again. Declared rather than hard-coded, because
    /// which field that is differs by format — a relay keeps the club, a stage race keeps
    /// the day.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sticky: bool,
    /// Whether this column starts hidden, and has to be turned on to be seen.
    ///
    /// For a field that exists and is rarely wanted: a competitor's whole `name` beside the
    /// two halves it is composed from is the same information twice, and a class list does
    /// not want it — but somebody importing from another program does. The reader turns it
    /// on in the column chooser, and their choice outlives this default; "Reset" comes back
    /// here rather than to everything-visible.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default_hidden: bool,
    /// What survives on a narrow screen. `0` is the heading of the card; the rest appear
    /// in ascending order until the width runs out, and what is left goes behind
    /// "Details". Ties are broken by declaration order.
    #[serde(default)]
    pub priority: u8,
    /// Whether the editor offers **what is already in this collection**, and lets a new
    /// one be typed.
    ///
    /// A club is the case: there are twenty of them at a race and they must be spelled the
    /// same way every time, or the results list one club three times — but the list is not
    /// fixed, because the twenty-first turns up on the day. So it is neither free text nor
    /// a `select`, and the options are the column's own distinct values rather than
    /// anything declared: nobody maintains a club list, it maintains itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suggest: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ColumnOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<ColumnReference>,
    /// A count of the documents in *another* collection that point at this one.
    ///
    /// "How many are entered in this class" is the number an organiser looks for on a class
    /// list, and it does not live on the class: it is the size of a set somewhere else.
    /// Computed by the server as a page is answered, so it can be sorted like any other
    /// column — and never stored, because a count written into a document is wrong from the
    /// next entry onwards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_of: Option<ColumnCount>,
    /// A value read off the document a *reference* column on this row points at.
    ///
    /// The entry fee is the case: what somebody owes is a property of the class they
    /// entered, not of them, and copying it onto the entry would be wrong from the moment
    /// the class's price changed — the same reason [`count_of`](Self::count_of) is never
    /// stored. Filled in by the server as a page is answered, so it sorts and filters like
    /// any other column, and refused on the way in so a stale copy cannot be written back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup: Option<ColumnLookup>,
    /// A number the host hands out — one more than the highest among the documents that
    /// share this field's value — when a write arrives without one. Stored, and editable
    /// like any other number; only its absence is filled in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbered_within: Option<String>,
    /// Worked out by the format on every read ([`Format::annotate_rows`](crate::Format::annotate_rows))
    /// rather than stored: never written, and stripped from what comes in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computed: bool,
    /// A value that came from somewhere else — an entry list, the register — and may be
    /// corrected by hand. The first write to change it keeps what it replaced under
    /// [`ORIGINALS_FIELD`], so the grid can say the cell was edited and show what the source
    /// said. A writer that sets that entry itself is speaking for the source (an import), and
    /// nothing is kept for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_original: bool,
    /// Why the column holds what it does and how it is worked out, in the format's words —
    /// for a computed column, shown where its columns are chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// What an empty cell *means*, where empty is an answer rather than a gap: an entry's
    /// rounds left empty is every round, and a blank cell would read as none. In the format's
    /// words, translated by its catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_label: Option<String>,
    /// Shown only while `collection` holds two or more documents: a question about rounds is
    /// no question at all on a race run once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_with_several: Option<String>,
    /// There only while the event's setting is one of these answers, `(key, "sum|relay")`, and
    /// then shown whatever [`default_hidden`](Self::default_hidden) says: a team's columns on a
    /// race without teams are noise, and on one with them the point. Data held stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_setting: Option<(String, String)>,
}

/// The document field holding, per [`ColumnSpec::keeps_original`] column, the value its
/// source gave: `{"person_id": "1234"}`.
pub const ORIGINALS_FIELD: &str = "originals";

/// Which set a [`ColumnSpec::count_of`] column counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnCount {
    /// A collection this same format declares.
    pub collection: String,
    /// The field over there holding this document's id.
    pub field: String,
    /// Count only the documents where this boolean field is `true` — the vacancies in a
    /// class rather than everybody entered in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
}

/// Where a [`ColumnSpec::lookup`] column reads its value from.
///
/// Two fields rather than one, because the case that asked for this has a choice in it: an
/// entry pays the class's full fee or its discounted one, and which of the two is a tick on
/// the entry. Expressed as *one* column with an alternative rather than two columns and a
/// rule in the interface, so the number on the row and the number that sorts are the same
/// number, and the choice is stated once where anybody reading the format can see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnLookup {
    /// The field on *this* document holding the id to follow. Ordinarily a
    /// [`ColumnKind::Reference`] column of the same collection.
    pub via: String,
    /// The collection `via` points into. A collection this same format declares.
    pub collection: String,
    /// The field to read from the document over there.
    pub field: String,
    /// A different field to read instead, when [`when`](Self::when) is true here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternate: Option<String>,
    /// A boolean field on *this* document choosing [`alternate`](Self::alternate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// A boolean field on *this* document that empties the column outright.
    ///
    /// What is left after a fee is paid is nothing owed, and the honest way to say that on
    /// a row is the same blank every other unset cell shows — not a `0`, which reads as a
    /// price of zero and sorts among the prices, and not the amount, which is the question
    /// that was already answered. It also makes the column add up to what is *still* to
    /// collect rather than to what the race charged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blank_when: Option<String>,
}

/// A field an organiser fills in when creating an event on this schema.
///
/// The format declares what it needs; the host renders it, validates the shape and stores
/// the answer on the event. Types are a small closed set rather than free text, so a
/// format cannot ask for an input the UI has no way to draw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigField {
    /// Key the value is stored under in the event's config object.
    pub key: String,
    /// Shown next to the input.
    pub label: String,
    #[serde(default)]
    pub kind: ConfigFieldKind,
    #[serde(default)]
    pub help: Option<String>,
    /// Pre-filled value, as JSON of whatever type `kind` implies.
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub required: bool,
    /// Choices, for [`ConfigFieldKind::Select`].
    #[serde(default)]
    pub options: Vec<ConfigOption>,
    /// Whether this field is **when the event happens**.
    ///
    /// Every format has one and each calls it something of its own — `race_date`,
    /// `start_date` — and something outside the format needs the answer anyway. Marked here
    /// rather than guessed: a list of key names kept elsewhere goes stale silently, the next
    /// format spelling it differently and its races quietly not appearing.
    ///
    /// A series is placed by the day it *starts*, which is the day people travel.
    #[serde(default)]
    pub is_event_date: bool,
    /// Another field's key and the value it must hold for this one to be asked.
    ///
    /// For a question that only exists once another has been answered a particular way — a
    /// last day, which a one-day race does not have. Declared here rather than left to the
    /// dialog, because *which* question depends on which is the format's knowledge, and a
    /// rule kept in the interface would be a second place to remember it.
    ///
    /// A field that is not shown keeps its default, so nothing downstream has to cope with
    /// the absence of an answer nobody was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_when: Option<(String, serde_json::Value)>,
    /// Asked on the card of the answer [`shown_when`](ConfigField::shown_when) names — behind
    /// its "Settings" button, in a dialog — rather than in the list: a question that belongs
    /// to one choice is found where that choice is. Saved with the rest of the page.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_card: bool,
    /// Said differently while the **event's** config answers `value` for `key` — a question
    /// about cards that, where cards are not tied to runners, is a question about people. Only
    /// the words change; the answers stored are the same. See [`ConfigField::worded_when`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reworded: Option<Rewording>,
    /// Left blank, the event is given a random number here when it is created — a draw
    /// seed, which nobody should have to invent and which must still be on record so the
    /// draw can be repeated. Only meaningful for [`ConfigFieldKind::Number`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
    /// Asked behind "Advanced settings" rather than among the questions everybody answers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub advanced: bool,
    /// Asked when the event is created and handed to `Format::starting_documents`, but not
    /// stored and not a setting: what it seeds lives in documents afterwards (the date of the
    /// first round, say).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub creation_only: bool,
    /// For a [`ConfigFieldKind::Columns`] question, the grids and their columns — filled in by
    /// the host from the format's collections, never declared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grids: Vec<GridColumns>,
    /// Which of the schema's [`EventSchema::steps`] asks it. Empty: the last one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub step: String,
    /// The competition's answer is **the default of every round's own**: a round may answer
    /// differently, on its own document under the same key, and one that says nothing follows
    /// the competition (`multiday::stage::option`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_stage: bool,
}

/// One step of setting an event up: the questions about one thing, in the order a person
/// thinks of them. The create screen's steps and the settings pages are both these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingStep {
    pub id: String,
    pub label: String,
    /// What the step asks, said as a question.
    pub question: String,
}

/// One sentence of what the event will do, `{key}` standing for the answer of that setting in
/// the words of its options' [`phrase`](ConfigOption::phrase). Left out unless every
/// `when` setting holds one of its values. The key `@stages` is how many rounds there are:
/// `one` or `several`; `@qualification` is `true` where one of them is a qualification. Both may
/// be named by [`ConfigField::shown_when`] as well.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryLine {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<(String, Vec<String>)>,
}

impl SummaryLine {
    pub fn new(text: &str) -> Self {
        Self { text: text.to_owned(), when: Vec::new() }
    }

    /// Only while `key` is one of `values`.
    pub fn when(mut self, key: &str, values: &[&str]) -> Self {
        self.when.push((key.to_owned(), values.iter().map(|v| (*v).to_owned()).collect()));
        self
    }
}

/// Another wording of a [`ConfigField`] — see [`ConfigField::reworded`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rewording {
    /// The event setting, and the answer to it, under which these words are used.
    pub key: String,
    pub value: String,
    pub label: String,
    /// The cards, by the same values as the field's own.
    pub options: Vec<ConfigOption>,
}

/// One choice in a select field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigOption {
    pub value: String,
    pub label: String,
    /// What choosing it does, in the format's words. A question whose options say this is
    /// asked as cards, one per option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The answer as part of a sentence ([`SummaryLine`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase: Option<String>,
}

/// What kind of input a [`ConfigField`] needs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFieldKind {
    #[default]
    Text,
    Number,
    Boolean,
    /// Time of day, `hh:mm` or `hh:mm:ss`.
    Time,
    Date,
    Select,
    /// Which of the host's competitor registers the event uses: a list of source names, the
    /// options filled in by the host. Absent means every one; an empty list, none.
    Registers,
    /// How the event's grids show their columns: `{collection: {field: state}}`, a
    /// [`ColumnState`] per column that differs from the format's own. The grids offered are the
    /// field's `options` (value: collection, label: what to call it); the host fills in their
    /// columns as [`ConfigField::grids`].
    Columns,
}

/// What a [`ConfigFieldKind::Columns`] answer says of one column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnState {
    /// In the grid and shown.
    Shown,
    /// In the grid, hidden until somebody shows it.
    Hidden,
    /// Not there at all: not in the grid, its column picker, its filters or its form. The data
    /// it holds stays, and comes back with it.
    Off,
}

/// One grid a [`ConfigFieldKind::Columns`] question is about, as the host describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridColumns {
    pub collection: String,
    pub label: String,
    pub columns: Vec<GridColumn>,
}

/// One column of such a grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridColumn {
    pub field: String,
    pub label: String,
    /// The format's own answer: hidden until shown.
    pub default_hidden: bool,
    /// Always there: the column a row is known by.
    pub locked: bool,
    /// Nobody types in it.
    #[serde(default)]
    pub readonly: bool,
    /// steel works it out — from the row, another collection or the card reads.
    #[serde(default)]
    pub computed: bool,
    /// Why and how, where the format says ([`ColumnSpec::about`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

/// The key in a grid's `Columns` answer holding its column order — not a field name, which
/// can never start with `@`.
pub const ORDER_KEY: &str = "@order";

/// Whether a setting's answer is one of `values`, written `a|b`. A yes or no is `true` or `false`.
pub fn answers(config: Option<&serde_json::Value>, key: &str, values: &str) -> bool {
    config.and_then(|c| c.get(key)).is_some_and(|held| {
        let held = match held {
            serde_json::Value::String(text) => text.trim().to_owned(),
            other => other.to_string(),
        };
        values.split('|').any(|value| value == held)
    })
}

/// The collections with the columns this event's settings ask for ([`ColumnSpec::for_setting`]).
/// Before [`apply_columns`], so that what the organiser said of a column still holds.
pub fn apply_setting_columns(collections: &mut [CollectionSpec], config: Option<&serde_json::Value>) {
    for collection in collections {
        collection.columns.retain(|c| c.for_setting.as_ref().is_none_or(|(key, values)| answers(config, key, values)));
        for column in collection.columns.iter_mut().filter(|c| c.for_setting.is_some()) {
            column.default_hidden = false;
        }
    }
}

/// The collections as an event with this `Columns` answer has them: columns that are off taken
/// out, the others shown or hidden as it says. A locked (sticky) column is never taken out.
pub fn apply_columns(collections: &mut [CollectionSpec], answer: Option<&serde_json::Value>) {
    let Some(by_grid) = answer.and_then(serde_json::Value::as_object) else { return };
    for collection in collections {
        let Some(states) = by_grid.get(&collection.name).and_then(serde_json::Value::as_object) else {
            continue;
        };
        let state = |field: &str| {
            states.get(field).and_then(|s| serde_json::from_value::<ColumnState>(s.clone()).ok())
        };
        collection.columns.retain(|c| c.sticky || state(&c.field) != Some(ColumnState::Off));
        // The event's order: the columns it names first, as it names them; the rest after, in
        // the format's.
        if let Some(order) = states.get(ORDER_KEY).and_then(serde_json::Value::as_array) {
            let rank = |field: &str| {
                order.iter().position(|o| o.as_str() == Some(field)).unwrap_or(usize::MAX)
            };
            collection.columns.sort_by_key(|c| rank(&c.field));
        }
        for column in &mut collection.columns {
            match state(&column.field) {
                Some(ColumnState::Shown) => column.default_hidden = false,
                Some(ColumnState::Hidden) if !column.sticky => column.default_hidden = true,
                _ => {}
            }
        }
    }
}

/// The grids of a `Columns` question, from the collections the format declares.
pub fn grids_of(field: &ConfigField, collections: &[CollectionSpec]) -> Vec<GridColumns> {
    field
        .options
        .iter()
        .filter_map(|option| {
            let collection = collections.iter().find(|c| c.name == option.value)?;
            Some(GridColumns {
                collection: option.value.clone(),
                label: option.label.clone(),
                columns: collection
                    .columns
                    .iter()
                    .map(|c| GridColumn {
                        field: c.field.clone(),
                        label: c.label.clone(),
                        default_hidden: c.default_hidden,
                        locked: c.sticky,
                        readonly: c.edit.is_none(),
                        computed: c.computed || c.count_of.is_some() || c.lookup.is_some(),
                        about: c.about.clone(),
                    })
                    .collect(),
            })
        })
        .collect()
}

/// A facility the host provides that a format asks to be given.
///
/// The inverse of a format function: the host supplies code the format renders. Some jobs are
/// the same for every format — reading a Purple Pen or OCAD course file is one job whether the
/// event is a single race, a relay or a qualification — and four formats carrying their own XML
/// reader would be four subtly different readers. A format asks, and says which of *its* fields
/// the result lands in.
///
/// A format that does not ask does not get it: a relay class runs forked variants per leg rather
/// than one flat control list, so the relay declares no importer and the UI offers none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostFeature {
    /// Import classes and their courses from an IOF XML course file.
    CategoryImport(CategoryImportSpec),
}

impl HostFeature {
    /// The collection the feature writes into.
    pub fn collection(&self) -> &str {
        match self {
            HostFeature::CategoryImport(spec) => &spec.collection,
        }
    }

    /// The wire name, which is also the URL segment the feature is served under.
    pub fn kind(&self) -> &'static str {
        match self {
            HostFeature::CategoryImport(_) => "category_import",
        }
    }
}

/// Where an imported class lands, and who may import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryImportSpec {
    /// The collection holding classes. Must be one the format declares.
    #[serde(default = "default_categories")]
    pub collection: String,
    /// Capability needed to run an import. Checked *in addition to* the collection's own
    /// write policy, so a format can make importing stricter than hand entry but never
    /// looser.
    #[serde(default = "Capability::manage")]
    pub capability: Capability,
    #[serde(default)]
    pub fields: CategoryFieldMap,
    /// Where the courses go when they are documents of their own, one per course per stage,
    /// rather than fields of each class. Present, an import is for one stage: the classes are
    /// only created (by name) and the courses are written to this collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub courses: Option<CourseFieldMap>,
}

/// Which field of a format's course document holds which part of an imported course, for a
/// format whose courses name their classes ([`CategoryImportSpec::courses`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseFieldMap {
    pub collection: String,
    /// The stage a course belongs to; an import writes one stage's courses.
    pub stage: String,
    /// The ids of the classes that run the course.
    pub classes: String,
    /// The control codes, without the start.
    pub controls: String,
    /// The course's name in the file, which is what a re-import matches it on.
    pub name: String,
    /// The number the course goes by in its stage, taken from a file whose course names are
    /// numbers when it is free.
    #[serde(default)]
    pub number: Option<String>,
    #[serde(default)]
    pub length_metres: Option<String>,
    #[serde(default)]
    pub climb_metres: Option<String>,
    /// The course's id in the file (`Course/Id`), where the file gives one.
    #[serde(default)]
    pub iof_id: Option<String>,
    /// Where the course begins and ends on the map, by the file's codes. Not controls: nobody is
    /// owed them.
    #[serde(default)]
    pub map_start: Option<String>,
    #[serde(default)]
    pub map_finish: Option<String>,
    /// The collection holding a stage's control positions, one document a stage: `controls`, a
    /// list of `{code, kind, x, y}` in metres.
    #[serde(default)]
    pub positions: Option<String>,
}

fn default_categories() -> String {
    "categories".to_owned()
}

/// Which field of a format's class document holds which part of a course.
///
/// The only thing the importer knows about the format's data shape. Everything else in the
/// document is the format's business and is left untouched on update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryFieldMap {
    /// Field holding the class name. Also what an existing class is matched on.
    pub name: String,
    /// Field holding the ordered control codes.
    pub controls: String,
    /// Field holding the course name, when the format stores one.
    #[serde(default)]
    pub course: Option<String>,
    #[serde(default)]
    pub length_metres: Option<String>,
    #[serde(default)]
    pub climb_metres: Option<String>,
    /// Whether the head of that control list is the **start box** rather than a control.
    ///
    /// An IOF course file lists the start first, which is what a format arranging its start
    /// list from it should store — orienteering groups classes by the box they leave from. A
    /// format with no such thing needs the code taken *off* on the way in, or every imported
    /// class owes a control at a box the runner punches to start the clock; mikrosprint is that
    /// kind (see its `rounds` module).
    ///
    /// Only removed when the file actually **marked** a start: a file that marked none has a
    /// real control at the head, and dropping it is the same bug with the opposite sign.
    #[serde(default = "yes")]
    pub start_leads_the_controls: bool,
    /// Field holding the other names a class went by in course files — written when somebody
    /// puts a class of a file onto one of another name, and matched on by the next import,
    /// so that choice is made once. Absent, nothing is remembered.
    #[serde(default)]
    pub file_names: Option<String>,
}

/// The default for a flag that has been true since before it was a flag.
fn yes() -> bool {
    true
}

impl Default for CategoryFieldMap {
    fn default() -> Self {
        Self {
            name: "name".to_owned(),
            controls: "controls".to_owned(),
            course: Some("course".to_owned()),
            length_metres: Some("length_metres".to_owned()),
            climb_metres: Some("climb_metres".to_owned()),
            start_leads_the_controls: true,
            file_names: None,
        }
    }
}

/// The access an event gets automatically from the club that organises it.
///
/// Without it, creating an event leaves the creator alone on it and colleagues are added late,
/// by whoever remembers. A format knows how its events are usually run, so it declares the
/// default once.
///
/// **The host no longer reads this at creation**: naming an organisation seats every member as
/// an owner, by one host-wide rule (`events_http::seat_the_organising_club`, which explains why
/// that is blunt on purpose). This stays because a format still declares what it *would* like,
/// the create-event screen shows it, and a real role mapping will read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultOrgGrant {
    /// The organisation role a person needs before the grant reaches them.
    pub min_org_role: OrgRole,
    /// The event role they get.
    pub event_role: Role,
}

/// One step of running an event, as the host should offer it.
///
/// A stage is a *place in the format's UI*, not a permission or a piece of data — the
/// collection is optional and only there so the host can show a count beside the label
/// without knowing what the format keeps in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageSpec {
    /// The format UI's own section id, and the last segment of the stage's URL.
    pub id: String,
    /// What to call it. One of the format's own strings, so it is translated against the
    /// format's catalogue rather than the application's.
    pub label: String,
    /// The collection whose size is worth showing next to the label, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// The heading this stage belongs under, if the format wants its stages grouped.
    ///
    /// One of the format's own strings: a dozen flat links is a list to read, the same dozen
    /// under "Setup", "Entries" and "Results" is a shape you recognise, and how a race divides
    /// is the format's knowledge — a relay and a multi-day event divide it differently.
    ///
    /// Stages show in declaration order and a group is the *run* of stages naming it, so naming
    /// one twice with something in between makes two headings with the same name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Whether a card read can be filed under this stage.
    ///
    /// The rounds and nothing else: a mikrosprint's qualification and final are places a card
    /// read belongs, its class setup and entry desk are not. Declared rather than guessed —
    /// without it the bar offered "where card reads go: classes", which nobody meant to ask. A
    /// format declaring none gets every stage offered, as before this existed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub receives_readouts: bool,
    /// Where the rounds under this stage come from, when they are **rows rather than
    /// declarations**.
    ///
    /// The rounds are the rows of this collection, in `day` order, and the picker in the bar
    /// lists those instead of this stage itself; their ids are what a read is stamped with.
    /// Why a format would have rounds it cannot name in its own source, and what else that
    /// changes, is in `docs/READING_A_CARD.md`.
    ///
    /// Only meaningful together with [`receives_readouts`](StageSpec::receives_readouts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds_from: Option<String>,
    /// Whether this stage is one the public results page offers.
    ///
    /// Results and the start list are what a race hands out; the entry desk is not. Per stage
    /// rather than inferred from a name — a relay publishes legs, a multi-day event publishes
    /// an overall that exists nowhere else. A public stage still shows nothing an anonymous
    /// caller cannot read: the collections and functions behind it must be published in their
    /// own right.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub public: bool,
    /// Show this stage only while some document says so: collection, field, value.
    ///
    /// **A screen for a thing that is not happening is a screen that has to be understood
    /// before it can be ignored.** A chase's start times are a page of a stage race whose
    /// last round is run as a chase, and a nonsense on every other event — but which one it
    /// is cannot be known until somebody has said so on a round, so it cannot be a property
    /// of the format the way `public` is.
    ///
    /// Evaluated per event where the manifest is served, which is a per-event route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_when: Option<(String, String, String)>,
    /// Hide this stage while the event's own config answers `value` for `key`.
    ///
    /// The companion to [`shown_when`](StageSpec::shown_when), for the condition that is a
    /// decision rather than a document: an overall page means nothing on a competition whose
    /// answer to "is there an overall" was *none*. Hidden-when rather than shown-when because
    /// the ordinary case is showing it, and an event stored before the setting existed has no
    /// answer at all — which must not read as "no".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_when_setting: Option<(String, String)>,
    /// Show this stage **only** while the event's own config answers `value` for `key` — the
    /// opposite default to [`hidden_when_setting`](StageSpec::hidden_when_setting), for a page
    /// that belongs to an answer most events never give. An event stored before the setting
    /// existed has none, and does not get the page: a team competition's Teams page did not
    /// appear on every race made before teams were a thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_when_setting: Option<(String, String)>,
    /// A field that, true or filled in, keeps a document out of [`collection`](StageSpec::collection)'s
    /// count: an entry list's vacancies are rows of it, and not entries anybody made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncounted_when: Option<String>,
    /// Counts only the documents whose `field` holds one of these values: the start checks
    /// that say *started*, not the ones that say *did not start*.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted_when: Option<(String, Vec<String>)>,
    /// Counts only the documents of the round being run, named by this field — the event's
    /// active stage, or its first before anybody chose, as the reader at the start takes it.
    /// A five-day series' start checks are five rounds of them, and the rail is about today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted_in_round: Option<String>,
    /// Shows the event's card reads as this stage's count in the rail, the way
    /// [`collection`](StageSpec::collection) shows its documents: reads are the host's, not
    /// a collection of the format's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub counts_readouts: bool,
}

/// A condition the format wants checked before the event is considered ready.
///
/// Evaluated against the documents actually stored, and shown on the event overview — the
/// page an organiser lands on — rather than inside the format's own screens, where it
/// would only be seen by someone who already knew to look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessCheck {
    /// Stable id within the format, so a client can key on it.
    pub id: String,
    /// The collection to inspect. Must be one the format declares.
    pub collection: String,
    #[serde(default)]
    pub condition: CheckCondition,
    #[serde(default)]
    pub severity: CheckSeverity,
    /// The sentence to show, in English. Also the catalogue key a translation is looked up
    /// under, so it travels untranslated and is rendered by the client.
    pub message: String,
    /// Label for the link into the format's screens.
    #[serde(default)]
    pub action_label: Option<String>,
    /// The fields [`CheckCondition::NothingFilledIn`] looks at. Ignored by the others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// Not asked while the event's config answers `value` for `key` — a warning about the
    /// start list where the competition has no start times, say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_when_setting: Option<(String, String)>,
    /// Not asked while the event's config has *any* value for this key — a warning about rounds
    /// with no zero time, where an event-wide zero time is what they fall back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_when_setting_filled: Option<String>,
}

/// When a [`ReadinessCheck`] fires.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckCondition {
    /// Fires while the collection holds nothing — "no classes imported yet".
    #[default]
    Empty,
    /// Fires while it holds anything — "entries are still open".
    NonEmpty,
    /// Fires when some document has **none** of [`ReadinessCheck::fields`] filled in.
    ///
    /// For the state that is not "nothing here yet" but "here and not finished": a class with
    /// a name and no course, which is what an entry list imports and which refuses every card
    /// read long after the import looked like it worked.
    ///
    /// Filled in means present and not null, an empty string or an empty array. Several fields
    /// because one fact can be recorded in more than one place — a mikrosprint class carries a
    /// course per round *or* one for both — so the check is "no course anywhere".
    ///
    /// **This one reads the documents** where the others count them: affordable for a class
    /// list, not for an entry list, so it sits on the check next to the collection it names
    /// rather than being something every check silently does.
    NothingFilledIn,
}

/// How much a fired check matters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckSeverity {
    Info,
    #[default]
    Warning,
    /// The event cannot be run until this is dealt with.
    Blocking,
}

/// A callable pure function the format exposes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionSpec {
    /// Function name, as the route names it. Called with a single argument the host
    /// assembles.
    pub name: String,
    /// Capability needed to invoke it.
    #[serde(default = "Capability::manage")]
    pub capability: Capability,
    /// Human-readable description, shown in the UI.
    #[serde(default)]
    pub description: Option<String>,
    /// The keys that survive in what this function returns to a caller with no role.
    ///
    /// Only consulted when `capability` is [`Capability::Public`], and required there.
    /// Applied at **every depth** of the returned JSON rather than to its top level: a
    /// results function returns classes containing rows containing splits, and a filter
    /// that only looked at the outermost object would hand back whole competitor documents
    /// one level down. So the list names every key the public output uses, structural ones
    /// included, and anything else is dropped on the way out.
    #[serde(default)]
    pub public_fields: Vec<String>,
    /// Its answer depends on more than the event's data — the time it was asked, say — so the
    /// host must not hand one caller's answer to the next. Without it a `Read` or `Public`
    /// function is answered once per change of the event (`steel_event::snapshot`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub volatile: bool,
    /// The host hands it the register's club names as `register_clubs` in its input — club id
    /// to the name OE writes (`SDS Salgótarjáni Dornyay SE`) — or an empty object where the
    /// machine holds no register.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub register_clubs: bool,
    /// Its answer's `readout` is a card read it made up, and the host sends it as well as the
    /// raw memory a station would read off that card (`memory`), so the page reads it the way
    /// it reads a real one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card_memory: bool,
    /// Its answer is a board — classes, and rows that each name theirs — which a large one of
    /// may be handed out a class at a time (`crate::board`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_class: bool,
}

/// A format of event, as an organiser picks it when creating one.
///
/// A format crate may offer several — a single race and a chasing-start race are different
/// schemas of the same code — which is why this is a list rather than a property of the
/// format itself. Choosing one at event creation is what binds an event to the code that
/// understands it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSchema {
    /// Stable id, unique within the format.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// What the organiser is asked when creating an event on this schema.
    #[serde(default)]
    pub config: Vec<ConfigField>,
    /// Whether the create-event form offers it. Events already on a schema keep working
    /// whatever this says, and the API still creates them.
    #[serde(default)]
    pub offer: SchemaOffer,
    /// The steps its questions are asked in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<SettingStep>,
    /// What an event on it will do, in sentences made of its answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary: Vec<SummaryLine>,
    /// What each answer of its rules question sets the others to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_sets: Option<RuleSets>,
}

/// The rulebooks an event can be run under: `key` is the setting that names one, and each of its
/// answers may carry the settings that rulebook asks for — over the template's, under whatever
/// the organiser sets by hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleSets {
    pub key: String,
    pub sets: std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
}

/// What changing an event's settings would do to what the event already holds.
///
/// A settings change never writes a document — the data stays, and changing back shows it again
/// — but it can change what that data *means*: a time printed differently, a round on another
/// day. The settings page lists these and asks before saving.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingConsequence {
    /// The config key whose change has this consequence.
    pub key: String,
    /// The sentence, in English; also its catalogue key, translated by the client.
    pub message: String,
    /// Values for the message's placeholders.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub values: serde_json::Map<String, serde_json::Value>,
}

/// One round of an event as its public page lists it: what it is called, the day it is run and
/// the hour it starts — `Format::rounds`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundInfo {
    pub id: String,
    pub name: String,
    /// Its name in a link (`?round=kozeptav`), where the format makes one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub slug: String,
    /// `YYYY-MM-DD`, when it can be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// `HH:MM`, when it can be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
}

/// Where an event's days are read from: a collection of rounds and the date field on each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventDaysFrom {
    pub collection: &'static str,
    pub field: &'static str,
}

/// How the create-event form treats a schema.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchemaOffer {
    #[default]
    Offered,
    /// Listed, marked as not finished, and not selectable.
    WorkInProgress,
    /// Not listed.
    Hidden,
}

impl EventSchema {
    /// Validates an organiser's answers against the declared fields and normalises them
    /// into the object stored on the event.
    ///
    /// Unknown keys are dropped rather than rejected: what a schema stores is what it
    /// declares, so a stale form or a hand-written request cannot smuggle extra state into
    /// an event document. Missing optional answers fall back to the field's `default`, and
    /// are simply absent when there is none.
    pub fn coerce_config(
        &self,
        input: &serde_json::Value,
    ) -> Result<serde_json::Map<String, serde_json::Value>> {
        let given = match input {
            serde_json::Value::Null => serde_json::Map::new(),
            serde_json::Value::Object(map) => map.clone(),
            _ => bail!("event configuration must be an object"),
        };

        let mut out = serde_json::Map::new();
        for field in &self.config {
            let raw = given
                .get(&field.key)
                .cloned()
                .filter(|v| !is_blank(v))
                .or_else(|| field.default.clone())
                .or_else(|| field.generated.then(|| serde_json::json!(random_seed())))
                .unwrap_or(serde_json::Value::Null);

            // An empty list or set is an answer, not a blank to default: no register ticked is
            // none; no column choices is every column as the format has it — what "Reset all"
            // leaves.
            if given.contains_key(&field.key) && is_blank(given.get(&field.key).unwrap_or(&serde_json::Value::Null)) {
                match field.kind {
                    ConfigFieldKind::Registers => {
                        out.insert(field.key.clone(), serde_json::json!([]));
                        continue;
                    }
                    ConfigFieldKind::Columns => {
                        out.insert(field.key.clone(), serde_json::json!({}));
                        continue;
                    }
                    _ => {}
                }
            }
            let value = coerce_field(field, raw)?;
            if value.is_null() {
                if field.required {
                    bail!("{} is required", field.label);
                }
                continue;
            }
            out.insert(field.key.clone(), value);
        }
        Ok(out)
    }
}

/// A six-digit number nobody chose, for a [`ConfigField::generated`] field.
///
/// `RandomState` is keyed from the operating system's randomness, which is plenty for a draw
/// seed and spares this crate a dependency.
fn random_seed() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    100_000 + (hasher.finish() % 900_000) as i64
}

fn is_blank(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Null => true,
        serde_json::Value::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

/// Coerces one answer to the type its field declares, or `Null` when there is no answer.
///
/// Accepting a numeric string for a number (and `"true"` for a boolean) is deliberate:
/// HTML inputs hand back strings, and rejecting them would push the same conversion into
/// every UI that talks to this API.
fn coerce_field(field: &ConfigField, raw: serde_json::Value) -> Result<serde_json::Value> {
    use serde_json::Value;
    if is_blank(&raw) {
        return Ok(Value::Null);
    }
    let label = &field.label;
    match field.kind {
        ConfigFieldKind::Number => match &raw {
            Value::Number(_) => Ok(raw),
            Value::String(s) => s
                .trim()
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .ok_or_else(|| anyhow::anyhow!("{label} must be a number")),
            _ => bail!("{label} must be a number"),
        },
        ConfigFieldKind::Boolean => match &raw {
            Value::Bool(_) => Ok(raw),
            Value::String(s) => match s.trim() {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => bail!("{label} must be true or false"),
            },
            _ => bail!("{label} must be true or false"),
        },
        ConfigFieldKind::Select => {
            let s = as_text(&raw, label)?;
            if !field.options.iter().any(|o| o.value == s) {
                bail!("{label} must be one of the offered choices");
            }
            Ok(Value::String(s))
        }
        ConfigFieldKind::Time => {
            let s = as_text(&raw, label)?;
            if !is_clock_time(&s) {
                bail!("{label} must be a time of day, such as 10:00");
            }
            Ok(Value::String(s))
        }
        ConfigFieldKind::Date => {
            let s = as_text(&raw, label)?;
            if !is_iso_date(&s) {
                bail!("{label} must be a date, such as 2026-08-15");
            }
            Ok(Value::String(s))
        }
        ConfigFieldKind::Text => Ok(Value::String(as_text(&raw, label)?)),
        ConfigFieldKind::Columns => {
            let parsed = match &raw {
                Value::String(text) => serde_json::from_str::<Value>(text)
                    .map_err(|_| anyhow::anyhow!("{label} must be a set of column choices"))?,
                other => other.clone(),
            };
            let Some(grids) = parsed.as_object() else { bail!("{label} must be a set of column choices") };
            let mut out = serde_json::Map::new();
            for (collection, states) in grids {
                if !field.options.iter().any(|o| &o.value == collection) {
                    bail!("{label}: {collection} is not one of its grids");
                }
                let Some(states) = states.as_object() else { bail!("{label}: {collection} must list columns") };
                let mut kept = serde_json::Map::new();
                for (column, state) in states {
                    if column == ORDER_KEY {
                        let Some(order) = state.as_array().filter(|o| o.iter().all(Value::is_string)) else {
                            bail!("{label}: the order of {collection} must be a list of columns");
                        };
                        if !order.is_empty() {
                            kept.insert(column.clone(), Value::Array(order.clone()));
                        }
                        continue;
                    }
                    serde_json::from_value::<ColumnState>(state.clone())
                        .map_err(|_| anyhow::anyhow!("{label}: {column} must be shown, hidden or off"))?;
                    kept.insert(column.clone(), state.clone());
                }
                if !kept.is_empty() {
                    out.insert(collection.clone(), Value::Object(kept));
                }
            }
            Ok(Value::Object(out))
        }
        ConfigFieldKind::Registers => {
            let items: Vec<String> = match &raw {
                Value::Array(items) => items.iter().map(|v| as_text(v, label)).collect::<Result<_>>()?,
                other => as_text(other, label)?.split(',').map(str::to_owned).collect(),
            };
            let mut out: Vec<String> = Vec::new();
            for item in items.into_iter().map(|i| i.trim().to_owned()).filter(|i| !i.is_empty()) {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
            Ok(serde_json::json!(out))
        }
    }
}

fn as_text(v: &serde_json::Value, label: &str) -> Result<String> {
    match v {
        serde_json::Value::String(s) => Ok(s.trim().to_owned()),
        serde_json::Value::Number(n) => Ok(n.to_string()),
        serde_json::Value::Bool(b) => Ok(b.to_string()),
        _ => bail!("{label} must be text"),
    }
}

/// `hh:mm` or `hh:mm:ss`, in range.
fn is_clock_time(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return false;
    }
    let bounds = [24, 60, 60];
    parts
        .iter()
        .enumerate()
        .all(|(i, part)| part.len() == 2 && part.parse::<u32>().is_ok_and(|n| n < bounds[i]))
}

/// `YYYY-MM-DD`, loosely: the calendar is the caller's problem, the shape is ours.
fn is_iso_date(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return false;
    }
    let widths = [4, 2, 2];
    let maxima = [9999, 12, 31];
    parts.iter().enumerate().all(|(i, part)| {
        part.len() == widths[i] && part.parse::<u32>().is_ok_and(|n| n >= 1 && n <= maxima[i])
    })
}

// ---- builders ---------------------------------------------------------------
//
// A format's declaration is a page of nested structs, and written as struct literals it is
// a page of `..Default::default()` in which the two fields that matter are hard to find.
// These make it read as what it is: a list of columns, each saying the handful of things
// that are true about it.

impl CollectionSpec {
    /// A collection at the conservative defaults: any role reads, a manager writes, an
    /// owner deletes.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            read: Capability::Read,
            write: Capability::Manage,
            delete: Capability::Administer,
            public_fields: Vec::new(),
            columns: Vec::new(),
            order: Vec::new(),
            touched_by: Vec::new(),
        }
    }

    pub fn read(mut self, capability: Capability) -> Self {
        self.read = capability;
        self
    }

    /// See [`CollectionSpec::touched_by`].
    pub fn touched_by(mut self, collection: &str, field: &str) -> Self {
        self.touched_by.push((collection.to_owned(), field.to_owned()));
        self
    }

    pub fn write(mut self, capability: Capability) -> Self {
        self.write = capability;
        self
    }

    pub fn delete(mut self, capability: Capability) -> Self {
        self.delete = capability;
        self
    }

    pub fn public_fields(mut self, fields: &[&str]) -> Self {
        self.public_fields = fields.iter().map(|f| (*f).to_owned()).collect();
        self
    }

    pub fn columns(mut self, columns: Vec<ColumnSpec>) -> Self {
        self.columns = columns;
        self
    }

    /// The order this collection's documents are in. See [`CollectionSpec::order`].
    pub fn order<const N: usize>(mut self, fields: [&str; N]) -> Self {
        self.order = fields.iter().map(|f| (*f).to_owned()).collect();
        self
    }
}

impl ColumnSpec {
    /// A plain text column nobody may edit and nothing may sort by.
    pub fn new(field: &str, label: &str) -> Self {
        Self {
            field: field.to_owned(),
            label: label.to_owned(),
            kind: ColumnKind::Text,
            edit: None,
            sortable: false,
            filterable: false,
            groupable: false,
            searchable: false,
            sticky: false,
            default_hidden: false,
            priority: 0,
            suggest: false,
            options: Vec::new(),
            reference: None,
            count_of: None,
            lookup: None,
            numbered_within: None,
            computed: false,
            keeps_original: false,
            about: None,
            empty_label: None,
            only_with_several: None,
            for_setting: None,
        }
    }

    /// What an empty cell means — see [`ColumnSpec::empty_label`].
    pub fn empty_label(mut self, label: &str) -> Self {
        self.empty_label = Some(label.to_owned());
        self
    }

    /// Shown only with two or more documents in `collection` — see
    /// [`ColumnSpec::for_setting`].
    pub fn for_setting(mut self, key: &str, values: &str) -> Self {
        self.for_setting = Some((key.to_owned(), values.to_owned()));
        self
    }

    /// [`ColumnSpec::only_with_several`].
    pub fn only_with_several(mut self, collection: &str) -> Self {
        self.only_with_several = Some(collection.to_owned());
        self
    }

    pub fn kind(mut self, kind: ColumnKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn edit(mut self, capability: Capability) -> Self {
        self.edit = Some(capability);
        self
    }

    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }

    pub fn filterable(mut self) -> Self {
        self.filterable = true;
        self
    }

    pub fn groupable(mut self) -> Self {
        self.groupable = true;
        self
    }

    pub fn searchable(mut self) -> Self {
        self.searchable = true;
        self
    }

    /// Numbered from 1 among the documents with the same `group` field, by the host, when a
    /// write leaves it out. See [`numbered_within`](Self::numbered_within).
    pub fn numbered_within(mut self, group: &str) -> Self {
        self.kind = ColumnKind::Number;
        self.numbered_within = Some(group.to_owned());
        self
    }

    /// See [`ColumnSpec::computed`].
    /// What the column is and how it is worked out. See [`ColumnSpec::about`].
    pub fn about(mut self, about: &str) -> Self {
        self.about = Some(about.to_owned());
        self
    }

    pub fn computed(mut self) -> Self {
        self.computed = true;
        self
    }

    /// See [`ColumnSpec::keeps_original`].
    pub fn keeps_original(mut self) -> Self {
        self.keeps_original = true;
        self
    }

    pub fn sticky(mut self) -> Self {
        self.sticky = true;
        self
    }

    pub fn default_hidden(mut self) -> Self {
        self.default_hidden = true;
        self
    }

    pub fn priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }

    pub fn suggest(mut self) -> Self {
        self.suggest = true;
        self
    }

    /// A select column and its choices, as `(value, label)`.
    pub fn options(mut self, options: &[(&str, &str)]) -> Self {
        self.kind = ColumnKind::Select;
        self.options = options
            .iter()
            .map(|(value, label)| ColumnOption {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
            })
            .collect();
        self
    }

    /// A reference column, shown as `label_field` of the document it points at.
    pub fn reference(mut self, collection: &str, label_field: &str) -> Self {
        self.kind = ColumnKind::Reference;
        self.reference = Some(ColumnReference {
            collection: collection.to_owned(),
            label_field: label_field.to_owned(),
            gone: None,
            unnamed: None,
            ordered: false,
            not_with: None,
        });
        self
    }

    /// What a reference to a removed document reads as — see [`ColumnReference::gone`].
    pub fn gone(mut self, text: &str) -> Self {
        if let Some(reference) = self.reference.as_mut() {
            reference.gone = Some(text.to_owned());
        }
        self
    }

    /// Not offered with something in `field` — see [`ColumnReference::not_with`].
    pub fn not_with(mut self, field: &str) -> Self {
        if let Some(reference) = self.reference.as_mut() {
            reference.not_with = Some(field.to_owned());
        }
        self
    }

    /// What a referenced document with an empty label reads as — see
    /// [`ColumnReference::unnamed`].
    pub fn unnamed(mut self, text: &str) -> Self {
        if let Some(reference) = self.reference.as_mut() {
            reference.unnamed = Some(text.to_owned());
        }
        self
    }

    /// The references' order is kept and arranged by hand — see [`ColumnReference::ordered`].
    pub fn ordered(mut self) -> Self {
        if let Some(reference) = self.reference.as_mut() {
            reference.ordered = true;
        }
        self
    }

    /// A count of the documents in `collection` whose `field` holds this document's id.
    /// An ordered list of short codes — see [`ColumnKind::List`].
    /// Several ids from `collection`, each shown as that document's `label_field`.
    pub fn references(mut self, collection: &str, label_field: &str) -> Self {
        self.kind = ColumnKind::References;
        self.reference =
            Some(ColumnReference {
                collection: collection.to_owned(),
                label_field: label_field.to_owned(),
                gone: None,
                unnamed: None,
                ordered: false,
                not_with: None,
            });
        self
    }

    pub fn list(mut self) -> Self {
        self.kind = ColumnKind::List;
        self
    }

    pub fn count_of(mut self, collection: &str, field: &str) -> Self {
        self.kind = ColumnKind::Number;
        self.count_of = Some(ColumnCount {
            collection: collection.to_owned(),
            field: field.to_owned(),
            when: None,
        });
        self
    }

    /// Narrows a [`count_of`](Self::count_of) to the documents where `field` is `true`.
    pub fn counting_when(mut self, field: &str) -> Self {
        if let Some(count) = self.count_of.as_mut() {
            count.when = Some(field.to_owned());
        }
        self
    }

    /// A value read off the document `via` points at — see [`ColumnLookup`].
    ///
    /// Computed, so it declares no `edit`: the value belongs to the other document and is
    /// changed over there.
    pub fn looked_up(mut self, via: &str, collection: &str, field: &str) -> Self {
        self.lookup = Some(ColumnLookup {
            via: via.to_owned(),
            collection: collection.to_owned(),
            field: field.to_owned(),
            alternate: None,
            when: None,
            blank_when: None,
        });
        self
    }

    /// Read `field` instead, on rows whose own `when` is true.
    ///
    /// Only meaningful after [`looked_up`](Self::looked_up); ignored without it, the same
    /// way `options` on a column that never became a select is.
    pub fn or_when(mut self, when: &str, field: &str) -> Self {
        if let Some(lookup) = self.lookup.as_mut() {
            lookup.alternate = Some(field.to_owned());
            lookup.when = Some(when.to_owned());
        }
        self
    }

    /// Show nothing at all on rows whose own `field` is true — see
    /// [`ColumnLookup::blank_when`].
    pub fn blank_when(mut self, field: &str) -> Self {
        if let Some(lookup) = self.lookup.as_mut() {
            lookup.blank_when = Some(field.to_owned());
        }
        self
    }
}

impl StageSpec {
    pub fn new(id: &str, label: &str) -> Self {
        Self {
            id: id.to_owned(),
            label: label.to_owned(),
            collection: None,
            group: None,
            receives_readouts: false,
            rounds_from: None,
            public: false,
            shown_when: None,
            hidden_when_setting: None,
            shown_when_setting: None,
            uncounted_when: None,
            counted_when: None,
            counted_in_round: None,
            counts_readouts: false,
        }
    }

    /// See [`counts_readouts`](StageSpec::counts_readouts).
    pub fn counting_readouts(mut self) -> Self {
        self.counts_readouts = true;
        self
    }

    pub fn collection(mut self, collection: &str) -> Self {
        self.collection = Some(collection.to_owned());
        self
    }

    /// See [`uncounted_when`](StageSpec::uncounted_when).
    pub fn not_counting_when(mut self, field: &str) -> Self {
        self.uncounted_when = Some(field.to_owned());
        self
    }

    /// See [`counted_when`](StageSpec::counted_when).
    pub fn counting_only(mut self, field: &str, values: &[&str]) -> Self {
        self.counted_when = Some((field.to_owned(), values.iter().map(|v| (*v).to_owned()).collect()));
        self
    }

    /// See [`counted_in_round`](StageSpec::counted_in_round).
    pub fn counting_in_round(mut self, field: &str) -> Self {
        self.counted_in_round = Some(field.to_owned());
        self
    }

    pub fn group(mut self, group: &str) -> Self {
        self.group = Some(group.to_owned());
        self
    }

    pub fn receives_readouts(mut self) -> Self {
        self.receives_readouts = true;
        self
    }

    /// Receives card reads, into rounds that are the rows of `collection`.
    pub fn receives_readouts_from(mut self, collection: &str) -> Self {
        self.receives_readouts = true;
        self.rounds_from = Some(collection.to_owned());
        self
    }

    pub fn public(mut self) -> Self {
        self.public = true;
        self
    }

    /// Only while some document in `collection` has `field` equal to `value`.
    /// See [`StageSpec::shown_when`](struct.StageSpec.html#structfield.shown_when).
    pub fn shown_when(mut self, collection: &str, field: &str, value: &str) -> Self {
        self.shown_when =
            Some((collection.to_owned(), field.to_owned(), value.to_owned()));
        self
    }

    /// Hidden while the event's config says so. See
    /// [`StageSpec::hidden_when_setting`](struct.StageSpec.html#structfield.hidden_when_setting).
    pub fn hidden_when_setting(mut self, key: &str, value: &str) -> Self {
        self.hidden_when_setting = Some((key.to_owned(), value.to_owned()));
        self
    }

    /// Shown only while the event's config says so. See
    /// [`StageSpec::shown_when_setting`](struct.StageSpec.html#structfield.shown_when_setting).
    pub fn shown_when_setting(mut self, key: &str, value: &str) -> Self {
        self.shown_when_setting = Some((key.to_owned(), value.to_owned()));
        self
    }
}

impl FunctionSpec {
    /// A function a manager may call, returning whatever its format returns.
    pub fn new(name: &str, description: &str) -> Self {
        Self {
            name: name.to_owned(),
            capability: Capability::Manage,
            description: Some(description.to_owned()),
            public_fields: Vec::new(),
            volatile: false,
            register_clubs: false,
            card_memory: false,
            by_class: false,
        }
    }

    /// See [`FunctionSpec::volatile`].
    pub fn volatile(mut self) -> Self {
        self.volatile = true;
        self
    }

    /// See [`FunctionSpec::register_clubs`].
    pub fn register_clubs(mut self) -> Self {
        self.register_clubs = true;
        self
    }

    /// See [`FunctionSpec::by_class`].
    pub fn by_class(mut self) -> Self {
        self.by_class = true;
        self
    }

    /// See [`FunctionSpec::card_memory`].
    pub fn card_memory(mut self) -> Self {
        self.card_memory = true;
        self
    }

    pub fn capability(mut self, capability: Capability) -> Self {
        self.capability = capability;
        self
    }

    /// Opens the function to anybody on a public event, and names every key that survives
    /// on the way out. Both halves at once, because either alone is a declaration that does
    /// not mean what it says.
    pub fn published(mut self, fields: &[&str]) -> Self {
        self.capability = Capability::Public;
        self.public_fields = fields.iter().map(|f| (*f).to_owned()).collect();
        self
    }
}

impl ReadinessCheck {
    pub fn new(id: &str, collection: &str, message: &str) -> Self {
        Self {
            id: id.to_owned(),
            collection: collection.to_owned(),
            condition: CheckCondition::Empty,
            severity: CheckSeverity::Warning,
            message: message.to_owned(),
            action_label: None,
            fields: Vec::new(),
            hidden_when_setting: None,
            hidden_when_setting_filled: None,
        }
    }

    /// The fields [`CheckCondition::NothingFilledIn`] looks at, and that condition with them.
    ///
    /// One call rather than two because the condition without the fields fires on every
    /// document for ever, and the fields without the condition do nothing at all — a pair
    /// where either half alone is a bug is a pair that should not be settable apart.
    pub fn nothing_filled_in(mut self, fields: &[&str]) -> Self {
        self.condition = CheckCondition::NothingFilledIn;
        self.fields = fields.iter().map(|f| (*f).to_owned()).collect();
        self
    }

    pub fn condition(mut self, condition: CheckCondition) -> Self {
        self.condition = condition;
        self
    }

    pub fn severity(mut self, severity: CheckSeverity) -> Self {
        self.severity = severity;
        self
    }

    pub fn action_label(mut self, label: &str) -> Self {
        self.action_label = Some(label.to_owned());
        self
    }

    /// Not asked while the event's config says so. See [`ReadinessCheck::hidden_when_setting`].
    pub fn hidden_when_setting(mut self, key: &str, value: &str) -> Self {
        self.hidden_when_setting = Some((key.to_owned(), value.to_owned()));
        self
    }

    /// Not asked while the event's config holds anything for `key`.
    /// See [`ReadinessCheck::hidden_when_setting_filled`].
    pub fn hidden_when_setting_filled(mut self, key: &str) -> Self {
        self.hidden_when_setting_filled = Some(key.to_owned());
        self
    }
}

impl ConfigField {
    pub fn new(key: &str, label: &str, kind: ConfigFieldKind) -> Self {
        Self {
            key: key.to_owned(),
            label: label.to_owned(),
            kind,
            help: None,
            default: None,
            required: false,
            is_event_date: false,
            options: Vec::new(),
            shown_when: None,
            generated: false,
            advanced: false,
            creation_only: false,
            on_card: false,
            reworded: None,
            grids: Vec::new(),
            step: String::new(),
            per_stage: false,
        }
    }

    /// Which step asks it. See [`ConfigField::step`](struct.ConfigField.html#structfield.step).
    pub fn step(mut self, step: &str) -> Self {
        self.step = step.to_owned();
        self
    }

    /// A round may answer it for itself. See
    /// [`ConfigField::per_stage`](struct.ConfigField.html#structfield.per_stage).
    pub fn per_stage(mut self) -> Self {
        self.per_stage = true;
        self
    }

    /// Each answer as part of a sentence, `(value, phrase)`. A question with no options — a
    /// number — has the phrases of the values worth offering, and `""` for no answer.
    pub fn phrases(mut self, phrases: &[(&str, &str)]) -> Self {
        for (value, phrase) in phrases {
            match self.options.iter_mut().find(|o| o.value == *value) {
                Some(option) => option.phrase = Some((*phrase).to_owned()),
                None => self.options.push(ConfigOption {
                    value: (*value).to_owned(),
                    label: (*phrase).to_owned(),
                    description: None,
                    phrase: Some((*phrase).to_owned()),
                }),
            }
        }
        self
    }

    /// Asked at creation only. See [`ConfigField::creation_only`].
    pub fn creation_only(mut self) -> Self {
        self.creation_only = true;
        self
    }

    /// Asked behind "Advanced settings". See [`ConfigField::advanced`].
    pub fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }

    /// Filled with a random number when left blank. See [`ConfigField::generated`].
    pub fn generated(mut self) -> Self {
        self.generated = true;
        self
    }

    pub fn help(mut self, help: &str) -> Self {
        self.help = Some(help.to_owned());
        self
    }

    pub fn default(mut self, value: serde_json::Value) -> Self {
        self.default = Some(value);
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// Marks this field as when the event happens. See [`ConfigField::is_event_date`].
    pub fn is_when(mut self) -> Self {
        self.is_event_date = true;
        self
    }

    /// Only asked when another field holds a particular value.
    /// See [`ConfigField::shown_when`](struct.ConfigField.html#structfield.shown_when).
    pub fn shown_when(mut self, key: impl Into<String>, value: serde_json::Value) -> Self {
        self.shown_when = Some((key.into(), value));
        self
    }

    /// Its label and cards in other words while the event's `key` is `value`. See
    /// [`ConfigField::reworded`](struct.ConfigField.html#structfield.reworded).
    pub fn worded_when(mut self, key: &str, value: &str, label: &str, choices: &[(&str, &str, &str)]) -> Self {
        self.reworded = Some(Rewording {
            key: key.to_owned(),
            value: value.to_owned(),
            label: label.to_owned(),
            options: choices
                .iter()
                .map(|(value, label, description)| ConfigOption {
                    value: (*value).to_owned(),
                    label: (*label).to_owned(),
                    description: Some((*description).to_owned()),
                    phrase: None,
                })
                .collect(),
        });
        self
    }

    /// Asked in the settings of one answer's card. See
    /// [`ConfigField::on_card`](struct.ConfigField.html#structfield.on_card).
    pub fn on_card_of(mut self, key: impl Into<String>, value: serde_json::Value) -> Self {
        self.shown_when = Some((key.into(), value));
        self.on_card = true;
        self
    }

    /// Its answers as cards, `(value, label, what it does)`, keeping the kind — a yes-or-no
    /// question asked as two explained choices.
    pub fn cards(mut self, choices: &[(&str, &str, &str)]) -> Self {
        self.options = choices
            .iter()
            .map(|(value, label, description)| ConfigOption {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
                description: Some((*description).to_owned()),
                phrase: None,
            })
            .collect();
        self
    }

    /// The grids a [`ConfigFieldKind::Columns`] question is about, as `(collection, label)`.
    pub fn grids(mut self, grids: &[(&str, &str)]) -> Self {
        self.kind = ConfigFieldKind::Columns;
        self.options = grids
            .iter()
            .map(|(value, label)| ConfigOption { value: (*value).to_owned(), label: (*label).to_owned(), description: None, phrase: None })
            .collect();
        self
    }

    pub fn options(mut self, options: &[(&str, &str)]) -> Self {
        self.kind = ConfigFieldKind::Select;
        self.options = options
            .iter()
            .map(|(value, label)| ConfigOption {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
                description: None,
                phrase: None,
            })
            .collect();
        self
    }
}

impl EventSchema {
    pub fn new(id: &str, name: &str, description: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            description: Some(description.to_owned()),
            config: Vec::new(),
            offer: SchemaOffer::Offered,
            steps: Vec::new(),
            summary: Vec::new(),
            rule_sets: None,
        }
    }

    /// Its rulebooks, `(answer, settings)`.
    pub fn rule_sets(mut self, key: &str, sets: &[(&str, serde_json::Value)]) -> Self {
        self.rule_sets = Some(RuleSets {
            key: key.to_owned(),
            sets: sets
                .iter()
                .map(|(id, settings)| ((*id).to_owned(), settings.as_object().cloned().unwrap_or_default()))
                .collect(),
        });
        self
    }

    /// Its steps, `(id, label, question)`.
    pub fn steps(mut self, steps: &[(&str, &str, &str)]) -> Self {
        self.steps = steps
            .iter()
            .map(|(id, label, question)| SettingStep {
                id: (*id).to_owned(),
                label: (*label).to_owned(),
                question: (*question).to_owned(),
            })
            .collect();
        self
    }

    pub fn summary(mut self, summary: Vec<SummaryLine>) -> Self {
        self.summary = summary;
        self
    }

    pub fn config(mut self, config: Vec<ConfigField>) -> Self {
        self.config = config;
        self
    }

    pub fn offer(mut self, offer: SchemaOffer) -> Self {
        self.offer = offer;
        self
    }
}

/// A name safe to interpolate into a storage key: lowercase letters, digits or `_`.
///
/// Collection names, function names, schema ids and config keys all end up inside
/// `{namespace}:{key}`, so they are restricted rather than sanitised — refusing a bad name
/// is easier to reason about than trying to repair one.
pub fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// As [`is_ident`], also allowing `-`: format ids and event slugs.
pub fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_map_onto_event_roles() {
        assert!(Capability::Read.satisfied_by(Role::Viewer));
        assert!(!Capability::Record.satisfied_by(Role::Viewer));
        assert!(Capability::Record.satisfied_by(Role::Timekeeper));
        assert!(!Capability::Manage.satisfied_by(Role::Timekeeper));
        assert!(Capability::Manage.satisfied_by(Role::Manager));
        assert!(!Capability::Administer.satisfied_by(Role::Manager));
        assert!(Capability::Administer.satisfied_by(Role::Owner));
    }

    #[test]
    fn nobody_signed_in_satisfies_only_public() {
        assert!(Capability::Public.satisfied_by_caller(None));
        // The whole point: a collection left at its default is unreachable anonymously,
        // and no role check anywhere had to be edited to keep it that way.
        assert!(!Capability::Read.satisfied_by_caller(None));
        assert!(!Capability::Record.satisfied_by_caller(None));
        assert!(!Capability::Manage.satisfied_by_caller(None));
        assert!(!Capability::Administer.satisfied_by_caller(None));
        // Somebody with a role reads a public collection too — it is the bottom of the
        // ladder, not a separate one.
        assert!(Capability::Public.satisfied_by_caller(Some(Role::Viewer)));
        assert!(Capability::Read.satisfied_by_caller(Some(Role::Viewer)));
    }

    #[test]
    fn column_choices_take_columns_out_and_hide_them_but_never_a_sticky_one() {
        let mut collections = vec![CollectionSpec {
            columns: vec![
                ColumnSpec::new("name", "Name").sticky(),
                ColumnSpec::new("club", "Club"),
                ColumnSpec::new("email", "Email"),
            ],
            ..CollectionSpec::new("competitors")
        }];
        let answer = serde_json::json!({ "competitors": { "name": "off", "club": "hidden", "email": "off" } });
        apply_columns(&mut collections, Some(&answer));
        let fields: Vec<(&str, bool)> =
            collections[0].columns.iter().map(|c| (c.field.as_str(), c.default_hidden)).collect();
        assert_eq!(fields, [("name", false), ("club", true)]);
    }

    #[test]
    fn column_choices_put_the_named_columns_first_in_their_order() {
        let mut collections = vec![CollectionSpec {
            columns: vec![ColumnSpec::new("a", "A"), ColumnSpec::new("b", "B"), ColumnSpec::new("c", "C")],
            ..CollectionSpec::new("x")
        }];
        let answer = serde_json::json!({ "x": { "@order": ["c", "a"] } });
        apply_columns(&mut collections, Some(&answer));
        let fields: Vec<&str> = collections[0].columns.iter().map(|c| c.field.as_str()).collect();
        assert_eq!(fields, ["c", "a", "b"]);
    }

    #[test]
    fn config_answers_are_coerced_and_unknown_keys_dropped() {
        let schema = EventSchema {
            id: "s".into(),
            name: "S".into(),
            description: None,
            config: vec![
                ConfigField {
                    key: "penalty".into(),
                    label: "Penalty".into(),
                    kind: ConfigFieldKind::Number,
                    help: None,
                    default: Some(serde_json::json!(30)),
                    required: false,
                    options: vec![],
                    is_event_date: false,
                    shown_when: None,
                    generated: false,
                    advanced: false,
                    creation_only: false,
                    on_card: false,
                    reworded: None,
                    grids: Vec::new(),
                    step: String::new(),
                    per_stage: false,
                },
                ConfigField {
                    key: "start".into(),
                    label: "Start".into(),
                    kind: ConfigFieldKind::Time,
                    help: None,
                    default: None,
                    required: false,
                    options: vec![],
                    is_event_date: false,
                    shown_when: None,
                    generated: false,
                    advanced: false,
                    creation_only: false,
                    on_card: false,
                    reworded: None,
                    grids: Vec::new(),
                    step: String::new(),
                    per_stage: false,
                },
            ],
            offer: SchemaOffer::Offered,
            steps: Vec::new(),
            summary: Vec::new(),
            rule_sets: None,
        };
        // A number typed into an HTML input arrives as a string.
        let out = schema
            .coerce_config(&serde_json::json!({ "penalty": "45", "smuggled": 1 }))
            .unwrap();
        assert_eq!(out["penalty"], 45.0);
        assert!(!out.contains_key("smuggled"));
        assert!(!out.contains_key("start"), "no answer and no default is simply absent");

        // The default fills in when nothing is given.
        let out = schema.coerce_config(&serde_json::json!({})).unwrap();
        assert_eq!(out["penalty"], 30);

        assert!(schema.coerce_config(&serde_json::json!({ "start": "25:00" })).is_err());
    }

    #[test]
    fn a_generated_field_left_blank_gets_a_number_and_a_given_one_is_kept() {
        let schema = EventSchema {
            id: "s".into(),
            name: "S".into(),
            description: None,
            config: vec![ConfigField::new("seed", "Seed", ConfigFieldKind::Number).generated()],
            offer: SchemaOffer::Offered,
            steps: Vec::new(),
            summary: Vec::new(),
            rule_sets: None,
        };
        let drawn = schema.coerce_config(&serde_json::json!({ "seed": "" })).unwrap();
        let seed = drawn["seed"].as_i64().expect("a number was picked");
        assert!((100_000..1_000_000).contains(&seed));
        let kept = schema.coerce_config(&serde_json::json!({ "seed": "42" })).unwrap();
        assert_eq!(kept["seed"], 42.0);
    }

    #[test]
    fn names_that_would_corrupt_a_storage_key_are_refused() {
        for bad in ["", "Has Upper", "has:colon", "has/slash", "has.dot", "has-dash"] {
            assert!(!is_ident(bad), "accepted {bad:?}");
        }
        assert!(is_ident("competitors"));
        assert!(is_slug("stage-race"));
        assert!(!is_slug("Stage Race"));
    }
}
