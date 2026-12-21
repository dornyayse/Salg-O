//! Shared HTTP service (axum), behind the `http` feature.
//!
//! [`router`] builds the API both steel_app and steel_online expose, so the two have an
//! identical interface. [`serve`] binds it to an address. The frontend (`steel_ui`,
//! served from a different origin) reaches it via a permissive CORS layer. With the
//! `discovery` feature, [`router_with_peers`] adds the peer routes.

use std::net::SocketAddr;

use anyhow::{Context, Result};
use axum::{Json, Router, routing::get};
use tower_http::cors::CorsLayer;

use crate::api::{API_VERSION_PATH, VersionInfo};


/// An answer this slow is logged at `warn`, whatever its status — unless it was a long poll.
const SLOW_REQUEST: std::time::Duration = std::time::Duration::from_secs(1);

/// On the answer to a request that asked to be held (`?wait=`): slow on purpose.
#[derive(Debug, Clone, Copy)]
struct LongPoll;

async fn mark_long_polls(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let waits = request.uri().query().is_some_and(|q| q.split('&').any(|p| p.starts_with("wait=")));
    let mut response = next.run(request).await;
    if waits {
        response.extensions_mut().insert(LongPoll);
    }
    response
}
/// Base routes shared by every variant (no middleware), so they can't drift.
fn base_router() -> Router {
    Router::new()
        .route(API_VERSION_PATH, get(version))
        // A description, not data: open to anybody, like the version.
        .route(
            crate::openapi::OPENAPI_PATH,
            get(|| async { Json(crate::openapi::document()) }),
        )
        // Unauthenticated on purpose: this is a link to an installer, and somebody
        // setting a machine up at a venue has not signed in on it yet — that is the
        // whole reason they are downloading it.
        .route(crate::downloads::APP_DOWNLOADS_PATH, get(app_downloads))
        .route(
            &format!("{}/{{platform}}", crate::downloads::APP_DOWNLOAD_FILE_PATH),
            get(app_download_file),
        )
        // What this server is spending its time on, for a collector that can reach it.
        // Refused unless `STEEL_METRICS_OPEN=1`: the readings are not a secret, but they
        // describe somebody's race — how many entries, how often the results were asked
        // for — and publishing that by default would be a decision taken on their behalf.
        .route("/metrics", get(metrics))
}

/// Prometheus text exposition, or a refusal — see [`crate::metrics`].
async fn metrics() -> impl axum::response::IntoResponse {
    if std::env::var("STEEL_METRICS_OPEN").as_deref() != Ok("1") {
        return (
            axum::http::StatusCode::NOT_FOUND,
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            String::new(),
        );
    }
    (
        axum::http::StatusCode::OK,
        // The version Prometheus and everything that copies it expect.
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        crate::metrics::render(),
    )
}

/// Handler for [`APP_DOWNLOADS_PATH`](crate::downloads::APP_DOWNLOADS_PATH): the builds
/// this deployment offers, which is none unless it was told about any.
async fn app_downloads() -> Json<Vec<crate::downloads::AppDownload>> {
    #[cfg(feature = "auth")]
    return Json(crate::downloads::offered().await);
    #[cfg(not(feature = "auth"))]
    Json(crate::downloads::available())
}

/// Serves a build sitting on this server's own disk.
///
/// Streamed rather than read into memory: an installer is tens of megabytes and a race
/// day is exactly when several people download it at once.
async fn app_download_file(
    axum::extract::Path(platform): axum::extract::Path<String>,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let Some(path) = crate::downloads::file_for(&platform) else {
        return (
            axum::http::StatusCode::NOT_FOUND,
            "no build for that platform",
        )
            .into_response();
    };
    let file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(e) => {
            // Configured but unreadable: the operator's problem, and one they will only
            // find out about from this line.
            tracing::warn!(path = %path.display(), "configured app build cannot be read: {e}");
            return (
                axum::http::StatusCode::NOT_FOUND,
                "that build is not available",
            )
                .into_response();
        }
    };

    let name = crate::downloads::file_name(&path);
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                crate::downloads::content_type(&path).to_owned(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file)),
    )
        .into_response()
}

