//! Three machines and one race, in one process.
//!
//! Every other test in this crate examines one server. This one puts a cloud, the laptop
//! at the finish and a second laptop at the start in the same test, each with **its own
//! database**, and drives them through the three states of `docs/RACE_DAY_SYNC.md` with
//! the real agents: the master claims through the actual cloud routes, collects the
//! actual queue, pushes through the actual sync route, and the second machine copies
//! through the actual log and snapshot routes.
//!
//! What that buys over the per-route tests: those prove each server answers correctly
//! when asked. These prove the *conversation* is right — that a change typed in one place
//! ends up in the other two, and that closing the race to the internet stops exactly the
//! people it is meant to stop and nobody else. A hand-written stub of either side would
//! keep agreeing with the other long after the real one had changed; nothing here is
//! stubbed but the network.
//!
//! The one thing not exercised is the wire: `RouterCloud` and [`VenueLink`] call routers
//! directly rather than over TCP, so this says nothing about reqwest, TLS or timeouts. It
//! says everything about who may write what, from where.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use serde_json::{json, Value};

use crate::audit::Actor;
use crate::change_queue::ChangeIntent;
use crate::event::Event;
use crate::follower_agent::{FollowerAgent, FollowerIdentity, MasterApi, Snapshot};
use crate::master_agent::tests::RouterCloud;
use crate::master_agent::{AgentIdentity, MasterAgent};
use crate::master_http::tests::{req, ready_event, services_named};
use crate::replication::{LogPage, LogPosition};
use crate::services::Services;
use crate::EVENTS_NAMESPACE;

/// A wire that is up, or cut.
pub(crate) fn reachable(yes: bool) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(yes))
}

/// A machine on the venue's network, as the second laptop's agent sees it.
///
/// `lan` is the switch this file is really about: false is a machine that is *somewhere
/// else* — at home, on a phone network, on the far side of a venue with no wifi bridge —
/// and every change it makes has to travel through the cloud. The submit path tries the
/// master first and falls back, which is what the frontend does per change.
pub(crate) struct VenueLink {
    pub(crate) master: Arc<Services>,
    pub(crate) cloud: Arc<Services>,
    /// Whether this machine can reach the master directly at all.
    ///
    /// Shared and flippable, rather than a plain `bool`, because a partition in
    /// [`tests_competition`](crate::tests_competition) happens *during* a race — the agent
    /// has already been built and handed to a follower, and the wire has to be cut and
    /// mended under it without rebuilding anything.
    pub(crate) lan: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether this machine can reach the cloud.
    ///
    /// Separate from `lan`, because they are separate failures and only one of them is
    /// what people mean by "the wifi is out". A machine off the *venue* network is usually
    /// still on the internet — somebody at home, a phone on mobile data — and its changes
    /// travel through the cloud, which is the design. A machine with neither is a laptop at
    /// a venue with no uplink, and it is the one that has to keep working with nothing.
    pub(crate) internet: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) uid: String,
    pub(crate) identity: FollowerIdentity,
}

impl VenueLink {
    async fn call<T: serde::de::DeserializeOwned>(
        &self,
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        body: Option<Value>,
        what: &str,
    ) -> Result<T> {
        let (status, value) = req(services, method, uri, Some(&self.uid), body).await;
        if !status.is_success() {
            anyhow::bail!("{what} failed ({status}): {value}");
        }
        Ok(serde_json::from_value(value)?)
    }

    fn on_the_venue_network(&self) -> Result<&Arc<Services>> {
        match self.lan.load(std::sync::atomic::Ordering::Relaxed) {
            true => Ok(&self.master),
            false => anyhow::bail!("no route to the machine running the race"),
        }
    }
}

impl MasterApi for VenueLink {
    async fn snapshot(&self, event_id: &str) -> Result<Snapshot> {
        let master = self.on_the_venue_network()?.clone();
        self.call(
            &master,
            "GET",
            &format!("/api/events/{event_id}/master/snapshot"),
            None,
            "taking a snapshot",
        )
        .await
    }

    async fn log(&self, event_id: &str, cursor: Option<&LogPosition>) -> Result<LogPage> {
        let master = self.on_the_venue_network()?.clone();
        let mut uri = format!(
            "/api/events/{event_id}/master/log?client_id={}&client_name={}",
            self.identity.client_id, self.identity.client_id,
        );
        if let Some(cursor) = cursor {
            uri.push_str(&format!("&session_id={}&after_seq={}", cursor.session_id, cursor.seq));
        }
        self.call(&master, "GET", &uri, None, "reading the log").await
    }

    async fn ack(&self, event_id: &str, position: &LogPosition) -> Result<()> {
        let master = self.on_the_venue_network()?.clone();
        let _: Value = self
            .call(
                &master,
                "POST",
                &format!("/api/events/{event_id}/master/ack"),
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

    /// The venue network first, the cloud after — the same order, and the same single id,
    /// the frontend uses for every change.
    async fn submit(&self, event_id: &str, intent: &ChangeIntent) -> Result<ChangeIntent> {
        let mut body = serde_json::to_value(&intent.op)?;
        body["id"] = Value::String(intent.id.clone());
        let uri = format!("/api/events/{event_id}/queue");
        if let Ok(master) = self.on_the_venue_network() {
            let master = master.clone();
            if let Ok(applied) =
                self.call(&master, "POST", &uri, Some(body.clone()), "handing over a change").await
            {
                return Ok(applied);
            }
        }
        if !self.internet.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("no route to the master and no internet either");
        }
        self.call(&self.cloud, "POST", &uri, Some(body), "queueing a change").await
    }
}

/// A machine with the format installed and the event's record in place — what joining
/// from the cloud leaves behind, done directly because what is under test is what happens
/// afterwards.
pub(crate) async fn machine(instance: &str, event: &Event) -> (Arc<Services>, tempfile::TempDir) {
    let (services, dir) = services_named(instance);
    services
        .events
        .core()
        .set(EVENTS_NAMESPACE, &event.id, event, Actor::system().context("test_seed"))
        .await
        .unwrap();
    (services, dir)
}

/// The cloud, the event on it, and the two laptops — none of them sharing a database.
struct Venue {
    cloud: Arc<Services>,
    /// The laptop at the finish, which will hold the race.
    finish: Arc<Services>,
    /// A second laptop, at the start.
    start: Arc<Services>,
    event: Event,
    _dirs: Vec<tempfile::TempDir>,
}

async fn venue() -> Venue {
    let (cloud, cloud_dir) = services_named("cloud");
    let eid = ready_event(&cloud).await;
    let event = cloud.events.get(&eid).await.unwrap().unwrap();
    let (finish, finish_dir) = machine("laptop-finish", &event).await;
    let (start, start_dir) = machine("laptop-start", &event).await;
    Venue { cloud, finish, start, event, _dirs: vec![cloud_dir, finish_dir, start_dir] }
}

fn agent(venue: &Venue) -> MasterAgent<RouterCloud> {
    MasterAgent::new(
        RouterCloud { cloud: venue.cloud.clone(), uid: "alice".to_owned() },
        AgentIdentity {
            instance_id: "laptop-finish".to_owned(),
            instance_name: "finish laptop".to_owned(),
            lan_url: Some("http://192.168.1.44:1421".to_owned()),
        },
    )
}

fn entry(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "kind": "plugin_create",
        "plugin_id": "multiday",
        "collection": "competitors",
        "doc": { "name": name, "category_id": "cat-1" },
    })
}

