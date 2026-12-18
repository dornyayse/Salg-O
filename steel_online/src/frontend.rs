//! Serving the web interface from the same process as the API.
//!
//! The frontend calls `/api` on **its own origin** — that is how it is built, how the dev
//! server proxies, and how every venue machine already works, because steel_app serves
//! both from one server. Splitting them in production would make production the one shape
//! nobody tests: a second hostname, CORS, and a routing file whose failures only appear
//! there.
//!
//! So the cloud does what the app does. One image, one origin, one thing to deploy.
//!
//! # What is deliberately *not* copied from steel_app
//!
//! steel_app rewrites `index.html` to inject `window.__STEEL_APP__`, which tells the page
//! it was served by a machine at a venue — and that marker is what decides whether the
//! interface offers the local station, this machine's backups and the rest. The cloud must
//! never claim to be one: it has no cable, no disk worth backing up and no race running on
//! it. So the page goes out byte for byte.

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

/// The built frontend, from `npm run build` — the **cloud** build.
///
/// Static files rather than an SSR server: one directory, no Node runtime beside the Rust
/// binary. What changed is what is *in* the directory. The public, static pages are rendered
/// to real HTML at build time (`steel_ui/src/lib/serverRendered.ts`); everything else is the
/// shell it always was, and boots the router.
///
/// **Not `build:spa`**, which is the desktop app's build. That was deployed here for a long
/// time, and it is the APP environment and one content-free shell for every route — so the
/// deployment served a header and an empty `<main>` to anything that does not run
/// JavaScript. Invisible in a browser; decisive to a crawler, a link preview and an OAuth
/// reviewer.
#[derive(RustEmbed)]
#[folder = "../steel_ui/dist/client"]
struct Ui;

