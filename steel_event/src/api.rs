//! Shared API DTOs and the version service.
//!
//! These types are the contract between the Rust HTTP servers (steel_app, steel_online)
//! and the `steel_ui` frontend. They are always compiled; the actual HTTP server lives
//! behind the `http` feature (see [`crate::http`]).

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

/// HTTP path of the version endpoint, shared so server and (future) clients agree.
pub const API_VERSION_PATH: &str = "/api/version";

/// HTTP path that lists mDNS-discovered LAN peers (see the `discovery` feature).
pub const PEERS_PATH: &str = "/api/peers";
/// Look for other steel machines on this network now. See `http::router_with_peers`.
pub const PEERS_SEARCH_PATH: &str = "/api/peers/search";

/// HTTP path returning the authenticated caller's identity (see the `auth` feature).
pub const ME_PATH: &str = "/api/me";

/// Base path of the event collection. Members live at `{EVENTS_PATH}/{id}/members`.
pub const EVENTS_PATH: &str = "/api/events";

/// Directory of events published to the world, readable without signing in.
///
/// A static segment under [`EVENTS_PATH`], which the router matches ahead of `{id}`, so
/// no event whose id happened to be `public` could shadow it.
pub const PUBLIC_EVENTS_PATH: &str = "/api/events/public";

/// The races the caller has starred: `GET {FAVOURITE_EVENTS_PATH}`.
///
/// A literal segment where a handle goes, like [`PUBLIC_EVENTS_PATH`] — the slug
/// middleware passes a handle it cannot resolve through untouched, so the route answers.
pub const FAVOURITE_EVENTS_PATH: &str = "/api/events/favourites";

/// Star or unstar one race: `PUT {EVENTS_PATH}/{id}/{FAVOURITE_SUFFIX}`.
pub const FAVOURITE_SUFFIX: &str = "favourite";

/// Base path of the organisation collection.
pub const ORGS_PATH: &str = "/api/organisations";

/// Directory of public organisations. Paged when asked for a page — see [`PublicOrgsAnswer`].
pub const PUBLIC_ORGS_PATH: &str = "/api/organisations/public";

/// One organisation's page, by id or slug: `GET {ORGS_PATH}/{handle}/{ORG_PROFILE_SUFFIX}`.
pub const ORG_PROFILE_SUFFIX: &str = "profile";

/// Invitations addressed to the caller's email address.
pub const ORG_INVITATIONS_PATH: &str = "/api/organisations/invitations";

/// Installed plugin bundles.
pub const PLUGINS_PATH: &str = "/api/plugins";

/// Every event format the installed plugins advertise. `GET`, any signed-in user.
pub const EVENT_SCHEMAS_PATH: &str = "/api/event-schemas";

/// The slip each event type prints. `GET` for anybody signed in — whoever is at the finish
/// has to be able to print — and `PUT`/`DELETE` for a global administrator only.
pub const PRINT_TEMPLATES_PATH: &str = "/api/print-templates";

/// SI card readouts for one event, synced up from steel_app.
pub const READOUTS_SUFFIX: &str = "readouts";

/// The audit trail of one event: `GET {EVENTS_PATH}/{id}/{CHANGES_SUFFIX}`.
pub const CHANGES_SUFFIX: &str = "changes";

/// The readiness conditions currently firing on one event, as its plugins declared them:
/// `GET {EVENTS_PATH}/{id}/{READINESS_SUFFIX}`.
pub const READINESS_SUFFIX: &str = "readiness";

/// Which machine is running an event: `GET/PUT/DELETE {EVENTS_PATH}/{id}/{MASTER_SUFFIX}`.
pub const MASTER_SUFFIX: &str = "master";

/// Changes waiting for that machine: `{EVENTS_PATH}/{id}/{QUEUE_SUFFIX}`.
pub const QUEUE_SUFFIX: &str = "queue";

/// Serde default for flags that mean "yes" when a stored document predates them.
pub(crate) fn default_true() -> bool {
    true
}

/// Who is running an event right now, as a client sees it.
///
/// A view of the stored lease rather than the lease itself: a client needs to know who
/// has it, where to reach them and how long the claim has left, and gains nothing from
/// the release bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterInfo {
    /// The fencing token. A client echoes nothing back, but seeing it change is how it
    /// knows the machine in charge was replaced rather than restarted.
    pub epoch: u64,
    /// The period of mastership this claim is. A follower's cursor names it, and a
    /// client that sees it change knows its copy is of a different run of the race.
    #[serde(default)]
    pub session_id: String,
    pub instance_id: String,
    pub instance_name: String,
    /// Where to send changes directly, when the client is on the same network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_url: Option<String>,
    /// Whether this machine takes changes through the cloud, or only from the venue's
    /// own network — see [`crate::master::MasterLease::accepts_cloud_changes`].
    ///
    /// False makes every copy served from the cloud a read-only view of the race, and a
    /// client that knows this can say so instead of offering buttons that will be
    /// refused.
    #[serde(default = "crate::api::default_true")]
    pub accepts_cloud_changes: bool,
    /// uid of the person who put this machine in charge.
    pub claimed_by: String,
    /// Their name or email, where the answering server knows one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_by_name: Option<String>,
    pub claimed_at: String,
    /// Seconds until the claim goes stale if the holder stops saying it is alive.
    pub expires_in_seconds: i64,
    /// True for a claim that was handed to this machine and that it has not yet
    /// confirmed by heartbeating.
    ///
    /// Worth showing: a handoff that was picked up and one made to a machine that is
    /// switched off look identical for the first few seconds and mean very different
    /// things. Together with the short `expires_in_seconds` of a fresh handoff, this is
    /// enough for an interface to say "waiting for that machine to answer".
    #[serde(default)]
    pub awaiting_first_heartbeat: bool,
    /// Seconds since the holder last reported in, by the answering server's clock. A borrow
    /// lasts a day without a word (`BORROW_TTL_SECONDS`), so this rather than the lapse is
    /// how somebody far away tells a machine that has gone quiet.
    #[serde(default)]
    pub heard_seconds_ago: i64,
    /// Lending, borrowed or returning — see [`crate::master::LeasePhase`]. Anything but
    /// `borrowed` means nobody takes a direct write.
    #[serde(default)]
    pub phase: crate::master::LeasePhase,
}

/// The answer to "who is running this event", including nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterState {
    /// `None` means the cloud is authoritative and clients write to it directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<MasterInfo>,
    /// Where to submit changes when there *is* a master. Always present so a client
    /// does not have to build the path itself.
    pub queue_path: String,
    /// Whether the server answering is itself the machine in charge. Lets the app's own
    /// interface know it can write directly while every other client cannot.
    #[serde(default)]
    pub is_master: bool,
    /// How many changes the master has made in this session. A follower compares it with
    /// its own cursor to know whether it is behind without pulling anything.
    #[serde(default)]
    pub head_seq: u64,
    /// The machine this one copies the race from, as it last knew it — on a venue machine
    /// that is following, never on the cloud. What its screens offer when the cloud they
    /// read from cannot be reached: the race is still running across the room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<FollowedMachine>,
}

/// A machine running a race, as a follower last saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowedMachine {
    pub instance_id: String,
    #[serde(default)]
    pub instance_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_url: Option<String>,
}

/// Resolves uids to display names: `GET {USERS_PATH}?uids=a,b,c`.
pub const USERS_PATH: &str = "/api/users";

/// Where a venue machine asks for a certificate: `/api/venue-certificates`.
pub const VENUE_CERTS_PATH: &str = "/api/venue-certificates";

