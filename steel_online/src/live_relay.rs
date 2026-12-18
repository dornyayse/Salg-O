//! The cloud's relay for "this race just changed" (`steel_event::live`): Redis pub/sub.
//!
//! The cloud runs more than one copy of itself. A screen watching a race is connected to one
//! of them, and the card read it is waiting for may be written through another — so every
//! copy publishes the races its own writes changed, and every copy hands the others' on to its
//! own screens. One channel for the deployment; a notice is `{origin}|{slug}`, and a copy
//! ignores its own, which it has already delivered.
//!
//! Best effort, deliberately: a notice lost while Redis reconnects costs a screen a few
//! seconds — it still asks on a slow timer — and nothing here can fail a write.

use std::time::Duration;

use redis::AsyncCommands;
use tokio_stream::StreamExt;

const CHANNEL: &str = "steel:live";

/// Connects the relay, and keeps the subscription up for the life of the process.
pub async fn start(url: &str) -> anyhow::Result<()> {
    let client = redis::Client::open(url)?;
    // Reconnecting (`steel_db::redis_reconnecting`): a plain connection, once cut, would
    // quietly stop telling the other copies about this one's changes for the rest of its life.
    let mut publisher = steel_core::redis_reconnecting(url).await?;
    let origin = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    );

    let (tx, mut outgoing) = tokio::sync::mpsc::unbounded_channel::<String>();
    steel_event::live::set_relay(move |slug| {
        let _ = tx.send(slug.to_owned());
    });
    let from = origin.clone();
    tokio::spawn(async move {
        while let Some(slug) = outgoing.recv().await {
            let sent: redis::RedisResult<()> = publisher.publish(CHANNEL, format!("{from}|{slug}")).await;
            if let Err(e) = sent {
                tracing::debug!("could not publish a race change: {e}");
            }
        }
    });

    tokio::spawn(async move {
        loop {
            if let Err(e) = listen(&client, &origin).await {
                tracing::warn!("race-change relay dropped, reconnecting: {e}");
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
    Ok(())
}

async fn listen(client: &redis::Client, origin: &str) -> anyhow::Result<()> {
    let mut pubsub = client.get_async_pubsub().await?;
    pubsub.subscribe(CHANNEL).await?;
    let mut messages = pubsub.on_message();
    while let Some(message) = messages.next().await {
        let payload: String = message.get_payload()?;
        if let Some((from, slug)) = payload.split_once('|')
            && from != origin
        {
            steel_event::live::deliver(slug);
        }
    }
    Ok(())
}
