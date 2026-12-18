//! A venue machine with no display: everything steel_app is, minus the window.
//!
//! The desktop app is two things bolted together — a Tauri window, and a server that
//! holds this machine's copy of a race and keeps it in step with the cloud. Only the
//! first needs a graphical session. This binary is the second on its own, for the two
//! places a window is in the way:
//!
//! * **A machine at a venue with no screen.** A small box under the results table, or a
//!   spare laptop with its lid shut, can run the race and serve every helper's browser —
//!   the app already serves the whole frontend to anyone on the network, so the machine
//!   holding the event does not need to be the machine anybody looks at.
//! * **Tests that need real processes.** `tests/three_machines.rs` starts a cloud and two
//!   of these, on real ports, and drives a race through them over real HTTP. That test
//!   cannot start a Tauri app, and a test server assembled by hand would prove only that
//!   the hand-assembled thing works.
//!
//! It serves the API, not the frontend: the built assets are embedded in the desktop
//! binary, and a machine with no display is reached from somebody else's browser, which
//! loads the interface from wherever it normally does.
//!
//! ```text
//! FIREBASE_PROJECT_ID   which project's tokens to trust (required; no auth, no routes)
//! STEEL_APP_DB          this machine's database        (default steel_app.redb)
//! STEEL_VENUE_ADDR      what to bind                   (default 0.0.0.0:1421)
//! STEEL_TLS_CERT/_KEY   serve HTTPS with these PEM files
//! STEEL_TLS_SELF_SIGNED make and serve a certificate of this machine's own
//! STEEL_TLS_HOSTNAME    extra names it should cover (comma separated)
//! STEEL_VENUE_CERT      ask the cloud for a name and a real certificate (1/true)
//! STEEL_CLOUD_URL       the cloud to sync with         (absent: keeps to itself)
//! STEEL_INSTANCE_ID     stable identity across restarts
//! STEEL_LAN_URL         the address to publish to clients on the venue network
//! STEEL_CLOUD_TOKEN / STEEL_CLOUD_REFRESH_TOKEN + FIREBASE_API_KEY
//!                       how it signs in to the cloud — see steel_event::credential
//! STEEL_THROTTLE        slow the uplink down, for testing: the JSON of steel_event::throttle
//!                       (`{"latency_ms":560,"down_kbps":1600,"up_kbps":750}`)
//! STEEL_THROTTLE_DROP   one drop-out, for testing: `<after seconds>:<for seconds>`
//! ```

use std::net::SocketAddr;
use std::sync::Arc;

use steel_event::{FirebaseConfig, FirebaseVerifier, Logger, Services, SuperAdmins};

/// Where this machine's database lives. The same variable the desktop app reads, so one
/// machine's data is one machine's data whichever binary opened it.
fn db_path() -> std::path::PathBuf {
    std::env::var("STEEL_APP_DB").unwrap_or_else(|_| "steel_app.redb".to_owned()).into()
}

