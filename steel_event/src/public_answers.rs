//! **What the public is told, said once for everybody asking in the same moment.**
//!
//! A results board is asked for by everyone watching a race, and the answer to a given question
//! is the same for all of them. Working that out per request — the event read, its revision
//! counted, the answer copied, filtered and written out — is what a few thousand spectators
//! cost; and working it out again for every card read is what a busy finish costs, on every
//! server, since each keeps its own copy of the race. So, for a caller with no role:
//!
//! - the finished answer, as the bytes that are sent, stands for a moment ([`KEPT_FOR`]);
//! - a board handed out by class is cut from a whole one that stands as long ([`whole`]), so
//!   forty classes asked for after one card read are one working-out, not forty;
//! - a caller who already holds the answer (`known`, its tag) is told so in a line.
//!
//! **By the clock, not by the change.** These were dropped the moment the race changed, which
//! on a race morning is more than once a second: nothing was ever kept. What the public sees
//! is therefore up to about three seconds behind an organiser's screen, on a page that itself
//! asks every thirty.
//!
//! Only what somebody with no role may read is ever kept, and what is handed to a caller
//! nobody has checked was made for one: anonymous, with no password (`open`).

use std::collections::HashMap;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use serde_json::Value;

/// How long an answer stands, and a whole board that answers are cut from: together, how far
/// behind the race the public may be.
const KEPT_FOR: Duration = Duration::from_millis(1500);
/// Answers held at once; past it the oldest half goes.
const AT_MOST: usize = 512;

pub(crate) struct Kept {
    /// A fingerprint of the answer, which a caller hands back as `known`.
    pub tag: String,
    body: Bytes,
    /// Made for a caller with no account and no password: anybody at all may have it.
    open: bool,
    at: Instant,
}

fn kept() -> &'static Mutex<HashMap<String, Arc<Kept>>> {
    static KEPT: OnceLock<Mutex<HashMap<String, Arc<Kept>>>> = OnceLock::new();
    KEPT.get_or_init(Default::default)
}

/// A whole board: the last one made, and whose turn it is to make the next.
#[derive(Default)]
struct WholeSlot {
    last: Mutex<Option<(Instant, Arc<Value>)>>,
    making: tokio::sync::Mutex<()>,
}

type Whole = Arc<WholeSlot>;

fn wholes() -> &'static Mutex<HashMap<String, Whole>> {
    static WHOLES: OnceLock<Mutex<HashMap<String, Whole>>> = OnceLock::new();
    WHOLES.get_or_init(Default::default)
}

/// How old a board may be handed out while a newer one is being made.
const STALE_AT_MOST: Duration = Duration::from_secs(30);

/// The whole board for `key`, made by `make` unless one made within [`KEPT_FOR`] stands — and
/// made once however many ask while it is being made.
///
/// **Whoever asks while it is being made is given the one before**, if it is no older than
/// [`STALE_AT_MOST`], rather than waiting. The public may be a moment behind the race; what
/// it may not do is stand in a queue. On a server that cannot keep up — a mass finish on half
/// a core — two thousand spectators each waited ten seconds for a board, each holding on to
/// what its answer would be cut from, and the server was killed for memory.
pub(crate) async fn whole(key: &str, make: impl Future<Output = crate::http_error::ApiResult<Value>>) -> crate::http_error::ApiResult<Arc<Value>> {
    if off() {
        return Ok(Arc::new(make.await?));
    }
    let slot = {
        let mut held = wholes().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if held.len() >= AT_MOST {
            held.retain(|_, slot| slot.last.lock().is_ok_and(|w| w.as_ref().is_some_and(|(at, _)| at.elapsed() < STALE_AT_MOST)));
        }
        held.entry(key.to_owned()).or_default().clone()
    };
    let last = |within: Duration| slot.last.lock().ok().and_then(|held| held.as_ref().filter(|(at, _)| at.elapsed() < within).map(|(_, board)| board.clone()));
    if let Some(board) = last(KEPT_FOR) {
        return Ok(board);
    }
    let _turn = match slot.making.try_lock() {
        Ok(turn) => turn,
        Err(_) => match last(STALE_AT_MOST) {
            Some(board) => return Ok(board),
            // Nothing to hand out yet: wait for the first one.
            None => slot.making.lock().await,
        },
    };
    // Made while this one waited its turn.
    if let Some(board) = last(KEPT_FOR) {
        return Ok(board);
    }
    let board = Arc::new(make.await?);
    if let Ok(mut held) = slot.last.lock() {
        *held = Some((Instant::now(), board.clone()));
    }
    Ok(board)
}