/// The shared API router: `GET /api/version` plus a permissive CORS layer.
///
/// Both servers mount exactly this, so their HTTP interface cannot drift.
pub fn router() -> Router {
    base_router().layer(CorsLayer::permissive())
}

/// Like [`router`], plus the two peer routes over the given
/// [`Discovery`](crate::discovery::Discovery).
///
/// `POST /api/peers/search` is the one that goes near the network: it browses for about
/// three seconds and answers with what replied. A POST rather than a GET because it *does*
/// something — it puts multicast traffic on somebody's venue wifi and takes seconds — and
/// because nothing should be able to cause that by prefetching a link or refetching a stale
/// query.
///
/// `GET /api/peers` is the cheap half: what the last search found, and an empty list before
/// there has been one. That is a true answer rather than a missing one — this machine has
/// not looked — and it is what lets a screen come back to a result without searching again.
#[cfg(feature = "discovery")]
pub fn router_with_peers(discovery: std::sync::Arc<crate::discovery::Discovery>) -> Router {
    let searching = discovery.clone();
    base_router()
        .route(
            crate::api::PEERS_PATH,
            get(move || {
                let discovery = discovery.clone();
                async move { Json(discovery.last_found()) }
            }),
        )
        .route(
            crate::api::PEERS_SEARCH_PATH,
            axum::routing::post(move || {
                let discovery = searching.clone();
                async move {
                    // Blocking on purpose: a search is three seconds of sitting still and
                    // listening, and doing that on a runtime thread would stall every other
                    // request the machine is serving.
                    match tokio::task::spawn_blocking(move || discovery.search()).await {
                        Ok(Ok(peers)) => Ok(Json(peers)),
                        Ok(Err(e)) => {
                            tracing::warn!("searching the network for peers failed: {e:#}");
                            Err(crate::http_error::ApiError::Internal(e))
                        }
                        Err(e) => Err(crate::http_error::ApiError::Internal(anyhow::anyhow!(
                            "the search did not finish: {e}"
                        ))),
                    }
                }
            }),
        )
        .layer(CorsLayer::permissive())
}

/// Handler for [`API_VERSION_PATH`]: returns the running workspace version.
/// Unpacks a request body sent with `Content-Encoding: gzip` before any handler reads it.
///
/// For a laptop at a finish tent on a poor uplink: a push of card reads is JSON, which gzip
/// makes five to ten times smaller. Every server takes it, and says so in `/api/version`
/// (`request_encodings`), which is what a client asks before sending one. A body with no
/// encoding passes untouched, and one in an encoding this does not know is refused (415)
/// rather than handed to a handler as noise. Size limits apply to the unpacked body, so a
/// small upload cannot unpack into an unlimited one.
pub fn accept_compressed_bodies(app: Router) -> Router {
    app.layer(tower_http::decompression::RequestDecompressionLayer::new())
}

async fn version() -> Json<VersionInfo> {
    Json(VersionInfo::current())
}

/// Adds the authenticated `GET /api/me` route and attaches the verifier so any
/// [`AuthUser`](crate::auth::AuthUser) extractor on this router can validate tokens.
///
/// Per-route by design: only routes that take `AuthUser` require a token; the existing
/// public routes (version, peers) are unaffected. Add your own protected routes the
/// same way before calling this.
#[cfg(feature = "auth")]
pub fn attach_auth(
    router: Router,
    verifier: std::sync::Arc<crate::auth::FirebaseVerifier>,
    super_admins: crate::super_admin::SuperAdmins,
    services: Option<std::sync::Arc<crate::services::Services>>,
) -> Router {
    attach_auth_with_operator(router, verifier, super_admins, services, None)
}

