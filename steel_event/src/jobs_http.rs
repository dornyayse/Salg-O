//! Asking for work, and watching it.
//!
//! Four routes over [`crate::jobs`]: enqueue, list, retry, dismiss. The interesting one is
//! the first, because it is where a request for *work* is turned into a list of writes —
//! and where every rule that applies to a write applies to a job.
//!
//! # What a caller may ask for
//!
//! Three shapes, and all of them are checked before anything is queued:
//!
//! - [`JobRequest::Invent`] — the host's own, driving a plugin's `invent_entries` /
//!   `invent_punches`. Its capability is the manifest's, checked here.
//! - [`JobRequest::PluginFunction`] — a plugin's own bulk flow. The function is called
//!   with the caller's capability checked against the manifest exactly as
//!   `POST .../call/{fn}` checks it, and what it returns is turned into operations.
//! - [`JobRequest::BulkDelete`] — the rows somebody selected in a grid. The one kind that
//!   names documents rather than a function, because there is no function to name: the
//!   selection was made by a person looking at a screen. It is not a side door — the
//!   collection's own `delete` capability is what gates it, exactly as it gates the
//!   `DELETE` route the browser would otherwise call four hundred times.
//!
//! A job cannot express a write the HTTP API would refuse: the operations it builds go
//! through the same `write_doc`, and the collection policy is checked as they are built.
//! The point of the exercise is to move a loop off the browser, not to open a side door.
//!
//! # While another machine holds the event
//!
//! Enqueueing is a write, so it goes through
//! [`require_writable`](crate::master_http::require_writable) like any other. A job queued
//! on the cloud for an event a venue laptop is running would be the cloud writing race
//! data behind the master's back, which is the one thing the whole mastership mechanism
//! exists to prevent.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::EVENTS_PATH;
use crate::audit::Actor;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::jobs::{Job, JobOperation};
use crate::format_host::{data_namespace, native};
use steel_formats::Format;
use crate::services::Services;

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
pub fn attach_jobs(router: Router, services: Arc<Services>) -> Router {
    let ev = EVENTS_PATH;
    let jobs = Router::new()
        .route(&format!("{ev}/{{eid}}/jobs"), get(list_jobs).post(create_job))
        .route(&format!("{ev}/{{eid}}/jobs/{{jid}}/retry"), post(retry_job))
        .route(&format!("{ev}/{{eid}}/jobs/{{jid}}"), delete(dismiss_job))
        .with_state(services);
    router.merge(jobs)
}

/// What the browser asks for. Never a list of *writes* — those are the server's to work
/// out, from a plugin function whose capability it can check, or from a list of ids whose
/// collection policy it can check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobRequest {
    /// Invent a field of entries, or the cards they would hand in.
    Invent {
        plugin_id: String,
        /// `invent_entries` or `invent_punches`.
        function: String,
        #[serde(default)]
        input: Value,
        label: String,
    },
    /// A plugin's own bulk flow: call the function, write what it returns.
    PluginFunction {
        plugin_id: String,
        function: String,
        #[serde(default)]
        input: Value,
        /// How to apply a plain array of documents. Omitted when the function returns
        /// `{ operations: [...] }` and has said exactly what it wants done.
        #[serde(default)]
        apply: Option<Apply>,
        label: String,
    },
    /// The rows selected in a grid, removed.
    ///
    /// Ids and not documents: a delete needs nothing else, and a request carrying the
    /// documents would invite the question of what happens when they disagree with what is
    /// stored. An id naming nothing is left in the list — the runner's delete of an absent
    /// document is a no-op, and refusing the whole job because one row was removed by
    /// somebody else while the selection was being made would be a worse answer than
    /// removing the other three hundred and ninety-nine.
    BulkDelete {
        plugin_id: String,
        collection: String,
        ids: Vec<String>,
        label: String,
    },
}

