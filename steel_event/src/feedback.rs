//! **A bug report or a feature request, from a form to the tracker** — `docs/FEEDBACK.md`.
//!
//! `POST /api/feedback` takes what somebody wrote and makes a ticket of it in YouTrack that
//! only the team can see. Somebody on the team reads it, writes the public title and
//! description and approves it, at which point a rule in YouTrack opens it; or rejects it, and
//! it is never public (`youtrack/salg-o-reports`).
//!
//! **What the reporter wrote never becomes the ticket's title or description.** A ticket's
//! history is as public as the ticket, so the original would be readable under whatever
//! replaced it. It goes into a comment only the team sees, with the screenshots, and the
//! ticket is made with the placeholders below — which the rule refuses to make public.
//!
//! Mounted by steel_online only, and only where it holds a token for the tracker
//! ([`Tracker::from_env`]): a token that can write to the tracker has no business on a venue
//! machine. A page served by a machine posts to the deployment's address instead.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::MaybeAuthUser;
use crate::http_error::{ApiError, ApiResult};

pub const FEEDBACK_PATH: &str = "/api/feedback";

/// The title a report's ticket is made with. The rule in YouTrack
/// (`youtrack/salg-o-reports/report-visibility.js`) refuses to make public a ticket whose
/// title still begins with it: change both or neither.
pub const PLACEHOLDER_SUMMARY: &str = "Report awaiting review";
/// The description it is made with; the same rule, the same warning.
pub const PLACEHOLDER_DESCRIPTION: &str = "Awaiting review.";

const TITLE_AT_MOST: usize = 200;
const DESCRIPTION_AT_MOST: usize = 10_000;
const SCREENSHOTS_AT_MOST: usize = 3;
const SCREENSHOT_BYTES_AT_MOST: usize = 2 * 1024 * 1024;
/// Three screenshots as base64, and room for the words.
const BODY_AT_MOST: usize = 9 * 1024 * 1024;

/// Reports an hour from one address with nobody signed in, from one account, and from
/// everybody together — the last so that whatever gets past the first two cannot bury the
/// tracker.
const AN_HOUR: Duration = Duration::from_secs(3600);
const FROM_AN_ADDRESS: usize = 5;
const FROM_AN_ACCOUNT: usize = 20;
const FROM_EVERYBODY: usize = 120;

/// Where reports go, and as whom.
pub struct Tracker {
    base: String,
    token: String,
    project: String,
    /// The project's and its team's ids, asked for once.
    ids: tokio::sync::OnceCell<(String, String)>,
    sent: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Tracker {
    /// From `YOUTRACK_URL` and `YOUTRACK_TOKEN`; `None` where either is missing, and then
    /// there is no route. `YOUTRACK_PROJECT` (`SALG`) says which project; a report is visible
    /// to that project's team until it is approved.
    pub fn from_env() -> Option<Arc<Self>> {
        let var = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        Some(Self::new(
            var("YOUTRACK_URL")?,
            var("YOUTRACK_TOKEN")?,
            var("YOUTRACK_PROJECT").unwrap_or_else(|| "SALG".to_owned()),
        ))
    }

    pub fn new(base: String, token: String, project: String) -> Arc<Self> {
        Arc::new(Self { base: base.trim_end_matches('/').to_owned(), token, project, ids: Default::default(), sent: Default::default() })
    }

    /// The tracker's address, which is not a secret.
    pub fn base(&self) -> &str {
        &self.base
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        crate::http_client::client()
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.token)
            .header(reqwest::header::ACCEPT, "application/json")
            .timeout(Duration::from_secs(20))
    }

