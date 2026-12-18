//! The reason read-modify-write ops are atomic: concurrent mutations must not lose
//! updates. The earlier read-then-write design would lose increments here. The
//! transactional `commit_rmw` (one redb write txn; Redis Lua compare-and-set with
//! retry) does not — proven on both backends.

use std::sync::Arc;

use super::*;
#[cfg(feature = "online")]
use super::test_redis;

const N: usize = 64;

async fn run_concurrent_increments(core: Arc<Core>, ns: String) {
    core.set(&ns, "counter", &serde_json::json!({"n": 0}), serde_json::json!({})).await.unwrap();

    let mut handles = Vec::with_capacity(N);
    for _ in 0..N {
        let core = Arc::clone(&core);
        let ns = ns.clone();
        handles.push(tokio::spawn(async move {
            core.num_incr(&ns, "counter", "$.n", 1.0, serde_json::json!({})).await.unwrap();
        }));
    }
    for h in handles {
        h.await.unwrap();
    }

    // Every increment landed (no lost updates).
    assert_eq!(core.get_path::<f64>(&ns, "counter", "$.n").await.unwrap(), Some(N as f64));
    // And every increment is recorded (plus the initial `set`).
    let entries: Vec<(String, ChangeEntry)> = core.get_by_prefix(&ns, "_change:counter:", "$").await.unwrap();
    let incrs = entries.iter().filter(|(_, e)| e.method == "num_incr").count();
    assert_eq!(incrs, N);
}

async fn run_concurrent_appends(core: Arc<Core>, ns: String) {
    core.set(&ns, "log", &serde_json::json!({"items": []}), serde_json::json!({})).await.unwrap();

    let mut handles = Vec::with_capacity(N);
    for i in 0..N {
        let core = Arc::clone(&core);
        let ns = ns.clone();
        handles.push(tokio::spawn(async move {
            core.arr_append(&ns, "log", "$.items", &(i as i64), serde_json::json!({})).await.unwrap();
        }));
    }
    for h in handles {
        h.await.unwrap();
    }

    // No appends were lost: the array holds all N items (in some order).
    let mut items: Vec<i64> = core.get_path(&ns, "log", "$.items").await.unwrap().unwrap();
    assert_eq!(items.len(), N);
    items.sort_unstable();
    assert_eq!(items, (0..N as i64).collect::<Vec<_>>());
}

#[cfg(feature = "local")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_concurrent_num_incr_loses_no_update_local() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(Core::open(dir.path().join("test.db")).unwrap());
    run_concurrent_increments(core, "ns".to_owned()).await;
}

#[cfg(feature = "local")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_concurrent_arr_append_keeps_all_local() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(Core::open(dir.path().join("test.db")).unwrap());
    run_concurrent_appends(core, "ns".to_owned()).await;
}

// Proves the Redis Lua compare-and-set retries away lost updates. Needs a live Redis:
// `cargo test -p steel_core --features online --no-default-features -- --ignored`.
// A unique namespace per run keeps the entry-count assertion correct without FLUSHDB.
#[cfg(feature = "online")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn test_concurrent_num_incr_loses_no_update_redis() {
    let core = Arc::new(Core::connect(&test_redis(10)).await.unwrap());
    run_concurrent_increments(core, format!("ci_{}", now_ts().replace([':', '.', '-'], ""))).await;
}

#[cfg(feature = "online")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn test_concurrent_arr_append_keeps_all_redis() {
    let core = Arc::new(Core::connect(&test_redis(10)).await.unwrap());
    run_concurrent_appends(core, format!("ca_{}", now_ts().replace([':', '.', '-'], ""))).await;
}
