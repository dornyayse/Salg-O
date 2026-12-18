#![cfg(feature = "local")]

//! Read-modify-write operations: return values, `prev_value` capture, revert, and
//! atomic / no-op behaviour.

use super::*;

async fn open() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    (dir, core)
}

async fn changes(core: &Core, key: &str) -> Vec<(String, ChangeEntry)> {
    let mut all: Vec<(String, ChangeEntry)> = core
        .get_by_prefix("ns", &format!("_change:{key}:"), "$")
        .await
        .unwrap();
    all.sort_by_key(|(k, _)| k.clone());
    all
}

#[tokio::test]
async fn test_rmw_return_values_and_effects() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "d", &serde_json::json!({"arr": [1, 2], "n": 10, "flag": true, "s": "ab"}), ctx.clone()).await.unwrap();

    assert_eq!(core.arr_append("ns", "d", "$.arr", &3i64, ctx.clone()).await.unwrap(), Some(3));
    assert_eq!(core.arr_insert("ns", "d", "$.arr", 0, &0i64, ctx.clone()).await.unwrap(), Some(4));
    let popped: Option<i64> = core.arr_pop("ns", "d", "$.arr", -1, ctx.clone()).await.unwrap();
    assert_eq!(popped, Some(3));
    assert_eq!(core.num_incr("ns", "d", "$.n", 5.0, ctx.clone()).await.unwrap(), Some(15.0));
    assert_eq!(core.toggle("ns", "d", "$.flag", ctx.clone()).await.unwrap(), Some(false));
    assert_eq!(core.str_append("ns", "d", "$.s", "c", ctx.clone()).await.unwrap(), Some(3));

    assert_eq!(core.get_path::<serde_json::Value>("ns", "d", "$.arr").await.unwrap(), Some(serde_json::json!([0, 1, 2])));
    assert_eq!(core.get_path::<f64>("ns", "d", "$.n").await.unwrap(), Some(15.0));
    assert_eq!(core.get_path::<bool>("ns", "d", "$.flag").await.unwrap(), Some(false));
    assert_eq!(core.get_path::<String>("ns", "d", "$.s").await.unwrap(), Some("abc".to_owned()));
}

#[tokio::test]
async fn test_rmw_prev_value_is_old_value_at_path() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "d", &serde_json::json!({"arr": [1, 2, 3], "n": 5, "flag": true}), ctx.clone()).await.unwrap();

    core.arr_append("ns", "d", "$.arr", &4i64, ctx.clone()).await.unwrap();
    core.num_incr("ns", "d", "$.n", 2.0, ctx.clone()).await.unwrap();
    core.toggle("ns", "d", "$.flag", ctx.clone()).await.unwrap();

    let c = changes(&core, "d").await;
    // c[0] is the initial set.
    assert_eq!(c[1].1.method, "arr_append");
    assert_eq!(c[1].1.prev_value, Some(serde_json::json!([1, 2, 3])));
    assert_eq!(c[2].1.method, "num_incr");
    assert_eq!(c[2].1.prev_value, Some(serde_json::json!(5)));
    assert_eq!(c[3].1.method, "toggle");
    assert_eq!(c[3].1.prev_value, Some(serde_json::json!(true)));
}

#[tokio::test]
async fn test_rmw_revert_restores_snapshot() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "d", &serde_json::json!({"arr": [1, 2], "n": 10}), ctx.clone()).await.unwrap();

    core.arr_append("ns", "d", "$.arr", &3i64, ctx.clone()).await.unwrap();
    core.num_incr("ns", "d", "$.n", 7.0, ctx.clone()).await.unwrap();

    let c = changes(&core, "d").await;
    // Revert num_incr, then arr_append.
    core.revert("ns", &c[2].0, ctx.clone()).await.unwrap();
    core.revert("ns", &c[1].0, ctx.clone()).await.unwrap();

    assert_eq!(core.get::<serde_json::Value>("ns", "d").await.unwrap(), Some(serde_json::json!({"arr": [1, 2], "n": 10})));
}

#[tokio::test]
async fn test_rmw_noop_writes_nothing() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "d", &serde_json::json!({"s": "hi"}), ctx.clone()).await.unwrap();
    let before = core.get_by_prefix::<ChangeEntry>("ns", "_change:", "$").await.unwrap().len();

    // append to a missing array, increment a non-number, toggle a non-bool → all no-ops.
    assert_eq!(core.arr_append("ns", "d", "$.missing", &1i64, ctx.clone()).await.unwrap(), None);
    assert_eq!(core.num_incr("ns", "d", "$.s", 1.0, ctx.clone()).await.unwrap(), None);
    assert_eq!(core.toggle("ns", "d", "$.s", ctx.clone()).await.unwrap(), None);

    let after = core.get_by_prefix::<ChangeEntry>("ns", "_change:", "$").await.unwrap().len();
    assert_eq!(after, before, "no-op RMW must not write change entries");
    assert_eq!(core.get::<serde_json::Value>("ns", "d").await.unwrap(), Some(serde_json::json!({"s": "hi"})));
}

#[tokio::test]
async fn test_rmw_failure_is_atomic() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "d", &serde_json::json!({"arr": [1, 2, 3]}), ctx.clone()).await.unwrap();
    let before = core.get_by_prefix::<ChangeEntry>("ns", "_change:", "$").await.unwrap().len();

    // Out-of-bounds insert errors; neither data nor a change entry is written.
    let err = core.arr_insert("ns", "d", "$.arr", 10, &9i64, ctx).await.unwrap_err();
    assert!(err.to_string().contains("out of bounds"));

    assert_eq!(core.get_by_prefix::<ChangeEntry>("ns", "_change:", "$").await.unwrap().len(), before);
    assert_eq!(core.get_path::<serde_json::Value>("ns", "d", "$.arr").await.unwrap(), Some(serde_json::json!([1, 2, 3])));
}

#[tokio::test]
async fn test_staged_rmw_applies() {
    let (_d, core) = open().await;
    let ctx = serde_json::json!({});
    core.set("ns", "d", &serde_json::json!({"arr": [1, 2]}), ctx.clone()).await.unwrap();

    // A staged arr_append is replayed as an actual append when applied.
    let rel = core
        .stage_change("ns", "d", "arr_append", Some("$.arr"), Some(serde_json::json!({"value": 9})), now_ts().as_str(), ctx.clone())
        .await
        .unwrap();
    core.apply_change("ns", &rel, ctx, Resolution::Abort).await.unwrap();

    assert_eq!(core.get_path::<serde_json::Value>("ns", "d", "$.arr").await.unwrap(), Some(serde_json::json!([1, 2, 9])));
}
