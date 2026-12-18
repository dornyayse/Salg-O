//! Work too long to hold a browser open for.
//!
//! Inventing a field is a hundred and eighty writes; drawing a start list is seventy deletes and
//! seventy creates. With the browser driving that loop one request at a time, a reload — or a
//! phone locking, a tab closing, a lift — stopped it wherever it had got to, leaving half a field
//! with no record that anything had been in flight and no way to finish but to start again and
//! get duplicates. So the loop moves here and the browser gets a job to watch.
//!
//! **Not a shortcut past anything.** Every operation goes through the same
//! [`write_doc`](crate::plugin_http::write_doc) and
//! [`delete_doc_inner`](crate::plugin_http::delete_doc_inner) the HTTP routes call, so `validate`
//! runs on every document, the audit entry is written and replication records it — only the
//! process running the loop changed. A bulk path that skipped validation would be the fastest way
//! to get documents into a race its own format would have rejected.
//!
//! Every write carries one [`Operation`](crate::audit::Operation), so a job of two hundred writes
//! is **one line in the history and one press to undo**.
//!
//! **Restarting.** A job is state on a server that can be redeployed mid-race.
//! [`JobStore::sweep_running`] turns anything left `Running` into `Interrupted` at start-up,
//! keeping the count of what it had done, and deliberately does **not** resume: the operation in
//! flight when the process died may or may not have committed, and re-running it would put a
//! competitor in a race twice without anybody asking. Retry enqueues only `operations[done..]`.
//!
//! **Stored `set_untracked`**, in a per-event namespace, for [`crate::activity`]'s reason: a job
//! records the *copying*, not the race, and a progress counter in the change trail would bury a
//! morning's work under a hundred ticks of a number nobody reads back.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use steel_core::Core;

use crate::audit::{Actor, Operation};
use crate::http_error::ApiError;
use crate::services::Services;

/// Where one event's jobs live. Untracked; see the module docs.
fn jobs_namespace(event_slug: &str) -> String {
    format!("{event_slug}:_jobs")
}

/// How often progress is written back while a job runs.
///
/// Not per operation. A write per write would double what a job costs on Redis, for a
/// number a person glances at every few seconds — and the queue polls, so a counter that
/// is at most twenty-five behind is indistinguishable from an exact one at the speed
/// anybody reads it. The final count is always written, so the total is never approximate.
const PROGRESS_EVERY: usize = 25;

/// How many finished jobs an event keeps before the oldest are dropped.
const KEEP_FINISHED: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    /// Accepted, not started. Brief — the runner is spawned as it is written.
    Queued,
    Running,
    Done,
    /// An operation was refused. The message is the plugin's or the store's, verbatim.
    Failed,
    /// The server stopped while it was running. See the module docs on why it is not
    /// resumed by itself.
    Interrupted,
}

impl JobStatus {
    /// Whether this job is still going to change something.
    pub fn is_live(self) -> bool {
        matches!(self, JobStatus::Queued | JobStatus::Running)
    }
}

/// One write a job is going to make.
///
/// Deliberately the same three shapes the data routes offer, plus card reads. A job that
/// could express something the HTTP API cannot would be a way to reach past the rules
/// those routes enforce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum JobOperation {
    Create { plugin_id: String, collection: String, doc: Value },
    Update { plugin_id: String, collection: String, id: String, doc: Value },
    Delete { plugin_id: String, collection: String, id: String },
    /// Card reads, through the host's own replicating funnel rather than a collection —
    /// a card read belongs to the event, not to the plugin that interprets it, and one
    /// recorded here has to reach every follower's copy.
    Readouts { readouts: Vec<crate::readout::SiReadout> },
}

