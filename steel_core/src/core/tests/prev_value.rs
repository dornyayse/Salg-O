#![cfg(feature = "local")]

//! `prev_value` is uniform: the value at the operation's path before the change
//! (or `None` if the path did not exist). It is captured transactionally by the
//! backend as the write is committed.

use super::*;

async fn open() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    (dir, core)
}

/// Returns the change entries for `key`, sorted in commit order.
async fn changes(core: &Core, key: &str) -> Vec<ChangeEntry> {
    let mut all: Vec<(String, ChangeEntry)> = core
        .get_by_prefix("ns", &format!("_change:{key}:"), "$")
        .await
        .unwrap();
    all.sort_by_key(|(k, _)| k.clone());
    all.into_iter().map(|(_, e)| e).collect()
}

#[tokio::test]
async fn test_prev_value_none_for_new_key() {
    let (_d, core) = open().await;
    core.set("ns", "k", &serde_json::json!(1), serde_json::json!({})).await.unwrap();

    let c = changes(&core, "k").await;
    assert_eq!(c.len(), 1);
    assert!(c[0].prev_value.is_none(), "new key should have no prev_value");
}

#[tokio::test]
async fn test_prev_value_set_captures_full_document() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "k", &serde_json::json!({"v": 1}), ctx.clone()).await.unwrap();
    core.set("ns", "k", &serde_json::json!({"v": 2}), ctx).await.unwrap();

    let c = changes(&core, "k").await;
    assert!(c[0].prev_value.is_none());
    assert_eq!(c[1].prev_value, Some(serde_json::json!({"v": 1})));
}

#[tokio::test]
async fn test_prev_value_set_path_captures_subtree() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "doc", &serde_json::json!({"a": 1, "b": 2}), ctx.clone()).await.unwrap();
    core.set_path("ns", "doc", "$.a", &99i64, ctx).await.unwrap();

    let c = changes(&core, "doc").await;
    assert_eq!(c[1].prev_value, Some(serde_json::json!(1)));
}

#[tokio::test]
async fn test_prev_value_set_path_array_captures_old_array() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    // "Appending" is expressed as a read + set_path of the new array; prev_value is
    // the old array, so revert restores it exactly.
    core.set("ns", "doc", &serde_json::json!({"arr": [1, 2, 3]}), ctx.clone()).await.unwrap();
    core.set_path("ns", "doc", "$.arr", &serde_json::json!([1, 2, 3, 4]), ctx).await.unwrap();

    let c = changes(&core, "doc").await;
    assert_eq!(c[1].prev_value, Some(serde_json::json!([1, 2, 3])));
}

#[tokio::test]
async fn test_prev_value_delete_captures_document() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "k", &serde_json::json!({"x": 1}), ctx.clone()).await.unwrap();
    core.delete("ns", "k", ctx).await.unwrap();

    let c = changes(&core, "k").await;
    assert_eq!(c[1].method, "delete");
    assert_eq!(c[1].prev_value, Some(serde_json::json!({"x": 1})));
}

#[tokio::test]
async fn test_prev_value_delete_path_captures_subtree() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "doc", &serde_json::json!({"a": 1, "b": 2}), ctx.clone()).await.unwrap();
    core.delete_path("ns", "doc", "$.a", ctx).await.unwrap();

    let c = changes(&core, "doc").await;
    assert_eq!(c[1].prev_value, Some(serde_json::json!(1)));
}