/// Global-administrator surface. Non-admins get 404 on all of these.
pub const SUPER_ADMIN_OVERVIEW_PATH: &str = "/api/super-admin/overview";
/// Usage and load across the deployment, `?days=` back (1–30, default 7).
pub const SUPER_ADMIN_STATS_PATH: &str = "/api/super-admin/stats";
/// The same for one event, with its whole change history by day.
pub const SUPER_ADMIN_EVENT_STATS_PATH: &str = "/api/super-admin/events/{id}/stats";
/// The same, for the event's own managers and owners.
pub const EVENT_STATS_PATH: &str = "/api/events/{id}/stats";
/// Timings a browser measured, sent about once a minute (`PerfReport`); answers 204.
pub const PERF_PATH: &str = "/api/perf";
/// The same, about a page of one event: counted for the deployment and for the event.
pub const EVENT_PERF_PATH: &str = "/api/events/{id}/perf";
/// `POST` a page's journal entries; `GET` the event's journal as JSON lines (managers). See
/// `journal`.
pub const EVENT_JOURNAL_PATH: &str = "/api/events/{id}/journal";
/// `GET ?q=` — people in the competitor register, for filling an entry. Timekeepers and up.
pub const EVENT_REGISTRY_SEARCH_PATH: &str = "/api/events/{id}/registry";
/// `POST {people: [{key, name, club}]}` — the register's one person for each, where there is
/// exactly one. Timekeepers and up.
pub const EVENT_REGISTRY_MATCH_PATH: &str = "/api/events/{id}/registry/match";
pub const SUPER_ADMIN_ORGS_PATH: &str = "/api/super-admin/organisations";
pub const SUPER_ADMIN_EVENTS_PATH: &str = "/api/super-admin/events";
pub const SUPER_ADMIN_USERS_PATH: &str = "/api/super-admin/users";
/// Making one: `POST`, and only where the service-account key is. See
/// [`crate::firebase_accounts`] — a deployment without the key does not route this at all,
/// which is why the client reads a 404 here as "not offered" rather than as a failure.
pub const SUPER_ADMIN_ACCOUNTS_PATH: &str = "/api/super-admin/accounts";
/// Making somebody an administrator, or unmaking one:
/// `PUT /api/super-admin/users/{uid}/admin`. See [`crate::admin_grants`] for what this can
/// and cannot do — the environment's administrators are a floor it cannot dig under.
pub const SUPER_ADMIN_USER_ADMIN_PATH: &str = "/api/super-admin/users/{uid}/admin";

/// Every key on this deployment, whoever made it: `GET`, administrators only.
pub const SUPER_ADMIN_API_KEYS_PATH: &str = "/api/super-admin/api-keys";

/// The caller's own account: `GET` says whether it can be deleted now, `DELETE` deletes it.
/// steel_online only. See [`crate::account_deletion`].
pub const ME_ACCOUNT_PATH: &str = "/api/me/account";

/// The caller's own API keys: `GET` lists, `POST` makes one. See [`crate::api_keys`].
pub const ME_API_KEYS_PATH: &str = "/api/me/api-keys";

/// Withdraw one of the caller's own: `DELETE {ME_API_KEY_PATH}`.
pub const ME_API_KEY_PATH: &str = "/api/me/api-keys/{id}";

/// Withdraw one: `DELETE {SUPER_ADMIN_API_KEY_PATH}`.
pub const SUPER_ADMIN_API_KEY_PATH: &str = "/api/super-admin/api-keys/{id}";

/// Body of `POST {EVENTS_PATH}/{id}/invitations`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InviteToEvent {
    /// The address to invite. Taken as typed and lowercased; not otherwise checked.
    pub email: String,
    /// The role it grants when claimed.
    pub role: crate::rbac::Role,
}

/// Answer to `POST {EVENTS_PATH}/{id}/invitations`.
///
/// Carries the event as it now stands **and** whether steel already knows an account for
/// that address, because those are two different sentences for the organiser: "Anna will
/// have it next time she opens steel" and "nobody has signed in with that address yet — the
/// invitation waits". Neither is an error, and the second one is the ordinary case for a
/// helper who has not made an account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InvitationCreated {
    pub event: EventSummary,
    /// The name steel has for that address, when it has one at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_user: Option<String>,
    /// Whether an account is known for the address.
    pub account_exists: bool,
    /// Whether that account's address is verified.
    ///
    /// An unverified one cannot claim the invitation — see `EventStore::claim_invitation`,
    /// which refuses to hand a race to an address nobody has proven — so the page says so
    /// rather than leaving an organiser waiting for something that will not happen.
    pub email_verified: bool,
}

/// Which steel_online this machine syncs with: `GET`/`PUT /api/cloud`.
///
/// Served by **steel_app only**, and to global administrators only. See
/// [`crate::cloud_choice_http`].
pub const CLOUD_PATH: &str = "/api/cloud";

/// Whether this machine talks to the cloud at all: `PUT {CLOUD_OFFLINE_PATH}`.
///
/// A separate path from [`CLOUD_PATH`] because it is a separate decision with a different
/// gate. *Which* deployment a machine syncs with decides where a race ends up and is a
/// global administrator's call; *whether it is on the network right now* is an operating
/// switch for whoever is running the race, and gating it on administrators would put it
/// out of reach of the person standing at the finish — the only person who knows the
/// uplink has gone.
pub const CLOUD_OFFLINE_PATH: &str = "/api/cloud/offline";

/// Where this machine syncs, where that came from, and what else it could be pointed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudChoiceState {
    /// The deployment in force, or `None` when this machine keeps to itself — which
    /// includes being switched offline.
    pub current: Option<String>,
    /// Whether this machine has been switched off the network.
    #[serde(default)]
    pub offline: bool,
    /// The deployment it *would* use if it were not. Lets a screen say "offline; it would
    /// sync with production" rather than "no cloud", which is a different situation.
    #[serde(default)]
    pub configured: Option<String>,
    pub source: crate::cloud_choice::CloudSource,
    /// What `STEEL_CLOUD_URL` says, so a screen can name what clearing would fall back to.
    pub environment: Option<String>,
    /// Whether the deployment in force holds real races or is somewhere to practise.
    ///
    /// `None` when there is no cloud, or when the address came from the environment and is
    /// not one this machine offers — see `cloud_choice::kind_of`. A screen shows nothing
    /// rather than guessing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_kind: Option<crate::cloud_choice::CloudKind>,
    pub choices: Vec<crate::cloud_choice::CloudChoice>,
}

/// Body of `PUT {CLOUD_PATH}`. `url: null` clears the choice back to the environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetCloudRequest {
    #[serde(default)]
    pub url: Option<String>,
}

/// Body of `PUT {CLOUD_OFFLINE_PATH}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetOfflineRequest {
    pub offline: bool,
}

/// The authenticated caller's identity, derived from a verified Firebase ID token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserInfo {
    /// Firebase user id.
    pub uid: String,
    /// Email, if present on the token.
    pub email: Option<String>,
    /// Whether the email is verified.
    pub email_verified: bool,
    /// Display name, if present.
    pub name: Option<String>,
    /// Whether this caller is a configured global administrator.
    ///
    /// Reported so the frontend can offer the admin surface at all. It is not what
    /// grants anything — every admin route re-checks the server's own configuration.
    #[serde(default)]
    pub super_admin: bool,
    /// Whether they may act as the administrator, whatever they act as now (`crate::acting`):
    /// what the account menu offers. `super_admin` is what this request has.
    #[serde(default)]
    pub can_administer: bool,
}

/// A steel server discovered on the LAN via mDNS (`_steel._tcp`).
///
/// This is a plain DTO (always compiled) so the HTTP layer can serve it and the
/// frontend can consume it; producing them needs the `discovery` feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// Instance name advertised by the peer (the `{name}` in `{name}._steel._tcp.local.`).
    pub instance: String,
    /// mDNS hostname, e.g. `steel-laptop.local.`.
    pub host: String,
    /// Port the peer's HTTP server listens on.
    pub port: u16,
    /// Resolved IP addresses (IPv4/IPv6).
    pub addresses: Vec<IpAddr>,
    /// TXT-record metadata, e.g. `version`, `role`.
    pub properties: BTreeMap<String, String>,
}

