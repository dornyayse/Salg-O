use std::collections::BTreeMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use steel_core::Core;
use uuid::Uuid;

use crate::audit::Actor;
use crate::rbac::Role;

/// Namespace under which every [`Event`] document is stored in [`Core`].
pub const EVENTS_NAMESPACE: &str = "events";

/// A single timing event.
///
/// Stored as one JSON document in [`Core`] under the [`EVENTS_NAMESPACE`] namespace,
/// Somebody invited to an event before they had a uid to be invited by.
///
/// The same shape as [`crate::org::Invitation`], deliberately: an organiser inviting a
/// helper to a race and a club inviting a member are the same act with a different scope,
/// and two subtly different records of it would be two things to keep true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventInvitation {
    /// Lowercased email it was addressed to.
    pub email: String,
    /// The role it grants when claimed.
    pub role: Role,
    /// uid of whoever issued it.
    pub invited_by: String,
    /// RFC3339.
    pub created_at: String,
}

/// keyed by [`id`](Event::id). The [`slug`](Event::slug) is a stable, URL-safe handle
/// derived from the name and the id at creation time (see [`Event::new`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Generated UUID (v4), simple/un-hyphenated form. Also the storage key.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// URL-safe handle, `{slugified-name}-{id-prefix}`. Unique because it carries the id.
    pub slug: String,
    /// Who may do what with this event, keyed by Firebase uid.
    ///
    /// `BTreeMap` so the serialised document has a stable key order — the change log
    /// records whole-document snapshots, and an unstable order would make unrelated
    /// diffs appear. `#[serde(default)]` lets events stored before RBAC existed still
    /// deserialise, as having no members.
    #[serde(default)]
    pub members: BTreeMap<String, Role>,
    /// People invited by email who have no uid here yet.
    ///
    /// Membership is keyed by uid, and a uid does not exist until its owner has signed in
    /// at least once — so "give Anna timekeeper on this race" could only be done by asking
    /// Anna for a thirty-two character string first. An invitation is addressed by the one
    /// identifier an organiser actually has, and waits: it is claimed the first time
    /// somebody signs in holding that address, whether that is this afternoon or next week
    /// when they finally make an account.
    ///
    /// Keyed by lowercased email so two spellings of one address cannot both be pending.
    #[serde(default)]
    pub invitations: BTreeMap<String, EventInvitation>,
    /// Roles granted collectively, through membership of an organisation.
    ///
    /// Lets a club maintain "who may run our events" once, in the organisation,
    /// instead of as a uid list on every event. See [`crate::access`] for how these
    /// combine with a direct grant into an effective role.
    #[serde(default)]
    pub org_grants: Vec<OrgGrant>,
    /// Whether anyone signed in may read this event.
    ///
    /// Public events are readable (as [`Role::Viewer`]) by any authenticated user and
    /// appear in the public directory; writing still needs a real role. `#[serde(default)]`
    /// makes events stored before this field existed private, which is the safe way to
    /// be wrong.
    #[serde(default)]
    pub visibility: crate::org::Visibility,
    /// A public event's passwords: any one of them opens its results — see `event_password`.
    /// Several, so each group can be given its own and one taken back without the others.
    /// Readable by managers and up (`/document`, the summary for owners).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_passwords: Vec<String>,
    /// The single password 0.8.62 stored; read as one of [`public_passwords`](Self::public_passwords)
    /// and cleared by the next change. See [`Event::passwords`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_password: Option<String>,
    /// Ids of plugins turned on for this event.
    ///
    /// Installing a plugin makes it available to the deployment; it does nothing to an
    /// event until an owner opts in here, so a new bundle cannot alter events that
    /// never asked for it.
    #[serde(default)]
    pub plugins: Vec<String>,
    /// Whether this event exists to be played with rather than run.
    ///
    /// A demo event is for learning the software, showing somebody how a race works, or
    /// testing a format before the day — so the invented-data tools every plugin offers
    /// are open to anybody with a role on it, rather than to a global administrator only.
    /// That is the whole feature: the people who need to practise are exactly the people
    /// who are not administrators.
    ///
    /// It is decided once, at creation, and never afterwards. An event that could be
    /// switched out of demo would be a way to launder invented competitors into a real
    /// race's results; one that could be switched *into* it would hand its data tools to
    /// everybody on an event that is already running.
    ///
    /// **A demo event may be published**, and could not be until recently. The reason for
    /// the old refusal has not gone away — invented entries carry invented people, and a
    /// directory listing a race that never happened is one somebody might turn up to — but
    /// it is a judgement for the organiser, who is often demonstrating the software to a
    /// club on purpose. So the protection is that it cannot be published *quietly*:
    /// `PublicEvent` carries this flag, every public listing marks the race as a demo, and
    /// the confirmation spells out what publishing one means.
    #[serde(default)]
    pub demo: bool,
    /// Whether this event stays on the machine it was created on.
    ///
    /// A race can be run entirely from one laptop: a club night, a training event, an
    /// afternoon in a wood with no signal and no reason for any of it to exist on the
    /// internet. Such an event is created *here*, lives in this machine's database, and
    /// the sync loop steps over it — see `sync::run`, which skips it rather than trying
    /// and failing to find it in a cloud that has never heard of it.
    ///
    /// **It cannot be public**, and here the refusal stands: visibility is a claim about a
    /// directory that only the cloud serves, and an event the cloud has never heard of
    /// cannot appear in one. Unlike a demo event, publishing this would not be a judgement
    /// call but a lie. `set_visibility` refuses.
    ///
    /// Decided at creation, like `demo`. Unlike `demo` the reason is practical rather than
    /// moral — the machinery for promoting a local event into a cloud one is the export
    /// file and an import, which already exists and is honest about what it does.
    #[serde(default)]
    pub local_only: bool,
    /// Which stage card reads are landing in, if the format has more than one.
    ///
    /// A two-round event runs both rounds on one card, and a stage race runs five days on
    /// one. Which run a card belongs to is not something to work out afterwards from
    /// timestamps: it is a fact the organiser knows and the software does not, so they say
    /// it once — "we are on the final now" — and every card read after that is stamped
    /// with it as it is recorded.
    ///
    /// `None` on a format with a single stage, and before anybody has chosen: a read then
    /// carries no stage, which the plugins treat as "belongs to whichever round can claim
    /// it" rather than as an error.
    #[serde(default)]
    pub active_stage: Option<String>,
    /// Whether the finish is open — whether a card read is accepted at all.
    ///
    /// Off between rounds, and off when the day is over. It is the difference between a
    /// card read into the right round and one read into the last round that happened to be
    /// selected, and the moment it matters is when somebody at the finish is testing a
    /// station against a card that has already been read.
    #[serde(default = "crate::api::default_true")]
    pub accepting_readouts: bool,
    /// When this event was created, RFC3339.
    ///
    /// `#[serde(default)]` because events stored before this existed have none — they
    /// sort as though created at the beginning of time, which for a list ordered by
    /// recency is exactly right: they *are* the old ones.
    #[serde(default)]
    pub created_at: String,
    /// The format this event runs, and the answers its organiser gave.
    ///
    /// Chosen at creation from the schemas the installed plugins advertise, and changed
    /// afterwards only by a **migration** ([`crate::migrate`]) — which is the same rule
    /// rather than an exception to it: an event whose format changed under it would have
    /// data written by one set of rules and read by another, so the only way to move one is
    /// the way that rewrites the data in the same act. Nothing else writes this field.
    ///
    /// `Option` because events stored before schemas existed have none, and because the
    /// local single-event app can run without a plugin at all.
    #[serde(default)]
    pub schema: Option<EventSchemaBinding>,
    /// Where this race lives elsewhere — its Livelox, MTFSZ Admin and e-nevezés pages — by
    /// kind ([`LINK_KINDS`]). Each optional; set with [`EventStore::set_links`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub links: BTreeMap<String, String>,
    /// The organisations putting it on — several, often — by id, in the order named. What its
    /// pages say it is "organised by", and what a club's list of competitions and the search
    /// by club go by. **Not access**: who may do what is [`org_grants`](Self::org_grants), set
    /// on its own tab. Empty for a race made before this existed, which is then organised by
    /// whoever holds a grant ([`Event::organiser_ids`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub organisers: Vec<String>,
    /// What its public page says beyond its name and days — venues, entry periods, links
    /// (`crate::event_info`). Shown, never access.
    #[serde(default, skip_serializing_if = "crate::event_info::EventInfo::is_empty")]
    pub info: crate::event_info::EventInfo,
    /// The documents its organisers put up, listed apart from `info` so saving that cannot
    /// overwrite a file uploaded meanwhile (`crate::event_info`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<crate::event_info::EventDocument>,
    /// The first and last day it is run on, as its format's rounds say
    /// ([`steel_formats::Format::event_days`]) — kept here because a list of events cannot read
    /// every event's rounds. Refreshed by [`crate::event_days`] whenever those rounds change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<EventDays>,
    /// The steel version this event was created by. `None` for one created before versions
    /// were recorded, which is older than every migration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_version: Option<String>,
    /// The newest version whose migrations have been run on it ([`crate::migrate`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrated_version: Option<String>,
    /// Every migration run on it, oldest first — what was done, by whom, and the operation
    /// that undoes it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub migrations: Vec<MigrationRecord>,
    /// The preset its settings were filled from when it was created, by id and the name it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<PresetRef>,
    /// The slip its finish prints, copied from its preset when it was made and edited since —
    /// kept here, on the event, because the machine running a race prints from its copy of
    /// the event and has nobody else's presets. `None`: the format's deployment template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_template: Option<SlipTemplate>,
    /// The cards the invented station hands round, where cards are not tied to entries — kept
    /// on the event so every device and everybody rehearsing it draws from one list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub demo_cards: Vec<String>,
    /// How long a demo is kept before it is deleted by itself (`demo_expiry`).
    #[serde(default, skip_serializing_if = "DemoKeep::is_default")]
    pub demo_keep: DemoKeep,
    /// Where it went, while it is archived out of Redis (`crate::archive`, `docs/ARCHIVING.md`):
    /// everything but this document is in that file, and its results are read from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<Archived>,
    /// When it was last brought back from the archive — it stays a week after that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned_at: Option<String>,
}

