//! The loop a machine runs while another machine is running the event.
//!
//! The mirror image of [`crate::master_agent`]. One steel_app holds the claim and is the
//! single writer; every other one is a follower, and this is what it does: copy the
//! master's changes into its own database so its screens are current, and hand its own
//! changes to the master so they become real.
//!
//! # Copying
//!
//! A follower keeps a cursor — the session it is on and the last position it stored — and
//! asks the master for everything after it. Three things can happen:
//!
//! * entries come back, and it applies and acknowledges them;
//! * the master says `reset`, because the race has moved to another machine or the
//!   entries it wants have been pruned, and it takes a snapshot and carries on from there;
//! * the master cannot be reached, and it keeps what it has. A follower with a stale copy
//!   is a screen showing an old result; a follower that panicked and dropped its copy is
//!   a screen showing nothing.
//!
//! The cursor is stored, so a machine that restarts mid-race resumes rather than pulling
//! the whole event again.
//!
//! # Sending its own changes
//!
//! A follower's own writes are refused by its local server — the master is the only
//! writer — and become *intents* in its local queue. The relay is the outbox: each tick
//! it hands the pending ones to the master, over the venue network if it can reach it
//! and through the cloud queue if it cannot. Both carry the same client-generated id, so
//! a change that goes out twice is still one change.
//!
//! # Acknowledgement in both directions
//!
//! The follower acknowledges what it stored, so the master knows who is current and what
//! it may prune. And when a replicated entry arrives carrying the id of an intent this
//! machine submitted, that intent is resolved locally as applied — so the person who
//! entered a competitor here learns it landed from the copy arriving back, without
//! polling anything.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::audit::Actor;
use crate::change_queue::{ChangeIntent, IntentOutcome, IntentStatus};
use crate::event::Event;
use crate::replication::{LogEntry, LogPage, LogPosition, ReplicatedOp};
use crate::services::Services;

/// Suffix appended to an event's slug to form the namespace holding this machine's
/// cursor.
pub const FOLLOW_SUFFIX: &str = "follow";

/// The one document key inside it. One machine, one cursor per event.
const CURSOR_KEY: &str = "cursor";

/// The namespace holding this machine's follow state for an event.
pub fn follow_namespace(event_slug: &str) -> String {
    format!("{event_slug}:{FOLLOW_SUFFIX}")
}

/// Everything the master holds, as a follower receives it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub session_id: String,
    pub epoch: u64,
    pub position: LogPosition,
    pub documents: Vec<SnapshotDoc>,
    #[serde(default)]
    pub readouts: Vec<crate::readout::SiReadout>,
}

/// One document in a snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotDoc {
    pub plugin_id: String,
    pub collection: String,
    pub doc_id: String,
    pub doc: serde_json::Value,
}

/// What a follower needs from whoever it is following.
///
/// Four calls. The first three only the master can answer; the fourth — handing over a
/// change — is answered by the master *and* by the cloud, which is what makes the
/// fallback possible at all.
#[allow(async_fn_in_trait)]
pub trait MasterApi {
    /// Everything the master holds, and the position it is current as of.
    async fn snapshot(&self, event_id: &str) -> Result<Snapshot>;
    /// Entries after a cursor. `None` asks from the beginning of the current session.
    async fn log(&self, event_id: &str, cursor: Option<&LogPosition>) -> Result<LogPage>;
    /// Say what has been stored.
    async fn ack(&self, event_id: &str, position: &LogPosition) -> Result<()>;
    /// Hand over one change. Returns what the receiving end made of it: applied, when it
    /// was the master, or pending, when it was the cloud queue.
    async fn submit(&self, event_id: &str, intent: &ChangeIntent) -> Result<ChangeIntent>;
}

/// This machine, as the master's follower roll records it.
#[derive(Debug, Clone)]
pub struct FollowerIdentity {
    /// Stable across restarts, so a machine that reboots is the same follower and its
    /// acknowledged position still counts.
    pub client_id: String,
    pub client_name: String,
}