/// One event as seen by a particular caller: the event plus *their* role on it.
///
/// The role travels with the event so the frontend can decide what to offer without a
/// second request, and cannot disagree with what the server would enforce.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSummary {
    pub id: String,
    pub name: String,
    pub slug: String,
    /// The requesting user's role on this event.
    pub role: crate::rbac::Role,
    /// Everyone with a role, so a manage-capable caller can render membership without
    /// a follow-up request.
    pub members: Vec<EventMember>,
    /// Invited by email, not yet claimed. Only an administrator of the event sees these
    /// filled in — see `summarise`.
    #[serde(default)]
    pub invitations: Vec<crate::event::EventInvitation>,
    /// Roles granted collectively through organisation membership.
    #[serde(default)]
    pub org_grants: Vec<crate::event::OrgGrant>,
    /// Who it is organised by (`Event::organiser_ids`) — not access, which is `org_grants`.
    #[serde(default)]
    pub organisers: Vec<String>,
    /// Whether any signed-in user may read this event.
    #[serde(default)]
    pub visibility: crate::org::Visibility,
    /// Public, but read only with a password (`event_password`).
    #[serde(default)]
    pub password_protected: bool,
    /// The caller reaches this event **only** as a deployment administrator — no membership,
    /// no organisation grant, not public to them otherwise — so the interface marks it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub as_super_admin: bool,
    /// Those passwords — for an owner, who sets them and hands them out; empty for everybody else.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_passwords: Vec<String>,
    /// The password a printed slip carries — the first — for anybody with a role, since the
    /// machine at the finish prints it and it is there to be handed out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slip_password: Option<String>,
    /// Whether this is an event to practise on rather than run. The interface uses it to
    /// offer the invented-data tools to anybody with a role, and to say so on the event.
    #[serde(default)]
    pub demo: bool,
    /// Where it went, while it is archived (`docs/ARCHIVING.md`): the page shows its results
    /// and offers to bring it back, and nothing else answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<crate::event::Archived>,
    /// Whether this event stays on the machine it was created on and is never synced.
    /// See [`crate::event::Event::local_only`].
    #[serde(default)]
    pub local_only: bool,
    /// Which stage card reads are landing in. See [`crate::event::Event::active_stage`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_stage: Option<String>,
    /// Whether the finish is open at all.
    #[serde(default = "default_true")]
    pub accepting_readouts: bool,
    /// When it was created, RFC3339. Empty for events stored before this was recorded.
    #[serde(default)]
    pub created_at: String,
    /// When anybody last wrote to it or anything in it — an entry, a card read, a result.
    ///
    /// Empty for an event nobody has touched since this began being recorded, which sorts
    /// it by its creation instead. See [`crate::activity`].
    #[serde(default)]
    pub touched_at: String,
    /// The plugin schema this event runs, and the config it was created with.
    #[serde(default)]
    pub schema: Option<crate::event::EventSchemaBinding>,
    /// Its pages elsewhere, by kind (`event::LINK_KINDS`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub links: std::collections::BTreeMap<String, String>,
    /// The day the event is run, `YYYY-MM-DD`, when its format records one.
    ///
    /// The same answer [`PublicEvent::date`] carries and found the same way — out of
    /// whichever config field the format marked as its date. Here as well as there because
    /// a printed slip has the race's date on it, and the alternative was every caller
    /// learning which key each format spells it with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// The first and last day it is run on, as its rounds say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<crate::event::EventDays>,
    /// The steel version that created it; `None` before versions were recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_version: Option<String>,
    /// The newest version its data was migrated to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrated_version: Option<String>,
    /// Every migration run on it, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub migrations: Vec<crate::event::MigrationRecord>,
    /// Updates that could not run by themselves when it was opened, and why — somebody has to
    /// change something by hand. Only on the one-event route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub migration_blocked: Vec<crate::migrate::Blocked>,
    /// The competitor registers it uses, by source; empty when it uses none.
    #[serde(default)]
    pub registers: Vec<String>,
    /// The preset it was created from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<crate::event::PresetRef>,
    /// Its own slip; absent, the format's template prints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_template: Option<crate::event::SlipTemplate>,
    /// The cards the invented station hands round. See [`crate::event::Event::demo_cards`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub demo_cards: Vec<String>,
}

/// `GET {PRESETS_PATH}`: the presets the caller may use; administrators write them at `{SUPER_ADMIN_PRESETS_PATH}/{id}`.
pub const PRESETS_PATH: &str = "/api/presets";
/// `DELETE`: a template of an organisation, by its staff. `POST {PRESETS_PATH}` makes one.
pub const PRESET_PATH: &str = "/api/presets/{id}";
/// `GET {PUBLIC_PRESETS_PATH}`: the presets' names and descriptions, for anybody — the front page.
pub const PUBLIC_PRESETS_PATH: &str = "/api/presets/public";
pub const SUPER_ADMIN_PRESETS_PATH: &str = "/api/super-admin/presets";

/// One page of [`EventSummary`], and how long the whole list is.
///
/// `total` is not decoration: it is what lets the interface say "showing 1–20 of 137" and
/// offer a page four at all. It is also the one part of the answer that costs a look at
/// every event — see [`crate::event_index`] — because "how many match" is a question about
/// all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventsPage {
    pub items: Vec<EventSummary>,
    pub total: usize,
}

/// What `GET {EVENTS_PATH}` answers with — and the hinge that keeps older clients working.
///
/// Two shapes because the two ends of this API are **not deployed together**: a desktop app
/// updates on its own schedule and an Android one is installed by hand, so a machine in a field
/// runs whatever release it last took against whatever the cloud has been upgraded to. Both
/// directions of that skew end the same way — `.map` of an object, or `.items` of an array, and
/// an error where the events list should be.
///
/// So the shape follows the **request**: any parameter from [`ListEventsParams`] (the interface
/// always sends `limit`) gets a page, and a bare query string gets what it always got — every
/// event it may see, as an array. Nothing that shipped before paging can tell this changed.
///
/// **The old shape keeps the old cost**, deliberately: it opens every event's document, because
/// that is the answer it promised. Not a path to send anything new down. It goes when no
/// supported release asks for it — the condition, not a date.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum EventsAnswer {
    /// The paged answer, for a caller that asked for a page.
    Page(EventsPage),
    /// Every event the caller may see, for a client that predates paging.
    Everything(Vec<EventSummary>),
}

/// One page of the public directory, and how long it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublicEventsPage {
    pub items: Vec<PublicEvent>,
    pub total: usize,
}

/// What `GET {PUBLIC_EVENTS_PATH}` answers with — array or page, by what was asked.
///
/// The same hinge as [`EventsAnswer`] and for the same reason: this route is read by clients
/// that are not deployed with the server, and a bare request must keep getting the array it
/// has always got.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum PublicEventsAnswer {
    Page(PublicEventsPage),
    Everything(Vec<PublicEvent>),
}

/// The query string `GET {EVENTS_PATH}` takes.
///
/// Every field is optional, and **whether any of them is present is itself the question**:
/// a request carrying none of them is a client that predates paging, and is answered in the
/// shape it expects. See [`EventsAnswer`].
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListEventsParams {
    /// Free text over name and slug.
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub visibility: Option<crate::org::Visibility>,
    /// Inclusive `YYYY-MM-DD` bounds on the day the race is run.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub sort: Option<crate::event_index::EventSort>,
    /// Organisation ids, comma-separated: events any of them holds a grant on.
    #[serde(default)]
    pub orgs: Option<String>,
    /// Format ids, comma-separated (`multiday`).
    #[serde(default)]
    pub formats: Option<String>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
    /// Every event that matches, not a page — what a calendar asks for a stretch of dates.
    /// `offset` and `limit` are then ignored, up to [`ALL_LIMIT`](Self::ALL_LIMIT).
    #[serde(default)]
    pub all: Option<bool>,
    /// `false` leaves practice events out; absent or `true` keeps them, as before.
    #[serde(default)]
    pub demo: Option<bool>,
    /// Only the races the caller has a part in: a role of their own, a role through an
    /// organisation they are in, or a race one of their organisations organises. What "my
    /// races" is, where the list is otherwise everything they may see — every public race.
    #[serde(default)]
    pub involved: Option<bool>,
}

impl ListEventsParams {
    /// The most `all` answers with: a ceiling for an open-ended stretch, which can reach back
    /// over a deployment's whole history. `total` says how many matched, so a client can say
    /// the list stopped short.
    pub const ALL_LIMIT: usize = 1000;

    /// Events on one page when the caller does not say. Enough to fill a screen without
    /// becoming a wall, and the number the interface used while it was paging itself.
    pub const DEFAULT_LIMIT: usize = 20;

