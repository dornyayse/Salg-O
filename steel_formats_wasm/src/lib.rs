//! `steel_formats` for the browser: one function in, JSON out, no bindings generator.
//!
//! The page holds an event's documents and card reads (`steel_ui/src/api/eventSync.ts`), and the
//! formats are pure — handed what they declared, they return JSON — so the same code that
//! answers `POST …/call/{function}` on the server answers it here, without the round trip.
//! `docs/SYNC.md`. The calling convention is `steel_si_wasm`'s.

use serde::Deserialize;
use serde_json::{Map, Value, json};
use steel_formats::{Collections, EventRef, Request};

#[derive(Deserialize)]
struct Call {
    format: String,
    function: String,
    event: Event,
    #[serde(default)]
    config: Map<String, Value>,
    #[serde(default)]
    input: Value,
    #[serde(default)]
    data: Map<String, Value>,
    #[serde(default)]
    readouts: Vec<Value>,
}

#[derive(Deserialize)]
struct Event {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    schema: Option<String>,
}

/// Not a format function: the card reads as the readout grid's rows, with the format's reading of
/// each — what `POST …/readouts/query` answers with `full: true`, and what a slip is printed from.
/// `input.card_number` narrows it to one card's reads.
const READ_ROWS: &str = "@read_rows";

/// `steel_event::readout_http::row_of`, on a read as JSON. **The two must agree**:
/// `steel_event`'s `a_read_row_here_is_the_servers` pins them together.
pub fn row_of(read: &Value) -> Value {
    let read = &steel_formats::readouts::as_run(read);
    let field = |name: &str| read.get(name).cloned().unwrap_or(Value::Null);
    let punches = read.get("punches").and_then(Value::as_array).cloned().unwrap_or_default();
    let punch_at = |code: &str| {
        punches
            .iter()
            .find(|p| p.get("control").and_then(Value::as_str) == Some(code))
            .and_then(|p| p.get("timestamp").cloned())
            .unwrap_or(Value::Null)
    };
    json!({
        "id": field("id"),
        "card_number": field("card_number"),
        "stage_id": field("stage_id"),
        "competitor_id": field("competitor_id"),
        "read_at": field("read_at"),
        "in_results": field("in_results"),
        "punch_count": punches.len(),
        "started_at": punch_at("START"),
        "finished_at": punch_at("FINISH"),
        "punches": punches,
        "added_punches": read.get("added_punches").cloned().unwrap_or_else(|| json!([])),
    })
}

fn read_rows(format: &dyn steel_formats::Format, request: &Request<'_>) -> Result<Value, String> {
    let mut rows: Vec<Value> = request.readouts.iter().map(row_of).collect();
    if !format.readout_columns().is_empty() && !rows.is_empty() {
        format.annotate_readouts(request, &mut rows).map_err(|e| format!("{e:#}"))?;
    }
    if let Some(card) = request.input.get("card_number").and_then(Value::as_str) {
        rows.retain(|row| row.get("card_number").and_then(Value::as_str) == Some(card));
    }
    Ok(Value::Array(rows))
}

/// `{ok: <answer>}` or `{error: "…"}`.
pub fn answer(json: &[u8]) -> String {
    let run = || -> Result<Value, String> {
        let call: Call = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        let format = steel_formats::all()
            .iter()
            .find(|f| f.id() == call.format)
            .ok_or_else(|| format!("no format {}", call.format))?;
        let data: Collections = call
            .data
            .into_iter()
            .map(|(name, docs)| match docs {
                Value::Array(docs) => (name, docs),
                _ => (name, Vec::new()),
            })
            .collect();
        let event = EventRef { id: call.event.id, name: call.event.name, slug: call.event.slug, schema: call.event.schema };
        // The runs, as a round reads them: a start or finish given by hand in place of the card's.
        let readouts: Vec<Value> = call.readouts.iter().map(steel_formats::readouts::as_run).collect();
        let request = Request { event: &event, config: &call.config, input: &call.input, data: &data, readouts: &readouts };
        if call.function == READ_ROWS {
            return read_rows(*format, &request);
        }
        let answer = format.compute(&call.function, &request).map_err(|e| format!("{e:#}"))?;
        // A large board a class at a time, as the server hands it out (`steel_formats::board`).
        let by_class = format.functions().iter().any(|f| f.name == call.function && f.by_class);
        Ok(if by_class { steel_formats::board::narrow(&call.input, &answer) } else { answer })
    };
    let out = match run() {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": error }),
    };
    out.to_string()
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len);
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}

/// # Safety
/// `ptr` came from [`alloc`] with this `len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
}

/// [`steel_formats::SOURCES_HASH`], packed like an answer — the page compares it with the
/// server's before trusting anything computed here.
#[unsafe(no_mangle)]
pub extern "C" fn sources_hash() -> u64 {
    let mut out = steel_formats::SOURCES_HASH.as_bytes().to_vec();
    let (p, l) = (out.as_mut_ptr() as u64, out.len() as u64);
    std::mem::forget(out);
    (p << 32) | l
}

/// Runs one call; the answer's pointer in the high half, its length in the low.
///
/// # Safety
/// `ptr`/`len` name `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn compute_json(ptr: *const u8, len: usize) -> u64 {
    let input = unsafe { std::slice::from_raw_parts(ptr, len) };
    let mut out = answer(input).into_bytes();
    out.shrink_to_fit();
    let (p, l) = (out.as_mut_ptr() as u64, out.len() as u64);
    std::mem::forget(out);
    (p << 32) | l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_format_is_an_error_not_a_panic() {
        let out: Value = serde_json::from_str(&answer(br#"{"format":"nope","function":"x","event":{"id":"e"}}"#)).unwrap();
        assert!(out["error"].as_str().unwrap().contains("nope"));
    }

    #[test]
    fn a_function_runs_on_what_it_is_handed() {
        let call = json!({ "format": "multiday", "function": "compute_results", "event": { "id": "e", "schema": "individual" },
            "data": { "stages": [], "categories": [], "competitors": [] }, "readouts": [] });
        let out: Value = serde_json::from_str(&answer(call.to_string().as_bytes())).unwrap();
        assert!(out.get("ok").is_some() || out.get("error").is_some(), "{out}");
    }
}
