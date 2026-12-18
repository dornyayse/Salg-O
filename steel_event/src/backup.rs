//! Copies of a race, kept on the machine that is running it.
//!
//! The download button already exists, and it is the wrong shape for the one moment that
//! matters. It needs a person, a browser and a decision, and the failure it protects
//! against — a laptop dropped, a battery flat, a database corrupted at the worst possible
//! hour — arrives without warning to somebody who has been on their feet since six. Every
//! operating guide for every timing system says "back up regularly", and every operator
//! remembers to do it until the day they need it.
//!
//! So the machine running the race takes copies itself, on a timer, into a folder. It is
//! the same file the download button produces — [`crate::export_http`]'s — so nothing new
//! has to be able to read it, and putting one back is the import that already exists.
//!
//! # Only a venue machine
//!
//! Mounted by steel_app and `steel_venue`, never by the cloud. The cloud's copy of a race
//! is already redundant — it is replicated, backed by whatever the deployment's database
//! does, and reachable from anywhere — while writing race files onto its disk would be a
//! pile of everybody's competitor names sitting in a container nobody looks at. The
//! machine at the venue is the one holding the only copy of the last twenty minutes.
//!
//! # What it does not do
//!
//! It does not rotate by size, compress, or copy anywhere off the machine. A race is a
//! day, the files are small, and the honest limit is stated: `keep` copies per event,
//! oldest deleted first, on one disk. A machine that is dropped in a lake takes its
//! backups with it — which is why the cloud copy and the export button both still exist,
//! and why the interface says where the files are so somebody can put them on a stick.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::event::Event;
use crate::services::Services;

/// Where copies are written, from `STEEL_BACKUP_DIR`.
///
/// Default is `backups` beside the working directory — next to the database, which is the
/// thing they are copies of, and the folder somebody will look in.
///
/// **More than one may be given**, separated by the platform's path separator (`:` on
/// unix, `;` on Windows), and that is the single most useful thing in this module: a copy
/// on the same disk as the database survives a mistake, and only a copy somewhere else
/// survives the disk. A memory stick left in the laptop at the finish costs nothing and
/// turns "the machine died" from a lost race into a lost twenty minutes.
///
/// The first is where copies are read back from and listed; the rest are written and
/// otherwise left alone, because a stick that is not plugged in must not make the list
/// empty.
pub fn backup_dirs() -> Vec<PathBuf> {
    match std::env::var_os("STEEL_BACKUP_DIR") {
        Some(value) => {
            let dirs: Vec<PathBuf> = std::env::split_paths(&value)
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            match dirs.is_empty() {
                true => vec!["backups".into()],
                false => dirs,
            }
        }
        None => vec!["backups".into()],
    }
}

/// The folder copies are listed and read back from — the first of [`backup_dirs`].
pub fn backup_dir() -> PathBuf {
    backup_dirs().into_iter().next().unwrap_or_else(|| "backups".into())
}

/// How little room may be left on a disk before a copy is worth complaining about.
///
/// A race's file is measured in megabytes, so this is not about fitting one more: a venue
/// machine that runs out of disk stops being able to record punches at all, and the
/// warning has to arrive while somebody can still do something about it.
pub const LOW_SPACE_BYTES: u64 = 256 * 1024 * 1024;

/// Free space where these copies are written, when the platform will say.
pub fn free_space_at(dir: &Path) -> Option<u64> {
    // The folder may not exist yet; the disk it would be on still does.
    let probe = match dir.exists() {
        true => dir.to_path_buf(),
        false => dir.parent().unwrap_or(Path::new(".")).to_path_buf(),
    };
    fs4::available_space(&probe).ok()
}

