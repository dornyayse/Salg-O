//! steel_event — the service layer that manages one-or-many events.
//!
//! Built on [`steel_core`] (the tracked database layer) and [`steel_si`] (native
//! SPORTident comms). This first slice provides the [`Event`] database entity and a
//! thin [`EventStore`] over a [`Core`](steel_core::Core).

pub use anyhow;
pub use anyhow::Result;

mod event;
pub use event::{Event, EventSchemaBinding, EventStore, OrgGrant, EVENTS_NAMESPACE};

/// Who changed what: the actor recorded on every tracked write, and the audit trail
/// read back out of the change log.
pub mod audit;
pub mod loans;
pub mod machine_name;
/// What the server spends its time on, in Prometheus's text format.
pub mod metrics;
#[cfg(feature = "auth")]
pub mod stats;
/// What happened on an event, by tab and in order, for replaying a race day.
#[cfg(feature = "auth")]
pub mod journal;
/// `ETag` and `304` for every JSON `GET`, so a poll that changed nothing sends nothing.
#[cfg(feature = "auth")]
pub mod etag;
pub use audit::{Actor, ChangeActor, ChangePage, ChangeRecord, ChangeSource, Page};
#[cfg(feature = "auth")]
pub use audit::{attach_audit, event_changes};

/// When each event was last worked on, for a list ordered by what somebody is using.
pub mod activity;
pub mod history_authors;

/// Keys that let a program call steel as the person who made them, never as more.
#[cfg(feature = "auth")]
pub mod api_keys;
#[cfg(feature = "auth")]
mod api_keys_http;

/// `GET /api/openapi.json`: the routes outside callers use, described.
pub mod openapi;

/// The Model Context Protocol endpoint: steel as tools an assistant can call.
#[cfg(feature = "auth")]
pub mod mcp;
#[cfg(feature = "auth")]
pub mod machine_socket;

/// The deployment's register of competitors from a federation's database, kept by source.
pub mod registry;
pub mod registry_csv;

/// The ordered, compact index the events list is narrowed, sorted and paged from, so
/// answering "the first twenty" costs twenty documents rather than every event ever run.
pub mod event_index;

/// The races somebody starred, on their account rather than in one browser — because the
/// server now decides which page a race lands on, and a star it cannot see lifts nothing.
pub mod favourites;

/// The machine's own identity, for a venue laptop with no account and no internet.
/// One machine letting another one in: the gate on machine-to-machine traffic.
pub mod connections;
/// Asking to be let in, answering that, and the gate that refuses everything else.
#[cfg(all(feature = "http", feature = "auth"))]
pub mod connections_http;
pub mod local_operator;
pub use local_operator::LocalOperator;

mod org;
pub mod testers;
pub use org::{
    normalise_email, Invitation, JoinRequest, OrgRole, OrgStore, Organisation, Visibility,
    ORGS_NAMESPACE,
};

#[cfg(feature = "auth")]
pub mod access;
#[cfg(feature = "auth")]
pub use access::{effective_role, Caller, OrgMemberships};

mod rbac;
pub use rbac::Role;

#[cfg(feature = "auth")]
mod user;
#[cfg(feature = "auth")]
pub use user::{attach_users, UserProfile, UserStore, USERS_NAMESPACE};

/// Minting a session for a machine that cannot run a sign-in. **steel_online only** — it
/// needs a key that can mint one for any account in the project.
#[cfg(feature = "auth")]
pub mod custom_token;
#[cfg(feature = "auth")]
pub use custom_token::CustomTokens;

/// Creating an account, for somebody who has none. **steel_online only**, for the same
/// reason and with the same key as `custom_token` above.
#[cfg(feature = "auth")]
pub mod firebase_accounts;
#[cfg(feature = "auth")]
pub use firebase_accounts::{AccountError, CreatedAccount, FirebaseAccounts, NewAccount};
#[cfg(feature = "auth")]
pub mod firebase_accounts_http;
#[cfg(feature = "auth")]
pub use firebase_accounts_http::attach_admin_accounts;
/// A person deleting their own account. Needs the same key as account creation.
#[cfg(feature = "auth")]
pub mod account_deletion;
#[cfg(feature = "auth")]
pub use account_deletion::attach_account_deletion;

