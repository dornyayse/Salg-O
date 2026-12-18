//! Shared, backend-independent computation for read-modify-write mutations.
//!
//! Both backends call [`compute_mutation`] — the local backend inside its write
//! transaction, the Redis backend before its compare-and-set — so the two can never
//! disagree on what an `arr_append` / `num_incr` / … actually does. Pure functions
//! over `serde_json::Value`.

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use crate::database::Mutation;

/// Computes a read-modify-write against `current` (the value at the op's path).
///
/// Returns `Some((new_value, return_value))` to write `new_value` at the path, or
/// `None` for a no-op (missing/wrong-typed target — the caller writes nothing).
pub(crate) fn compute_mutation(
    mutation: &Mutation,
    current: Option<&Value>,
) -> Result<Option<(Value, Option<Value>)>> {
    match mutation {
        Mutation::ArrAppend { value } => {
            let mut arr = match as_array(current) {
                Some(a) => a,
                None => return Ok(None),
            };
            arr.push(value.clone());
            let len = arr.len();
            Ok(Some((Value::Array(arr), Some(json!(len)))))
        }
        Mutation::ArrInsert { index, value } => {
            let mut arr = match as_array(current) {
                Some(a) => a,
                None => return Ok(None),
            };
            if *index < 0 || *index as usize > arr.len() {
                return Err(anyhow!("index out of bounds"));
            }
            arr.insert(*index as usize, value.clone());
            let len = arr.len();
            Ok(Some((Value::Array(arr), Some(json!(len)))))
        }
        Mutation::ArrPop { index } => {
            let mut arr = match as_array(current) {
                Some(a) => a,
                None => return Ok(None),
            };
            if arr.is_empty() {
                return Ok(None);
            }
            let resolved = resolve_index(*index, arr.len())
                .ok_or_else(|| anyhow!("index out of bounds"))?;
            let popped = arr.remove(resolved);
            Ok(Some((Value::Array(arr), Some(popped))))
        }
        Mutation::ArrTrim { start, stop } => {
            let mut arr = match as_array(current) {
                Some(a) => a,
                None => return Ok(None),
            };
            let len = arr.len();
            let s = clamp_index(*start, len);
            let e = clamp_index(*stop, len);
            arr = if len == 0 || s > e { Vec::new() } else { arr[s..=e].to_vec() };
            let len = arr.len();
            Ok(Some((Value::Array(arr), Some(json!(len)))))
        }
        Mutation::NumIncr { delta } => {
            let n = match current.and_then(Value::as_f64) {
                Some(n) => n,
                None => return Ok(None),
            };
            let new = n + delta;
            Ok(Some((json!(new), Some(json!(new)))))
        }
        Mutation::Toggle => {
            let b = match current.and_then(Value::as_bool) {
                Some(b) => b,
                None => return Ok(None),
            };
            Ok(Some((Value::Bool(!b), Some(json!(!b)))))
        }
        Mutation::Clear => {
            let mut value = match current.cloned() {
                Some(v) => v,
                None => return Ok(None),
            };
            if json_clear(&mut value) {
                Ok(Some((value, Some(json!(1)))))
            } else {
                Ok(None)
            }
        }
        Mutation::StrAppend { suffix } => {
            let s = match current.and_then(Value::as_str) {
                Some(s) => s.to_owned(),
                None => return Ok(None),
            };
            let appended = format!("{s}{suffix}");
            let len = appended.len();
            Ok(Some((Value::String(appended), Some(json!(len)))))
        }
    }
}

fn as_array(current: Option<&Value>) -> Option<Vec<Value>> {
    current.and_then(Value::as_array).cloned()
}

/// Resolves a possibly-negative index into a concrete `usize`, or `None` if out of bounds.
pub(crate) fn resolve_index(index: i64, len: usize) -> Option<usize> {
    if index < 0 {
        let from_end = (-index) as usize;
        (from_end <= len).then(|| len - from_end)
    } else {
        let i = index as usize;
        (i < len).then_some(i)
    }
}

/// Clamps a possibly-negative index to `[0, len-1]` (used by `arr_trim`).
pub(crate) fn clamp_index(index: i64, len: usize) -> usize {
    if index < 0 {
        len.saturating_sub((-index) as usize)
    } else {
        (index as usize).min(len.saturating_sub(1))
    }
}

/// Empties arrays/objects and zeroes non-zero numbers in place. Returns whether anything changed.
pub(crate) fn json_clear(v: &mut Value) -> bool {
    match v {
        Value::Array(arr) if !arr.is_empty() => { arr.clear(); true }
        Value::Object(map) if !map.is_empty() => { map.clear(); true }
        Value::Number(n) if n.as_f64().is_some_and(|f| f != 0.0) => { *v = json!(0); true }
        _ => false,
    }
}
