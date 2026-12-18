//! The two readers a migration plan needs, which are the format crate's and are not reachable
//! from here.
//!
//! `steel_formats::helpers` is where these live for a format; this crate does not import that
//! module's world, and two functions are cheaper than a dependency for two functions.

use serde_json::Value;

/// A JSON value as trimmed text, reading a number as readily as a string.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_owned(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// One field of a document as text.
pub fn field(doc: &Value, key: &str) -> String {
    doc.get(key).map(text).unwrap_or_default()
}
