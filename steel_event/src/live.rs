//! "This race just changed", pushed: `GET /api/events/{id}/live`, a Server-Sent Events stream.
//!
//! A results screen used to ask every twenty seconds whether anything had happened. Now it is
//! told — and then asks, through the same public read it always used, so nothing here decides
//! what anybody may see. A notice carries no data: the event changed, read it again.
//!
//! **Where the notices come from.** Every tracked write is announced by `steel_core` once it
//! has committed (`Core::changes`). A write to a race's card reads or its format's data —
//! `{slug}:si_readout`, `{slug}:plugin:…` — becomes "race `slug` changed" on this process's bus.
//! A race being run from a venue machine is no different: what the machine syncs up is
//! written here like anything else.
//!
//! **Across servers.** The cloud runs more than one copy of itself, and a screen is connected
//! to one of them while a card read lands on another. So a server with a relay ([`set_relay`]
//! — steel_online's is Redis pub/sub) hands every notice to it, and the relay hands back the
//! other servers' ([`deliver`]). A machine has no relay and needs none: one process, one bus.
//!
//! SSE rather than a WebSocket: the notices go one way, it is plain HTTP through any proxy,
//! and the browser reconnects by itself. The page still asks on a slow timer as well, for the
//! stretch while a connection is down.

use std::convert::Infallible;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::header;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use steel_core::Core;
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt};

use crate::api::EVENTS_PATH;
use crate::auth::MaybeAuthUser;
use crate::http_error::ApiResult;
use crate::services::Services;

/// How many notices a slow screen may fall behind by; past that it is told it missed some,
/// which for "something changed" is just another "something changed".
const BACKLOG: usize = 1024;

fn bus() -> &'static broadcast::Sender<Arc<str>> {
    static BUS: OnceLock<broadcast::Sender<Arc<str>>> = OnceLock::new();
    BUS.get_or_init(|| broadcast::channel(BACKLOG).0)
}

type Relay = Box<dyn Fn(&str) + Send + Sync>;
static RELAY: OnceLock<Relay> = OnceLock::new();

/// Hands every notice raised here to the other servers too. Set once, at start-up.
pub fn set_relay(publish: impl Fn(&str) + Send + Sync + 'static) {
    let _ = RELAY.set(Box::new(publish));
}

/// A notice from another server, for the screens connected to this one.
pub fn deliver(slug: &str) {
    // A queue notice from another server is for the borrower waiting here, not for screens.
    if let Some(race) = slug.strip_prefix(QUEUE_NOTICE) {
        wake(race);
        return;
    }
    let _ = bus().send(Arc::from(slug));
}

// ---- the borrower's long poll ----------------------------------------------------------

/// How a queue notice is marked on the relay, beside a race's plain slug.
const QUEUE_NOTICE: &str = "queue|";

fn waiters() -> &'static std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>> {
    static WAITERS: OnceLock<std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>> = OnceLock::new();
    WAITERS.get_or_init(Default::default)
}

/// What a borrower's held collection waits on (`master_http`): woken the moment the race's queue
/// or lease is written — a change from home, the race asked back — on this server or, through the
/// relay, another. The collection still looks on a slow timer, for a notice lost on the way.
pub fn queue_waiter(slug: &str) -> Arc<tokio::sync::Notify> {
    waiters().lock().unwrap().entry(slug.to_owned()).or_default().clone()
}

fn wake(slug: &str) {
    if let Some(waiter) = waiters().lock().unwrap().get(slug) {
        waiter.notify_waiters();
    }
}

/// The race whose queue or lease a namespace is: news to its borrower, not to its screens.
fn machinery_of(namespace: &str) -> Option<&str> {
    let (slug, rest) = namespace.split_once(':')?;
    (rest == crate::change_queue::QUEUE_SUFFIX || rest == crate::master::MASTER_SUFFIX).then_some(slug)
}