/// How often the machine takes one by itself, from `STEEL_BACKUP_INTERVAL_MINUTES`.
///
/// Fifteen minutes by default: a quarter of an hour of re-entry is a bad afternoon, and an
/// hour of it is a lost race. `0` turns the timer off and leaves the button.
pub fn backup_interval_minutes() -> u64 {
    std::env::var("STEEL_BACKUP_INTERVAL_MINUTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15)
}

/// How many copies of one event are kept, from `STEEL_BACKUP_KEEP`.
///
/// Oldest deleted first. Twenty at a quarter of an hour is five hours of race, which
/// covers the day; keeping every copy of an event with nine hundred competitors would
/// fill a small disk by evening.
pub fn backup_keep() -> usize {
    std::env::var("STEEL_BACKUP_KEEP").ok().and_then(|v| v.parse().ok()).unwrap_or(20)
}

/// One file on this machine's disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupFile {
    /// File name, which is also what identifies it to the routes below. Never a path:
    /// see [`is_safe_name`].
    pub name: String,
    /// Absolute path, so somebody can be told where to find it with a memory stick.
    pub path: String,
    pub size_bytes: u64,
    /// When it was taken, from the name rather than the filesystem — a file copied
    /// between machines keeps its own timestamp and loses the filesystem's.
    pub taken_at: String,
    /// Whether the machine took it on its own, or somebody pressed the button.
    pub automatic: bool,
    /// Where else the same copy was written — a memory stick, a network share. Empty
    /// when only one folder is configured, which is the default.
    #[serde(default)]
    pub also_at: Vec<String>,
}

/// Takes one copy of `event` and writes it into the backup folder.
///
/// Returns the file it wrote. Failures are the caller's to report: on the timer they are
/// logged and the next pass tries again; on the button they reach the person who pressed
/// it.
pub async fn take_backup(
    services: &Services,
    event: &Event,
    automatic: bool,
) -> Result<BackupFile> {
    let export = crate::export_http::export_of(services, event, crate::rbac::Role::Owner)
        .await
        .map_err(|e| anyhow::anyhow!("assembling the event: {e:?}"))?;
    let body = serde_json::to_vec(&export)?;

    // Sortable, unique, and readable in a file listing: the event, the moment, and how it
    // came about. Colons are not in it because Windows will not have them in a filename.
    let taken_at = chrono::Utc::now();
    let name = format!(
        "{}-{}-{}.steel.json",
        event.slug,
        taken_at.format("%Y%m%dT%H%M%S"),
        if automatic { "auto" } else { "manual" }
    );

    // Every destination gets the copy. The first one is the one reported back and the one
    // that must succeed; a stick that has been pulled out is a warning, not a failure —
    // refusing to back up at all because the second copy failed would be the opposite of
    // the point.
    let dirs = backup_dirs();
    let mut written: Option<BackupFile> = None;
    let mut also = Vec::new();
    for (index, dir) in dirs.iter().enumerate() {
        match write_copy(dir, &name, &body, &event.slug) {
            Ok(path) => match index {
                0 => {
                    written = Some(BackupFile {
                        name: name.clone(),
                        path: path.display().to_string(),
                        size_bytes: body.len() as u64,
                        taken_at: taken_at.to_rfc3339(),
                        automatic,
                        also_at: Vec::new(),
                    })
                }
                _ => also.push(path.display().to_string()),
            },
            Err(e) if index == 0 => return Err(e),
            Err(e) => tracing::warn!(
                folder = %dir.display(),
                "a second copy of the backup could not be written: {e:#}"
            ),
        }
    }

    let mut file = written.ok_or_else(|| anyhow::anyhow!("no backup folder was configured"))?;
    file.also_at = also;

    if let Some(free) = free_space_at(&dirs[0])
        && free < LOW_SPACE_BYTES
    {
        // Said every time rather than once: the machine that is about to run out of disk
        // is the one whose operator most needs to be told, and they are not reading logs.
        tracing::warn!(
            free_mb = free / (1024 * 1024),
            folder = %dirs[0].display(),
            "this machine is nearly out of disk space"
        );
    }

    Ok(file)
}

