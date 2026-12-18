//! The deployment's own load, for its administrators: Redis, the container app, and each copy of it
//! running — read from Azure Monitor with the deployment's managed identity. `docs/DEPLOY_AZURE.md`,
//! *Monitoring*.
//!
//! Two sources. Production reads Azure itself (`STEEL_MONITOR_REDIS_ID`, `STEEL_MONITOR_APP_ID`,
//! set by `deploy.yml`). Any other server — the test system — is pointed at it
//! (`STEEL_MONITOR_FROM`) and relays the question with the caller's own token, so production
//! decides whether they are its administrator and no Azure credential lives anywhere else.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

const ARM: &str = "https://management.azure.com";
const METRICS_VERSION: &str = "2023-10-01";
const APPS_VERSION: &str = "2024-03-01";
const REDIS_VERSION: &str = "2024-10-01";
/// How long one answer is reused: Azure's metrics move by the minute.
const CACHE_FOR: Duration = Duration::from_secs(60);

/// Where the figures come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// This deployment's own resources, by their Azure ids.
    Azure { redis: String, app: String },
    /// Another deployment's monitoring, asked as the caller.
    Relay(String),
}

impl Source {
    /// `STEEL_MONITOR_FROM` relays to that deployment; `STEEL_MONITOR_REDIS_ID` with
    /// `STEEL_MONITOR_APP_ID` reads Azure; neither, and the page says monitoring is not set up.
    pub fn from_env() -> Option<Self> {
        let var = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        if let Some(from) = var("STEEL_MONITOR_FROM") {
            return Some(Self::Relay(from.trim_end_matches('/').to_owned()));
        }
        Some(Self::Azure { redis: var("STEEL_MONITOR_REDIS_ID")?, app: var("STEEL_MONITOR_APP_ID")? })
    }
}

/// A span of time and the step its points are taken at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, serde::Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    #[default]
    Hour,
    Day,
    Week,
    Month,
}

impl Range {
    fn span(self) -> (chrono::Duration, &'static str) {
        match self {
            Self::Hour => (chrono::Duration::hours(1), "PT1M"),
            Self::Day => (chrono::Duration::days(1), "PT15M"),
            Self::Week => (chrono::Duration::days(7), "PT1H"),
            Self::Month => (chrono::Duration::days(30), "PT6H"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Ask {
    #[serde(default)]
    range: Range,
}

/// `GET {SUPER_ADMIN_MONITORING_PATH}?range=hour|day|week|month` — administrators only.
pub fn attach(router: Router, services: Arc<Services>) -> Router {
    let source = Source::from_env();
    router.merge(
        Router::new()
            .route(crate::api::SUPER_ADMIN_MONITORING_PATH, get(answer))
            .with_state((services, source.map(Arc::new))),
    )
}

type MonitorState = (Arc<Services>, Option<Arc<Source>>);

async fn answer(
    State((services, source)): State<MonitorState>,
    AuthUser(claims): AuthUser,
    headers: HeaderMap,
    Query(ask): Query<Ask>,
) -> ApiResult<Json<Value>> {
    if !services.super_admins.contains(&claims) {
        return Err(ApiError::Forbidden);
    }
    let Some(source) = source else { return Ok(Json(json!({ "configured": false }))) };
    match source.as_ref() {
        Source::Relay(from) => relay(from, &headers, ask.range).await.map(Json),
        Source::Azure { redis, app } => Ok(Json(cached(redis, app, ask.range).await)),
    }
}

/// Asks another deployment, as the caller.
async fn relay(from: &str, headers: &HeaderMap, range: Range) -> ApiResult<Value> {
    let token = crate::auth::bearer(headers).ok_or(ApiError::Forbidden)?;
    let range = serde_json::to_value(range).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    let response = crate::http_client::client()
        .get(format!("{from}{}?range={range}", crate::api::SUPER_ADMIN_MONITORING_PATH))
        .bearer_auth(token)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("could not reach {from}: {e}")))?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::FORBIDDEN {
        return Ok(json!({ "configured": true, "relayed_from": from, "refused": true }));
    }
    let mut body: Value = response
        .error_for_status()
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("{from} answered {e}")))?
        .json()
        .await
        .map_err(|e| ApiError::Internal(e.into()))?;
    body["relayed_from"] = json!(from);
    Ok(body)
}