/// Where an archived race went: on the event document while it is archived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archived {
    pub at: String,
    /// The file, in the archive store.
    pub blob: String,
    pub sha256: String,
    pub keys: usize,
    pub bytes: usize,
    pub by: String,
}

/// A demo's lease on life — `demo_expiry` reads and writes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoKeep {
    /// When the cleanup first saw it as a demo: the countdown never starts before this, so a
    /// demo older than the feature gets its full days of notice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noticed_at: Option<String>,
    /// Kept at least until then, whatever its last change says (an extension).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// Never deleted by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forever: bool,
}

impl DemoKeep {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A slip, as an event or a preset carries it: the document and the HTML compiled from it,
/// or HTML written by hand — `print_template::PrintTemplate`'s two representations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlipTemplate {
    pub html: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<serde_json::Value>,
}

/// A preset as an event remembers it — `presets::Preset`'s id and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetRef {
    pub id: String,
    pub name: String,
}

/// The days an event is run on, `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDays {
    pub first: String,
    pub last: String,
}

/// One migration run on an event, as its history keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationRecord {
    pub id: String,
    pub label: String,
    /// What it changes, as it was described when it ran.
    pub changelog: String,
    /// The version it brings the event to; `None` for a move between formats.
    #[serde(default)]
    pub version: Option<String>,
    /// The version the event was on before it.
    #[serde(default)]
    pub from_version: Option<String>,
    /// The steel version that ran it.
    pub run_by_version: String,
    pub at: String,
    /// Who ran it, by uid.
    pub by: String,
    /// The operation every write carried, which is how to undo it.
    pub operation_id: String,
    pub documents_written: usize,
    /// What it did, line by line, and what it could not.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Event {
    /// Who it is organised by: the organisations named as its organisers, else — for a race
    /// made before they could be named — those holding a grant on it.
    pub fn organiser_ids(&self) -> Vec<String> {
        if !self.organisers.is_empty() {
            return self.organisers.clone();
        }
        let mut ids: Vec<String> = Vec::new();
        for grant in &self.org_grants {
            if !ids.contains(&grant.org_id) {
                ids.push(grant.org_id.clone());
            }
        }
        ids
    }

    /// Adds a migration to the history and moves the version on, in memory.
    pub fn add_migration(&mut self, record: MigrationRecord) {
        if let Some(version) = &record.version
            && self.data_version().is_none_or(|have| crate::migrate::version_lt(have, version))
        {
            self.migrated_version = Some(version.clone());
        }
        self.migrations.push(record);
    }

    /// The version the event's data is in: the last one migrated to, else the one that made it.
    pub fn data_version(&self) -> Option<&str> {
        self.migrated_version.as_deref().or(self.created_version.as_deref())
    }
}