/// As [`attach_auth`], and installs this machine's own operator identity.
///
/// Only a venue machine passes one. It lets somebody with no account and no internet use
/// the laptop in front of them — and only that laptop: see [`crate::local_operator`] for
/// why loopback is the line, and why it is a safe one.
#[cfg(feature = "auth")]
pub fn attach_auth_with_operator(
    router: Router,
    verifier: std::sync::Arc<crate::auth::FirebaseVerifier>,
    super_admins: crate::super_admin::SuperAdmins,
    services: Option<std::sync::Arc<crate::services::Services>>,
    operator: Option<std::sync::Arc<crate::LocalOperator>>,
) -> Router {
    use crate::api::ME_PATH;
    let router = router
        .route(ME_PATH, get(me))
        // Before anything identifies the caller: a key is refused outright where no role on
        // an event could govern what it does. See `api_keys::may_reach`.
        .layer(axum::middleware::from_fn(crate::api_keys::gate))
        .layer(axum::Extension(verifier))
        // `/api/me` reports whether the caller is a global administrator, and only the
        // server knows that — the token cannot assert it about itself.
        .layer(axum::Extension(super_admins))
        // Optional because steel_app serves this API without a database. When present,
        // `/api/me` doubles as the hook that records the caller's profile.
        .layer(axum::Extension(services.clone()));

    // Last, and that ordering is the whole point: a layer only covers routes already on
    // the router, so adding this before `/api/me` was added left that one route unable to
    // see the machine's identity — a server that would create an event for somebody with
    // no account and then refuse to tell them who they were. The same rule the verifier
    // above is subject to, and the same way round.
    let trusts_its_keyboard = operator.is_some();
    let router = match operator {
        Some(operator) => router.layer(axum::Extension(operator)),
        None => router,
    };
    // Every route is on the router by now, in every binary that serves the API — so a screen
    // polling an unchanged collection is answered with a 304 wherever it is served from.
    let router = crate::etag::attach(router);
    // Last of all: its tools are requests to everything above, auth layers included.
    let router = crate::mcp::attach(router, services);
    // And the tent's WebSocket, whose messages are requests to everything above in the same way.
    let router = crate::machine_socket::attach(router);
    // Outermost on a machine that trusts its own keyboard: no web page may be that keyboard.
    if trusts_its_keyboard {
        router.layer(axum::middleware::from_fn(crate::local_operator::guard))
    } else {
        router
    }
}

/// Handler for [`ME_PATH`]: the verified caller's identity.
#[cfg(feature = "auth")]
/// Handler for [`ME_PATH`]. Also where a user profile is recorded.
///
/// This is the hook because the frontend calls it on every page load, so it sees every
/// active user without a middleware that would re-verify the token. The store only
/// writes when the claims actually changed, so the usual case costs one read.
/// A failure here is logged and ignored — identity caching must not break sign-in.
#[cfg(feature = "auth")]
async fn me(
    crate::auth::AuthUser(claims): crate::auth::AuthUser,
    axum::Extension(super_admins): axum::Extension<crate::super_admin::SuperAdmins>,
    axum::Extension(services): axum::Extension<Option<std::sync::Arc<crate::services::Services>>>,
    headers: axum::http::HeaderMap,
) -> Json<crate::api::UserInfo> {
    let mut info = claims.to_user_info();
    match services {
        Some(services) => {
            if let Err(e) = services.users.record(&claims).await {
                tracing::warn!("could not record user profile: {e:#}");
            }
            // Through the services rather than the extension, because on a steel_app the
            // answer is not only the local list: the machine asks the cloud about the
            // caller. See `Services::is_super_admin`.
            info.super_admin = services
                .is_super_admin(&claims, crate::auth::bearer(&headers))
                .await;
            info.can_administer = info.super_admin || {
                let unchosen = crate::auth::FirebaseClaims { acting: None, ..claims.clone() };
                services.is_super_admin(&unchosen, crate::auth::bearer(&headers)).await
            };
        }
        // No store, so no cloud to ask either — this is the degraded server that comes up
        // when the database could not be opened.
        None => {
            info.super_admin = super_admins.contains(&claims);
            info.can_administer = super_admins.could(&claims);
        }
    }
    Json(info)
}

