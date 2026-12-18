//! Revalidation for every JSON `GET`: an `ETag` from the body's hash, and `304 Not Modified`
//! when the caller already holds that version.
//!
//! Screens poll on the refresh clock, and most ticks bring back exactly what the screen
//! already has — the whole start list, every entry, every half minute, per open tab. With an
//! `ETag` and `Cache-Control: no-cache` the browser revalidates on its own and serves the
//! body it kept, so nothing in the frontend changes: an unchanged two-megabyte start list
//! costs a few bytes on the wire and nothing to parse. The server still reads and hashes —
//! this saves the network and the client, not the database.
//!
//! `private` and `Vary: Authorization`, because what a caller is shown depends on who they
//! are, and no shared cache may hand one person's answer to another.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use sha2::{Digest, Sha256};

/// Bodies larger than this go out untagged rather than be held in memory to be hashed.
const LARGEST: usize = 64 * 1024 * 1024;

/// Wraps every route already on `router`. Last, like the other layers: a layer covers only
/// the routes added before it.
pub fn attach(router: axum::Router) -> axum::Router {
    router.layer(axum::middleware::from_fn(revalidate))
}

async fn revalidate(req: Request, next: Next) -> Response {
    if req.method() != Method::GET {
        return next.run(req).await;
    }
    let held = req.headers().get(header::IF_NONE_MATCH).cloned();
    let res = next.run(req).await;

    let json = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if res.status() != StatusCode::OK || !json || res.headers().contains_key(header::ETAG) {
        return res;
    }

    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, LARGEST).await else {
        // Too large to hold: nothing was sent yet, but the body is gone, so say so plainly.
        return Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::from("response too large"))
            .unwrap_or_default();
    };
    let digest = Sha256::digest(&bytes);
    let tag = format!("W/\"{}\"", hex(&digest[..16]));
    let Ok(value) = HeaderValue::from_str(&tag) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    parts.headers.insert(header::ETAG, value);
    parts
        .headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("private, no-cache"));
    parts.headers.append(header::VARY, HeaderValue::from_static("Authorization"));

    let matches = held
        .as_ref()
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == tag || t.trim() == "*"));
    if matches {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        parts.headers.remove(header::CONTENT_TYPE);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use tower::ServiceExt;

    fn app() -> axum::Router {
        attach(
            axum::Router::new()
                .route("/doc", get(|| async { axum::Json(serde_json::json!({ "a": 1 })) }).post(
                    || async { axum::Json(serde_json::json!({ "a": 1 })) },
                ))
                .route("/text", get(|| async { "plain" })),
        )
    }

    async fn send(method: Method, uri: &str, tag: Option<&str>) -> Response {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(tag) = tag {
            req = req.header(header::IF_NONE_MATCH, tag);
        }
        app().oneshot(req.body(Body::empty()).unwrap()).await.unwrap()
    }

    /// The second ask, holding the first answer's tag, is answered with no body.
    #[tokio::test]
    async fn an_unchanged_answer_is_not_sent_again() {
        let first = send(Method::GET, "/doc", None).await;
        assert_eq!(first.status(), StatusCode::OK);
        let tag = first.headers().get(header::ETAG).unwrap().to_str().unwrap().to_owned();
        assert_eq!(first.headers()[header::CACHE_CONTROL], "private, no-cache");

        let again = send(Method::GET, "/doc", Some(&tag)).await;
        assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
        let body = axum::body::to_bytes(again.into_body(), 1024).await.unwrap();
        assert!(body.is_empty());

        let stale = send(Method::GET, "/doc", Some("W/\"other\"")).await;
        assert_eq!(stale.status(), StatusCode::OK);
    }

    /// Only what can be revalidated: a POST is an act, and text is not this layer's.
    #[tokio::test]
    async fn only_json_gets_are_tagged() {
        assert!(!send(Method::POST, "/doc", None).await.headers().contains_key(header::ETAG));
        assert!(!send(Method::GET, "/text", None).await.headers().contains_key(header::ETAG));
    }
}