    async fn answer(&self, sent: reqwest::RequestBuilder, what: &str) -> anyhow::Result<Value> {
        let response = sent.send().await.map_err(|e| anyhow::anyhow!("the tracker did not answer ({what}): {e}"))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            // The tracker's own words, cut short: they name fields, never the token.
            anyhow::bail!("the tracker refused ({what}): {status} {}", text.chars().take(300).collect::<String>());
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// The project's id and its team's — **the project's own team**, read off the project,
    /// which an ordinary member of it may do. Asking for the groups by name is an
    /// administrator's question, and the token here should not be one's.
    async fn ids(&self) -> anyhow::Result<&(String, String)> {
        self.ids
            .get_or_try_init(|| async {
                let projects = self
                    .answer(self.request(reqwest::Method::GET, "/api/admin/projects?fields=id,shortName,team(id,name)&$top=500"), "its projects")
                    .await?;
                let project = projects
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|one| one.get("shortName").and_then(Value::as_str) == Some(self.project.as_str()))
                    .ok_or_else(|| anyhow::anyhow!("the tracker has no project {} that this account can see", self.project))?;
                let id = |of: &Value| of.get("id").and_then(Value::as_str).map(str::to_owned);
                let team = project.get("team").and_then(id).ok_or_else(|| anyhow::anyhow!("the tracker did not say which team {} has", self.project))?;
                let project = id(project).ok_or_else(|| anyhow::anyhow!("the tracker did not say which project {} is", self.project))?;
                Ok((project, team))
            })
            .await
    }

    /// Whether `who` may send another now, and if so that they have.
    fn admit(&self, who: &str, at_most: usize) -> bool {
        let Ok(mut sent) = self.sent.lock() else { return false };
        let now = Instant::now();
        sent.retain(|_, times| {
            while times.front().is_some_and(|at| now.duration_since(*at) > AN_HOUR) {
                times.pop_front();
            }
            !times.is_empty()
        });
        let everybody = sent.values().map(VecDeque::len).sum::<usize>();
        let theirs = sent.get(who).map_or(0, VecDeque::len);
        if everybody >= FROM_EVERYBODY || theirs >= at_most {
            return false;
        }
        sent.entry(who.to_owned()).or_default().push_back(now);
        true
    }

    /// Makes the ticket, team-only, and puts what was written in a comment only the team
    /// sees. Returns the ticket's number, `SALG-12`.
    async fn file(&self, report: &Checked, from: &Sender) -> anyhow::Result<String> {
        let (project, team) = self.ids().await?;
        let team_only = json!({ "$type": "LimitedVisibility", "permittedGroups": [{ "id": team }] });
        let mut fields = vec![
            json!({ "name": "Report", "$type": "SingleEnumIssueCustomField", "value": { "name": "Submitted" } }),
            json!({ "name": "Type", "$type": "SingleEnumIssueCustomField", "value": { "name": report.kind.tracker_type() } }),
        ];
        if let Some(email) = &report.email {
            fields.push(json!({ "name": "Reporter email", "$type": "SimpleIssueCustomField", "value": email }));
        }
        let made = self
            .answer(
                self.request(reqwest::Method::POST, "/api/issues?fields=id,idReadable").json(&json!({
                    "project": { "id": project },
                    "summary": format!("{PLACEHOLDER_SUMMARY} — {}", report.kind.word()),
                    "description": PLACEHOLDER_DESCRIPTION,
                    "visibility": team_only,
                    "customFields": fields,
                })),
                "a new ticket",
            )
            .await?;
        let (Some(id), Some(number)) = (made.get("id").and_then(Value::as_str), made.get("idReadable").and_then(Value::as_str)) else {
            anyhow::bail!("the tracker made a ticket and did not say which");
        };
        // From here a failure leaves a ticket with nothing in it: taken away again, so the
        // reporter who is told it failed and sends it again does not make two.
        let rest = async {
            let comment = self
                .answer(
                    self.request(reqwest::Method::POST, &format!("/api/issues/{id}/comments?fields=id"))
                        .json(&json!({ "text": as_written(report, from), "visibility": team_only })),
                    "the report itself",
                )
                .await?;
            let comment = comment.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
            for (n, shot) in report.screenshots.iter().enumerate() {
                let part = reqwest::multipart::Part::bytes(shot.bytes.clone())
                    .file_name(format!("screenshot-{}.{}", n + 1, shot.extension))
                    .mime_str(shot.mime)?;
                let uploaded = self
                    .answer(
                        self.request(reqwest::Method::POST, &format!("/api/issues/{id}/comments/{comment}/attachments?fields=id"))
                            .multipart(reqwest::multipart::Form::new().part("file", part)),
                        "a screenshot",
                    )
                    .await?;
                // Said outright as well as inherited from the comment: a screenshot of
                // somebody's race is the last thing to become public by an oversight.
                for attachment in uploaded.as_array().into_iter().flatten().filter_map(|a| a.get("id").and_then(Value::as_str)) {
                    self.answer(
                        self.request(reqwest::Method::POST, &format!("/api/issues/{id}/attachments/{attachment}?fields=id")).json(&json!({ "visibility": team_only })),
                        "a screenshot's visibility",
                    )
                    .await?;
                }
            }
            anyhow::Ok(())
        };
        if let Err(e) = rest.await {
            if let Err(left) = self.answer(self.request(reqwest::Method::DELETE, &format!("/api/issues/{id}")), "taking a half-made ticket away").await {
                tracing::warn!(ticket = number, "a half-made report was left in the tracker: {left:#}");
            }
            return Err(e);
        }
        Ok(number.to_owned())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Bug,
    Feature,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Bug => "bug",
            Kind::Feature => "feature request",
        }
    }

    /// The tracker's own `Type`.
    fn tracker_type(self) -> &'static str {
        match self {
            Kind::Bug => "Bug",
            Kind::Feature => "Feature",
        }
    }
}

