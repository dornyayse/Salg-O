//! One change-tracker suite run against every backend, so redb and Redis are
//! verified to behave identically.

use super::*;
#[cfg(feature = "online")]
use super::test_redis;

/// Exercises set / RMW ops / revert / stage+conflict+redate end to end.
async fn run_change_tracker_suite(core: &Core, ns: &str) {
    let ctx = serde_json::json!({"actor": "suite"});

    core.set(ns, "doc", &serde_json::json!({"n": 1, "arr": [1, 2], "flag": false}), ctx.clone())
        .await
        .unwrap();

    // Read-modify-write ops, applied atomically on both backends.
    core.arr_append(ns, "doc", "$.arr", &3i64, ctx.clone()).await.unwrap();
    core.num_incr(ns, "doc", "$.n", 4.0, ctx.clone()).await.unwrap();
    core.toggle(ns, "doc", "$.flag", ctx.clone()).await.unwrap();

    assert_eq!(core.get_path::<f64>(ns, "doc", "$.n").await.unwrap(), Some(5.0));
    assert_eq!(core.get_path::<serde_json::Value>(ns, "doc", "$.arr").await.unwrap(), Some(serde_json::json!([1, 2, 3])));
    assert_eq!(core.get_path::<bool>(ns, "doc", "$.flag").await.unwrap(), Some(true));

    // Revert the append by restoring its prev_value snapshot.
    let mut all: Vec<(String, ChangeEntry)> =
        core.get_by_prefix(ns, "_change:doc:", "$").await.unwrap();
    all.sort_by_key(|(k, _)| k.clone());
    let append = all.iter().find(|(_, e)| e.method == "arr_append").unwrap().0.clone();
    core.revert(ns, &append, ctx.clone()).await.unwrap();
    assert_eq!(core.get_path::<serde_json::Value>(ns, "doc", "$.arr").await.unwrap(), Some(serde_json::json!([1, 2])));

    // Stage a backdated edit to $.n; it conflicts with the newer applied num_incr.
    let rel = core
        .stage_change(ns, "doc", "set_path", Some("$.n"), Some(serde_json::json!({"value": 99})), "2019-01-01T00:00:00.000000000Z", ctx.clone())
        .await
        .unwrap();
    let err = core.apply_change(ns, &rel, ctx.clone(), Resolution::Abort).await.unwrap_err();
    assert!(err.downcast_ref::<ConflictError>().is_some(), "expected conflict, got: {err}");

    // Redate onto the tip of history and confirm it lands.
    core.apply_change(ns, &rel, ctx.clone(), Resolution::RedateToNow).await.unwrap();
    assert_eq!(core.get_path::<serde_json::Value>(ns, "doc", "$.n").await.unwrap(), Some(serde_json::json!(99)));

    // Export the key (data + change tracks) to YAML; must behave identically on
    // both backends. Count entries via prefix scan, then confirm the file carries
    // the data key and at least one of its change tracks.
    let data: Vec<(String, serde_json::Value)> =
        core.get_by_prefix(ns, "doc", "$").await.unwrap();
    let tracks: Vec<(String, serde_json::Value)> =
        core.get_by_prefix(ns, "_change:doc:", "$").await.unwrap();
    assert!(!data.is_empty() && !tracks.is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("export.yaml");
    core.export(ns, "doc", &path).await.unwrap();
    let yaml = std::fs::read_to_string(&path).unwrap();

    let file: serde_yaml::Value = serde_yaml::from_str(&yaml).unwrap();
    let entries = file.get("entries").and_then(|e| e.as_mapping()).unwrap();
    // Exactly the data key + its change tracks, nothing else.
    assert_eq!(entries.len(), data.len() + tracks.len());
    assert!(entries.contains_key(serde_yaml::Value::from("doc")));
    assert!(entries.keys().any(|k| k.as_str().is_some_and(|s| s.starts_with("_change:doc:"))));
}

#[cfg(feature = "local")]
#[tokio::test]
async fn test_change_tracker_suite_local() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("test.db")).unwrap();
    run_change_tracker_suite(&core, "ns").await;
}

// Requires a live Redis with the RedisJSON module: `cargo test -p steel_core
// --features online --no-default-features -- --ignored`. A unique namespace per run
// avoids cross-run pollution without a FLUSHDB.
#[cfg(feature = "online")]
#[tokio::test]
#[ignore]
async fn test_change_tracker_suite_redis() {
    let ns = format!("suite_{}", now_ts().replace([':', '.', '-'], ""));
    let core = Core::connect(&test_redis(9)).await.unwrap();
    run_change_tracker_suite(&core, &ns).await;
}
