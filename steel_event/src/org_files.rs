//! Files an organisation hosts for others — a printer's or a station's driver, a manual —
//! uploaded by its administrators and downloaded by whoever the file's visibility allows.
//!
//! **Who may upload is decided twice.** The organisation must be one a global administrator has
//! allowed to host files (`Organisation::uploads_allowed`), because a file handed out under
//! steel's name is steel's problem if it is malicious; and the uploader must administer it.
//! Files are not scanned: the allow-list of organisations, the size cap, the allow-list of
//! types and the SHA-256 shown beside every file are the defence. `docs/ORG_FILES.md`.
//!
//! **Steel decides access, storage only obeys.** The list lives in the database with each
//! file's visibility — members, anybody signed in, or anybody; the bytes live in a private,
//! keyless Azure container (`steelfiles/files`) that only steel_online's managed identity may
//! touch, scoped to that container. Uploads and downloads both pass through here, so no link
//! to the bytes ever exists outside a request steel has checked. A directory (`STEEL_FILES_DIR`)
//! stands in for the container on a development stack and in tests.
//!
//! Mounted by steel_online alone, like the organisations themselves.

use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::audit::Actor;
use crate::auth::{AuthUser, FirebaseClaims, MaybeAuthUser};
use crate::http_error::{ApiError, ApiResult};
use crate::org::{OrgRole, Organisation};
use crate::services::Services;

/// `GET` the list, `POST` a file (the body is the bytes): `{ORGS_PATH}/{id}/files`.
pub const ORG_FILES_SUFFIX: &str = "files";
/// `PUT {"allowed": bool}` — a global administrator lets an organisation host files.
pub const SUPER_ADMIN_ORG_UPLOADS_PATH: &str = "/api/super-admin/organisations/{id}/uploads";

const NAMESPACE: &str = "org_files";
/// The largest file an organisation may host. Drivers are a few megabytes; an installer
/// bundling a runtime is the large case this allows.
pub const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;
/// Files per organisation: a shelf, not a mirror.
const MAX_FILES: usize = 100;
/// What a hosted file may be, by its extension: archives, installers, driver parts, documents.
pub const ALLOWED_EXTENSIONS: [&str; 10] = ["zip", "7z", "exe", "msi", "inf", "cat", "sys", "pdf", "txt", "apk"];

/// Who may download a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FileVisibility {
    /// The organisation's members.
    #[default]
    Members,
    /// Anybody signed in to steel.
    SignedIn,
    /// Anybody with the link, signed in or not.
    Public,
}

/// One hosted file, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgFile {
    pub id: String,
    pub org_id: String,
    /// The file's own name, as it downloads.
    pub name: String,
    /// What it is, in a few words: "PT-210 USB driver".
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub size: u64,
    /// Lowercase hex, for checking a download against what was uploaded.
    pub sha256: String,
    pub visibility: FileVisibility,
    pub uploaded_by: String,
    pub uploaded_at: String,
}

/// Where the bytes live.
#[derive(Clone)]
pub enum FileStore {
    /// A private container reached with the app's managed identity.
    Azure(Arc<AzureBlob>),
    /// A directory, for a development stack and tests.
    Dir(std::path::PathBuf),
}

impl FileStore {
    /// From the environment: `STEEL_FILES_AZURE_ACCOUNT` (+ `STEEL_FILES_AZURE_CONTAINER`,
    /// default `files`) on the deployment, `STEEL_FILES_DIR` elsewhere, or none — and with
    /// none, the routes say files are not set up here.
    pub fn from_env() -> Option<Self> {
        if let Ok(account) = std::env::var("STEEL_FILES_AZURE_ACCOUNT")
            && !account.trim().is_empty()
        {
            let container = std::env::var("STEEL_FILES_AZURE_CONTAINER").unwrap_or_else(|_| "files".into());
            return Some(Self::Azure(Arc::new(AzureBlob::new(account.trim(), container.trim()))));
        }
        std::env::var("STEEL_FILES_DIR").ok().filter(|d| !d.trim().is_empty()).map(|d| Self::Dir(d.into()))
    }

