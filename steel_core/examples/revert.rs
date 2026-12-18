//! Revert is a *forward* change: it restores the previous value as a new tracked
//! entry, which means undo and redo both fall out naturally.
//!
//! Run with: `cargo run -p steel_core --example revert`

use serde_json::json;
use steel_core::{ChangeEntry, Core, Result};

mod common;

#[tokio::main]
async fn main() -> Result<()> {
    let setup = common::setup().await?;
    let core = &setup.core;
    let ns = common::unique_ns("doc");
    let ns = ns.as_str();
    let ctx = json!({ "actor": "editor" });

    core.set(ns, "title", &json!("Draft"), ctx.clone()).await?;
    core.set(ns, "title", &json!("Final"), ctx.clone()).await?;
    println!("after edits: {:?}", title(core, ns).await?); // "Final"

    // Revert the second change ("Draft" -> "Final"). Pass the change's relative key.
    let log = changes(core, ns, "title").await?;
    core.revert(ns, &log[1].0, ctx.clone()).await?;
    println!("after revert: {:?}", title(core, ns).await?); // "Draft"

    // The revert is itself a tracked change — revert *it* to redo.
    let log = changes(core, ns, "title").await?;
    core.revert(ns, &log[2].0, ctx).await?;
    println!("after redo:   {:?}", title(core, ns).await?); // "Final"

    Ok(())
}

async fn title(core: &Core, ns: &str) -> Result<Option<String>> {
    core.get(ns, "title").await
}

/// Change entries for `key`, sorted in commit order.
async fn changes(core: &Core, ns: &str, key: &str) -> Result<Vec<(String, ChangeEntry)>> {
    let mut v: Vec<(String, ChangeEntry)> =
        core.get_by_prefix(ns, &format!("_change:{key}:"), "$").await?;
    v.sort_by_key(|(k, _)| k.clone());
    Ok(v)
}
