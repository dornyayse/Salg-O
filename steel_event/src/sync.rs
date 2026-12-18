//! What a machine should be doing about an event right now, and the loop that does it.
//!
//! Two agents exist — [`master_agent`](crate::master_agent) for the machine running an
//! event, [`follower_agent`](crate::follower_agent) for every other one — and a machine
//! is not permanently either. It claims the race, hands it on, is taken off it, gets it
//! back. This is the part that notices, and switches.
//!
//! # The lease decides, not a local setting
//!
//! A machine does not decide for itself that it is the master: it asks the cloud, which
//! holds the one record of who is in charge, and does whatever that record says. Somebody
//! pressing "run this event" in the interface claims it *there*, and this loop notices on
//! its next pass and starts mastering. Somebody releasing it, or an owner moving the race
//! to another laptop, is noticed the same way.
//!
//! The alternative — a local switch saying "I am the master" — has a failure that this
//! does not: two machines with the switch on. The lease cannot be held twice, so asking
//! it means the question always has one answer.
//!
//! # Not being able to ask is not an answer
//!
//! When the cloud cannot be reached, the mode does not change. A master that loses its
//! internet keeps running the race — that is the entire point of a master — and a
//! follower keeps following the machine it was following, over the venue's network, even
//! after a restart (`{slug}:followed`). A machine that has really died is taken off the race
//! by a person (`docs/RACE_DAY_SYNC.md`, *Failure cases*), not by this loop.

use std::time::Duration;

use anyhow::Result;

use crate::api::MasterState;

/// What this machine is doing about one event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncMode {
    /// This machine holds the claim: apply what clients queued, push the result up.
    Master,
    /// Another machine holds it: copy from it, and hand it anything wanted changed.
    Follower {
        /// Where that machine can be reached directly, when it published an address.
        lan_url: Option<String>,
        instance_id: String,
    },
    /// Nobody is running the event, so the cloud is authoritative and clients write to
    /// it directly. There is nothing to copy and nothing to relay.
    Idle,
}

/// What the lease says this machine should be doing.
pub fn mode_for(state: &MasterState, instance_id: &str) -> SyncMode {
    match &state.master {
        Some(master) if master.instance_id == instance_id => SyncMode::Master,
        Some(master) => SyncMode::Follower {
            lan_url: master.lan_url.clone(),
            instance_id: master.instance_id.clone(),
        },
        None => SyncMode::Idle,
    }
}

/// How this machine reaches the cloud, and what to call itself.
#[derive(Debug, Clone)]
pub struct SyncConfig {
    /// Base URL of the steel_online deployment, e.g. `https://steel.example`.
    pub cloud_url: String,
    /// Stable across restarts: it is both the fencing identity of a claim and the id this
    /// machine is known by on a master's follower roll.
    pub instance_id: String,
    pub instance_name: String,
    /// Where other machines on the venue network can reach this one. `None` keeps
    /// everyone on the cloud queue, which is right for a machine behind a firewall.
    pub lan_url: Option<String>,
    /// How often to take a pass. Well inside the lease's TTL, so a machine that has lost
    /// the race finds out long before anyone acts on its copy.
    pub interval: Duration,
    /// Whether this machine is switched offline right now — [`crate::cloud_choice::is_offline`]
    /// for the app; a test that builds its own configuration says never, rather than
    /// sharing one process-wide switch with a test that flips it.
    pub offline: fn() -> bool,
}

impl SyncConfig {
    /// A configuration from the environment, or `None` when no cloud is configured.
    ///
    /// A cloud being configured at all is what turns this on — `STEEL_CLOUD_URL`, or a
    /// deployment chosen on this machine (see [`crate::cloud_choice`]). Without one a
    /// steel_app is a single machine with a local database and no opinions about
    /// anybody else's copy, which is a perfectly good way to run a small race.
    pub fn from_env(instance_id: &str) -> Option<Self> {
        let cloud_url = crate::cloud_choice::resolved()?;
        Some(Self::with_cloud(instance_id, cloud_url))
    }

