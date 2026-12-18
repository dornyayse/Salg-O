//! What a prefix listing costs, against a live Redis holding real data.
//!
//! Run with `--features redis --no-default-features`. `STEEL_REDIS_URL` points it somewhere
//! other than localhost. It only reads.
use std::time::Instant;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::var("STEEL_REDIS_URL").unwrap_or("redis://127.0.0.1:6379".into());
    let db = steel_db::Database::connect(&url).await?;

    let prefixes: Vec<String> = std::env::args().skip(1).collect();
    if prefixes.is_empty() {
        eprintln!("usage: prefix_bench '{{namespace}}:' ...");
        return Ok(());
    }

    for prefix in &prefixes {
        // Documents only: the change log shares the namespace prefix, and no listing of the
        // data wants it.
        let log = format!("{prefix}_change:");
        let mut ms = 0;
        let mut rows = 0;
        for _ in 0..3 {
            let at = Instant::now();
            let found = db
                .range::<serde_json::Value>(steel_db::Range::new(prefix).without(&log))
                .await?;
            ms = at.elapsed().as_millis();
            rows = found.len();
        }
        println!("{ms:>6} ms  {rows:>5} docs  {prefix}");
    }
    Ok(())
}
