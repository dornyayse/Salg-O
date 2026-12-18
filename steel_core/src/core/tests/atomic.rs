#![cfg(feature = "local")]

//! Every tracked write persists the data change and its change entry together, or
//! not at all, and `prev_value` is captured in the same transaction. These tests
//! assert that successful writes record exactly one entry, failing writes record
//! neither data nor entry, and no-op deletes record nothing.

use super::*;

async fn open() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    (dir, core)
}

async fn entry_count(core: &Core) -> usize {
    core.get_by_prefix::<ChangeEntry>("ns", "_change:", "$").await.unwrap().len()
}

async fn data(core: &Core, key: &str) -> Option<serde_json::Value> {
    core.get("ns", key).await.unwrap()
}

/// Each successful write records exactly one change entry — never zero, never two.
#[tokio::test]
async fn test_each_successful_write_records_one_entry() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    let mut expected = 0;
    macro_rules! step {
        ($e:expr) => {{
            $e.await.unwrap();
            expected += 1;
            assert_eq!(entry_count(&core).await, expected, "after op #{expected}");
        }};
    }

    step!(core.set("ns", "doc", &serde_json::json!({"a": 1, "b": 2, "arr": [1]}), ctx.clone()));
    step!(core.set_path("ns", "doc", "$.a", &9i64, ctx.clone()));
    step!(core.set_path("ns", "doc", "$.arr", &serde_json::json!([1, 2, 3]), ctx.clone()));
    step!(core.delete_path("ns", "doc", "$.b", ctx.clone()));
    step!(core.delete("ns", "doc", ctx.clone()));
}

/// `prev_value` reflects exactly the overwritten value (captured transactionally).
#[tokio::test]
async fn test_prev_value_captured_with_write() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "k", &serde_json::json!(1), ctx.clone()).await.unwrap();
    core.set("ns", "k", &serde_json::json!(2), ctx).await.unwrap();

    let mut c: Vec<(String, ChangeEntry)> = core.get_by_prefix("ns", "_change:k:", "$").await.unwrap();
    c.sort_by_key(|(k, _)| k.clone());
    assert!(c[0].1.prev_value.is_none());
    assert_eq!(c[1].1.prev_value, Some(serde_json::json!(1)));
}

/// A `set_path` against a missing key errors inside the transaction, so neither the
/// data nor a change entry is written (the redb transaction rolls back).
#[tokio::test]
async fn test_failed_set_path_missing_key_is_atomic() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    let err = core.set_path("ns", "ghost", "$.x", &1i64, ctx).await.unwrap_err();
    assert!(err.to_string().contains("does not exist"), "got: {err}");

    assert_eq!(entry_count(&core).await, 0, "no change entry on failure");
    assert!(data(&core, "ghost").await.is_none(), "no data written");
}

/// Deleting an absent key/path is a no-op: no data change and no change entry.
#[tokio::test]
async fn test_noop_delete_writes_nothing() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "doc", &serde_json::json!({"x": 1}), ctx.clone()).await.unwrap();
    let baseline = entry_count(&core).await;

    core.delete("ns", "absent", ctx.clone()).await.unwrap();
    core.delete_path("ns", "doc", "$.missing", ctx.clone()).await.unwrap();

    assert_eq!(entry_count(&core).await, baseline, "no-op deletes must not write change entries");
    assert_eq!(data(&core, "doc").await, Some(serde_json::json!({"x": 1})));
}

/// mset commits every triple and its change entry in one atomic batch.
#[tokio::test]
async fn test_mset_writes_one_entry_per_triple() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "a", &serde_json::json!({"v": 0}), ctx.clone()).await.unwrap();
    core.set("ns", "b", &serde_json::json!({"v": 0}), ctx.clone()).await.unwrap();
    let before = entry_count(&core).await;

    core.mset(
        "ns",
        &[("a", "$.v", serde_json::json!(1)), ("b", "$.v", serde_json::json!(2))],
        ctx,
    )
    .await
    .unwrap();

    assert_eq!(entry_count(&core).await, before + 2);
    assert_eq!(data(&core, "a").await, Some(serde_json::json!({"v": 1})));
    assert_eq!(data(&core, "b").await, Some(serde_json::json!({"v": 2})));
}