    /// As [`Self::from_env`], but **standing by** rather than absent when there is no cloud
    /// yet: an empty `cloud_url`, which [`run`] treats as "nothing to sync with" and leaves
    /// the moment one is chosen on this machine. For steel_app, which can be pointed at a
    /// deployment while it runs — a phone has no environment, so a fresh one starts with no
    /// cloud, and a loop that was never started could not notice the choice until a restart.
    pub fn standing_by(instance_id: &str) -> Self {
        Self::with_cloud(instance_id, crate::cloud_choice::resolved().unwrap_or_default())
    }

    fn with_cloud(instance_id: &str, cloud_url: String) -> Self {
        Self {
            cloud_url,
            instance_id: instance_id.to_owned(),
            // A name a person recognises: `machine_name` says how it is found.
            instance_name: crate::machine_name::machine_name(instance_id),
            lan_url: std::env::var("STEEL_LAN_URL").ok().filter(|u| !u.trim().is_empty()),
            interval: std::env::var("STEEL_SYNC_INTERVAL_SECONDS")
                .ok()
                .and_then(|s| s.parse().ok())
                .map(Duration::from_secs)
                .unwrap_or(Duration::from_secs(10)),
            offline: crate::cloud_choice::is_offline,
        }
    }

    /// Where a follower should try to send things, in order: the master's own address on
    /// the venue network first, then the cloud.
    fn endpoints(&self, lan_url: Option<&str>) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(lan) = lan_url.filter(|u| !u.trim().is_empty()) {
            out.push(lan.to_owned());
        }
        out.push(self.cloud_url.clone());
        out
    }
}

/// Runs one event on this machine, in whichever role the lease gives it.
pub struct EventSync {
    config: SyncConfig,
    event: crate::event::Event,
    master: crate::master_agent::MasterAgent<crate::master_agent::HttpCloud>,
    /// Rebuilt when the machine in charge changes, because the address to pull from and
    /// the cursor that means anything both belong to *that* master.
    follower: Option<(String, crate::follower_agent::FollowerAgent<crate::follower_agent::HttpMaster>)>,
    /// The role this machine was in on the last pass, so a change of role is logged once
    /// rather than every time round.
    mode: Option<SyncMode>,
    token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// When the event document's members and grants were last taken from the cloud.
    access_at: Option<std::time::Instant>,
    /// When this machine last fetched its hosted race's club members; `None` when it is not
    /// keeping them.
    hosted_at: Option<std::time::Instant>,
    /// This machine's venue pass for the race, read from its database each pass
    /// (`venue_pass.rs`), so a pass signed in or forgotten takes effect on the next one.
    pass: std::sync::Arc<std::sync::RwLock<Option<String>>>,
}

/// The machine this one last followed for an event.
type Followed = crate::api::FollowedMachine;

/// The machine this one last followed for an event, if it follows one. Best effort.
pub(crate) async fn followed(services: &crate::services::Services, event_slug: &str) -> Option<Followed> {
    services.events.core().get::<Followed>(&followed_namespace(event_slug), FOLLOWED_KEY).await.ok().flatten()
}

fn followed_namespace(event_slug: &str) -> String {
    format!("{event_slug}:followed")
}

const FOLLOWED_KEY: &str = "master";

/// How often a machine following or running a race takes the cloud's members and grants.
const ACCESS_EVERY: Duration = Duration::from_secs(60);

/// What one pass did, in whichever role it was taken.
#[derive(Debug, Clone)]
pub enum SyncOutcome {
    Master(crate::master_agent::TickReport),
    Follower(crate::follower_agent::FollowReport),
    Idle,
    /// The cloud could not be asked. The mode is unchanged and nothing was done.
    Unreachable(String),
}

impl EventSync {
    pub fn new(
        config: SyncConfig,
        event: crate::event::Event,
        token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>,
    ) -> Self {
        let cloud_token = token.clone();
        let master = crate::master_agent::MasterAgent::new(
            crate::master_agent::HttpCloud::new(config.cloud_url.clone(), move || cloud_token()),
            crate::master_agent::AgentIdentity {
                instance_id: config.instance_id.clone(),
                instance_name: config.instance_name.clone(),
                lan_url: config.lan_url.clone(),
            },
        );
        // Each collection waits at the cloud for up to one interval, so a change made far
        // away lands within a second or two. The loop's ticker delays rather than bursts, so
        // a pass that waited is followed straight away by the next and the heartbeat keeps
        // to about one interval.
        let mut master = master;
        master.set_offline_check(config.offline);
        master.set_long_poll(
            config.interval.as_secs().clamp(1, crate::master_http::LONG_POLL_MAX_SECONDS),
        );
        Self { config, event, master, follower: None, mode: None, token, access_at: None, hosted_at: None, pass: Default::default() }
    }