/// Handing a session from a browser that could sign in to a device that could not.
#[cfg(feature = "auth")]
pub mod pairing;
#[cfg(feature = "auth")]
pub use pairing::{DeviceDescription, PairingState, Pairings};
#[cfg(feature = "auth")]
pub mod pairing_http;
#[cfg(feature = "auth")]
pub mod feedback;
#[cfg(feature = "auth")]
pub mod handoff_token;
#[cfg(feature = "auth")]
pub use handoff_token::{attach_handoff_token, HANDOFF_TOKEN_PATH};
#[cfg(feature = "auth")]
pub use pairing_http::{attach_pairing, PAIRING_PATH};
#[cfg(feature = "auth")]
pub use feedback::{attach_feedback, Tracker, FEEDBACK_PATH};

#[cfg(test)]
mod tests_rbac;

/// Three machines and one race: the cloud, the laptop at the finish and a second laptop,
/// each with its own database, driven through the states of `docs/RACE_DAY_SYNC.md`.
#[cfg(all(test, feature = "auth"))]
mod tests_race_day;

/// Five machines and one competition: does a day's ordinary traffic leave every machine
/// holding the same race, with nothing lost and nothing stored twice.
#[cfg(all(test, feature = "auth"))]
mod tests_competition;

/// One continuous period of mastership, and the sequence its changes are numbered in.
mod session;
pub use session::{
    session_namespace, MasterSession, SessionEnd, SessionStore, SESSION_SUFFIX,
};

/// What to do when two people changed the same document at the same time.
mod merge;
pub use merge::{delete_is_safe, three_way, ConflictReport, Merge};

/// The master's ordered log of what it changed, which followers copy from.
mod replication;
pub use replication::{
    oplog_namespace, LogEntry, LogPage, LogPosition, ReplicatedOp, ReplicationLog,
    OPLOG_SUFFIX,
};

/// Who is copying from the machine running an event, and how far each has got.
mod follower;
pub use follower::{
    follower_namespace, Follower, FollowerKind, FollowerRoll, FollowerStore,
    APP_FOLLOWER_STALE_SECONDS, FOLLOWERS_SUFFIX,
};

/// Which machine is running an event right now: the claim, its fencing epoch, and
/// giving it back.
mod master;
pub use master::{
    ClaimRequest, MasterLease, MasterStore, ReleaseReason, DEFAULT_TTL_SECONDS,
    HANDOFF_GRACE_SECONDS, MASTER_SUFFIX,
};

/// The loop a machine runs while it is the master: claim, collect, apply, push.
///
/// Gated on `auth` because it applies queued changes through the same write path the
/// HTTP handlers use, and talks to the cloud with the same client.
#[cfg(feature = "auth")]
pub mod master_agent;

/// The loop a machine runs while another machine is running the event: copy what the
/// master changed, hand over what this machine wants changed.
#[cfg(feature = "auth")]
pub mod follower_agent;

/// Which of those two a machine should be doing about an event, and the loop that
/// notices when the answer changes.
#[cfg(feature = "auth")]
pub mod sync;

/// Which steel_online this machine syncs with, and how that can be switched on the
/// machine rather than in its environment.
pub mod cloud_choice;

/// The route that switches it, served by steel_app alone.
#[cfg(all(feature = "auth", feature = "http"))]
pub mod cloud_choice_http;
#[cfg(all(feature = "auth", feature = "http"))]
pub use cloud_choice_http::attach_cloud_choice;

/// Asking the cloud whether the caller administers it, so a steel_app can have
/// administrators without an environment variable on the laptop.
#[cfg(feature = "auth")]
pub mod remote_admin;
#[cfg(feature = "auth")]
pub use remote_admin::RemoteAdmins;