    /// The most one request may ask for.
    ///
    /// A ceiling rather than a preference: every row costs a document read, and a caller
    /// asking for a hundred thousand is the old behaviour arriving through the new door.
    pub const MAX_LIMIT: usize = 200;

    /// Whether this request asked for a page at all.
    ///
    /// False means every parameter was absent, which is what a client built before paging
    /// sends and what decides the shape of the answer — see [`EventsAnswer`]. It is
    /// deliberately "any parameter", not "`limit` specifically": a caller that says
    /// `?q=cup` has understood the new route, and giving it the whole unfiltered list back
    /// would be a worse answer than either shape.
    pub fn asks_for_a_page(&self) -> bool {
        self.q.is_some()
            || self.visibility.is_some()
            || self.from.is_some()
            || self.to.is_some()
            || self.sort.is_some()
            || self.orgs.is_some()
            || self.formats.is_some()
            || self.offset.is_some()
            || self.limit.is_some()
            || self.all.is_some()
            || self.demo.is_some()
            || self.involved.is_some()
    }

    /// Turns the wire shape into the query the index answers, with `favourites` supplied
    /// by the caller's account rather than by the request — a star is a fact about who is
    /// asking, not a parameter they get to assert.
    pub fn into_query(
        self,
        favourites: std::collections::HashSet<String>,
    ) -> crate::event_index::EventQuery {
        // A comma-separated list off a URL, bounded: forty ids is more than any filter
        // panel offers, and a caller sending ten thousand is not filtering.
        let ids = |value: Option<String>| -> std::collections::HashSet<String> {
            value
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty() && id.len() <= 64)
                .take(40)
                .map(str::to_owned)
                .collect()
        };
        let day = |value: Option<String>| {
            value.filter(|d| d.len() == 10 && d.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        };
        crate::event_index::EventQuery {
            // Bounded and lowercased here so the index does neither per entry.
            q: self
                .q
                .map(|q| q.trim().to_lowercase())
                .map(|q| q.chars().take(100).collect())
                .unwrap_or_default(),
            q_orgs: Default::default(),
            visibility: self.visibility,
            from: day(self.from),
            to: day(self.to),
            sort: self.sort.unwrap_or_default(),
            orgs: ids(self.orgs),
            formats: ids(self.formats),
            hide_demo: self.demo == Some(false),
            favourites,
            offset: if self.all == Some(true) { 0 } else { self.offset.unwrap_or(0) },
            limit: if self.all == Some(true) {
                Self::ALL_LIMIT
            } else {
                self.limit.unwrap_or(Self::DEFAULT_LIMIT).clamp(1, Self::MAX_LIMIT)
            },
        }
    }
}

/// Body of `PUT {EVENTS_PATH}/{id}/{FAVOURITE_SUFFIX}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetFavouriteRequest {
    /// Whether the race should be starred. Idempotent either way.
    pub starred: bool,
}

/// An event as somebody with no account sees it.
///
/// A separate shape from [`EventSummary`] rather than that one with fields blanked out, which
/// carries the membership roll and org grants — every person with a role, by uid. Two types
/// means publishing something new is an edit *here*, in a struct whose name says who reads it,
/// rather than a field quietly appearing on a response that already goes to the internet.
///
/// Also returned to signed-in callers on the public routes, so an organiser opening the results
/// link sees the same page a spectator does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicEvent {
    pub id: String,
    pub name: String,
    pub slug: String,
    /// Whether this is a race to practise on rather than one that happened.
    ///
    /// Carried into the public directory because a demo event can now be published, and the
    /// one thing a spectator must not have to guess is whether the results in front of them
    /// belong to a race anybody ran.
    #[serde(default)]
    pub demo: bool,
    /// When it was created, RFC3339 — the nearest thing to a date the event holds.
    #[serde(default)]
    pub created_at: String,
    /// The format it runs, so the public page knows which plugin to mount. The binding's
    /// config goes with it: it is the organiser's answers about the *race* — how long a
    /// punishment loop is, how many go through to the final — which is what makes the
    /// published results legible.
    #[serde(default)]
    pub schema: Option<crate::event::EventSchemaBinding>,
    /// Which stage card reads are landing in, so a live page can say what is happening
    /// now rather than showing a finished-looking table mid-race.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_stage: Option<String>,
    /// Whether the reader on the master is still taking cards.
    #[serde(default = "default_true")]
    pub accepting_readouts: bool,
    /// The day the event is run, `YYYY-MM-DD`, when its format records one.
    ///
    /// Lifted out of the schema config because "when is this race" is asked from outside the
    /// format — a directory cannot put an event under *today* without it — and every format
    /// spells the key differently. The format marks its date field
    /// (`ConfigField::is_event_date`) and this reads the mark, so a format added tomorrow
    /// appears on the directory untouched.
    ///
    /// `None` when the format records no date or the organiser left it blank — a real answer,
    /// not a zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Seconds since the machine running the race last reached the cloud, when that is long
    /// enough to matter ([`VENUE_QUIET_SECONDS`]). A spectator otherwise reads the results of an
    /// hour ago as the race as it stands, while the venue goes on with no uplink. Only on the
    /// one-event route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub venue_quiet_seconds: Option<i64>,
    /// Where else the race is listed — the entry system, the federation, Livelox.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub links: std::collections::BTreeMap<String, String>,
    /// The first and last day it is run on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<crate::event::EventDays>,
    #[serde(default)]
    pub visibility: crate::org::Visibility,
    /// The organisations it is run by, as far as they are public — filled by the route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub organisers: Vec<PublicOrganiser>,
    /// Its rounds, as its format lists them — filled by the one-event route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<steel_formats::RoundInfo>,
    /// What its page says beyond this: venues, entry periods, links (`crate::event_info`).
    #[serde(default, skip_serializing_if = "crate::event_info::EventInfo::is_empty")]
    pub info: crate::event_info::EventInfo,
    /// The documents its organisers put up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<crate::event_info::EventDocument>,
    /// When its logo last changed (`GET {AVATARS_PATH}/event/{id}?v=…`), if it has one — the
    /// one-event route only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// The caller's role, when they have one: whether the competition's page offers the way
    /// into the organiser view. Filled by the route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<crate::rbac::Role>,
    /// Whether it is behind a password — its page then offers no sharing, since a link
    /// preview and its pictures stay with the races anybody may read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub password_protected: bool,
}

/// How long the machine running a race may be silent before the public page says so.
pub const VENUE_QUIET_SECONDS: i64 = 120;

/// An organisation that runs a competition, for its public page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicOrganiser {
    pub id: String,
    pub name: String,
    pub slug: String,
}

impl PublicEvent {
    /// The published face of a stored event.
    pub fn of(event: &crate::event::Event) -> Self {
        Self {
            id: event.id.clone(),
            name: event.name.clone(),
            slug: event.slug.clone(),
            demo: event.demo,
            created_at: event.created_at.clone(),
            schema: event.schema.clone(),
            active_stage: event.active_stage.clone(),
            accepting_readouts: event.accepting_readouts,
            date: event_date(event),
            venue_quiet_seconds: None,
            // The page's own, filled by the one-event route: a directory carries none of them.
            rounds: Vec::new(),
            info: Default::default(),
            documents: Vec::new(),
            logo: None,
            links: event.links.clone(),
            days: event.days.clone(),
            visibility: event.visibility,
            organisers: Vec::new(),
            role: None,
            password_protected: !event.passwords().is_empty(),
        }
    }
}

/// The day an event is run, out of whichever config field its format marked as the date.
///
/// Behind the same feature as the format registry, because there is nothing to ask
/// without it. Every build that serves this type has it; a build that does not is one
/// with no formats compiled in, where the answer is genuinely unknown rather than absent.
#[cfg(feature = "auth")]
pub(crate) fn event_date(event: &crate::event::Event) -> Option<String> {
    if let Some(days) = &event.days {
        return Some(days.first.clone());
    }
    let binding = event.schema.as_ref()?;
    let format = crate::format_host::native(&binding.plugin_id)?;
    let schema = format.schema(&binding.schema_id)?;
    let field = schema.config.iter().find(|field| field.is_event_date)?;
    let value = binding.config.get(&field.key)?.as_str()?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(not(feature = "auth"))]