    /// One pass in whichever role the cloud says this machine has.
    #[tracing::instrument(level = "debug", name = "sync", skip_all, fields(event = %self.event.slug))]
    pub async fn tick(&mut self, services: &crate::services::Services) -> Result<SyncOutcome> {
        use crate::master_agent::CloudApi;

        // Switched offline: not a word to the cloud from this pass on — the supervising loop
        // notices within an interval and stands the task down, but a pass already queued
        // would otherwise heartbeat and push in between. A follower still copies over the
        // venue's network, as with the cloud unreachable.
        if (self.config.offline)() {
            return self.follow_without_the_cloud(services, "switched offline".to_owned()).await;
        }
        let pass = crate::venue_pass::held(services.events.core(), &self.event.slug).await.map(|p| p.token);
        if let Ok(mut held) = self.pass.write() {
            *held = pass;
        }

        // **Catching up** on the race this machine runs — its last push unanswered: the
        // heartbeat says who holds the race as well as asking first would, so the pass goes
        // straight to it and the backlog goes up a round trip sooner (`MasterAgent::catching_up`).
        if matches!(self.mode, Some(SyncMode::Master))
            && self.master.catching_up()
            && !std::env::var("STEEL_SYNC_CATCH_UP").is_ok_and(|v| v.eq_ignore_ascii_case("off"))
        {
            let report = self.master.tick(services, &self.event).await?;
            return Ok(SyncOutcome::Master(report));
        }

        let state = match self.master.cloud().state(&self.event.id).await {
            Ok(state) => state,
            // Not an error to propagate: the loop that would stop is the one that notices
            // the cloud coming back. And not an answer: a follower goes on copying from the
            // machine it was following — over the venue's network, which is the one still up.
            Err(e) => return self.follow_without_the_cloud(services, format!("{e:#}")).await,
        };

        // This machine's own copy, which the venue changes — the round the finish is on, the
        // members just taken from the cloud — rather than the one this task started with.
        if let Some(fresh) = services.events.get(&self.event.id).await? {
            self.event = fresh;
        }

        let mode = mode_for(&state, &self.config.instance_id);
        if !matches!(mode, SyncMode::Idle) && self.access_at.is_none_or(|at| at.elapsed() >= ACCESS_EVERY) {
            self.access_at = Some(std::time::Instant::now());
            match self.master.refresh_access(services, &self.event).await {
                Ok(true) => {
                    if let Some(fresh) = services.events.get(&self.event.id).await? {
                        self.event = fresh;
                    }
                }
                Ok(false) => {}
                // A helper's laptop signed in as somebody who may not read the document is
                // an ordinary case, not a fault: its members stay as they were.
                Err(e) => tracing::debug!(event = %self.event.slug, "could not take the cloud's members: {e:#}"),
            }
        }
        // The host keeps its race's qualifying club members, for when the venue's internet
        // goes; nobody else keeps them, and the host drops them when it stops hosting
        // (`crate::hosted_roles`).
        if matches!(mode, SyncMode::Master) {
            if self.hosted_at.is_none_or(|at| at.elapsed() >= ACCESS_EVERY) {
                self.hosted_at = Some(std::time::Instant::now());
                match self.master.cloud().org_roles(&self.event.id).await {
                    Ok(roles) => {
                        if let Err(e) = crate::hosted_roles::keep(services.events.core(), &self.event.id, roles).await {
                            tracing::warn!(event = %self.event.slug, "could not keep the race's club members: {e:#}");
                        }
                    }
                    Err(e) => tracing::debug!(event = %self.event.slug, "could not take the race's club members: {e:#}"),
                }
            }
        } else if self.hosted_at.take().is_some() {
            if let Err(e) = crate::hosted_roles::forget(services.events.core(), &self.event.id).await {
                tracing::warn!(event = %self.event.slug, "could not drop the race's club members: {e:#}");
            }
        }
        // Only when it changes. A line every pass would bury the one that matters — the
        // pass where this machine started or stopped running the race.
        if self.mode.as_ref() != Some(&mode) {
            tracing::info!(event = %self.event.slug, ?mode, was = ?self.mode, "role changed");
            self.mode = Some(mode.clone());
        }

        match mode {
            SyncMode::Master => {
                let report = self.master.tick(services, &self.event).await?;
                Ok(SyncOutcome::Master(report))
            }
            SyncMode::Follower { lan_url, instance_id } => {
                self.stand_down(services).await?;
                self.hand_on_held(services).await;
                if let Some(master) = &state.master {
                    self.remember_followed(services, master).await;
                }
                self.ensure_follower(&instance_id, lan_url.as_deref());
                let event = self.event.clone();
                let follower = &mut self.follower.as_mut().expect("just built").1;
                Ok(SyncOutcome::Follower(follower.tick(services, &event).await?))
            }
            SyncMode::Idle => {
                self.stand_down(services).await?;
                self.hand_on_held(services).await;
                self.follower = None;
                Ok(SyncOutcome::Idle)
            }
        }
    }

