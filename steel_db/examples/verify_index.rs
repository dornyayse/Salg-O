//! Proves the index answers exactly what a scan of the keyspace answers.
//!
//! Run against a real database before trusting the index on it. Read-only apart from the
//! index a listing builds for a namespace that has none.
use std::collections::BTreeSet;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::var("STEEL_REDIS_URL").unwrap_or("redis://127.0.0.1:6379".into());
    let db = steel_db::Database::connect(&url).await?;
    let client = redis::Client::open(url.as_str())?;
    let mut conn = client.get_multiplexed_async_connection().await?;

    // Every namespace in the database, from its hash tag.
    let mut namespaces: BTreeSet<String> = BTreeSet::new();
    {
        use redis::AsyncCommands;
        let mut iter = conn.scan_match::<_, String>("*").await?;
        while let Some(key) = iter.next_item().await {
            let key = key?;
            if let Some(close) = key.find('}') {
                if key.starts_with('{') {
                    namespaces.insert(key[..=close].to_owned());
                }
            }
        }
    }

    let mut checked = 0;
    let mut mismatched = 0;
    for ns in &namespaces {
        let prefix = format!("{ns}:");

        // What a scan of the keyspace says, which is the truth.
        let mut truth: BTreeSet<String> = BTreeSet::new();
        {
            use redis::AsyncCommands;
            let mut iter = conn.scan_match::<_, String>(format!("{prefix}*")).await?;
            while let Some(key) = iter.next_item().await {
                let key = key?;
                if !key.ends_with("__keys") {
                    truth.insert(key);
                }
            }
        }

        // What the listing says, which is what the index believes.
        let listed: BTreeSet<String> = db
            .range::<serde_json::Value>(steel_db::Range::new(&prefix))
            .await?
            .into_iter()
            .map(|(k, _)| k)
            .collect();

        checked += 1;
        if listed != truth {
            mismatched += 1;
            let missing: Vec<&String> = truth.difference(&listed).take(3).collect();
            let extra: Vec<&String> = listed.difference(&truth).take(3).collect();
            println!("MISMATCH {ns}: {} listed vs {} real", listed.len(), truth.len());
            if !missing.is_empty() {
                println!("   missing from the listing: {missing:?}");
            }
            if !extra.is_empty() {
                println!("   listed but not there: {extra:?}");
            }
        }
    }

    println!("{checked} namespaces checked, {mismatched} mismatched");
    if mismatched > 0 {
        std::process::exit(1);
    }
    Ok(())
}
