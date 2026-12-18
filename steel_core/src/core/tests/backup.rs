#![cfg(feature = "local")]

use super::*;

#[tokio::test]
async fn test_backup_and_import() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    let ctx = serde_json::json!({});

    core.set("ns", "a", &serde_json::json!(1), ctx.clone()).await.unwrap();
    core.set("ns", "b", &serde_json::json!(2), ctx.clone()).await.unwrap();

    let backup_path = dir.path().join("backup.yaml");
    core.backup("ns", &backup_path).await.unwrap();

    let content = std::fs::read_to_string(&backup_path).unwrap();
    assert!(content.contains("namespace: ns"));

    let err = core.import(&backup_path).await.unwrap_err();
    assert!(err.to_string().contains("already has"));

    let dir2 = tempfile::tempdir().unwrap();
    let core2 = Core::open(dir2.path().join("test.db")).unwrap();
    core2.import(&backup_path).await.unwrap();

    let a: Option<serde_json::Value> = core2.get("ns", "a").await.unwrap();
    assert_eq!(a, Some(serde_json::json!(1)));
    let b: Option<serde_json::Value> = core2.get("ns", "b").await.unwrap();
    assert_eq!(b, Some(serde_json::json!(2)));

    let changes: Vec<(String, ChangeEntry)> =
        core2.get_by_prefix("ns", "_change:", "$").await.unwrap();
    assert_eq!(changes.len(), 2);
}

#[tokio::test]
async fn test_export_prefix_includes_change_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    let ctx = serde_json::json!({});

    // Two key families; only `user:` should be exported.
    core.set("ns", "user:alice", &serde_json::json!({"age": 1}), ctx.clone()).await.unwrap();
    core.set("ns", "user:bob", &serde_json::json!({"age": 2}), ctx.clone()).await.unwrap();
    core.set("ns", "order:1", &serde_json::json!({"total": 9}), ctx.clone()).await.unwrap();

    let path = dir.path().join("export.yaml");
    core.export("ns", "user:", &path).await.unwrap();

    // Re-import into a fresh namespace-equal db and inspect.
    let dir2 = tempfile::tempdir().unwrap();
    let core2 = Core::open(dir2.path().join("test.db")).unwrap();
    core2.import(&path).await.unwrap();

    // Data keys: only the two users, no order.
    let users: Vec<(String, serde_json::Value)> =
        core2.get_by_prefix("ns", "user:", "$").await.unwrap();
    assert_eq!(users.len(), 2);
    let orders: Vec<(String, serde_json::Value)> =
        core2.get_by_prefix("ns", "order:", "$").await.unwrap();
    assert!(orders.is_empty());

    // Change tracks for the two users came along.
    let changes: Vec<(String, ChangeEntry)> =
        core2.get_by_prefix("ns", "_change:user:", "$").await.unwrap();
    assert_eq!(changes.len(), 2);
    // No order change track leaked in.
    let order_changes: Vec<(String, ChangeEntry)> =
        core2.get_by_prefix("ns", "_change:order:", "$").await.unwrap();
    assert!(order_changes.is_empty());
}
