//! **What keeps one server standing when it is asked for more than it has** —
//! `docs/RATE_LIMITS.md`, *The server's own limits*.
//!
//! The proxy in front turns a flood away and the rate limits stop guessing; neither stops a
//! server of half a core from being asked, honestly, for more at once than it can answer.
//! Two limits, on every request to the cloud:
//!
//! - **So many at once** ([`AT_ONCE`]). Past it a request is told straight away to come back
//!   in a moment, rather than joining a queue that only grows: a queue is memory, and a
//!   server short of it is killed, taking the requests it could have answered with it.
//! - **So long each** ([`A_READ`], [`A_WRITE`]). One that is still not answered is given up
//!   on, so a request stuck behind something does not hold what it holds for ever.
//!
//! A live stream and a socket are not counted or cut: their handlers answer at once and what
//! follows is the stream itself, which this never sees. A held request (`?wait=`) is twenty-
//! five seconds, inside either limit.

use std::sync::OnceLock;
use std::time::Duration;

use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::sync::Semaphore;

/// Requests being answered at once. `STEEL_REQUESTS_AT_ONCE` says otherwise.
const AT_ONCE: usize = 2_000;
/// How long a read may take. `STEEL_READ_SECONDS`.
const A_READ: Duration = Duration::from_secs(60);
/// How long a write may take — an import, an upload on a slow line. `STEEL_WRITE_SECONDS`.
const A_WRITE: Duration = Duration::from_secs(180);

struct Limits {
    turns: Semaphore,
    read: Duration,
    write: Duration,
}

fn limits() -> &'static Limits {
    static LIMITS: OnceLock<Limits> = OnceLock::new();
    LIMITS.get_or_init(|| {
        let number = |name: &str| std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|n| *n > 0);
        Limits {
            turns: Semaphore::new(number("STEEL_REQUESTS_AT_ONCE").map_or(AT_ONCE, |n| n as usize)),
            read: number("STEEL_READ_SECONDS").map_or(A_READ, Duration::from_secs),
            write: number("STEEL_WRITE_SECONDS").map_or(A_WRITE, Duration::from_secs),
        }
    })
}

/// Middleware: the two limits, outside everything that does work.
pub async fn guard(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    held(limits(), request, next).await
}

async fn held(limits: &Limits, request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let Ok(_turn) = limits.turns.try_acquire() else {
        tracing::warn!("refusing a request: as many as this server answers at once are being answered");
        return busy("the server is busy; try again in a moment", 2);
    };
    let reads = matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let allowed = if reads { limits.read } else { limits.write };
    let what = format!("{} {}", request.method(), request.uri().path());
    match tokio::time::timeout(allowed, next.run(request)).await {
        Ok(response) => response,
        Err(_) => {
            tracing::warn!(request = %what, seconds = allowed.as_secs(), "gave up on a request that was not answered in time");
            busy("that took too long and was given up on; try again", 5)
        }
    }
}

/// `503` with when to come back: what a client that retries, and a proxy, both understand.
fn busy(why: &'static str, retry_after: u64) -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, [(header::RETRY_AFTER, retry_after.to_string())], why).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use axum::routing::get;
    use tower::ServiceExt;

    fn app(limits: &'static Limits) -> Router {
        Router::new()
            .route("/quick", get(|| async { "ok" }))
            .route("/slow", get(|| async { tokio::time::sleep(Duration::from_secs(5)).await; "late" }).post(|| async { tokio::time::sleep(Duration::from_millis(300)).await; "written" }))
            .layer(axum::middleware::from_fn(move |request, next| held(limits, request, next)))
    }

    fn leaked(at_once: usize, read_ms: u64, write_ms: u64) -> &'static Limits {
        Box::leak(Box::new(Limits { turns: Semaphore::new(at_once), read: Duration::from_millis(read_ms), write: Duration::from_millis(write_ms) }))
    }

    async fn ask(app: &Router, method: &str, path: &str) -> StatusCode {
        app.clone().oneshot(Request::builder().method(method).uri(path).body(Body::empty()).unwrap()).await.unwrap().status()
    }

    #[tokio::test]
    async fn a_request_not_answered_in_time_is_given_up_on_and_a_write_has_longer() {
        let app = app(leaked(10, 100, 1_000));
        assert_eq!(ask(&app, "GET", "/quick").await, StatusCode::OK);
        assert_eq!(ask(&app, "GET", "/slow").await, StatusCode::SERVICE_UNAVAILABLE, "a read past its time");
        assert_eq!(ask(&app, "POST", "/slow").await, StatusCode::OK, "a write of 300 ms inside a write's time");
    }

    #[tokio::test]
    async fn past_so_many_at_once_the_next_is_told_to_come_back() {
        let limits = leaked(2, 10_000, 10_000);
        let app = app(limits);
        let slow = |app: Router| tokio::spawn(async move { ask(&app, "POST", "/slow").await });
        let (a, b) = (slow(app.clone()), slow(app.clone()));
        tokio::time::sleep(Duration::from_millis(50)).await;
        let third = app.clone().oneshot(Request::get("/quick").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(third.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(third.headers().get(header::RETRY_AFTER).unwrap(), "2");
        assert_eq!((a.await.unwrap(), b.await.unwrap()), (StatusCode::OK, StatusCode::OK), "the two being answered are");
        assert_eq!(ask(&app, "GET", "/quick").await, StatusCode::OK, "and there is room again afterwards");
    }
}
