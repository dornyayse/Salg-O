//! The identity of the person sitting at this machine, when there is no account.
//!
//! # Why this exists
//!
//! An event that never leaves one laptop should not need an internet account to create.
//! A club night in a wood with no signal is the case steel exists for, and requiring a
//! verified Firebase user before anything can be typed makes the offline half of the
//! application depend on the online half being reachable at least once.
//!
//! So a venue machine mints itself an identity on first use and keeps it in its own
//! database. It is an ordinary uid as far as everything downstream is concerned: it owns
//! the events it creates, RBAC decides what it may touch, and the change history records
//! it by name like anybody else.
//!
//! # Who gets to be it, and why that is safe
//!
//! **Loopback only.** steel_app binds `0.0.0.0:1421` so helpers on the venue's wifi can
//! reach it, and an unauthenticated request from *there* must never be the machine's
//! operator — that would make everybody on the wifi an owner. A request with no token is
//! this identity only when it came from the machine itself.
//!
//! That line is defensible rather than arbitrary: somebody with a shell or a browser on
//! this laptop can already read the database file off the disk. Granting them the
//! operator identity adds nothing they did not have, while a LAN client has to sign in
//! with an account or with the event's shared phrase exactly as before.
//!
//! **Not a web page on this machine.** A browser here is on loopback whatever it shows, so
//! [`guard`] refuses a loopback request that names a foreign host or comes from a foreign
//! page — see `docs/HISTORY.md`, *Signing in*.
//!
//! It is also **only ever offered by a venue machine**. steel_online never installs it,
//! where "loopback" would mean a process inside the container rather than a person.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

/// Namespace holding this machine's own bookkeeping. Untracked: the change history is a
/// record of the race, not of the machine's own paperwork.
const NAMESPACE: &str = "machine";
const KEY: &str = "operator";

/// Marks a uid as one of these rather than a Firebase account.
///
/// Prefixed so it can never collide with a Firebase uid, and so a uid seen anywhere —
/// the history, a membership list — is self-describing about where it came from.
pub const UID_PREFIX: &str = "machine:";

/// This machine's own operator identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalOperator {
    /// `machine:{random}`, stable for the life of the installation.
    pub uid: String,
    /// What to call it on screen and in the history.
    pub name: String,
    /// When this machine first minted it, for somebody reading the database later.
    pub created_at: String,
}