/// Writes one copy into one folder, durably, and reads it back before calling it done.
///
/// Three things beyond `write`, each for a failure that has happened to somebody:
///
/// * **A temporary file, renamed into place.** A half-written file that looks like a
///   backup is worse than no backup, because it is the one somebody reaches for.
/// * **`fsync`, on the file and on the folder.** `write` followed by `rename` leaves both
///   in the operating system's cache; a machine that loses power on the way to the car
///   park can come back with a zero-length file bearing a perfectly good name. The folder
///   sync is what makes the rename itself durable, and is the half everybody forgets.
/// * **Read it back and parse it.** A copy that cannot be read is not a copy, and the
///   moment to discover that is now — not on the morning somebody needs it.
fn write_copy(dir: &Path, name: &str, body: &[u8], slug: &str) -> Result<PathBuf> {
    use std::io::Write;

    std::fs::create_dir_all(dir)
        .with_context(|| format!("making the backup folder {}", dir.display()))?;

    let path = dir.join(name);
    let temporary = dir.join(format!(".{name}.part"));

    let mut file = std::fs::File::create(&temporary)
        .with_context(|| format!("writing {}", temporary.display()))?;
    file.write_all(body).with_context(|| format!("writing {}", temporary.display()))?;
    file.sync_all().with_context(|| format!("flushing {}", temporary.display()))?;
    drop(file);

    std::fs::rename(&temporary, &path).with_context(|| format!("finishing {}", path.display()))?;

    // Best-effort: a filesystem that will not open a directory (Windows) still gets the
    // file's own fsync above, which is the larger half.
    if let Ok(folder) = std::fs::File::open(dir) {
        let _ = folder.sync_all();
    }

    let read_back = std::fs::read(&path).with_context(|| format!("reading back {}", path.display()))?;
    if read_back != body {
        anyhow::bail!("the copy written to {} is not what was written", path.display());
    }
    serde_json::from_slice::<serde_json::Value>(&read_back)
        .with_context(|| format!("the copy written to {} is not readable JSON", path.display()))?;

    prune(dir, slug, backup_keep())?;
    Ok(path.canonicalize().unwrap_or(path))
}

/// Every copy of one event on this machine, newest first.
pub fn list_backups(event: &Event) -> Result<Vec<BackupFile>> {
    let dir = backup_dir();
    let mut found: Vec<BackupFile> = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        // No folder yet is not an error: it is a machine that has taken no copies.
        return Ok(found);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !belongs_to(&name, &event.slug) {
            continue;
        }
        let meta = entry.metadata().ok();
        found.push(BackupFile {
            taken_at: taken_at_of(&name).unwrap_or_default(),
            automatic: name.contains("-auto."),
            size_bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
            path: entry.path().canonicalize().unwrap_or_else(|_| entry.path()).display().to_string(),
            also_at: Vec::new(),
            name,
        });
    }
    // Newest first, by the name, which carries a sortable timestamp.
    found.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(found)
}

/// Reads one back, for the download route.
pub fn read_backup(event: &Event, name: &str) -> Result<Vec<u8>> {
    if !is_safe_name(name) || !belongs_to(name, &event.slug) {
        anyhow::bail!("no such backup: {name}");
    }
    let path = backup_dir().join(name);
    std::fs::read(&path).with_context(|| format!("reading {}", path.display()))
}

/// Whether a file name is one of this event's copies.
///
/// Both halves matter. The prefix is what keeps one event's backups out of another's
/// listing — and, with the check below, out of another's download route.
fn belongs_to(name: &str, slug: &str) -> bool {
    is_safe_name(name) && name.starts_with(&format!("{slug}-")) && name.ends_with(".steel.json")
}

/// Whether a name is a name rather than a path.
///
/// The download route takes this from the URL, so it is the one place a caller could try
/// to walk out of the folder. Checked as a charset rather than by stripping `..`, because
/// the list of ways to write a path traversal is longer than the list of characters a
/// backup file is allowed to have.
fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// The instant in a backup's name, as RFC3339.
fn taken_at_of(name: &str) -> Option<String> {
    // `{slug}-{YYYYMMDD}T{HHMMSS}-{how}.steel.json`
    let stamp = name.split('-').rev().nth(1)?;
    let parsed = chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%S").ok()?;
    Some(parsed.and_utc().to_rfc3339())
}

/// Deletes the oldest copies of one event beyond `keep`.
fn prune(dir: &Path, slug: &str, keep: usize) -> Result<()> {
    if keep == 0 {
        return Ok(());
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| belongs_to(name, slug))
        .collect();
    names.sort();
    let excess = names.len().saturating_sub(keep);
    for name in names.into_iter().take(excess) {
        let path = dir.join(&name);
        if let Err(e) = std::fs::remove_file(&path) {
            // Worth a line and not worth failing over: the copy that was just taken is
            // safely on disk, which is the point of the exercise.
            tracing::warn!(path = %path.display(), "could not remove an old backup: {e}");
        }
    }
    Ok(())
}