/// What to bind. Wildcard by default, because a venue machine exists to be reached by
/// everybody else at the venue.
fn bind_addr() -> SocketAddr {
    std::env::var("STEEL_VENUE_ADDR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 1421)))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = Logger::init_from_env();
    let addr = bind_addr();
    if let Ok(json) = std::env::var("STEEL_THROTTLE") {
        steel_event::throttle::set(serde_json::from_str(&json)?).await?;
    }
    if let Some((after, length)) = std::env::var("STEEL_THROTTLE_DROP")
        .ok()
        .and_then(|v| v.split_once(':').and_then(|(a, l)| Some((a.parse::<u64>().ok()?, l.parse::<u32>().ok()?))))
    {
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(after)).await;
            let _ = steel_event::throttle::drop_for(length).await;
        });
    }

    // No verifier, no event routes — the same rule the app and the cloud both follow.
    // Every event route resolves the caller's role, so serving them with no way to
    // identify anybody would be an open door into every event on this machine.
    let config = FirebaseConfig::from_env()?;
    let verifier = Arc::new(FirebaseVerifier::new(config).await?);

    let path = db_path();
    let core = steel_core::Core::open(&path)?;
    let services = Arc::new(Services::new(core).keeping_its_identity().await);
    tracing::info!(db = %path.display(), instance = %services.instance_id, "local store open");

    // Nothing to install: the formats are in this binary. Said once at start-up because it
    // is the answer to "why will this machine not open that race" — the version is.
    tracing::info!(
        formats = steel_event::format_host::all().len(),
        version = env!("CARGO_PKG_VERSION"),
        "formats built in",
    );

    start_sync(services.clone(), addr);
    // Copies of every event on this machine, on a timer. The one thing every operating
    // guide asks for and every operator forgets on the day it matters.
    tokio::spawn(steel_event::backup::run(services.clone()));

    // Findable on the venue's network, and able to look for the others.
    //
    // steel_app has always done both and this binary did neither, which is backwards: a
    // headless machine is the one nobody can walk over to and read an address off, so being
    // discoverable matters *more* here than on a laptop with a window. The advertiser is
    // held for the life of the process — dropping it unregisters the service — and
    // searching happens when somebody asks and not before (see `discovery`).
    #[cfg(feature = "discovery")]
    let (_advertiser, app) = {
        let advertiser = steel_event::discovery::Advertiser::start(
            "steel_venue",
            addr.port(),
            &[("version", env!("CARGO_PKG_VERSION")), ("role", "venue")],
        )
        .inspect_err(|e| tracing::warn!("mDNS advertise failed: {e}"))
        .ok();
        let discovery =
            steel_event::discovery::Discovery::new().map(|d| match advertiser.as_ref() {
                Some(advert) => d.ignoring(advert.fullname()),
                None => d,
            });
        let app = match discovery {
            Ok(d) => steel_event::http::router_with_peers(std::sync::Arc::new(d)),
            Err(e) => {
                tracing::warn!("mDNS discovery unavailable, peers cannot be searched for: {e}");
                steel_event::http::router()
            }
        };
        (advertiser, app)
    };
    // Built without mDNS: no advert, and no peer routes to offer rather than routes that
    // would answer "nobody is there" to a question this build cannot ask.
    #[cfg(not(feature = "discovery"))]
    let app = steel_event::http::router();

    let app = steel_event::http::attach_venue_machine_api(app, services.clone());
    // This machine's own identity, exactly as steel_app installs it: the two mount the
    // same API on purpose and a headless venue machine is the one most likely to be run
    // by somebody with no account. Loopback only — see `steel_event::local_operator`.
    let operator = match steel_event::LocalOperator::load_or_create(&services.events.core_handle())
        .await
    {
        Ok(operator) => Some(std::sync::Arc::new(operator)),
        Err(e) => {
            tracing::error!("could not read this machine's identity: {e:#}");
            None
        }
    };
    let app = steel_event::http::attach_auth_with_operator(
        app,
        verifier,
        SuperAdmins::from_env(),
        Some(services.clone()),
        operator,
    );

    // TLS, when this machine has a certificate, is decided inside `serve_router` — the
    // same path steel_app serves through, so the two cannot differ.
    // With the events, so a race can be addressed by its slug as well as its id.
    // Counted here as in the cloud: race day happens on this machine, and what it
    // counts for the race it runs is sent up with its pushes (`docs/STATISTICS.md`).
    let app = steel_event::stats::attach(app, services.events.core_handle());
    steel_event::http::serve_router_for(addr, app, Some(services.clone())).await
}

/// Starts the loop that keeps this machine and the cloud in step, if a cloud is set.
///
/// The published address is worked out from the port actually bound, for the same reason
/// the app does it: a claim advertising an address nothing is listening on sends every
/// client on the venue network to a closed door.
fn start_sync(services: Arc<Services>, addr: SocketAddr) {
    let Some(mut config) = steel_event::sync::SyncConfig::from_env(&services.instance_id) else {
        tracing::info!("no STEEL_CLOUD_URL: this machine keeps to itself");
        return;
    };
    if config.lan_url.is_none() {
        config.lan_url = lan_url_for(addr);
    }
    tracing::info!(
        cloud = %config.cloud_url,
        instance = %config.instance_id,
        lan = config.lan_url.as_deref().unwrap_or("(none)"),
        "syncing with the cloud"
    );

    let credential = steel_event::CloudCredential::from_env();
    if !credential.is_self_sufficient() {
        // Worth saying plainly: with no refresh token this machine is running on an ID
        // token somebody pasted in, and it goes quiet within the hour.
        tracing::warn!(
            "no refresh token: this machine's cloud session expires within the hour \
             (set STEEL_CLOUD_REFRESH_TOKEN and FIREBASE_API_KEY)"
        );
    }
    tokio::spawn(credential.clone().keep_fresh());
    let read_token = move || credential.current();
    let token = Arc::new(read_token);

    // A name and a certificate the world already trusts, when this deployment issues them
    // — see `steel_event::venue_cert`. Off unless asked for: it publishes this machine's
    // address in public DNS, which is somebody's decision to make rather than a default.
    if matches!(
        std::env::var("STEEL_VENUE_CERT").unwrap_or_default().as_str(),
        "1" | "true" | "yes" | "on"
    ) {
        tokio::spawn(steel_event::venue_cert::keep_fresh(
            config.cloud_url.clone(),
            config.instance_id.clone(),
            token.clone(),
        ));
    }

    tokio::spawn(steel_event::sync::run(services, config, token));
}

/// The address clients on the venue network should use for this machine.
fn lan_url_for(addr: SocketAddr) -> Option<String> {
    // The scheme has to match what is actually being served, or every client on the venue
    // network is sent to an address that refuses them.
    let scheme = steel_event::http::served_scheme();
    if addr.ip().is_loopback() {
        // A machine listening only to itself has no address worth giving anybody. In a
        // test, where every machine is on loopback, `STEEL_LAN_URL` says it instead.
        return None;
    }
    if addr.ip().is_unspecified() {
        return steel_event::http::lan_address().map(|ip| format!("{scheme}://{ip}:{}", addr.port()));
    }
    Some(format!("{scheme}://{addr}"))
}