/// The competitors one machine holds in its own database, by name.
async fn names_on(services: &Arc<Services>, event: &Event) -> Vec<String> {
    let ns = crate::format_host::data_namespace(&event.slug, "multiday", "competitors");
    let mut names: Vec<String> = services
        .events
        .core()
        .get_by_prefix::<Value>(&ns, "", "$")
        .await
        .unwrap()
        .into_iter()
        .map(|(_, doc)| doc["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    names.sort();
    names
}

/// Submits a change to one server as a person would, and hands back what it said.
async fn submit(
    services: &Arc<Services>,
    event: &Event,
    uid: &str,
    body: Value,
) -> (StatusCode, Value) {
    req(services, "POST", &format!("/api/events/{}/queue", event.id), Some(uid), Some(body)).await
}

async fn set_cloud_changes(venue: &Venue, accepts: bool) -> (StatusCode, Value) {
    req(
        &venue.cloud,
        "POST",
        &format!("/api/events/{}/master/cloud_changes", venue.event.id),
        Some("alice"),
        Some(json!({ "accepts": accepts })),
    )
    .await
}

#[tokio::test]
async fn with_no_master_the_cloud_is_the_one_place_anything_is_written() {
    let venue = venue().await;

    let (status, _) = req(
        &venue.cloud,
        "POST",
        &format!("/api/events/{}/plugins/multiday/data/competitors", venue.event.id),
        Some("alice"),
        Some(json!({ "name": "Anna", "category_id": "cat-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "the cloud is the record");

    // Nobody is running it, so nobody is being routed anywhere.
    let (_, state) = req(
        &venue.cloud,
        "GET",
        &format!("/api/events/{}/master", venue.event.id),
        Some("alice"),
        None,
    )
    .await;
    assert!(state["master"].is_null());

    // And the laptops hold nothing of their own: an app with a connection writes to the
    // cloud, and an app without one has nothing to write into.
    assert!(names_on(&venue.finish, &venue.event).await.is_empty());
    assert!(names_on(&venue.start, &venue.event).await.is_empty());
}

#[tokio::test]
async fn a_claimed_race_takes_the_venue_directly_and_everyone_else_through_the_queue() {
    let venue = venue().await;
    let mut master = agent(&venue);
    assert_eq!(master.claim(&venue.finish, &venue.event).await.unwrap(), 1);
    // A fresh claim is shut to the internet, so this is state 2 by somebody's decision
    // rather than by default — see `master::accepts_by_default`. Saying it here is what
    // makes the rest of this test a description of the open race rather than of a default.
    assert_eq!(set_cloud_changes(&venue, true).await.0, StatusCode::OK);

    // Somebody at home. Their change is taken without waiting for the finish laptop, and
    // is not applied anywhere yet.
    let (status, queued) = submit(&venue.cloud, &venue.event, "alice", entry("i-home", "Bea")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "got {queued}");
    assert_eq!(queued["status"], "pending");

    // Somebody in the finish tent, whose browser is served by the finish laptop itself.
    let (status, applied) =
        submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Anna")).await;
    assert_eq!(status, StatusCode::OK, "got {applied}");
    assert_eq!(applied["status"], "applied", "no round trip through anywhere");

    // Writing straight to the cloud is refused, and says where to send it instead.
    let (status, refusal) = req(
        &venue.cloud,
        "POST",
        &format!("/api/events/{}/plugins/multiday/data/competitors", venue.event.id),
        Some("alice"),
        Some(json!({ "name": "Csilla", "category_id": "cat-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(refusal["queue_path"].as_str().unwrap().contains("queue"));

    // One pass: collect what the cloud is holding, apply it, push everything up.
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.collected, 1);
    assert_eq!(report.applied, 1);
    assert!(report.pushed >= 2, "both entries are mirrored up, got {}", report.pushed);

    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Anna", "Bea"]);
    assert_eq!(
        names_on(&venue.cloud, &venue.event).await,
        vec!["Anna", "Bea"],
        "what the person at home reads is what the race holds"
    );

    // The second laptop, on the venue's network, copies from the master directly.
    let mut start = FollowerAgent::new(
        VenueLink {
            master: venue.finish.clone(),
            cloud: venue.cloud.clone(),
            lan: crate::tests_race_day::reachable(true),
            internet: crate::tests_race_day::reachable(true),
            uid: "alice".to_owned(),
            identity: FollowerIdentity {
                client_id: "laptop-start".to_owned(),
                client_name: "start laptop".to_owned(),
            },
        },
        FollowerIdentity {
            client_id: "laptop-start".to_owned(),
            client_name: "start laptop".to_owned(),
        },
    );
    start.tick(&venue.start, &venue.event).await.unwrap();
    assert_eq!(
        names_on(&venue.start, &venue.event).await,
        vec!["Anna", "Bea"],
        "the machine at the start shows the same race"
    );
}

#[tokio::test]
async fn closing_the_race_stops_the_internet_and_leaves_the_venue_working() {
    let venue = venue().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();

    let (status, state) = set_cloud_changes(&venue, false).await;
    assert_eq!(status, StatusCode::OK, "got {state}");

    // A person at home: refused, told why, and nothing is recorded for the master to
    // collect later. A change that was refused must not appear in the race in an hour.
    let (status, refusal) =
        submit(&venue.cloud, &venue.event, "alice", entry("i-home", "Bea")).await;
    assert_eq!(status, StatusCode::CONFLICT, "got {refusal}");
    assert_eq!(refusal["offline_only"], true);

    // A second laptop that is *not* on the venue network is in the same position, even
    // though it is a steel_app: it falls back to the cloud, which refuses it.
    let away = VenueLink {
        master: venue.finish.clone(),
        cloud: venue.cloud.clone(),
        lan: crate::tests_race_day::reachable(false),
        internet: crate::tests_race_day::reachable(true),
        uid: "alice".to_owned(),
        identity: FollowerIdentity {
            client_id: "laptop-away".to_owned(),
            client_name: "away".to_owned(),
        },
    };
    let intent: ChangeIntent = serde_json::from_value(json!({
        "id": "i-away",
        "op": { "kind": "plugin_create", "plugin_id": "multiday", "collection": "competitors",
                "doc": { "name": "Dóra", "category_id": "cat-1" } },
        "submitted_by": "alice",
        "submitted_at": "2026-08-09T09:00:00Z",
        "status": "pending",
    }))
    .unwrap();
    assert!(
        away.submit(&venue.event.id, &intent).await.is_err(),
        "a machine off the venue network cannot get a change in either"
    );

    // The finish tent is untouched: this is the whole point of the setting.
    let (status, applied) =
        submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Anna")).await;
    assert_eq!(status, StatusCode::OK, "got {applied}");
    assert_eq!(applied["status"], "applied");

    // A machine on the venue network still copies from the master, and can still write to
    // it — closed to the internet is not closed to the room.
    let mut start = FollowerAgent::new(
        VenueLink {
            master: venue.finish.clone(),
            cloud: venue.cloud.clone(),
            lan: crate::tests_race_day::reachable(true),
            internet: crate::tests_race_day::reachable(true),
            uid: "alice".to_owned(),
            identity: FollowerIdentity {
                client_id: "laptop-start".to_owned(),
                client_name: "start laptop".to_owned(),
            },
        },
        FollowerIdentity {
            client_id: "laptop-start".to_owned(),
            client_name: "start laptop".to_owned(),
        },
    );
    start.tick(&venue.start, &venue.event).await.unwrap();
    assert_eq!(names_on(&venue.start, &venue.event).await, vec!["Anna"]);

    // And the cloud keeps being updated — a read-only mirror, not a dead one. Everyone
    // off the venue can still watch the race; they simply cannot change it.
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.collected, 0, "there is nothing queued to collect");
    assert!(report.pushed >= 1);
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"]);
    let (status, _) = req(
        &venue.cloud,
        "POST",
        &format!("/api/events/{}/plugins/multiday/data/competitors", venue.event.id),
        Some("alice"),
        Some(json!({ "name": "Csilla", "category_id": "cat-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "the mirror is not writable");

    // The master heartbeats every few seconds and says nothing about the setting. If a
    // beat reset it, the decision would last less than one tick — and this is the path a
    // real machine takes, not the route a test calls by hand.
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let (_, seen) = req(
        &venue.cloud,
        "GET",
        &format!("/api/events/{}/master", venue.event.id),
        Some("alice"),
        None,
    )
    .await;
    assert_eq!(seen["master"]["accepts_cloud_changes"], false, "the beat kept it");
    // The finish laptop's own copy of the lease agrees, which is what its own server
    // consults when somebody at the venue writes to it.
    let local = venue.finish.master.live(&venue.event.slug).await.unwrap().unwrap();
    assert!(!local.accepts_cloud_changes);
}

#[tokio::test]
async fn reopening_the_race_lets_the_waiting_world_back_in() {
    let venue = venue().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, false).await;

    let (status, _) = submit(&venue.cloud, &venue.event, "alice", entry("i-1", "Bea")).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The connection comes back, or the reason passes. One press, from anywhere.
    let (status, state) = set_cloud_changes(&venue, true).await;
    assert_eq!(status, StatusCode::OK, "got {state}");
    assert_eq!(state["master"]["accepts_cloud_changes"], true);

    let (status, queued) = submit(&venue.cloud, &venue.event, "alice", entry("i-2", "Bea")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "got {queued}");

    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.collected, 1);
    assert_eq!(report.applied, 1);
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Bea"]);

    // The change refused while the race was closed is *not* among them: it was never
    // recorded, so reopening does not quietly let it in afterwards.
    let (_, receipt) = req(
        &venue.cloud,
        "GET",
        &format!("/api/events/{}/queue/i-1", venue.event.id),
        Some("alice"),
        None,
    )
    .await;
    assert!(receipt["id"].is_null(), "got {receipt}");
}

// ---- changing hands ------------------------------------------------------------------
//
// `docs/BORROWING_MASTER.md`, *Changing hands*: while the race is being lent or given back,
// nobody writes directly — the borrower included — and changes wait in the queue.

use crate::master::LeasePhase;
use crate::master_agent::{ClaimOutcome, CloudApi, SyncAck, SyncPayload};
use crate::api::MasterState;
use crate::master::ClaimRequest;

/// The venue, with the cloud acting as steel_online: the record of a race nobody borrowed.
async fn venue_with_a_cloud() -> Venue {
    let (cloud, cloud_dir) = crate::master_http::tests::cloud_named("cloud");
    let eid = ready_event(&cloud).await;
    let event = cloud.events.get(&eid).await.unwrap().unwrap();
    let (finish, finish_dir) = machine("laptop-finish", &event).await;
    let (start, start_dir) = machine("laptop-start", &event).await;
    Venue { cloud, finish, start, event, _dirs: vec![cloud_dir, finish_dir, start_dir] }
}

/// A cloud whose export can be made to fail, for a borrow on a bad line.
struct FlakyCloud {
    inner: RouterCloud,
    export_works: Arc<std::sync::atomic::AtomicBool>,
}

impl CloudApi for FlakyCloud {
    async fn state(&self, event_id: &str) -> Result<MasterState> {
        self.inner.state(event_id).await
    }
    async fn claim(&self, event_id: &str, request: &ClaimRequest) -> Result<ClaimOutcome> {
        self.inner.claim(event_id, request).await
    }
    async fn pending(&self, event_id: &str, instance_id: &str, epoch: u64) -> Result<Vec<ChangeIntent>> {
        self.inner.pending(event_id, instance_id, epoch).await
    }
    async fn sync(&self, event_id: &str, instance_id: &str, epoch: u64, payload: &SyncPayload) -> Result<SyncAck> {
        self.inner.sync(event_id, instance_id, epoch, payload).await
    }
    async fn export(&self, event_id: &str) -> Result<Value> {
        if !self.export_works.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("the line dropped");
        }
        self.inner.export(event_id).await
    }
    async fn transfer(&self, event_id: &str, from: &str, to: &ClaimRequest) -> Result<MasterState> {
        self.inner.transfer(event_id, from, to).await
    }
    async fn borrowed(&self, event_id: &str, instance_id: &str, epoch: u64) -> Result<MasterState> {
        self.inner.borrowed(event_id, instance_id, epoch).await
    }
    async fn release(&self, event_id: &str, instance_id: &str) -> Result<MasterState> {
        self.inner.release(event_id, instance_id).await
    }
    async fn submit(&self, event_id: &str, intent: &Value) -> Result<ChangeIntent> {
        self.inner.submit(event_id, intent).await
    }
    async fn document(&self, event_id: &str) -> Result<Event> {
        self.inner.document(event_id).await
    }
}

/// A cloud whose long poll really waits, as steel_online's does, when nothing is queued.
struct WaitingCloud {
    inner: RouterCloud,
}

impl CloudApi for WaitingCloud {
    async fn state(&self, event_id: &str) -> Result<MasterState> {
        self.inner.state(event_id).await
    }
    async fn claim(&self, event_id: &str, request: &ClaimRequest) -> Result<ClaimOutcome> {
        self.inner.claim(event_id, request).await
    }
    async fn pending(&self, event_id: &str, instance_id: &str, epoch: u64) -> Result<Vec<ChangeIntent>> {
        self.inner.pending(event_id, instance_id, epoch).await
    }
    async fn pending_waiting(&self, event_id: &str, instance_id: &str, epoch: u64, wait: u64) -> Result<Vec<ChangeIntent>> {
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        self.inner.pending(event_id, instance_id, epoch).await
    }
    async fn sync(&self, event_id: &str, instance_id: &str, epoch: u64, payload: &SyncPayload) -> Result<SyncAck> {
        self.inner.sync(event_id, instance_id, epoch, payload).await
    }
    async fn export(&self, event_id: &str) -> Result<Value> {
        self.inner.export(event_id).await
    }
    async fn transfer(&self, event_id: &str, from: &str, to: &ClaimRequest) -> Result<MasterState> {
        self.inner.transfer(event_id, from, to).await
    }
    async fn borrowed(&self, event_id: &str, instance_id: &str, epoch: u64) -> Result<MasterState> {
        self.inner.borrowed(event_id, instance_id, epoch).await
    }
    async fn release(&self, event_id: &str, instance_id: &str) -> Result<MasterState> {
        self.inner.release(event_id, instance_id).await
    }
    async fn submit(&self, event_id: &str, intent: &Value) -> Result<ChangeIntent> {
        self.inner.submit(event_id, intent).await
    }
    async fn document(&self, event_id: &str) -> Result<Event> {
        self.inner.document(event_id).await
    }
}

/// **A card read at the finish goes up at once**, not when the wait at the cloud ends: the
/// write ends the wait. The public results used to trail the finish by up to an interval.
#[tokio::test]
async fn a_read_at_the_finish_ends_the_wait_and_goes_up_at_once() {
    let venue = venue_with_a_cloud().await;
    let mut master = MasterAgent::new(
        WaitingCloud { inner: RouterCloud { cloud: venue.cloud.clone(), uid: "alice".to_owned() } },
        finish_identity(),
    );
    master.set_long_poll(20);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    // A pass that has nothing to send, so the next write is the only reason to stop waiting.
    let (finish, event) = (venue.finish.clone(), venue.event.clone());
    let read = crate::readout::SiReadout::new(Some("2090003".into()), Vec::new());
    let rid = read.id.clone();
    let writer = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        crate::replication::record_readout(&finish, &event, read, None, &Actor::user("alice")).await.unwrap();
    });
    // Drain whatever earlier writes left signalled, then the pass that matters.
    let started = std::time::Instant::now();
    loop {
        master.tick(&venue.finish, &venue.event).await.unwrap();
        if venue.cloud.readouts.get(&venue.event.slug, &rid).await.unwrap().is_some() {
            break;
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "the read waited out the long poll");
    }
    writer.await.unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

fn finish_identity() -> AgentIdentity {
    AgentIdentity {
        instance_id: "laptop-finish".to_owned(),
        instance_name: "finish laptop".to_owned(),
        lan_url: Some("http://192.168.1.44:1421".to_owned()),
    }
}

async fn direct_write(services: &Arc<Services>, event: &Event, name: &str) -> (StatusCode, Value) {
    req(
        services,
        "POST",
        &format!("/api/events/{}/plugins/multiday/data/competitors", event.id),
        Some("alice"),
        Some(json!({ "name": name, "category_id": "cat-1" })),
    )
    .await
}

async fn lease_on(services: &Arc<Services>, event: &Event) -> Option<crate::master::MasterLease> {
    services.master.live(&event.slug).await.unwrap()
}

async fn receipt(services: &Arc<Services>, event: &Event, id: &str) -> Value {
    req(services, "GET", &format!("/api/events/{}/queue/{id}", event.id), Some("alice"), None).await.1
}

#[tokio::test]
async fn with_nobody_borrowing_it_the_cloud_applies_a_queued_change_at_once() {
    let venue = venue_with_a_cloud().await;
    let (status, intent) = submit(&venue.cloud, &venue.event, "alice", entry("i-1", "Anna")).await;
    assert_eq!(status, StatusCode::OK, "got {intent}");
    assert_eq!(intent["status"], "applied", "nobody else will ever collect it");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"]);
}

#[tokio::test]
async fn taking_the_race_freezes_every_write_until_the_copy_is_down() {
    let venue = venue_with_a_cloud().await;
    assert_eq!(direct_write(&venue.cloud, &venue.event, "Anna").await.0, StatusCode::CREATED);

    // The claim alone, as the cloud sees it the moment Take is pressed.
    let (status, state) = req(
        &venue.cloud,
        "PUT",
        &format!("/api/events/{}/master", venue.event.id),
        Some("alice"),
        Some(crate::master_http::tests::claim_body("laptop-finish")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "got {state}");
    assert_eq!(state["master"]["phase"], "lending");
    let info: crate::api::MasterInfo = serde_json::from_value(state["master"].clone()).unwrap();
    venue.finish.master.adopt(&venue.event.slug, &info, &Actor::system()).await.unwrap();

    // Nobody writes directly: not the cloud, and not the borrower that has nothing yet.
    let (status, refused) = direct_write(&venue.cloud, &venue.event, "Bea").await;
    assert_eq!(status, StatusCode::CONFLICT, "got {refused}");
    assert_eq!(refused["frozen"], "lending");
    assert_eq!(refused["retry"], true);
    let (status, refused) = direct_write(&venue.finish, &venue.event, "Bea").await;
    assert_eq!(status, StatusCode::CONFLICT, "the borrower too, got {refused}");
    assert_eq!(refused["frozen"], "lending");

    // The borrower takes no queued change either: it would be stranded on a machine nobody
    // collects from if the hand-over went wrong. The client is told to send it again.
    let (status, refused) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Csilla")).await;
    assert_eq!(status, StatusCode::CONFLICT, "got {refused}");
    assert_eq!(refused["retry"], true);

    // The cloud does take it into the queue: typing at the wrong moment is not an error.
    let (status, queued) = submit(&venue.cloud, &venue.event, "alice", entry("i-home", "Bea")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "got {queued}");
    assert_eq!(queued["status"], "pending");

    // The borrower's pass copies the race down, starts running it, then collects.
    let mut master = agent(&venue);
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(!report.lending);
    assert_eq!(lease_on(&venue.finish, &venue.event).await.unwrap().phase, LeasePhase::Borrowed);
    assert_eq!(lease_on(&venue.cloud, &venue.event).await.unwrap().phase, LeasePhase::Borrowed);
    assert_eq!(report.collected, 1);
    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Anna", "Bea"]);
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna", "Bea"]);
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-home").await["status"], "applied");

    // And now the venue writes, the way it always did.
    let (status, applied) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Csilla")).await;
    assert_eq!(status, StatusCode::OK, "got {applied}");
    assert_eq!(applied["status"], "applied");
}

#[tokio::test]
async fn a_claim_by_the_agent_is_borrowed_by_the_time_it_returns() {
    let venue = venue_with_a_cloud().await;
    assert_eq!(direct_write(&venue.cloud, &venue.event, "Anna").await.0, StatusCode::CREATED);
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(lease_on(&venue.finish, &venue.event).await.unwrap().phase, LeasePhase::Borrowed);
    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Anna"], "the copy came with the claim");
}

#[tokio::test]
async fn a_copy_that_fails_keeps_the_race_frozen_rather_than_running_it_empty() {
    let venue = venue_with_a_cloud().await;
    assert_eq!(direct_write(&venue.cloud, &venue.event, "Anna").await.0, StatusCode::CREATED);

    let line = reachable(false);
    let mut master = MasterAgent::new(
        FlakyCloud {
            inner: RouterCloud { cloud: venue.cloud.clone(), uid: "alice".to_owned() },
            export_works: line.clone(),
        },
        finish_identity(),
    );
    master.claim(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(lease_on(&venue.finish, &venue.event).await.unwrap().phase, LeasePhase::Lending);

    // An empty borrower taking writes would push that emptiness up as the race.
    let (status, _) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Bea")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(report.lending, "still copying");
    assert_eq!(report.collected, 0, "nothing is applied before the copy is down");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"], "the cloud is untouched");

    line.store(true, std::sync::atomic::Ordering::Relaxed);
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(!report.lending);
    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Anna"]);
    let (status, _) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Bea")).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn giving_the_race_back_sends_everything_up_before_letting_go() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(set_cloud_changes(&venue, true).await.0, StatusCode::OK);

    // Entered at the finish and not yet pushed: exactly what a release used to strand.
    let (status, _) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Anna")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(names_on(&venue.cloud, &venue.event).await.is_empty());

    // Asked back from home. Nothing is released yet.
    let (status, state) = req(
        &venue.cloud,
        "POST",
        &format!("/api/events/{}/master/return", venue.event.id),
        Some("alice"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "got {state}");
    assert_eq!(state["master"]["phase"], "returning");

    // Frozen meanwhile; a change typed at home waits in the queue.
    let (status, refused) = direct_write(&venue.cloud, &venue.event, "Bea").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refused["frozen"], "returning");
    let (status, _) = submit(&venue.cloud, &venue.event, "alice", entry("i-home", "Bea")).await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(report.returned, "{report:?}");
    assert_eq!(report.collected, 0, "a race being given back collects nothing new");
    assert!(lease_on(&venue.cloud, &venue.event).await.is_none(), "the cloud has it back");
    assert!(lease_on(&venue.finish, &venue.event).await.is_none(), "and the laptop knows it");

    // Everything the finish entered arrived before the lease ended, and what was queued
    // meanwhile was applied by the cloud, now the writer.
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna", "Bea"]);
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-home").await["status"], "applied");
    assert_eq!(direct_write(&venue.cloud, &venue.event, "Csilla").await.0, StatusCode::CREATED);
}

/// A card read at the finish, then deleted there: the cloud gets the read and then loses it,
/// through the machine's own push — not only the laptop.
#[tokio::test]
async fn a_read_deleted_at_the_finish_is_deleted_in_the_cloud() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let read = crate::readout::SiReadout::new(Some("2090003".into()), Vec::new());
    let rid = read.id.clone();
    crate::replication::record_readout(&venue.finish, &venue.event, read, None, &Actor::user("alice")).await.unwrap();
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(venue.cloud.readouts.get(&venue.event.slug, &rid).await.unwrap().is_some(), "the read went up");

    let (status, _) = req(&venue.finish, "DELETE", &format!("/api/events/{}/readouts/{rid}", venue.event.id), Some("alice"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(venue.cloud.readouts.get(&venue.event.slug, &rid).await.unwrap().is_none(), "and its deletion followed");
}

/// Switched offline while a pass waited at the cloud: what it holds stays on the laptop, and
/// goes up with the first pass back online — the switch means not a word to the cloud.
#[tokio::test]
async fn switched_offline_mid_pass_pushes_nothing_until_back_online() {
    static OFFLINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.set_offline_check(|| OFFLINE.load(std::sync::atomic::Ordering::SeqCst));
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let read = crate::readout::SiReadout::new(Some("2090003".into()), Vec::new());
    let rid = read.id.clone();
    crate::replication::record_readout(&venue.finish, &venue.event, read, None, &Actor::user("alice")).await.unwrap();

    OFFLINE.store(true, std::sync::atomic::Ordering::SeqCst);
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(venue.cloud.readouts.get(&venue.event.slug, &rid).await.unwrap().is_none(), "nothing pushed while offline");

    OFFLINE.store(false, std::sync::atomic::Ordering::SeqCst);
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(venue.cloud.readouts.get(&venue.event.slug, &rid).await.unwrap().is_some(), "and pushed once back");
}

#[tokio::test]
async fn a_forced_return_hands_what_was_queued_to_the_cloud() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    let (status, _) = submit(&venue.cloud, &venue.event, "alice", entry("i-home", "Bea")).await;
    assert_eq!(status, StatusCode::ACCEPTED);

    // The finish laptop is in a car park. An owner takes the race back.
    let (status, _) = req(
        &venue.cloud,
        "DELETE",
        &format!("/api/events/{}/master?force=true", venue.event.id),
        Some("alice"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-home").await["status"], "applied");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Bea"]);
}

/// Moves a lease's last heartbeat into the past on one machine, which is what hours with no
/// signal look like to it.
async fn quiet_for(services: &Arc<Services>, event: &Event, quiet: chrono::Duration) {
    let ns = crate::master::master_namespace(&event.slug);
    let mut lease = services.master.get(&event.slug).await.unwrap().unwrap();
    lease.heartbeat_at = (chrono::DateTime::parse_from_rfc3339(&lease.heartbeat_at).unwrap() - quiet).to_rfc3339();
    services.core.set(&ns, "lease", &lease, Actor::system().context("test_quiet")).await.unwrap();
}

#[tokio::test]
async fn a_borrower_with_no_signal_goes_on_running_the_race() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    master.tick(&venue.finish, &venue.event).await.unwrap();

    // The forest: three hours since either side heard from the other.
    quiet_for(&venue.cloud, &venue.event, chrono::Duration::hours(3)).await;
    quiet_for(&venue.finish, &venue.event, chrono::Duration::hours(3)).await;

    // The finish is still the race's one writer, logging what it writes for the push.
    let local = lease_on(&venue.finish, &venue.event).await.expect("still borrowed here");
    assert!(local.takes_writes());
    let (status, applied) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Anna")).await;
    assert_eq!(status, StatusCode::OK, "got {applied}");
    assert_eq!(applied["status"], "applied");
    assert!(applied["applied_position"].is_object(), "logged, so it travels: {applied}");

    // And the cloud has not handed the race back to itself: a change made far away waits
    // for the borrower rather than being written into a second copy of the race.
    let cloud = lease_on(&venue.cloud, &venue.event).await.expect("still on loan in the cloud");
    assert!(cloud.heard_seconds_ago() >= 3 * 3600, "and says how long it has been quiet");
    set_cloud_changes(&venue, true).await;
    let (_, queued) = submit(&venue.cloud, &venue.event, "alice", entry("i-home", "Bea")).await;
    assert_eq!(queued["status"], "pending", "got {queued}");
    assert!(names_on(&venue.cloud, &venue.event).await.is_empty());

    // Signal again: one pass sends the finish's work up and brings the change from home down.
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Anna", "Bea"]);
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna", "Bea"]);
}

/// **The cloud's history is the race day as it happened.** A change made at the finish, in
/// an act with a name and from a device, reaches the cloud under that same act, by the same
/// person, from the same device — marked as synced from the machine; a change queued online
/// and carried out at the finish comes back marked with the queued change it was. And the
/// cloud keeps the spell the race spent on the machine.
#[tokio::test]
async fn the_cloud_records_each_change_as_it_was_made_at_the_finish() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    master.tick(&venue.finish, &venue.event).await.unwrap();

    let queue = format!("/api/events/{}/queue", venue.event.id);
    let (status, applied) = crate::master_http::tests::req_with(
        &venue.finish,
        "POST",
        &queue,
        Some("alice"),
        Some(entry("i-tent", "Anna")),
        &[("x-steel-operation", "act-at-the-tent"), ("x-steel-operation-label", "Entered at the finish"), ("x-steel-device", "app/windows")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "got {applied}");
    set_cloud_changes(&venue, true).await;
    let (_, queued) = crate::master_http::tests::req_with(
        &venue.cloud,
        "POST",
        &queue,
        Some("alice"),
        Some(entry("i-home", "Bea")),
        &[("x-steel-device", "web/chrome/android")],
    )
    .await;
    assert_eq!(queued["status"], "pending", "got {queued}");
    master.tick(&venue.finish, &venue.event).await.unwrap();
    master.tick(&venue.finish, &venue.event).await.unwrap();

    let (_, page) = req(&venue.cloud, "GET", &format!("/api/events/{}/operations?limit=50", venue.event.id), Some("alice"), None).await;
    let operations = page["operations"].as_array().unwrap();
    let tent = operations.iter().find(|o| o["id"] == "act-at-the-tent").expect("the finish's act, under its own id");
    assert_eq!(tent["label"], "Entered at the finish");
    assert_eq!(tent["device"], "app/windows");
    assert_eq!(tent["actor"]["uid"], "alice");
    assert!(tent["synced"]["from"].is_string() && tent["synced"]["push"].is_string(), "got {tent}");
    let home = operations
        .iter()
        .find(|o| o["synced"]["intent"] == "i-home")
        .unwrap_or_else(|| panic!("the change queued online, carried out at the finish: {page}"));
    assert_eq!(home["device"], "web/chrome/android");
    assert!(home["synced"]["collected"].is_string(), "when the finish collected it: {home}");
    assert!(home["synced"]["submitted"].is_string(), "when it was asked for online: {home}");

    let loans = format!("/api/events/{}/master/loans", venue.event.id);
    let (_, spells) = req(&venue.cloud, "GET", &loans, Some("alice"), None).await;
    assert_eq!(spells.as_array().unwrap().len(), 1, "got {spells}");
    assert!(spells[0]["returned_at"].is_null());
    req(&venue.cloud, "POST", &format!("/api/events/{}/master/return", venue.event.id), Some("alice"), None).await;
    assert!(master.tick(&venue.finish, &venue.event).await.unwrap().returned);
    let (_, spells) = req(&venue.cloud, "GET", &loans, Some("alice"), None).await;
    assert!(spells[0]["returned_at"].is_string(), "closed when the race came home: {spells}");
}

#[tokio::test]
async fn the_public_page_says_when_the_finish_has_gone_quiet() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let public = format!("/api/events/{}/public", venue.event.id);

    let (_, seen) = req(&venue.cloud, "GET", &public, Some("alice"), None).await;
    assert!(seen.get("venue_quiet_seconds").is_none(), "just heard from: {seen}");

    quiet_for(&venue.cloud, &venue.event, chrono::Duration::minutes(40)).await;
    let (_, seen) = req(&venue.cloud, "GET", &public, Some("alice"), None).await;
    assert!(seen["venue_quiet_seconds"].as_i64().unwrap() >= 40 * 60, "got {seen}");
}

#[tokio::test]
async fn a_loan_that_lapses_leaves_its_queue_to_the_next_person_who_asks() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-home", "Bea")).await;

    // Nobody heard from the laptop for longer than its lease. No request says so.
    let ns = crate::master::master_namespace(&venue.event.slug);
    let mut lease = venue.cloud.master.get(&venue.event.slug).await.unwrap().unwrap();
    lease.heartbeat_at = (chrono::Utc::now() - chrono::Duration::hours(25)).to_rfc3339();
    venue.cloud.core.set(&ns, "lease", &lease, Actor::system().context("test_lapse")).await.unwrap();
    assert!(lease_on(&venue.cloud, &venue.event).await.is_none());

    // The submitter asking after their change is what notices.
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-home").await["status"], "applied");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Bea"]);
}

#[tokio::test]
async fn a_return_asked_for_mid_copy_gives_the_race_back_without_starting_it() {
    let venue = venue_with_a_cloud().await;
    let line = reachable(false);
    let mut master = MasterAgent::new(
        FlakyCloud {
            inner: RouterCloud { cloud: venue.cloud.clone(), uid: "alice".to_owned() },
            export_works: line.clone(),
        },
        finish_identity(),
    );
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let (status, _) = req(
        &venue.cloud,
        "POST",
        &format!("/api/events/{}/master/return", venue.event.id),
        Some("alice"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    line.store(true, std::sync::atomic::Ordering::Relaxed);
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(report.returned, "{report:?}");
    assert!(lease_on(&venue.cloud, &venue.event).await.is_none());
}

#[tokio::test]
async fn handing_the_race_on_starts_the_next_machine_from_everything_the_last_one_entered() {
    let venue = venue_with_a_cloud().await;
    let mut finish = agent(&venue);
    finish.claim(&venue.finish, &venue.event).await.unwrap();
    let (status, _) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Anna")).await;
    assert_eq!(status, StatusCode::OK);

    let start_identity = AgentIdentity {
        instance_id: "laptop-start".to_owned(),
        instance_name: "start laptop".to_owned(),
        lan_url: Some("http://192.168.1.45:1421".to_owned()),
    };
    finish.transfer_to(&venue.finish, &venue.event, &start_identity).await.unwrap();
    assert_eq!(lease_on(&venue.cloud, &venue.event).await.unwrap().phase, LeasePhase::Lending);
    let (status, refused) = direct_write(&venue.cloud, &venue.event, "Bea").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refused["frozen"], "lending", "frozen until the next machine has the race");

    let mut start = MasterAgent::new(
        RouterCloud { cloud: venue.cloud.clone(), uid: "alice".to_owned() },
        start_identity,
    );
    let report = start.tick(&venue.start, &venue.event).await.unwrap();
    assert!(!report.lending, "{report:?}");
    assert_eq!(
        names_on(&venue.start, &venue.event).await,
        vec!["Anna"],
        "what was entered at the finish is on the machine now running the race"
    );
    let (status, applied) = submit(&venue.start, &venue.event, "alice", entry("i-start", "Bea")).await;
    assert_eq!(status, StatusCode::OK, "got {applied}");
}

// ---- one door ----------------------------------------------------------------------------
//
// `docs/BORROWING_MASTER.md`, *The rule: one door while the race is on loan*.

#[tokio::test]
async fn during_a_loan_not_even_the_borrower_takes_a_direct_write() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();

    let (status, refused) = crate::master_http::tests::req_raw(
        &venue.finish,
        "POST",
        &format!("/api/events/{}/plugins/multiday/data/competitors", venue.event.id),
        Some("alice"),
        Some(json!({ "name": "Anna", "category_id": "cat-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "got {refused}");
    assert_eq!(refused["use_queue"], true, "told to send the same change to the queue here");
    assert!(names_on(&venue.finish, &venue.event).await.is_empty());

    // The same change through the queue at the borrower: applied in the same request.
    let (status, applied) = submit(&venue.finish, &venue.event, "alice", entry("i-tent", "Anna")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(applied["status"], "applied");
}

#[tokio::test]
async fn two_helpers_at_the_venue_editing_one_entry_no_longer_overwrite_each_other() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let (_, created) = submit(&venue.finish, &venue.event, "alice", entry("i-0", "Anna")).await;
    let seen = created["result"].clone();
    let id = seen["id"].as_str().unwrap().to_owned();

    // Both opened the same entry. One fixes the card, the other the class.
    let edit = |iid: &str, field: &str, value: &str| {
        let mut doc = seen.clone();
        doc[field] = json!(value);
        json!({
            "id": iid, "kind": "plugin_update", "plugin_id": "multiday",
            "collection": "competitors", "doc_id": id, "doc": doc, "base": seen,
        })
    };
    let (_, first) = submit(&venue.finish, &venue.event, "alice", edit("i-1", "si_card", "2001")).await;
    assert_eq!(first["status"], "applied");
    let (_, second) = submit(&venue.finish, &venue.event, "alice", edit("i-2", "category_id", "cat-2")).await;
    assert_eq!(second["status"], "merged", "got {second}");
    assert_eq!(second["result"]["si_card"], "2001", "the first edit survived the second");
    assert_eq!(second["result"]["category_id"], "cat-2");
}

fn entry_with_id(iid: &str, doc_id: &str, name: &str) -> Value {
    json!({
        "id": iid,
        "kind": "plugin_create",
        "plugin_id": "multiday",
        "collection": "competitors",
        "doc": { "id": doc_id, "name": name, "category_id": "cat-1" },
    })
}

#[tokio::test]
async fn a_queued_create_keeps_the_id_its_submitter_chose_so_it_can_be_edited_while_waiting() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;

    // Entered at home, then corrected at home, before the finish laptop has collected either.
    let (status, _) = submit(&venue.cloud, &venue.event, "alice", entry_with_id("i-1", "anna-1", "Ana")).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = submit(
        &venue.cloud,
        &venue.event,
        "alice",
        json!({
            "id": "i-2", "kind": "plugin_update", "plugin_id": "multiday",
            "collection": "competitors", "doc_id": "anna-1",
            "doc": { "id": "anna-1", "name": "Anna", "category_id": "cat-1" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.applied, 2, "{report:?}");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"]);
    let ns = crate::format_host::data_namespace(&venue.event.slug, "multiday", "competitors");
    let doc: Value = venue.cloud.core.get(&ns, "anna-1").await.unwrap().unwrap();
    assert_eq!(doc["name"], "Anna", "the edit landed on the document the create made");
}

#[tokio::test]
async fn a_create_naming_a_taken_id_is_refused_unless_it_is_the_same_create_again() {
    let venue = venue_with_a_cloud().await;
    let (_, first) = submit(&venue.cloud, &venue.event, "alice", entry_with_id("i-1", "anna-1", "Anna")).await;
    assert_eq!(first["status"], "applied");

    // The same create under another receipt — a borrower that applied it and died before
    // saying so, and the cloud applying what it left queued. An answer, not a second Anna.
    let (_, again) = submit(&venue.cloud, &venue.event, "alice", entry_with_id("i-2", "anna-1", "Anna")).await;
    assert_eq!(again["status"], "applied", "got {again}");

    // Somebody else's document under that id is not overwritten.
    let (_, other) = submit(&venue.cloud, &venue.event, "alice", entry_with_id("i-3", "anna-1", "Bea")).await;
    assert_eq!(other["status"], "rejected", "got {other}");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"]);
}

#[tokio::test]
async fn a_change_whose_submitter_lost_their_role_while_it_waited_is_not_applied() {
    let venue = venue_with_a_cloud().await;
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Timekeeper, &Actor::user("alice"))
        .await
        .unwrap();
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;

    let (status, _) = submit(&venue.cloud, &venue.event, "bob", entry("i-bob", "Bea")).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // Bob is taken off timing before the finish laptop calls in.
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Viewer, &Actor::user("alice"))
        .await
        .unwrap();

    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.collected, 0, "not handed out at all");
    assert!(names_on(&venue.cloud, &venue.event).await.is_empty());
    let receipt = receipt(&venue.cloud, &venue.event, "i-bob").await;
    assert_eq!(receipt["status"], "rejected");
    assert!(receipt["error"].as_str().unwrap().contains("no longer allows"), "got {receipt}");
}

#[tokio::test]
async fn the_cloud_applying_leftovers_asks_about_roles_too() {
    let venue = venue_with_a_cloud().await;
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Timekeeper, &Actor::user("alice"))
        .await
        .unwrap();
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "bob", entry("i-bob", "Bea")).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-alice", "Anna")).await;
    venue.cloud.events.remove_member(&venue.event.id, "bob", &Actor::user("alice")).await.unwrap();

    req(
        &venue.cloud,
        "DELETE",
        &format!("/api/events/{}/master?force=true", venue.event.id),
        Some("alice"),
        None,
    )
    .await;
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"]);
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-bob").await["status"], "rejected");
}

// ---- receipts people see ------------------------------------------------------------------

async fn post(services: &Arc<Services>, event: &Event, uid: &str, path: &str) -> (StatusCode, Value) {
    req(services, "POST", &format!("/api/events/{}/queue/{path}", event.id), Some(uid), None).await
}

async fn open_changes(services: &Arc<Services>, event: &Event, uid: &str) -> Vec<String> {
    let (_, list) =
        req(services, "GET", &format!("/api/events/{}/queue?mine=true&open=true", event.id), Some(uid), None).await;
    list.as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn a_remote_change_says_when_the_race_machine_has_it_and_can_be_taken_back_until_then() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;

    submit(&venue.cloud, &venue.event, "alice", entry("i-keep", "Anna")).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-oops", "Bea")).await;
    assert!(receipt(&venue.cloud, &venue.event, "i-keep").await["collected_at"].is_null());

    // Bea was a mistake, and nothing has collected it yet.
    let (status, withdrawn) = post(&venue.cloud, &venue.event, "alice", "i-oops/withdraw").await;
    assert_eq!(status, StatusCode::OK, "got {withdrawn}");
    assert_eq!(withdrawn["status"], "withdrawn");

    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.collected, 1, "a withdrawn change is not handed out");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"]);
    let kept = receipt(&venue.cloud, &venue.event, "i-keep").await;
    assert_eq!(kept["status"], "applied");
    assert!(kept["collected_at"].is_string(), "it says when the machine took it: {kept}");
    assert_eq!(kept["collected_epoch"], 1);
}

#[tokio::test]
async fn a_change_the_race_machine_already_has_cannot_be_taken_back() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-1", "Anna")).await;

    // Collected, not yet answered: the borrower read the queue and has not reported back.
    let lease = lease_on(&venue.cloud, &venue.event).await.unwrap();
    let (status, handed) = req(
        &venue.cloud,
        "GET",
        &format!("/api/events/{}/queue?pending=true&instance_id=laptop-finish&epoch={}", venue.event.id, lease.epoch),
        Some("alice"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(handed.as_array().unwrap().len(), 1);

    let (status, refused) = post(&venue.cloud, &venue.event, "alice", "i-1/withdraw").await;
    assert_eq!(status, StatusCode::CONFLICT, "got {refused}");
    assert!(refused["error"].as_str().unwrap().contains("already has"));
    assert_eq!(refused["intent"]["status"], "pending");
}

#[tokio::test]
async fn only_the_submitter_takes_a_change_back() {
    let venue = venue_with_a_cloud().await;
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Manager, &Actor::user("alice"))
        .await
        .unwrap();
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-1", "Anna")).await;
    let (status, _) = post(&venue.cloud, &venue.event, "bob", "i-1/withdraw").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-1").await["status"], "pending");
}

#[tokio::test]
async fn withdrawn_in_the_instant_it_was_collected_the_receipt_says_it_went_in() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-1", "Anna")).await;

    // The borrower applied it; the withdrawal landed before the outcome did.
    let intent = venue.cloud.queue.get(&venue.event.slug, "i-1").await.unwrap().unwrap();
    venue.cloud.queue.withdraw(&venue.event.slug, "i-1", "alice", &Actor::user("alice")).await.unwrap().unwrap();
    let outcome = crate::change_queue::IntentOutcome {
        id: intent.id,
        status: crate::change_queue::IntentStatus::Applied,
        result: None,
        error: None,
        position: None,
        conflict: None,
        decision: None,
    };
    venue.cloud.queue.resolve(&venue.event.slug, &outcome, 1, &Actor::system()).await.unwrap();
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-1").await["status"], "applied");
}

#[tokio::test]
async fn a_refusal_stays_on_the_list_until_it_is_put_away_and_a_retry_names_it() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;

    // A create the format refuses: no name.
    let bad = json!({
        "id": "i-bad", "kind": "plugin_create", "plugin_id": "multiday",
        "collection": "competitors", "doc": { "category_id": "cat-1" },
    });
    submit(&venue.cloud, &venue.event, "alice", bad).await;
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-bad").await["status"], "rejected");
    assert_eq!(open_changes(&venue.cloud, &venue.event, "alice").await, vec!["i-bad"]);

    // Fixed and sent again: a new change, linked to the refused one.
    let mut retry = entry("i-fixed", "Anna");
    retry["retry_of"] = json!("i-bad");
    let (status, sent) = submit(&venue.cloud, &venue.event, "alice", retry).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(sent["retry_of"], "i-bad");

    // Put away, the refusal leaves the list; a change still waiting cannot be put away.
    let (status, _) = post(&venue.cloud, &venue.event, "alice", "i-fixed/dismiss").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "not answered yet");
    let (status, _) = post(&venue.cloud, &venue.event, "alice", "i-bad/dismiss").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(open_changes(&venue.cloud, &venue.event, "alice").await, vec!["i-fixed"]);

    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-fixed").await["status"], "applied");
    // Just applied stays visible for a while, so the person sees it go in.
    assert_eq!(open_changes(&venue.cloud, &venue.event, "alice").await, vec!["i-fixed"]);
}

#[tokio::test]
async fn somebody_elses_changes_are_not_on_my_list_even_for_a_manager() {
    let venue = venue_with_a_cloud().await;
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Timekeeper, &Actor::user("alice"))
        .await
        .unwrap();
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "bob", entry("i-bob", "Bea")).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-alice", "Anna")).await;
    assert_eq!(open_changes(&venue.cloud, &venue.event, "alice").await, vec!["i-alice"]);
    assert_eq!(open_changes(&venue.cloud, &venue.event, "bob").await, vec!["i-bob"]);
}