async fn cached(redis: &str, app: &str, range: Range) -> Value {
    static HELD: OnceLock<Mutex<HashMap<Range, (Instant, Value)>>> = OnceLock::new();
    let held = HELD.get_or_init(Default::default);
    if let Ok(held) = held.lock()
        && let Some((at, value)) = held.get(&range)
        && at.elapsed() < CACHE_FOR
    {
        return value.clone();
    }
    let report = report(redis, app, range).await;
    if let Ok(mut held) = held.lock() {
        held.insert(range, (Instant::now(), report.clone()));
    }
    report
}

/// Everything the page shows, gathered at once; a part that failed is named under `problems` and
/// the rest still answers.
async fn report(redis_id: &str, app_id: &str, range: Range) -> Value {
    let (span, step) = range.span();
    let end = chrono::Utc::now();
    let timespan = format!("{}/{}", (end - span).format("%Y-%m-%dT%H:%M:%SZ"), end.format("%Y-%m-%dT%H:%M:%SZ"));
    let recent = format!(
        "{}/{}",
        (end - chrono::Duration::minutes(10)).format("%Y-%m-%dT%H:%M:%SZ"),
        end.format("%Y-%m-%dT%H:%M:%SZ")
    );
    let redis_metrics = "usedmemory,usedmemorypercentage,serverLoad,operationsPerSecond,connectedclients,cacheLatency,evictedkeys,totalkeys";
    let app_metrics = "Replicas,Requests,ResponseTime,RestartCount,CpuPercentage,MemoryPercentage";
    // A line per copy over an hour or a day; over a week every deployment and scale-up has left
    // a copy of its own, and their lines are noise beside the totals.
    let per_copy_lines = matches!(range, Range::Hour | Range::Day);
    let per_copy = "CpuPercentage,MemoryPercentage,UsageNanoCores,WorkingSetBytes";
    let (redis_path, app_path) =
        (format!("{redis_id}?api-version={REDIS_VERSION}"), format!("{app_id}?api-version={APPS_VERSION}"));
    let (redis_res, redis_series, app_res, app_series, copies_series, copies_now, replicas) = tokio::join!(
        arm(&redis_path),
        metrics(redis_id, redis_metrics, &timespan, step, None),
        arm(&app_path),
        metrics(app_id, app_metrics, &timespan, step, None),
        async {
            if per_copy_lines {
                metrics(app_id, "CpuPercentage,MemoryPercentage", &timespan, step, Some("podName")).await
            } else {
                Ok(Value::Array(vec![]))
            }
        },
        metrics(app_id, per_copy, &recent, "PT1M", Some("podName")),
        replicas(app_id),
    );
    let mut problems = Vec::new();
    let mut note = |what: &str, e: &anyhow::Error| problems.push(format!("{what}: {e:#}"));

    let redis = match (&redis_res, &redis_series) {
        (Ok(resource), Ok(series)) => json!({
            "name": resource["name"],
            "sku": resource["sku"]["name"],
            "high_availability": resource["properties"]["highAvailability"],
            "series": series,
        }),
        _ => {
            if let Err(e) = &redis_res {
                note("Redis", e);
            }
            if let Err(e) = &redis_series {
                note("Redis metrics", e);
            }
            Value::Null
        }
    };

    let app = match &app_res {
        Ok(resource) => {
            let container = &resource["properties"]["template"]["containers"][0];
            let scale = &resource["properties"]["template"]["scale"];
            let series = app_series.as_ref().map(|s| s.clone()).unwrap_or_else(|e| {
                note("Container app metrics", e);
                Value::Array(vec![])
            });
            let by_copy = copies_series.as_ref().map(|s| s.clone()).unwrap_or_else(|e| {
                note("Per-copy metrics", e);
                Value::Array(vec![])
            });
            let now = copies_now.as_ref().map(latest_by_copy).unwrap_or_else(|e| {
                note("Per-copy figures", e);
                HashMap::new()
            });
            let copies: Vec<Value> = replicas
                .as_ref()
                .map(|list| {
                    list.iter()
                        .map(|r| {
                            let name = r["name"].as_str().unwrap_or_default();
                            let mut copy = r.clone();
                            copy["now"] = now.get(name).cloned().unwrap_or(Value::Null);
                            copy
                        })
                        .collect()
                })
                .unwrap_or_else(|e| {
                    note("Running copies", e);
                    vec![]
                });
            json!({
                "name": resource["name"],
                "cpu": container["resources"]["cpu"],
                "memory": container["resources"]["memory"],
                "min_replicas": scale["minReplicas"],
                "max_replicas": scale["maxReplicas"],
                "revision": resource["properties"]["latestReadyRevisionName"],
                "copies": copies,
                "series": series,
                "by_copy": by_copy,
            })
        }
        Err(e) => {
            note("Container app", e);
            Value::Null
        }
    };
    json!({
        "configured": true,
        "range": range,
        "step": step,
        "generated_at": end.to_rfc3339(),
        "redis": redis,
        "app": app,
        "problems": problems,
    })
}