/// Carrying the authorization code from the system browser into the app. Mounted by
/// steel_app only: on the cloud, loopback would mean another process in the container.
#[cfg(all(feature = "auth", feature = "http"))]
pub mod google_handoff;
#[cfg(all(feature = "auth", feature = "http"))]
pub use google_handoff::{
    attach_google_desktop_handoff, attach_google_handoff, DesktopHandoff, HandoffSlot, GOOGLE_DESKTOP_HANDOFF_PATH,
    GOOGLE_HANDOFF_PATH,
};

/// Signing in with Google from an app, through the system browser rather than a webview —
/// which is the only way Google allows it. The cloud holds the OAuth client secret and does
/// the code exchange, so no app carries a key. See the module header.
#[cfg(feature = "auth")]
pub mod google_oauth;
#[cfg(feature = "auth")]
pub use google_oauth::GoogleOauth;
#[cfg(feature = "auth")]
mod google_oauth_http;
#[cfg(feature = "auth")]
pub use google_oauth_http::{attach_google_oauth, GOOGLE_OAUTH_PATH};

/// The one HTTPS client this crate makes, and the roots it trusts. Every outgoing request
/// goes through it — a client built anywhere else gets the platform verifier, which panics
/// on Android. See the module header.
#[cfg(feature = "auth")]
pub mod compat;
pub mod http_client;
#[cfg(feature = "auth")]
pub mod throttle;

/// The credential a machine talks to the cloud with, and how it keeps one that outlives
/// an ID token's hour.
#[cfg(feature = "auth")]
pub mod credential;
#[cfg(feature = "auth")]
pub use credential::CloudCredential;

/// Changes waiting for the machine running the event, and how a client follows one.
mod change_queue;

/// A namespace's documents, read again only when something has been written to it.
pub mod kept;
pub use change_queue::{
    queue_namespace, ChangeIntent, ChangeQueue, IntentOp, IntentOutcome, IntentStatus,
    QUEUE_SUFFIX,
};

mod readout;
pub use readout::{
    PunchTime, ReadoutPunch, SiReadout, SiReadoutStore, SI_READOUT_SUFFIX,
};

/// The slip a finish prints when a card is read: one HTML template per event type, held
/// for the whole deployment rather than per race.
pub mod migrate;
pub mod migrations;
mod helpers_migrate;
mod migrate_http;
pub use migrate_http::{attach_migrations, MIGRATIONS_SUFFIX};
pub mod print_template;
pub use print_template::{PrintTemplate, PrintTemplateStore};