/// What one pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FollowReport {
    /// Entries applied from the log.
    pub copied: usize,
    /// The whole state was taken again, because the cursor was no good.
    pub snapshotted: bool,
    /// Changes still to come, as the master counted them.
    pub behind: u64,
    /// Local intents handed to the master or the cloud this tick.
    pub relayed: usize,
    /// Local intents the master had already dealt with, resolved here as a result.
    pub resolved: usize,
    /// Where this machine's copy now stands.
    pub position: Option<LogPosition>,
    /// The master could not be reached, so nothing was copied. Not an error: a follower
    /// keeps what it has and tries again.
    pub unreachable: Option<String>,
}

/// Copies one event from the machine running it.
pub struct FollowerAgent<M: MasterApi> {
    master: M,
    identity: FollowerIdentity,
    cursor: Option<LogPosition>,
    /// Whether the stored cursor has been read yet. A follower that has genuinely stored
    /// nothing and one that has not looked are different states, and treating the second
    /// as the first would re-copy the whole race after every restart.
    loaded: bool,
}

impl<M: MasterApi> FollowerAgent<M> {
    pub fn new(master: M, identity: FollowerIdentity) -> Self {
        Self { master, identity, cursor: None, loaded: false }
    }

    /// Where this machine's copy stands.
    pub fn cursor(&self) -> Option<&LogPosition> {
        self.cursor.as_ref()
    }