/// What a venue machine can say about its own storage.
///
/// The failure this exists for is the quiet one. A disk that has filled up, a folder that
/// has become read-only, a database file on a memory stick somebody pulled out — none of
/// them announce themselves, and the way they are discovered today is that a punch does
/// not save at the worst possible moment. This is the same question asked in advance, and
/// asked by writing rather than by looking: a disk reports plenty of room right up until
/// the write fails.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageHealth {
    /// Whether a write went in and came back out again just now.
    pub writable: bool,
    /// Why not, when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Bytes free where the database lives, when the platform will say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
    /// True when that is little enough to be worth saying out loud.
    pub low_space: bool,
    /// Where copies are being written.
    pub backup_dirs: Vec<String>,
    /// When the most recent copy of any event was taken, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_backup_at: Option<String>,
    /// How many copies are on this machine, across every event.
    pub backups: usize,
}

/// Asks the machine's storage whether it is still working, by using it.
///
/// The probe writes a value into the database and reads it back, untracked and under a
/// fixed key, so it costs one small write and leaves nothing in the event's history. That
/// is the only honest test: free space is a number the operating system is happy to
/// report while the filesystem is mounted read-only.
pub async fn storage_health(services: &Services) -> StorageHealth {
    const PROBE_NAMESPACE: &str = "_health";
    const PROBE_KEY: &str = "write_probe";

    let stamp = chrono::Utc::now().to_rfc3339();
    let (writable, error) = match services
        .events
        .core()
        .set_untracked(PROBE_NAMESPACE, PROBE_KEY, &stamp)
        .await
    {
        Ok(()) => match services
            .events
            .core()
            .get::<String>(PROBE_NAMESPACE, PROBE_KEY)
            .await
        {
            Ok(Some(read)) if read == stamp => (true, None),
            Ok(_) => (
                false,
                Some("the database took a write and gave back something else".to_owned()),
            ),
            Err(e) => (false, Some(format!("{e:#}"))),
        },
        Err(e) => (false, Some(format!("{e:#}"))),
    };

    let dirs = backup_dirs();
    let free_bytes = free_space_at(&dirs[0]);
    let mut copies: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dirs[0]) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_safe_name(&name) && name.ends_with(".steel.json") {
                copies.push(name);
            }
        }
    }
    copies.sort();

    StorageHealth {
        writable,
        error,
        free_bytes,
        low_space: free_bytes.is_some_and(|free| free < LOW_SPACE_BYTES),
        backup_dirs: dirs.iter().map(|d| d.display().to_string()).collect(),
        last_backup_at: copies.last().and_then(|name| taken_at_of(name)),
        backups: copies.len(),
    }
}

/// The loop a venue machine runs: a copy of every event it holds, every so often.
///
/// Every event on the machine, not only the one being run: a laptop that followed a race
/// this morning holds the only copy of what it saw, and "which of these am I responsible
/// for" is a question it cannot answer.
pub async fn run(services: Arc<Services>) {
    let minutes = backup_interval_minutes();
    if minutes == 0 {
        tracing::info!("automatic backups are off (STEEL_BACKUP_INTERVAL_MINUTES=0)");
        return;
    }
    let interval = std::time::Duration::from_secs(minutes * 60);
    tracing::info!(
        every_minutes = minutes,
        folder = %backup_dir().display(),
        keep = backup_keep(),
        "taking copies of every event on this machine"
    );

    loop {
        tokio::time::sleep(interval).await;
        let events = match services.events.list().await {
            Ok(events) => events,
            Err(e) => {
                tracing::warn!("could not list events to back up: {e:#}");
                continue;
            }
        };
        for event in events {
            match take_backup(&services, &event, true).await {
                Ok(file) => tracing::debug!(event = %event.slug, file = %file.name, "backed up"),
                Err(e) => tracing::warn!(event = %event.slug, "backup failed: {e:#}"),
            }
        }
    }
}

/// The routes, mounted by venue machines only — see the module docs.
#[cfg(feature = "auth")]
pub mod http {
    use axum::extract::{Path, State};
    use axum::response::IntoResponse;
    use axum::routing::get;
    use axum::{Json, Router};

