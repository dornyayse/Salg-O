#![cfg(feature = "local")]

use super::*;

async fn open() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    (dir, core)
}

/// Returns `(rel_key, entry)` pairs for `key`, sorted in commit order.
async fn changes(core: &Core, key: &str) -> Vec<(String, ChangeEntry)> {
    let mut all: Vec<(String, ChangeEntry)> = core
        .get_by_prefix("ns", &format!("_change:{key}:"), "$")
        .await
        .unwrap();
    all.sort_by_key(|(k, _)| k.clone());
    all
}

#[tokio::test]
async fn test_revert_restores_previous_value() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "k", &serde_json::json!(1), ctx.clone()).await.unwrap();
    core.set("ns", "k", &serde_json::json!(2), ctx.clone()).await.unwrap();

    let c = changes(&core, "k").await;
    core.revert("ns", &c[1].0, ctx).await.unwrap();

    assert_eq!(core.get::<serde_json::Value>("ns", "k").await.unwrap(), Some(serde_json::json!(1)));
}

#[tokio::test]
async fn test_revert_new_key_deletes_it() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "k", &serde_json::json!(42), ctx.clone()).await.unwrap();
    let c = changes(&core, "k").await;
    assert_eq!(c.len(), 1);
    assert!(c[0].1.prev_value.is_none());

    core.revert("ns", &c[0].0, ctx).await.unwrap();
    assert!(core.get::<serde_json::Value>("ns", "k").await.unwrap().is_none());
}

#[tokio::test]
async fn test_revert_delete_restores_value() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "k", &serde_json::json!({"x": 1}), ctx.clone()).await.unwrap();
    core.delete("ns", "k", ctx.clone()).await.unwrap();

    let c = changes(&core, "k").await;
    assert_eq!(c[1].1.method, "delete");
    core.revert("ns", &c[1].0, ctx).await.unwrap();

    assert_eq!(core.get::<serde_json::Value>("ns", "k").await.unwrap(), Some(serde_json::json!({"x": 1})));
}

#[tokio::test]
async fn test_revert_creates_new_change_entry() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({"actor": "test"});

    core.set("ns", "k", &serde_json::json!(1), ctx.clone()).await.unwrap();
    core.set("ns", "k", &serde_json::json!(2), ctx.clone()).await.unwrap();

    let before = changes(&core, "k").await;
    core.revert("ns", &before[1].0, ctx).await.unwrap();

    let after = changes(&core, "k").await;
    assert_eq!(after.len(), 3);
    assert_eq!(after[2].1.method, "set");
    assert_eq!(after[2].1.prev_value, Some(serde_json::json!(2)));
}

#[tokio::test]
async fn test_revert_chain_undo_redo() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "k", &serde_json::json!("original"), ctx.clone()).await.unwrap();
    core.set("ns", "k", &serde_json::json!("changed"), ctx.clone()).await.unwrap();

    let c = changes(&core, "k").await;
    core.revert("ns", &c[1].0, ctx.clone()).await.unwrap();
    assert_eq!(core.get::<serde_json::Value>("ns", "k").await.unwrap(), Some(serde_json::json!("original")));

    // Reverting the revert redoes the change.
    let all = changes(&core, "k").await;
    core.revert("ns", &all[2].0, ctx).await.unwrap();
    assert_eq!(core.get::<serde_json::Value>("ns", "k").await.unwrap(), Some(serde_json::json!("changed")));
}

#[tokio::test]
async fn test_revert_set_path() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "doc", &serde_json::json!({"a": 1, "b": 2}), ctx.clone()).await.unwrap();
    core.set_path("ns", "doc", "$.a", &99i64, ctx.clone()).await.unwrap();

    let c = changes(&core, "doc").await;
    core.revert("ns", &c[1].0, ctx).await.unwrap();

    // Only $.a is restored; $.b is untouched.
    assert_eq!(core.get::<serde_json::Value>("ns", "doc").await.unwrap(), Some(serde_json::json!({"a": 1, "b": 2})));
}

#[tokio::test]
async fn test_revert_set_path_array() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "doc", &serde_json::json!({"arr": [1, 2]}), ctx.clone()).await.unwrap();
    core.set_path("ns", "doc", "$.arr", &serde_json::json!([1, 2, 3]), ctx.clone()).await.unwrap();

    let c = changes(&core, "doc").await;
    core.revert("ns", &c[1].0, ctx).await.unwrap();

    assert_eq!(core.get_path::<serde_json::Value>("ns", "doc", "$.arr").await.unwrap(), Some(serde_json::json!([1, 2])));
}

#[tokio::test]
async fn test_revert_delete_path_restores_subtree() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "doc", &serde_json::json!({"a": 1, "b": 2}), ctx.clone()).await.unwrap();
    core.delete_path("ns", "doc", "$.a", ctx.clone()).await.unwrap();

    let c = changes(&core, "doc").await;
    core.revert("ns", &c[1].0, ctx).await.unwrap();

    assert_eq!(core.get::<serde_json::Value>("ns", "doc").await.unwrap(), Some(serde_json::json!({"a": 1, "b": 2})));
}

#[tokio::test]
async fn test_revert_pending_change_errors() {
    let (_d, core) = open().await;

    // A staged (pending) change cannot be reverted — only applied ones can.
    let rel_key = core
        .stage_change("ns", "k", "set", None, Some(serde_json::json!({"value": 1})), now_ts().as_str(), serde_json::json!({}))
        .await
        .unwrap();

    let err = core.revert("ns", &rel_key, serde_json::json!({})).await.unwrap_err();
    assert!(err.to_string().contains("not been applied"));
}