pub(crate) fn event_date(_event: &crate::event::Event) -> Option<String> {
    None
}

/// One membership row: who, and what they may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventMember {
    /// Firebase uid.
    pub uid: String,
    pub role: crate::rbac::Role,
}

/// Body of `POST {EVENTS_PATH}`.
// `serde_json::Value` in the config is not `Eq`, so this request type stops at `PartialEq`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateEventRequest {
    pub name: String,
    /// Which plugin schema the event runs. Required by the server: an event with no
    /// format has nothing to do.
    #[serde(default)]
    pub schema: Option<EventSchemaSelection>,
    /// The club putting the event on, when there is one.
    ///
    /// Optional, and only meaningful alongside a format that declares a default grant —
    /// naming it is what lets the format seat the organising club on the event, instead
    /// of leaving the creator alone on it to add colleagues by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organisation_id: Option<String>,
    /// Every club putting it on, in the order to name them — `organisation_id` is the older,
    /// single form. Each one the creator belongs to is seated as `organisation_id` is; the
    /// others are named only, since nobody may hand a club they are not in a role.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub organisation_ids: Vec<String>,
    /// Create it as a demo — something to practise on. See [`crate::event::Event::demo`].
    #[serde(default)]
    pub demo: bool,
    /// Create it as an event that stays on this machine. See
    /// [`crate::event::Event::local_only`].
    ///
    /// Only meaningful when asked of a steel_app: the cloud refuses it, because an event
    /// created *in* the cloud that is never synced anywhere is not a local event, it is
    /// an event nobody can reach.
    #[serde(default)]
    pub local_only: bool,
    /// The rounds it starts with, as the format's round documents. Empty: the preset's, or
    /// where it has none the format's own start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<serde_json::Map<String, serde_json::Value>>,
    /// Whether a championship starts with the categories usually run beside it as well. Not said, yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_categories: Option<bool>,
    /// A preset whose settings fill in what `schema.config` does not answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
}

/// The schema chosen at event creation, with the organiser's answers to its config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSchemaSelection {
    pub plugin_id: String,
    pub schema_id: String,
    /// Raw answers, keyed by config field. Validated and normalised server-side against
    /// the plugin's declared fields before anything is stored.
    #[serde(default)]
    pub config: serde_json::Value,
}

/// One event format on offer, flattened across every installed plugin.
///
/// This is what the "create an event" form is drawn from, so it carries the plugin's
/// identity as well as the schema's — two plugins may both offer a "single race".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSchemaOption {
    pub plugin_id: String,
    pub plugin_name: String,
    pub plugin_version: String,
    /// Schema id, unique within the plugin.
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// What the organiser is asked. Rendered by the client, validated by the server.
    pub config: Vec<steel_formats::ConfigField>,
    /// The access an event on this format grants its organising club, so the create-event
    /// form can say what picking it will do before it is picked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_access: Option<steel_formats::DefaultOrgGrant>,
    /// Locales the providing bundle ships a catalogue for.
    #[serde(default)]
    pub locales: Vec<String>,
    /// Whether the create-event form offers it, marks it unfinished, or leaves it out.
    #[serde(default)]
    pub offer: steel_formats::SchemaOffer,
    /// The steps its questions are asked in, and what an event on it will do, in sentences.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<steel_formats::SettingStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary: Vec<steel_formats::SummaryLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_sets: Option<steel_formats::RuleSets>,
}

/// Body of `POST {EVENTS_PATH}/{id}/settings/check` and `PUT {EVENTS_PATH}/{id}/settings`:
/// the event's settings as the page holds them, raw, like the create form's answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSettingsRequest {
    pub config: serde_json::Value,
    /// What rounds are to answer for themselves, by round id: asked about with the rest, and
    /// written by the page as ordinary changes to the rounds.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub rounds: serde_json::Map<String, serde_json::Value>,
    /// The organiser has seen the consequences and saves anyway. A save without it is
    /// refused (409, `consequences`) whenever there are any.
    #[serde(default)]
    pub confirmed: bool,
    /// The preset to make the event's base, when it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
}

/// What saving would store, and what it would do to what the event holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSettingsCheck {
    pub config: serde_json::Map<String, serde_json::Value>,
    pub consequences: Vec<steel_formats::SettingConsequence>,
}

/// Body of `PATCH {EVENTS_PATH}/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameEventRequest {
    pub name: String,
}

/// Body of `PUT {EVENTS_PATH}/{id}/links`: every link the event keeps, by kind. One left out
/// or empty is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetEventLinksRequest {
    pub links: std::collections::BTreeMap<String, String>,
}

/// Body of `PUT {EVENTS_PATH}/{id}/organisers` — organisation ids, in the order to name them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetEventOrganisersRequest {
    pub organisers: Vec<String>,
}

/// Body of `PUT {EVENTS_PATH}/{id}/members/{uid}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetMemberRequest {
    pub role: crate::rbac::Role,
}

/// One organisation as seen by a member, with their own role.
///
/// `invitations` and `join_requests` are populated only for callers who can act on
/// them; ordinary members receive empty lists rather than a roster of who is pending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgSummary {
    pub id: String,
    pub name: String,
    /// `BSTK` — `crate::org::Organisation::short_name`.
    #[serde(default)]
    pub short_name: String,
    pub slug: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub website: String,
    pub visibility: crate::org::Visibility,
    /// The requesting user's role in this organisation.
    pub role: crate::org::OrgRole,
    pub members: Vec<OrgMember>,
    pub invitations: Vec<OrgInvitation>,
    pub join_requests: Vec<OrgJoinRequest>,
}

/// One organisation membership row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgMember {
    pub uid: String,
    pub role: crate::org::OrgRole,
}

/// A pending invitation, as shown to someone who can manage members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgInvitation {
    pub email: String,
    pub role: crate::org::OrgRole,
    pub created_at: String,
}

/// A pending request to join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgJoinRequest {
    pub uid: String,
    pub email: Option<String>,
    pub created_at: String,
}

/// `GET {ORGS_PATH}/{handle}/{ORG_PUBLIC_SUFFIX}` — an organisation's public page, for anybody.
pub const ORG_PUBLIC_SUFFIX: &str = "public";

/// An organisation's public page: who it is, and the competitions anybody may read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgPublicPage {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub short_name: String,
    pub slug: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub website: String,
    pub visibility: crate::org::Visibility,
    pub member_count: usize,
    /// The caller's role in it, when they are a member (an administrator reads as owner):
    /// whether the page offers the way into managing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<crate::org::OrgRole>,
    /// Its public competitions, newest day first — no demos, none behind a password.
    pub competitions: Vec<PublicEvent>,
}

/// An organisation as seen by someone who is *not* a member: the public directory and
/// the caller's pending invitations. Carries no membership or pending detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicOrgSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub short_name: String,
    pub slug: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub website: String,
    pub member_count: usize,
    /// Whether the caller already has a join request pending here.
    pub requested: bool,
    /// The caller's role, when they are a member. Absent everywhere but the paged
    /// directory and the profile, which are the two answers that include members' own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<crate::org::OrgRole>,
    /// Whether an invitation to the caller's address is waiting here.
    #[serde(default)]
    pub invited: bool,
}

/// The query string `GET {PUBLIC_ORGS_PATH}` takes.
///
/// The same hinge as [`ListEventsParams`]: a request carrying none of these predates paging
/// and gets what it always got — see [`PublicOrgsAnswer`].
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListPublicOrgsParams {
    /// Free text over name and slug, case-insensitive.
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
}

impl ListPublicOrgsParams {
    pub const DEFAULT_LIMIT: usize = 20;
    pub const MAX_LIMIT: usize = 200;

    pub fn asks_for_a_page(&self) -> bool {
        self.q.is_some() || self.offset.is_some() || self.limit.is_some()
    }
}

/// One page of the public organisation directory, and how long it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicOrgsPage {
    pub items: Vec<PublicOrgSummary>,
    pub total: usize,
}