impl JobOperation {
    /// How many writes this counts as, for the progress the person is watching.
    ///
    /// A batch of readouts is one operation and one request but a hundred and seventy
    /// cards, and a progress bar that jumped from 0 to 1 of 1 while the server worked for
    /// ten seconds would be worse than no progress bar.
    fn weight(&self) -> usize {
        match self {
            JobOperation::Readouts { readouts } => readouts.len().max(1),
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub event_id: String,
    pub event_slug: String,
    /// What the queue calls it — "Inventing 180 entries". The plugin's or the host's
    /// words, already translated by whoever asked for the job, because the server has no
    /// idea what language the person watching reads.
    pub label: String,
    pub status: JobStatus,
    /// Total weight, not `operations.len()` — see [`JobOperation::weight`].
    pub total: usize,
    /// How much of that weight is committed. Persisted rather than derived, because it is
    /// what a Retry resumes from after the process that knew died.
    pub done: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whose act this is. The job writes as them, so the history names a person and not
    /// "the server".
    pub actor_uid: String,
    /// Shared by every write the job makes, so the whole thing is one line in the history.
    pub operation_id: String,
    /// The work, in order. Kept whole after the job finishes so a Retry has something to
    /// resume from and so a failure can say what it was doing.
    pub operations: Vec<JobOperation>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

impl Job {
    /// What the statistics call it: the kind of record its work writes — `job.competitors`,
    /// `job.readouts` — since its label is translated prose.
    pub fn stats_name(&self) -> String {
        let what = match self.operations.first() {
            Some(JobOperation::Create { collection, .. })
            | Some(JobOperation::Update { collection, .. })
            | Some(JobOperation::Delete { collection, .. }) => collection.as_str(),
            Some(JobOperation::Readouts { .. }) => "readouts",
            _ => "other",
        };
        format!("job.{what}")
    }

    pub fn new(
        event: &crate::event::Event,
        actor_uid: impl Into<String>,
        label: impl Into<String>,
        operations: Vec<JobOperation>,
    ) -> Self {
        let total = operations.iter().map(JobOperation::weight).sum();
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            event_id: event.id.clone(),
            event_slug: event.slug.clone(),
            label: label.into(),
            status: JobStatus::Queued,
            total,
            done: 0,
            error: None,
            actor_uid: actor_uid.into(),
            operation_id: uuid::Uuid::new_v4().simple().to_string(),
            operations,
            created_at: chrono::Utc::now().to_rfc3339(),
            finished_at: None,
        }
    }

    /// The work this job has not committed, for a Retry.
    ///
    /// Walks by weight rather than by index: a readouts batch counts for its cards, so the
    /// two have to be reconciled to find where to pick up. A batch that was half applied
    /// is repeated whole — the readouts route upserts by id, so replaying one is the same
    /// answer twice rather than two cards.
    fn remaining(&self) -> Vec<JobOperation> {
        let mut seen = 0;
        let mut out = Vec::new();
        for operation in &self.operations {
            let weight = operation.weight();
            if seen + weight > self.done {
                out.push(operation.clone());
            }
            seen += weight;
        }
        out
    }
}

/// The jobs of every event on this server.
#[derive(Clone)]
pub struct JobStore {
    core: Core,
}

impl JobStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    pub async fn get(&self, event_slug: &str, id: &str) -> Result<Option<Job>> {
        self.core.get(&jobs_namespace(event_slug), id).await
    }

    /// Writes a job as it stands. `pub(crate)` rather than private so a test can put one
    /// into the state a killed process would have left behind — the only way to exercise
    /// the restart path without killing a process.
    ///
    /// `cargo check` without `--tests` reports this as never used, and it is not: the only
    /// caller is a test, which is the whole reason it is not private.
    #[cfg(test)]
    pub(crate) async fn record(&self, job: &Job) -> Result<()> {
        self.put(job).await
    }

    async fn put(&self, job: &Job) -> Result<()> {
        self.core
            .set_untracked(&jobs_namespace(&job.event_slug), &job.id, job)
            .await
    }

    pub async fn remove(&self, event_slug: &str, id: &str) -> Result<()> {
        self.core.delete_untracked(&jobs_namespace(event_slug), id).await
    }

    /// One event's jobs: live ones first, then the most recently finished.
    ///
    /// That order is the reading order of the thing this feeds — a queue is opened to see
    /// what is happening now, and only then what just happened.
    pub async fn list(&self, event_slug: &str) -> Result<Vec<Job>> {
        let pairs = self
            .core
            .get_by_prefix::<Job>(&jobs_namespace(event_slug), "", "$")
            .await?;
        let mut out: Vec<Job> = pairs.into_iter().map(|(_, v)| v).collect();
        out.sort_by(|a, b| {
            b.status
                .is_live()
                .cmp(&a.status.is_live())
                .then(b.created_at.cmp(&a.created_at))
        });
        Ok(out)
    }

    /// Records a job and starts it.
    ///
    /// The `Arc<Services>` is what the spawned task holds: it needs the plugin host, the
    /// event store and the replication log for the whole run, which may outlive the
    /// request that asked for it — the point of the exercise.
    pub async fn enqueue(&self, services: Arc<Services>, job: Job) -> Result<Job> {
        self.put(&job).await?;
        self.prune(&job.event_slug).await;

        let id = job.id.clone();
        let slug = job.event_slug.clone();
        let (name, event_id) = (job.stats_name(), job.event_id.clone());
        tokio::spawn(async move {
            let started = std::time::Instant::now();
            let result = run(&services, &slug, &id).await;
            let failed = result.is_err()
                || services.jobs.get(&slug, &id).await.ok().flatten().is_some_and(|j| j.status == JobStatus::Failed);
            crate::stats::background(Some(&event_id), &name, started.elapsed().as_secs_f64() * 1000.0, failed);
            if let Err(e) = result {
                tracing::warn!(job = %id, "job runner stopped: {e:#}");
            }
        });
        Ok(job)
    }

    /// Records a job and runs it to its end before answering — for the machine running a
    /// race carrying out a job somebody queued from far away, whose receipt has to say how
    /// it went rather than that it started.
    pub async fn run_inline(&self, services: &Services, job: Job) -> Result<Job> {
        self.put(&job).await?;
        self.prune(&job.event_slug).await;
        let started = std::time::Instant::now();
        run(services, &job.event_slug, &job.id).await?;
        let done = self.get(&job.event_slug, &job.id).await?.unwrap_or(job);
        crate::stats::background(
            Some(&done.event_id),
            &done.stats_name(),
            started.elapsed().as_secs_f64() * 1000.0,
            done.status == JobStatus::Failed,
        );
        Ok(done)
    }

    /// Drops the oldest finished jobs beyond [`KEEP_FINISHED`].
    ///
    /// A failure here is logged and swallowed: a queue that grew too long is a worse
    /// outcome than a job that could not be started, and the job itself is already stored.
    async fn prune(&self, event_slug: &str) {
        let Ok(all) = self.list(event_slug).await else { return };
        let finished: Vec<&Job> = all.iter().filter(|j| !j.status.is_live()).collect();
        for job in finished.into_iter().skip(KEEP_FINISHED) {
            if let Err(e) = self.remove(event_slug, &job.id).await {
                tracing::debug!(job = %job.id, "could not prune finished job: {e:#}");
            }
        }
    }

    /// Marks everything left running as interrupted. Called once, at start-up.
    ///
    /// Nothing else can have been running: a job only runs inside this process, so a
    /// `Running` job in storage is by definition one whose process is gone. Returns how
    /// many were found, which is worth a log line on a server that has just come back.
    pub async fn sweep_running(&self, events: &crate::event::EventStore) -> Result<usize> {
        let mut swept = 0;
        for event in events.list().await? {
            for mut job in self.list(&event.slug).await? {
                if !job.status.is_live() {
                    continue;
                }
                job.status = JobStatus::Interrupted;
                job.finished_at = Some(chrono::Utc::now().to_rfc3339());
                job.error = Some("the server restarted while this was running".to_owned());
                self.put(&job).await?;
                swept += 1;
            }
        }
        if swept > 0 {
            tracing::info!(jobs = swept, "jobs were interrupted by a restart");
        }
        Ok(swept)
    }
}

/// Runs one job to its end.
///
/// Errors stop the job where it is: the operations already committed stay committed, the
/// count says how many, and the message says what refused. Carrying on past a refusal
/// would turn "your class list is wrong" into a hundred and eighty copies of the same
/// complaint, and leave somebody guessing which entries made it.
async fn run(services: &Services, event_slug: &str, job_id: &str) -> Result<()> {
    let Some(mut job) = services.jobs.get(event_slug, job_id).await? else {
        return Ok(());
    };
    let Some(event) = services.events.get(&job.event_id).await? else {
        job.status = JobStatus::Failed;
        job.error = Some("the event is no longer here".to_owned());
        job.finished_at = Some(chrono::Utc::now().to_rfc3339());
        return services.jobs.put(&job).await;
    };

    job.status = JobStatus::Running;
    services.jobs.put(&job).await?;

    let actor = Actor::user(&job.actor_uid).during(Operation::identified(
        job.operation_id.clone(),
        Some(job.label.clone()),
    ));

    // Cloned so the loop is not holding a borrow of the job it is updating.
    let operations = job.operations.clone();
    let start = job.done;
    let mut weight = 0usize;
    let mut since_write = 0usize;

    for operation in &operations {
        let this = operation.weight();
        // Resuming: skip what a previous attempt already committed.
        if weight + this <= start {
            weight += this;
            continue;
        }

        if let Err(e) = apply(&services, &event, operation, &actor).await {
            job.status = JobStatus::Failed;
            job.error = Some(e);
            job.done = weight;
            job.finished_at = Some(chrono::Utc::now().to_rfc3339());
            return services.jobs.put(&job).await;
        }

        weight += this;
        since_write += this;
        if since_write >= PROGRESS_EVERY {
            job.done = weight;
            since_write = 0;
            // A failure to record progress is not a failure of the work, which is already
            // committed. Logged and carried on with; the final write below is what the
            // count actually rests on.
            if let Err(e) = services.jobs.put(&job).await {
                tracing::debug!(job = %job.id, "could not record job progress: {e:#}");
            }
        }
    }

    job.done = weight;
    job.status = JobStatus::Done;
    job.finished_at = Some(chrono::Utc::now().to_rfc3339());
    services.jobs.put(&job).await?;
    tracing::info!(job = %job.id, event = %job.event_id, done = job.done, "job finished");
    Ok(())
}

/// One operation, through the ordinary write path. The error is the message a person sees.
async fn apply(
    services: &Services,
    event: &crate::event::Event,
    operation: &JobOperation,
    actor: &Actor,
) -> std::result::Result<(), String> {
    let outcome = match operation {
        JobOperation::Create { plugin_id, collection, doc } => {
            // **A create may name its own id**, and two things want it to.
            //
            // A job is resumable: it records how much of its operation list is committed and
            // picks up from there, and a create replayed across that boundary made a second
            // copy of the row. With an id it is a write to the same key twice, which is what
            // resuming should mean.
            //
            // And a plan that has to *refer* to what it is creating needs to know the id
            // before the store assigns one — a start-list draw inventing the spare places it
            // then draws in has both the competitor and the row that points at it in one
            // list, and no way to wait for the first before writing the second.
            let id = doc.get("id").and_then(|v| v.as_str()).map(str::to_owned);
            crate::plugin_http::write_doc(
                services, event, plugin_id, collection, id, doc.clone(), None, actor,
            )
            .await
            .map(|_| ())
        }
        JobOperation::Update { plugin_id, collection, id, doc } => {
            crate::plugin_http::write_doc(
                services,
                event,
                plugin_id,
                collection,
                Some(id.clone()),
                doc.clone(),
                None,
                actor,
            )
            .await
            .map(|_| ())
        }
        JobOperation::Delete { plugin_id, collection, id } => {
            crate::plugin_http::delete_doc_inner(
                services, event, plugin_id, collection, id, None, actor,
            )
            .await
            .map(|_| ())
        }
        JobOperation::Readouts { readouts } => {
            let mut outcome = Ok(());
            for readout in readouts {
                if let Err(e) =
                    crate::replication::record_readout(services, event, readout.clone(), None, actor)
                        .await
                {
                    outcome = Err(ApiError::Internal(e));
                    break;
                }
            }
            outcome
        }
    };
    outcome.map_err(describe)
}

/// An error as the person watching the queue should read it.
///
/// A refused document is the interesting case and the message is the plugin's own, so it
/// is passed through. The rest are turned into something a person can act on rather than
/// a status code: a queue that says "409" has told them nothing they can do.
fn describe(error: ApiError) -> String {
    match error {
        ApiError::BadRequest(message) | ApiError::TooManyRequests(message) => message,
        ApiError::Invalid(invalid) => invalid.message,
        ApiError::NotFound => "that collection or document is no longer here".to_owned(),
        ApiError::Forbidden => "this account may not write that".to_owned(),
        ApiError::PasswordRequired { .. } => "this event's password is needed".to_owned(),
        ApiError::Conflict(body) => body
            .get("error")
            .and_then(|e| e.as_str())
            .unwrap_or("another machine is running this event")
            .to_owned(),
        ApiError::Internal(e) => format!("{e:#}"),
    }
}

/// Enqueues the unfinished part of an interrupted or failed job as a new one.
///
/// A new job rather than a reset of the old: the old one is the record of what happened,
/// and a queue that rewrote its own history would make "it failed and I retried" and "it
/// worked" look the same afterwards.
pub async fn retry(services: Arc<Services>, event_slug: &str, job_id: &str) -> Result<Option<Job>> {
    let Some(previous) = services.jobs.get(event_slug, job_id).await? else {
        return Ok(None);
    };
    if previous.status.is_live() {
        return Ok(None);
    }
    let remaining = previous.remaining();
    if remaining.is_empty() {
        return Ok(None);
    }

    let Some(event) = services.events.get(&previous.event_id).await? else {
        return Ok(None);
    };
    let job = Job::new(&event, &previous.actor_uid, &previous.label, remaining);
    services.jobs.enqueue(services.clone(), job).await.map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Event;
    use crate::SuperAdmins;

    /// The format these jobs write through.
    ///
    /// A real one, because that is the point of a job: every document it writes goes down the
    /// ordinary data path and through the format's own `validate`. Orienteering refuses a
    /// competitor entered in no class, which is how a job can be watched stopping on a
    /// refusal rather than only on success.
    const FORMAT: &str = "multiday";

    async fn ready() -> (Arc<Services>, Event, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let services = Arc::new(Services::with_super_admins(
            core,
            SuperAdmins::new(["root".to_owned()], []),
        ));

        let mut event = Event::new("Jobs");
        event.plugins.push(FORMAT.to_owned());
        let event = services
            .events
            .import(event, &Actor::system())
            .await
            .unwrap();
        (services, event, dir)
    }

    fn creates(n: usize) -> Vec<JobOperation> {
        (0..n)
            .map(|i| JobOperation::Create {
                plugin_id: FORMAT.to_owned(),
                collection: "competitors".to_owned(),
                doc: serde_json::json!({ "name": format!("Runner {i}"), "category_id": "c1" }),
            })
            .collect()
    }

    /// Waits for a job to stop being live, so a test never sleeps a fixed amount.
    async fn settled(services: &Arc<Services>, slug: &str, id: &str) -> Job {
        for _ in 0..200 {
            let job = services.jobs.get(slug, id).await.unwrap().unwrap();
            if !job.status.is_live() {
                return job;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("the job never finished");
    }

    #[tokio::test]
    async fn a_job_writes_everything_it_was_given() {
        let (services, event, _dir) = ready().await;
        let job = Job::new(&event, "alice", "Inventing 5 entries", creates(5));
        let id = job.id.clone();
        services.jobs.enqueue(services.clone(), job).await.unwrap();

        let done = settled(&services, &event.slug, &id).await;
        assert_eq!(done.status, JobStatus::Done);
        assert_eq!(done.done, 5);
        assert_eq!(done.total, 5);

        let ns = crate::format_host::data_namespace(&event.slug, FORMAT, "competitors");
        let written = services
            .events
            .core()
            .get_by_prefix::<serde_json::Value>(&ns, "", "$")
            .await
            .unwrap();
        assert_eq!(written.len(), 5);
    }

    /// The plugin's own words, not a status code: the queue is read by whoever pressed the
    /// button, and "400" tells them nothing they can act on.
    #[tokio::test]
    async fn a_refused_document_stops_the_job_and_says_why() {
        let (services, event, _dir) = ready().await;
        let mut operations = creates(2);
        operations.push(JobOperation::Create {
            plugin_id: FORMAT.to_owned(),
            collection: "competitors".to_owned(),
            // Entered in no class, which the format refuses in words.
            doc: serde_json::json!({ "name": "Refused" }),
        });
        operations.extend(creates(2));

        let job = Job::new(&event, "alice", "Inventing", operations);
        let id = job.id.clone();
        services.jobs.enqueue(services.clone(), job).await.unwrap();

        let failed = settled(&services, &event.slug, &id).await;
        assert_eq!(failed.status, JobStatus::Failed);
        assert_eq!(failed.error.as_deref(), Some("a competitor must be entered in a category"));
        // Stopped where it stopped: the two before it are in, the two after are not.
        assert_eq!(failed.done, 2);
    }

    #[tokio::test]
    async fn a_restart_leaves_it_interrupted_with_its_count() {
        let (services, event, _dir) = ready().await;
        // Written directly in the state a killed process would have left behind.
        let mut job = Job::new(&event, "alice", "Inventing 180 entries", creates(180));
        job.status = JobStatus::Running;
        job.done = 96;
        services.jobs.put(&job).await.unwrap();

        let swept = services.jobs.sweep_running(&services.events).await.unwrap();
        assert_eq!(swept, 1);

        let after = services.jobs.get(&event.slug, &job.id).await.unwrap().unwrap();
        assert_eq!(after.status, JobStatus::Interrupted);
        assert_eq!(after.done, 96, "what it had already written is not forgotten");
        assert!(after.error.is_some(), "it says why it stopped");
    }

    /// The whole point of persisting `done`: a retry writes the missing 84 and not 180.
    #[tokio::test]
    async fn retry_enqueues_only_the_remainder() {
        let (services, event, _dir) = ready().await;
        let mut job = Job::new(&event, "alice", "Inventing 10 entries", creates(10));
        job.status = JobStatus::Interrupted;
        job.done = 6;
        services.jobs.put(&job).await.unwrap();

        let retried = retry(services.clone(), &event.slug, &job.id).await.unwrap().unwrap();
        assert_eq!(retried.total, 4, "only what was left");

        let done = settled(&services, &event.slug, &retried.id).await;
        assert_eq!(done.status, JobStatus::Done);

        let ns = crate::format_host::data_namespace(&event.slug, FORMAT, "competitors");
        let written = services
            .events
            .core()
            .get_by_prefix::<serde_json::Value>(&ns, "", "$")
            .await
            .unwrap();
        assert_eq!(written.len(), 4, "the six it had already done are not repeated");
    }

    #[tokio::test]
    async fn a_finished_job_cannot_be_retried_into_a_second_copy() {
        let (services, event, _dir) = ready().await;
        let job = Job::new(&event, "alice", "Inventing", creates(3));
        let id = job.id.clone();
        services.jobs.enqueue(services.clone(), job).await.unwrap();
        settled(&services, &event.slug, &id).await;

        // Nothing is left, so there is nothing to enqueue — pressing Retry on a job that
        // finished must not run it again.
        assert!(retry(services.clone(), &event.slug, &id).await.unwrap().is_none());
    }

    /// One operation id across every write, so a job of two hundred is one line in the
    /// history and one press to undo.
    #[tokio::test]
    async fn every_write_carries_the_one_operation() {
        let (services, event, _dir) = ready().await;
        let job = Job::new(&event, "alice", "Inventing 4 entries", creates(4));
        let (id, operation_id) = (job.id.clone(), job.operation_id.clone());
        services.jobs.enqueue(services.clone(), job).await.unwrap();
        settled(&services, &event.slug, &id).await;

        let page = crate::audit::event_operations(
            &services,
            &event,
            crate::Role::Owner,
            crate::audit::Page { limit: 50, offset: 0 },
            &crate::audit::ChangeFilter::default(),
        )
        .await
        .unwrap();
        let ours = page
            .operations
            .iter()
            .find(|o| o.id == operation_id)
            .expect("the job's writes are grouped under its own operation");
        assert_eq!(ours.changes, 4, "all four, under one operation");
        assert_eq!(ours.label.as_deref(), Some("Inventing 4 entries"));
        assert!(ours.actor.as_ref().is_some_and(|a| a.uid == "alice"), "named a person");
    }

    /// The queue is a working list, not an archive: a race that invents a field twenty
    /// times should not open a menu with twenty lines of history in it.
    #[tokio::test]
    async fn finished_jobs_are_pruned_to_the_recent_ones() {
        let (services, event, _dir) = ready().await;
        for i in 0..KEEP_FINISHED + 5 {
            let mut job = Job::new(&event, "alice", format!("Job {i}"), creates(1));
            job.status = JobStatus::Done;
            job.done = 1;
            // Distinct timestamps, so "the oldest" means something.
            job.created_at = format!("2026-08-11T10:{:02}:00Z", i);
            services.jobs.put(&job).await.unwrap();
        }
        // Enqueueing prunes, which is when the list is next going to be read anyway.
        let job = Job::new(&event, "alice", "One more", creates(1));
        let id = job.id.clone();
        services.jobs.enqueue(services.clone(), job).await.unwrap();
        settled(&services, &event.slug, &id).await;

        let all = services.jobs.list(&event.slug).await.unwrap();
        assert!(all.len() <= KEEP_FINISHED + 1, "kept {} jobs", all.len());
    }
}