/// Binds the shared [`router`] to `addr` and serves until the process ends.
pub async fn serve(addr: SocketAddr) -> Result<()> {
    serve_router(addr, router()).await
}

/// Binds an arbitrary `app` router to `addr` and serves until the process ends. Lets a
/// server mount the peers route via [`router_with_peers`] while sharing this glue.
/// The address this process ended up serving on, for the code that has to hand it out.
///
/// A machine asking another one to let it in has to say where it can be reached, and only
/// the thing that bound the socket knows the port. Set here because both binaries serve
/// through this one function, so neither can forget to.
static SERVING_ON: std::sync::OnceLock<SocketAddr> = std::sync::OnceLock::new();

/// Where this machine can be reached from the venue's network, when it knows.
///
/// `None` before anything is being served, and on a machine with no routable address —
/// which is a laptop with the wifi off, and an honest answer rather than a guess.
pub fn published_lan_url() -> Option<String> {
    let port = SERVING_ON.get()?.port();
    let address = lan_address()?;
    let host = if address.is_ipv6() {
        format!("[{address}]")
    } else {
        address.to_string()
    };
    Some(format!("{}://{host}:{port}", served_scheme()))
}

pub async fn serve_router(addr: SocketAddr, app: Router) -> Result<()> {
    serve_router_for(addr, app, None).await
}