    pub(crate) async fn put(&self, key: &str, bytes: Bytes) -> Result<()> {
        match self {
            Self::Azure(blob) => blob.put(key, bytes).await,
            Self::Dir(dir) => {
                let path = dir.join(key);
                if let Some(parent) = path.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                tokio::fs::write(&path, &bytes).await.with_context(|| format!("writing {}", path.display()))
            }
        }
    }

    pub(crate) async fn get(&self, key: &str) -> Result<Bytes> {
        match self {
            Self::Azure(blob) => blob.get(key).await,
            Self::Dir(dir) => Ok(Bytes::from(tokio::fs::read(dir.join(key)).await?)),
        }
    }

    pub(crate) async fn delete(&self, key: &str) -> Result<()> {
        match self {
            Self::Azure(blob) => blob.delete(key).await,
            Self::Dir(dir) => match tokio::fs::remove_file(dir.join(key)).await {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
        }
    }
}

/// A container of an Azure storage account, reached over its REST API with a token from the
/// Container App's managed identity (`IDENTITY_ENDPOINT`/`IDENTITY_HEADER`) — no key, no SAS.
pub struct AzureBlob {
    account: String,
    container: String,
}

const STORAGE_VERSION: &str = "2022-11-02";

impl AzureBlob {
    pub fn new(account: &str, container: &str) -> Self {
        Self { account: account.into(), container: container.into() }
    }

    fn url(&self, key: &str) -> String {
        format!("https://{}.blob.core.windows.net/{}/{}", self.account, self.container, key)
    }

    async fn request(&self, method: reqwest::Method, key: &str) -> Result<reqwest::RequestBuilder> {
        Ok(crate::http_client::client()
            .request(method, self.url(key))
            .bearer_auth(crate::azure_identity::token(crate::azure_identity::STORAGE).await?)
            .header("x-ms-version", STORAGE_VERSION))
    }

