#![cfg(feature = "local")]

use super::*;

async fn open() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    (dir, core)
}

const PAST: &str = "2020-01-01T00:00:00.000000000Z";

#[tokio::test]
async fn test_apply_staged_change() {
    let (_d, core) = open().await;

    let rel_key = core
        .stage_change(
            "users",
            "bob",
            "set",
            None,
            Some(serde_json::json!({"value": {"name": "Bob", "age": 25}})),
            PAST,
            serde_json::json!({"actor": "migration"}),
        )
        .await
        .unwrap();

    // Pending: data not yet written.
    let pre: Option<serde_json::Value> = core.get("users", "bob").await.unwrap();
    assert!(pre.is_none());

    core.apply_change("users", &rel_key, serde_json::json!({"actor": "applier"}), Resolution::Abort)
        .await
        .unwrap();

    let post: Option<serde_json::Value> = core.get("users", "bob").await.unwrap();
    assert_eq!(post, Some(serde_json::json!({"name": "Bob", "age": 25})));

    let entry: ChangeEntry = core.db.get(&format!("{{users}}:{rel_key}")).await.unwrap().unwrap();
    assert!(entry.applied_at.is_some());
    assert_eq!(entry.applied_context.unwrap()["actor"], "applier");

    // Re-applying an applied entry is refused.
    let err = core
        .apply_change("users", &rel_key, serde_json::json!({}), Resolution::Abort)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("already applied"));
}

#[tokio::test]
async fn test_conflict_aborts_then_redates() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    // A backdated change collides with a newer applied change to the same key.
    let rel_key = core
        .stage_change("ns", "item", "set", None, Some(serde_json::json!({"value": 1})), PAST, ctx.clone())
        .await
        .unwrap();
    core.set("ns", "item", &serde_json::json!(2), ctx.clone()).await.unwrap();

    // Abort surfaces a downcastable ConflictError.
    let err = core
        .apply_change("ns", &rel_key, ctx.clone(), Resolution::Abort)
        .await
        .unwrap_err();
    let conflict = err.downcast_ref::<ConflictError>().expect("expected ConflictError");
    assert!(!conflict.conflicting_timestamps.is_empty());

    // RedateToNow applies it onto the tip of history: value becomes 1, and a fresh
    // entry is recorded after the conflicting one.
    let before = changes(&core, "item").await.len();
    core.apply_change("ns", &rel_key, ctx.clone(), Resolution::RedateToNow).await.unwrap();
    assert_eq!(core.get::<serde_json::Value>("ns", "item").await.unwrap(), Some(serde_json::json!(1)));

    let after = changes(&core, "item").await;
    assert_eq!(after.len(), before + 1, "redate records a brand-new change entry");
    // The staged entry is now consumed (applied).
    let staged: ChangeEntry = core.db.get(&format!("{{ns}}:{rel_key}")).await.unwrap().unwrap();
    assert!(staged.applied_at.is_some());
}

#[tokio::test]
async fn test_force_in_place_keeps_past_timestamp() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    let rel_key = core
        .stage_change("ns", "item", "set", None, Some(serde_json::json!({"value": 1})), PAST, ctx.clone())
        .await
        .unwrap();
    core.set("ns", "item", &serde_json::json!(2), ctx.clone()).await.unwrap();

    core.apply_change("ns", &rel_key, ctx, Resolution::ForceInPlace).await.unwrap();
    assert_eq!(core.get::<serde_json::Value>("ns", "item").await.unwrap(), Some(serde_json::json!(1)));

    let staged: ChangeEntry = core.db.get(&format!("{{ns}}:{rel_key}")).await.unwrap().unwrap();
    assert!(staged.applied_at.is_some());
    assert_eq!(staged.timestamp, PAST, "force keeps the original past timestamp");
}

#[tokio::test]
async fn test_discard_leaves_entry_pending() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    let rel_key = core
        .stage_change("ns", "item", "set", None, Some(serde_json::json!({"value": 1})), PAST, ctx.clone())
        .await
        .unwrap();
    core.set("ns", "item", &serde_json::json!(2), ctx.clone()).await.unwrap();

    core.apply_change("ns", &rel_key, ctx, Resolution::Discard).await.unwrap();
    assert_eq!(core.get::<serde_json::Value>("ns", "item").await.unwrap(), Some(serde_json::json!(2)));
    let staged: ChangeEntry = core.db.get(&format!("{{ns}}:{rel_key}")).await.unwrap().unwrap();
    assert!(staged.applied_at.is_none(), "discard leaves the entry pending");
}

#[tokio::test]
async fn test_identical_later_op_is_not_a_conflict() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    let rel_key = core
        .stage_change("ns", "item", "set", None, Some(serde_json::json!({"value": 42})), PAST, ctx.clone())
        .await
        .unwrap();
    core.set("ns", "item", &serde_json::json!(42), ctx.clone()).await.unwrap();

    // Same method/path/params later → idempotent duplicate, applies without conflict.
    core.apply_change("ns", &rel_key, ctx, Resolution::Abort).await.unwrap();
}

#[tokio::test]
async fn test_disjoint_paths_do_not_conflict() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "doc", &serde_json::json!({"a": 0, "b": 0}), ctx.clone()).await.unwrap();

    // Stage the $.a edit at a point *after* the document already exists, so the only
    // later change is the disjoint $.b edit below.
    let t = now_ts();
    let rel_key = core
        .stage_change("ns", "doc", "set_path", Some("$.a"), Some(serde_json::json!({"value": 1})), &t, ctx.clone())
        .await
        .unwrap();
    core.set_path("ns", "doc", "$.b", &9i64, ctx.clone()).await.unwrap();

    // No overlap → applies cleanly under Abort.
    core.apply_change("ns", &rel_key, ctx.clone(), Resolution::Abort).await.unwrap();
    assert_eq!(core.get::<serde_json::Value>("ns", "doc").await.unwrap(), Some(serde_json::json!({"a": 1, "b": 9})));
}

#[tokio::test]
async fn test_overlapping_paths_conflict() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});

    core.set("ns", "doc", &serde_json::json!({"a": {"x": 0}}), ctx.clone()).await.unwrap();

    // Stage an edit to ancestor $.a after the doc exists; the newer applied edit to
    // descendant $.a.x overlaps it → conflict.
    let t = now_ts();
    let rel_key = core
        .stage_change("ns", "doc", "set_path", Some("$.a"), Some(serde_json::json!({"value": {"x": 1}})), &t, ctx.clone())
        .await
        .unwrap();
    core.set_path("ns", "doc", "$.a.x", &7i64, ctx.clone()).await.unwrap();

    let err = core
        .apply_change("ns", &rel_key, ctx, Resolution::Abort)
        .await
        .unwrap_err();
    assert!(err.downcast_ref::<ConflictError>().is_some());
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