    /// A pass with no cloud to ask: copy from the machine this one was following, if it was
    /// following one — remembered across a restart, since a laptop rebooted at a venue with no
    /// uplink still knows where the race is running.
    async fn follow_without_the_cloud(
        &mut self,
        services: &crate::services::Services,
        why: String,
    ) -> Result<SyncOutcome> {
        if self.follower.is_none() && self.mode.is_none()
            && let Some(followed) = followed(services, &self.event.slug).await
        {
            self.ensure_follower(&followed.instance_id, followed.lan_url.as_deref());
            self.mode = Some(SyncMode::Follower { lan_url: followed.lan_url, instance_id: followed.instance_id });
        }
        if !matches!(self.mode, Some(SyncMode::Follower { .. })) {
            return Ok(SyncOutcome::Unreachable(why));
        }
        let event = self.event.clone();
        let Some((_, follower)) = self.follower.as_mut() else {
            return Ok(SyncOutcome::Unreachable(why));
        };
        Ok(SyncOutcome::Follower(follower.tick(services, &event).await?))
    }

    /// Writes down which machine this one follows, for [`follow_without_the_cloud`] after a
    /// restart. Untracked: bookkeeping about copying, not the race. Best effort.
    async fn remember_followed(&self, services: &crate::services::Services, master: &crate::api::MasterInfo) {
        let followed = Followed {
            instance_id: master.instance_id.clone(),
            instance_name: master.instance_name.clone(),
            lan_url: master.lan_url.clone(),
        };
        let namespace = followed_namespace(&self.event.slug);
        let core = services.events.core();
        if core.get::<Followed>(&namespace, FOLLOWED_KEY).await.ok().flatten().as_ref() != Some(&followed)
            && let Err(e) = core.set_untracked(&namespace, FOLLOWED_KEY, &followed).await
        {
            tracing::debug!(event = %self.event.slug, "could not note which machine runs the race: {e:#}");
        }
    }

    /// Gives up a claim this machine's own store still believes in.
    ///
    /// The master loop closes its session when a *tick* finds it has lost the race. A
    /// machine that was switched off while holding the event never gets that tick: it
    /// comes back, discovers on its first pass that somebody else is running the race,
    /// and would otherwise leave its own period of mastership open forever — which is
    /// the state a person reads when they ask what happened to the changes it is still
    /// holding.
    async fn stand_down(&self, services: &crate::services::Services) -> Result<()> {
        let held = services
            .master
            .get(&self.event.slug)
            .await?
            .is_some_and(|lease| {
                lease.instance_id == self.config.instance_id && lease.released_at.is_none()
            });
        if held {
            tracing::info!(
                event = %self.event.slug,
                "another machine is running this event; standing down locally"
            );
            services.master.abandon(&self.event.slug, &crate::audit::Actor::system()).await?;
        }
        Ok(())
    }

