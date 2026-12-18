#![cfg(feature = "local")]

use super::*;

#[tokio::test]
async fn test_set_creates_applied_change_entry() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    let ctx = serde_json::json!({"actor": "test"});

    core.set("users", "alice", &serde_json::json!({"age": 30}), ctx).await.unwrap();

    let val: Option<serde_json::Value> = core.get("users", "alice").await.unwrap();
    assert_eq!(val, Some(serde_json::json!({"age": 30})));

    let changes: Vec<(String, ChangeEntry)> =
        core.get_by_prefix("users", "_change:", "$").await.unwrap();
    assert_eq!(changes.len(), 1);
    let (rel_key, entry) = &changes[0];
    assert_eq!(entry.method, "set");
    assert_eq!(entry.key, "alice");
    assert!(entry.applied_at.is_some());
    assert_eq!(entry.params.as_ref().unwrap()["value"], serde_json::json!({"age": 30}));
    assert!(rel_key.starts_with("_change:alice:"), "unexpected key: {rel_key}");
}


/// A namespace scan must return documents, not the audit log.
///
/// The change log lives under `{namespace}:_change:…`, which shares the prefix a data
/// scan uses. Callers with a strict `T` never saw this because a `ChangeEntry` fails to
/// deserialize as their type — but a caller reading `serde_json::Value`, which is how
/// plugin-owned data is stored, accepted every log entry as a document.
#[cfg(feature = "local")]
#[tokio::test]
async fn get_by_prefix_excludes_the_change_log() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("t.redb")).unwrap();

    core.set("things", "a", &serde_json::json!({ "n": 1 }), serde_json::json!({}))
        .await
        .unwrap();
    core.set("things", "b", &serde_json::json!({ "n": 2 }), serde_json::json!({}))
        .await
        .unwrap();

    // Every write above also appended a log entry under the same namespace.
    let found = core
        .get_by_prefix::<serde_json::Value>("things", "", "$")
        .await
        .unwrap();
    assert_eq!(found.len(), 2, "got {found:?}");
    assert!(found.iter().all(|(key, _)| !key.starts_with("_change:")));
}
