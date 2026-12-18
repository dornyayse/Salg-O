//! Addressing an event by its slug as well as by its id.
//!
//! Every event has both: an id (`Uuid::new_v4().simple()`, thirty-two hex characters) and a slug
//! (`{slugified-name}-{id[..8]}`). Storage keys are the id, a format's storage namespaces are
//! the slug, and the URL is the slug — because that address is sent to a club, printed on a page
//! and read down a phone. This is the one place that translates.
//!
//! **A middleware rather than thirty-nine handlers.** That many routes hang off
//! `{EVENTS_PATH}/{id}`, and teaching each to accept either form would be thirty-nine chances to
//! forget one — the forgotten one found by somebody whose link half-works. The path is rewritten
//! once, before routing, and every handler keeps taking an id.
//!
//! **Telling them apart costs nothing.** An id is thirty-two hex characters and a slug never is:
//! it either carries a dash or (for a name that slugifies to nothing) is the eight-character id
//! prefix alone. So the common case — every internal caller and every stored reference — is a
//! string length and a character class, with no database read.
//!
//! **Resolution is one cheap lookup, then remembered.** The slug ends in the first eight
//! characters of the id, so the id is found by listing key *names* under that prefix
//! (`keys_by_prefix`, which reads no documents); the one document then read is checked to carry
//! the slug asked for, since a prefix could match more than one id. The answer is cached for the
//! life of the process and never invalidated, which is safe because **both halves are
//! immutable**: an id is assigned once, and a slug is built at creation and deliberately not
//! rebuilt on rename (`Event::rename` writes `$.name` alone), so last week's link still works.
//! Only successful resolutions are cached — a slug that does not resolve yet, because another
//! replica has just created it, is looked up again rather than remembered as absent.
//!
//! An unknown handle is passed through untouched and the route answers as it would have: 404,
//! or the ordinary route for `/api/events/public`, a literal segment sitting where a handle goes.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;

use crate::event::EVENTS_NAMESPACE;
use crate::services::Services;

/// How long an id is, and what it is made of.
const ID_LENGTH: usize = 32;

/// Whether this is already an event id, and so needs no translation.
pub fn looks_like_an_id(handle: &str) -> bool {
    handle.len() == ID_LENGTH && handle.chars().all(|c| c.is_ascii_hexdigit())
}

/// Slug to id, for the slugs this process has already seen.
#[derive(Clone, Default)]
pub struct HandleCache(Arc<RwLock<HashMap<String, String>>>);

impl HandleCache {
    fn get(&self, slug: &str) -> Option<String> {
        self.0.read().ok()?.get(slug).cloned()
    }

    fn remember(&self, slug: &str, id: &str) {
        if let Ok(mut held) = self.0.write() {
            held.insert(slug.to_owned(), id.to_owned());
        }
    }
}

/// The id an event slug belongs to, or `None` when nothing here answers to it.
///
/// Takes ids too, and hands them straight back: a caller with a handle from a URL should not
/// have to know which kind it is holding.
pub async fn resolve(
    services: &Services,
    cache: &HandleCache,
    handle: &str,
) -> Option<String> {
    if looks_like_an_id(handle) {
        return Some(handle.to_owned());
    }
    if let Some(id) = cache.get(handle) {
        return Some(id);
    }

    // The slug's tail is the id's head. `rsplit` rather than `split` because a slugified
    // name contains dashes of its own — `nyilvanos-tajfuto-verseny-9c01a78e`.
    let prefix = handle.rsplit('-').next().unwrap_or(handle);
    if prefix.is_empty() || !prefix.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }

    let ids = services
        .events
        .core_handle()
        .keys_by_prefix(EVENTS_NAMESPACE, prefix)
        .await
        .ok()?;
    for id in ids.iter().cloned() {
        // Read the document to confirm, rather than trusting the prefix: eight hex
        // characters are not a lot, and answering with the wrong race is worse than
        // answering with none.
        if let Ok(Some(event)) = services.events.get(&id).await
            && event.slug == handle
        {
            cache.remember(handle, &event.id);
            return Some(event.id);
        }
    }
    // **The short form: the id's first eight characters alone** — the tail of every slug, and
    // what a printed slip's link carries (`/r/bdfa2658/…`), where the name would be most of a
    // line on a 58mm roll. Only where exactly one event starts so: eight hex characters are a
    // lot of races, and two answering to one link means it names neither.
    if handle == prefix && handle.len() == SHORT_LENGTH && ids.len() == 1 {
        cache.remember(handle, &ids[0]);
        return Some(ids[0].clone());
    }
    None
}