/// What `GET {PUBLIC_ORGS_PATH}` answers with — array or page, by what was asked.
///
/// A bare request is a client from before paging (the events list on an older app reads
/// this to name organisers), and keeps its old answer: every public organisation the caller
/// is *not* in, as an array. A paged request gets every public organisation, members' own
/// included and marked with [`PublicOrgSummary::role`].
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum PublicOrgsAnswer {
    Page(PublicOrgsPage),
    Everything(Vec<PublicOrgSummary>),
}

/// Body of `POST {ORGS_PATH}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateOrgRequest {
    pub name: String,
    /// Required from a page that knows about it; an older one that sends none gets one made
    /// from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    pub visibility: crate::org::Visibility,
}

/// Body of `PATCH {ORGS_PATH}/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameOrgRequest {
    /// Absent leaves the name as it is — a request changing only the description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
}

/// Body of `PUT {ORGS_PATH}/{id}/visibility`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetVisibilityRequest {
    pub visibility: crate::org::Visibility,
}

/// Body of the org member and join-approval routes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetOrgMemberRequest {
    pub role: crate::org::OrgRole,
}

/// Body of `POST {ORGS_PATH}/{id}/invitations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteRequest {
    pub email: String,
    pub role: crate::org::OrgRole,
}

/// Body of the event org-grant routes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetOrgGrantRequest {
    pub org_id: String,
    pub min_org_role: crate::org::OrgRole,
    pub event_role: crate::rbac::Role,
}

/// Body of `DELETE {EVENTS_PATH}/{id}/org_grants`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveOrgGrantRequest {
    pub org_id: String,
}

/// A user as shown to other signed-in users.
///
/// Deliberately no email address: any authenticated caller can resolve any uid, so this
/// must carry only what is needed to recognise a teammate in a member list. Emails are
/// visible to organisation admins through invitations, which they issued themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicUser {
    pub uid: String,
    /// Display name, or `None` if the provider never supplied one.
    pub name: Option<String>,
    pub picture: Option<String>,
    /// For an account with no name — an email-and-password sign-up — what its address says
    /// before the `@`, so a member list shows "test.play" rather than an id. The address
    /// itself is not given to everybody signed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_name: Option<String>,
    /// The whole address — for a deployment administrator only, who sees it anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Their nickname and tag, `KovacsAnna#000`, once they have a name or nickname
    /// (`crate::person`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
}

/// Deployment-wide counts for the administrator overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOverview {
    pub organisations: usize,
    pub public_organisations: usize,
    pub events: usize,
    pub public_events: usize,
    pub pending_invitations: usize,
    pub pending_join_requests: usize,
}

/// One hour of usage and load. See `docs/STATISTICS.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsHour {
    /// `2026-10-14T13`, UTC.
    pub hour: String,
    pub requests: u64,
    pub writes: u64,
    pub card_reads: u64,
    pub client_errors: u64,
    pub server_errors: u64,
    pub users: usize,
    pub latency_ms_avg: Option<f64>,
    pub latency_ms_p95: Option<f64>,
}

/// A whole window of [`StatsHour`]s at once; `users` is distinct people, not a sum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsTotals {
    pub requests: u64,
    pub writes: u64,
    pub card_reads: u64,
    pub client_errors: u64,
    pub server_errors: u64,
    pub users: usize,
    pub latency_ms_avg: Option<f64>,
    pub latency_ms_p50: Option<f64>,
    pub latency_ms_p95: Option<f64>,
    pub latency_ms_p99: Option<f64>,
}

/// Calls to one route (`GET /api/events/{id}/…`) or one format function (`multiday.results`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsTally {
    pub name: String,
    pub count: u64,
    /// Server errors for a route, failures for a function.
    pub errors: u64,
    pub ms_avg: f64,
    pub ms_max: f64,
    pub ms_sum: f64,
    /// Documents a function was handed, on average. Zero for routes.
    pub documents_avg: f64,
    /// Storage calls a request made, and the time in them, on average (`stats::Cost`).
    #[serde(default)]
    pub storage_calls_avg: f64,
    #[serde(default)]
    pub storage_ms_avg: f64,
    /// Body sizes, on average: the request's, and the answer's before compression.
    #[serde(default)]
    pub bytes_in_avg: f64,
    #[serde(default)]
    pub bytes_out_avg: f64,
    /// Time long polls spent waiting on purpose, summed — not in `ms_sum`.
    #[serde(default)]
    pub waited_ms_sum: f64,
    /// A route's calls by what was asked for (`collection=competitors`), most total time
    /// first. Empty for a route with no such parameter, and for format functions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<StatsTally>,
}

/// Body of `POST {EVENTS_PATH}/{id}/stats/machine` — a machine's own figures for the event,
/// by hour (`stats::Bucket`), under its instance id.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MachineStatsUpload {
    pub instance_id: String,
    pub hours: std::collections::BTreeMap<String, crate::stats::Bucket>,
}

/// `POST {EVENTS_PATH}/{id}/stats/machine` — where a machine sends what it counted.
pub const EVENT_MACHINE_STATS_PATH: &str = "/api/events/{id}/stats/machine";

/// A quantity over the window: how often it was seen, its total, average and largest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsMeasure {
    pub name: String,
    pub count: u64,
    pub sum: f64,
    pub avg: f64,
    pub max: f64,
}

/// One timing the browsers measured, over the window. Quantiles are upper bounds, as precise
/// as `stats::CLIENT_BOUNDS_MS`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsClientMetric {
    pub name: String,
    pub count: u64,
    pub ms_avg: f64,
    pub ms_p75: Option<f64>,
    pub ms_p95: Option<f64>,
    pub ms_max: f64,
}

/// `POST {PERF_PATH}` / `{EVENT_PERF_PATH}` — milliseconds per metric since the last report.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PerfReport {
    #[serde(default)]
    pub metrics: std::collections::BTreeMap<String, Vec<f64>>,
}

/// Somebody who made requests in the window, and in how many of its hours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsUser {
    pub uid: String,
    pub name: Option<String>,
    pub email: Option<String>,
    pub hours: usize,
}

/// One scope's window: the hours, their sum, and what the time went on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsReport {
    pub since: String,
    pub hours: Vec<StatsHour>,
    pub totals: StatsTotals,
    /// Most total time first.
    pub routes: Vec<StatsTally>,
    pub formats: Vec<StatsTally>,
    /// What the browsers measured, by name.
    #[serde(default)]
    pub client: Vec<StatsClientMetric>,
    /// How long the race took to travel between the cloud and the machine running it — see
    /// `stats::SYNC_METRICS`. Empty while no machine has run it.
    #[serde(default)]
    pub sync: Vec<StatsClientMetric>,
    /// Quantities that are not times — `stats::measure`.
    #[serde(default)]
    pub measures: Vec<StatsMeasure>,
    /// Work no request waited for — `stats::background`. Most total time first.
    #[serde(default)]
    pub background: Vec<StatsTally>,
    /// What the machines running this race (or, for the deployment, every race) counted
    /// themselves and sent up — `stats::store_machine_hours`. Absent when none has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Box<StatsReport>>,
    /// Writes by command, and station cards by outcome; most done first.
    #[serde(default)]
    pub commands: Vec<StatsUsage>,
    /// Controls pressed, `"{screen} · {dialog} › {name}"`.
    #[serde(default)]
    pub presses: Vec<StatsUsage>,
    /// Screens opened.
    #[serde(default)]
    pub screens: Vec<StatsUsage>,
    /// Most hours first.
    pub users: Vec<StatsUser>,
}

/// How often one thing was done in a window, how often it failed, and by how many people.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsUsage {
    pub name: String,
    pub count: u64,
    pub failed: u64,
    pub users: usize,
}

/// One event's share of the deployment's window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsEventRow {
    pub id: String,
    pub name: String,
    pub requests: u64,
    pub writes: u64,
    pub card_reads: u64,
    pub users: usize,
    pub server_errors: u64,
    pub ms_sum: f64,
}

/// What the deployment holds now, beside the overview's counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeploymentSnapshot {
    pub events: usize,
    pub public_events: usize,
    pub demo_events: usize,
    pub organisations: usize,
    /// Accounts that have signed in at least once.
    pub users_known: usize,
    /// Events written to in the last day, week and month.
    pub active_day: usize,
    pub active_week: usize,
    pub active_month: usize,
    /// Events per format id; `none` for an event without one.
    pub by_format: BTreeMap<String, usize>,
}