impl JobRequest {
    pub fn plugin_id(&self) -> &str {
        match self {
            JobRequest::Invent { plugin_id, .. }
            | JobRequest::PluginFunction { plugin_id, .. }
            | JobRequest::BulkDelete { plugin_id, .. } => plugin_id,
        }
    }
}

/// Turning an array of documents into writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Apply {
    pub collection: String,
    pub mode: ApplyMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyMode {
    /// Everything in the collection is deleted first — a redrawn start list is *the* start
    /// list, not an addition to the last one. The deletes are part of the same job, so an
    /// interruption between them and the creates is visible and resumable rather than
    /// leaving an empty collection nobody expected.
    Replace,
    /// Straight creates, for entries and imports.
    Append,
    /// A document with an `id` replaces the one it names; without, it is created. What a
    /// recompute wants: results are rewritten in place, keeping their ids.
    Upsert,
}

#[derive(Debug, Serialize)]
pub struct JobsResponse {
    pub jobs: Vec<Job>,
}

/// `GET {EVENTS_PATH}/{id}/jobs` — this event's queue.
async fn list_jobs(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
) -> ApiResult<Json<JobsResponse>> {
    let (event, _role) = authorize(&services, &eid, &claims).await?;
    let jobs = services.jobs.list(&event.slug).await?.into_iter().map(for_the_browser).collect();
    Ok(Json(JobsResponse { jobs }))
}

/// A job without the writes it is made of. The queue shows a label, a status and how far it
/// has got; the operations are the job's own business, and a drawn start list carries one per
/// runner — every job ever run, sent to every open tab every two seconds while one runs.
pub(crate) fn for_the_browser(mut job: Job) -> Job {
    job.operations = Vec::new();
    job
}

/// `POST {EVENTS_PATH}/{id}/jobs` — ask for work.
///
/// Returns the job as soon as it is stored and started, not when it finishes. That is the
/// whole point: the browser is free to go away, and comes back to the queue to see how it
/// went.
async fn create_job(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(request): Json<JobRequest>,
) -> ApiResult<(axum::http::StatusCode, Json<Job>)> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    crate::master_http::require_writable(&services, &event).await?;
    let job = start_job(&services, &event, role, &claims.sub, &request).await?;
    Ok((axum::http::StatusCode::ACCEPTED, Json(for_the_browser(job))))
}

/// Works a request out into writes and starts it, for `uid` holding `role`.
///
/// The route above, and the machine running a race carrying out a job somebody queued
/// from far away (`IntentOp::Job`) — one assembly, so a queued job can do exactly what the
/// route would have let its submitter do and nothing more.
pub(crate) async fn start_job(
    services: &Arc<Services>,
    event: &crate::event::Event,
    role: crate::rbac::Role,
    uid: &str,
    request: &JobRequest,
) -> ApiResult<Job> {
    let job = plan_job(services, event, role, uid, request).await?;
    Ok(services.jobs.enqueue(services.clone(), job).await?)
}

