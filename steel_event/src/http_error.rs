//! The error type both route modules return.
//!
//! Kept in one place so events and organisations answer failures identically — in
//! particular the deliberate collapse of "forbidden" into "not found".

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// How a handler failed, rendered as a status plus a plain message.
///
/// `Debug` so a test that calls a handler's inner write path directly can `unwrap` it.
#[derive(Debug)]
pub enum ApiError {
    NotFound,
    /// The resource exists but the caller has no role on it.
    Forbidden,
    BadRequest(String),
    /// A format refused the document ([`steel_formats::Invalid`]). Answered like
    /// [`BadRequest`](ApiError::BadRequest) — the sentence as the body, so every client that
    /// shows a 400 still shows it — with the field it is about in `X-Steel-Field`, for a form
    /// to put it beside that box.
    Invalid(steel_formats::Invalid),
    /// The request was well-formed and permitted, but this is not the machine to send
    /// it to. Carries a JSON body rather than a message because the client has to *act*
    /// on it — it says who is running the event and where to send the change instead,
    /// and a sentence would make the client parse prose to find that out.
    Conflict(serde_json::Value),
    /// A public event behind a password, and the request did not present the right one
    /// (`event_password`). Says so — the event is listed publicly anyway — so a page can ask;
    /// `wrong` when one was presented.
    PasswordRequired { wrong: bool },
    /// Over an allowance; try again later (`429`).
    TooManyRequests(String),
    Internal(anyhow::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            // Answered identically on purpose: telling someone that a resource exists
            // but is not theirs discloses its existence, which for a private
            // organisation or an event they have no role on is exactly what must not
            // leak. A caller who cannot see it cannot tell the two apart.
            ApiError::NotFound | ApiError::Forbidden => {
                (StatusCode::NOT_FOUND, "not found").into_response()
            }
            ApiError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg).into_response(),
            ApiError::Invalid(steel_formats::Invalid { message, field }) => match field {
                Some(field) => (StatusCode::BAD_REQUEST, [(FIELD_HEADER, field)], message).into_response(),
                None => (StatusCode::BAD_REQUEST, message).into_response(),
            },
            ApiError::TooManyRequests(msg) => (StatusCode::TOO_MANY_REQUESTS, msg).into_response(),
            ApiError::Conflict(body) => {
                (StatusCode::CONFLICT, axum::Json(body)).into_response()
            }
            ApiError::PasswordRequired { wrong } => (
                StatusCode::UNAUTHORIZED,
                axum::Json(serde_json::json!({ "password_required": true, "wrong": wrong })),
            )
                .into_response(),
            ApiError::Internal(e) => {
                tracing::error!("api error: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error").into_response()
            }
        }
    }
}

/// The header naming the field a refused document was refused at (`ApiError::Invalid`).
pub const FIELD_HEADER: &str = "x-steel-field";

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::Internal(e)
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod invalid_tests {
    use super::*;

    /// A refusal about one field answers like any 400 — the sentence as the body — and names
    /// the field in a header, so a client that never heard of it still shows the sentence.
    #[tokio::test]
    async fn a_refusal_at_a_field_names_it_in_a_header() {
        let res = ApiError::Invalid(steel_formats::Invalid::at("name", "a stage needs a name")).into_response();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(res.headers().get(FIELD_HEADER).and_then(|v| v.to_str().ok()), Some("name"));
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&body[..], b"a stage needs a name");

        let res = ApiError::Invalid("a start check names its stage and its runner".into()).into_response();
        assert!(res.headers().get(FIELD_HEADER).is_none());
    }
}