/// How long the short form of an event's handle is: the head of its id, the tail of its slug.
pub const SHORT_LENGTH: usize = 8;

/// State the layer needs: somewhere to look events up, and somewhere to remember them.
#[derive(Clone)]
struct Handles {
    services: Arc<Services>,
    cache: HandleCache,
}

/// Wraps a router so a slug in the path becomes an id **before** anything is routed.
///
/// Not `Router::layer`, which is the obvious thing and does not work: middleware added that
/// way runs *after* matchit has matched the path and captured `{id}`, so the handler's
/// `Path` extractor has already been handed the slug and rewriting the URI changes nothing.
/// The test `a_request_for_a_slug_reaches_the_route_that_takes_an_id` is what caught it.
///
/// So the real router becomes the fallback service of an empty one: every request meets the
/// middleware first, and routing happens inside, on the path it produced. Applied at the
/// serving edge (`http::serve_router`) rather than by each caller, because an outer
/// `.fallback(...)` added afterwards would silently replace this and take slugs out again.
pub fn before_routing(router: Router, services: Arc<Services>) -> Router {
    // An outer router with no routes of its own: everything falls through to `router`, and
    // the layer here runs before *that* router matches anything. `Router::layer` covers the
    // fallback as well as the routes, which is what makes this work with no tower import.
    Router::new().fallback_service(router).layer(axum::middleware::from_fn_with_state(
        Handles { services, cache: HandleCache::default() },
        translate,
    ))
}

async fn translate(State(handles): State<Handles>, mut request: Request, next: Next) -> Response {
    if let Some(rewritten) = rewritten_path(&handles, request.uri().path()).await {
        let mut parts = request.uri().clone().into_parts();
        let query = request.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
        if let Ok(path_and_query) = format!("{rewritten}{query}").parse() {
            parts.path_and_query = Some(path_and_query);
            if let Ok(uri) = axum::http::Uri::from_parts(parts) {
                *request.uri_mut() = uri;
            }
        }
    }
    next.run(request).await
}

/// The path with its event handle translated, or `None` when there is nothing to do.
async fn rewritten_path(handles: &Handles, path: &str) -> Option<String> {
    let rest = path.strip_prefix("/api/events/")?;
    let (handle, tail) = match rest.split_once('/') {
        Some((handle, tail)) => (handle, Some(tail)),
        None => (rest, None),
    };
    if handle.is_empty() || looks_like_an_id(handle) {
        return None;
    }
    // Percent-encoding: a slug is `[a-z0-9-]` by construction, but what arrives is whatever
    // was typed, and resolving the decoded form is what makes a pasted, encoded link work.
    let decoded = percent_decode(handle);
    let id = resolve(&handles.services, &handles.cache, &decoded).await?;
    Some(match tail {
        Some(tail) => format!("/api/events/{id}/{tail}"),
        None => format!("/api/events/{id}"),
    })
}

