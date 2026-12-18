//! The core loop: every write is namespaced and recorded as a `ChangeEntry`.
//!
//! Run with: `cargo run -p steel_core --example change_tracking`

use serde_json::json;
use steel_core::{ChangeEntry, Result};

mod common;

#[tokio::main]
async fn main() -> Result<()> {
    // Open whichever backend is compiled in (redb locally, Redis with `online`).
    let setup = common::setup().await?;
    let core = &setup.core;

    let ns = common::unique_ns("guests");
    let ns = ns.as_str();
    // `ctx` is free-form JSON stamped onto every change — actor, reason, session, …
    let ctx = json!({ "actor": "alice", "reason": "import" });

    // Writes are keyed by (namespace, key) and stored as JSON.
    core.set(ns, "g1", &json!({ "name": "Bao", "seats": 1 }), ctx.clone()).await?;
    // Edit one field; `prev_value` (the old field) is captured automatically.
    core.set_path(ns, "g1", "$.seats", &2, json!({ "actor": "bob" })).await?;
    core.set(ns, "g2", &json!({ "name": "Cleo", "seats": 4 }), ctx).await?;

    // Read back the current value.
    let g1: Option<serde_json::Value> = core.get(ns, "g1").await?;
    println!("g1 = {}", g1.unwrap());

    // Every write left an audit entry at `_change:{key}:{ts}:{seq}`. A prefix scan
    // over `_change:` returns the whole log, in commit order once sorted by key.
    let mut log: Vec<(String, ChangeEntry)> = core.get_by_prefix(ns, "_change:", "$").await?;
    log.sort_by_key(|(k, _)| k.clone());

    println!("\n{} change entries:", log.len());
    for (_, e) in &log {
        println!(
            "  {ts}  {method:<9} {key:<3} path={path:<8} prev={prev:?} by={actor}",
            ts = e.timestamp,
            method = e.method,
            key = e.key,
            path = e.path.as_deref().unwrap_or("$"),
            prev = e.prev_value,
            actor = e.context["actor"],
        );
    }
    Ok(())
}