#[tokio::test]
async fn an_applied_change_says_where_it_landed_so_a_client_knows_when_its_copy_has_it() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "alice", entry("i-1", "Anna")).await;
    master.tick(&venue.finish, &venue.event).await.unwrap();

    let receipt = receipt(&venue.cloud, &venue.event, "i-1").await;
    let landed = receipt["applied_position"]["seq"].as_u64().expect("a position");
    let (_, state) =
        req(&venue.cloud, "GET", &format!("/api/events/{}/master", venue.event.id), Some("alice"), None).await;
    assert_eq!(state["master"]["session_id"], receipt["applied_position"]["session_id"]);
    assert!(
        state["head_seq"].as_u64().unwrap() >= landed,
        "the cloud's copy has reached it: {state} vs {receipt}"
    );
}

// ---- speed and bulk work ---------------------------------------------------------------

async fn collect_waiting(venue: &Venue, epoch: u64, wait: u64) -> (StatusCode, Value, std::time::Duration) {
    let started = std::time::Instant::now();
    let (status, body) = req(
        &venue.cloud,
        "GET",
        &format!(
            "/api/events/{}/queue?pending=true&instance_id=laptop-finish&epoch={epoch}&wait={wait}",
            venue.event.id
        ),
        Some("alice"),
        None,
    )
    .await;
    (status, body, started.elapsed())
}

