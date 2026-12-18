//! What a race's public page says about it beyond its name and days: where it is, when entries
//! open and close, links, and the documents its organisers put up — the bulletin, the final
//! details, maps. `docs/RACE_PAGE.md`.
//!
//! **Names and words, never access.** Everything here is shown to whoever may read the race and
//! changes nothing about who may do what. Managers set it (`PUT {EVENTS_PATH}/{id}/info`,
//! `…/documents`); the race's page reads it with the race (`PublicEvent`), its rounds from the
//! format (`Format::rounds`).
//!
//! **Documents are bytes in the file store** organisations host files in (`org_files`), under
//! `events/{event}/{document}`, their list on the event document beside — not inside — the
//! rest, so saving the venues cannot overwrite a file uploaded meanwhile. Only PDFs and images,
//! served with a sandboxing policy, so a file is never a page that runs in steel's name.
//!
//! Mounted by steel_online alone: the page is the cloud's, and a machine has no file store.

use serde::{Deserialize, Serialize};

use crate::http_error::{ApiError, ApiResult};

#[cfg(feature = "auth")]
pub use routes::{attach_event_info, rounds_of};

/// The largest document: a bulletin with maps in it is a few megabytes.
pub const MAX_DOCUMENT_BYTES: usize = 20 * 1024 * 1024;
const MAX_DOCUMENTS: usize = 50;
const MAX_VENUES: usize = 20;
const MAX_PERIODS: usize = 10;
const MAX_LINKS: usize = 40;
/// What a document may be: something a browser shows by itself and cannot run.
pub const DOCUMENT_EXTENSIONS: [&str; 5] = ["pdf", "jpg", "jpeg", "png", "webp"];

/// A place the race, or one of its rounds, is held.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Venue {
    #[serde(default)]
    pub id: String,
    /// The round it is for (`RoundInfo::id`); none for the race as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<String>,
    pub name: String,
    #[serde(default)]
    pub address: String,
    /// Decimal degrees, as typed and checked — strings so the race stays comparable whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lon: Option<String>,
}

/// One stretch of entries: "Alapáras", from, to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryPeriod {
    pub name: String,
    /// `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`, the venue's local time.
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
}

/// A link with a name: "Terepfotók", "Livelox E1".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<String>,
    pub title: String,
    pub url: String,
}

/// Everything the page shows that its organisers type in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventInfo {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub venues: Vec<Venue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entry_periods: Vec<EntryPeriod>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<NamedLink>,
}

impl EventInfo {
    pub fn is_empty(&self) -> bool {
        self.venues.is_empty() && self.entry_periods.is_empty() && self.links.is_empty()
    }
}

/// One uploaded document, as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDocument {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<String>,
    /// What it is: "Versenykiírás", "Áttekintő térkép".
    pub title: String,
    /// The file's own name, as it downloads.
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub uploaded_at: String,
}

fn text(value: &str, most: usize, what: &str) -> ApiResult<String> {
    let value = value.trim();
    if value.chars().count() > most {
        return Err(ApiError::BadRequest(format!("{what} is at most {most} characters")));
    }
    Ok(value.to_owned())
}

fn round_of(round: Option<&str>) -> ApiResult<Option<String>> {
    Ok(match round.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) if r.len() <= 64 && r.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) => Some(r.to_owned()),
        Some(_) => return Err(ApiError::BadRequest("no such round".into())),
        None => None,
    })
}

fn coordinate(value: Option<&str>, limit: f64) -> ApiResult<Option<String>> {
    let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else { return Ok(None) };
    let number: f64 = raw.replace(',', ".").parse().map_err(|_| ApiError::BadRequest(format!("{raw} is not a coordinate")))?;
    if !number.is_finite() || number.abs() > limit {
        return Err(ApiError::BadRequest(format!("{raw} is not a coordinate")));
    }
    Ok(Some(format!("{number:.6}")))
}

fn moment(value: &str) -> ApiResult<String> {
    let value = value.trim();
    let ok = value.is_empty()
        || chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
        || chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M").is_ok();
    if !ok {
        return Err(ApiError::BadRequest(format!("{value} is not a date")));
    }
    Ok(value.to_owned())
}

