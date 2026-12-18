//! The index has to agree with the keyspace, after every kind of write.
//!
//! `get_by_prefix` on Redis reads a sorted set rather than scanning, which makes it
//! `O(log N + M)` instead of `O(whole keyspace)` — and makes that sorted set a second source
//! of truth. A key the index has not heard about is a document missing from a listing, which
//! at a race is a competitor who has vanished from the start list. Nothing about that failure
//! is loud: the listing succeeds, it is just short.
//!
//! So this exercises every write in the public API and compares the listing against a scan of
//! the real keyspace. A write path that forgets to maintain the index fails here rather than
//! at a finish tent.
//!
//! `#[ignore]`d, like the other Redis tests: it needs a live server with RedisJSON.
//! `cargo test -p steel_db --no-default-features --features redis -- --ignored`

#![cfg(feature = "redis")]

use redis::AsyncCommands;
use steel_db::{BatchOp, ChangeWrite, Database, Mutation, Range, RmwWrite};

/// A database of this test's own, kept clear of the suite in `database.rs` and of the other
/// tests here — they all begin by emptying it, and cargo runs them at the same time.
async fn fresh(n: u8) -> (Database, redis::aio::MultiplexedConnection) {
    // `STEEL_TEST_REDIS` names a server these tests may destroy — see the note beside
    // `database::tests::test_redis`. The machine that builds this also runs a deployment.
    let base =
        std::env::var("STEEL_TEST_REDIS").unwrap_or_else(|_| "redis://localhost".to_owned());
    let url = format!("{}/{n}", base.trim_end_matches('/'));
    let db = Database::connect(&url).await.expect("a live Redis with RedisJSON");
    let client = redis::Client::open(url.as_str()).unwrap();
    let mut conn = client.get_multiplexed_async_connection().await.unwrap();
    redis::cmd("FLUSHDB").query_async::<()>(&mut conn).await.unwrap();
    (db, conn)
}

const NS: &str = "{race:competitors}";

fn key(id: &str) -> String {
    format!("{NS}:{id}")
}

/// Every key under the namespace, from the keyspace itself rather than from the index.
async fn scanned(conn: &mut redis::aio::MultiplexedConnection) -> Vec<String> {
    let mut iter = conn.scan_match::<_, String>(format!("{NS}:*")).await.unwrap();
    let mut keys = Vec::new();
    while let Some(k) = iter.next_item().await {
        let k = k.unwrap();
        // The index is not a document and never appears in a listing.
        if !k.ends_with("__keys") {
            keys.push(k);
        }
    }
    keys.sort();
    keys
}

/// What the listing returns, which is what the index believes.
async fn listed(db: &Database) -> Vec<String> {
    let mut keys: Vec<String> = db
        .range::<serde_json::Value>(Range::new(&format!("{NS}:")))
        .await
        .unwrap()
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    keys.sort();
    keys
}

/// The assertion this whole file exists for.
async fn agree(db: &Database, conn: &mut redis::aio::MultiplexedConnection, after: &str) {
    assert_eq!(listed(db).await, scanned(conn).await, "the index disagreed with the keyspace after {after}");
}

