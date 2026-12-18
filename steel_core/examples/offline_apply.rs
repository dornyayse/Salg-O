//! Insert a change "from the past" (e.g. an edit made offline) and apply it, with
//! path-aware conflict detection and a resolution choice — like cherry-picking a
//! commit onto a branch that has moved on.
//!
//! Run with: `cargo run -p steel_core --example offline_apply`

use serde_json::json;
use steel_core::{ConflictError, Resolution, Result};

mod common;

#[tokio::main]
async fn main() -> Result<()> {
    let setup = common::setup().await?;
    let core = &setup.core;
    let ns = common::unique_ns("doc");
    let ns = ns.as_str();
    let ctx = json!({ "actor": "sync" });

    // Current state, edited "now".
    core.set(ns, "page", &json!({ "title": "Hello" }), ctx.clone()).await?;
    core.set_path(ns, "page", "$.title", &"Hello, world", ctx.clone()).await?;

    // An edit made offline *in the past* arrives from sync. Stage it as a pending
    // entry — no data is written yet — timestamped when it actually happened.
    let rel = core
        .stage_change(
            ns,
            "page",
            "set_path",
            Some("$.title"),
            Some(json!({ "value": "Hi" })),
            "2020-01-01T00:00:00.000000000Z",
            json!({ "actor": "offline-device" }),
        )
        .await?;

    // Applying it conflicts: newer, already-applied history touched $.title.
    // The default `Abort` surfaces a downcastable `ConflictError`.
    if let Err(e) = core.apply_change(ns, &rel, ctx.clone(), Resolution::Abort).await {
        match e.downcast_ref::<ConflictError>() {
            Some(c) => println!(
                "conflict applying past edit: superseded by {} later change(s)",
                c.conflicting_timestamps.len()
            ),
            None => return Err(e),
        }
    }

    // Resolve by re-applying it onto the tip of history (a fresh change at "now").
    // Other options: `ForceInPlace` (keep the past timestamp) or `Discard`.
    core.apply_change(ns, &rel, ctx, Resolution::RedateToNow).await?;
    let title: Option<String> = core.get_path(ns, "page", "$.title").await?;
    println!("resolved with RedateToNow -> title = {title:?}"); // Some("Hi")

    Ok(())
}
