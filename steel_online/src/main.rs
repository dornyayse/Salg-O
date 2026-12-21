//! steel_online — the cloud server. Exposes the shared [`steel_event::http`] API (the
//! same router steel_app serves), so both report the identical workspace version. It
//! also advertises itself over mDNS and lists discovered peers at `/api/peers`.

mod profiling;
mod guard;
mod frontend;
mod preview;
mod seo;
mod seo_results;
mod live_relay;

/// See `Cargo.toml`: what the server frees goes back to the machine.
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

use anyhow::Context;
use std::net::SocketAddr;
use std::sync::Arc;

use steel_event::discovery::{Advertiser, Discovery};
use steel_event::{
    attach_audit, attach_events, attach_master, attach_orgs, attach_plugins, attach_readouts,
    attach_super_admin,
    attach_users,
    current_version, http, FirebaseConfig,
    FirebaseVerifier, Logger, Services,
};
use steel_core::Core;

/// The backend, which is not a choice: steel_online is Redis.
///
/// It could once be built against redb so a checkout would run with nothing installed,
/// and that convenience was a trap — a deployment built the easy way comes up on a local
/// file no other replica can see, and the symptom appears days later as "why is this
/// replica empty". A venue machine is the opposite case and keeps redb; the cloud is the
/// copy everything else syncs against and has to be shared storage.
const BACKEND: &str = "redis";