#[tokio::test]
#[ignore]
async fn every_write_keeps_the_index_true() {
    let (db, mut conn) = fresh(9).await;
    let doc = serde_json::json!({ "name": "Anna", "club": "DSE" });

    db.set(&key("a"), &doc).await.unwrap();
    agree(&db, &mut conn, "set").await;

    db.set_path(&key("b"), "$", &doc).await.unwrap();
    agree(&db, &mut conn, "set_path at the root").await;

    // A path write on a document that exists changes it without creating a key.
    db.set_path(&key("a"), "$.club", &"BEAC").await.unwrap();
    agree(&db, &mut conn, "set_path at a field").await;

    db.mset(&[
        (key("c").as_str(), "$", doc.clone()),
        (key("d").as_str(), "$", doc.clone()),
    ])
    .await
    .unwrap();
    agree(&db, &mut conn, "mset").await;

    db.execute_batch(vec![
        BatchOp::Set { key: key("e"), value: doc.clone() },
        BatchOp::SetPath { key: key("f"), path: "$".into(), value: doc.clone() },
        BatchOp::Delete { key: key("c") },
    ])
    .await
    .unwrap();
    agree(&db, &mut conn, "execute_batch").await;

    db.delete(&key("d")).await.unwrap();
    agree(&db, &mut conn, "delete").await;

    // Deleting a field leaves the document, so the index must *not* forget it.
    db.delete_path(&key("a"), "$.club").await.unwrap();
    assert!(listed(&db).await.contains(&key("a")), "a field delete removed the whole document");
    agree(&db, &mut conn, "delete_path at a field").await;

    // Deleting the root deletes the key, so the index must forget it.
    db.delete_path(&key("b"), "$").await.unwrap();
    agree(&db, &mut conn, "delete_path at the root").await;

    // A tracked write stores the document and its log entry in one transaction; both are
    // keys and both belong in the index.
    db.commit_change(ChangeWrite {
        key: key("g"),
        path: None,
        value: Some(doc.clone()),
        log_key: format!("{NS}:_change:g:2026-08-13T00:00:00.000000000Z:0000000001"),
        log_entry: serde_json::json!({ "op": "set" }),
    })
    .await
    .unwrap();
    agree(&db, &mut conn, "commit_change").await;

    db.commit_rmw(RmwWrite {
        key: key("g"),
        path: "$.visits".into(),
        mutation: Mutation::NumIncr { delta: 1.0 },
        log_key: format!("{NS}:_change:g:2026-08-13T00:00:01.000000000Z:0000000002"),
        log_entry: serde_json::json!({ "op": "num_incr" }),
    })
    .await
    .unwrap();
    agree(&db, &mut conn, "commit_rmw").await;

    let tracked_delete = ChangeWrite {
        key: key("g"),
        path: None,
        value: None,
        log_key: format!("{NS}:_change:g:2026-08-13T00:00:02.000000000Z:0000000003"),
        log_entry: serde_json::json!({ "op": "delete" }),
    };
    db.commit_change(tracked_delete).await.unwrap();
    agree(&db, &mut conn, "a tracked delete").await;
}