    /// One pass: relay what this machine wants changed, then copy what has changed.
    ///
    /// Relaying first, deliberately. A change made here and handed over in the same tick
    /// can come back in that tick's own pull, so the operator sees their entry appear
    /// once rather than after a further round of polling.
    #[tracing::instrument(
        level = "debug",
        name = "follow_tick",
        skip_all,
        fields(event = %event.slug, client = %self.identity.client_id)
    )]
    pub async fn tick(&mut self, services: &Services, event: &Event) -> Result<FollowReport> {
        let mut report = FollowReport::default();
        self.load_cursor(services, event).await?;

        match self.relay(services, event).await {
            Ok((relayed, resolved)) => {
                report.relayed = relayed;
                report.resolved = resolved;
            }
            // Nothing to hand over is normal; not being able to hand it over is what the
            // queue is for. Either way the copy is still worth refreshing.
            Err(e) => report.unreachable = Some(format!("{e:#}")),
        }

        let page = match self.master.log(&event.id, self.cursor.as_ref()).await {
            Ok(page) => page,
            Err(e) => {
                report.unreachable = Some(format!("{e:#}"));
                report.position = self.cursor.clone();
                return Ok(report);
            }
        };

        if page.reset {
            // Worth an `info`: it means this machine threw its copy away and took the
            // whole thing again, which is either a first run or a change of master, and
            // both are things somebody reading the log later will want to place in time.
            tracing::info!(
                event = %event.slug,
                session = %page.session_id,
                had = ?self.cursor,
                "cursor is no good, taking a snapshot"
            );
            let position = self.take_snapshot(services, event).await?;
            report.snapshotted = true;
            report.position = Some(position);
            report.behind = 0;
            return Ok(report);
        }

        for entry in &page.entries {
            self.apply_entry(services, event, entry).await?;
            report.copied += 1;
        }
        if report.copied > 0 {
            tracing::debug!(
                event = %event.slug,
                copied = report.copied,
                behind = page.last_seq.saturating_sub(page.through_seq),
                "copied changes from the master"
            );
        }

        let position = LogPosition {
            session_id: page.session_id.clone(),
            // The page's own high-water mark rather than its last entry: entries this
            // machine was not allowed to read are dropped on the way out, and counting
            // what arrived would leave the cursor stuck below them forever.
            seq: page.through_seq.max(self.cursor.as_ref().map(|c| c.seq).unwrap_or(0)),
        };
        self.store_cursor(services, event, &position).await?;
        self.master.ack(&event.id, &position).await?;

        report.behind = page.last_seq.saturating_sub(position.seq);
        report.position = Some(position);
        Ok(report)
    }

    /// Replaces this machine's copy with everything the master holds.
    async fn take_snapshot(&mut self, services: &Services, event: &Event) -> Result<LogPosition> {
        let snapshot = self.master.snapshot(&event.id).await.context("taking a snapshot")?;

        for doc in &snapshot.documents {
            let ns = crate::format_host::data_namespace(
                &event.slug,
                &doc.plugin_id,
                &doc.collection,
            );
            services
                .events
                .core()
                .set(
                    &ns,
                    &doc.doc_id,
                    &doc.doc,
                    Actor::system().context_with(
                        "follow_snapshot",
                        serde_json::json!({ "plugin": doc.plugin_id, "collection": doc.collection }),
                    ),
                )
                .await?;
        }
        let collections: std::collections::BTreeSet<(&str, &str)> =
            snapshot.documents.iter().map(|d| (d.plugin_id.as_str(), d.collection.as_str())).collect();
        for (pid, collection) in collections {
            crate::event_days::touched(services, event, pid, collection).await;
        }
        for readout in &snapshot.readouts {
            if services.readouts.get(&event.slug, &readout.id).await?.is_none() {
                services.readouts.create(&event.slug, readout.clone(), &Actor::system()).await?;
            }
        }

        self.store_cursor(services, event, &snapshot.position).await?;
        self.master.ack(&event.id, &snapshot.position).await?;
        Ok(snapshot.position)
    }

    /// Applies one replicated change to this machine's database.
    ///
    /// Straight to storage, not through the plugin write path — for the same reason the
    /// cloud does it that way: the master has already run the plugin's `validate`, and
    /// running it again here would let a follower with a different version of the plugin
    /// disagree with the machine that actually holds the event. A follower's copy is a
    /// copy, not a second opinion.
    async fn apply_entry(
        &self,
        services: &Services,
        event: &Event,
        entry: &LogEntry,
    ) -> Result<()> {
        match &entry.op {
            ReplicatedOp::DocWrite { plugin_id, collection, doc_id, doc } => {
                let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
                services
                    .events
                    .core()
                    .set(
                        &ns,
                        doc_id,
                        doc,
                        Actor::system().context_with(
                            "follow_apply",
                            serde_json::json!({ "plugin": plugin_id, "collection": collection }),
                        ),
                    )
                    .await?;
                crate::event_days::touched(services, event, plugin_id, collection).await;
            }
            ReplicatedOp::DocDelete { plugin_id, collection, doc_id } => {
                let ns = crate::format_host::data_namespace(&event.slug, plugin_id, collection);
                services
                    .events
                    .core()
                    .delete(
                        &ns,
                        doc_id,
                        Actor::system().context_with(
                            "follow_apply_delete",
                            serde_json::json!({ "plugin": plugin_id, "collection": collection }),
                        ),
                    )
                    .await?;
                crate::event_days::touched(services, event, plugin_id, collection).await;
            }
            ReplicatedOp::ReadoutDelete { readout_id } => {
                if services.readouts.get(&event.slug, readout_id).await?.is_some() {
                    services.readouts.delete(&event.slug, readout_id, &Actor::system()).await?;
                }
            }
            ReplicatedOp::Readout { readout } => {
                match services.readouts.get(&event.slug, &readout.id).await? {
                    None => {
                        services
                            .readouts
                            .create(&event.slug, readout.clone(), &Actor::system())
                            .await?;
                    }
                    // Held already: what the desk said about it since travels
                    // (`carry_answers` — whose run, which round, whether it counts).
                    Some(held) => {
                        services.readouts.carry_answers(&event.slug, &held, readout, &Actor::system()).await?;
                    }
                }
            }
        }

        // The change arriving back *is* the acknowledgement, for whoever asked for it
        // here: the master applied it, and here is the proof, in the copy. A change that
        // was in dispute counts too — somebody settled it in this machine's favour, and
        // the receipt should stop saying it is waiting.
        if let Some(intent_id) = &entry.intent_id
            && services
                .queue
                .get(&event.slug, intent_id)
                .await?
                .is_some_and(|i| i.is_pending() || i.status.needs_a_decision())
        {
            services
                .queue
                .resolve(
                    &event.slug,
                    &IntentOutcome {
                        id: intent_id.clone(),
                        status: IntentStatus::Applied,
                        result: None,
                        error: None,
                        position: Some(entry.position()),
                        conflict: None,
                        decision: None,
                    },
                    entry.epoch,
                    &Actor::system(),
                )
                .await?;
        }
        Ok(())
    }

    /// Hands this machine's pending changes to whoever will take them.
    ///
    /// Returns how many were handed over and how many came back already dealt with. An
    /// intent the master applied on the spot is resolved here immediately; one the cloud
    /// merely accepted stays pending, which is the truth — it has not been applied by
    /// anybody yet.
    async fn relay(&self, services: &Services, event: &Event) -> Result<(usize, usize)> {
        let pending = services.queue.pending(&event.slug).await?;
        let mut relayed = 0;
        let mut resolved = 0;
        for intent in pending {
            let answer = self.master.submit(&event.id, &intent).await?;
            relayed += 1;
            if answer.status != IntentStatus::Pending {
                services
                    .queue
                    .resolve(
                        &event.slug,
                        &IntentOutcome {
                            id: answer.id.clone(),
                            status: answer.status,
                            result: answer.result.clone(),
                            error: answer.error.clone(),
                            position: answer.applied_position.clone(),
                            conflict: answer.conflict.clone(),
                            decision: answer.decision.clone(),
                        },
                        answer.applied_epoch.unwrap_or_default(),
                        &Actor::system(),
                    )
                    .await?;
                resolved += 1;
            }
        }
        Ok((relayed, resolved))
    }

    async fn load_cursor(&mut self, services: &Services, event: &Event) -> Result<()> {
        if self.loaded {
            return Ok(());
        }
        self.cursor = services
            .events
            .core()
            .get::<LogPosition>(&follow_namespace(&event.slug), CURSOR_KEY)
            .await?;
        self.loaded = true;
        Ok(())
    }

    /// Stores the cursor *before* it is acknowledged to the master.
    ///
    /// The order matters: a crash between the two means the master re-sends entries this
    /// machine already has, which costs a little work and nothing else. The reverse order
    /// would have the master believe entries were stored that this machine never wrote
    /// down, and prune them — which is data loss, and undetectable.
    async fn store_cursor(
        &mut self,
        services: &Services,
        event: &Event,
        position: &LogPosition,
    ) -> Result<()> {
        // Untracked: this moves several times a minute for the length of the race and is
        // this machine's own bookkeeping, not part of what happened to the event.
        services
            .events
            .core()
            .set_untracked(&follow_namespace(&event.slug), CURSOR_KEY, position)
            .await?;
        self.cursor = Some(position.clone());
        Ok(())
    }
}