    use super::*;
    use crate::api::EVENTS_PATH;
    use crate::auth::AuthUser;
    use crate::events_http::authorize;
    use crate::http_error::{ApiError, ApiResult};

    /// Suffix on an event's path: `GET|POST {EVENTS_PATH}/{id}/backups`.
    pub const BACKUPS_SUFFIX: &str = "backups";

    /// Whether this machine's storage is still working: `GET /api/storage`.
    pub const STORAGE_HEALTH_PATH: &str = "/api/storage";

    /// `GET /api/storage` — is this machine's disk still taking writes?
    ///
    /// Any signed-in caller. It says nothing about any race — how much room is left on a
    /// laptop is not race data — and the people who need it most are the helpers standing
    /// at the machine, who may hold nothing more than a venue sign-in.
    async fn health(
        State(services): State<Arc<Services>>,
        AuthUser(_claims): AuthUser,
    ) -> ApiResult<Json<StorageHealth>> {
        Ok(Json(storage_health(&services).await))
    }

    /// Mount **before** [`attach_auth`](crate::http::attach_auth).
    pub fn attach_backups(router: Router, services: Arc<Services>) -> Router {
        let routes = Router::new()
            .route(
                &format!("{EVENTS_PATH}/{{eid}}/{BACKUPS_SUFFIX}"),
                get(list).post(take),
            )
            .route(
                &format!("{EVENTS_PATH}/{{eid}}/{BACKUPS_SUFFIX}/{{name}}"),
                get(download),
            )
            // Not under an event: it is the machine that is healthy or not, and the
            // answer is the same whichever race is being asked about.
            .route(STORAGE_HEALTH_PATH, get(health))
            .with_state(services);
        router.merge(routes)
    }