/// The routes over those templates: readable by anybody signed in, writable by a global
/// administrator.
#[cfg(feature = "auth")]
mod print_template_http;
/// Which encoding a thermal printer gets by default, by its name.
#[cfg(feature = "auth")]
pub mod printer_profiles;
#[cfg(feature = "auth")]
pub use printer_profiles::attach_printer_profiles;
/// An organisation's and a user's printers and slips, below the deployment's.
#[cfg(feature = "auth")]
pub mod printing;
#[cfg(feature = "auth")]
pub use printing::attach_printing;
/// Files an organisation hosts for others, in a private container steel alone reaches.
#[cfg(feature = "auth")]
pub mod org_files;
/// Tokens from the deployment's managed identity, for Azure's storage and management APIs.
#[cfg(feature = "auth")]
pub mod azure_identity;
/// The deployment's Redis and container app, for its administrators (`docs/DEPLOY_AZURE.md`).
#[cfg(feature = "auth")]
pub mod monitoring;
/// Races archived out of Redis into blob storage, and back (`docs/ARCHIVING.md`).
#[cfg(feature = "auth")]
pub mod archive;
/// Deleted races, kept ninety days before they go for good (`docs/ARCHIVING.md`).
#[cfg(feature = "auth")]
pub mod bin;
#[cfg(feature = "auth")]
pub use org_files::{attach_org_files, FileStore};
/// Demo competitions delete themselves a week after their last change.
#[cfg(feature = "auth")]
pub mod demo_expiry;
#[cfg(feature = "auth")]
pub use demo_expiry::attach_demo_expiry;
/// A person's opt-in public profile.
#[cfg(feature = "auth")]
pub mod public_profile;
#[cfg(feature = "auth")]
pub use public_profile::attach_public_profiles;
/// Which organisation a signed-in person acts as (`docs/ACTING_AS.md`).
#[cfg(feature = "auth")]
pub mod acting;
#[cfg(feature = "auth")]
pub use acting::attach_acting;
/// A person's name, nickname and tag, and SI cards.
#[cfg(feature = "auth")]
pub mod person;
#[cfg(feature = "auth")]
pub use person::attach_person;
/// How a person likes the interface to show things.
#[cfg(feature = "auth")]
pub mod preferences;
#[cfg(feature = "auth")]
pub use preferences::attach_preferences;
/// What a race's public page says, and the documents it offers.
pub mod event_info;
#[cfg(feature = "auth")]
pub use event_info::attach_event_info;
/// People's pictures and organisations' logos, with a Gravatar fallback.
#[cfg(feature = "auth")]
pub mod avatars;
#[cfg(feature = "auth")]
pub use avatars::attach_avatars;
/// What was done in an organisation's name.
#[cfg(feature = "auth")]
pub mod org_activity;
#[cfg(feature = "auth")]
pub use org_activity::attach_org_activity;
/// The qualifying members of a hosted race's organisations, kept by the host.
#[cfg(feature = "auth")]
pub mod hosted_roles;
#[cfg(feature = "auth")]
pub use hosted_roles::attach_hosted_roles;
/// Machines' own logs, sent to the cloud for administrators to read.
#[cfg(feature = "auth")]
pub mod machine_logs;
#[cfg(feature = "auth")]
pub use machine_logs::attach_machine_logs;
#[cfg(feature = "auth")]
mod si_card_http;
#[cfg(feature = "auth")]
pub use print_template_http::{attach_print_templates, TemplateSummary};
#[cfg(feature = "auth")]
pub use si_card_http::{attach_si_card, SI_CARD_PATH};

/// A race's changes pushed to the screens showing it, over Server-Sent Events.
#[cfg(feature = "auth")]
pub mod live;
#[cfg(feature = "auth")]
pub use live::attach_live;

/// What a format declares about itself, re-exported from where the formats live.
pub use steel_formats::{
    Capability, CategoryFieldMap, CategoryImportSpec, CheckCondition, CheckSeverity,
    CollectionSpec, ConfigField, ConfigFieldKind, DefaultOrgGrant, EventSchema, Format,
    FunctionSpec, HostFeature, ReadinessCheck, StageSpec,
};

/// Filtering, sorting, grouping and paging a collection on the server, so a browser
/// receives a page rather than a race.
#[cfg(feature = "http")]
pub mod grid_query;
#[cfg(feature = "http")]
pub use grid_query::{Direction, Filter, FilterOp, GridPage, GridQuery, GroupCount, SortBy};

/// What leaves the server for a caller with no account: the field whitelist every
/// anonymous read of a public event is put through.
pub mod public_view;
#[cfg(feature = "auth")]
mod public_answers;

/// Work too long to hold a browser open for — inventing a field, drawing a start list.
/// Runs on the server so a reload cannot stop it half-way.
///
/// Gated on `auth` because the runner writes through the same handlers the HTTP routes
/// use — `plugin_http::write_doc` and the replication funnel — which are themselves part
/// of the server surface.
#[cfg(feature = "auth")]
pub mod jobs;
#[cfg(feature = "auth")]
pub use jobs::{Job, JobOperation, JobStatus, JobStore};

/// Reading classes and courses out of an IOF XML course file, for any plugin that asks.
pub mod category_import;

/// Evaluating the readiness conditions a plugin declares, for the event overview.
#[cfg(feature = "http")]
pub mod readiness;
#[cfg(feature = "http")]
pub use readiness::ReadinessItem;