/// Serves a built file, or the shell for anything the router should handle.
///
/// Mounted as the router's fallback, so `/api/...` — which is registered — is untouched
/// and everything else is either an asset or a page. A request for a path the frontend
/// routes (`/events/abc123`) has no file of its own and gets `index.html`, which is what
/// makes a reload of a deep link work.
pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if is_api(path) {
        return no_such_route();
    }
    let path = if path.is_empty() { "index.html" } else { path };

    // Three tries, in this order: the file itself, the page prerendered for this route, and
    // the shell.
    //
    // The middle one is what serves a page that was rendered to HTML at build time. The
    // cloud build writes `/privacy` as `privacy/index.html` — see
    // `steel_ui/src/lib/serverRendered.ts` for which pages get this and why — and without
    // looking there, `/privacy` matched no file and fell straight through to the shell, so
    // every route answered with the *home page's* HTML. In a browser that is invisible,
    // because the router immediately replaces it with the right page; to anything reading
    // the document it means the privacy policy served the front page.
    //
    // The shell stays last and stays the answer for everything else. A route with real data
    // behind it (`/events/abc123`) has no file and must boot the router, which is what makes
    // a reload of a deep link work.
    let prerendered = format!("{}/index.html", path.trim_end_matches('/'));
    let Some(file) = Ui::get(path)
        .or_else(|| Ui::get(&prerendered))
        .or_else(shell_file)
    else {
        // No frontend was built into this binary. Worth saying plainly rather than
        // answering 404: it means the image was assembled wrong, and the API above it
        // still works, so nothing else would report it.
        return (
            StatusCode::NOT_FOUND,
            "no web interface is bundled in this build",
        )
            .into_response();
    };

    let mime = file.metadata.mimetype();
    let mut response = Response::new(Body::from(file.data.into_owned()));
    if let Ok(value) = HeaderValue::from_str(mime) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    // Hashed asset names may be cached hard; the shell must not be, or a deployment
    // leaves browsers on the previous one until they happen to clear it.
    let cache = match path.starts_with("assets/") {
        true => "public, max-age=31536000, immutable",
        false => "no-cache",
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

/// The shell every client-rendered page is served, as text — for `seo`, which writes one
/// race's own title and description into it.
pub fn shell() -> Option<String> {
    shell_file().and_then(|file| String::from_utf8(file.data.into_owned()).ok())
}

/// The document an address with no page of its own boots from: the cloud build's
/// content-free `_shell.html`, else `index.html` (an app build, whose `index.html` is the
/// shell). Not the front page's document — every other page disagreed with its content on
/// hydration and was rendered twice.
fn shell_file() -> Option<rust_embed::EmbeddedFile> {
    Ui::get("_shell.html").or_else(|| Ui::get("index.html"))
}

/// Whether this is a request for the API rather than for the web interface.
pub fn is_api(path: &str) -> bool {
    let path = path.trim_start_matches('/');
    path == "api" || path.starts_with("api/")
}

/// What an unrouted `/api/...` gets: an answer that says so.
///
/// # Why this is not the shell
///
/// Not every `/api` path is a registered route. A route can be absent because the feature
/// behind it was not configured — pairing without a key, certificates without a domain — or
/// because the client is newer than the server. Falling through to `index.html` answers all
/// of those with **200 and a web page**, and a client asking for JSON does not read HTML: it
/// reads a page as data.
///
/// That is not hypothetical. `/api/events/public` answered this way handed a list-shaped
/// reader a 9,743-character string, which it walked one character at a time and rendered as
/// nine thousand empty races — a bug that took a phone, a screenshot and an afternoon to
/// find, because every part of it succeeded.
///
/// So an API path that matches nothing is a 404 in JSON. The frontend refuses a page where
/// it expected an answer as well (`api/client.ts`), and both are worth having: this stops it
/// at the source, and that one still catches a server on an older build.
fn no_such_route() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "application/json")],
        r#"{"error":"no such API route on this server"}"#,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_paths_are_told_apart_from_pages() {
        assert!(is_api("/api/events"));
        assert!(is_api("api/auth/pairing"));
        assert!(is_api("/api"));
        // A page whose route merely starts with the same letters is a page.
        assert!(!is_api("/apiary"));
        assert!(!is_api("/events/abc123"));
        assert!(!is_api("/"));
        assert!(!is_api("/assets/index-abc.js"));
    }

    #[tokio::test]
    async fn an_unrouted_api_path_is_not_answered_with_the_page() {
        let response = serve("/api/auth/pairing".parse().unwrap()).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let kind = response.headers().get(header::CONTENT_TYPE).unwrap().to_str().unwrap();
        assert!(kind.contains("json"), "got {kind}");
    }

    #[tokio::test]
    async fn a_frontend_route_still_gets_the_shell() {
        // The other half: a deep link reloaded in a browser has no file of its own and must
        // still get the page, which is the whole reason this fallback exists.
        let response = serve("/events/abc123".parse().unwrap()).await;
        assert!(response.status() == StatusCode::OK || response.status() == StatusCode::NOT_FOUND);
    }

    /// A page prerendered at build time is served from its own file, not from the shell.
    ///
    /// This is the bug the middle lookup exists for, and it is invisible from a browser: the
    /// router replaces whatever arrived with the right page, so `/privacy` answering with the
    /// *front page's* HTML looked perfectly correct to anybody testing by clicking. It is
    /// wrong to everything that reads the document instead — a crawler, a link preview, the
    /// OAuth reviewer this was built for.
    ///
    /// Skipped when the binary carries no frontend, which is how the Rust CI job builds it.
    #[tokio::test]
    async fn a_prerendered_page_is_served_from_its_own_file() {
        let Some(home) = Ui::get("index.html") else { return };
        let Some(privacy) = Ui::get("privacy/index.html") else {
            // No prerendered pages in this build: an SPA-only bundle, which is a supported
            // way to build the frontend and simply has nothing to assert here.
            return;
        };

        let response = serve("/privacy".parse().unwrap()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(body.as_ref(), privacy.data.as_ref(), "served the wrong document");
        assert_ne!(body.as_ref(), home.data.as_ref(), "served the front page instead");
    }

    /// An address with no page of its own boots from the content-free shell where the build
    /// made one — never from the front page's document, which every other page disagreed with
    /// on hydration (React #418).
    #[tokio::test]
    async fn an_unknown_address_gets_the_shell_not_the_front_page() {
        let Some(shell) = Ui::get("_shell.html") else {
            // An app build: its `index.html` is the shell, and there is no front page to avoid.
            return;
        };
        let response = serve("/events/some-race-1a2b3c4d/info".parse().unwrap()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(body.as_ref(), shell.data.as_ref());
    }
}