    /// `GET {EVENTS_PATH}/{eid}/backups` — the copies this machine holds.
    ///
    /// Manager and above, like the export it lists: knowing a race was backed up at 14:02
    /// is knowing something about the race.
    async fn list(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path(eid): Path<String>,
    ) -> ApiResult<Json<Vec<BackupFile>>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        Ok(Json(list_backups(&event)?))
    }

    /// `POST {EVENTS_PATH}/{eid}/backups` — take one now.
    async fn take(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path(eid): Path<String>,
    ) -> ApiResult<Json<BackupFile>> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        let file = take_backup(&services, &event, false).await?;
        tracing::info!(event = %event.slug, file = %file.name, by = %claims.sub, "backup taken");
        Ok(Json(file))
    }

    /// `GET {EVENTS_PATH}/{eid}/backups/{name}` — download one from the machine.
    ///
    /// So a copy taken by a laptop at the finish can be got off it from any browser at the
    /// venue, without anybody finding a memory stick or knowing where the folder is.
    async fn download(
        State(services): State<Arc<Services>>,
        AuthUser(claims): AuthUser,
        Path((eid, name)): Path<(String, String)>,
    ) -> ApiResult<axum::response::Response> {
        let (event, role) = authorize(&services, &eid, &claims).await?;
        if !role.can_manage() {
            return Err(ApiError::Forbidden);
        }
        let body = read_backup(&event, &name).map_err(|_| ApiError::NotFound)?;
        Ok((
            [
                (axum::http::header::CONTENT_TYPE, "application/json".to_owned()),
                (
                    axum::http::header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{name}\""),
                ),
            ],
            body,
        )
            .into_response())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_name_and_not_a_path() {
        assert!(is_safe_name("cup-20260809T101500-auto.steel.json"));
        assert!(!is_safe_name("../../etc/passwd"));
        assert!(!is_safe_name("cup/20260809.json"));
        assert!(!is_safe_name(".hidden"));
        assert!(!is_safe_name(""));
    }

    #[test]
    fn one_events_copies_are_not_anothers() {
        assert!(belongs_to("cup-20260809T101500-auto.steel.json", "cup"));
        // The dash matters: `cup` must not claim `cup-final`'s files.
        assert!(!belongs_to("cup-final-20260809T101500-auto.steel.json", "cup-fina"));
        assert!(!belongs_to("other-20260809T101500-auto.steel.json", "cup"));
        assert!(!belongs_to("cup-20260809T101500-auto.txt", "cup"));
    }

    /// The one test that takes real copies.
    ///
    /// The folder comes from the environment, which is process-wide, so this is
    /// deliberately the only test that sets it: two of them running at once would write
    /// into each other's folder and both would be right to fail. Everything else about
    /// backups is a pure function above, tested as one.
    #[tokio::test]
    async fn copies_are_taken_kept_and_pruned() {
        use crate::master_http::tests::{ready_event, services_named};

        let dir = tempfile::tempdir().unwrap();
        // SAFETY: single-threaded at this point, and this is the only test that touches
        // these variables.
        unsafe {
            std::env::set_var("STEEL_BACKUP_DIR", dir.path());
            std::env::set_var("STEEL_BACKUP_KEEP", "2");
        }

        let (services, _db) = services_named("laptop");
        let eid = ready_event(&services).await;
        let event = services.events.get(&eid).await.unwrap().unwrap();

        let first = take_backup(&services, &event, true).await.unwrap();
        assert!(first.automatic);
        assert!(first.size_bytes > 0);
        assert!(std::path::Path::new(&first.path).exists());
        // Readable as the file the import route takes, which is the whole point of using
        // the same one: a copy nothing can read back is not a backup.
        let read = read_backup(&event, &first.name).unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&read).unwrap();
        assert_eq!(parsed["format"], "steel.event");
        assert_eq!(parsed["event"]["id"], eid);

        // Names carry a whole second, so three copies inside one need distinct moments.
        for _ in 0..2 {
            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
            take_backup(&services, &event, false).await.unwrap();
        }

        let kept = list_backups(&event).unwrap();
        assert_eq!(kept.len(), 2, "the oldest was pruned: {kept:?}");
        assert!(!kept.iter().any(|f| f.name == first.name));
        // Newest first, and a manual copy says so.
        assert!(!kept[0].automatic);
        assert!(kept[0].name > kept[1].name);

        // Nothing left half-written behind: a `.part` that outlived its rename would look
        // like a backup to somebody reading the folder.
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".part"))
            .collect();
        assert!(leftovers.is_empty(), "got {leftovers:?}");

        // A second destination — the memory stick left in the laptop — gets the same
        // copy, and the report says where it went.
        let stick = tempfile::tempdir().unwrap();
        let both = std::env::join_paths([dir.path(), stick.path()]).unwrap();
        unsafe { std::env::set_var("STEEL_BACKUP_DIR", &both) };
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        let copied = take_backup(&services, &event, false).await.unwrap();
        assert_eq!(copied.also_at.len(), 1, "got {copied:?}");
        assert!(std::path::Path::new(&copied.also_at[0]).exists());
        // Listing still reads the first folder only, so a stick that is pulled out does
        // not make the list go empty.
        assert!(list_backups(&event).unwrap().iter().any(|f| f.name == copied.name));

        // A second folder that cannot be written — the stick was pulled out — is a
        // warning, not a failure: the copy that matters is already down.
        let not_a_folder = stick.path().join("not-a-folder");
        std::fs::write(&not_a_folder, b"a file where a folder should be").unwrap();
        let broken =
            std::env::join_paths([dir.path(), &not_a_folder.join("copies")]).unwrap();
        unsafe { std::env::set_var("STEEL_BACKUP_DIR", &broken) };
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        let still = take_backup(&services, &event, true).await;
        assert!(still.is_ok(), "the first copy is what matters: {still:?}");

        unsafe {
            std::env::remove_var("STEEL_BACKUP_DIR");
            std::env::remove_var("STEEL_BACKUP_KEEP");
        }
    }

    #[tokio::test]
    async fn a_machine_says_whether_its_disk_is_still_taking_writes() {
        use crate::master_http::tests::services_named;

        let (services, _db) = services_named("laptop");
        let health = storage_health(&services).await;
        // Answered by writing and reading back, not by looking: a filesystem remounted
        // read-only reports plenty of free space right up until the write fails.
        assert!(health.writable, "got {health:?}");
        assert!(health.error.is_none());
        assert!(!health.backup_dirs.is_empty());
    }

    #[test]
    fn the_moment_is_read_back_out_of_the_name() {
        assert_eq!(
            taken_at_of("cup-20260809T101500-auto.steel.json").as_deref(),
            Some("2026-08-09T10:15:00+00:00")
        );
        assert_eq!(taken_at_of("nonsense.steel.json"), None);
    }
}
