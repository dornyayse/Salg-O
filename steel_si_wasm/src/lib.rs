//! `steel_si` for the browser, behind a JSON-in, JSON-out C ABI so the page needs no binding
//! generator — a few exports and a few lines of JavaScript (`steel_ui/src/lib/siCardWasm.ts`):
//! the card decoder (`steel_si::card::plan::next_step`, `next_step_json`) and the Reader BT's
//! protocol for Web Bluetooth ([`reader_bt`], `reader_bt_json`). Built as **two files**, one
//! feature each (`card`, `reader_bt`), so a page reading cards never downloads the Reader BT's
//! half (`lib/readerBtWasm.ts`).
//!
//! Built with `npm run build:si-wasm`, which writes `steel_ui/src/wasm/steel_si.wasm`; the
//! file is committed, and `check:si-wasm` fails when the Rust it was built from has changed
//! since. The server answers the same question at `/api/si/card` (`steel_event::si_card_http`),
//! which the page falls back to if this does not load.

#[cfg(feature = "reader_bt")]
pub mod reader_bt;
#[cfg(feature = "station")]
pub mod station;

#[cfg(feature = "card")]
use serde::{Deserialize, Serialize};
#[cfg(feature = "card")]
use steel_si::card::plan::{Answer, Memory, next_step};

#[cfg(feature = "card")]
#[derive(Deserialize)]
struct Input {
    family: String,
    #[serde(default)]
    number: Option<u32>,
    #[serde(default)]
    si5: Option<String>,
    #[serde(default)]
    blocks: Vec<Block>,
    #[serde(default)]
    unreadable: Vec<u8>,
}

#[cfg(feature = "card")]
#[derive(Deserialize)]
struct Block {
    block: u8,
    data: String,
}

#[cfg(feature = "card")]
#[derive(Serialize)]
#[serde(untagged)]
enum Output {
    Need { need: Vec<u8> },
    Card { card: steel_si::SiCard },
    Error { error: String },
}

#[allow(dead_code)]
pub(crate) fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return Err("an odd number of hex digits".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| "not hex".to_owned()))
        .collect()
}

#[cfg(feature = "card")]
/// The decision for one JSON request, as a JSON answer.
pub fn answer(json: &[u8]) -> String {
    let run = || -> Result<Output, String> {
        let input: Input = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        let memory = Memory {
            family: input.family,
            number: input.number,
            si5: input.si5.as_deref().map(unhex).transpose()?,
            blocks: input
                .blocks
                .iter()
                .map(|b| Ok((b.block, unhex(&b.data)?)))
                .collect::<Result<_, String>>()?,
            unreadable: input.unreadable,
        };
        Ok(match next_step(&memory)? {
            Answer::Need(need) => Output::Need { need },
            Answer::Card(card) => Output::Card { card },
        })
    };
    let output = run().unwrap_or_else(|error| Output::Error { error });
    serde_json::to_string(&output).unwrap_or_else(|_| "{\"error\":\"could not answer\"}".into())
}

/// Room for `len` bytes of input, owned by the caller until `dealloc`.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len);
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}

/// Gives back what `alloc` or `next_step` handed out.
///
/// # Safety
/// `ptr` and `len` must be exactly what one of those returned, and used once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
}

/// `answer` on the JSON at `ptr`/`len`, its answer handed out as a pointer in the high 32 bits
/// and a length in the low 32.
fn handed_out(ptr: *const u8, len: usize, answer: fn(&[u8]) -> String) -> u64 {
    let input = unsafe { std::slice::from_raw_parts(ptr, len) };
    let mut out = answer(input).into_bytes();
    out.shrink_to_fit();
    let (out_ptr, out_len) = (out.as_mut_ptr() as u64, out.len() as u64);
    std::mem::forget(out);
    (out_ptr << 32) | out_len
}

/// The next step for a card being read off a station.
///
/// # Safety
/// `ptr` must point at `len` initialised bytes from `alloc`.
#[cfg(feature = "card")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn next_step_json(ptr: *const u8, len: usize) -> u64 {
    handed_out(ptr, len, answer)
}

/// One Reader BT request ([`reader_bt`]).
///
/// # Safety
/// `ptr` must point at `len` initialised bytes from `alloc`.
/// One request about a station on the page's own cable ([`station`]).
///
/// # Safety
/// `ptr` must point at `len` initialised bytes from `alloc`.
#[cfg(feature = "station")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn station_json(ptr: *const u8, len: usize) -> u64 {
    handed_out(ptr, len, station::answer)
}

#[cfg(feature = "reader_bt")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_bt_json(ptr: *const u8, len: usize) -> u64 {
    handed_out(ptr, len, reader_bt::answer)
}

#[cfg(all(test, feature = "card"))]
mod tests {
    #[test]
    fn the_first_answer_is_block_zero() {
        assert_eq!(super::answer(br#"{"family":"si8","number":7980411,"blocks":[]}"#), r#"{"need":[0]}"#);
    }

    #[test]
    fn a_bad_request_is_an_error_answer_not_a_trap() {
        assert!(super::answer(b"not json").starts_with(r#"{"error":"#));
    }
}