// ---- the real master ------------------------------------------------------------

/// [`MasterApi`] over HTTP, against a list of hosts tried in order.
///
/// The list is the whole point: the master's own address on the venue network first, the
/// cloud second. A change made at the finish should not have to travel to another
/// continent and back, and when the venue's internet is the thing that failed it must not
/// have to travel at all — but when it is the *master* that cannot be reached, the cloud
/// queue is right there and the master will collect it.
///
/// Only [`submit`](MasterApi::submit) really falls back: the cloud has no log to serve
/// and answers the other three with a 409 naming the machine that does.
pub struct HttpMaster {
    endpoints: Vec<String>,
    identity: FollowerIdentity,
    token: Box<dyn Fn() -> Option<String> + Send + Sync>,
    /// This machine's venue pass and the cloud's address: sent in place of a lapsed account
    /// token to every endpoint but the cloud, which would not know it (`venue_pass.rs`).
    pass: Option<(String, Box<dyn Fn() -> Option<String> + Send + Sync>)>,
}

impl HttpMaster {
    /// `endpoints` in the order they should be tried — the master's LAN url, then the
    /// cloud. Empty or blank entries are dropped, so a lease with no `lan_url` simply
    /// leaves the cloud.
    pub fn new(
        endpoints: impl IntoIterator<Item = String>,
        identity: FollowerIdentity,
        token: impl Fn() -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            endpoints: endpoints
                .into_iter()
                .map(|e| e.trim_end_matches('/').to_owned())
                .filter(|e| !e.is_empty())
                .collect(),
            identity,
            token: Box::new(token),
            pass: None,
        }
    }

    /// Sends `pass` in place of a lapsed account token to every endpoint but `cloud_url`.
    pub fn with_venue_pass(
        mut self,
        cloud_url: impl Into<String>,
        pass: impl Fn() -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.pass = Some((cloud_url.into().trim_end_matches('/').to_owned(), Box::new(pass)));
        self
    }

    fn request(&self, base: &str, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let builder = crate::http_client::client().request(method, format!("{base}{path}"));
        // The operator's account while it lasts, so the master records who made a change; the
        // pass once it lapses, which with no uplink is within the hour.
        let account = (self.token)();
        let lapsed = account
            .as_deref()
            .is_none_or(|t| crate::credential::expires_within(t, chrono::Duration::seconds(30)));
        let pass = self
            .pass
            .as_ref()
            .filter(|(cloud, _)| lapsed && cloud != base)
            .and_then(|(_, pass)| pass());
        match pass.or(account) {
            Some(t) => builder.bearer_auth(t),
            None => builder,
        }
    }

    /// The first endpoint that answers, or the last endpoint's complaint.
    async fn any<T, F, Fut>(&self, what: &str, call: F) -> Result<T>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut last = None;
        for base in &self.endpoints {
            match call(base.clone()).await {
                Ok(value) => return Ok(value),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("{what}: nowhere to send it")))
    }
}