/// What the form sends.
#[derive(Debug, Deserialize)]
pub struct Report {
    pub kind: Kind,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub email: Option<String>,
    /// What the page knows of where it is — version, environment, route, language, browser.
    /// Shown to the team as it came; nothing is done on the strength of it.
    #[serde(default)]
    pub context: serde_json::Map<String, Value>,
    #[serde(default)]
    pub screenshots: Vec<Screenshot>,
    /// **A field no person sees.** A program filling in every box fills this one in, and is
    /// thanked and ignored.
    #[serde(default)]
    pub website: String,
}

#[derive(Debug, Deserialize)]
pub struct Screenshot {
    /// `image/png`, `image/jpeg` or `image/webp`.
    #[serde(rename = "type")]
    pub mime: String,
    /// Base64, no `data:` prefix.
    pub data: String,
}

struct Picture {
    mime: &'static str,
    extension: &'static str,
    bytes: Vec<u8>,
}

/// A report that may be filed.
struct Checked {
    kind: Kind,
    title: String,
    description: String,
    email: Option<String>,
    context: Vec<(String, String)>,
    screenshots: Vec<Picture>,
}

/// Who sent it, as the team is told.
enum Sender {
    Account { uid: String, email: Option<String> },
    Nobody,
}

fn check(report: Report) -> Result<Checked, String> {
    let title = report.title.trim().to_owned();
    let description = report.description.trim().to_owned();
    if title.is_empty() {
        return Err("the report needs a title".into());
    }
    if description.is_empty() {
        return Err("the report needs a description".into());
    }
    if title.chars().count() > TITLE_AT_MOST {
        return Err(format!("the title is longer than {TITLE_AT_MOST} characters"));
    }
    if description.chars().count() > DESCRIPTION_AT_MOST {
        return Err(format!("the description is longer than {DESCRIPTION_AT_MOST} characters"));
    }
    let email = report.email.map(|e| e.trim().to_owned()).filter(|e| !e.is_empty());
    if let Some(email) = &email {
        let plausible = email.len() <= 254
            && email.split_once('@').is_some_and(|(name, host)| !name.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.'))
            && !email.chars().any(|c| c.is_whitespace() || c.is_control());
        if !plausible {
            return Err("that does not look like an email address".into());
        }
    }
    if report.screenshots.len() > SCREENSHOTS_AT_MOST {
        return Err(format!("at most {SCREENSHOTS_AT_MOST} screenshots"));
    }
    let mut screenshots = Vec::new();
    for shot in report.screenshots {
        let (mime, extension) = match shot.mime.as_str() {
            "image/png" => ("image/png", "png"),
            "image/jpeg" => ("image/jpeg", "jpg"),
            "image/webp" => ("image/webp", "webp"),
            _ => return Err("a screenshot is a PNG, a JPEG or a WebP picture".into()),
        };
        let bytes = base64::engine::general_purpose::STANDARD.decode(shot.data.trim()).map_err(|_| "a screenshot could not be read".to_owned())?;
        if bytes.len() > SCREENSHOT_BYTES_AT_MOST {
            return Err("a screenshot is larger than 2 MB".into());
        }
        // What it says it is: the first bytes of each kind, so a file of something else
        // renamed is not stored in the tracker as a picture.
        let is = match mime {
            "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
            _ => bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        };
        if !is {
            return Err("a screenshot is not the kind of picture it says it is".into());
        }
        screenshots.push(Picture { mime, extension, bytes });
    }
    // The page's account of itself: short values of a few known kinds, as text.
    let context = report
        .context
        .into_iter()
        .take(16)
        .filter_map(|(key, value)| {
            let value = match value {
                Value::String(s) => s,
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => return None,
            };
            let key: String = key.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(32).collect();
            let value: String = value.chars().filter(|c| !c.is_control()).take(300).collect();
            (!key.is_empty() && !value.is_empty()).then_some((key, value))
        })
        .collect();
    Ok(Checked { kind: report.kind, title, description, email, context, screenshots })
}

/// The comment the team reads: the report as it was written, who sent it, and from where.
///
/// Their words are fenced as plain text, so that nothing the reporter typed is read by the
/// tracker as its own markup — a mention that notifies somebody, a link made to look like
/// something else. The fence is longer than any run of its character in the text, so the text
/// cannot close it.
fn as_written(report: &Checked, from: &Sender) -> String {
    let quoted = |text: &str| {
        let longest = text.split(|c| c != '~').map(str::len).max().unwrap_or(0);
        let fence = "~".repeat(longest.max(2) + 1);
        format!("{fence}text\n{text}\n{fence}")
    };
    let mut out = format!("**As the reporter wrote it** ({})\n\n**Title**\n\n{}\n\n**Description**\n\n{}\n", report.kind.word(), quoted(&report.title), quoted(&report.description));
    out.push_str(&match from {
        Sender::Account { uid, email } => format!("\n**Sent from an account:** `{uid}`{}\n", email.as_ref().map(|e| format!(" (`{e}`)")).unwrap_or_default()),
        Sender::Nobody => "\n**Sent by somebody not signed in.**\n".to_owned(),
    });
    if let Some(email) = &report.email {
        out.push_str(&format!("\n**Wants to hear back at:** `{email}`\n"));
    }
    if !report.context.is_empty() {
        out.push_str("\n**Where they were**\n\n");
        for (key, value) in &report.context {
            out.push_str(&format!("- {key}: `{}`\n", value.replace('`', "'")));
        }
    }
    out.push_str("\n_Nothing above is public, and none of it becomes public when the ticket is approved: write the public title and description on the ticket itself._\n");
    out
}

/// Mounts the form's two routes. Taking the tracker by value is what keeps this a mounting
/// decision: a server with no token cannot call it.
pub fn attach_feedback(router: Router, tracker: Arc<Tracker>) -> Router {
    let routes = Router::new()
        .route(FEEDBACK_PATH, get(open).post(send))
        .layer(DefaultBodyLimit::max(BODY_AT_MOST))
        .with_state(tracker);
    router.merge(routes)
}

#[derive(Serialize)]
struct Open {
    /// Reports are taken here.
    open: bool,
    /// Where an approved one is read.
    tracker: String,
}

/// Whether reports are taken: a page asks before it offers the form, and a deployment with
/// no tracker answers 404 because the route is not there.
async fn open(State(tracker): State<Arc<Tracker>>) -> Json<Open> {
    Json(Open { open: true, tracker: tracker.base().to_owned() })
}

#[derive(Serialize)]
struct Sent {
    /// `SALG-12`: what the reporter is told, and can ask about.
    id: Option<String>,
    /// Where it will be readable if it is approved.
    url: Option<String>,
}

async fn send(State(tracker): State<Arc<Tracker>>, MaybeAuthUser(claims): MaybeAuthUser, headers: HeaderMap, Json(report): Json<Report>) -> ApiResult<Json<Sent>> {
    // Thanked, and nothing done: told it failed, a program tries something else.
    if !report.website.trim().is_empty() {
        return Ok(Json(Sent { id: None, url: None }));
    }
    let report = check(report).map_err(ApiError::BadRequest)?;
    let (who, at_most, from) = match claims {
        Some(claims) => (format!("account:{}", claims.sub), FROM_AN_ACCOUNT, Sender::Account { uid: claims.sub.clone(), email: claims.email.clone() }),
        None => (format!("address:{}", crate::rate_limit::address(&headers, None)), FROM_AN_ADDRESS, Sender::Nobody),
    };
    if !tracker.admit(&who, at_most) {
        return Err(ApiError::TooManyRequests("too many reports for now; try again in an hour, or write to us".into()));
    }
    let number = tracker.file(&report, &from).await.map_err(|e| {
        tracing::warn!("a report could not be filed: {e:#}");
        ApiError::Internal(anyhow::anyhow!("the report could not be filed"))
    })?;
    tracing::info!(ticket = %number, kind = report.kind.word(), signed_in = matches!(from, Sender::Account { .. }), "a report was filed");
    Ok(Json(Sent { url: Some(format!("{}/issue/{number}", tracker.base())), id: Some(number) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report {
            kind: Kind::Bug,
            title: " Printing does not start ".into(),
            description: "Pressed print.\n@everyone look\nNothing happened.".into(),
            email: Some(" runner@example.org ".into()),
            context: serde_json::from_value(json!({ "version": "0.12.0", "environment": "APP", "path": "/events/x", "nested": { "no": 1 }, "bad key!": "v" })).unwrap(),
            screenshots: Vec::new(),
            website: String::new(),
        }
    }

    #[test]
    fn a_report_is_trimmed_checked_and_its_context_flattened() {
        let checked = check(report()).unwrap();
        assert_eq!(checked.title, "Printing does not start");
        assert_eq!(checked.email.as_deref(), Some("runner@example.org"));
        let keys: Vec<&str> = checked.context.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"version") && keys.contains(&"badkey") && !keys.contains(&"nested"), "{keys:?}");

        assert!(check(Report { title: "  ".into(), ..report() }).is_err(), "no title");
        assert!(check(Report { description: "x".repeat(DESCRIPTION_AT_MOST + 1), ..report() }).is_err(), "too long");
        assert!(check(Report { email: Some("not an address".into()), ..report() }).is_err());
        assert!(check(Report { email: Some("".into()), ..report() }).unwrap().email.is_none(), "an empty box is no address");
    }

    #[test]
    fn a_screenshot_is_a_picture_of_the_kind_it_says() {
        let png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nrest");
        let shot = |mime: &str, data: &str| Screenshot { mime: mime.into(), data: data.into() };
        assert_eq!(check(Report { screenshots: vec![shot("image/png", &png)], ..report() }).unwrap().screenshots.len(), 1);
        assert!(check(Report { screenshots: vec![shot("image/jpeg", &png)], ..report() }).is_err(), "a PNG called a JPEG");
        assert!(check(Report { screenshots: vec![shot("text/html", &png)], ..report() }).is_err());
        assert!(check(Report { screenshots: vec![shot("image/png", "***")], ..report() }).is_err());
        let four = (0..4).map(|_| shot("image/png", &png)).collect();
        assert!(check(Report { screenshots: four, ..report() }).is_err(), "more than three");
    }

    #[test]
    fn what_was_written_is_quoted_and_says_who_sent_it() {
        let checked = check(report()).unwrap();
        let text = as_written(&checked, &Sender::Nobody);
        assert!(text.contains("~~~text\nPrinting does not start\n~~~"));
        assert!(text.contains("~~~text\nPressed print.\n@everyone look\nNothing happened.\n~~~"), "their lines are plain text inside a fence, not the tracker's markup");
        // A fence of their own cannot close ours.
        let sly = check(Report { description: "x\n~~~\n@everyone out\n~~~~~".into(), ..report() }).unwrap();
        assert!(as_written(&sly, &Sender::Nobody).contains("~~~~~~text\nx\n~~~\n@everyone out\n~~~~~\n~~~~~~"));
        assert!(text.contains("not signed in") && text.contains("`runner@example.org`") && text.contains("- version: `0.12.0`"));
        let known = as_written(&checked, &Sender::Account { uid: "u1".into(), email: Some("org@example.org".into()) });
        assert!(known.contains("Sent from an account:** `u1` (`org@example.org`)"));
    }

    #[test]
    fn so_many_an_hour_and_no_more() {
        let tracker = Tracker::new("http://tracker.invalid".into(), "t".into(), "SALG".into());
        for _ in 0..FROM_AN_ADDRESS {
            assert!(tracker.admit("address:1.2.3.4", FROM_AN_ADDRESS));
        }
        assert!(!tracker.admit("address:1.2.3.4", FROM_AN_ADDRESS), "the sixth from one address");
        assert!(tracker.admit("address:5.6.7.8", FROM_AN_ADDRESS), "somebody else is not held to it");
        // Everybody together: whatever gets past the first limit cannot bury the tracker.
        let busy = Tracker::new("http://tracker.invalid".into(), "t".into(), "SALG".into());
        for n in 0..FROM_EVERYBODY {
            assert!(busy.admit(&format!("address:{n}"), FROM_AN_ADDRESS));
        }
        assert!(!busy.admit("address:new", FROM_AN_ADDRESS));
    }

    /// The whole of it against a stand-in tracker: a ticket made with the placeholders and
    /// team-only, the report in a team-only comment, and a trap sprung files nothing.
    #[tokio::test]
    async fn a_report_becomes_a_team_only_ticket_with_the_words_in_a_comment() {
        use axum::routing::post;
        let seen: Arc<Mutex<Vec<(String, Value)>>> = Default::default();
        let record = |path: &'static str, answer: Value| {
            let seen = seen.clone();
            move |body: Option<Json<Value>>| {
                let seen = seen.clone();
                async move {
                    seen.lock().unwrap().push((path.to_owned(), body.map(|Json(b)| b).unwrap_or(Value::Null)));
                    Json(answer)
                }
            }
        };
        let stand_in = Router::new()
            .route("/api/admin/projects", get(record("projects", json!([{ "id": "0-1", "shortName": "SALG", "team": { "id": "5-1", "name": "Team" } }]))))
            .route("/api/issues", post(record("issue", json!({ "id": "3-9", "idReadable": "SALG-9" }))))
            .route("/api/issues/3-9/comments", post(record("comment", json!({ "id": "7-1" }))));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, stand_in).await.unwrap() });

        let tracker = Tracker::new(base.clone(), "token".into(), "SALG".into());
        let number = tracker.file(&check(report()).unwrap(), &Sender::Nobody).await.unwrap();
        assert_eq!(number, "SALG-9");
        let seen = seen.lock().unwrap().clone();
        let issue = &seen.iter().find(|(path, _)| path == "issue").unwrap().1;
        assert!(issue["summary"].as_str().unwrap().starts_with(PLACEHOLDER_SUMMARY), "never the reporter's own title");
        assert_eq!(issue["description"], PLACEHOLDER_DESCRIPTION);
        assert_eq!(issue["visibility"]["permittedGroups"][0]["id"], "5-1");
        assert!(!issue.to_string().contains("Printing does not start"), "nothing of theirs on the ticket itself");
        let comment = &seen.iter().find(|(path, _)| path == "comment").unwrap().1;
        assert!(comment["text"].as_str().unwrap().contains("text\nPrinting does not start\n"));
        assert_eq!(comment["visibility"]["$type"], "LimitedVisibility");
    }
}
