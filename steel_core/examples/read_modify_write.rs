//! Read-modify-write ops (append / increment / toggle) are applied atomically with
//! their change entry, so they are lost-update safe even under concurrent writers.
//!
//! Run with: `cargo run -p steel_core --example read_modify_write`

use serde_json::json;
use steel_core::Result;

mod common;

#[tokio::main]
async fn main() -> Result<()> {
    let setup = common::setup().await?;
    let core = &setup.core;
    let ns = common::unique_ns("event");
    let ns = ns.as_str();
    let ctx = json!({ "actor": "system" });

    core.set(ns, "state", &json!({ "rsvps": [], "count": 0, "open": false }), ctx.clone()).await?;

    // arr_append returns the new array length.
    let len = core.arr_append(ns, "state", "$.rsvps", &"alice", ctx.clone()).await?;
    println!("after appending alice, rsvps len = {len:?}"); // Some(1)
    core.arr_append(ns, "state", "$.rsvps", &"bob", ctx.clone()).await?;

    // num_incr returns the new value.
    let count = core.num_incr(ns, "state", "$.count", 2.0, ctx.clone()).await?;
    println!("count = {count:?}"); // Some(2.0)

    // toggle returns the new boolean.
    let open = core.toggle(ns, "state", "$.open", ctx).await?;
    println!("open = {open:?}"); // Some(true)

    let state: serde_json::Value = core.get(ns, "state").await?.unwrap();
    println!("\nstate = {state}");

    // A no-op (wrong type / missing path) returns None and records nothing.
    let noop = core.num_incr(ns, "state", "$.rsvps", 1.0, json!({})).await?;
    println!("num_incr on an array = {noop:?} (no-op)"); // None

    Ok(())
}