/// Percent-encodes one query value.
///
/// Written out rather than pulled in: the only values that go in a query here are a
/// machine's id, its name and a session id, and a dependency for three fields is a
/// dependency to keep up to date for the life of the project.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Turns a non-success response into an error carrying the server's own words.
async fn ok_or_message(response: reqwest::Response, what: &str) -> Result<reqwest::Response> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    anyhow::bail!("{what} failed ({status}): {body}")
}

impl MasterApi for HttpMaster {
    async fn snapshot(&self, event_id: &str) -> Result<Snapshot> {
        self.any("taking a snapshot", |base| async move {
            let res = self
                .request(&base, reqwest::Method::GET, &format!("/api/events/{event_id}/master/snapshot"))
                .send()
                .await?;
            Ok(ok_or_message(res, "taking a snapshot").await?.json().await?)
        })
        .await
    }

    async fn log(&self, event_id: &str, cursor: Option<&LogPosition>) -> Result<LogPage> {
        self.any("reading the log", |base| async move {
            let mut query = format!(
                "client_id={}&client_name={}",
                encode(&self.identity.client_id),
                encode(&self.identity.client_name),
            );
            if let Some(cursor) = cursor {
                query.push_str(&format!(
                    "&session_id={}&after_seq={}",
                    encode(&cursor.session_id),
                    cursor.seq,
                ));
            }
            let res = self
                .request(
                    &base,
                    reqwest::Method::GET,
                    &format!("/api/events/{event_id}/master/log?{query}"),
                )
                .send()
                .await?;
            Ok(ok_or_message(res, "reading the log").await?.json().await?)
        })
        .await
    }

    async fn ack(&self, event_id: &str, position: &LogPosition) -> Result<()> {
        self.any("acknowledging", |base| async move {
            let res = self
                .request(&base, reqwest::Method::POST, &format!("/api/events/{event_id}/master/ack"))
                .json(&serde_json::json!({
                    "client_id": self.identity.client_id,
                    "client_name": self.identity.client_name,
                    "session_id": position.session_id,
                    "seq": position.seq,
                }))
                .send()
                .await?;
            ok_or_message(res, "acknowledging").await?;
            Ok(())
        })
        .await
    }