#[tokio::test]
async fn a_held_collection_answers_the_moment_a_change_arrives() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    let epoch = master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;

    let cloud = venue.cloud.clone();
    let event = venue.event.clone();
    let typist = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        submit(&cloud, &event, "alice", entry("i-home", "Bea")).await
    });
    let (status, handed, took) = collect_waiting(&venue, epoch, 10).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(handed.as_array().unwrap().len(), 1, "got {handed}");
    assert!(took < std::time::Duration::from_secs(5), "answered on arrival, took {took:?}");
    assert_eq!(typist.await.unwrap().0, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_held_collection_lets_go_when_the_race_is_asked_back() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    let epoch = master.claim(&venue.finish, &venue.event).await.unwrap();

    let cloud = venue.cloud.clone();
    let event = venue.event.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        req(&cloud, "POST", &format!("/api/events/{}/master/return", event.id), Some("alice"), None).await
    });
    let (status, handed, took) = collect_waiting(&venue, epoch, 10).await;
    assert_eq!(status, StatusCode::OK);
    assert!(handed.as_array().unwrap().is_empty());
    assert!(took < std::time::Duration::from_secs(5), "the borrower has a return to see to, took {took:?}");
}

#[tokio::test]
async fn an_idle_held_collection_comes_back_empty_after_its_wait() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    let epoch = master.claim(&venue.finish, &venue.event).await.unwrap();
    let (status, handed, took) = collect_waiting(&venue, epoch, 1).await;
    assert_eq!(status, StatusCode::OK);
    assert!(handed.as_array().unwrap().is_empty());
    assert!(took >= std::time::Duration::from_millis(900), "it waited, took {took:?}");
}