/// What may be stored, or why not: trimmed, bounded, every address a web one, every venue with
/// a name and either both coordinates or neither.
pub fn checked(info: EventInfo) -> ApiResult<EventInfo> {
    if info.venues.len() > MAX_VENUES || info.entry_periods.len() > MAX_PERIODS || info.links.len() > MAX_LINKS {
        return Err(ApiError::BadRequest("too many entries".into()));
    }
    let mut venues = Vec::new();
    for v in info.venues {
        let name = text(&v.name, 120, "a venue's name")?;
        if name.is_empty() {
            return Err(ApiError::BadRequest("a venue needs a name".into()));
        }
        let lat = coordinate(v.lat.as_deref(), 90.0)?;
        let lon = coordinate(v.lon.as_deref(), 180.0)?;
        if lat.is_some() != lon.is_some() {
            return Err(ApiError::BadRequest("a venue's position needs both coordinates".into()));
        }
        let id = if v.id.trim().is_empty() { uuid::Uuid::new_v4().simple().to_string()[..12].to_owned() } else { text(&v.id, 64, "an id")? };
        venues.push(Venue { id, round: round_of(v.round.as_deref())?, name, address: text(&v.address, 300, "an address")?, lat, lon });
    }
    let mut entry_periods = Vec::new();
    for p in info.entry_periods {
        let name = text(&p.name, 80, "a period's name")?;
        let (from, to) = (moment(&p.from)?, moment(&p.to)?);
        if name.is_empty() && from.is_empty() && to.is_empty() {
            continue;
        }
        if !from.is_empty() && !to.is_empty() && from > to {
            return Err(ApiError::BadRequest(format!("{name}: it ends before it begins")));
        }
        entry_periods.push(EntryPeriod { name, from, to });
    }
    let mut links = Vec::new();
    for l in info.links {
        let url = l.url.trim().to_owned();
        if url.is_empty() {
            continue;
        }
        if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 2000 || url.chars().any(char::is_whitespace) {
            return Err(ApiError::BadRequest(format!("{url} is not a web address")));
        }
        let title = text(&l.title, 120, "a link's name")?;
        links.push(NamedLink { round: round_of(l.round.as_deref())?, title: if title.is_empty() { url.clone() } else { title }, url });
    }
    Ok(EventInfo { venues, entry_periods, links })
}

/// The document's file name, or why it cannot be one.
pub fn checked_name(name: &str) -> ApiResult<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if base.is_empty() || base.len() > 120 || base.starts_with('.') || base.chars().any(|c| c.is_control() || "\"<>|:*?".contains(c)) {
        return Err(ApiError::BadRequest("a document needs a plain file name".into()));
    }
    let extension = base.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !DOCUMENT_EXTENSIONS.contains(&extension.as_str()) {
        return Err(ApiError::BadRequest(format!("a document is a {} file", DOCUMENT_EXTENSIONS.join(", "))));
    }
    Ok(base.to_owned())
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref() {
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    }
}

#[cfg(feature = "auth")]
mod routes {
    use std::sync::Arc;

    use anyhow::anyhow;
    use axum::body::Bytes;
    use axum::extract::{DefaultBodyLimit, Path, Query, State};
    use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{patch, post, put};
    use axum::{Json, Router};
    use serde::Deserialize;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::api::{EVENTS_PATH, EventSummary};
    use crate::audit::Actor;
    use crate::auth::{AuthUser, MaybeAuthUser};
    use crate::org_files::FileStore;
    use crate::services::Services;

    fn blob_key(event_id: &str, document_id: &str) -> String {
        format!("events/{event_id}/{document_id}")
    }

    /// The race's rounds as its format lists them, for its page; none for a format run in one go.
    pub async fn rounds_of(services: &Services, event: &crate::event::Event) -> anyhow::Result<Vec<steel_formats::RoundInfo>> {
        let Some(binding) = event.schema.as_ref() else { return Ok(Vec::new()) };
        let Some(format) = crate::format_host::native(&binding.plugin_id) else { return Ok(Vec::new()) };
        let Some(collection) = format.rounds_collection() else { return Ok(Vec::new()) };
        let ns = crate::format_host::data_namespace(&event.slug, &binding.plugin_id, collection);
        let docs: Vec<serde_json::Value> =
            services.events.core().get_by_prefix::<serde_json::Value>(&ns, "", "$").await?.into_iter().map(|(_, d)| d).collect();
        let config = binding.config.as_object().cloned().unwrap_or_default();
        Ok(format.rounds(&docs, &config))
    }

    pub fn attach_event_info(router: Router, services: Arc<Services>, store: Option<FileStore>) -> Router {
        let state = Arc::new(InfoState { services, store });
        let documents = format!("{EVENTS_PATH}/{{id}}/documents");
        router.merge(
            Router::new()
                .route(&format!("{EVENTS_PATH}/{{id}}/info"), put(set_info))
                .route(&documents, post(upload).layer(DefaultBodyLimit::max(MAX_DOCUMENT_BYTES + 64 * 1024)))
                .route(&format!("{documents}/{{doc}}"), patch(update_document).delete(delete_document).get(download))
                .with_state(state),
        )
    }