/// A namespace written before any of this existed still lists correctly.
///
/// This is the migration: an existing deployment has keys and no index, and nobody is going
/// to run a step to fix that. The first listing scans, answers from the scan, and leaves an
/// index behind — so the second listing is fast and says exactly the same thing.
#[tokio::test]
#[ignore]
async fn a_namespace_with_no_index_lists_and_then_indexes_itself() {
    let (db, mut conn) = fresh(10).await;

    // Keys written straight past the API, as an older build left them.
    for id in ["a", "b", "c"] {
        redis::cmd("JSON.SET")
            .arg(key(id))
            .arg("$")
            .arg(r#"{"name":"Anna"}"#)
            .query_async::<()>(&mut conn)
            .await
            .unwrap();
    }
    let index_exists: bool = redis::cmd("EXISTS")
        .arg(format!("{NS}:__keys"))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(!index_exists, "the point of the test is that there is no index yet");

    // First listing: from the scan.
    assert_eq!(listed(&db).await, scanned(&mut conn).await);

    let index_exists: bool = redis::cmd("EXISTS")
        .arg(format!("{NS}:__keys"))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(index_exists, "the first listing should have left an index behind");

    // Second listing: from the index, and identical.
    assert_eq!(listed(&db).await, scanned(&mut conn).await);
}

/// A write must not be able to turn a namespace nobody has listed into a one-key index.
///
/// This is the dangerous shape. Every write adds its own key to the index; on an existing
/// deployment a namespace holds documents and no index yet, so the first write would create
/// an index holding exactly one member. The listing after it reads that index, believes it,
/// and returns one document out of a thousand — a start list with a single competitor on it,
/// no error anywhere.
#[tokio::test]
#[ignore]
async fn a_write_cannot_pass_off_its_own_key_as_the_whole_namespace() {
    let (db, mut conn) = fresh(12).await;

    // Three documents as an older build left them: written past the API, so unindexed.
    for id in ["a", "b", "c"] {
        redis::cmd("JSON.SET")
            .arg(key(id))
            .arg("$")
            .arg(r#"{"name":"Anna"}"#)
            .query_async::<()>(&mut conn)
            .await
            .unwrap();
    }

    // Now one write through the API, which indexes the key it wrote.
    db.set(&key("d"), &serde_json::json!({ "name": "Béla" })).await.unwrap();

    // The listing must still be all four, not just the one the write knew about.
    assert_eq!(listed(&db).await, scanned(&mut conn).await);
    assert_eq!(listed(&db).await.len(), 4, "a write hid the documents that predated it");
}

/// An empty namespace is indexed like any other, so it stops scanning after the first listing.
///
/// A sorted set with no members does not exist, so without a member of its own an empty
/// namespace looks unindexed for ever and rescans the whole keyspace on every listing. That
/// was 10,560 round trips and 370 ms a request on a real deployment, for an answer of `[]`.
#[tokio::test]
#[ignore]
async fn an_empty_namespace_is_indexed_rather_than_rescanned() {
    let (db, mut conn) = fresh(13).await;

    assert!(listed(&db).await.is_empty());

    let indexed: bool =
        redis::cmd("EXISTS").arg(format!("{NS}:__keys")).query_async(&mut conn).await.unwrap();
    assert!(indexed, "listing an empty namespace left nothing behind, so the next one rescans");

    // And it still answers empty rather than leaking whatever marks it as indexed.
    assert!(listed(&db).await.is_empty());

    // A namespace emptied by deleting its last document must not fall back into that hole.
    db.set(&key("a"), &serde_json::json!({ "name": "Anna" })).await.unwrap();
    db.delete(&key("a")).await.unwrap();
    let indexed: bool =
        redis::cmd("EXISTS").arg(format!("{NS}:__keys")).query_async(&mut conn).await.unwrap();
    assert!(indexed, "deleting the last document destroyed the index");
    assert!(listed(&db).await.is_empty());
}

/// Listing the documents must not fetch the change log, and vice versa.
#[tokio::test]
#[ignore]
async fn the_two_halves_of_a_namespace_are_listed_apart() {
    let (db, _conn) = fresh(11).await;
    let doc = serde_json::json!({ "name": "Anna" });

    db.set(&key("a"), &doc).await.unwrap();
    db.set(&format!("{NS}:_change:a:2026-08-13T00:00:00Z:1"), &doc).await.unwrap();

    let log_prefix = format!("{NS}:_change:");
    let documents = db
        .range::<serde_json::Value>(Range::new(&format!("{NS}:")).without(&log_prefix))
        .await
        .unwrap();
    assert_eq!(documents.len(), 1, "a listing of the documents took the log with it");
    assert_eq!(documents[0].0, key("a"));

    let log = db.range::<serde_json::Value>(Range::new(&log_prefix)).await.unwrap();
    assert_eq!(log.len(), 1, "the log is still listable on its own");
}

/// A listing of a namespace bigger than one fetch of the one-trip script — and with its change
/// log beside the documents — gives every document and nothing of the log, values included.
#[tokio::test]
#[ignore]
async fn a_large_listing_in_one_trip_misses_nothing() {
    let (db, mut conn) = fresh(14).await;
    for n in 0..1200 {
        db.set(&key(&format!("doc-{n:04}")), &serde_json::json!({ "n": n })).await.unwrap();
        if n % 3 == 0 {
            db.set(&key(&format!("_change:doc-{n:04}:2026-01-01T00:00:00.000000000Z:{n:010}")), &serde_json::json!({ "log": n }))
                .await
                .unwrap();
        }
    }
    // A first listing completes the index; the second is the one-trip read.
    listed(&db).await;
    let documents = db
        .range::<serde_json::Value>(Range::new(&format!("{NS}:")).without(&format!("{NS}:_")))
        .await
        .unwrap();
    assert_eq!(documents.len(), 1200, "every document");
    assert!(documents.iter().all(|(k, v)| !k.contains("_change:") && v["n"].is_number()), "values, and no log");
    assert_eq!(listed(&db).await, scanned(&mut conn).await);
}
