//! **A namespace's changes in the order they happened.**
//!
//! A change-log entry is stored at `{ns}:_change:{target}:{ts}:{seq}` — grouped by the
//! document it is about, which is what "the history of this runner" wants, and the wrong
//! order for "what happened lately": with only those keys, the newest twenty of a race meant
//! reading every entry of every collection and sorting them.
//!
//! So beside each entry, in the same transaction, both backends write
//! `{ns}:_bytime:{ts}:{seq}:{target}` — the same three parts, time first — holding a summary
//! small enough to list from: the time, the document, the method and path, and the context
//! (who, which act, from which device; never a value). Timestamps are fixed width, so the keys
//! sort by time, and [`crate::Database::newest`] reads them backwards from any point.
//!
//! A namespace written before this existed has none; `steel_core::Core::ensure_time_index`
//! fills it once from the entries themselves and leaves [`COMPLETE`] to say so.

/// Where a namespace's time-ordered keys begin, after its `{ns}:` prefix.
pub const MARKER: &str = "_bytime:";

/// Present, under the namespace's prefix, once every change it holds has a time-index entry.
/// Outside [`MARKER`]'s range, so no listing of the index ever returns it.
pub const COMPLETE: &str = "_bytime_complete";

/// The change-log marker the entries are derived from.
const CHANGE: &str = "_change:";

/// Length of a change timestamp, `2026-08-13T07:39:26.733828000Z`.
const TS_LEN: usize = 30;

/// The time-index key and summary for a change-log entry about to be written at `log_key`,
/// or `None` for a key that is not a change log's.
pub fn entry_for(log_key: &str, log_entry: &serde_json::Value) -> Option<(String, serde_json::Value)> {
    let (ns, rel) = log_key.split_once("}:").map(|(ns, rel)| (format!("{ns}}}:"), rel))?;
    let body = rel.strip_prefix(CHANGE)?;
    let (head, seq) = body.rsplit_once(':')?;
    let split = head.len().checked_sub(TS_LEN + 1)?;
    if head.as_bytes().get(split) != Some(&b':') {
        return None;
    }
    let (target, ts) = (&head[..split], &head[split + 1..]);
    let key = format!("{ns}{MARKER}{ts}:{seq}:{target}");
    let field = |name: &str| log_entry.get(name).cloned().unwrap_or(serde_json::Value::Null);
    let summary = serde_json::json!({
        "change": rel,
        "ts": ts,
        "target": target,
        "method": field("method"),
        "path": field("path"),
        "context": field("context"),
    });
    Some((key, summary))
}

/// The time and the document of a time-index key relative to its namespace,
/// `_bytime:{ts}:{seq}:{target}` — what [`entry_for`] put there.
pub fn parts_of(key: &str) -> Option<(&str, &str)> {
    let body = key.strip_prefix(MARKER)?;
    let ts = body.get(..TS_LEN)?;
    let rest = body.get(TS_LEN..)?.strip_prefix(':')?;
    let (_seq, target) = rest.split_once(':')?;
    Some((ts, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_indexed_by_its_time_then_its_document() {
        let log_key = "{cup:plugin:multiday:competitors}:_change:abc:def:2026-08-13T07:39:26.733828000Z:0000000042";
        let entry = serde_json::json!({ "method": "set", "path": null, "context": { "actor": "zali" }, "params": { "value": 1 } });
        let (key, summary) = entry_for(log_key, &entry).unwrap();
        assert_eq!(key, "{cup:plugin:multiday:competitors}:_bytime:2026-08-13T07:39:26.733828000Z:0000000042:abc:def");
        assert_eq!(summary["target"], "abc:def", "a document id may hold a colon");
        assert_eq!(summary["change"], "_change:abc:def:2026-08-13T07:39:26.733828000Z:0000000042");
        let rel = key.strip_prefix("{cup:plugin:multiday:competitors}:").unwrap();
        assert_eq!(parts_of(rel), Some(("2026-08-13T07:39:26.733828000Z", "abc:def")), "and read back off the key");
        assert_eq!(summary["context"]["actor"], "zali");
        assert!(summary.get("params").is_none(), "no values in the index");
        assert!(entry_for("{cup}:doc-1", &entry).is_none());
    }
}