/// As [`serve_router`], for a server that has events — so a race can be addressed by its
/// slug.
///
/// The translation belongs here rather than beside the routes because it has to happen
/// *before* routing, and because this is the one point every server passes through: adding
/// a fallback after wrapping would otherwise replace the wrapper and quietly take slugs out
/// again. See [`crate::event_handle`].
pub async fn serve_router_for(
    addr: SocketAddr,
    app: Router,
    #[allow(unused_variables)] events: Option<std::sync::Arc<crate::services::Services>>,
) -> Result<()> {
    #[cfg(feature = "auth")]
    let app = match events {
        // The journal inside the translation, so it reads an event's id off every path.
        Some(services) => {
            let app = crate::journal::attach(app, services.events.core_handle());
            // An archived race's gate sees the id the translation below makes of a slug.
            let app = crate::archive::guard(app, services.clone());
            crate::event_handle::before_routing(app, services)
        }
        None => app,
    };
    // Whatever was asked for, before anything can ask where this machine is.
    let _ = SERVING_ON.set(addr);
    // CORS goes on here, at the very edge, rather than in `router()` — a `layer` only
    // wraps the routes already on the router, and every event, plugin and org route is
    // merged in *after* that. Applying it earlier left the whole API failing preflight
    // for a browser on a different origin, which is exactly how the dev frontend runs.
    // One span per request, and a line when it finishes. At the edge for the same reason
    // CORS is: it wraps whatever was merged in, so a route added later is traced without
    // anyone remembering to. Every log line a handler emits comes out attributed to the
    // request that caused it, which is the difference between a log you can follow on
    // race day and a list of unrelated sentences.
    //
    // Requests and responses are `debug`; a 4xx is `info` and a slow answer or a 5xx a
    // `warn`, so an operator at the default `info` sees what went wrong and nothing else, and
    // `RUST_LOG=steel_event=debug,tower_http=debug` gives them the whole conversation.
    // The event password a request presents, held while it is handled (`event_password`).
    let app = app.layer(axum::middleware::from_fn(crate::event_password::scope));
    let app = accept_compressed_bodies(app);
    let app = app.layer(axum::middleware::from_fn(mark_long_polls));
    // A client too old for this server is told so, inside CORS so a page can read the answer.
    let app = crate::compat::guard(app);
    let app = app.layer(CorsLayer::permissive()).layer(
        tower_http::trace::TraceLayer::new_for_http()
            .make_span_with(|request: &axum::http::Request<_>| {
                tracing::info_span!(
                    "http",
                    method = %request.method(),
                    path = %request.uri().path(),
                )
            })
            .on_request(tower_http::trace::DefaultOnRequest::new().level(tracing::Level::DEBUG))
            // At the default level an operator also sees what was refused (4xx — a 409 "goes
            // through its queue", a 403) and what was slow (over a second): both are the
            // questions asked after a race day, and both were invisible below debug.
            .on_response(
                |response: &axum::http::Response<_>, latency: std::time::Duration, _span: &tracing::Span| {
                    let status = response.status().as_u16();
                    let ms = latency.as_millis() as u64;
                    let waits = response.extensions().get::<LongPoll>().is_some();
                    if latency >= SLOW_REQUEST && !waits {
                        tracing::warn!(status, ms, "slow response");
                    } else if (400..500).contains(&status) {
                        tracing::info!(status, ms, "refused");
                    } else {
                        tracing::debug!(status, ms, "response");
                    }
                },
            )
            .on_failure(tower_http::trace::DefaultOnFailure::new().level(tracing::Level::WARN)),
    );

    // TLS if this machine has a certificate to serve, plain HTTP otherwise — decided here
    // so every binary that serves this router gets the same answer, and a venue machine
    // that has always worked keeps working. See [`crate::tls`] for why the hard part is
    // getting a browser to believe a certificate rather than serving one.
    #[cfg(feature = "auth")]
    {
        let names = crate::tls::names_for(lan_address());
        if let Some(files) = crate::tls::configured(&names)? {
            let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(
                &files.certificate,
                &files.key,
            )
            .await
            .with_context(|| {
                format!("reading the certificate at {}", files.certificate.display())
            })?;

            match crate::tls::fingerprint(&files.certificate) {
                // Worth reading out loud when a helper is asked to accept a warning: it is
                // the difference between trusting this machine and trusting whoever else
                // is on the venue's wifi.
                Ok(print) => tracing::info!(
                    %addr, self_signed = files.self_signed, %print,
                    "steel HTTPS server listening"
                ),
                Err(e) => {
                    tracing::info!(%addr, "steel HTTPS server listening; fingerprint unavailable: {e:#}")
                }
            }
            if files.self_signed {
                tracing::warn!(
                    "this certificate is this machine's own, so every browser will warn \
                     once before trusting it"
                );
            }

            axum_server::bind_rustls(addr, config)
                .serve(app.into_make_service_with_connect_info::<std::net::SocketAddr>())
                .await
                .context("running HTTPS server")?;
            return Ok(());
        }
    }

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding HTTP server to {addr}"))?;
    let bound = listener.local_addr().unwrap_or(addr);
    tracing::info!(%bound, "steel HTTP server listening");
    // With connection info: the auth layer needs the peer address to tell the person at
    // this machine's keyboard from somebody on the venue's wifi. See `local_operator`.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .context("running HTTP server")?;
    Ok(())
}

