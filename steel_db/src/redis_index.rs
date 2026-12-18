//! An ordered index of the keys in one namespace.
//!
//! # Why
//!
//! Redis has no ordered keyspace, so listing "every key under this prefix" meant
//! `SCAN MATCH`, which walks **the whole keyspace** and filters as it goes. Measured on a
//! real deployment of 10,814 keys: 117–145 ms per listing, and — the tell — the same 117 ms
//! whether it matched 680 keys or 7,238. The `JSON.MGET` that followed took 2–21 ms. The
//! scan was 98% of it, and it grows with the size of the *database* rather than with the
//! size of the answer, so it gets worse for everybody every time anybody adds a race.
//!
//! redb never had this problem: its keys are ordered, so a prefix listing is a range with an
//! early break. This gives Redis the same shape — a sorted set per namespace, read with
//! `ZRANGEBYLEX`, which is `O(log N + M)` in the namespace rather than `O(keyspace)`.
//!
//! # Where it lives
//!
//! `{namespace}:__keys`, **inside the same hash tag as the data it indexes**. That is not
//! cosmetic: a clustered Redis routes by what is inside `{...}`, so the index lands on the
//! same shard as the documents and can be updated in the same `MULTI` or Lua call as the
//! write that changed them. On a different slot the transaction would be refused outright.
//!
//! # What happens when it is wrong
//!
//! A key missing from the index is a document missing from a listing, which at a race is
//! somebody who has vanished from the start list. Two things keep that from happening:
//!
//! * **Every write updates it atomically with the data.** Not afterwards, not on a timer —
//!   in the same transaction, so a crash between the two is not a state that exists.
//! * **An absent index means "not indexed yet", not "empty".** A namespace with no index
//!   key falls back to the old scan and builds the index from what it found, so an existing
//!   deployment migrates itself the first time each namespace is listed, and a namespace
//!   whose index is somehow lost repairs itself the same way.
//!
//! The one thing that would still bite is a *partial* index — present but missing entries —
//! which can only come from a write path that forgot to call in here.
//! `tests/backends_agree.rs` exercises every write in the public API and compares the
//! listing against a scan, so a forgotten path fails there rather than at a finish tent.

/// The suffix the index of a namespace is stored under.
///
/// Leading underscores match `_change:`, the other reserved word inside a namespace, and
/// `Core` never writes a key beginning with one.
const INDEX_SUFFIX: &str = "__keys";

/// The index key for whichever namespace `key` belongs to.
///
/// `None` when the key carries no `{namespace}` tag. steel_core always writes one, but
/// `steel_db` is a general key-value API and a caller can hand it anything: an untagged key
/// is left unindexed and its listings keep scanning, which is slower but never wrong.
pub(crate) fn index_of(key: &str) -> Option<String> {
    let close = key.find('}')?;
    if !key.starts_with('{') {
        return None;
    }
    Some(format!("{}:{INDEX_SUFFIX}", &key[..=close]))
}

/// Whether this key is the index itself, which must never appear in a listing of documents.
pub(crate) fn is_index(key: &str) -> bool {
    key.ends_with(INDEX_SUFFIX)
}

/// The member that marks an index as **complete**, written only by a full scan of the
/// namespace. Its presence — not the index key's — is what makes a listing trust the index.
///
/// It settles two questions that the key's existence cannot, and both of them are bugs that
/// were live:
///
/// * **A write must not be able to invent an index.** Every write adds its own key to the
///   index, and on a namespace holding a thousand documents that nothing has listed yet, that
///   one `ZADD` would create an index with a single member. The next listing would read it,
///   believe it, and return one document out of a thousand — a start list with one competitor
///   on it. Now a write can only ever *add to* an index; only a scan can declare one usable.
/// * **An empty namespace is indexed, not unindexed.** A sorted set with no members does not
///   exist in Redis, so without a member of its own an empty namespace is indistinguishable
///   from one nobody has indexed, and it rescans the whole keyspace on every listing for
///   ever: measured at 10,560 round trips and 370 ms per request. A namespace whose last
///   document is deleted falls into the same hole.
///
/// A NUL byte is not a legal character in any key steel writes, and it sorts below `{`, which
/// every namespaced key starts with — so it can never collide with a real member and can
/// never fall inside [`lex_range`].
pub(crate) const SENTINEL: &str = "\u{0}";

/// The `[min`, `[max` pair that selects exactly the members starting with `prefix`.
///
/// `0xff` is not a legal byte anywhere in UTF-8, so no real key can sort between
/// `prefix\u{ff}` and the next prefix — which makes this an exact prefix range rather than
/// an approximation to check afterwards.
pub(crate) fn lex_range(prefix: &str) -> (String, String) {
    (format!("[{prefix}"), format!("[{prefix}\u{ff}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_shares_the_hash_tag_of_what_it_indexes() {
        // The whole reason it is a per-namespace key: same tag, same cluster slot, so the
        // write and the index update are allowed in one transaction.
        assert_eq!(
            index_of("{spring-cup:plugin:orienteering:competitors}:abc123").as_deref(),
            Some("{spring-cup:plugin:orienteering:competitors}:__keys"),
        );
    }

    #[test]
    fn a_key_with_no_namespace_tag_is_not_indexed() {
        // Not an error: `steel_db` is a general key-value API. Such a key simply keeps the
        // scan, which is slower and still correct.
        assert_eq!(index_of("plain-key"), None);
        assert_eq!(index_of("no:braces:here"), None);
    }

    #[test]
    fn the_sentinel_can_never_be_mistaken_for_a_key() {
        // It exists to keep the index key alive, so it must sort outside every listing.
        let (min, max) = lex_range("{ns}:");
        assert!(SENTINEL < min.trim_start_matches('['));
        assert!(SENTINEL < max.trim_start_matches('['));
    }

    #[test]
    fn the_lex_range_is_exactly_the_prefix() {
        let (min, max) = lex_range("{ns}:");
        assert_eq!(min, "[{ns}:");
        // Everything under the prefix sorts below this, and the next key up does not.
        assert!(max.starts_with("[{ns}:"));
        assert!("{ns}:zzzzzzzz" < max.trim_start_matches('['));
        assert!("{ns}\u{100}" > max.trim_start_matches('['));
    }
}