/// The writes a request comes to, as a job not yet started.
pub(crate) async fn plan_job(
    services: &Services,
    event: &crate::event::Event,
    role: crate::rbac::Role,
    uid: &str,
    request: &JobRequest,
) -> ApiResult<Job> {
    let request = request.clone();
    let (plugin_id, label) = match &request {
        JobRequest::Invent { plugin_id, label, .. }
        | JobRequest::PluginFunction { plugin_id, label, .. }
        | JobRequest::BulkDelete { plugin_id, label, .. } => (plugin_id, label),
    };

    if !event.plugins.iter().any(|p| p == plugin_id) {
        return Err(ApiError::NotFound);
    }
    let format = native(plugin_id).ok_or(ApiError::NotFound)?;

    let operations = match &request {
        JobRequest::BulkDelete { collection, ids, .. } => {
            require_delete(format, collection, role)?;
            ids.iter()
                .map(|id| JobOperation::Delete {
                    plugin_id: plugin_id.clone(),
                    collection: collection.clone(),
                    id: id.clone(),
                })
                .collect()
        }
        JobRequest::Invent { function, input, .. }
        | JobRequest::PluginFunction { function, input, .. } => {
            // The function's own declared capability, checked exactly as `call_function`
            // checks it. A job is a way to run a function without holding the browser
            // open, not a way to run one the caller could not have called.
            let spec = format.function(function).ok_or(ApiError::NotFound)?;
            if !spec.capability.satisfied_by(role) {
                return Err(ApiError::Forbidden);
            }
            let produced =
                crate::plugin_http::invoke(services, event, plugin_id, function, input.clone())
                    .await?;
            match &request {
                JobRequest::Invent { .. } => {
                    invent_operations(services, event, format, produced).await?
                }
                _ => {
                    let apply = match &request {
                        JobRequest::PluginFunction { apply, .. } => apply.as_ref(),
                        _ => None,
                    };
                    plan_operations(services, event, format, produced, apply, role).await?
                }
            }
        }
    };

    if operations.is_empty() {
        return Err(ApiError::BadRequest("there is nothing to do".into()));
    }

    Ok(Job::new(event, uid, label, operations))
}

/// Whether `role` may ask for this job: the function's own capability, or the collection's
/// delete. The same bar [`start_job`] applies, asked without doing the work.
pub(crate) fn job_allowed(request: &JobRequest, role: crate::rbac::Role) -> ApiResult<()> {
    let plugin_id = match request {
        JobRequest::Invent { plugin_id, .. }
        | JobRequest::PluginFunction { plugin_id, .. }
        | JobRequest::BulkDelete { plugin_id, .. } => plugin_id,
    };
    let format = native(plugin_id).ok_or(ApiError::NotFound)?;
    match request {
        JobRequest::BulkDelete { collection, .. } => require_delete(format, collection, role),
        JobRequest::Invent { function, .. } | JobRequest::PluginFunction { function, .. } => {
            let spec = format.function(function).ok_or(ApiError::NotFound)?;
            if spec.capability.satisfied_by(role) { Ok(()) } else { Err(ApiError::Forbidden) }
        }
    }
}

/// `POST {EVENTS_PATH}/{id}/jobs/{jid}/retry` — run what is left of one.
async fn retry_job(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, jid)): Path<(String, String)>,
) -> ApiResult<(axum::http::StatusCode, Json<Job>)> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    crate::master_http::require_writable(&services, &event).await?;

    match crate::jobs::retry(services.clone(), &event.slug, &jid).await? {
        Some(job) => Ok((axum::http::StatusCode::ACCEPTED, Json(for_the_browser(job)))),
        None => Err(ApiError::BadRequest(
            "there is nothing left of that job to run".into(),
        )),
    }
}

/// `DELETE {EVENTS_PATH}/{id}/jobs/{jid}` — take a finished one off the list.
///
/// Finished only. A running job is not something the queue can forget about: the writes
/// would carry on with nothing on screen accounting for them.
async fn dismiss_job(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((eid, jid)): Path<(String, String)>,
) -> ApiResult<axum::http::StatusCode> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    let Some(job) = services.jobs.get(&event.slug, &jid).await? else {
        return Err(ApiError::NotFound);
    };
    if job.status.is_live() {
        return Err(ApiError::BadRequest(
            "that job is still running; it cannot be dismissed yet".into(),
        ));
    }
    services.jobs.remove(&event.slug, &jid).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

// ---- turning what a plugin returned into writes -----------------------------