/// The other places a race can be linked to from its own pages, as `Event::links` keys them.
/// Fixed for now; a kind not listed here is refused rather than stored.
pub const LINK_KINDS: &[&str] = &["livelox", "mtfsz_admin", "e_nevezes"];

/// `links` as they are stored: known kinds only, trimmed, the empty ones dropped, and every
/// address a web one — anything else on a page somebody clicks is a `javascript:` away from
/// running in it.
pub fn clean_links(links: BTreeMap<String, String>) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (kind, url) in links {
        if !LINK_KINDS.contains(&kind.as_str()) {
            bail!("unknown link: {kind}");
        }
        let url = url.trim();
        if url.is_empty() {
            continue;
        }
        let web = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
        if !web.is_some_and(|rest| !rest.is_empty()) || url.len() > 2000 || url.chars().any(char::is_whitespace) {
            bail!("the {kind} link is not a web address: {url}");
        }
        out.insert(kind, url.to_owned());
    }
    Ok(out)
}

/// Which plugin schema an event runs, plus the stored answers to that schema's config.
///
/// The config is validated against the plugin's declared fields at creation
/// ([`steel_formats::EventSchema::coerce_config`]) and handed back to the
/// plugin verbatim on every call, so a plugin reads only what it asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSchemaBinding {
    pub plugin_id: String,
    pub schema_id: String,
    /// The organiser's answers, keyed by config field. Always an object.
    #[serde(default)]
    pub config: serde_json::Value,
}

impl EventSchemaBinding {
    pub fn new(
        plugin_id: impl Into<String>,
        schema_id: impl Into<String>,
        config: serde_json::Value,
    ) -> Self {
        Self { plugin_id: plugin_id.into(), schema_id: schema_id.into(), config }
    }
}

/// "Anyone who is at least `min_org_role` in `org_id` gets `event_role` here."
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgGrant {
    pub org_id: String,
    /// Minimum organisation role that qualifies, so granting to Staff also covers the
    /// admins and owners ranked above it.
    pub min_org_role: crate::org::OrgRole,
    /// Role those members receive on this event.
    pub event_role: Role,
}

impl Event {
    /// Builds a new event with a freshly generated id and a slug derived from
    /// `name` and that id. Does not touch the database — see [`EventStore::create`].
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let id = Uuid::new_v4().simple().to_string();
        let slug = make_slug(&name, &id);
        Self {
            id,
            name,
            slug,
            members: BTreeMap::new(),
            invitations: BTreeMap::new(),
            org_grants: Vec::new(),
            visibility: crate::org::Visibility::Private,
            public_passwords: Vec::new(),
            public_password: None,
            plugins: Vec::new(),
            demo: false,
            local_only: false,
            active_stage: None,
            accepting_readouts: true,
            created_at: steel_core::now_ts(),
            schema: None,
            links: BTreeMap::new(),
            organisers: Vec::new(),
            info: Default::default(),
            documents: Vec::new(),
            days: None,
            created_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            migrated_version: None,
            migrations: Vec::new(),
            preset: None,
            print_template: None,
            demo_cards: Vec::new(),
            demo_keep: DemoKeep::default(),
            archived: None,
            returned_at: None,
        }
    }

    /// Every password that opens this event's results: the list, or the one an event from
    /// 0.8.62 holds.
    pub fn passwords(&self) -> Vec<String> {
        if self.public_passwords.is_empty() {
            self.public_password.iter().cloned().collect()
        } else {
            self.public_passwords.clone()
        }
    }

    /// Marks this event as one to play with. See [`Event::demo`].
    pub fn as_demo(mut self) -> Self {
        self.demo = true;
        // Belt and braces: the route refuses to publish a demo event, and the constructor
        // refuses to create one that already is.
        self.visibility = crate::org::Visibility::Private;
        self
    }

    /// Marks an event as one that stays on this machine. See [`Event::local_only`].
    ///
    /// Private for the same reason a demo event is: visibility is a claim about a
    /// directory only the cloud serves, and this event is not going to the cloud.
    #[must_use]
    pub fn as_local_only(mut self) -> Self {
        self.local_only = true;
        self.visibility = crate::org::Visibility::Private;
        self
    }

    /// Binds this event to a plugin schema, enabling that plugin on it.
    ///
    /// Enabling is implied rather than a second step: an event running a plugin's format
    /// that could not call that plugin would be inert.
    pub fn with_schema(mut self, schema: EventSchemaBinding) -> Self {
        if !self.plugins.iter().any(|p| *p == schema.plugin_id) {
            self.plugins.push(schema.plugin_id.clone());
            self.plugins.sort();
        }
        self.schema = Some(schema);
        self
    }

    /// Builds a new event owned by `owner_uid`.
    pub fn new_owned_by(name: impl Into<String>, owner_uid: impl Into<String>) -> Self {
        let mut event = Self::new(name);
        event.members.insert(owner_uid.into(), Role::Owner);
        event
    }

    /// The caller's role on this event, or `None` if they are not a member.
    pub fn role_of(&self, uid: &str) -> Option<Role> {
        self.members.get(uid).copied()
    }

    /// Number of members holding [`Role::Owner`].
    pub fn owner_count(&self) -> usize {
        self.members.values().filter(|r| **r == Role::Owner).count()
    }
}