    async fn submit(&self, event_id: &str, intent: &ChangeIntent) -> Result<ChangeIntent> {
        self.any("handing over a change", |base| async move {
            let mut body = serde_json::to_value(&intent.op)?;
            body["id"] = serde_json::Value::String(intent.id.clone());
            let res = self
                .request(&base, reqwest::Method::POST, &format!("/api/events/{event_id}/queue"))
                .json(&body)
                .send()
                .await?;
            Ok(ok_or_message(res, "handing over a change").await?.json().await?)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::EVENTS_PATH;
    use crate::master_agent::{AgentIdentity, MasterAgent};
    use crate::master_http::tests::{borrow, claim_body, req, ready_event, services_named};
    use crate::EVENTS_NAMESPACE;
    
    use axum::http::StatusCode;
    use serde_json::json;
    use std::sync::Arc;

    /// A JWT-shaped string whose `exp` is `seconds` away, unsigned: only its holder reads it.
    fn account_token_expiring_in(seconds: i64) -> String {
        use base64::Engine;
        let exp = (chrono::Utc::now() + chrono::Duration::seconds(seconds)).timestamp();
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&json!({ "sub": "alice", "exp": exp })).unwrap());
        format!("header.{payload}.signature")
    }

    fn bearer_sent(api: &HttpMaster, base: &str) -> Option<String> {
        let request = api.request(base, reqwest::Method::GET, "/api/version").build().unwrap();
        request.headers().get("authorization").map(|v| v.to_str().unwrap().trim_start_matches("Bearer ").to_owned())
    }

    #[test]
    fn the_pass_stands_in_for_a_lapsed_account_but_never_goes_to_the_cloud() {
        let identity = FollowerIdentity { client_id: "b".into(), client_name: "b".into() };
        let lan = "http://192.168.1.9:1421";
        let cloud = "https://steel.example";

        let fresh = account_token_expiring_in(1800);
        let account = fresh.clone();
        let api = HttpMaster::new([lan.to_owned(), cloud.to_owned()], identity.clone(), move || Some(account.clone()))
            .with_venue_pass(cloud, || Some("steelvenue_pass".to_owned()));
        assert_eq!(bearer_sent(&api, lan), Some(fresh), "the account while it lasts, so the master knows who");

        let lapsed = account_token_expiring_in(-60);
        let account = lapsed.clone();
        let api = HttpMaster::new([lan.to_owned(), cloud.to_owned()], identity, move || Some(account.clone()))
            .with_venue_pass(cloud, || Some("steelvenue_pass".to_owned()));
        assert_eq!(bearer_sent(&api, lan).as_deref(), Some("steelvenue_pass"));
        assert_eq!(bearer_sent(&api, cloud), Some(lapsed), "the cloud never sees the pass");
    }

    /// [`MasterApi`] against a real master router in this process.
    ///
    /// The same trick [`crate::master_agent`]'s tests use, for the same reason: what is
    /// under test is a conversation between two machines, and a hand-written fake of one
    /// side would keep agreeing with the other after the real one had changed.
    struct RouterMaster {
        master: Arc<Services>,
        /// A second host to fall back to, standing in for the cloud.
        fallback: Option<Arc<Services>>,
        uid: String,
        identity: FollowerIdentity,
    }

    impl RouterMaster {
        async fn call<T: serde::de::DeserializeOwned>(
            &self,
            services: &Arc<Services>,
            method: &str,
            uri: &str,
            body: Option<serde_json::Value>,
            what: &str,
        ) -> Result<T> {
            let (status, value) = req(services, method, uri, Some(&self.uid), body).await;
            if !status.is_success() {
                anyhow::bail!("{what} failed ({status}): {value}");
            }
            Ok(serde_json::from_value(value)?)
        }
    }

    impl MasterApi for RouterMaster {
        async fn snapshot(&self, event_id: &str) -> Result<Snapshot> {
            self.call(
                &self.master,
                "GET",
                &format!("{EVENTS_PATH}/{event_id}/master/snapshot"),
                None,
                "taking a snapshot",
            )
            .await
        }

        async fn log(&self, event_id: &str, cursor: Option<&LogPosition>) -> Result<LogPage> {
            let mut uri = format!(
                "{EVENTS_PATH}/{event_id}/master/log?client_id={}&client_name={}",
                encode(&self.identity.client_id),
                encode(&self.identity.client_name),
            );
            if let Some(cursor) = cursor {
                uri.push_str(&format!("&session_id={}&after_seq={}", cursor.session_id, cursor.seq));
            }
            self.call(&self.master, "GET", &uri, None, "reading the log").await
        }

        async fn ack(&self, event_id: &str, position: &LogPosition) -> Result<()> {
            let _: serde_json::Value = self
                .call(
                    &self.master,
                    "POST",
                    &format!("{EVENTS_PATH}/{event_id}/master/ack"),
                    Some(json!({
                        "client_id": self.identity.client_id,
                        "client_name": self.identity.client_name,
                        "session_id": position.session_id,
                        "seq": position.seq,
                    })),
                    "acknowledging",
                )
                .await?;
            Ok(())
        }

        async fn submit(&self, event_id: &str, intent: &ChangeIntent) -> Result<ChangeIntent> {
            let mut body = serde_json::to_value(&intent.op)?;
            body["id"] = serde_json::Value::String(intent.id.clone());
            let uri = format!("{EVENTS_PATH}/{event_id}/queue");
            match self
                .call(&self.master, "POST", &uri, Some(body.clone()), "handing over a change")
                .await
            {
                Ok(intent) => Ok(intent),
                Err(e) => match &self.fallback {
                    Some(cloud) => {
                        self.call(cloud, "POST", &uri, Some(body), "handing over a change").await
                    }
                    None => Err(e),
                },
            }
        }
    }

    fn identity(client: &str) -> FollowerIdentity {
        FollowerIdentity {
            client_id: client.to_owned(),
            client_name: format!("{client} at the start"),
        }
    }

    /// A machine with the event's record in place, which is what syncing down from the cloud
    /// would have left behind. The format needs no placing: it is in the binary.
    async fn machine(instance: &str, event: &Event) -> (Arc<Services>, tempfile::TempDir) {
        let (services, dir) = services_named(instance);
        services
            .events
            .core()
            .set(EVENTS_NAMESPACE, &event.id, event, Actor::system().context("test_seed"))
            .await
            .unwrap();
        (services, dir)
    }

    /// A master holding the event with one category in it, plus that event's record.
    async fn master_running(instance: &str) -> (Arc<Services>, Event, String, tempfile::TempDir) {
        let (services, dir) = services_named(instance);
        let eid = ready_event(&services).await;
        let (status, _) = borrow(&services, &format!("{EVENTS_PATH}/{eid}/master"), "alice", claim_body(instance)).await;
        assert_eq!(status, StatusCode::OK);

        let (status, category) = req(
            &services,
            "POST",
            &format!("{EVENTS_PATH}/{eid}/plugins/multiday/data/categories"),
            Some("alice"),
            Some(json!({ "name": "M21" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let event = services.events.get(&eid).await.unwrap().unwrap();
        (services, event, category["id"].as_str().unwrap().to_owned(), dir)
    }

    async fn docs(services: &Arc<Services>, event: &Event, collection: &str) -> Vec<serde_json::Value> {
        let ns = crate::format_host::data_namespace(&event.slug, "multiday", collection);
        services
            .events
            .core()
            .get_by_prefix::<serde_json::Value>(&ns, "", "$")
            .await
            .unwrap()
            .into_iter()
            .map(|(_, v)| v)
            .collect()
    }

    #[tokio::test]
    async fn a_follower_takes_a_snapshot_then_keeps_up_from_the_log() {
        let (master, event, cat, _md) = master_running("laptop-a").await;
        let (follower_services, _fd) = machine("laptop-b", &event).await;

        let mut agent = FollowerAgent::new(
            RouterMaster {
                master: master.clone(),
                fallback: None,
                uid: "alice".to_owned(),
                identity: identity("laptop-b"),
            },
            identity("laptop-b"),
        );

        // Nothing copied yet, so its first cursor is empty and the master says start again.
        let first = agent.tick(&follower_services, &event).await.unwrap();
        assert!(first.snapshotted);
        assert_eq!(docs(&follower_services, &event, "categories").await.len(), 1);

        // A change made on the master afterwards arrives as an entry, not another
        // snapshot: that is the whole point of the cursor.
        req(
            &master,
            "POST",
            &format!("{EVENTS_PATH}/{}/plugins/multiday/data/competitors", event.id),
            Some("alice"),
            Some(json!({ "name": "Anna", "category_id": cat })),
        )
        .await;

        let second = agent.tick(&follower_services, &event).await.unwrap();
        assert!(!second.snapshotted);
        assert_eq!(second.copied, 1);
        assert_eq!(second.behind, 0);
        let competitors = docs(&follower_services, &event, "competitors").await;
        assert_eq!(competitors.len(), 1);
        assert_eq!(competitors[0]["name"], "Anna");

        // And the master knows this machine is current, so it may prune what it has sent.
        let roll = master.followers.roll(&event.slug).await.unwrap();
        assert_eq!(roll.apps.len(), 1);
        assert_eq!(roll.apps[0].client_id, "laptop-b");
        assert_eq!(roll.apps[0].behind(&second.position.unwrap().session_id, 2), 0);

        // A quiet tick copies nothing and does not resnapshot.
        let third = agent.tick(&follower_services, &event).await.unwrap();
        assert_eq!(third.copied, 0);
        assert!(!third.snapshotted);
    }

    #[tokio::test]
    async fn a_change_made_on_a_follower_reaches_the_master_and_comes_back_applied() {
        let (master, event, cat, _md) = master_running("laptop-a").await;
        let (follower_services, _fd) = machine("laptop-b", &event).await;

        // The follower's own interface tried to write, was refused, and left an intent in
        // its local queue — the outbox this relay exists to drain.
        follower_services
            .queue
            .submit(
                &event.slug,
                "i-local-1",
                crate::change_queue::IntentOp::PluginCreate {
                    plugin_id: "multiday".into(),
                    collection: "competitors".into(),
                    doc: json!({ "name": "Béla", "category_id": cat }),
                },
                "alice",
                &Actor::user("alice"),
            )
            .await
            .unwrap();

        let mut agent = FollowerAgent::new(
            RouterMaster {
                master: master.clone(),
                fallback: None,
                uid: "alice".to_owned(),
                identity: identity("laptop-b"),
            },
            identity("laptop-b"),
        );
        let report = agent.tick(&follower_services, &event).await.unwrap();
        assert_eq!(report.relayed, 1);
        // The master applied it on the spot, so the local receipt says so at once.
        assert_eq!(report.resolved, 1);

        let receipt = follower_services.queue.get(&event.slug, "i-local-1").await.unwrap().unwrap();
        assert_eq!(receipt.status, IntentStatus::Applied);
        assert!(receipt.applied_position.is_some(), "the receipt says where it landed");

        // It exists on the machine running the race...
        assert_eq!(docs(&master, &event, "competitors").await.len(), 1);
        // ...and the same tick's pull brought it back here, so the operator sees it.
        let mine = docs(&follower_services, &event, "competitors").await;
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0]["name"], "Béla");
    }

    #[tokio::test]
    async fn a_change_the_master_could_not_take_goes_through_the_cloud_and_is_owned_up_to() {
        // The master is unreachable from this follower — a different subnet, a firewall,
        // a laptop that is closed — but both can still reach the cloud.
        let (cloud, cd) = services_named("cloud");
        let eid = ready_event(&cloud).await;
        let event = cloud.events.get(&eid).await.unwrap().unwrap();
        let (master, _md) = machine("laptop-a", &event).await;
        let (follower_services, _fd) = machine("laptop-b", &event).await;

        let mut master_agent = MasterAgent::new(
            crate::master_agent::tests::RouterCloud {
                cloud: cloud.clone(),
                uid: "alice".to_owned(),
            },
            AgentIdentity {
                instance_id: "laptop-a".to_owned(),
                instance_name: "finish laptop".to_owned(),
                lan_url: None,
            },
        );
        master_agent.claim(&master, &event).await.unwrap();
        // Opened, because this test is about a change that could not reach the master
        // directly and went through the cloud instead — which a shut race does not allow.
        cloud
            .master
            .set_accepts_cloud_changes(&event.slug, true, &crate::Actor::system())
            .await
            .unwrap();

        follower_services
            .queue
            .submit(
                &event.slug,
                "i-remote-1",
                crate::change_queue::IntentOp::PluginCreate {
                    plugin_id: "multiday".into(),
                    collection: "categories".into(),
                    doc: json!({ "name": "W21" }),
                },
                "alice",
                &Actor::user("alice"),
            )
            .await
            .unwrap();

        // `master` is a machine that is *not* answering as the master here — it holds the
        // claim in the cloud but this follower cannot reach it — so every call to it
        // fails and the cloud takes the change.
        let mut agent = FollowerAgent::new(
            RouterMaster {
                master: unreachable_services(),
                fallback: Some(cloud.clone()),
                uid: "alice".to_owned(),
                identity: identity("laptop-b"),
            },
            identity("laptop-b"),
        );
        let report = agent.tick(&follower_services, &event).await.unwrap();
        assert_eq!(report.relayed, 1);
        // The cloud only queued it: nobody has applied it, and saying otherwise would be
        // a lie the operator would act on.
        assert_eq!(report.resolved, 0);
        assert!(report.unreachable.is_some(), "it could not copy from the master");

        // The master collects it on its next pass and it becomes real.
        let tick = master_agent.tick(&master, &event).await.unwrap();
        assert_eq!(tick.collected, 1);
        assert_eq!(tick.applied, 1);
        assert_eq!(docs(&master, &event, "categories").await.len(), 1);

        drop(cd);
    }

    /// A server that is not running the event, so every follow call to it is refused —
    /// which is what an unreachable master looks like from the other side.
    fn unreachable_services() -> Arc<Services> {
        let (services, dir) = services_named("nowhere");
        // The directory has to outlive the services; leaking it in a test is the price of
        // a stand-in for a machine that is not there.
        std::mem::forget(dir);
        services
    }
}