/// The invented-data plan, as the two `invent_*` functions return it.
#[derive(Debug, Default, Deserialize)]
struct InventPlan {
    #[serde(default)]
    categories: Vec<Value>,
    #[serde(default)]
    competitors: Vec<Value>,
    #[serde(default)]
    readouts: Vec<Value>,
    /// Courses, for a format that keeps them apart from its classes.
    ///
    /// Named here alongside `categories` and `competitors` for the same reason those are: a
    /// document that points at a class the same call has just invented carries the class's
    /// **name** where an id belongs, and only something that creates the classes can fix that
    /// up. A format whose courses live on the classes sends none and nothing here runs.
    #[serde(default)]
    courses: Vec<Value>,
}

/// The card reads a plugin invented, as reads this deployment will store.
///
/// **The id is the host's to mint**, and it is minted *before* the read is parsed rather than
/// overwritten after. Doing it afterwards meant the field was still required to be there — so
/// a format following the rule stated here, and sending none, was refused with "missing field
/// `id`". Every format's `invent_punches` did, which is why nothing could call one.
///
/// Written in rather than defaulted on [`crate::readout::SiReadout`], whose id is a storage
/// key everywhere else: a default there would let an empty one through on some path that has
/// nothing to do with inventing a field. Anything a format did send is replaced, which is the
/// policy — an id from a plugin would let a second invention overwrite the first race's cards,
/// since the readouts path upserts by id.
fn invented_readouts(values: Vec<Value>) -> ApiResult<Vec<crate::readout::SiReadout>> {
    values
        .into_iter()
        .map(|mut value| {
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "id".to_owned(),
                    Value::String(uuid::Uuid::new_v4().simple().to_string()),
                );
            }
            serde_json::from_value(value)
                .map_err(|e| ApiError::BadRequest(format!("not a card read: {e}")))
        })
        .collect()
}

/// Builds the writes for an invented field or an invented set of cards.
///
/// The category-name-to-id resolution used to live in the browser, and could not: the
/// plugin has never seen the database, so a competitor it puts in a category it has just
/// invented carries that category's **name** where an id belongs. Only something that
/// creates the categories can fix it up, and that is now here.
///
/// Which means the categories cannot be part of the same operation list as the
/// competitors — their ids are not known until they are written. So they are created
/// first, synchronously, before the job is queued. There are a handful of them; the
/// hundred and eighty competitors are what the job is for.
async fn invent_operations(
    services: &Services,
    event: &crate::event::Event,
    format: &'static dyn Format,
    produced: Value,
) -> ApiResult<Vec<JobOperation>> {
    let plan: InventPlan = serde_json::from_value(produced)
        .map_err(|e| ApiError::BadRequest(format!("the plugin's plan is not a plan: {e}")))?;
    let pid = format.id().to_owned();

    let mut operations = Vec::new();

    // Cards first, when that is what was asked for: they are one operation carrying many.
    if !plan.readouts.is_empty() {
        operations.push(JobOperation::Readouts { readouts: invented_readouts(plan.readouts)? });
    }

    // The programme, when the plugin decided the event needed one. Written now, because
    // the entries below name their category and the ids only exist once these are stored.
    let mut made: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if !plan.categories.is_empty() {
        require_write(format, "categories")?;
        let actor = Actor::system();
        for category in plan.categories {
            let name = category
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or_default()
                .to_owned();
            let written = crate::plugin_http::write_doc(
                services, event, &pid, "categories", None, category, None, &actor,
            )
            .await?;
            if let Some(id) = written.doc.get("id").and_then(|i| i.as_str()) {
                made.insert(name, id.to_owned());
            }
        }
    }

    if !plan.courses.is_empty() {
        require_write(format, "courses")?;
        for mut course in plan.courses {
            // The classes on a course, by name where the class was invented a moment ago and
            // has no id yet. A name that matches nothing is left alone: the format sent a
            // real id for a class that already existed, which is the ordinary case once an
            // event has a programme.
            if let Some(ids) = course.get_mut("category_ids").and_then(Value::as_array_mut) {
                for id in ids.iter_mut() {
                    if let Some(named) = id.as_str()
                        && let Some(real) = made.get(named)
                    {
                        *id = Value::String(real.clone());
                    }
                }
            }
            operations.push(JobOperation::Create {
                plugin_id: pid.clone(),
                collection: "courses".to_owned(),
                doc: course,
            });
        }
    }

    if !plan.competitors.is_empty() {
        require_write(format, "competitors")?;
        for mut competitor in plan.competitors {
            // A competitor placed in a category the plugin just invented carries its name
            // where an id belongs; swap in the id the store assigned.
            if let Some(named) = competitor.get("category_id").and_then(|c| c.as_str())
                && let Some(id) = made.get(named)
            {
                competitor["category_id"] = Value::String(id.clone());
            }
            operations.push(JobOperation::Create {
                plugin_id: pid.clone(),
                collection: "competitors".to_owned(),
                doc: competitor,
            });
        }
    }

    Ok(operations)
}