#[tokio::test]
async fn bulk_work_queued_from_far_away_runs_on_the_race_machine_against_its_own_data() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    for (iid, id, name) in [("i-a", "a", "Anna"), ("i-b", "b", "Bea"), ("i-c", "c", "Csilla")] {
        let (_, made) = submit(&venue.finish, &venue.event, "alice", entry_with_id(iid, id, name)).await;
        assert_eq!(made["status"], "applied");
    }

    // At home, somebody selects two rows and removes them. One request, not two hundred.
    let (status, queued) = submit(
        &venue.cloud,
        &venue.event,
        "alice",
        json!({
            "id": "i-bulk", "kind": "job",
            "request": { "kind": "bulk_delete", "plugin_id": "multiday",
                         "collection": "competitors", "ids": ["a", "b"], "label": "Remove two" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "got {queued}");
    assert_eq!(queued["submitted_role"], "owner", "stamped where it was submitted");

    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.applied, 1, "{report:?}");
    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Csilla"]);
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Csilla"], "and pushed up");
    let receipt = receipt(&venue.cloud, &venue.event, "i-bulk").await;
    assert_eq!(receipt["status"], "applied");
    assert_eq!(receipt["result"]["status"], "done", "the receipt says how the job went: {receipt}");
}

#[tokio::test]
async fn bulk_work_needs_what_the_route_would_have_needed() {
    let venue = venue_with_a_cloud().await;
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Timekeeper, &Actor::user("alice"))
        .await
        .unwrap();
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    // Removing entries is a manager's; a timekeeper cannot queue it either.
    let (status, body) = submit(
        &venue.cloud,
        &venue.event,
        "bob",
        json!({
            "id": "i-bulk", "kind": "job",
            "request": { "kind": "bulk_delete", "plugin_id": "multiday",
                         "collection": "competitors", "ids": ["a"], "label": "Remove" },
        }),
    )
    .await;
    // Forbidden answers as not found, as every refusal of a role does here.
    assert_eq!(status, StatusCode::NOT_FOUND, "got {body}");
}