    /// Card reads held here while the race changed hands, to the cloud now that it is not
    /// this machine's. A failure is a line in the log and another try next pass.
    async fn hand_on_held(&self, services: &crate::services::Services) {
        if let Err(e) = self.master.hand_on_held(services, &self.event).await {
            tracing::warn!(event = %self.event.slug, "could not hand on card reads held here: {e:#}");
        }
    }

    /// The follower agent pointed at the machine currently in charge, built once and kept
    /// while that machine stays in charge — its cursor is the copy's whole state.
    fn ensure_follower(&mut self, instance_id: &str, lan_url: Option<&str>) {
        if self.follower.as_ref().is_none_or(|(held, _)| held != instance_id) {
            let identity = crate::follower_agent::FollowerIdentity {
                client_id: self.config.instance_id.clone(),
                client_name: self.config.instance_name.clone(),
            };
            let token = self.token.clone();
            let pass = self.pass.clone();
            let api = crate::follower_agent::HttpMaster::new(
                self.config.endpoints(lan_url),
                identity.clone(),
                move || token(),
            )
            .with_venue_pass(self.config.cloud_url.clone(), move || pass.read().ok().and_then(|p| p.clone()));
            self.follower = Some((
                instance_id.to_owned(),
                crate::follower_agent::FollowerAgent::new(api, identity),
            ));
        }
    }
}

/// Keeps every event this machine knows about in step, for as long as it is dropped.
///
/// A supervisor: each pass it lists the events and makes sure each has a task of its own
/// ([`race_task`]), stops the tasks of events that went, and rebuilds them all when the cloud
/// changes. One task per race because a pass may wait — a borrower's collection is a long
/// poll — and with one loop over every event, a wait on one race delayed every other.
pub async fn run(
    services: std::sync::Arc<crate::services::Services>,
    mut config: SyncConfig,
    token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>,
) {
    let mut tasks: std::collections::HashMap<String, RaceTask> = std::collections::HashMap::new();
    let mut ticker = tokio::time::interval(config.interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        ticker.tick().await;

        // Somebody may have pointed this machine at a different deployment since the last
        // pass. Every task's `EventSync` captured the old address when it was built — the
        // agent holds an `HttpCloud` pointed at it — so the answer is to stop them and let
        // the loop below start them again against the new one. Doing it here rather than
        // making the switch restart the process means a machine that is mid-race keeps its
        // database, its lease and its window; what changes is who it talks to.
        //
        // A cloud disappearing entirely (the choice cleared, nothing in the environment)
        // is the same event: the tasks go, and nothing restarts them until there is
        // somewhere to sync with.
        let changed = match crate::cloud_choice::resolved() {
            Some(now) if now != config.cloud_url => {
                tracing::info!(from = %config.cloud_url, to = %now, "the cloud changed; rebuilding");
                config.cloud_url = now;
                true
            }
            None if !config.cloud_url.is_empty() => {
                tracing::info!(was = %config.cloud_url, "no cloud is configured any more; standing down");
                config.cloud_url.clear();
                true
            }
            _ => false,
        };
        if changed {
            // Waited for, so two tasks never sync one race at once: each finishes the pass
            // it is in — a pass is not cut off half way through applying a change.
            for (_, task) in tasks.drain() {
                task.stop().await;
            }
        }
        if config.cloud_url.is_empty() {
            continue;
        }

        let events = match services.events.list().await {
            Ok(events) => events,
            Err(e) => {
                tracing::warn!("could not list events to sync: {e:#}");
                continue;
            }
        };
        // An event removed from this machine stops being synced; its task goes with it.
        let gone: Vec<String> =
            tasks.keys().filter(|id| !events.iter().any(|e| &e.id == *id)).cloned().collect();
        for id in gone {
            if let Some(task) = tasks.remove(&id) {
                task.stop().await;
            }
        }
        // A task that ended — it panicked — is started again rather than leaving its race
        // unsynced until a restart.
        tasks.retain(|id, task| {
            let alive = !task.handle.is_finished();
            if !alive {
                tracing::warn!(event = %id, "the sync task for this event stopped; starting it again");
            }
            alive
        });

        for event in events {
            // An event that was created to stay here is stepped over entirely: not
            // pushed, not claimed, not looked up. The cloud has never heard of it, so a
            // pass would be a request that fails every time and a warning every minute
            // about a race that is working perfectly.
            if event.local_only || tasks.contains_key(&event.id) {
                continue;
            }

            // Whether this build can open the event at all. Nothing can be done about it
            // here — the formats are in the binary — but a machine quietly syncing a race
            // it cannot show anybody is worth a line in the log before somebody finds out
            // at the download tent.
            if !crate::format_check::check_event(&event).ready {
                tracing::debug!(
                    event = %event.id,
                    "this build does not carry a format this event runs; it needs updating"
                );
            }

            tasks.insert(
                event.id.clone(),
                race_task(services.clone(), config.clone(), event, token.clone()),
            );
        }
    }
}