/// One Azure Resource Manager read, as this deployment's managed identity.
async fn arm(path: &str) -> Result<Value> {
    let token = crate::azure_identity::token(crate::azure_identity::MANAGEMENT).await?;
    let response = crate::http_client::client()
        .get(format!("{ARM}{path}"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(20))
        .send()
        .await?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let why = body["error"]["message"].as_str().unwrap_or("no reason given");
        bail!("{status}: {why}");
    }
    Ok(body)
}

/// Metric series of one resource: `[{metric, unit, copy?, points: [[time, value], …]}]`, the value
/// taken by the aggregation that means something for that metric. Split by `dimension` when given,
/// leaving out a copy that had no figure in the span.
async fn metrics(resource: &str, names: &str, timespan: &str, step: &str, dimension: Option<&str>) -> Result<Value> {
    let mut path = format!(
        "{resource}/providers/Microsoft.Insights/metrics?api-version={METRICS_VERSION}&metricnames={names}&timespan={timespan}&interval={step}&aggregation=Average,Maximum,Total"
    );
    if let Some(dimension) = dimension {
        path.push_str(&format!("&top=20&$filter={dimension}%20eq%20'*'"));
    }
    let body = arm(&path).await?;
    let mut out = Vec::new();
    for metric in body["value"].as_array().context("no metrics in the answer")? {
        let name = metric["name"]["value"].as_str().unwrap_or_default();
        let field = aggregation_of(name);
        for series in metric["timeseries"].as_array().into_iter().flatten() {
            let points: Vec<Value> = series["data"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| json!([p["timeStamp"], p[field]]))
                .collect();
            let copy = series["metadatavalues"].as_array().and_then(|m| m.first()).map(|m| m["value"].clone());
            if copy.is_some() && points.iter().all(|p| p[1].is_null()) {
                continue;
            }
            out.push(json!({ "metric": name, "unit": metric["unit"], "copy": copy, "points": points }));
        }
    }
    Ok(Value::Array(out))
}

/// Peaks for what must not run out, sums for what is counted, averages for the rest.
fn aggregation_of(metric: &str) -> &'static str {
    match metric {
        "Requests" | "RestartCount" | "evictedkeys" => "total",
        "ResponseTime" | "UsageNanoCores" | "WorkingSetBytes" => "average",
        _ => "maximum",
    }
}

/// Each copy's latest figure of each metric, from per-copy series.
fn latest_by_copy(series: &Value) -> HashMap<String, Value> {
    let mut out: HashMap<String, Value> = HashMap::new();
    for s in series.as_array().into_iter().flatten() {
        let (Some(copy), Some(metric)) = (s["copy"].as_str(), s["metric"].as_str()) else { continue };
        let latest = s["points"].as_array().and_then(|p| p.iter().rev().find(|p| !p[1].is_null())).map(|p| p[1].clone());
        out.entry(copy.to_owned()).or_insert_with(|| json!({}))[metric] = latest.unwrap_or(Value::Null);
    }
    out
}

