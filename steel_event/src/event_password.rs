//! **A public event behind a password** — published, but its results read only by somebody who
//! knows the password: a club race whose people would rather not be on the open internet.
//!
//! The event stays `Visibility::Public` (listed, reachable) and carries `public_passwords` —
//! several, any one of which opens it, so each group can have its own.
//! A request presents a password in the [`HEADER`]; middleware at the serving edge
//! ([`scope`]) holds it for the request, and [`unlocks`] is what the access rules ask —
//! so a member is never asked, and everybody else is treated as on a private event until the
//! right password comes with the request. The public routes answer
//! [`ApiError::PasswordRequired`](crate::http_error::ApiError) rather than a 404, so a page can
//! ask for it.

use crate::event::Event;

/// Where a request presents an event's password.
pub const HEADER: &str = "x-steel-event-password";

tokio::task_local! {
    static PRESENTED: Option<String>;
    /// Whose request it is, for counting wrong passwords (`rate_limit::RESULTS_PASSWORD`).
    static WHO: String;
}

/// The password this request presented, if any.
pub fn presented() -> Option<String> {
    PRESENTED.try_with(Clone::clone).ok().flatten()
}

/// Whether this request may read `event` as the public may: it has no password, or the
/// request presented one of them.
pub fn unlocks(event: &Event) -> bool {
    let passwords = event.passwords();
    if passwords.is_empty() {
        return true;
    }
    let Some(given) = presented() else { return false };
    // Every one compared, so the time taken does not say which matched.
    let right = passwords.iter().fold(false, |found, password| same(given.as_bytes(), password.as_bytes()) | found);
    // A wrong one is a strike against whoever sent it: ten different ones in ten minutes and
    // they are out ([`scope`] refuses them). The same wrong one again is not another — a page
    // left open with a password since changed asks with it on every refresh.
    if !right && let Ok(who) = WHO.try_with(Clone::clone) {
        crate::rate_limit::RESULTS_PASSWORD.strike(&who, &given);
    }
    right
}

/// Whether `event` is public but held behind a password this request did not present.
pub fn locked(event: &Event) -> bool {
    event.visibility == crate::org::Visibility::Public && !unlocks(event)
}

/// Compared without stopping at the first difference, so the time taken says nothing about
/// how much of a guess was right.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Runs `work` as a request presenting `password` — what [`scope`] does for a real request,
/// and what a test calling a router directly does instead.
pub async fn with_presented<F: std::future::Future>(password: Option<String>, work: F) -> F::Output {
    PRESENTED.scope(password, work).await
}

/// Middleware: holds the request's presented password while it is handled.
pub async fn scope(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let given = request
        .headers()
        .get(HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .filter(|v| !v.is_empty());
    let who = crate::rate_limit::address_of(request.headers(), request.extensions());
    // Out for wrong passwords: refused while presenting one at all, right or wrong. Without
    // one the request is the public's like anybody's, and is answered as such.
    if given.is_some()
        && let Err(refused) = crate::rate_limit::RESULTS_PASSWORD.admit(&who)
    {
        return axum::response::IntoResponse::into_response(refused);
    }
    WHO.scope(who, with_presented(given, next.run(request))).await
}