/// The scheme a client should be told to reach this machine by.
///
/// Read from the same configuration the server binds with, so an address published to the
/// venue network can never name a scheme the machine is not actually serving.
#[cfg(feature = "auth")]
pub fn served_scheme() -> &'static str {
    crate::tls::scheme(crate::tls::configured(&[]).ok().flatten().as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt; // oneshot

    /// **A push packed for a poor uplink arrives unpacked**, a plain one passes as it was, and
    /// an encoding nobody here knows is refused rather than read as JSON.
    #[cfg(feature = "auth")]
    #[tokio::test]
    async fn a_gzipped_body_reaches_the_handler_unpacked() {
        use std::io::Write as _;
        let app = accept_compressed_bodies(Router::new().route(
            "/echo",
            axum::routing::post(|body: String| async move { body }),
        ));
        let json = r#"{"readouts":[{"card":"2056180"}]}"#;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(json.as_bytes()).unwrap();
        let packed = encoder.finish().unwrap();

        let send = |encoding: Option<&str>, body: Vec<u8>| {
            let mut request = Request::builder().method("POST").uri("/echo");
            if let Some(encoding) = encoding {
                request = request.header("content-encoding", encoding);
            }
            app.clone().oneshot(request.body(Body::from(body)).unwrap())
        };
        let read = |res: axum::response::Response| async move {
            String::from_utf8(
                axum::body::to_bytes(res.into_body(), usize::MAX)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap()
        };

        let res = send(Some("gzip"), packed).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(read(res).await, json);

        let res = send(None, json.as_bytes().to_vec()).await.unwrap();
        assert_eq!(read(res).await, json);

        let res = send(Some("zstd-of-our-own"), json.as_bytes().to_vec())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    /// A client asks before packing a body, so the server has to say it can unpack one.
    #[test]
    fn the_version_says_this_server_takes_gzip() {
        assert_eq!(
            VersionInfo::current().request_encodings,
            vec!["gzip".to_owned()]
        );
    }

    #[tokio::test]
    async fn version_endpoint_returns_workspace_version() {
        let res = router()
            .oneshot(
                Request::builder()
                    .uri(API_VERSION_PATH)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: VersionInfo = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body, VersionInfo::current());
        assert_eq!(body.version, env!("CARGO_PKG_VERSION"));
    }

    /// A machine does not serve the deployment's administration.
    ///
    /// The frontend already declines to draw the link there, but a gate the interface
    /// keeps is a gate somebody reaches by typing an address. This is the one that
    /// decides, and it is asserted because the mount is a single line in a list of
    /// fifteen — the kind of line that gets added back by somebody wiring up the next
    /// route and copying the one above it.
    ///
    /// 404 rather than 401: these paths do not exist here at all, which is a different
    /// answer from "sign in first" and the honest one.
    #[cfg(all(feature = "auth", feature = "local"))]
    #[tokio::test]
    async fn a_venue_machine_serves_no_deployment_administration() {
        let dir = tempfile::tempdir().unwrap();
        let core = steel_core::Core::open(dir.path().join("db.redb")).unwrap();
        let services = crate::services::Services::shared(core);
        let app = attach_venue_machine_api(router(), services);

        for path in [
            crate::api::SUPER_ADMIN_OVERVIEW_PATH,
            crate::api::SUPER_ADMIN_ORGS_PATH,
            crate::api::SUPER_ADMIN_EVENTS_PATH,
            crate::api::SUPER_ADMIN_USERS_PATH,
        ] {
            let res = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::NOT_FOUND,
                "{path} is mounted on a machine"
            );
        }
    }
}

/// Every route a machine at a venue serves, over its own database.
///
/// Hoisted here rather than written out in steel_app because two things now serve it: the
/// desktop app, and the headless server (`steel_app_headless`) a machine with no display
/// runs — and a venue machine whose route list drifted from the app's would be a machine
/// that behaves differently in a way nobody would notice until a race. The differences
/// from steel_online's mounting are the point of the function, and each is a decision:
///
/// * **`attach_join`** — how an event that lives in the cloud gets onto this machine. The
///   cloud has nowhere to fetch one from, so it does not mount it.
/// * **`attach_plugin_source` with [`PluginSourcePolicy::MasterOnly`]** — a venue machine
///   hands a plugin's code to another machine only while it is the one running the race;
///   the cloud is the registry of record and serves any installed plugin.
/// * **`attach_venue`** — signing in with the race passphrase. Mounted here and *only*
///   here: a phrase said out loud across a car park must never be a credential on the
///   public internet, and that is enforced by not mounting the routes rather than by a
///   check somebody could later get wrong.
///
/// Mount **before** [`attach_auth`], which installs the verifier as a layer: a layer only
/// covers routes already on the router, so anything merged afterwards would be served
/// with no way to identify the caller.
#[cfg(feature = "auth")]
pub fn attach_venue_machine_api(
    router: Router,
    services: std::sync::Arc<crate::services::Services>,
) -> Router {
    attach_venue_machine_api_with(router, services, crate::StationHost::new())
}

/// As [`attach_venue_machine_api`], with a station handle the caller already holds — so a
/// binary can keep talking to the same station its routes are serving.
#[cfg(feature = "auth")]
pub fn attach_venue_machine_api_with(
    router: Router,
    services: std::sync::Arc<crate::services::Services>,
    station: crate::StationHost,
) -> Router {
    let router = crate::attach_station(router, station);
    let router = crate::attach_events(router, services.clone());
    // **No organisations.** A club is not a thing a laptop at a venue holds an opinion
    // about: it is a directory of who belongs to what, kept in one place so that a grant
    // made on Tuesday means something on Saturday, on every machine. A machine's own copy
    // of that could only ever be a stale fragment — the organisations of whoever happened
    // to sign in here — and every answer it gave would be a different answer from the
    // one the same person got in a browser.
    //
    // The store stays: `events_http::authorize` reads org memberships to work out a
    // caller's role on an event, and that has to keep working with the venue's uplink
    // down. What goes is the *routes* — the app reaches the cloud's directory directly
    // when it has a cloud, and shows nothing when it does not.
    // **No deployment administration either**, and for the same reason as the clubs above.
    // What that surface administers is the *deployment*: every organisation, every event,
    // everybody who has ever signed in, the slip every race prints. A machine holds one
    // copy of a handful of races, so the same screens here would answer from a fragment —
    // "all events" meaning the ones this laptop has joined — and every count would
    // disagree with the one the same person read in a browser, which is worse than not
    // offering the page. The frontend does not draw the link on a machine
    // (`can.administerTheDeployment`); this is what makes that a fact rather than a
    // decoration.
    let router = crate::attach_users(router, services.clone());
    let router = crate::attach_plugins(router, services.clone());
    let router = crate::attach_migrations(router, services.clone());
    let router = crate::attach_print_templates(router, services.clone());
    let router = crate::attach_si_card(router, services.clone());
    let router = crate::attach_live(router, services.clone());
    let router = crate::attach_readouts(router, services.clone());
    let router = crate::attach_jobs(router, services.clone());
    let router = crate::journal::attach_journal(router, services.clone());
    let router = crate::attach_master(router, services.clone());
    // What this machine is in the middle of, so the updater does not restart it mid-race.
    // Venue machines only: it walks every event to ask for its lease, which is four reads
    // on a laptop and a scan of the deployment on the cloud. See `master_http`.
    let router = crate::attach_machine_races(router, services.clone());
    let router = crate::attach_join(router, services.clone());
    let router = crate::attach_format_check(router, services.clone());
    let router = crate::attach_handover(router, services.clone());
    let router = crate::attach_export(router, services.clone());
    // Copies on this machine's own disk, taken on a timer. A venue machine holds the only
    // copy of the last few minutes of a race; the cloud does not, and does not mount this.
    let router = crate::attach_backups(router, services.clone());
    let router = crate::attach_venue(router, services.clone());
    let router = crate::attach_venue_pass(router, services.clone());
    let router = crate::attach_audit(router, services.clone());
    // Letting another machine in, and refusing one that has not been. The gate wraps
    // everything above it — including its own routes, which name the three ways in that stay
    // open — so a route added later is behind it without anybody remembering to do that.
    let router = crate::connections_http::attach_connections(router, services.clone());
    router.layer(axum::middleware::from_fn_with_state(
        services,
        crate::connections_http::gate,
    ))
}

/// This machine's address on the network people are standing on.
///
/// Found by asking the operating system which interface it would use to reach the wider
/// network — no packet is sent, a UDP socket is only "connected" so the routing table can
/// be consulted. Enumerating interfaces and picking one would mean choosing between a
/// docker bridge, a VPN and the wifi, and this asks the only component that actually
/// knows.
///
/// Here rather than in either binary because both a windowed venue machine and a headless
/// one have to publish the same answer: it is the address every client on the venue
/// network will send its changes to.
pub fn lan_address() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    // Any routable address will do; nothing is transmitted.
    socket.connect("203.0.113.1:80").ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}