/// `GET {SUPER_ADMIN_STATS_PATH}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalStats {
    pub snapshot: DeploymentSnapshot,
    pub report: StatsReport,
    /// Busiest first.
    pub events: Vec<StatsEventRow>,
}

/// How many documents one collection of an event holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionCount {
    pub collection: String,
    pub documents: usize,
}

/// What one event holds now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSnapshot {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub format: Option<String>,
    pub schema: Option<String>,
    pub demo: bool,
    pub visibility: crate::org::Visibility,
    pub members: usize,
    pub collections: Vec<CollectionCount>,
    pub card_reads: usize,
    /// When it was last written to, RFC3339; `None` if nothing recorded it.
    pub last_touched: Option<String>,
}

/// `GET {SUPER_ADMIN_EVENT_STATS_PATH}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventStats {
    pub snapshot: EventSnapshot,
    pub report: StatsReport,
    /// The whole change trail per day, which reaches back before statistics were recorded.
    pub history: Vec<crate::audit::DailyChanges>,
}

/// One organisation as an administrator sees it — including ones they do not belong to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminOrgSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub short_name: String,
    pub slug: String,
    pub visibility: crate::org::Visibility,
    pub member_count: usize,
    pub invitation_count: usize,
    pub join_request_count: usize,
    /// The administrator's own role here, if they happen to be a member.
    pub own_role: Option<crate::org::OrgRole>,
}

/// One event as an administrator sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminEventSummary {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub visibility: crate::org::Visibility,
    pub member_count: usize,
    pub org_grant_count: usize,
    pub own_role: Option<crate::rbac::Role>,
    /// The day it is run, where its format records one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// When it was last worked on.
    #[serde(default)]
    pub touched_at: String,
}

/// The query string of the administrators' lists (`/api/super-admin/{users,organisations,events}`).
///
/// Any of them given asks for one page ([`AdminPage`]); none, the whole list as an array, which
/// the add-a-person picker still takes.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AdminListParams {
    /// Free text: name, slug, email or uid, as the list has them.
    #[serde(default)]
    pub q: Option<String>,
    /// `public` or `private`, for organisations and events.
    #[serde(default)]
    pub visibility: Option<crate::org::Visibility>,
    /// Users: `admins` or `never_signed_in`. Organisations and events: `mine`, where the
    /// administrator holds a role.
    #[serde(default)]
    pub only: Option<String>,
    /// Users: `last_seen` (default), `first_seen`, `name`. Organisations: `name` (default),
    /// `members`. Events: `recent` (default), `date`, `date_asc`, `name`.
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
}

impl AdminListParams {
    pub fn paged(&self) -> bool {
        self.q.is_some() || self.visibility.is_some() || self.only.is_some() || self.sort.is_some() || self.offset.is_some() || self.limit.is_some()
    }

    /// The text filter, lowercased; empty for none.
    pub fn needle(&self) -> String {
        self.q.as_deref().unwrap_or_default().trim().to_lowercase()
    }

    /// The window: from `offset`, at most `limit` (default 50, at most 500).
    pub fn window(&self) -> (usize, usize) {
        (self.offset.unwrap_or(0), self.limit.unwrap_or(50).clamp(1, 500))
    }
}

/// One page of an administrators' list, and how long the whole (filtered) list is.
#[derive(Debug, Clone, Serialize)]
pub struct AdminPage<T> {
    pub items: Vec<T>,
    pub total: usize,
}

/// A page when one was asked for, everything otherwise — [`AdminListParams`].
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum AdminAnswer<T> {
    Page(AdminPage<T>),
    Everything(Vec<T>),
}

impl<T> AdminAnswer<T> {
    /// `rows` already filtered and ordered: cut to the window when a page was asked for.
    pub fn of(params: &AdminListParams, rows: Vec<T>) -> Self {
        if !params.paged() {
            return Self::Everything(rows);
        }
        let (offset, limit) = params.window();
        let total = rows.len();
        Self::Page(AdminPage { items: rows.into_iter().skip(offset).take(limit).collect(), total })
    }
}

/// One person as an administrator sees them.
///
/// Carries the **email**, which [`PublicUser`] deliberately does not: that answers "what is this
/// uid called" for any signed-in caller, this answers "who has used this deployment" for
/// somebody allowed to know.
///
/// The counts are memberships, not activity, and `last_seen` moves when the *claims on a token
/// change* rather than when a page is loaded ([`crate::user::UserStore::record`] skips the write
/// when nothing differs) — so it is labelled "last learned something new", not a login time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUserSummary {
    pub uid: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub name: Option<String>,
    pub picture: Option<String>,
    pub first_seen: String,
    pub last_seen: String,
    /// Organisations this uid is a member of, at any role.
    pub organisation_count: usize,
    /// Events this uid is a member of directly — an event reached through an
    /// organisation grant is not counted, because that is the organisation's membership
    /// and it is already in the column beside it.
    pub event_count: usize,
    /// Whether this uid is a global administrator, by configuration or by grant.
    pub super_admin: bool,
    /// Which of the two, when they are one at all.
    ///
    /// The page needs the difference: a configured administrator cannot be removed from
    /// the application — the environment puts them back on the next restart — so offering
    /// a button that appears to would be a lie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin_source: Option<crate::admin_grants::AdminSource>,
    /// Whether this account was created by an administrator and has not signed in since.
    ///
    /// The row shows it, because `first_seen` for such an account is when it was *made*
    /// rather than when anybody turned up, and a time presented as the latter would be a
    /// small lie that costs somebody a support conversation.
    #[serde(default)]
    pub never_signed_in: bool,
}

/// One API key as an administrator sees it — mirrors [`crate::api_keys::ApiKey`] **minus
/// the hash**.
///
/// The stored record keeps a SHA-256 of the secret, and there is no reason for it to leave
/// the server: a hash cannot call anything, but it is the one value an offline guess could
/// be run against, and a list of them on an administrator's screen is a list in their
/// browser's cache. What a person needs to identify a row is the name and the visible
/// prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiKeySummary {
    pub id: String,
    pub name: String,
    /// The recognisable head of the secret, already formatted for showing.
    pub prefix: String,
    pub created_at: String,
    /// Who made it, and whom it acts as.
    pub created_by: String,
    /// The most it may do on an event. `None` is a key from before keys were checked, which
    /// opens nothing.
    pub role: Option<crate::rbac::Role>,
    pub event_id: Option<String>,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
}

impl ApiKeySummary {
    pub(crate) fn of(key: crate::api_keys::ApiKey) -> Self {
        Self {
            prefix: key.display_prefix(),
            id: key.id,
            name: key.name,
            created_at: key.created_at,
            created_by: key.created_by,
            role: key.role,
            event_id: key.event_id,
            expires_at: key.expires_at,
            last_used_at: key.last_used_at,
        }
    }
}

/// The register of competitors: `GET` lists the sources imported so far.
pub const SUPER_ADMIN_REGISTRY_PATH: &str = "/api/super-admin/registry";
/// `POST` an IOF competitor list or OE's archive CSV as the body: that file's people in one source.
pub const SUPER_ADMIN_REGISTRY_IMPORT_PATH: &str = "/api/super-admin/registry/{source}/import";
/// `DELETE` — empty one source of the register: every person and every import of it.
pub const SUPER_ADMIN_REGISTRY_SOURCE_PATH: &str = "/api/super-admin/registry/{source}";
/// `POST` a grid query over every source's people.
pub const SUPER_ADMIN_REGISTRY_QUERY_PATH: &str = "/api/super-admin/registry/query";
/// One page of an administrators' list — `users`, `organisations` or `events` — for the shared
/// grid. Under `grid/` because `users/query` would be taken for a user called "query".
pub const SUPER_ADMIN_GRID_QUERY_PATH: &str = "/api/super-admin/grid/{list}/query";
/// What one column of an administrators' list holds, for the grid's filter.
pub const SUPER_ADMIN_GRID_VALUES_PATH: &str = "/api/super-admin/grid/{list}/values";
/// `POST` for one column's values, for the grid's filters.
pub const SUPER_ADMIN_REGISTRY_VALUES_PATH: &str = "/api/super-admin/registry/values";
/// The deployment's Redis and container app, from Azure Monitor (`crate::monitoring`).
pub const SUPER_ADMIN_MONITORING_PATH: &str = "/api/super-admin/monitoring";