/// One race's sync task, and the flag that ends it after the pass it is in.
struct RaceTask {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    wake: std::sync::Arc<tokio::sync::Notify>,
    handle: tokio::task::JoinHandle<()>,
}

impl RaceTask {
    async fn stop(self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        self.wake.notify_one();
        let _ = self.handle.await;
    }
}

/// How soon a pass the cloud did not answer is tried again, at first.
const RETRY_FIRST: std::time::Duration = std::time::Duration::from_secs(1);
/// And at most, however long nothing has answered: a link that comes back after a long drop-out
/// is used within this, rather than within a whole interval. A pass with nothing to say costs a
/// request that fails at once.
const RETRY_MOST: std::time::Duration = std::time::Duration::from_secs(3);

/// Passes over one race, one interval apart, until told to stop.
fn race_task(
    services: std::sync::Arc<crate::services::Services>,
    config: SyncConfig,
    event: crate::event::Event,
    token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>,
) -> RaceTask {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wake = std::sync::Arc::new(tokio::sync::Notify::new());
    let (stopping, woken) = (stop.clone(), wake.clone());
    let handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(config.interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let interval = config.interval;
        let mut sync = EventSync::new(config, event.clone(), token);
        let mut retry = RETRY_FIRST;
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                _ = woken.notified() => {}
            }
            if stopping.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            let outcome = sync.tick(&services).await;
            // The wait ended early — a change, or the lease moving: wait again now
            // (`TickReport::again`).
            // A floor all the same: a cloud answering at once every time — changes it keeps
            // handing back, a server without the long poll — costs four passes a second at
            // most, never a loop.
            if matches!(&outcome, Ok(SyncOutcome::Master(r)) if r.again) {
                ticker.reset_after(std::time::Duration::from_millis(250));
            }
            // A pass the cloud did not answer is tried again soon, backing off to three seconds:
            // a dropped uplink that comes back is used within a second or two rather than up to
            // a whole interval later.
            if matches!(&outcome, Err(_) | Ok(SyncOutcome::Unreachable(_))) {
                ticker.reset_after(retry.min(interval));
                retry = (retry * 2).min(RETRY_MOST).min(interval);
            } else {
                retry = RETRY_FIRST;
            }
            report(&event, outcome);
        }
    });
    RaceTask { stop, wake, handle }
}