impl LocalOperator {
    /// Reads this machine's identity, creating it the first time.
    ///
    /// Generated rather than derived from anything about the hardware: a MAC address or a
    /// hostname would make two machines restored from one disk image the same person, and
    /// the point of this identity is to be one machine's.
    pub async fn load_or_create(core: &Core) -> Result<Self> {
        if let Some(held) = core.get::<Self>(NAMESPACE, KEY).await? {
            return Ok(held);
        }
        let operator = Self {
            uid: format!("{UID_PREFIX}{}", uuid::Uuid::new_v4().simple()),
            name: "This machine".to_owned(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        core.set_untracked(NAMESPACE, KEY, &operator).await?;
        tracing::info!(uid = %operator.uid, "minted this machine's own operator identity");
        Ok(operator)
    }

    /// The claims every handler already expects, so nothing downstream needs to know that
    /// this caller never signed in to anything.
    #[cfg(feature = "auth")]
    pub fn claims(&self) -> crate::auth::FirebaseClaims {
        // A far-future expiry rather than a real one: nothing verifies this and there is
        // nothing to refresh it from. The identity is as durable as the database it lives
        // in, which is the honest lifetime for "the machine itself".
        crate::auth::FirebaseClaims {
            sub: self.uid.clone(),
            email: None,
            email_verified: Some(false),
            name: Some(self.name.clone()),
            picture: None,
            exp: u64::MAX,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        }
    }
}

/// Whether a uid belongs to a machine rather than to a person with an account.
pub fn is_local_operator(uid: &str) -> bool {
    uid.starts_with(UID_PREFIX)
}

/// Refuses a request from this machine that a web page could have made on somebody's behalf.
///
/// Loopback is the line [`LocalOperator`] (and the Google handoff, and the venue pass) trusts,
/// and a browser on this machine is on loopback whatever page it is showing. Two ways a page
/// from anywhere could use that: an ordinary cross-origin request, which the permissive CORS
/// layer lets it read the answer to, and **DNS rebinding**, where a name the page controls is
/// pointed at 127.0.0.1 so the browser thinks it is talking to its own origin. So a loopback
/// request must name this machine by a local name (`Host`) and, if a browser sent it, come
/// from a local page (`Origin`): this machine's own window, its own interface on localhost, or
/// a development server there. Requests from the network are untouched — they never were
/// trusted for being local.
#[cfg(feature = "auth")]
pub async fn guard(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    let from_here = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|info| info.0.ip().is_loopback());
    if from_here && !addressed_locally(request.headers(), request.uri()) {
        tracing::warn!(
            host = ?request.headers().get(axum::http::header::HOST),
            origin = ?request.headers().get(axum::http::header::ORIGIN),
            "refused a request from this machine made by a page that is not this machine's"
        );
        return (axum::http::StatusCode::FORBIDDEN, "not from a page of this machine").into_response();
    }
    next.run(request).await
}

/// Whether a loopback request names this machine and, if from a browser, a local page.
#[cfg(feature = "auth")]
fn addressed_locally(headers: &axum::http::HeaderMap, uri: &axum::http::Uri) -> bool {
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| uri.authority().map(|a| a.to_string()));
    if host.as_deref().is_some_and(|h| !local_name(h)) {
        return false;
    }
    match headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok()) {
        None => true,
        // A sandboxed frame or a file says `null`, and is no page of this machine.
        Some(origin) => origin
            .split_once("://")
            .is_some_and(|(scheme, rest)| matches!(scheme, "http" | "https" | "tauri") && local_name(rest)),
    }
}

/// `localhost`, a loopback address, or the desktop window's own `tauri.localhost`, with or
/// without a port.
#[cfg(feature = "auth")]
fn local_name(authority: &str) -> bool {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split_once(']').map_or(rest, |(h, _)| h)
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, port)| {
            if port.chars().all(|c| c.is_ascii_digit()) { h } else { authority }
        })
    };
    let host = host.to_ascii_lowercase();
    host == "localhost"
        || host == "tauri.localhost"
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(all(test, feature = "auth"))]
mod guard_tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue, Uri};

    fn headers(host: Option<&str>, origin: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(host) = host {
            h.insert("host", HeaderValue::from_str(host).unwrap());
        }
        if let Some(origin) = origin {
            h.insert("origin", HeaderValue::from_str(origin).unwrap());
        }
        h
    }

    #[test]
    fn this_machines_own_pages_are_let_through() {
        let uri = Uri::from_static("/api/events");
        for (host, origin) in [
            (Some("localhost:1421"), None),
            (Some("127.0.0.1:1421"), Some("http://localhost:1421")),
            (Some("127.0.0.1:1421"), Some("http://tauri.localhost")),
            (Some("127.0.0.1:1421"), Some("tauri://localhost")),
            (Some("[::1]:1421"), Some("http://localhost:5173")),
            (None, None),
        ] {
            assert!(addressed_locally(&headers(host, origin), &uri), "{host:?} {origin:?}");
        }
    }

    #[test]
    fn a_foreign_page_is_refused_however_it_got_here() {
        let uri = Uri::from_static("/api/events");
        for (host, origin) in [
            // DNS rebinding: the page's own name, pointed at this machine.
            (Some("evil.example:1421"), None),
            (Some("evil.example:1421"), Some("http://evil.example:1421")),
            // An ordinary cross-origin request.
            (Some("127.0.0.1:1421"), Some("https://evil.example")),
            (Some("localhost:1421"), Some("null")),
            (Some("localhost.evil.example"), None),
        ] {
            assert!(!addressed_locally(&headers(host, origin), &uri), "{host:?} {origin:?}");
        }
    }
}