/// Reaching the formats this binary carries: the registry, and how a call into one is
/// assembled.
#[cfg(feature = "auth")]
pub mod format_host;
#[cfg(feature = "auth")]
pub mod event_days;
#[cfg(feature = "auth")]
pub mod presets;
#[cfg(feature = "auth")]
pub use format_host::{data_namespace, Declarations, FormatSummary};

/// One event's data, read once per change rather than once per request.
#[cfg(feature = "auth")]
pub mod snapshot;

/// Whether this machine can open an event at all — and what to say when it cannot.
#[cfg(feature = "auth")]
pub mod format_check;
#[cfg(feature = "auth")]
pub use format_check::{attach_format_check, check_event, EnsureReport, FormatOutcome, ENSURE_SUFFIX};

#[cfg(feature = "auth")]
mod plugin_http;
#[cfg(feature = "auth")]
pub mod sync_http;
#[cfg(feature = "auth")]
pub use plugin_http::attach_plugins;

/// Asking for long work, and watching it: the routes over [`jobs`].
#[cfg(feature = "auth")]
mod jobs_http;
#[cfg(feature = "auth")]
pub use jobs_http::{attach_jobs, Apply, ApplyMode, JobRequest};

/// What a machine taken off a race is still holding, and how to send it on.
#[cfg(feature = "auth")]
mod handover;
#[cfg(feature = "auth")]
pub use handover::{attach_handover, Handover, StrandedChange, HANDOVER_SUFFIX};

/// Signing in at the venue with a shared event passphrase, when there is no internet.
#[cfg(feature = "auth")]
mod venue;
#[cfg(feature = "auth")]
pub use venue::{
    is_venue_uid, venue_namespace, venue_uid, IssuedSession, VenueAccess, VenueAccessView,
    VenueRole, VenueSession, VenueStore, DEFAULT_SESSION_HOURS, MIN_PASSPHRASE, VENUE_SUFFIX,
};

/// The routes behind venue sign-in. Mounted by steel_app only — see the module docs.
#[cfg(feature = "auth")]
mod venue_http;
#[cfg(feature = "auth")]
pub use venue_http::{attach_venue, VENUE_PATH_SUFFIX};

/// This machine's own sign-in to a race's master, with the race's phrase.
#[cfg(feature = "auth")]
pub mod venue_pass;
#[cfg(feature = "auth")]
pub use venue_pass::attach_venue_pass;

/// Club roles the cloud reported for people who joined a race here — see the module.
pub mod cloud_org_roles;

/// Taking a cloud event onto this machine, so the sync loop has something to work on.
#[cfg(feature = "auth")]
mod join;
#[cfg(feature = "auth")]
pub use join::{attach_join, JOIN_SUFFIX};



#[cfg(feature = "auth")]
mod master_http;
#[cfg(feature = "auth")]
pub use master_http::{
    attach_machine_races, attach_master, races_held_here, require_writable, RaceRunningHere, RacesRunningHere,
};

/// Serving a venue machine's API over HTTPS, and the certificate that needs.
#[cfg(feature = "auth")]
pub mod tls;

/// A venue machine asking the cloud for a certificate the world already trusts.
#[cfg(feature = "auth")]
pub mod venue_cert;

/// The cloud side of that: a name in Cloudflare, a certificate from Let's Encrypt.
#[cfg(feature = "auth")]
pub mod cert_issue;
#[cfg(feature = "auth")]
pub use cert_issue::{http::attach_certificates, IssuerConfig};

/// The timing station plugged into this machine, managed from any browser at the venue.
#[cfg(feature = "auth")]
pub mod station;
#[cfg(feature = "auth")]
pub use station::{http::attach_station, StationHost, StationStatus};
/// The SPORTident layer this crate is built on, re-exported so a binary that holds a
/// station speaks about cards in the same types this crate does rather than depending on
/// it a second time and hoping the two versions agree.
pub use steel_si;