/// Logs what one pass did.
fn report(event: &crate::event::Event, outcome: Result<SyncOutcome>) {
    match outcome {
        Ok(SyncOutcome::Master(report)) if report.lost => {
            tracing::info!(
                event = %event.id,
                why = report.lost_because.as_deref().unwrap_or("the claim lapsed"),
                "this machine is no longer running the event"
            );
        }
        Ok(SyncOutcome::Master(report)) => tracing::debug!(
            event = %event.id,
            applied = report.applied,
            pushed = report.pushed,
            pruned = report.pruned,
            "mastered one pass"
        ),
        Ok(SyncOutcome::Follower(report)) => tracing::debug!(
            event = %event.id,
            copied = report.copied,
            relayed = report.relayed,
            behind = report.behind,
            "followed one pass"
        ),
        Ok(SyncOutcome::Idle) => {}
        Ok(SyncOutcome::Unreachable(why)) => {
            tracing::debug!(event = %event.id, %why, "the cloud could not be asked")
        }
        Err(e) => tracing::warn!(event = %event.id, "sync pass failed: {e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::MasterInfo;

    fn state(instance: Option<&str>, lan: Option<&str>) -> MasterState {
        MasterState {
            master: instance.map(|instance_id| MasterInfo {
                accepts_cloud_changes: true,
                epoch: 3,
                session_id: "s-1".to_owned(),
                instance_id: instance_id.to_owned(),
                instance_name: format!("{instance_id} laptop"),
                lan_url: lan.map(str::to_owned),
                claimed_by: "uid-anna".to_owned(),
                claimed_by_name: None,
                claimed_at: "2026-08-15T09:00:00Z".to_owned(),
                expires_in_seconds: 80,
                awaiting_first_heartbeat: false,
                heard_seconds_ago: 0,
                phase: Default::default(),
            }),
            queue_path: "/api/events/e-1/queue".to_owned(),
            is_master: false,
            head_seq: 12,
            follows: None,
        }
    }

    #[test]
    fn the_lease_decides_the_role() {
        assert_eq!(mode_for(&state(Some("laptop-a"), None), "laptop-a"), SyncMode::Master);
        assert_eq!(
            mode_for(&state(Some("laptop-b"), Some("http://192.168.1.9:1421")), "laptop-a"),
            SyncMode::Follower {
                lan_url: Some("http://192.168.1.9:1421".to_owned()),
                instance_id: "laptop-b".to_owned(),
            }
        );
        // Nobody in charge: the cloud is authoritative and there is nothing to copy.
        assert_eq!(mode_for(&state(None, None), "laptop-a"), SyncMode::Idle);
    }

    #[test]
    fn a_follower_tries_the_venue_network_before_the_internet() {
        let config = SyncConfig {
            cloud_url: "https://steel.example".to_owned(),
            instance_id: "laptop-b".to_owned(),
            instance_name: "start tent".to_owned(),
            lan_url: None,
            interval: Duration::from_secs(10),
            offline: || false,
        };
        assert_eq!(
            config.endpoints(Some("http://192.168.1.9:1421")),
            ["http://192.168.1.9:1421", "https://steel.example"]
        );
        // A master that published no address leaves only the cloud, which is the right
        // answer rather than an error: the change still gets there, just the long way.
        assert_eq!(config.endpoints(None), ["https://steel.example"]);
        assert_eq!(config.endpoints(Some("   ")), ["https://steel.example"]);
    }

    /// A fake cloud whose `master` route hangs for one event and answers at once for others,
    /// counting the quick answers.
    async fn cloud_hanging_on(slow: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use axum::{Router, extract::Path, routing::get};
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = hits.clone();
        let app = Router::new().route(
            "/api/events/{eid}/master",
            get(move |Path(eid): Path<String>| {
                let counted = counted.clone();
                async move {
                    if eid == slow {
                        tokio::time::sleep(Duration::from_secs(3600)).await;
                    } else {
                        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    axum::Json(serde_json::json!({ "queue_path": "", "is_master": false, "head_seq": 0 }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, hits)
    }

    #[tokio::test]
    async fn a_race_waiting_at_the_cloud_does_not_hold_up_the_others() {
        let (services, _dir) = crate::master_http::tests::services_named("laptop-a");
        let (cloud_url, hits) = cloud_hanging_on("slow").await;
        let config = SyncConfig {
            cloud_url,
            instance_id: "laptop-a".to_owned(),
            instance_name: "finish".to_owned(),
            lan_url: None,
            interval: Duration::from_millis(100),
            offline: || false,
        };
        let token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync> = std::sync::Arc::new(|| None);
        let event = |id: &str| {
            serde_json::from_value::<crate::event::Event>(serde_json::json!({
                "id": id, "slug": id, "name": id, "created_at": "2026-08-15T09:00:00Z",
                "created_by": "alice",
            }))
            .unwrap()
        };
        let slow = race_task(services.clone(), config.clone(), event("slow"), token.clone());
        let quick = race_task(services.clone(), config, event("quick"), token);

        tokio::time::sleep(Duration::from_millis(800)).await;
        assert!(
            hits.load(std::sync::atomic::Ordering::SeqCst) >= 4,
            "the quick race kept its rhythm while the other hung"
        );
        quick.stop().await;
        slow.handle.abort();
    }
}