    async fn put(&self, key: &str, bytes: Bytes) -> Result<()> {
        let response = self
            .request(reqwest::Method::PUT, key)
            .await?
            .header("x-ms-blob-type", "BlockBlob")
            .header("Content-Type", "application/octet-stream")
            .body(bytes)
            .send()
            .await?;
        if !response.status().is_success() {
            bail!("storage refused the file: {}", response.status());
        }
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Bytes> {
        let response = self.request(reqwest::Method::GET, key).await?.send().await?;
        if !response.status().is_success() {
            bail!("storage did not give the file: {}", response.status());
        }
        Ok(response.bytes().await?)
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let response = self.request(reqwest::Method::DELETE, key).await?.send().await?;
        if !(response.status().is_success() || response.status() == reqwest::StatusCode::NOT_FOUND) {
            bail!("storage did not delete the file: {}", response.status());
        }
        Ok(())
    }
}

fn blob_key(file: &OrgFile) -> String {
    format!("{}/{}", file.org_id, file.id)
}

fn meta_key(org_id: &str, file_id: &str) -> String {
    format!("{org_id}:{file_id}")
}

/// A file name as it may be stored and sent back: no path, nothing that is not printable, an
/// allowed extension.
pub fn checked_name(name: &str) -> Result<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if base.is_empty() || base.len() > 120 || base.starts_with('.') {
        bail!("a file needs a name");
    }
    if base.chars().any(|c| c.is_control() || "\"<>|:*?".contains(c)) {
        bail!("{base} has a character a file name may not");
    }
    let extension = base.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !ALLOWED_EXTENSIONS.contains(&extension.as_str()) {
        bail!("only {} files may be hosted", ALLOWED_EXTENSIONS.join(", "));
    }
    Ok(base.to_owned())
}

async fn list_of(services: &Services, org_id: &str) -> Result<Vec<OrgFile>> {
    let core = services.events.core_handle_ref();
    let mut files: Vec<OrgFile> = core
        .get_by_prefix::<OrgFile>(NAMESPACE, &format!("{org_id}:"), "$")
        .await?
        .into_iter()
        .map(|(_, file)| file)
        .collect();
    files.sort_by(|a, b| b.uploaded_at.cmp(&a.uploaded_at));
    Ok(files)
}

async fn one(services: &Services, org_id: &str, file_id: &str) -> ApiResult<OrgFile> {
    services
        .events
        .core_handle_ref()
        .get::<OrgFile>(NAMESPACE, &meta_key(org_id, file_id))
        .await?
        .ok_or(ApiError::NotFound)
}

/// Mounted by steel_online alone, and only where a store is configured.
pub fn attach_org_files(router: Router, services: Arc<Services>, store: Option<FileStore>) -> Router {
    let state = Arc::new(FilesState { services, store });
    let base = format!("{}/{{id}}/{ORG_FILES_SUFFIX}", crate::api::ORGS_PATH);
    let routes = Router::new()
        .route(
            &base,
            get(list_files).post(upload).layer(DefaultBodyLimit::max(MAX_FILE_BYTES + 64 * 1024)),
        )
        .route(&format!("{base}/{{file}}"), axum::routing::patch(update_file).delete(delete_file))
        .route(&format!("{base}/{{file}}/download"), get(download))
        .route(SUPER_ADMIN_ORG_UPLOADS_PATH, put(set_uploads_allowed))
        .with_state(state);
    router.merge(routes)
}

struct FilesState {
    services: Arc<Services>,
    store: Option<FileStore>,
}

/// The caller's standing in the organisation: their role, or a global administrator's owner.
fn standing(services: &Services, org: &Organisation, claims: Option<&FirebaseClaims>) -> Option<OrgRole> {
    let claims = claims?;
    if services.super_admins.contains(claims) {
        return Some(OrgRole::Owner);
    }
    org.role_of(&claims.sub)
}

fn may_see(file: &OrgFile, role: Option<OrgRole>, signed_in: bool) -> bool {
    match file.visibility {
        FileVisibility::Public => true,
        FileVisibility::SignedIn => signed_in,
        FileVisibility::Members => role.is_some(),
    }
}

/// What the list says about the organisation, beside its files.
#[derive(Debug, Serialize)]
pub struct FilesAnswer {
    pub files: Vec<OrgFile>,
    /// The organisation may host files, and this caller may upload them.
    pub can_upload: bool,
    /// Whether a global administrator has allowed the organisation to host files.
    pub uploads_allowed: bool,
    /// Whether this deployment has somewhere to keep files at all.
    pub configured: bool,
    pub max_bytes: usize,
    pub extensions: Vec<&'static str>,
}

async fn list_files(
    State(state): State<Arc<FilesState>>,
    MaybeAuthUser(claims): MaybeAuthUser,
    Path(handle): Path<String>,
) -> ApiResult<Json<FilesAnswer>> {
    let org = state.services.orgs.find(&handle).await?.ok_or(ApiError::NotFound)?;
    let role = standing(&state.services, &org, claims.as_ref());
    let signed_in = claims.is_some();
    let files = list_of(&state.services, &org.id)
        .await?
        .into_iter()
        .filter(|f| may_see(f, role, signed_in))
        .collect();
    Ok(Json(FilesAnswer {
        files,
        can_upload: org.uploads_allowed && role.is_some_and(|r| r.can_manage_members()) && state.store.is_some(),
        uploads_allowed: org.uploads_allowed,
        configured: state.store.is_some(),
        max_bytes: MAX_FILE_BYTES,
        extensions: ALLOWED_EXTENSIONS.to_vec(),
    }))
}

#[derive(Debug, Deserialize)]
struct UploadQuery {
    name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    visibility: FileVisibility,
}

async fn uploader(state: &FilesState, handle: &str, claims: &FirebaseClaims) -> ApiResult<(Organisation, FileStore)> {
    let org = state.services.orgs.find(handle).await?.ok_or(ApiError::NotFound)?;
    let role = standing(&state.services, &org, Some(claims)).ok_or(ApiError::NotFound)?;
    if !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    if !org.uploads_allowed {
        return Err(ApiError::BadRequest(
            "this organisation may not host files: a global administrator has to allow it first".into(),
        ));
    }
    let store = state.store.clone().ok_or_else(|| ApiError::BadRequest("files are not set up on this server".into()))?;
    Ok((org, store))
}

/// `POST {ORGS_PATH}/{id}/files?name=&title=&visibility=`, the bytes as the body.
async fn upload(
    State(state): State<Arc<FilesState>>,
    AuthUser(claims): AuthUser,
    Path(handle): Path<String>,
    Query(query): Query<UploadQuery>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<OrgFile>)> {
    let (org, store) = uploader(&state, &handle, &claims).await?;
    crate::rate_limit::UPLOADS.spend(&claims.sub)?;
    let name = checked_name(&query.name).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    if body.is_empty() {
        return Err(ApiError::BadRequest("the file is empty".into()));
    }
    if body.len() > MAX_FILE_BYTES {
        return Err(ApiError::BadRequest(format!("a file may be at most {} MB", MAX_FILE_BYTES / 1024 / 1024)));
    }
    if list_of(&state.services, &org.id).await?.len() >= MAX_FILES {
        return Err(ApiError::BadRequest(format!("an organisation may host at most {MAX_FILES} files")));
    }
    let file = OrgFile {
        id: uuid::Uuid::new_v4().simple().to_string(),
        org_id: org.id.clone(),
        name,
        title: query.title.trim().chars().take(200).collect(),
        description: String::new(),
        size: body.len() as u64,
        sha256: Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect::<String>(),
        visibility: query.visibility,
        uploaded_by: claims.sub.clone(),
        uploaded_at: steel_core::now_ts(),
    };
    // The bytes first: a list entry for bytes that never arrived would be a broken download.
    store.put(&blob_key(&file), body).await.map_err(ApiError::Internal)?;
    state
        .services
        .events
        .core_handle_ref()
        .set(NAMESPACE, &meta_key(&org.id, &file.id), &file, Actor::from_claims(&claims).context("upload_org_file"))
        .await?;
    tracing::info!(org = %org.id, file = %file.name, size = file.size, "an organisation file was uploaded");
    Ok((StatusCode::CREATED, Json(file)))
}

#[derive(Debug, Deserialize)]
struct FileUpdate {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    visibility: Option<FileVisibility>,
}

async fn update_file(
    State(state): State<Arc<FilesState>>,
    AuthUser(claims): AuthUser,
    Path((handle, file_id)): Path<(String, String)>,
    Json(update): Json<FileUpdate>,
) -> ApiResult<Json<OrgFile>> {
    let org = state.services.orgs.find(&handle).await?.ok_or(ApiError::NotFound)?;
    if !standing(&state.services, &org, Some(&claims)).is_some_and(|r| r.can_manage_members()) {
        return Err(ApiError::Forbidden);
    }
    let mut file = one(&state.services, &org.id, &file_id).await?;
    if let Some(title) = update.title {
        file.title = title.trim().chars().take(200).collect();
    }
    if let Some(description) = update.description {
        file.description = description.trim().chars().take(2000).collect();
    }
    if let Some(visibility) = update.visibility {
        file.visibility = visibility;
    }
    state
        .services
        .events
        .core_handle_ref()
        .set(NAMESPACE, &meta_key(&org.id, &file.id), &file, Actor::from_claims(&claims).context("update_org_file"))
        .await?;
    Ok(Json(file))
}

async fn delete_file(
    State(state): State<Arc<FilesState>>,
    AuthUser(claims): AuthUser,
    Path((handle, file_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let org = state.services.orgs.find(&handle).await?.ok_or(ApiError::NotFound)?;
    if !standing(&state.services, &org, Some(&claims)).is_some_and(|r| r.can_manage_members()) {
        return Err(ApiError::Forbidden);
    }
    let file = one(&state.services, &org.id, &file_id).await?;
    // The entry first: a download of a file being deleted then fails as missing, never as a
    // list entry whose bytes are gone.
    state
        .services
        .events
        .core_handle_ref()
        .delete(NAMESPACE, &meta_key(&org.id, &file.id), Actor::from_claims(&claims).context("delete_org_file"))
        .await?;
    if let Some(store) = &state.store
        && let Err(e) = store.delete(&blob_key(&file)).await
    {
        tracing::warn!(org = %org.id, file = %file.id, "the file's bytes were not deleted: {e:#}");
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET …/files/{file}/download` — the bytes, to whoever the file's visibility allows, as an
/// attachment that a browser saves rather than opens.
async fn download(
    State(state): State<Arc<FilesState>>,
    MaybeAuthUser(claims): MaybeAuthUser,
    Path((handle, file_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let org = state.services.orgs.find(&handle).await?.ok_or(ApiError::NotFound)?;
    let role = standing(&state.services, &org, claims.as_ref());
    let file = one(&state.services, &org.id, &file_id).await?;
    // Not there, rather than forbidden: a members' file is not advertised to anybody else.
    if !may_see(&file, role, claims.is_some()) {
        return Err(ApiError::NotFound);
    }
    let store = state.store.as_ref().ok_or(ApiError::NotFound)?;
    let bytes = store.get(&blob_key(&file)).await.map_err(|e| ApiError::Internal(anyhow!("{e:#}")))?;
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    let ascii: String = file.name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let encoded: String = file
        .name
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"._-".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    if let Ok(value) = HeaderValue::from_str(&file.sha256) {
        headers.insert("x-content-sha256", value);
    }
    Ok((headers, bytes).into_response())
}

#[derive(Debug, Deserialize)]
struct UploadsAllowed {
    allowed: bool,
}

/// `PUT {SUPER_ADMIN_ORG_UPLOADS_PATH}` — global administrators only; 404 for anybody else.
async fn set_uploads_allowed(
    State(state): State<Arc<FilesState>>,
    AuthUser(claims): AuthUser,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UploadsAllowed>,
) -> ApiResult<StatusCode> {
    if !state.services.is_super_admin(&claims, crate::auth::bearer(&headers)).await {
        return Err(ApiError::NotFound);
    }
    let org = state.services.orgs.find(&id).await?.ok_or(ApiError::NotFound)?;
    state.services.orgs.set_uploads_allowed(&org.id, body.allowed).await?;
    tracing::info!(org = %org.id, allowed = body.allowed, "an organisation's file hosting was changed");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_name_and_of_a_kind_that_may_be_hosted() {
        assert_eq!(checked_name("C:\\Users\\x\\CP210x_Driver.zip").unwrap(), "CP210x_Driver.zip");
        assert_eq!(checked_name("../../etc/PT-210 driver.EXE").unwrap(), "PT-210 driver.EXE");
        assert!(checked_name("script.js").is_err());
        assert!(checked_name(".zip").is_err());
        assert!(checked_name("noextension").is_err());
        assert!(checked_name("a\"b.zip").is_err());
    }

    #[test]
    fn visibility_decides_who_sees_a_file() {
        let file = |visibility| OrgFile {
            id: "f".into(),
            org_id: "o".into(),
            name: "d.zip".into(),
            title: String::new(),
            description: String::new(),
            size: 1,
            sha256: String::new(),
            visibility,
            uploaded_by: "u".into(),
            uploaded_at: String::new(),
        };
        assert!(may_see(&file(FileVisibility::Public), None, false));
        assert!(!may_see(&file(FileVisibility::SignedIn), None, false));
        assert!(may_see(&file(FileVisibility::SignedIn), None, true));
        assert!(!may_see(&file(FileVisibility::Members), None, true));
        assert!(may_see(&file(FileVisibility::Members), Some(OrgRole::Member), true));
    }

    #[tokio::test]
    async fn a_directory_store_keeps_and_forgets_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::Dir(dir.path().to_path_buf());
        store.put("org/one", Bytes::from_static(b"driver")).await.unwrap();
        assert_eq!(&store.get("org/one").await.unwrap()[..], b"driver");
        store.delete("org/one").await.unwrap();
        assert!(store.get("org/one").await.is_err());
        store.delete("org/one").await.unwrap();
    }
}

#[cfg(all(test, feature = "local"))]
mod http_tests {
    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::http;
    use crate::org::Visibility;
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::{Value, json};
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";

    fn token(uid: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        mint(&json!({
            "sub": uid, "aud": PROJECT, "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now, "exp": now + 3600,
        }))
    }

    struct World {
        services: Arc<Services>,
        files: tempfile::TempDir,
        _db: tempfile::TempDir,
    }

    impl World {
        fn new() -> Self {
            let db = tempfile::tempdir().unwrap();
            let core = Core::open(db.path().join("db.redb")).unwrap();
            Self { services: Services::shared(core), files: tempfile::tempdir().unwrap(), _db: db }
        }

        async fn call(&self, method: &str, uri: &str, who: Option<&str>, body: Body) -> (StatusCode, Vec<u8>) {
            let router = attach_org_files(http::router(), self.services.clone(), Some(FileStore::Dir(self.files.path().into())));
            let router = http::attach_auth(
                router,
                Arc::new(verifier_with_test_key()),
                self.services.super_admins.clone(),
                Some(self.services.clone()),
            );
            let mut req = Request::builder().method(method).uri(uri);
            if let Some(who) = who {
                req = req.header("authorization", format!("Bearer {}", token(who)));
            }
            if method == "PATCH" || method == "PUT" {
                req = req.header("content-type", "application/json");
            }
            let res = router.oneshot(req.body(body).unwrap()).await.unwrap();
            let status = res.status();
            (status, axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap().to_vec())
        }
    }

    fn json_of(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).unwrap_or(Value::Null)
    }

    /// The whole of it: refused until allowed, uploaded by an administrator, seen and
    /// downloaded by whom its visibility says, and gone when deleted.
    #[tokio::test]
    async fn a_file_is_hosted_for_whom_it_says() {
        let world = World::new();
        let org = world.services.orgs.create("Club", Visibility::Public, "anna").await.unwrap();
        world.services.orgs.set_member(&org.id, "bela", OrgRole::Member).await.unwrap();
        let files = format!("/api/organisations/{}/files", org.slug);
        let upload = |vis: &str| format!("{files}?name=PT-210%20driver.zip&title=Driver&visibility={vis}");

        // Not yet allowed to host files.
        let (status, _) = world.call("POST", &upload("members"), Some("anna"), Body::from("bytes")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        world.services.orgs.set_uploads_allowed(&org.id, true).await.unwrap();

        // A member who does not administer it may not upload (refused as not found, as every
        // refusal is: `http_error`).
        let (status, _) = world.call("POST", &upload("members"), Some("bela"), Body::from("bytes")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, made) = world.call("POST", &upload("members"), Some("anna"), Body::from("driver bytes")).await;
        assert_eq!(status, StatusCode::CREATED, "{}", String::from_utf8_lossy(&made));
        let made = json_of(&made);
        let id = made["id"].as_str().unwrap().to_owned();
        assert_eq!(made["name"], "PT-210 driver.zip");
        assert_eq!(made["size"], 12);
        let download = format!("{files}/{id}/download");

        // Members only: a member downloads it, somebody else signed in and nobody signed in do not see it.
        let (status, bytes) = world.call("GET", &download, Some("bela"), Body::empty()).await;
        assert_eq!((status, bytes.as_slice()), (StatusCode::OK, &b"driver bytes"[..]));
        for who in [Some("cecil"), None] {
            assert_eq!(world.call("GET", &download, who, Body::empty()).await.0, StatusCode::NOT_FOUND);
            let (_, list) = world.call("GET", &files, who, Body::empty()).await;
            assert_eq!(json_of(&list)["files"].as_array().unwrap().len(), 0);
        }

        // Public: anybody, signed in or not.
        let (status, _) = world
            .call("PATCH", &format!("{files}/{id}"), Some("anna"), Body::from(json!({ "visibility": "public" }).to_string()))
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(world.call("GET", &download, None, Body::empty()).await.0, StatusCode::OK);

        // A file of a kind that may not be hosted is refused.
        let (status, _) = world.call("POST", &format!("{files}?name=run.js"), Some("anna"), Body::from("x")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Deleted: gone from the list and from the store.
        assert_eq!(world.call("DELETE", &format!("{files}/{id}"), Some("anna"), Body::empty()).await.0, StatusCode::NO_CONTENT);
        assert_eq!(world.call("GET", &download, Some("anna"), Body::empty()).await.0, StatusCode::NOT_FOUND);
        assert!(std::fs::read_dir(world.files.path().join(&org.id)).unwrap().next().is_none());
    }

    /// Only a global administrator lets an organisation host files; anybody else gets nothing.
    #[tokio::test]
    async fn hosting_is_a_global_administrators_decision() {
        let world = World::new();
        let org = world.services.orgs.create("Club", Visibility::Public, "anna").await.unwrap();
        let path = format!("/api/super-admin/organisations/{}/uploads", org.id);
        let (status, _) = world.call("PUT", &path, Some("anna"), Body::from(json!({ "allowed": true }).to_string())).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!world.services.orgs.get(&org.id).await.unwrap().unwrap().uploads_allowed);
    }
}