#[tokio::test]
async fn a_card_read_entered_far_away_reaches_the_race_and_comes_back_up() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    let (status, queued) = submit(
        &venue.cloud,
        &venue.event,
        "alice",
        json!({
            "id": "i-card", "kind": "readout_sync",
            "readouts": [{ "id": "r-1", "card_number": "123456", "punches": [] }],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "got {queued}");
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(venue.finish.readouts.get(&venue.event.slug, "r-1").await.unwrap().is_some());
    assert!(
        venue.cloud.readouts.get(&venue.event.slug, "r-1").await.unwrap().is_some(),
        "pushed back up with the race"
    );
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-card").await["status"], "applied");
}

fn edit_of(iid: &str, doc_id: &str, name: &str) -> Value {
    json!({
        "id": iid, "kind": "plugin_update", "plugin_id": "multiday",
        "collection": "competitors", "doc_id": doc_id,
        "doc": { "id": doc_id, "name": name, "category_id": "cat-1" },
    })
}

fn nameless_create(iid: &str, doc_id: &str) -> Value {
    json!({
        "id": iid, "kind": "plugin_create", "plugin_id": "multiday",
        "collection": "competitors", "doc": { "id": doc_id, "category_id": "cat-1" },
    })
}

#[tokio::test]
async fn an_edit_of_a_refused_create_is_refused_naming_it_in_the_same_collection() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;

    // Both collected in one pass: the borrower refuses the create, then the edit naming it,
    // before the cloud has heard of either.
    submit(&venue.cloud, &venue.event, "alice", nameless_create("i-new", "anna-1")).await;
    submit(&venue.cloud, &venue.event, "alice", edit_of("i-fix", "anna-1", "Anna")).await;
    master.tick(&venue.finish, &venue.event).await.unwrap();
    let edit = receipt(&venue.cloud, &venue.event, "i-fix").await;
    assert_eq!(edit["status"], "rejected", "got {edit}");
    assert_eq!(edit["error"], "depends on a refused change: i-new");

    // A later pass, after the cloud knows: refused where it waited, never handed out.
    submit(&venue.cloud, &venue.event, "alice", edit_of("i-fix-2", "anna-1", "Anna")).await;
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.applied, 0, "{report:?}");
    let edit = receipt(&venue.cloud, &venue.event, "i-fix-2").await;
    assert_eq!(edit["error"], "depends on a refused change: i-new");

    // At the venue, against the borrower's own queue.
    let (_, made) = submit(&venue.finish, &venue.event, "alice", nameless_create("i-v", "bea-1")).await;
    assert_eq!(made["status"], "rejected");
    let (_, edit) = submit(&venue.finish, &venue.event, "alice", edit_of("i-v2", "bea-1", "Bea")).await;
    assert_eq!(edit["error"], "depends on a refused change: i-v", "got {edit}");
}