/// The Redis to connect to, from `STEEL_ONLINE_REDIS_URL`, default
/// `redis://localhost:6379`.
///
/// It must be a Redis with **RedisJSON**: every value is stored as a JSON document and
/// `steel_db` speaks `JSON.GET`/`JSON.SET`. Redis 8's own image bundles it; a plain
/// `apt install redis-server` does not, and the failure is an unknown-command error on
/// the first write rather than at startup.
fn redis_url() -> String {
    std::env::var("STEEL_ONLINE_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_owned())
}

/// Opens the event store, and says where it is — without saying the password.
async fn open_store() -> anyhow::Result<(Core, String)> {
    let url = redis_url();
    let core = Core::connect(&url)
        .await
        .with_context(|| format!("connecting to Redis at {}", redacted(&url)))?;
    Ok((core, redacted(&url)))
}

/// A connection URL with its credentials removed, for logs.
///
/// `rediss://:{key}@host:port` is how a managed Redis is addressed, and the key in it is
/// the whole credential. Logged in full it ends up in Log Analytics, in a terminal
/// scrollback and in whatever somebody pastes into an issue — which is how a secret that
/// was carefully kept out of the repository leaks anyway. This is the one line that
/// touches it, so this is where it is cut out.
fn redacted(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    match rest.rsplit_once('@') {
        Some((_credentials, host)) => format!("{scheme}://***@{host}"),
        None => url.to_owned(),
    }
}

/// Address to bind, from `STEEL_ONLINE_ADDR` (e.g. `0.0.0.0:8080`), default `0.0.0.0:8080`.
fn bind_addr() -> SocketAddr {
    std::env::var("STEEL_ONLINE_ADDR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 8080)))
}

/// **The deployment's former address sends everybody on** (`cloud_choice::moved_to`): a page,
/// a request to `/api`, a download. Permanently and keeping the method, so a browser and a
/// search engine both forget the old name. Browser storage is per address, so a visitor
/// arrives signed out.
async fn moved(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    let host = request.headers().get(axum::http::header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    match steel_event::cloud_choice::moved_to(host) {
        Some(now) => {
            let rest = request.uri().path_and_query().map_or("/", |p| p.as_str());
            axum::response::Redirect::permanent(&format!("{now}{rest}")).into_response()
        }
        None => next.run(request).await,
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Subscriber is best-effort: ignore if one is already installed.
    let _ = Logger::init_from_env();

    // Nothing unless STEEL_METRICS_FILE names one — see `steel_event::metrics`.
    steel_event::metrics::spawn_file_writer();
    // Nothing unless STEEL_PROFILE_ADDR names a loopback address — see `profiling`.
    profiling::spawn();

    let addr = bind_addr();
    let version = current_version().to_string();

    // Advertise for the life of the process; look only when asked. A deployment has no
    // reason to browse its own datacentre network on a timer, and until something asks this
    // puts nothing on the wire at all.
    let _advertiser = Advertiser::start("steel_online", addr.port(), &[
        ("version", version.as_str()),
        ("role", "online"),
    ])?;
    let discovery = Arc::new(Discovery::new()?.ignoring(_advertiser.fullname()));

    // Protect `/api/me` with Firebase auth when configured; otherwise run without it.
    //
    // The events come back out of the branch beside the router: the serving edge needs them
    // to turn a slug in a URL into an id, and they exist only where auth does — without a
    // verifier there are no event routes to address.
    let mut services_for_handles: Option<Arc<Services>> = None;
    let app = http::router_with_peers(discovery);
    let app = match FirebaseConfig::from_env() {
        Ok(cfg) => {
            let verifier = Arc::new(FirebaseVerifier::new(cfg).await?);
            tracing::info!("Firebase auth enabled");
            // Event routes are mounted only when auth is on: every one of them
            // identifies the caller to resolve their role, so without a verifier they
            // could not authorize anything and would be an unauthenticated back door
            // into every event.
            //
            // Mounted *before* attach_auth: that call installs the verifier as a layer,
            // and a layer only covers routes already on the router.
            let (core, db) = open_store().await?;
            // Every copy of the cloud tells the others which races its writes changed, so a
            // results screen hears about a card read whichever copy it is connected to. Not
            // fatal: without it each copy's screens hear its own writes and ask on a timer.
            if let Err(e) = live_relay::start(&redis_url()).await {
                tracing::warn!("race-change relay not started: {e}");
            }
            // Marked as the cloud, which one route asks about: an event meant to stay on a single
    // machine cannot be created here — see `Services::cloud`.
    let services = Services::shared_cloud(core);
            tracing::info!(%db, backend = BACKEND, "event store open");
            if services.super_admins.is_empty() {
                tracing::warn!(
                    "no super admins configured (STEEL_SUPER_ADMIN_UIDS / _EMAILS)"
                );
            } else {
                tracing::info!(count = services.super_admins.len(), "super admins configured");
            }
            // Administrators granted from the application, on top of the configured ones.
            // Loaded before anything is served — a replica that came up without them would
            // spend its first seconds telling administrators they are not — and then
            // re-read on a timer, because a grant made on another replica reaches this one
            // no other way. See `steel_event::admin_grants`.
            let grants = steel_event::AdminGrantStore::new(services.events.core_handle());
            match grants.apply_to(&services.super_admins).await {
                Ok(0) => tracing::debug!("no administrators have been granted from the app"),
                Ok(n) => tracing::info!(count = n, "administrators granted from the app"),
                // Not fatal: the configured administrators still work, and the next pass
                // picks these up. Refusing to start over it would take the deployment down
                // for a list that is usually empty.
                Err(e) => tracing::warn!("could not read the administrator grants: {e:#}"),
            }
            grants.watch(services.super_admins.clone());
            // An organisation stored before short names existed gets one made from its name,
            // once (`OrgStore::backfill_short_names`).
            match services.orgs.backfill_short_names().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(count = n, "organisations given a short name"),
                Err(e) => tracing::warn!("could not give organisations short names: {e:#}"),
            }
            let app = attach_events(app, services.clone());
            let app = attach_orgs(app, services.clone());
            let app = attach_super_admin(app, services.clone());
            let app = steel_event::attach_printer_profiles(app, services.clone());
            let app = steel_event::attach_printing(app, services.clone());
            let files = steel_event::FileStore::from_env();
            let app = steel_event::attach_org_files(app, services.clone(), files.clone());
            let app = steel_event::attach_event_info(app, services.clone(), files.clone());
            // Machines' logs live in the same store; no store, no route, and the apps keep
            // their place until there is one.
            let app = steel_event::attach_machine_logs(app, services.clone(), files.clone());
            if let Some(store) = files {
                steel_event::machine_logs::spawn_sweeper(services.clone(), store);
            }
            // Redis and the container app as Azure Monitor sees them, for administrators — read
            // here in production, relayed to production elsewhere (`docs/DEPLOY_AZURE.md`).
            let app = steel_event::monitoring::attach(app, services.clone());
            // Finished races out of Redis into blob storage, and back (`docs/ARCHIVING.md`).
            // No store, no archiving: the routes answer that there is none.
            let app = steel_event::archive::attach(app, services.clone());
            match steel_event::archive::store_from_env() {
                Some(store) => steel_event::archive::start(services.clone(), store),
                None => tracing::info!("no archive store: finished races stay in Redis"),
            }
            let app = steel_event::attach_demo_expiry(app, services.clone());
            let app = steel_event::attach_public_profiles(app, services.clone());
            // Acting as an organisation, people's details and pictures, organisations' activity,
            // and the qualifying members a hosting machine keeps (`docs/ACTING_AS.md`).
            let app = steel_event::attach_acting(app, services.clone());
            let app = steel_event::attach_person(app, services.clone());
            let app = steel_event::attach_preferences(app, services.clone());
            let app = steel_event::attach_avatars(app, services.clone());
            let app = steel_event::attach_org_activity(app, services.clone());
            let app = steel_event::attach_hosted_roles(app, services.clone());
            steel_event::demo_expiry::spawn_sweeper(services.clone());
            steel_event::testers::spawn_sweeper(services.clone());
            let app = attach_users(app, services.clone());
            let app = attach_plugins(app, services.clone());
            // The slip each event type prints. Read by anybody signed in, edited by an admin.
            // A race that is on no machine is migrated here. On a machine holding the lease it is that machine's to run;
            // `require_writable` is what decides, not which binary is serving.
            let app = steel_event::attach_migrations(app, services.clone());
            let app = steel_event::attach_print_templates(app, services.clone());
            // A card read off a station a browser drives, decoded by `steel_si` (`si_card_http`).
            let app = steel_event::attach_si_card(app, services.clone());
            // A race's changes, pushed to the screens showing it (`steel_event::live`).
            let app = steel_event::attach_live(app, services.clone());
            // Certificates for venue machines, when this deployment owns a domain and has
            // a Cloudflare token for it. Absent is the ordinary case: no domain, no
            // routes, and venue machines carry on over plain HTTP.
            let app = match steel_event::IssuerConfig::from_env() {
                Some(config) => {
                    tracing::info!(
                        domain = %config.domain,
                        directory = %config.directory,
                        "issuing certificates for venue machines"
                    );
                    steel_event::attach_certificates(app, config)
                }
                None => {
                    tracing::debug!(
                        "no STEEL_CERT_DOMAIN: venue machines will not be given certificates"
                    );
                    app
                }
            };
            // Signing in on a machine that cannot: the Android app, and a browser pointed
            // at a venue machine's address on the network. Mounted **here and nowhere
            // else** — it needs a service-account key, and that key can mint a session for
            // any account in the project, so it belongs on the one server nobody carries
            // to a race. Absent is the ordinary case for a checkout or a small deployment:
            // no key, no routes, and those two surfaces sign in by email instead.
            let app = match steel_event::CustomTokens::from_env() {
                // A key that is present but broken stops the server. It is a credential:
                // discovering at the first pairing that it never loaded is discovering it
                // from somebody standing in a field.
                Err(e) => return Err(anyhow::anyhow!("the pairing key could not be read: {e:#}")),
                Ok(Some(tokens)) => {
                    if !tokens.project_id().is_empty()
                        && Some(tokens.project_id())
                            != std::env::var("FIREBASE_PROJECT_ID").ok().as_deref()
                    {
                        // Both are valid, both are signed, and every pairing fails at
                        // Google for a reason that reads like a client bug.
                        tracing::warn!(
                            key_project = %tokens.project_id(),
                            "the pairing key is for a different Firebase project than this server verifies"
                        );
                    }
                    tracing::info!("pairing enabled: a device can be signed in from a browser");
                    // The second thing this key makes possible, mounted here so the two
                    // cannot get out of step: a deployment that can hand out sessions can
                    // also create the account a session belongs to, and one that has no key
                    // does neither. Administrators only — see `firebase_accounts_http`.
                    //
                    // The project comes from `FIREBASE_PROJECT_ID` when it is set, because
                    // that is the project whose tokens this server verifies: creating an
                    // account in any other one would produce an account that cannot sign in
                    // here, which is a confusing way to fail.
                    let project = std::env::var("FIREBASE_PROJECT_ID")
                        .ok()
                        .filter(|id| !id.is_empty())
                        .unwrap_or_else(|| tokens.project_id().to_owned());
                    let accounts = std::sync::Arc::new(steel_event::FirebaseAccounts::new(
                        tokens.clone(),
                        project,
                    ));
                    tracing::info!(
                        project = %accounts.project_id(),
                        "administrators can create email-and-password accounts"
                    );
                    let app =
                        steel_event::attach_admin_accounts(app, services.clone(), accounts.clone());
                    // And unmakes one, when its owner asks: the same key, the same place.
                    let app =
                        steel_event::attach_account_deletion(app, services.clone(), accounts);
                    // A sign-in on this deployment's own page, carried to an app as a session
                    // (`handoff_token`): Apple's, whose ID token cannot be replayed.
                    let app = steel_event::attach_handoff_token(app, tokens.clone());
                    steel_event::attach_pairing(app, steel_event::Pairings::new(
                        services.events.core_handle(),
                        tokens,
                    ))
                }
                Ok(None) => {
                    tracing::debug!("no FIREBASE_SERVICE_ACCOUNT: pairing is not offered");
                    app
                }
            };

            // Signing in with Google through the system browser, which is the only way Google
            // allows a native application to do it. A separate key from pairing's — an OAuth
            // client secret rather than the service account — so a separate branch: a
            // deployment may reasonably have one and not the other, and each says so.
            //
            // A misconfiguration is fatal rather than quiet. Half a configuration would send
            // somebody's browser to Google and fail at the exchange, which is the end of a
            // sign-in rather than the start of a deployment; better to refuse to come up.
            let app = match steel_event::GoogleOauth::from_env() {
                Ok(Some(oauth)) => {
                    tracing::info!(
                        client_id = %oauth.client_id(),
                        "Google sign-in through the system browser is offered to apps"
                    );
                    steel_event::attach_google_oauth(app, oauth)
                }
                Ok(None) => {
                    tracing::debug!(
                        "no GOOGLE_OAUTH_CLIENT_ID: apps sign in with a popup or by pairing"
                    );
                    app
                }
                Err(e) => return Err(e.context("the Google OAuth configuration is incomplete")),
            };
            // Bug reports and feature requests, filed in the tracker for the team to approve
            // (`steel_event::feedback`). The cloud's alone, like the key above and for the
            // same reason: the token writes to the tracker.
            let app = match steel_event::Tracker::from_env() {
                Some(tracker) => {
                    tracing::info!(tracker = %tracker.base(), "reports are taken and filed in the tracker");
                    steel_event::attach_feedback(app, tracker)
                }
                None => {
                    tracing::debug!("no YOUTRACK_URL and YOUTRACK_TOKEN: no report form");
                    app
                }
            };
            let app = attach_readouts(app, services.clone());
            let app = steel_event::attach_jobs(app, services.clone());
            let app = attach_master(app, services.clone());
            let app = attach_audit(app, services.clone());
            let app = steel_event::journal::attach_journal(app, services.clone());
            // The step every operating guide ends with: save the event to a file.
            let app = steel_event::attach_export(app, services.clone());

            // Anything left running belonged to the process that just went away — a
            // deploy, a crash, a container move. Marked interrupted with its progress
            // intact, so the queue can offer to run the remainder rather than silently
            // dropping a half-entered field. Deliberately not resumed by itself; see
            // `steel_event::jobs`.
            match services.jobs.sweep_running(&services.events).await {
                Ok(0) => tracing::debug!("no jobs were left running"),
                Ok(n) => tracing::info!(jobs = n, "jobs interrupted by a restart"),
                Err(e) => tracing::warn!("could not sweep running jobs: {e:#}"),
            }

            // Nothing to install and nothing to compile: the formats are in this binary.
            tracing::info!(
                formats = steel_event::format_host::all().len(),
                version = env!("CARGO_PKG_VERSION"),
                "formats built in",
            );

            services_for_handles = Some(services.clone());
            let app = http::attach_auth(
                app,
                verifier,
                services.super_admins.clone(),
                Some(services.clone()),
            );
            // Usage and load for the administrators' dashboard, after every route is on the
            // router so each one is counted. See `steel_event::stats`.
            steel_event::stats::attach(app, services.events.core_handle())
        }
        Err(e) => {
            tracing::warn!("Firebase auth disabled, event routes not mounted: {e}");
            app
        }
    };

    // The web interface, from the same origin as the API it calls. Last, as a fallback:
    // every registered route wins, and anything left is a file or a page — which is what
    // makes reloading a deep link work. See `frontend`.
    // Search engines' two files, before the fallback would answer them with the page.
    let app = match services_for_handles.clone() {
        Some(services) => seo::attach(app, services),
        None => app,
    };
    let app = app.fallback(frontend::serve);

    // Compressed for whoever asks, which every browser does: the main script is a megabyte
    // as it stands and about a quarter of that gzipped, and nothing in front of this server
    // compresses it for us. The default rule leaves alone what must not be touched — the
    // live stream (`text/event-stream`, which a compressor would hold until it had a block
    // to send), images, and anything too small to gain.
    // At the fastest setting: the default one was a fourteenth of a busy server's work
    // (measured, `profiling`), spent making a race's nine megabytes a little smaller than
    // the fastest makes them.
    let app = app.layer(tower_http::compression::CompressionLayer::new().quality(tower_http::CompressionLevel::Fastest));

    // So many at once and so long each, around everything that does work (`guard`).
    let app = app.layer(axum::middleware::from_fn(guard::guard));

    // Outermost: a request at an address the deployment moved from goes to the same path at
    // the new one, whatever it asks for.
    let app = app.layer(axum::middleware::from_fn(moved));

    // With the events, so `/api/events/{slug}/…` is understood. See `event_handle`.
    http::serve_router_for(addr, app, services_for_handles).await
}