/// Minimal percent-decoding, for the one character class a slug can arrive in.
fn percent_decode(input: &str) -> String {
    if !input.contains('%') {
        return input.to_owned();
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&input[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Event;
    use steel_core::Core;

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (Arc::new(Services::new(core)), dir)
    }

    async fn an_event(services: &Arc<Services>, name: &str) -> Event {
        services.events.create(name, &crate::audit::Actor::system()).await.unwrap()
    }

    #[test]
    fn an_id_is_recognised_without_asking_anybody() {
        assert!(looks_like_an_id("9c01a78e4df04b539c3b8535d5b06e77"));
        // A slug never collides with that: it has a dash, or it is eight characters.
        assert!(!looks_like_an_id("nyilvanos-tajfuto-verseny-9c01a78e"));
        assert!(!looks_like_an_id("9c01a78e"));
        assert!(!looks_like_an_id("public"));
        assert!(!looks_like_an_id("9c01a78e4df04b539c3b8535d5b06e7"), "one short");
        assert!(!looks_like_an_id("9c01a78e4df04b539c3b8535d5b06e7z"), "not hex");
    }

    #[tokio::test]
    async fn a_slug_resolves_to_its_event() {
        let (services, _dir) = services();
        let event = an_event(&services, "Nyilvános tájfutó verseny").await;
        let cache = HandleCache::default();

        assert_eq!(resolve(&services, &cache, &event.slug).await.as_ref(), Some(&event.id));
        // And so does the id, so a caller holding either never has to know which.
        assert_eq!(resolve(&services, &cache, &event.id).await.as_ref(), Some(&event.id));
    }

    /// The short form a slip prints: the id's first eight characters, the slug's tail.
    #[tokio::test]
    async fn the_head_of_the_id_alone_resolves_too() {
        let (services, _dir) = services();
        let event = an_event(&services, "Salgó Kupa").await;
        let cache = HandleCache::default();
        assert_eq!(resolve(&services, &cache, &event.id[..8]).await.as_ref(), Some(&event.id));
        // Not any shorter: seven characters are not a handle.
        assert_eq!(resolve(&services, &cache, &event.id[..7]).await, None);
    }

    #[tokio::test]
    async fn a_renamed_event_keeps_answering_to_the_link_that_was_sent() {
        // The reason the slug is not rebuilt on rename, asserted rather than assumed.
        let (services, _dir) = services();
        let event = an_event(&services, "Saturday race").await;
        let sent_last_week = event.slug.clone();
        services
            .events
            .rename(&event.id, "Saturday race — cancelled", &crate::audit::Actor::system())
            .await
            .unwrap();

        let cache = HandleCache::default();
        assert_eq!(resolve(&services, &cache, &sent_last_week).await.as_ref(), Some(&event.id));
    }

    #[tokio::test]
    async fn a_handle_nobody_knows_resolves_to_nothing() {
        let (services, _dir) = services();
        let cache = HandleCache::default();
        for unknown in ["public", "not-a-race-deadbeef", "", "-", "café"] {
            assert_eq!(resolve(&services, &cache, unknown).await, None, "{unknown:?}");
        }
    }

    #[tokio::test]
    async fn the_path_is_rewritten_and_everything_after_it_is_kept() {
        let (services, _dir) = services();
        let event = an_event(&services, "Two rounds one card").await;
        let handles = Handles { services, cache: HandleCache::default() };
        let id = &event.id;

        assert_eq!(
            rewritten_path(&handles, &format!("/api/events/{}", event.slug)).await,
            Some(format!("/api/events/{id}"))
        );
        assert_eq!(
            rewritten_path(&handles, &format!("/api/events/{}/master/log", event.slug)).await,
            Some(format!("/api/events/{id}/master/log"))
        );
        // Already an id, or not an event path at all: untouched, and no lookup done.
        assert_eq!(rewritten_path(&handles, &format!("/api/events/{id}/members")).await, None);
        assert_eq!(rewritten_path(&handles, "/api/events").await, None);
        assert_eq!(rewritten_path(&handles, "/api/organisations/x").await, None);
        // The literal route that sits where a handle goes.
        assert_eq!(rewritten_path(&handles, "/api/events/public").await, None);
    }

    /// The layer, not just the function it calls — mounted the way a server mounts it.
    #[tokio::test]
    async fn a_request_for_a_slug_reaches_the_route_that_takes_an_id() {
        use axum::body::Body;
        use axum::http::{Request as HttpRequest, StatusCode};
        use tower::ServiceExt;

        let (services, _dir) = services();
        let event = an_event(&services, "Two rounds one card").await;

        let router = before_routing(
            Router::new().route(
                "/api/events/{id}",
                axum::routing::get(|axum::extract::Path(id): axum::extract::Path<String>| async move { id }),
            ),
            services,
        );

        let response = router
            .oneshot(
                HttpRequest::builder()
                    .uri(format!("/api/events/{}", event.slug))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let seen = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&seen), event.id, "the handler must receive the id");
    }

    #[tokio::test]
    async fn an_encoded_slug_still_arrives_somewhere() {
        let (services, _dir) = services();
        let event = an_event(&services, "Two rounds").await;
        let handles = Handles { services, cache: HandleCache::default() };
        let encoded = event.slug.replace('-', "%2D");
        assert_eq!(
            rewritten_path(&handles, &format!("/api/events/{encoded}")).await,
            Some(format!("/api/events/{}", event.id))
        );
    }
}