#[tokio::test]
async fn a_retry_of_the_refused_create_still_waiting_keeps_the_edit_alive() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "alice", nameless_create("i-new", "anna-1")).await;
    master.tick(&venue.finish, &venue.event).await.unwrap();

    // Sent again, fixed, under the same document id, and then edited.
    let mut retry = entry_with_id("i-again", "anna-1", "Ana");
    retry["retry_of"] = json!("i-new");
    submit(&venue.cloud, &venue.event, "alice", retry).await;
    submit(&venue.cloud, &venue.event, "alice", edit_of("i-fix", "anna-1", "Anna")).await;
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.applied, 2, "{report:?}");
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-fix").await["status"], "applied");
}

#[tokio::test]
async fn an_edit_of_a_withdrawn_create_is_refused_naming_it() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    set_cloud_changes(&venue, true).await;
    submit(&venue.cloud, &venue.event, "alice", entry_with_id("i-new", "anna-1", "Ana")).await;
    submit(&venue.cloud, &venue.event, "alice", edit_of("i-fix", "anna-1", "Anna")).await;
    let (status, _) = post(&venue.cloud, &venue.event, "alice", "i-new/withdraw").await;
    assert_eq!(status, StatusCode::OK);

    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(receipt(&venue.cloud, &venue.event, "i-fix").await["error"], "depends on a refused change: i-new");
    assert!(names_on(&venue.cloud, &venue.event).await.is_empty());
}