/// The copies running now, across the active revisions: name, revision, since when, state,
/// restarts.
async fn replicas(app_id: &str) -> Result<Vec<Value>> {
    let revisions = arm(&format!("{app_id}/revisions?api-version={APPS_VERSION}")).await?;
    let mut out = Vec::new();
    for revision in revisions["value"].as_array().into_iter().flatten() {
        if revision["properties"]["active"] != json!(true) {
            continue;
        }
        let name = revision["name"].as_str().unwrap_or_default();
        let replicas = arm(&format!("{app_id}/revisions/{name}/replicas?api-version={APPS_VERSION}")).await?;
        for r in replicas["value"].as_array().into_iter().flatten() {
            let containers = r["properties"]["containers"].as_array().cloned().unwrap_or_default();
            let restarts: i64 = containers.iter().filter_map(|c| c["restartCount"].as_i64()).sum();
            out.push(json!({
                "name": r["name"],
                "revision": name,
                "created": r["properties"]["createdTime"],
                "state": r["properties"]["runningState"],
                "restarts": restarts,
                "ready": containers.iter().all(|c| c["ready"] == json!(true)),
            }));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The report against a real deployment: `STEEL_MONITOR_REDIS_ID`, `STEEL_MONITOR_APP_ID`, and a
    /// managed-identity endpoint (`IDENTITY_ENDPOINT`/`IDENTITY_HEADER`) — a stand-in that hands
    /// out a management token will do. Reads only.
    #[tokio::test]
    #[ignore]
    async fn a_real_report() {
        let (redis, app) = (std::env::var("STEEL_MONITOR_REDIS_ID").unwrap(), std::env::var("STEEL_MONITOR_APP_ID").unwrap());
        for range in [Range::Hour, Range::Month] {
            let report = report(&redis, &app, range).await;
            println!("{}", serde_json::to_string_pretty(&json!({
                "problems": report["problems"],
                "redis": { "name": report["redis"]["name"], "sku": report["redis"]["sku"], "series": report["redis"]["series"].as_array().map(|s| s.iter().map(|x| format!("{} {} pts", x["metric"], x["points"].as_array().map_or(0, Vec::len))).collect::<Vec<_>>()) },
                "app": { "cpu": report["app"]["cpu"], "memory": report["app"]["memory"], "max": report["app"]["max_replicas"], "copies": report["app"]["copies"], "series": report["app"]["series"].as_array().map(Vec::len), "by_copy": report["app"]["by_copy"].as_array().map(|s| s.iter().map(|x| format!("{} {}", x["metric"], x["copy"])).collect::<Vec<_>>()) },
            })).unwrap());
            assert!(report["problems"].as_array().unwrap().is_empty(), "{}", report["problems"]);
        }
    }

    #[test]
    fn each_copy_keeps_its_latest_figure() {
        let series = json!([
            { "metric": "CpuPercentage", "copy": "a", "points": [["t1", 3], ["t2", 5], ["t3", null]] },
            { "metric": "MemoryPercentage", "copy": "a", "points": [["t1", 8]] },
            { "metric": "CpuPercentage", "copy": "b", "points": [["t1", null]] },
        ]);
        let latest = latest_by_copy(&series);
        assert_eq!(latest["a"], json!({ "CpuPercentage": 5, "MemoryPercentage": 8 }));
        assert_eq!(latest["b"], json!({ "CpuPercentage": null }));
    }

    #[test]
    fn counted_metrics_are_summed_and_scarce_ones_peaked() {
        assert_eq!(aggregation_of("Requests"), "total");
        assert_eq!(aggregation_of("usedmemorypercentage"), "maximum");
        assert_eq!(aggregation_of("ResponseTime"), "average");
    }
}