/// Body of `POST {ME_API_KEYS_PATH}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateApiKeyRequest {
    /// What to call it: "Claude", "club website", "hall scoreboard".
    pub name: String,
    /// The most it may do: `viewer` (the default), `timekeeper` or `manager`.
    #[serde(default = "viewer")]
    pub role: crate::rbac::Role,
    /// Limit it to one event, by id or slug.
    #[serde(default)]
    pub event_id: Option<String>,
    /// RFC3339. Absent never expires.
    #[serde(default)]
    pub expires_at: Option<String>,
}

fn viewer() -> crate::rbac::Role {
    crate::rbac::Role::Viewer
}

/// Answer to `POST {ME_API_KEYS_PATH}` — **the only time the secret exists**.
///
/// Nothing stores it, so this response is the one and only copy. The interface says so
/// plainly, because a key silently lost is a key somebody revokes and reissues in a hurry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedApiKey {
    #[serde(flatten)]
    pub key: ApiKeySummary,
    /// The full secret, shown once and never recoverable.
    pub secret: String,
}

/// Body of `PUT {SUPER_ADMIN_USER_ADMIN_PATH}`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SetAdmin {
    /// Whether this person should be a global administrator.
    pub admin: bool,
}

/// Body of `PUT {EVENTS_PATH}/{id}/readouts_into`.
///
/// Both parts of one decision — which round the finish is feeding, and whether it is open
/// at all — because they are made together: closing the finish to move from one round to
/// the next is one action at the desk, not two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetReadoutRoutingRequest {
    /// The stage to stamp on cards read from now on. `None` clears it.
    #[serde(default)]
    pub active_stage: Option<String>,
    /// Whether to accept card reads at all.
    #[serde(default = "default_true")]
    pub accepting_readouts: bool,
}

/// Body of `PUT {EVENTS_PATH}/{id}/visibility`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetEventVisibilityRequest {
    pub visibility: crate::org::Visibility,
}

/// Body of `PUT {EVENTS_PATH}/{id}/public_password`: every password, none for no protection.
/// `password` (one, or null) is what 0.8.62's interface sends, and is read as a list of one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetEventPasswordRequest {
    #[serde(default)]
    pub passwords: Option<Vec<String>>,
    #[serde(default)]
    pub password: Option<String>,
}

/// Body of `PUT {EVENTS_PATH}/{id}/demo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetEventDemoRequest {
    pub demo: bool,
}

/// Response body of [`API_VERSION_PATH`]: the running workspace version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    /// Semantic version string, e.g. `"0.1.0"`.
    pub version: String,
    /// Which *build* of that version this is, e.g. `"0.1.1-alpha.631c3b5"` — absent for
    /// one built by hand.
    ///
    /// Separate from `version` on purpose. The version is what compatibility is decided
    /// on and it must stay plain semver: a prerelease suffix sorts *below* the release it
    /// came from, so folding the commit into `version` would quietly make every alpha
    /// look older than the version it was built from. This field answers the other
    /// question — which commit is actually running — and nothing compares it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// The cloud this machine syncs with, when it has one. Absent on the cloud itself.
    ///
    /// Here because a client sometimes has to reach the cloud *directly* and cannot work
    /// out where it is: the Android app is loaded from its own bundle, so a relative
    /// request goes to the bundle rather than to any server, and pairing has to reach the
    /// one machine that mints sessions. Asking the app it is talking to is how it finds
    /// out, so the address is configuration on the machine rather than a build-time
    /// constant baked into an APK.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<String>,
    /// Whether that deployment holds real races or is somewhere to practise.
    ///
    /// Here as well as on `/api/cloud` because this is the route every page already asks,
    /// on every surface — so a badge saying which deployment somebody is looking at costs
    /// no extra request and appears on the venue phone and the cloud's own pages too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_kind: Option<crate::cloud_choice::CloudKind>,
    /// The `Content-Encoding`s this server takes on a request body — `["gzip"]` from the
    /// release that started unpacking them (`http::serve_router_for`).
    ///
    /// Asked before sending one, because the two ends are not deployed together: a laptop a
    /// release ahead of its cloud would otherwise send a body the cloud cannot read. Absent
    /// means none, which is what every older server says by saying nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub request_encodings: Vec<String>,
    /// The oldest client this server still answers (`crate::compat`). Absent from a server
    /// older than the rule, which refuses nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_supported: Option<String>,
}

impl VersionInfo {
    /// The version compiled into this binary. Because every workspace crate sets
    /// `version.workspace = true`, this is the single workspace version — identical
    /// whether served by steel_app or steel_online.
    pub fn current() -> Self {
        Self {
            version: current_version().to_string(),
            build: build_id().map(Into::into),
            // Whichever deployment this machine is actually pointed at, so a client
            // that reads the address off here follows a switch rather than the value the
            // process happened to start with.
            cloud: crate::cloud_choice::resolved(),
            // The deployment this answer is *about*: the one a machine syncs with, or —
            // on steel_online, which points at nothing — the one this server says it is.
            cloud_kind: crate::cloud_choice::resolved()
                .as_deref()
                .and_then(crate::cloud_choice::kind_of)
                .or_else(crate::cloud_choice::own_kind),
            request_encodings: if cfg!(feature = "http") {
                vec!["gzip".into()]
            } else {
                Vec::new()
            },
            oldest_supported: Some(crate::compat::oldest_supported(&current_version()).to_string()),
        }
    }
}

/// The build identifier baked in at compile time, if this binary was built by a pipeline.
///
/// Read from `STEEL_BUILD` with [`option_env!`] rather than at run time, so the answer
/// travels with the artefact: a Windows .exe copied onto a laptop at a venue still says
/// which commit it came from, and there is no environment to get it wrong.
pub fn build_id() -> Option<&'static str> {
    option_env!("STEEL_BUILD")
}

/// The workspace version as a parsed [`semver::Version`].
///
/// Reads `CARGO_PKG_VERSION` (the workspace version) and parses it; panics only if the
/// compiled-in version is not valid semver, which cannot happen for a Cargo version.
pub fn current_version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION is always valid semver")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_matches_cargo_version() {
        assert_eq!(VersionInfo::current().version, env!("CARGO_PKG_VERSION"));
        // Parses as semver and round-trips.
        assert_eq!(current_version().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn version_info_serializes_flat() {
        let json = serde_json::to_string(&VersionInfo {
            version: "1.2.3".into(),
            build: None,
            cloud: None,
            cloud_kind: None,
            request_encodings: Vec::new(),
            oldest_supported: None,
        })
        .unwrap();
        assert_eq!(json, r#"{"version":"1.2.3"}"#);
    }

    #[test]
    fn build_id_is_reported_when_present_and_omitted_when_not() {
        // Absent is the hand-built case, and it must stay absent from the JSON rather
        // than appear as null: a client showing "build: null" next to a version is worse
        // than one showing nothing.
        let hand = serde_json::to_string(&VersionInfo {
            version: "1.2.3".into(),
            build: None,
            cloud: None,
            cloud_kind: None,
            request_encodings: Vec::new(),
            oldest_supported: None,
        })
        .unwrap();
        assert!(!hand.contains("build"));

        let built = serde_json::to_string(&VersionInfo {
            version: "1.2.3".into(),
            build: Some("1.2.3-alpha.abc1234".into()),
            cloud: None,
            cloud_kind: None,
            request_encodings: Vec::new(),
            oldest_supported: None,
        })
        .unwrap();
        assert_eq!(
            built,
            r#"{"version":"1.2.3","build":"1.2.3-alpha.abc1234"}"#
        );
    }

    #[test]
    fn version_stays_plain_semver_even_for_a_pipeline_build() {
        // The point of keeping the two apart: whatever the build identifier says, the
        // version compared for compatibility is the release version, not something that
        // sorts below it.
        let v = VersionInfo::current();
        assert!(semver::Version::parse(&v.version).unwrap().pre.is_empty());
    }
}