/// Builds a URL-safe slug from a name and an id: `{slugified-name}-{id[..8]}`.
///
/// The id suffix keeps the slug unique even when two events share a name (and even
/// when the name slugifies to nothing). When the name is empty/symbol-only the slug
/// is just the id prefix.
fn make_slug(name: &str, id: &str) -> String {
    let base = slugify(name);
    let suffix = &id[..id.len().min(8)];
    if base.is_empty() {
        suffix.to_owned()
    } else {
        format!("{base}-{suffix}")
    }
}

/// Lowercases, maps any run of non-alphanumeric ASCII to a single `-`, and trims
/// leading/trailing `-`. Non-ASCII characters are dropped.
pub(crate) fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = false;
    for ch in input.chars() {
        // A combining mark is not a character of its own: it is the accent on the one
        // before it. Skipping rather than separating matters twice — text that arrives
        // decomposed (`a` + U+0301, which is what macOS hands over) folds to `a` instead of
        // `a-`, and Turkish `İ` lowercases to `i` *plus* a combining dot, which is how
        // "İstanbul" was coming out as `stanbul`.
        if matches!(ch, '\u{0300}'..='\u{036f}') {
            continue;
        }
        // Lowercased first, so `İ` and `Ő` reach the same arms as `i` and `ő`.
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if let Some(folded) = fold(lower) {
            out.push_str(folded);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// An accented Latin letter as ASCII, or `None` for anything that becomes a separator.
///
/// Transliterated rather than dropped. Dropping was invisible while a slug was only a
/// storage prefix; now that it is the URL people read, send and read out (see
/// [`crate::event_handle`]), "Nyilvános tájfutó verseny" coming out as
/// `nyilv-nos-t-jfut-verseny` is an address nobody can dictate down a phone.
///
/// The table covers the Latin alphabets of Europe — Hungarian, German, the Nordic
/// languages, Polish, Czech and Slovak, Romanian, the Baltic languages, the South Slavic
/// Latin scripts, French, Spanish, Portuguese, Italian, Welsh, Turkish.
///
/// It folds to the **base letter** rather than applying a national romanisation: German `ä`
/// becomes `a`, not `ae`. A slug is an identifier that has to resemble the name, not a
/// spelling of it, and one rule for every language beats guessing which language a race was
/// named in — a Hungarian `ä` (there isn't one) and a German one would otherwise need
/// different answers from the same character. The exceptions are the letters with no base to
/// fold to: `ß` → `ss`, `æ` → `ae`, `œ` → `oe`, `þ` → `th`.
///
/// Greek and Cyrillic are deliberately absent. They are not a diacritic away from ASCII;
/// romanising them involves real choices, and a half-made one produces worse addresses than
/// no attempt. A name in either still slugifies to the id prefix it ends with — ugly, honest,
/// and still unique.
fn fold(lower: char) -> Option<&'static str> {
    Some(match lower {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' | 'ĕ' => "e",
        'ğ' | 'ģ' | 'ĝ' | 'ġ' => "g",
        'ĥ' | 'ħ' => "h",
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' | 'ĭ' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ł' | 'ĺ' | 'ľ' | 'ļ' => "l",
        'ñ' | 'ń' | 'ň' | 'ņ' => "n",
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ő' | 'ō' | 'ŏ' => "o",
        'œ' => "oe",
        'ŕ' | 'ř' => "r",
        'ś' | 'š' | 'ş' | 'ș' | 'ŝ' => "s",
        'ß' => "ss",
        'ť' | 'ţ' | 'ț' | 'ŧ' => "t",
        'ú' | 'ù' | 'û' | 'ü' | 'ű' | 'ū' | 'ů' | 'ų' | 'ŭ' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'þ' => "th",
        _ => return None,
    })
}

/// A thin store for [`Event`] documents over a [`Core`].
///
/// Every write is tracked by `steel_core`, so creates/deletes are recorded in the
/// change log and are revertible. Each one also takes an [`Actor`], which is what puts
/// a name on the entry — see [`crate::audit`]. It is a parameter rather than state on
/// the store because one store serves every caller: an HTTP request, a seeding routine
/// and a test all write through it, and they have genuinely different answers.
pub struct EventStore {
    core: Core,
}

impl EventStore {
    /// The database this store writes to.
    ///
    /// Exposed for the few things that belong to the *machine* rather than to an event —
    /// this machine's own operator identity, above all — and that therefore have no store
    /// of their own to go through.
    #[must_use]
    pub fn core_handle(&self) -> Core {
        self.core.clone()
    }

    /// The same database, borrowed — for the write paths, which would otherwise clone a
    /// handle on every single document written.
    #[must_use]
    pub fn core_handle_ref(&self) -> &Core {
        &self.core
    }

    /// Wraps an open [`Core`].
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Borrow the underlying [`Core`].
    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Files an event in the listing index, and hands it back.
    ///
    /// **Every mutator ends here**, which is the point: the index is what
    /// `GET /api/events` answers from, so a write that skipped it would be a rename
    /// nobody sees, a revoked role that still lists the race, or a new event that is not
    /// on anybody's list until something else happens to touch it. Making it the shape of
    /// the return value — rather than a call to remember before `Ok(event)` — is what
    /// makes forgetting it hard.
    ///
    /// A failure here is logged and swallowed. The event is written; the list being
    /// briefly wrong about it is not a reason to fail the request that wrote it, and the
    /// next write or a rebuild puts it right. This is the same judgement
    /// [`crate::activity`] makes about the record it keeps.
    async fn indexed(&self, event: Event) -> Result<Event> {
        let touched = crate::activity::of(&self.core, &event.id).await.unwrap_or_default();
        if let Err(e) = crate::event_index::record(&self.core, &event, &touched).await {
            tracing::warn!("could not index event {}: {e:#}", event.id);
        }
        Ok(event)
    }

    /// Creates and persists a new event with the given name. Returns the stored event.
    ///
    pub async fn create(&self, name: impl Into<String>, actor: &Actor) -> Result<Event> {
        let event = Event::new(name);
        self.core
            .set(EVENTS_NAMESPACE, &event.id, &event, actor.context("create_event"))
            .await?;
        self.indexed(event).await
    }

    /// Fetches an event by id, or `None` if it does not exist.
    pub async fn get(&self, id: &str) -> Result<Option<Event>> {
        self.core.get(EVENTS_NAMESPACE, id).await
    }

    /// Lists every stored event. Order is unspecified.
    pub async fn list(&self) -> Result<Vec<Event>> {
        let pairs = self.core.get_by_prefix::<Event>(EVENTS_NAMESPACE, "", "$").await?;
        Ok(pairs.into_iter().map(|(_, ev)| ev).collect())
    }

    /// Sets where card reads land, and whether they land at all.
    ///
    /// Tracked like any other event change: when the finish switched from the
    /// qualification to the final is exactly what somebody reconstructs afterwards when a
    /// card turns out to be in the wrong round.
    pub async fn set_readout_routing(
        &self,
        id: &str,
        active_stage: Option<String>,
        accepting_readouts: bool,
        actor: &Actor,
    ) -> Result<Event> {
        let mut event = self
            .get(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("event {id} does not exist"))?;
        event.active_stage = active_stage.filter(|s| !s.trim().is_empty());
        event.accepting_readouts = accepting_readouts;
        self.core
            .set(EVENTS_NAMESPACE, id, &event, actor.context("set_readout_routing"))
            .await?;
        self.indexed(event).await
    }

    /// Deletes an event by id. Deleting an absent event is a no-op.
    pub async fn delete(&self, id: &str, actor: &Actor) -> Result<()> {
        self.core
            .delete(EVENTS_NAMESPACE, id, actor.context("delete_event"))
            .await?;
        // Out of the listing too, or the race stays on somebody's list and 404s when they
        // open it. Unlike a write, this one is worth reporting: a stale entry is visible.
        crate::event_index::remove(&self.core, id).await
    }

    // ---- RBAC ----------------------------------------------------------------

    /// Creates an event owned by `owner_uid`, who gets [`Role::Owner`].
    ///
    /// This is the constructor servers should use: an event with no owner can never be
    /// administered, since only owners may change membership.
    pub async fn create_owned_by(
        &self,
        name: impl Into<String>,
        owner_uid: impl Into<String>,
        actor: &Actor,
    ) -> Result<Event> {
        self.create_owned_by_with_schema(name, owner_uid, None, actor).await
    }

    /// Creates an owned event bound to a plugin schema.
    ///
    /// The caller is responsible for having validated the config against the plugin's
    /// declared fields; the store only persists what it is given.
    pub async fn create_owned_by_with_schema(
        &self,
        name: impl Into<String>,
        owner_uid: impl Into<String>,
        schema: Option<EventSchemaBinding>,
        actor: &Actor,
    ) -> Result<Event> {
        self.create_owned_by_with_schema_demo(name, owner_uid, schema, false, actor).await
    }

    /// As above, and says whether this is an event to practise on. See [`Event::demo`].
    pub async fn create_owned_by_with_schema_demo(
        &self,
        name: impl Into<String>,
        owner_uid: impl Into<String>,
        schema: Option<EventSchemaBinding>,
        demo: bool,
        actor: &Actor,
    ) -> Result<Event> {
        self.create_owned_by_with_schema_demo_local(name, owner_uid, schema, demo, false, None, None, actor)
            .await
    }

    /// As above, and says whether this event stays on this machine. See
    /// [`Event::local_only`].
    pub async fn create_owned_by_with_schema_demo_local(
        &self,
        name: impl Into<String>,
        owner_uid: impl Into<String>,
        schema: Option<EventSchemaBinding>,
        demo: bool,
        local_only: bool,
        preset: Option<PresetRef>,
        print_template: Option<SlipTemplate>,
        actor: &Actor,
    ) -> Result<Event> {
        let mut event = Event::new_owned_by(name, owner_uid);
        event.preset = preset;
        event.print_template = print_template;
        if demo {
            event = event.as_demo();
        }
        if local_only {
            event = event.as_local_only();
        }
        if let Some(schema) = schema {
            event = event.with_schema(schema);
        }
        self.core
            .set(EVENTS_NAMESPACE, &event.id, &event, actor.context("create_event"))
            .await?;
        self.indexed(event).await
    }

    /// Stores an event document as given, keeping its id and slug.
    ///
    /// The one constructor that does not generate them, for reading a backup back in
    /// ([`crate::export_http`]): a restore onto a replacement laptop is only a restore if
    /// the event comes back addressable by the handles everything else already knows it
    /// by. The caller is responsible for having checked that nothing on this machine
    /// holds either — this writes what it is given, so calling it over an existing event
    /// would replace that event's document.
    pub async fn import(&self, event: Event, actor: &Actor) -> Result<Event> {
        self.put(event, actor.context("import_event")).await
    }

    /// Stores an event document a caller built itself — a race taken on from the cloud, the
    /// cloud's members and grants, a venue person's role — and indexes it. Written past the
    /// store, a race taken onto a machine opened but was in no list on it, the list being paged
    /// by the index.
    pub async fn put(&self, event: Event, context: serde_json::Value) -> Result<Event> {
        self.core.set(EVENTS_NAMESPACE, &event.id, &event, context).await?;
        self.indexed(event).await
    }

    /// Every event `uid` is a member of, paired with their role.
    ///
    /// Scans the namespace and filters in memory. Membership lives on the event
    /// document, so there is no per-user index to consult — fine at club scale, and the
    /// point at which it stops being fine is the point to add one.
    pub async fn list_for_user(&self, uid: &str) -> Result<Vec<(Event, Role)>> {
        let pairs = self.core.get_by_prefix::<Event>(EVENTS_NAMESPACE, "", "$").await?;
        Ok(pairs
            .into_iter()
            .filter_map(|(_, ev)| ev.role_of(uid).map(|role| (ev, role)))
            .collect())
    }

    /// Renames an event, writing only the changed field so the change log records a
    /// rename rather than a whole-document replacement.
    pub async fn rename(&self, id: &str, name: &str, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        event.name = name.to_owned();
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                "$.name",
                &event.name,
                actor.context("rename_event"),
            )
            .await?;
        self.indexed(event).await
    }

    // ---- invitations ---------------------------------------------------------

    /// Invites an address to this event, replacing any invitation already pending for it.
    ///
    /// No validation of the address beyond "not empty", on purpose. Anything cleverer is a
    /// guess about what an email may look like, and the guesses are always wrong somewhere
    /// — a club's address on a national domain, a plus-tag, an internal host. A wrong
    /// address costs a revoke; a refused correct one costs a support conversation.
    pub async fn invite(
        &self,
        id: &str,
        email: &str,
        role: Role,
        invited_by: &str,
        actor: &Actor,
    ) -> Result<Event> {
        let key = crate::org::normalise_email(email);
        if key.is_empty() {
            bail!("an invitation needs an email address");
        }
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        event.invitations.insert(
            key.clone(),
            EventInvitation {
                email: key,
                role,
                invited_by: invited_by.to_owned(),
                created_at: chrono::Utc::now().to_rfc3339(),
            },
        );
        // The whole map, not one path into it: an email contains dots, and steel_db turns
        // a JSON path into segments — `$.invitations.a@b.hu` is three of them. The same
        // reason `OrgStore::invite` writes the whole map.
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                "$.invitations",
                &event.invitations,
                actor.context("invite_to_event"),
            )
            .await?;
        self.indexed(event).await
    }

    /// Withdraws a pending invitation. Withdrawing one that is not there is not an error.
    pub async fn revoke_invitation(&self, id: &str, email: &str, actor: &Actor) -> Result<Event> {
        let key = crate::org::normalise_email(email);
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        if event.invitations.remove(&key).is_none() {
            return Ok(event);
        }
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                "$.invitations",
                &event.invitations,
                actor.context("revoke_event_invitation"),
            )
            .await?;
        self.indexed(event).await
    }

    /// Turns a pending invitation into membership, if this person holds one.
    ///
    /// Returns the event as it now stands and whether anything was claimed.
    ///
    /// **A verified address only.** Anyone can put any address on an account — Firebase
    /// does not check one for an email-and-password sign-up — so honouring an unverified
    /// claim would let somebody type an organiser's address and be handed their race. An
    /// unverified invitee keeps a pending invitation rather than being refused: it is
    /// claimed the moment they verify.
    pub async fn claim_invitation(
        &self,
        event: &Event,
        uid: &str,
        email: Option<&str>,
        email_verified: bool,
    ) -> Result<Option<Event>> {
        if !email_verified {
            return Ok(None);
        }
        let Some(email) = email else { return Ok(None) };
        let key = crate::org::normalise_email(email);
        let Some(invitation) = event.invitations.get(&key).cloned() else {
            return Ok(None);
        };
        // Somebody who already has a role keeps it: an invitation is how access starts,
        // never a way to change access that an owner has since adjusted downwards.
        if event.role_of(uid).is_some() {
            let cleared = self.revoke_invitation(&event.id, &key, &Actor::system()).await?;
            return Ok(Some(cleared));
        }
        let actor = Actor::system();
        self.set_member(&event.id, uid, invitation.role, &actor).await?;
        let claimed = self.revoke_invitation(&event.id, &key, &actor).await?;
        Ok(Some(claimed))
    }

    /// Grants `uid` a role, or changes the one they already hold.
    ///
    /// Refuses to demote the last owner: an event with no owner is unadministrable,
    /// since membership changes require [`Role::Owner`].
    pub async fn set_member(
        &self,
        id: &str,
        uid: &str,
        role: Role,
        actor: &Actor,
    ) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        if role != Role::Owner
            && event.role_of(uid) == Some(Role::Owner)
            && event.owner_count() == 1
        {
            bail!("cannot demote the last owner of event {id}");
        }
        event.members.insert(uid.to_owned(), role);
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                &format!("$.members.{uid}"),
                &role,
                actor.context_with("set_member", json!({ "uid": uid })),
            )
            .await?;
        self.indexed(event).await
    }

    /// Grants an event role to everyone at or above `min_org_role` in `org_id`.
    ///
    /// One grant per organisation: re-granting replaces the existing entry rather than
    /// stacking, so the rules for an event stay readable.
    pub async fn set_org_grant(
        &self,
        id: &str,
        org_id: &str,
        min_org_role: crate::org::OrgRole,
        event_role: Role,
        actor: &Actor,
    ) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        event.org_grants.retain(|g| g.org_id != org_id);
        event.org_grants.push(OrgGrant {
            org_id: org_id.to_owned(),
            min_org_role,
            event_role,
        });
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                "$.org_grants",
                &event.org_grants,
                actor.context_with("set_org_grant", json!({ "org_id": org_id })),
            )
            .await?;
        self.indexed(event).await
    }

    /// Withdraws an organisation's grant. Removing an absent grant is a no-op.
    pub async fn remove_org_grant(
        &self,
        id: &str,
        org_id: &str,
        actor: &Actor,
    ) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        let before = event.org_grants.len();
        event.org_grants.retain(|g| g.org_id != org_id);
        if event.org_grants.len() == before {
            return Ok(event);
        }
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                "$.org_grants",
                &event.org_grants,
                actor.context_with("remove_org_grant", json!({ "org_id": org_id })),
            )
            .await?;
        self.indexed(event).await
    }

    /// Turns a plugin on or off for one event.
    pub async fn set_plugin_enabled(
        &self,
        id: &str,
        plugin_id: &str,
        on: bool,
        actor: &Actor,
    ) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        let had = event.plugins.iter().any(|p| p == plugin_id);
        if had == on {
            return Ok(event);
        }
        if on {
            event.plugins.push(plugin_id.to_owned());
            event.plugins.sort();
        } else {
            event.plugins.retain(|p| p != plugin_id);
        }
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                "$.plugins",
                &event.plugins,
                actor.context_with(
                    "set_event_plugin",
                    json!({ "plugin": plugin_id, "enabled": on }),
                ),
            )
            .await?;
        self.indexed(event).await
    }

    /// Sets whether the event is publicly readable.
    pub async fn set_visibility(
        &self,
        id: &str,
        visibility: crate::org::Visibility,
        actor: &Actor,
    ) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        event.visibility = visibility;
        self.core
            .set_path(
                EVENTS_NAMESPACE,
                id,
                "$.visibility",
                &visibility,
                actor.context("set_event_visibility"),
            )
            .await?;
        self.indexed(event).await
    }

    /// Sets or clears a public event's password. See `event_password`.
    pub async fn set_public_passwords(&self, id: &str, passwords: Vec<String>, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        event.public_passwords = passwords.clone();
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.public_passwords", &passwords, actor.context("set_event_password"))
            .await?;
        if event.public_password.take().is_some() {
            self.core
                .set_path(EVENTS_NAMESPACE, id, "$.public_password", &Option::<String>::None, actor.context("set_event_password"))
                .await?;
        }
        self.indexed(event).await
    }

    /// Makes an event a demo, or a demo a real race. See `PUT {EVENTS_PATH}/{id}/demo`.
    pub async fn set_demo(&self, id: &str, demo: bool, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        event.demo = demo;
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.demo", &demo, actor.context("set_event_demo"))
            .await?;
        self.indexed(event).await
    }

    /// Replaces the event's links with `links`, cleaned ([`clean_links`]).
    pub async fn set_links(&self, id: &str, links: BTreeMap<String, String>, actor: &Actor) -> Result<Event> {
        let links = clean_links(links)?;
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.links", &links, actor.context("set_event_links"))
            .await?;
        event.links = links;
        self.indexed(event).await
    }

    /// What its page says: venues, entry periods, links (`crate::event_info::checked` first).
    pub async fn set_info(&self, id: &str, info: crate::event_info::EventInfo, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        self.core.set_path(EVENTS_NAMESPACE, id, "$.info", &info, actor.context("set_event_info")).await?;
        event.info = info;
        self.indexed(event).await
    }

    /// Its documents' list — the bytes are `crate::event_info`'s.
    pub async fn set_documents(&self, id: &str, documents: Vec<crate::event_info::EventDocument>, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.documents", &documents, actor.context("set_event_documents"))
            .await?;
        event.documents = documents;
        self.indexed(event).await
    }

    /// Names the organisations putting it on. Who may do what is not touched — that is
    /// [`set_org_grant`](Self::set_org_grant), on its own.
    pub async fn set_organisers(&self, id: &str, organisers: Vec<String>, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.organisers", &organisers, actor.context("set_event_organisers"))
            .await?;
        event.organisers = organisers;
        self.indexed(event).await
    }

    /// Replaces the answers to the event's schema config — its settings. Keys the schema no
    /// longer declares are the caller's to keep: this writes what it is handed.
    pub async fn set_schema_config(
        &self,
        id: &str,
        config: serde_json::Map<String, serde_json::Value>,
        actor: &Actor,
    ) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        let Some(schema) = event.schema.as_mut() else {
            bail!("event {id} runs no format");
        };
        let config = serde_json::Value::Object(config);
        // Saved as they were: nothing to write, and nothing for the history to show as a change.
        // Compared as values, so the same settings in another key order are the same.
        if schema.config == config {
            return Ok(event);
        }
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.schema.config", &config, actor.context("set_event_settings"))
            .await?;
        schema.config = config;
        self.indexed(event).await
    }

    /// Writes the days the event is run on, when they changed.
    pub async fn set_days(&self, id: &str, days: Option<EventDays>, actor: &Actor) -> Result<Option<Event>> {
        let Some(mut event) = self.get(id).await? else {
            return Ok(None);
        };
        if event.days == days {
            return Ok(Some(event));
        }
        // Untracked: derived from the rounds, whose own writes are the history.
        let _ = actor;
        event.days = days;
        self.core.set_untracked(EVENTS_NAMESPACE, id, &event).await?;
        self.indexed(event).await.map(Some)
    }

    /// Sets the slip the event prints, or (`None`) puts it back on the format's template.
    pub async fn set_print_template(&self, id: &str, template: Option<SlipTemplate>, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.print_template", &template, actor.context("set_event_print_template"))
            .await?;
        event.print_template = template;
        self.indexed(event).await
    }

    /// Sets the cards the invented station hands round.
    pub async fn set_demo_cards(&self, id: &str, cards: Vec<String>, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.demo_cards", &cards, actor.context("set_event_demo_cards"))
            .await?;
        event.demo_cards = cards;
        self.indexed(event).await
    }

    /// Records the preset an event was created from.
    pub async fn set_preset(&self, id: &str, preset: PresetRef, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        self.core
            .set_path(EVENTS_NAMESPACE, id, "$.preset", &preset, actor.context("set_event_preset"))
            .await?;
        event.preset = Some(preset);
        self.indexed(event).await
    }

    /// Adds a migration to the event's history and moves its version on.
    pub async fn record_migration(
        &self,
        id: &str,
        record: MigrationRecord,
        preset: Option<PresetRef>,
        actor: &Actor,
    ) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        if let Some(preset) = preset {
            event.preset = Some(preset);
        }
        event.add_migration(record);
        self.core
            .set(EVENTS_NAMESPACE, id, &event, actor.context("record_migration"))
            .await?;
        self.indexed(event).await
    }

    /// Every publicly readable event.
    pub async fn list_public(&self) -> Result<Vec<Event>> {
        Ok(self
            .list()
            .await?
            .into_iter()
            .filter(|e| e.visibility == crate::org::Visibility::Public)
            .collect())
    }

    /// Removes `uid`'s membership. Removing a non-member is a no-op.
    ///
    /// Refuses to remove the last owner, for the same reason as [`Self::set_member`].
    pub async fn remove_member(&self, id: &str, uid: &str, actor: &Actor) -> Result<Event> {
        let Some(mut event) = self.get(id).await? else {
            bail!("no such event: {id}");
        };
        if event.role_of(uid).is_none() {
            return Ok(event);
        }
        if event.role_of(uid) == Some(Role::Owner) && event.owner_count() == 1 {
            bail!("cannot remove the last owner of event {id}");
        }
        event.members.remove(uid);
        self.core
            .delete_path(
                EVENTS_NAMESPACE,
                id,
                &format!("$.members.{uid}"),
                actor.context_with("remove_member", json!({ "uid": uid })),
            )
            .await?;
        self.indexed(event).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_basics() {
        assert_eq!(slugify("Hello World"), "hello-world");
        assert_eq!(slugify("  Trim  Me  "), "trim-me");
        assert_eq!(slugify("Lots---of   spaces!!!"), "lots-of-spaces");
        assert_eq!(slugify("Café déjà"), "cafe-deja");
        assert_eq!(slugify("!@#$"), "");
        assert_eq!(slugify("Round 2 — Sprint"), "round-2-sprint");
    }

    #[test]
    fn europe_keeps_its_letters() {
        // The one that started this: a Hungarian race name used to come out as
        // `nyilv-nos-t-jfut-verseny`, which is not an address anybody can read out.
        assert_eq!(slugify("Nyilvános tájfutó verseny"), "nyilvanos-tajfuto-verseny");
        assert_eq!(slugify("Őszi Kupa — Ünnepi futás"), "oszi-kupa-unnepi-futas");

        assert_eq!(slugify("Großer Preis von Österreich"), "grosser-preis-von-osterreich");
        assert_eq!(slugify("Mistrovství České republiky"), "mistrovstvi-ceske-republiky");
        assert_eq!(slugify("Mistrzostwa Polski w Łodzi"), "mistrzostwa-polski-w-lodzi");
        assert_eq!(slugify("Campionatul Municipiului Constanța"), "campionatul-municipiului-constanta");
        assert_eq!(slugify("Ærø Rundt i Tromsø"), "aero-rundt-i-tromso");
        assert_eq!(slugify("Þingvellir Íslandsmót"), "thingvellir-islandsmot");
        assert_eq!(slugify("Kaunas — Šiaulių taurė"), "kaunas-siauliu-taure");
        assert_eq!(slugify("Zagrebački kros — Đakovo"), "zagrebacki-kros-dakovo");
        assert_eq!(slugify("Cœur de Provence"), "coeur-de-provence");
        assert_eq!(slugify("İstanbul Şampiyonası"), "istanbul-sampiyonasi");
        assert_eq!(slugify("A Coruña"), "a-coruna");
        // Decomposed input — an accent as a separate combining mark, which is what text
        // pasted from a Mac often is — folds the same way as the composed form.
        assert_eq!(slugify("Nyilva\u{0301}nos"), slugify("Nyilvános"));
    }

    #[test]
    fn a_script_that_is_not_a_diacritic_away_is_left_alone() {
        // Deliberate: romanising Greek or Cyrillic involves real choices, and half-doing it
        // produces worse addresses than not trying. The slug's id suffix still makes the
        // result unique — see `make_slug`.
        assert_eq!(slugify("Αθήνα"), "");
        assert_eq!(slugify("Москва"), "");
        // And a name that is half one, half the other keeps the half it can.
        assert_eq!(slugify("Αθήνα Open 2026"), "open-2026");
    }

    #[test]
    fn new_event_slug_carries_id() {
        let ev = Event::new("World Champs 2026");
        assert_eq!(ev.id.len(), 32); // simple uuid form
        assert!(ev.slug.starts_with("world-champs-2026-"));
        assert!(ev.slug.ends_with(&ev.id[..8]));
    }

    #[test]
    fn empty_name_slug_is_id_prefix() {
        let ev = Event::new("***");
        assert_eq!(ev.slug, ev.id[..8]);
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn create_get_list_delete_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("events.redb")).unwrap();
        let store = EventStore::new(core);

        let actor = Actor::user("test-actor");
        let a = store.create("Alpha Cup", &actor).await.unwrap();
        let b = store.create("Beta Relay", &actor).await.unwrap();

        let got = store.get(&a.id).await.unwrap().unwrap();
        assert_eq!(got, a);
        assert!(store.get("nonexistent").await.unwrap().is_none());

        let mut all = store.list().await.unwrap();
        all.sort_by(|x, y| x.name.cmp(&y.name));
        assert_eq!(all, vec![a.clone(), b.clone()]);

        store.delete(&a.id, &actor).await.unwrap();
        assert!(store.get(&a.id).await.unwrap().is_none());
        assert_eq!(store.list().await.unwrap(), vec![b]);
    }
}