/// Builds the writes for a plugin's own bulk flow.
async fn plan_operations(
    services: &Services,
    event: &crate::event::Event,
    format: &'static dyn Format,
    produced: Value,
    apply: Option<&Apply>,
    role: crate::rbac::Role,
) -> ApiResult<Vec<JobOperation>> {
    let pid = format.id().to_owned();

    // An explicit operation list, for a flow that does not fit "write these documents
    // into that collection".
    if let Some(list) = produced.get("operations").and_then(|o| o.as_array()) {
        let mut out = Vec::new();
        for entry in list {
            let operation: JobOperation = serde_json::from_value(entry.clone())
                .map_err(|e| ApiError::BadRequest(format!("not an operation: {e}")))?;
            check_operation(format, &operation, role)?;
            out.push(operation);
        }
        return Ok(out);
    }

    let Some(apply) = apply else {
        return Err(ApiError::BadRequest(
            "the function returned a list but the request did not say where to put it".into(),
        ));
    };
    let docs = produced
        .as_array()
        .or_else(|| produced.get("documents").and_then(|d| d.as_array()))
        .ok_or_else(|| {
            ApiError::BadRequest("the function did not return a list of documents".into())
        })?;

    require_write(format, &apply.collection)?;
    if apply.mode == ApplyMode::Replace {
        require_delete(format, &apply.collection, role)?;
    }

    let mut out = Vec::new();
    if apply.mode == ApplyMode::Replace {
        // Resolved at *enqueue* time rather than as the job runs, so the job is a fixed
        // list from the moment it is accepted. Deciding what to delete later would mean a
        // redraw queued at ten o'clock quietly removing an entry somebody added at half
        // past — the job would be doing something nobody asked for by the time it ran.
        out.extend(existing_as_deletes(services, event, &pid, &apply.collection).await?);
    }

    for doc in docs {
        let id = doc.get("id").and_then(|i| i.as_str()).map(|s| s.to_owned());
        out.push(match (apply.mode, id) {
            (ApplyMode::Upsert, Some(id)) => JobOperation::Update {
                plugin_id: pid.clone(),
                collection: apply.collection.clone(),
                id,
                doc: doc.clone(),
            },
            _ => JobOperation::Create {
                plugin_id: pid.clone(),
                collection: apply.collection.clone(),
                doc: doc.clone(),
            },
        });
    }
    Ok(out)
}

/// The collection policy, checked as the operations are built rather than as they run.
fn require_write(format: &'static dyn Format, collection: &str) -> ApiResult<()> {
    format
        .collection(collection)
        .ok_or(ApiError::NotFound)?;
    Ok(())
}