pub(crate) fn key(event: &str, format: &str, function: &str, input: &Value) -> String {
    format!("{event}|{format}|{function}|{input}")
}

/// An answer kept for `key`. `unchecked` is a caller nobody has let into the race yet, who
/// gets only what was made for one.
pub(crate) fn find(key: &str, unchecked: bool) -> Option<Arc<Kept>> {
    if off() {
        return None;
    }
    let held = kept().lock().ok()?;
    let answer = held.get(key)?;
    (answer.at.elapsed() < KEPT_FOR && (answer.open || !unchecked)).then(|| answer.clone())
}

/// `answer` as it is sent, kept under `key`.
pub(crate) fn keep(key: String, open: bool, answer: &Value) -> Arc<Kept> {
    let made = Arc::new(make(open, answer));
    if off() {
        return made;
    }
    if let Ok(mut held) = kept().lock() {
        if held.len() >= AT_MOST {
            let mut ages: Vec<Instant> = held.values().map(|a| a.at).collect();
            ages.sort();
            let cut = ages[ages.len() / 2];
            held.retain(|_, a| a.at > cut);
        }
        held.insert(key, made.clone());
    }
    made
}

fn make(open: bool, answer: &Value) -> Kept {
    let written = answer.to_string();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    written.hash(&mut hasher);
    let tag = format!("{:016x}", hasher.finish());
    // The tag travels in the answer where the answer is an object, which a board's is.
    let body = match written.strip_prefix('{') {
        Some("}") => format!("{{\"tag\":\"{tag}\"}}"),
        Some(rest) => format!("{{\"tag\":\"{tag}\",{rest}"),
        None => written,
    };
    Kept { tag, body: Bytes::from(body), open, at: Instant::now() }
}

/// The answer, or one line saying the caller already has it.
pub(crate) fn respond(answer: &Kept, known: Option<&str>) -> Response {
    let body = match known {
        Some(known) if known == answer.tag => Bytes::from(format!("{{\"unchanged\":true,\"tag\":\"{}\"}}", answer.tag)),
        _ => answer.body.clone(),
    };
    ([(CONTENT_TYPE, "application/json")], body).into_response()
}

/// Off in this crate's tests unless one turns it on: they write and read back at once, as
/// different callers, and an answer kept between the two would be a test of the clock.
#[cfg(test)]
pub(crate) static ON_IN_TESTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn off() -> bool {
    #[cfg(test)]
    return !ON_IN_TESTS.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(test))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_carries_its_tag_and_one_already_held_is_a_line() {
        let answer = make(true, &json!({ "rows": [1, 2, 3] }));
        let sent: Value = serde_json::from_slice(&answer.body).unwrap();
        assert_eq!((sent["tag"].as_str(), &sent["rows"]), (Some(answer.tag.as_str()), &json!([1, 2, 3])));
        assert_eq!(make(true, &json!({ "rows": [1, 2, 3] })).tag, answer.tag, "the same answer, the same tag");
        assert_ne!(make(true, &json!({ "rows": [1, 2] })).tag, answer.tag);
        assert_eq!(serde_json::from_slice::<Value>(&make(true, &json!({})).body).unwrap()["tag"].is_string(), true);
    }
}