async fn read_card(services: &Arc<Services>, event: &Event, id: &str, card: &str) -> (StatusCode, Value) {
    req(
        services,
        "POST",
        &format!("/api/events/{}/readouts", event.id),
        Some("alice"),
        Some(json!({ "readouts": [{ "id": id, "card_number": card, "punches": [] }] })),
    )
    .await
}

async fn cards_on(services: &Arc<Services>, event: &Event) -> Vec<String> {
    let mut cards: Vec<String> = services
        .readouts
        .list(&event.slug)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|r| r.card_number)
        .collect();
    cards.sort();
    cards
}

#[tokio::test]
async fn a_card_read_while_handing_back_is_kept_and_goes_up_with_the_last_push() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let (status, _) = read_card(&venue.finish, &venue.event, "r-1", "1001").await;
    assert_eq!(status, StatusCode::OK);

    // Asked back, and the laptop has heard — the moment a read used to be refused and lost.
    let (_, state) = post_master(&venue, "return").await;
    let info: crate::api::MasterInfo = serde_json::from_value(state["master"].clone()).unwrap();
    venue.finish.master.adopt(&venue.event.slug, &info, &Actor::system()).await.unwrap();
    let (status, kept) = read_card(&venue.finish, &venue.event, "r-2", "1002").await;
    assert_eq!(status, StatusCode::OK, "got {kept}");
    assert_eq!(kept["held"], 1);

    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert!(report.returned, "{report:?}");
    assert_eq!(cards_on(&venue.cloud, &venue.event).await, vec!["1001", "1002"]);
    assert!(crate::held_reads::held(&venue.finish, &venue.event.slug).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_card_read_after_the_race_went_back_reaches_the_cloud() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    post_master(&venue, "return").await;
    master.tick(&venue.finish, &venue.event).await.unwrap();

    // The station page has not noticed yet and still posts here.
    let (status, kept) = read_card(&venue.finish, &venue.event, "r-late", "2001").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kept["held"], 1);
    assert_eq!(master.hand_on_held(&venue.finish, &venue.event).await.unwrap(), 1);
    assert_eq!(cards_on(&venue.cloud, &venue.event).await, vec!["2001"], "applied by the cloud, the writer");
    // Handed on once: nothing left to offer again.
    assert_eq!(master.hand_on_held(&venue.finish, &venue.event).await.unwrap(), 0);
}

#[tokio::test]
async fn a_card_read_while_the_race_is_copied_down_is_recorded_once_it_is() {
    let venue = venue_with_a_cloud().await;
    let line = reachable(false);
    let mut master = MasterAgent::new(
        FlakyCloud {
            inner: RouterCloud { cloud: venue.cloud.clone(), uid: "alice".to_owned() },
            export_works: line.clone(),
        },
        finish_identity(),
    );
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let (_, kept) = read_card(&venue.finish, &venue.event, "r-early", "3001").await;
    assert_eq!(kept["held"], 1, "got {kept}");

    line.store(true, std::sync::atomic::Ordering::Relaxed);
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(cards_on(&venue.finish, &venue.event).await, vec!["3001"]);
    master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(cards_on(&venue.cloud, &venue.event).await, vec!["3001"], "and pushed like any other");
}

async fn post_master(venue: &Venue, what: &str) -> (StatusCode, Value) {
    req(&venue.cloud, "POST", &format!("/api/events/{}/master/{what}", venue.event.id), Some("alice"), None).await
}

#[tokio::test]
async fn a_helper_given_a_role_in_the_cloud_during_the_loan_can_write_at_the_venue() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();

    // Added at home this morning, after the finish laptop took the race.
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Timekeeper, &Actor::user("alice"))
        .await
        .unwrap();
    let (status, _) = submit(&venue.finish, &venue.event, "bob", entry("i-bob", "Bea")).await;
    assert_ne!(status, StatusCode::OK, "the laptop has never heard of bob");

    assert!(master.refresh_access(&venue.finish, &venue.event).await.unwrap());
    let (status, made) = submit(&venue.finish, &venue.event, "bob", entry("i-bob", "Bea")).await;
    assert_eq!(status, StatusCode::OK, "got {made}");
    assert_eq!(made["status"], "applied");
    // Nothing more to take the second time.
    assert!(!master.refresh_access(&venue.finish, &venue.event).await.unwrap());
}

#[tokio::test]
async fn taking_the_clouds_members_leaves_the_venues_round_alone() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    let mut local = venue.finish.events.get(&venue.event.id).await.unwrap().unwrap();
    local.active_stage = Some("final".to_owned());
    local.accepting_readouts = false;
    // A helper who signed in on the race's phrase at this machine: the cloud never hears of her.
    let helper = crate::venue::venue_uid(&venue.event.id, "Anna", "546");
    local.members.insert(helper.clone(), crate::rbac::Role::Timekeeper);
    venue.finish.events.core().set(crate::event::EVENTS_NAMESPACE, &local.id, &local, Actor::system().context("t")).await.unwrap();
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "bob", crate::rbac::Role::Viewer, &Actor::user("alice"))
        .await
        .unwrap();

    master.refresh_access(&venue.finish, &venue.event).await.unwrap();
    let local = venue.finish.events.get(&venue.event.id).await.unwrap().unwrap();
    assert!(local.members.contains_key("bob"));
    assert_eq!(local.members.get(&helper), Some(&crate::rbac::Role::Timekeeper), "still signed in here");
    assert_eq!(local.active_stage.as_deref(), Some("final"));
    assert!(!local.accepting_readouts);
}

async fn submit_batch(services: &Arc<Services>, event: &Event, uid: &str, changes: Vec<Value>) -> (StatusCode, Value) {
    req(services, "POST", &format!("/api/events/{}/queue/batch", event.id), Some(uid), Some(json!({ "changes": changes }))).await
}

#[tokio::test]
async fn a_bulk_act_at_the_venue_is_one_request_applied_in_order() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();

    let (status, answer) = submit_batch(
        &venue.finish,
        &venue.event,
        "alice",
        vec![
            entry_with_id("i-1", "anna-1", "Ana"),
            edit_of("i-2", "anna-1", "Anna"),
            entry_with_id("i-3", "bea-1", "Bea"),
            nameless_create("i-4", "x-1"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "got {answer}");
    let statuses: Vec<&str> =
        answer["receipts"].as_array().unwrap().iter().map(|r| r["status"].as_str().unwrap()).collect();
    assert_eq!(statuses, ["applied", "applied", "applied", "rejected"], "a refusal is its own receipt");
    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Anna", "Bea"]);

    // Sent again after a lost answer: the same receipts, nothing twice.
    let (_, again) = submit_batch(&venue.finish, &venue.event, "alice", vec![entry_with_id("i-1", "anna-1", "Ana")]).await;
    assert_eq!(again["receipts"][0]["status"], "applied");
    assert_eq!(names_on(&venue.finish, &venue.event).await, vec!["Anna", "Bea"]);
}

#[tokio::test]
async fn a_bulk_act_from_far_away_waits_in_the_queue_in_order() {
    let venue = venue_with_a_cloud().await;
    let mut master = agent(&venue);
    master.claim(&venue.finish, &venue.event).await.unwrap();
    venue
        .cloud
        .events
        .set_member(&venue.event.id, "wanda", crate::rbac::Role::Viewer, &Actor::user("alice"))
        .await
        .unwrap();

    let (status, answer) = submit_batch(
        &venue.cloud,
        &venue.event,
        "alice",
        vec![entry_with_id("i-1", "anna-1", "Ana"), edit_of("i-2", "anna-1", "Anna")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "got {answer}");
    assert_eq!(answer["receipts"][1]["status"], "pending");
    let report = master.tick(&venue.finish, &venue.event).await.unwrap();
    assert_eq!(report.applied, 2, "{report:?}");
    assert_eq!(names_on(&venue.cloud, &venue.event).await, vec!["Anna"]);

    // Somebody who may not write gets a refusal per change, not a batch that half went in.
    let (status, answer) = submit_batch(&venue.cloud, &venue.event, "wanda", vec![entry("i-w", "Wanda")]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["receipts"][0]["status"], "rejected");
    assert_eq!(answer["receipts"][0]["error"], "not allowed");
}