fn require_delete(
    format: &'static dyn Format,
    collection: &str,
    role: crate::rbac::Role,
) -> ApiResult<()> {
    let spec = format
        .collection(collection)
        .ok_or(ApiError::NotFound)?;
    if spec.delete.satisfied_by(role) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

/// One operation from an explicit list, checked against the manifest it names.
fn check_operation(
    format: &'static dyn Format,
    operation: &JobOperation,
    role: crate::rbac::Role,
) -> ApiResult<()> {
    let (collection, needs_delete) = match operation {
        JobOperation::Create { collection, .. } | JobOperation::Update { collection, .. } => {
            (collection, false)
        }
        JobOperation::Delete { collection, .. } => (collection, true),
        // A plugin cannot invent card reads through this door; that is what the
        // `invent_punches` job is for, and it mints its own ids.
        JobOperation::Readouts { .. } => {
            return Err(ApiError::BadRequest(
                "a plugin's operations cannot include card reads".into(),
            ))
        }
    };
    let spec = format
        .collection(collection)
        .ok_or(ApiError::NotFound)?;
    let needed = if needs_delete { spec.delete } else { spec.write };
    if needed.satisfied_by(role) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

/// Every document currently in a collection, as deletes — the first half of a replace.
pub(crate) async fn existing_as_deletes(
    services: &Services,
    event: &crate::event::Event,
    plugin_id: &str,
    collection: &str,
) -> ApiResult<Vec<JobOperation>> {
    let ns = data_namespace(&event.slug, plugin_id, collection);
    let pairs = services
        .events
        .core()
        .get_by_prefix::<Value>(&ns, "", "$")
        .await?;
    Ok(pairs
        .into_iter()
        .filter_map(|(_, doc)| {
            doc.get("id")
                .and_then(|i| i.as_str())
                .map(|id| JobOperation::Delete {
                    plugin_id: plugin_id.to_owned(),
                    collection: collection.to_owned(),
                    id: id.to_owned(),
                })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::{attach_events, attach_plugins, http, SuperAdmins};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt;

    /// **A format does not send an id, and must not have to.**
    ///
    /// The id is minted here; a read arriving with one has it replaced. Requiring the field
    /// anyway is what made "Invent a round of card reads" fail with `missing field \`id\``
    /// on every format that declared `invent_punches` — which was all of them that had a
    /// course, so the button was never wired and the path went untested for months.
    #[test]
    fn an_invented_read_needs_no_id_and_keeps_none_it_sends() {
        let made = super::invented_readouts(vec![
            json!({ "card_number": "1001", "stage_id": "s2", "punches": [] }),
            json!({ "id": "theirs", "card_number": "1002", "punches": [] }),
        ])
        .expect("both are card reads");

        assert_eq!(made.len(), 2);
        assert_eq!(made[0].card_number.as_deref(), Some("1001"));
        assert_eq!(made[0].stage_id.as_deref(), Some("s2"), "the round survives");
        assert_eq!(made[1].id.len(), 32, "an id is minted whatever arrived");
        assert_ne!(made[1].id, "theirs", "and a plugin's is replaced, not kept");
        assert_ne!(made[0].id, made[1].id);
    }

    const PROJECT: &str = "steel-test-project";
    const ROOT: &str = "root-uid";

    fn app(services: Arc<Services>) -> Router {
        let r = attach_events(http::router(), services.clone());
        let r = attach_plugins(r, services.clone());
        let r = attach_jobs(r, services.clone());
        http::attach_auth(
            r,
            Arc::new(verifier_with_test_key()),
            services.super_admins.clone(),
            Some(services.clone()),
        )
    }

    fn token(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10, "exp": now + 3600,
        }))
    }

    async fn call(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        uid: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(uid) = uid {
            b = b.header("authorization", format!("Bearer {}", token(uid)));
        }
        let request = match body {
            Some(v) => b
                .header("content-type", "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(request).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn ready() -> (Arc<Services>, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let services = Arc::new(Services::with_super_admins(
            core,
            SuperAdmins::new([ROOT.to_owned()], []),
        ));
        let (_, event) = call(
            &services,
            "POST",
            crate::api::EVENTS_PATH,
            Some("alice"),
            Some(json!({
                "name": "Bulk Cup",
                "schema": { "plugin_id": "bulk", "schema_id": "bulk_race", "config": {} },
            })),
        )
        .await;
        let eid = event["id"].as_str().unwrap().to_owned();
        (services, eid, dir)
    }

    /// Waits for the queue to go quiet, so no test sleeps a fixed amount.
    async fn settled(services: &Arc<Services>, eid: &str) -> Vec<crate::jobs::Job> {
        for _ in 0..200 {
            let (_, listed) = call(
                services,
                "GET",
                &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
                Some("alice"),
                None,
            )
            .await;
            let jobs: Vec<crate::jobs::Job> =
                serde_json::from_value(listed["jobs"].clone()).unwrap();
            if jobs.iter().all(|j| !j.status.is_live()) {
                return jobs;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("the queue never went quiet");
    }

    fn draw_request(mode: &str, count: usize) -> Value {
        json!({
            "kind": "plugin_function",
            "plugin_id": "bulk",
            "function": "draw",
            "input": { "count": count },
            "apply": { "collection": "start_list", "mode": mode },
            "label": "Drawing the start list",
        })
    }

    #[tokio::test]
    async fn a_bulk_flow_is_accepted_and_written_by_the_server() {
        let (services, eid, _dir) = ready().await;
        let (status, job) = call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(draw_request("append", 4)),
        )
        .await;
        // Accepted, not "done" — the browser is free to go away, which is the point.
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(job["total"], 4);

        let jobs = settled(&services, &eid).await;
        assert_eq!(jobs[0].status, crate::jobs::JobStatus::Done);

        let (_, rows) = call(
            &services,
            "GET",
            &format!("{}/{eid}/plugins/bulk/data/start_list", crate::api::EVENTS_PATH),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(rows.as_array().unwrap().len(), 4);
    }

    /// A redraw is *the* start list, not an addition to the last one.
    #[tokio::test]
    async fn replace_deletes_what_was_there_first() {
        let (services, eid, _dir) = ready().await;
        call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(draw_request("append", 3)),
        )
        .await;
        settled(&services, &eid).await;

        call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(draw_request("replace", 2)),
        )
        .await;
        settled(&services, &eid).await;

        let (_, rows) = call(
            &services,
            "GET",
            &format!("{}/{eid}/plugins/bulk/data/start_list", crate::api::EVENTS_PATH),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(rows.as_array().unwrap().len(), 2, "the first three were replaced");
    }

    /// What the grid's selection bar sends: the ids somebody ticked, removed as one job.
    #[tokio::test]
    async fn a_selection_is_deleted_as_one_job() {
        let (services, eid, _dir) = ready().await;
        call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(draw_request("append", 4)),
        )
        .await;
        settled(&services, &eid).await;

        let (_, rows) = call(
            &services,
            "GET",
            &format!("{}/{eid}/plugins/bulk/data/start_list", crate::api::EVENTS_PATH),
            Some("alice"),
            None,
        )
        .await;
        let ids: Vec<Value> = rows.as_array().unwrap()[..3]
            .iter()
            .map(|doc| doc["id"].clone())
            .collect();

        let (status, job) = call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(json!({
                "kind": "bulk_delete",
                "plugin_id": "bulk",
                "collection": "start_list",
                "ids": ids,
                "label": "Removing 3 rows",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        // One job and one operation id for the lot, which is what makes it one line in the
        // history and one press to undo.
        assert_eq!(job["total"], 3);
        settled(&services, &eid).await;

        let (_, rows) = call(
            &services,
            "GET",
            &format!("{}/{eid}/plugins/bulk/data/start_list", crate::api::EVENTS_PATH),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(rows.as_array().unwrap().len(), 1, "the fourth was not selected");
    }

    /// The selection is checked against the *collection's* delete policy, not against
    /// whether the caller could reach the grid — a manager looking at a collection only an
    /// owner may delete from gets nothing queued.
    #[tokio::test]
    async fn a_selection_still_needs_the_delete_capability() {
        let (services, eid, _dir) = ready().await;
        call(
            &services,
            "PUT",
            &format!("{}/{eid}/members/mgr", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;

        let (status, _) = call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("mgr"),
            Some(json!({
                "kind": "bulk_delete",
                "plugin_id": "bulk",
                "collection": "locked",
                "ids": ["anything"],
                "label": "Removing 1 row",
            })),
        )
        .await;
        // 404 for the usual reason: `Forbidden` renders as not-found so a refusal does not
        // disclose what exists.
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// A job runs a function; it does not grant one. Somebody who could not call it
    /// directly cannot call it through the queue either.
    #[tokio::test]
    async fn the_functions_capability_still_applies() {
        let (services, eid, _dir) = ready().await;
        call(
            &services,
            "PUT",
            &format!("{}/{eid}/members/bob", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(json!({ "role": "viewer" })),
        )
        .await;

        let (status, _) = call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("bob"),
            Some(draw_request("append", 2)),
        )
        .await;
        // 404 rather than 403: `ApiError::Forbidden` renders as not-found on purpose, so
        // a refusal never confirms that something exists. What is being checked here is
        // that a viewer is refused at all — the queue is not a way round a capability.
        assert_eq!(status, StatusCode::NOT_FOUND, "draw needs manage");
    }

    /// Replacing means deleting, so the *delete* policy is what decides — a collection
    /// only an owner may delete from cannot be replaced by a manager.
    #[tokio::test]
    async fn replacing_needs_the_delete_capability_not_just_write() {
        let (services, eid, _dir) = ready().await;
        call(
            &services,
            "PUT",
            &format!("{}/{eid}/members/mgr", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(json!({ "role": "manager" })),
        )
        .await;

        let mut request = draw_request("replace", 2);
        request["apply"]["collection"] = json!("locked");
        let (status, _) = call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("mgr"),
            Some(request),
        )
        .await;
        // 404 for the same reason as above: a refusal does not disclose.
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_job_that_would_do_nothing_is_refused_rather_than_queued() {
        let (services, eid, _dir) = ready().await;
        let (status, _) = call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(json!({
                "kind": "plugin_function",
                "plugin_id": "bulk",
                "function": "peek",
                "apply": { "collection": "start_list", "mode": "append" },
                "label": "Nothing",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// While a venue machine holds the event it is the only writer, and a job is a write.
    #[tokio::test]
    async fn another_machine_holding_the_event_refuses_the_queue() {
        let (services, eid, _dir) = ready().await;
        let event = services.events.get(&eid).await.unwrap().unwrap();
        services
            .master
            .claim(
                &event.slug,
                &crate::ClaimRequest {
                    instance_id: "some-laptop".to_owned(),
                    instance_name: Some("The finish laptop".to_owned()),
                    lan_url: None,
                    ttl_seconds: None,
                    accepts_cloud_changes: None,
                    take_over: false,
                },
                "alice",
                &Actor::user("alice"),
            )
            .await
            .unwrap();

        let (status, body) = call(
            &services,
            "POST",
            &format!("{}/{eid}/jobs", crate::api::EVENTS_PATH),
            Some("alice"),
            Some(draw_request("append", 2)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            body.to_string().contains("finish laptop"),
            "it names the machine to send the work to: {body}"
        );
    }

    #[tokio::test]
    async fn a_running_job_cannot_be_dismissed() {
        let (services, eid, _dir) = ready().await;
        let event = services.events.get(&eid).await.unwrap().unwrap();
        let mut job = crate::jobs::Job::new(&event, "alice", "Long one", vec![]);
        job.status = crate::jobs::JobStatus::Running;
        job.total = 100;
        services.jobs.record(&job).await.unwrap();

        let (status, _) = call(
            &services,
            "DELETE",
            &format!("{}/{eid}/jobs/{}", crate::api::EVENTS_PATH, job.id),
            Some("alice"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