    struct InfoState {
        services: Arc<Services>,
        store: Option<FileStore>,
    }

    /// The race, when the caller may change what its page says: a manager or owner.
    async fn managed(services: &Services, id: &str, claims: &crate::auth::FirebaseClaims) -> ApiResult<(crate::event::Event, crate::rbac::Role)> {
        let (event, role) = crate::events_http::authorize(services, id, claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        Ok((event, role))
    }

    /// `PUT {EVENTS_PATH}/{id}/info` — venues, entry periods and links, whole. Documents are theirs.
    async fn set_info(
        State(state): State<Arc<InfoState>>,
        AuthUser(claims): AuthUser,
        Path(id): Path<String>,
        Json(body): Json<EventInfo>,
    ) -> ApiResult<Json<EventSummary>> {
        let (event, role) = managed(&state.services, &id, &claims).await?;
        let info = checked(body)?;
        let event = state.services.events.set_info(&event.id, info, &Actor::from_claims(&claims)).await?;
        Ok(Json(crate::events_http::summarise(event, role)))
    }

    #[derive(Debug, Deserialize)]
    struct UploadQuery {
        name: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        round: Option<String>,
    }

    /// `POST {EVENTS_PATH}/{id}/documents?name=&title=&round=` — the body is the file.
    async fn upload(
        State(state): State<Arc<InfoState>>,
        AuthUser(claims): AuthUser,
        Path(id): Path<String>,
        Query(query): Query<UploadQuery>,
        body: Bytes,
    ) -> ApiResult<(StatusCode, Json<EventDocument>)> {
        let (event, _) = managed(&state.services, &id, &claims).await?;
        let store = state.store.as_ref().ok_or_else(|| ApiError::BadRequest("this deployment keeps no files".into()))?;
        let name = checked_name(&query.name)?;
        if body.is_empty() {
            return Err(ApiError::BadRequest("the file is empty".into()));
        }
        if body.len() > MAX_DOCUMENT_BYTES {
            return Err(ApiError::BadRequest(format!("a document is at most {} MB", MAX_DOCUMENT_BYTES / 1024 / 1024)));
        }
        if event.documents.len() >= MAX_DOCUMENTS {
            return Err(ApiError::BadRequest(format!("a race may have at most {MAX_DOCUMENTS} documents")));
        }
        let title = text(&query.title, 200, "a document's name")?;
        let document = EventDocument {
            id: uuid::Uuid::new_v4().simple().to_string(),
            round: round_of(query.round.as_deref())?,
            title: if title.is_empty() { name.clone() } else { title },
            name,
            size: body.len() as u64,
            sha256: Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect::<String>(),
            uploaded_at: steel_core::now_ts(),
        };
        // The bytes first: a listed document whose bytes never arrived would be a broken link.
        store.put(&blob_key(&event.id, &document.id), body).await.map_err(ApiError::Internal)?;
        let mut documents = event.documents.clone();
        documents.push(document.clone());
        state.services.events.set_documents(&event.id, documents, &Actor::from_claims(&claims)).await?;
        Ok((StatusCode::CREATED, Json(document)))
    }

    #[derive(Debug, Deserialize)]
    struct DocumentChange {
        #[serde(default)]
        title: Option<String>,
        /// `""` for the race as a whole.
        #[serde(default)]
        round: Option<String>,
    }

    async fn update_document(
        State(state): State<Arc<InfoState>>,
        AuthUser(claims): AuthUser,
        Path((id, doc)): Path<(String, String)>,
        Json(change): Json<DocumentChange>,
    ) -> ApiResult<Json<EventDocument>> {
        let (event, _) = managed(&state.services, &id, &claims).await?;
        let mut documents = event.documents.clone();
        let document = documents.iter_mut().find(|d| d.id == doc).ok_or(ApiError::NotFound)?;
        if let Some(title) = change.title {
            let title = text(&title, 200, "a document's name")?;
            document.title = if title.is_empty() { document.name.clone() } else { title };
        }
        if let Some(round) = change.round {
            document.round = round_of(Some(&round))?;
        }
        let changed = document.clone();
        state.services.events.set_documents(&event.id, documents, &Actor::from_claims(&claims)).await?;
        Ok(Json(changed))
    }

    async fn delete_document(
        State(state): State<Arc<InfoState>>,
        AuthUser(claims): AuthUser,
        Path((id, doc)): Path<(String, String)>,
    ) -> ApiResult<StatusCode> {
        let (event, _) = managed(&state.services, &id, &claims).await?;
        if !event.documents.iter().any(|d| d.id == doc) {
            return Err(ApiError::NotFound);
        }
        let documents: Vec<EventDocument> = event.documents.iter().filter(|d| d.id != doc).cloned().collect();
        // The list first: a listed document with no bytes is worse than bytes nobody can reach.
        state.services.events.set_documents(&event.id, documents, &Actor::from_claims(&claims)).await?;
        if let Some(store) = state.store.as_ref()
            && let Err(e) = store.delete(&blob_key(&event.id, &doc)).await
        {
            tracing::warn!(event = %event.id, document = %doc, "a deleted document's bytes stayed: {e:#}");
        }
        Ok(StatusCode::NO_CONTENT)
    }

    /// `GET {EVENTS_PATH}/{id}/documents/{doc}` — for whoever may read the race: anybody, for a
    /// public one; with its password, for a protected one; with a role, for a private one.
    #[derive(Debug, Deserialize)]
    struct DownloadQuery {
        /// A protected race's password, as a link can carry one — a plain link cannot send the
        /// header the page's own requests do, and the results page takes it the same way.
        #[serde(default)]
        key: Option<String>,
    }

    async fn download(
        State(state): State<Arc<InfoState>>,
        MaybeAuthUser(claims): MaybeAuthUser,
        Path((id, doc)): Path<(String, String)>,
        Query(query): Query<DownloadQuery>,
    ) -> ApiResult<Response> {
        let presented = query.key.filter(|k| !k.is_empty()).or_else(crate::event_password::presented);
        let (event, _) = crate::event_password::with_presented(
            presented,
            crate::events_http::authorize_public(&state.services, &id, claims.as_ref()),
        )
        .await?;
        let document = event.documents.iter().find(|d| d.id == doc).ok_or(ApiError::NotFound)?;
        let store = state.store.as_ref().ok_or(ApiError::NotFound)?;
        let bytes = store.get(&blob_key(&event.id, &document.id)).await.map_err(|e| ApiError::Internal(anyhow!("{e:#}")))?;
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type(&document.name)));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        // Shown by the browser, never run: a PDF or a picture is all a document may be.
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'; img-src 'self'; style-src 'unsafe-inline'"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
        let ascii: String = document.name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
        let encoded: String = document
            .name
            .bytes()
            .map(|b| if b.is_ascii_alphanumeric() || b"._-".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
            .collect();
        if let Ok(value) = HeaderValue::from_str(&format!("inline; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")) {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        Ok((headers, bytes).into_response())
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_page_may_say_is_checked_and_tidied() {
        let info = checked(EventInfo {
            venues: vec![Venue { name: " Galyatető ".into(), lat: Some("47,918028".into()), lon: Some("19.914333".into()), ..Default::default() }],
            entry_periods: vec![
                EntryPeriod { name: "Alapáras".into(), from: "2026-03-04".into(), to: "2026-04-07T23:59".into() },
                EntryPeriod::default(),
            ],
            links: vec![NamedLink { title: "".into(), url: "https://www.livelox.com/x".into(), round: Some("e1".into()) }],
        })
        .unwrap();
        assert_eq!(info.venues[0].name, "Galyatető");
        assert_eq!(info.venues[0].lat.as_deref(), Some("47.918028"), "a comma is a decimal point");
        assert!(!info.venues[0].id.is_empty(), "given an id");
        assert_eq!(info.entry_periods.len(), 1, "an empty row dropped");
        assert_eq!(info.links[0].title, "https://www.livelox.com/x", "an unnamed link is its address");

        let bad = |info: EventInfo| checked(info).is_err();
        assert!(bad(EventInfo { venues: vec![Venue { name: "X".into(), lat: Some("47".into()), ..Default::default() }], ..Default::default() }), "half a position");
        assert!(bad(EventInfo { venues: vec![Venue { name: "X".into(), lat: Some("95".into()), lon: Some("1".into()), ..Default::default() }], ..Default::default() }));
        assert!(bad(EventInfo { links: vec![NamedLink { title: "x".into(), url: "javascript:alert(1)".into(), round: None }], ..Default::default() }));
        assert!(bad(EventInfo { entry_periods: vec![EntryPeriod { name: "x".into(), from: "2026-05-01".into(), to: "2026-04-01".into() }], ..Default::default() }));
    }

    #[test]
    fn a_document_is_a_pdf_or_a_picture() {
        assert_eq!(checked_name("C:\\docs\\kiírás.PDF").unwrap(), "kiírás.PDF");
        assert!(checked_name("page.html").is_err(), "nothing a browser would run");
        assert!(checked_name("map.svg").is_err());
        assert_eq!(content_type("a.pdf"), "application/pdf");
    }

    /// Through the routes: a manager writes the page and puts a document up; anybody reads a
    /// public race's page and document; a private race's are nobody else's.
    #[cfg(all(feature = "local", feature = "auth"))]
    #[tokio::test]
    async fn a_manager_writes_the_page_and_anybody_reads_a_public_one() {
        use std::sync::Arc;

        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use serde_json::{Value, json};
        use tower::ServiceExt;

        use crate::auth::tests::{mint, verifier_with_test_key};
        use crate::services::Services;

        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(steel_core::Core::open(dir.path().join("db.redb")).unwrap());
        let store = crate::org_files::FileStore::Dir(dir.path().join("files"));
        let actor = crate::audit::Actor::user("olga");
        let race = services.events.create_owned_by("Nógrád Nagydíj", "olga", &actor).await.unwrap();
        services.events.set_member(&race.id, "vera", crate::rbac::Role::Viewer, &actor).await.unwrap();

        let app = {
            let router = crate::attach_events(crate::http::router(), services.clone());
            let router = attach_event_info(router, services.clone(), Some(store));
            crate::http::attach_auth(router, Arc::new(verifier_with_test_key()), services.super_admins.clone(), Some(services.clone()))
        };
        let token = |uid: &str| {
            let now = jsonwebtoken::get_current_timestamp();
            mint(&json!({ "sub": uid, "aud": "steel-test-project", "iss": "https://securetoken.google.com/steel-test-project", "iat": now - 10, "exp": now + 3600, "auth_time": now - 10 }))
        };
        let call = |method: &str, uri: String, who: Option<&str>, body: Body, kind: &str| {
            let mut req = Request::builder().method(method).uri(uri);
            if let Some(uid) = who {
                req = req.header("authorization", format!("Bearer {}", token(uid)));
            }
            let app = app.clone();
            let req = req.header("content-type", kind).body(body).unwrap();
            async move {
                let res = app.oneshot(req).await.unwrap();
                let status = res.status();
                let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
                (status, bytes)
            }
        };
        let base = format!("{}/{}", crate::api::EVENTS_PATH, race.id);
        let info = json!({ "venues": [{ "name": "Galyatető", "lat": "47.918", "lon": "19.914" }], "entry_periods": [{ "name": "Alapáras", "from": "2026-03-04", "to": "2026-04-07" }] });

        let (status, _) = call("PUT", format!("{base}/info"), Some("vera"), Body::from(info.to_string()), "application/json").await;
        // Refused as everything here is refused: as nothing being there (`http_error`).
        assert_eq!(status, StatusCode::NOT_FOUND, "a viewer reads the page, does not write it");
        let (status, _) = call("PUT", format!("{base}/info"), Some("olga"), Body::from(info.to_string()), "application/json").await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = call("POST", format!("{base}/documents?name=kiiras.pdf&title=Versenyki%C3%ADr%C3%A1s"), Some("olga"), Body::from("%PDF-1.4 hello"), "application/pdf").await;
        assert_eq!(status, StatusCode::CREATED);
        let doc: Value = serde_json::from_slice(&body).unwrap();
        let doc_path = format!("{base}/documents/{}", doc["id"].as_str().unwrap());

        // Private: nobody else sees the page or the file.
        let (status, _) = call("GET", doc_path.clone(), None, Body::empty(), "text/plain").await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        services.events.set_visibility(&race.id, crate::org::Visibility::Public, &actor).await.unwrap();
        let (status, bytes) = call("GET", doc_path.clone(), None, Body::empty(), "text/plain").await;
        assert_eq!(status, StatusCode::OK, "a public race's documents are anybody's");
        assert_eq!(&bytes[..], b"%PDF-1.4 hello");
        let (status, body) = call("GET", format!("{base}/public"), None, Body::empty(), "text/plain").await;
        assert_eq!(status, StatusCode::OK);
        let page: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(page["info"]["venues"][0]["name"], "Galyatető");
        assert_eq!(page["info"]["entry_periods"][0]["name"], "Alapáras");
        assert_eq!(page["documents"][0]["title"], "Versenykiírás");

        let (status, _) = call("DELETE", doc_path.clone(), Some("olga"), Body::empty(), "text/plain").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = call("GET", doc_path, None, Body::empty(), "text/plain").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "gone with its listing");
    }
}