/// Copies of a race kept on the machine running it, taken on a timer.
#[cfg(feature = "auth")]
pub mod backup;
#[cfg(feature = "auth")]
pub use backup::{http::attach_backups, storage_health, BackupFile, StorageHealth};

/// A whole event as one file, for the step every operating guide ends with.
#[cfg(feature = "auth")]
mod export_http;
#[cfg(feature = "auth")]
pub use export_http::{
    attach_export, EventExport, EventImport, Imported, EXPORT_SUFFIX, IMPORT_SUFFIX,
};

/// Putting an event back to a backup file, over what is there.
#[cfg(feature = "auth")]
mod restore;
#[cfg(feature = "auth")]
pub use restore::{Restored, RESTORE_SUFFIX};

#[cfg(feature = "auth")]
mod readout_http;
/// Card reads a borrower took while the race was changing hands, kept until handed on.
#[cfg(feature = "auth")]
mod held_reads;
#[cfg(feature = "auth")]
pub use readout_http::attach_readouts;

/// Where to get the desktop app, so the page that says "you need it" can hand it over.
pub mod downloads;
pub use downloads::{AppDownload, APP_DOWNLOADS_PATH, APP_DOWNLOAD_FILE_PATH};

mod logging;
pub use logging::{Logger, log_to_file};

/// IOF Data Standard 3.0 XML: entry, start and result lists.
/// The interchange format of the sport, in `steel_formats` because the formats are what
/// read and write it — an entry list arrives from a national entry system, and the start
/// list and results go back out to be published or ranked.
pub use steel_formats::iof;
pub use steel_formats::iof::{
    IofClass, IofClassCourse, IofCourse, IofCourseData, IofDocument, IofListKind, IofPerson,
};

pub mod api;
pub use api::{
    current_version, CreateEventRequest, EventMember, EventSummary, Peer, RenameEventRequest,
    SetMemberRequest, UserInfo, VersionInfo, API_VERSION_PATH, CHANGES_SUFFIX, EVENTS_PATH,
    ME_PATH, MasterInfo, MasterState, PEERS_PATH,
};

#[cfg(feature = "http")]
pub mod http;

/// A public event behind a password: the request-scoped password and what unlocks.
#[cfg(feature = "http")]
pub mod event_password;

#[cfg(feature = "discovery")]
pub mod discovery;

#[cfg(feature = "auth")]
pub mod auth;

// Global administrators are derived from verified claims, so this needs `auth`.
#[cfg(feature = "auth")]
/// Addressing an event by its slug: one middleware, so every route below it takes an id.
#[cfg(feature = "auth")]
pub mod event_handle;
#[cfg(feature = "auth")]
pub use event_handle::{before_routing, looks_like_an_id};

/// Administrators granted at runtime, on top of the configured ones.
#[cfg(feature = "auth")]
pub mod admin_grants;
#[cfg(feature = "auth")]
pub use admin_grants::{AdminGrantStore, AdminGrants, AdminSource};

mod super_admin;
#[cfg(feature = "auth")]
pub use super_admin::SuperAdmins;

// Event + membership routes need both the router (`http`) and the AuthUser extractor.
#[cfg(feature = "auth")]
mod http_error;
#[cfg(feature = "auth")]
pub mod rate_limit;
#[cfg(feature = "auth")]
mod events_http;
#[cfg(feature = "auth")]
pub use events_http::attach_events;
#[cfg(feature = "auth")]
mod org_http;
#[cfg(feature = "auth")]
pub use org_http::attach_orgs;
#[cfg(feature = "auth")]
mod super_admin_http;
#[cfg(feature = "auth")]
pub use super_admin_http::attach_super_admin;
#[cfg(feature = "auth")]
mod services;
#[cfg(feature = "auth")]
pub use services::Services;
#[cfg(feature = "auth")]
pub use auth::{AuthUser, FirebaseClaims, FirebaseConfig, FirebaseVerifier};