/// The race a namespace belongs to, where a write there is news to a results screen: its card
/// reads and its format's data. Machinery — the lease, the queue, the replication log — is not.
pub fn race_of(namespace: &str) -> Option<&str> {
    let (slug, rest) = namespace.split_once(':')?;
    (rest == crate::readout::SI_READOUT_SUFFIX || rest.starts_with("plugin:")).then_some(slug)
}

/// Turns a core's committed writes into notices, for as long as the process runs.
fn bridge(core: &Core) {
    let mut changes = core.changes();
    tokio::spawn(async move {
        loop {
            match changes.recv().await {
                Ok(namespace) => {
                    if let Some(slug) = machinery_of(&namespace) {
                        wake(slug);
                        if let Some(relay) = RELAY.get() {
                            relay(&format!("{QUEUE_NOTICE}{slug}"));
                        }
                    }
                    if let Some(slug) = race_of(&namespace) {
                        let _ = bus().send(Arc::from(slug));
                        if let Some(relay) = RELAY.get() {
                            relay(slug);
                        }
                    }
                }
                // Fell behind a burst: the screens it would have told will be told by the next
                // write, and miss nothing they could not get by asking.
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

/// Mounts the stream, and starts turning this server's writes into notices.
pub fn attach_live(router: Router, services: Arc<Services>) -> Router {
    bridge(&services.core);
    let live = Router::new()
        .route(&format!("{EVENTS_PATH}/{{eid}}/live"), get(live))
        .with_state(services);
    router.merge(live)
}

/// The stream for one race. Anybody who could read its public results may listen: a notice
/// says nothing they could not learn by asking.
async fn live(
    State(services): State<Arc<Services>>,
    Path(eid): Path<String>,
    MaybeAuthUser(claims): MaybeAuthUser,
    parts: axum::http::request::Parts,
) -> ApiResult<impl IntoResponse> {
    let (event, _access) = crate::events_http::authorize_public(&services, &eid, claims.as_ref()).await?;
    // So many streams to one address and no more: each is a connection held open, and one
    // address holding thousands is a script, not a venue.
    let open = Listening::begin(crate::rate_limit::address_of(&parts.headers, &parts.extensions))
        .ok_or_else(|| crate::http_error::ApiError::TooManyRequests("too many live streams are open from here".into()))?;
    let stream = notices(event.slug).map(move |notice| {
        // Held by the stream, so it is let go when the listener goes.
        let _ = &open;
        notice
    });
    Ok((
        // A proxy that buffers or compresses the response holds every notice until it has a
        // page's worth — the browser, which asks for gzip, then saw nothing at all while curl
        // saw every notice. `no-transform` is what tells a compressing proxy to leave it alone;
        // `x-accel-buffering` is nginx's own switch for the same.
        [
            (header::CACHE_CONTROL, "no-cache, no-transform"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(20))),
    ))
}

/// Live streams open to one address at once; `STEEL_LIVE_STREAMS_PER_ADDRESS` says otherwise.
/// Two hundred is a hall of organisers' pages and screens behind one address, several times
/// over; a results page is not live unless somebody chooses (`docs/SYNC.md`).
const STREAMS_PER_ADDRESS: usize = 200;

fn listening() -> &'static std::sync::Mutex<std::collections::HashMap<String, usize>> {
    static OPEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> = std::sync::OnceLock::new();
    OPEN.get_or_init(Default::default)
}

/// One open stream, counted against its address for as long as it is held.
struct Listening(String);

impl Listening {
    fn begin(who: String) -> Option<Self> {
        static AT_MOST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let at_most = *AT_MOST.get_or_init(|| {
            std::env::var("STEEL_LIVE_STREAMS_PER_ADDRESS").ok().and_then(|v| v.trim().parse().ok()).filter(|n| *n > 0).unwrap_or(STREAMS_PER_ADDRESS)
        });
        Self::begin_within(who, at_most)
    }

    fn begin_within(who: String, at_most: usize) -> Option<Self> {
        let mut open = listening().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let count = open.entry(who.clone()).or_insert(0);
        if *count >= at_most {
            return None;
        }
        *count += 1;
        Some(Self(who))
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        let mut open = listening().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(count) = open.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.0);
            }
        }
    }
}

fn notices(slug: String) -> impl Stream<Item = Result<Event, Infallible>> {
    // Said once on connecting, so a screen that was disconnected asks again at once rather than
    // waiting for the next change to find out what it missed.
    // A data line on every notice: an SSE event with none is dropped by the browser unseen —
    // which is how a stream curl printed faithfully did nothing at all in a page.
    let hello = tokio_stream::once(Ok(Event::default().event("ready").data("1")));
    let changed = BroadcastStream::new(bus().subscribe()).filter_map(move |notice| match notice {
        Ok(race) if *race == *slug => Some(Ok(Event::default().event("changed").data("1"))),
        Ok(_) => None,
        // Missed some: one of them may have been this race's.
        Err(_) => Some(Ok(Event::default().event("changed").data("1"))),
    });
    hello.chain(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::Actor;

    #[test]
    fn so_many_streams_to_one_address_and_one_ending_makes_room() {
        let who = || "address:stream-test".to_owned();
        let (a, b) = (Listening::begin_within(who(), 2).unwrap(), Listening::begin_within(who(), 2).unwrap());
        assert!(Listening::begin_within(who(), 2).is_none(), "the third from one address");
        assert!(Listening::begin_within("address:another".into(), 2).is_some(), "another address has its own");
        drop(a);
        assert!(Listening::begin_within(who(), 2).is_some(), "one ended, one more may begin");
        drop(b);
    }
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    /// The whole of it: a public race's stream says it is ready, and a card read stored
    /// afterwards is a "changed" on it.
    #[tokio::test]
    async fn a_card_read_is_pushed_to_the_screens_watching_the_race() {
        let dir = tempfile::tempdir().unwrap();
        let services = Arc::new(Services::new(Core::open(dir.path().join("db.redb")).unwrap()));
        let event = services.events.create_owned_by("Live race", "owner", &Actor::system()).await.unwrap();
        services
            .events
            .set_visibility(&event.id, crate::org::Visibility::Public, &Actor::system())
            .await
            .unwrap();
        let app = crate::http::attach_auth(
            attach_live(crate::http::router(), services.clone()),
            Arc::new(crate::auth::tests::verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        );

        let res = app
            .oneshot(Request::get(format!("{EVENTS_PATH}/{}/live", event.id)).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        let mut body = res.into_body().into_data_stream();
        let next = async |body: &mut _| -> String {
            let chunk: Option<Result<axum::body::Bytes, axum::Error>> =
                tokio::time::timeout(Duration::from_secs(5), StreamExt::next(body)).await.expect("in time");
            String::from_utf8(chunk.expect("a frame").unwrap().to_vec()).unwrap()
        };
        assert!(next(&mut body).await.contains("event: ready"));

        let read: crate::readout::SiReadout = serde_json::from_value(serde_json::json!({
            "id": "r1", "card_number": "1001", "punches": [{ "timestamp": 36000, "control": "FINISH" }]
        }))
        .unwrap();
        services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap();
        assert!(next(&mut body).await.contains("event: changed"));
    }

    #[test]
    fn a_races_reads_and_data_are_news_and_its_machinery_is_not() {
        assert_eq!(race_of("salgo-kupa-bdfa2658:si_readout"), Some("salgo-kupa-bdfa2658"));
        assert_eq!(race_of("salgo-kupa-bdfa2658:plugin:multiday:competitors"), Some("salgo-kupa-bdfa2658"));
        assert_eq!(race_of("salgo-kupa-bdfa2658:si_readout_fp"), None);
        assert_eq!(race_of("salgo-kupa-bdfa2658:_master"), None);
        assert_eq!(race_of("events"), None);
    }
}
