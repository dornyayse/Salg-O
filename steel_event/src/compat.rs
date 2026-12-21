//! **Which versions work together** (`docs/VERSIONS.md`), and the server's half of saying so.
//!
//! The rule, by semantic version: another major does not work; a client up to
//! [`MINORS_BACK`] minors behind its server does, so a deployment may go out while a store is
//! still looking at the apps; a patch never matters. A client ahead of its server is let
//! through — that is an alpha, which is promised nothing.
//!
//! Every client says which it is on each request ([`VERSION_HEADER`]: the page's build, the
//! app's own client in `http_client`). One that is too old is answered `426 Upgrade Required`
//! with what it needs, on every API route but the two it needs to find that out and to update
//! ([`ALWAYS`]). One that says nothing is from before this and is let through: nothing can be
//! promised of it, and refusing it would break what already runs.

use semver::Version;

/// How many minor versions behind its server a client may be.
pub const MINORS_BACK: u64 = 2;

/// The header a client names its version in.
pub const VERSION_HEADER: &str = "x-steel-version";

/// What a too-old client may still ask: which version the server is, and where a newer app is.
const ALWAYS: &[&str] = &[crate::api::API_VERSION_PATH, "/api/app/downloads"];

/// The oldest client `server` still answers.
pub fn oldest_supported(server: &Version) -> Version {
    Version::new(server.major, server.minor.saturating_sub(MINORS_BACK), 0)
}

/// Whether `server` answers a client that says it is `client`. Unreadable is unsaid.
pub fn accepts(server: &Version, client: Option<&str>) -> bool {
    let Some(client) = client.and_then(|said| Version::parse(said.trim()).ok()) else { return true };
    client.major == server.major && client.minor >= oldest_supported(server).minor
}

/// The refusal, as a client reads it.
#[cfg(feature = "http")]
fn update_needed(server: &Version, client: &str) -> axum::response::Response {
    use axum::response::IntoResponse;
    let oldest = oldest_supported(server);
    // Another major ahead is not old: it is the server that is behind.
    let ahead = Version::parse(client.trim()).is_ok_and(|c| c.major > server.major);
    let error = if ahead {
        format!("this app ({client}) is a major version ahead of this server ({server}), which cannot answer it")
    } else {
        format!("this app ({client}) is too old for this server ({server}): update to {oldest} or newer")
    };
    let body = serde_json::json!({
        "code": "update_required",
        "error": error,
        "ahead": ahead,
        "client": client,
        "server": server.to_string(),
        "oldest_supported": oldest.to_string(),
    });
    (axum::http::StatusCode::UPGRADE_REQUIRED, axum::Json(body)).into_response()
}

#[cfg(feature = "http")]
async fn refuse_the_too_old(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let path = request.uri().path();
    let said = request.headers().get(VERSION_HEADER).and_then(|v| v.to_str().ok());
    if path.starts_with("/api/") && !ALWAYS.iter().any(|open| path.starts_with(open)) {
        let server = crate::api::current_version();
        if !accepts(&server, said) {
            let client = said.unwrap_or_default().to_owned();
            tracing::info!(%client, %server, path, "refused a client too old for this server");
            return update_needed(&server, &client);
        }
    }
    next.run(request).await
}

/// The check, on every route of `app`.
#[cfg(feature = "http")]
pub fn guard(app: axum::Router) -> axum::Router {
    app.layer(axum::middleware::from_fn(refuse_the_too_old))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_answers_two_minors_back_and_no_other_major() {
        let server = Version::new(1, 5, 3);
        assert_eq!(oldest_supported(&server), Version::new(1, 3, 0));
        for (client, works) in [
            ("1.5.3", true),
            ("1.5.0", true),
            ("1.5.9", true),
            ("1.4.7", true),
            ("1.3.0", true),
            ("1.2.9", false),
            ("0.9.0", false),
            ("2.0.0", false),
            // Ahead of its server: an alpha, promised nothing and not refused.
            ("1.6.0", true),
            ("1.6.0-alpha.12.abc1234", true),
            ("1.3.1-alpha.4.abc1234", true),
        ] {
            assert_eq!(accepts(&server, Some(client)), works, "{client} against {server}");
        }
        // From before the header, or saying nothing readable.
        assert!(accepts(&server, None) && accepts(&server, Some("")) && accepts(&server, Some("latest")));
        // Early minors have nothing two back to refuse.
        assert_eq!(oldest_supported(&Version::new(0, 1, 4)), Version::new(0, 0, 0));
    }
}
