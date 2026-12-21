//! Where to get the desktop app.
//!
//! The web interface can show a race and take one off a machine, but it cannot *run* one:
//! mastership belongs to a machine with a steel server and the stations plugged in. So the page
//! that explains that has to be able to hand somebody the app.
//!
//! **Answered by the server, not built into the page.** A download URL compiled into a static
//! bundle can only be changed by rebuilding and redeploying, which is the wrong shape for a link
//! that points at the current release.
//!
//! `STEEL_APP_DOWNLOAD_WINDOWS` is either a URL — a release asset, a CDN — or a path to a file
//! on the server's own disk, which the server then serves. The second exists because the machine
//! at a venue is usually the one place the installer definitely is.
//!
//! **The URL is normally a channel, not a build**: `https://.../app/alpha/steel-setup.exe` is
//! whatever the last push produced, with the versioned copy beside it being what the updater is
//! told about (`docs/AUTO_UPDATE.md`). So the version of an address that moves is read off the
//! manifest its channel publishes beside it ([`offered`], cached for minutes) — never this
//! server's own, since a page claiming `0.3.12` over a link serving `0.3.12-alpha.150.e6beb60`
//! is not approximately right. Where the manifest cannot be read, `STEEL_APP_DOWNLOAD_CHANNEL`
//! names the channel and the interface says "latest alpha", a promise that stays true.
//!
//! Four files — a Windows installer, an Android APK, a macOS disk image, a Linux AppImage
//! ([`PLATFORMS`]) — and four shops ([`STORES`]: Google Play, the Microsoft Store, the App Store
//! for iPhone and iPad, the Mac App Store), each on offer only where its variable is set. The
//! route returns a *list* and the interface asks what is on offer, so a deployment that has no
//! Linux build, or is in no shop yet, shows neither. A shop's entry says which
//! ([`AppDownload::store`]) and is always a link somewhere else; the front page leads with the
//! shops and `/download` lists the files.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What the app can be downloaded for: `GET {APP_DOWNLOADS_PATH}`.
pub const APP_DOWNLOADS_PATH: &str = "/api/app/downloads";

/// Where a server-hosted build is served from, per platform.
pub const APP_DOWNLOAD_FILE_PATH: &str = "/api/app/download";

/// One build somebody can install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDownload {
    /// `windows`, and one day `macos` and `linux`. The interface keys off this rather
    /// than off the label, which is prose and translated.
    pub platform: String,
    /// What to call it in a button: "Windows (64-bit)".
    pub label: String,
    /// Where to get it. Either an absolute URL configured by the operator, or this
    /// server's own [`APP_DOWNLOAD_FILE_PATH`] route when the build sits on its disk.
    pub url: String,
    /// The version on offer, when it can be known.
    ///
    /// It can be known for a build sitting on this server's disk, where the two are
    /// released together and a mismatch is a half-updated deployment worth showing. It
    /// cannot be known for a **rolling** address — `.../alpha/steel-setup.exe`, which is
    /// whatever the last push produced — and that is now the ordinary case rather than an
    /// exotic one. So it is optional, and a deployment pointed at a channel says
    /// [`channel`](Self::channel) instead of inventing a number.
    ///
    /// It used to default to the server's own version. That was right while a build came
    /// off this disk and wrong the moment it came from a channel: the page said `0.3.12`
    /// over a link that served `0.3.12-alpha.150.e6beb60`, which is not a rounding error,
    /// it is a different build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Which channel a rolling address follows: `alpha`, `stable`.
    ///
    /// Present instead of a version when the URL is one that moves. "latest alpha" is a
    /// promise this page can keep; a version number on a rolling download goes stale the
    /// next time somebody pushes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Bytes, when the server can see the file. `None` for an external URL, where asking
    /// would mean a request per page load to somebody else's CDN.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Published so a download can be checked. Operators who care set it; nothing here
    /// computes it, because hashing an installer on every page load is not free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// `google_play`, `microsoft_store`, `app_store`, `mac_app_store` where this is the app's
    /// page in a shop rather than a file; absent for a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
}

/// The shops the app may be in: `(store, platform, label, environment variable)`. The value is
/// the app's page there, and anything that is not an `https://` address is not offered.
///
/// `app_store` is the iPhone and iPad app. A Mac build sold through the Mac App Store would be
/// the same listing only if it were published under the same app record; the Mac build there is
/// today is a signed disk image handed out directly, so it has a variable of its own for the
/// day that changes.
const STORES: &[(&str, &str, &str, &str)] = &[
    ("google_play", "android", "Google Play", "STEEL_APP_STORE_GOOGLE_PLAY"),
    ("microsoft_store", "windows", "Microsoft Store", "STEEL_APP_STORE_MICROSOFT"),
    ("app_store", "ios", "App Store", "STEEL_APP_STORE_APPLE"),
    ("mac_app_store", "macos", "Mac App Store", "STEEL_APP_STORE_MAC"),
];

/// The platforms this build of steel offers, and how each is configured.
///
/// The tuple is `(platform, label, environment variable)`, and adding a platform is a
/// line here plus the file to point it at.
const PLATFORMS: &[(&str, &str, &str)] = &[
    ("windows", "Windows installer", "STEEL_APP_DOWNLOAD_WINDOWS"),
    ("android", "Android APK", "STEEL_APP_DOWNLOAD_ANDROID"),
    ("macos", "macOS disk image", "STEEL_APP_DOWNLOAD_MACOS"),
    ("linux", "Linux AppImage", "STEEL_APP_DOWNLOAD_LINUX"),
];

/// What a browser should be told a build is.
///
/// An `.apk` served as `application/octet-stream` is a file an Android browser puts in
/// the downloads folder and shrugs at; served as its own type, the browser offers to
/// install it. That is the whole difference between a link that works on a phone and one
/// that appears to do nothing.
pub fn content_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("apk") => "application/vnd.android.package-archive",
        _ => "application/octet-stream",
    }
}

/// Whether a configured value is a link somewhere else rather than a file here.
fn is_url(value: &str) -> bool {
    value.starts_with("http://") || value.starts_with("https://")
}

/// The file a platform is configured to serve, if it is configured as a file at all.
///
/// Used by the download route as well as by the listing, so the two cannot disagree
/// about which file is on offer.
pub fn file_for(platform: &str) -> Option<PathBuf> {
    let (_, _, variable) = PLATFORMS.iter().find(|(name, _, _)| *name == platform)?;
    let value = std::env::var(variable).ok()?;
    let value = value.trim();
    if value.is_empty() || is_url(value) {
        return None;
    }
    Some(PathBuf::from(value))
}

/// Every build on offer. Empty when the deployment has not been given any, which is what
/// a development server looks like — and the interface then says nothing rather than
/// offering a link that 404s.
pub fn available() -> Vec<AppDownload> {
    let own_version = crate::api::current_version().to_string();
    // What the operator said, if anything: an exact version they are pointing at, or the
    // name of a channel these addresses follow. `STEEL_APP_DOWNLOAD_VERSION` wins where
    // both are set, because it is the more specific claim.
    let stated = non_empty("STEEL_APP_DOWNLOAD_VERSION");
    let channel = non_empty("STEEL_APP_DOWNLOAD_CHANNEL");

    PLATFORMS
        .iter()
        .filter_map(|(platform, label, variable)| {
            let value = non_empty(variable)?;

            let (url, size_bytes, on_our_disk) = if is_url(&value) {
                (value, None, false)
            } else {
                let path = PathBuf::from(&value);
                // A path that is not there is not on offer. Better to show nothing than a
                // button that downloads a 404 page named `steel.msi`.
                let size = std::fs::metadata(&path).ok()?.len();
                (format!("{APP_DOWNLOAD_FILE_PATH}/{platform}"), Some(size), true)
            };

            // In order of how much it is actually known. What the operator stated; then
            // this server's own version, but **only** for a file on this server's own
            // disk, where the two really are released together; then nothing, because a
            // URL points somewhere this server has no knowledge of, and the honest answer
            // for a rolling one is its channel rather than a number that will be wrong
            // after the next push.
            let version = stated
                .clone()
                .or_else(|| (on_our_disk && channel.is_none()).then(|| own_version.clone()));

            Some(AppDownload {
                platform: (*platform).to_owned(),
                label: (*label).to_owned(),
                url,
                // Not repeated when an exact version is known: the two together read as
                // two facts about one file, and the version is the one that answers
                // "which build is this".
                channel: version.is_none().then(|| channel.clone()).flatten(),
                version,
                size_bytes,
                sha256: non_empty(&format!("{variable}_SHA256")),
                store: None,
            })
        })
        .chain(STORES.iter().filter_map(|(store, platform, label, variable)| {
            let url = non_empty(variable).filter(|url| url.starts_with("https://"))?;
            Some(AppDownload {
                platform: (*platform).to_owned(),
                label: (*label).to_owned(),
                url,
                version: None,
                channel: None,
                size_bytes: None,
                sha256: None,
                store: Some((*store).to_owned()),
            })
        }))
        .collect()
}

/// What a channel's manifest says about the build behind a rolling address.
#[cfg(feature = "auth")]
#[derive(Debug, Clone, Deserialize)]
struct ChannelManifest {
    version: String,
    /// `android.json` carries it; `latest.json` does not.
    #[serde(default)]
    size: Option<u64>,
}

/// The manifest published beside each platform's rolling file (`docs/AUTO_UPDATE.md`).
#[cfg(feature = "auth")]
fn manifest_name(platform: &str) -> Option<&'static str> {
    match platform {
        "windows" => Some("latest.json"),
        "android" => Some("android.json"),
        _ => None,
    }
}

/// How long a manifest's answer is kept, and a failure's: a push every few minutes is
/// the fastest it changes, and a page load must not wait on the blob every time.
#[cfg(feature = "auth")]
const MANIFEST_FRESH: std::time::Duration = std::time::Duration::from_secs(300);
#[cfg(feature = "auth")]
const MANIFEST_RETRY: std::time::Duration = std::time::Duration::from_secs(60);

#[cfg(feature = "auth")]
type ManifestCache =
    std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Option<ChannelManifest>)>>;

#[cfg(feature = "auth")]
static MANIFESTS: std::sync::LazyLock<ManifestCache> = std::sync::LazyLock::new(Default::default);

/// The manifest beside `url`, from the cache or the network; `None` when it cannot be read.
#[cfg(feature = "auth")]
async fn manifest_beside(platform: &str, url: &str) -> Option<ChannelManifest> {
    let (dir, _) = url.rsplit_once('/')?;
    let address = format!("{dir}/{}", manifest_name(platform)?);
    if let Some((at, found)) = MANIFESTS.lock().ok()?.get(&address).cloned() {
        let fresh = if found.is_some() { MANIFEST_FRESH } else { MANIFEST_RETRY };
        if at.elapsed() < fresh {
            return found;
        }
    }
    let client = crate::http_client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .ok()?;
    let found = match client.get(&address).send().await.and_then(|r| r.error_for_status()) {
        Ok(response) => response.json::<ChannelManifest>().await.ok(),
        Err(_) => None,
    };
    if let Ok(mut cache) = MANIFESTS.lock() {
        cache.insert(address, (std::time::Instant::now(), found.clone()));
    }
    found
}

/// [`available`], with each rolling address's version read off the manifest its channel
/// publishes beside it — the build that address serves right now, rather than no number at
/// all. Where the manifest cannot be read the build is still offered, with its channel.
#[cfg(feature = "auth")]
pub async fn offered() -> Vec<AppDownload> {
    let mut builds = available();
    for build in &mut builds {
        if build.version.is_some() || !is_url(&build.url) {
            continue;
        }
        if let Some(found) = manifest_beside(&build.platform, &build.url).await {
            build.version = Some(found.version);
            build.size_bytes = build.size_bytes.or(found.size);
        }
    }
    builds
}

/// An environment variable, trimmed, treating whitespace as absence.
///
/// A variable set to the empty string is how a deployment platform represents "not set",
/// and a container app in particular will hand one over rather than omit it.
fn non_empty(variable: &str) -> Option<String> {
    std::env::var(variable).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The name a browser should save a build as.
///
/// Taken from the configured file rather than invented, so an operator who put
/// `steel_0.1.0_x64_en-US.msi` on the disk gets that name back and not `download`.
pub fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "steel-setup".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Environment variables are process-wide, so these run one at a time behind a lock
    /// rather than racing each other into a flake that only ever appears in CI.
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn with_env<T>(pairs: &[(&str, Option<&str>)], body: impl FnOnce() -> T) -> T {
        let _guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let previous: Vec<(String, Option<String>)> = pairs
            .iter()
            .map(|(k, _)| ((*k).to_owned(), std::env::var(k).ok()))
            .collect();
        for (key, value) in pairs {
            match value {
                Some(v) => unsafe { std::env::set_var(key, v) },
                None => unsafe { std::env::remove_var(key) },
            }
        }
        let out = body();
        for (key, value) in previous {
            match value {
                Some(v) => unsafe { std::env::set_var(&key, v) },
                None => unsafe { std::env::remove_var(&key) },
            }
        }
        out
    }

    #[test]
    fn a_deployment_with_no_builds_offers_nothing() {
        // Rather than a button that downloads a 404 page named `steel.msi`.
        with_env(&[("STEEL_APP_DOWNLOAD_WINDOWS", None)], || {
            assert!(available().is_empty());
        });
        with_env(&[("STEEL_APP_DOWNLOAD_WINDOWS", Some("   "))], || {
            assert!(available().is_empty());
        });
    }

    #[test]
    fn a_url_is_linked_to_as_it_stands() {
        with_env(
            &[
                ("STEEL_APP_DOWNLOAD_WINDOWS", Some("https://example.test/steel-setup.msi")),
                ("STEEL_APP_DOWNLOAD_WINDOWS_SHA256", Some("abc123")),
                ("STEEL_APP_DOWNLOAD_VERSION", None),
                ("STEEL_APP_DOWNLOAD_CHANNEL", None),
            ],
            || {
                let offered = available();
                assert_eq!(offered.len(), 1);
                assert_eq!(offered[0].platform, "windows");
                assert_eq!(offered[0].url, "https://example.test/steel-setup.msi");
                assert_eq!(offered[0].sha256.as_deref(), Some("abc123"));
                // Asking somebody else's CDN how big it is, on every page load, to fill in
                // a number nobody needs.
                assert_eq!(offered[0].size_bytes, None);
                // Nor claimed to be this server's version. It is somebody else's address
                // and this server has not looked at what is behind it.
                assert_eq!(offered[0].version, None);
                assert!(file_for("windows").is_none());
            },
        );
    }

    #[test]
    fn a_shop_is_listed_beside_the_files_and_only_as_a_link() {
        with_env(
            &[
                ("STEEL_APP_DOWNLOAD_WINDOWS", Some("https://s.test/steel-setup.exe")),
                ("STEEL_APP_DOWNLOAD_ANDROID", None),
                ("STEEL_APP_DOWNLOAD_MACOS", Some("https://s.test/Salg-O.dmg")),
                ("STEEL_APP_DOWNLOAD_LINUX", Some("https://s.test/Salg-O.AppImage")),
                ("STEEL_APP_STORE_GOOGLE_PLAY", Some("https://play.google.com/store/apps/details?id=hu.dornyayse.steel")),
                ("STEEL_APP_STORE_APPLE", Some("https://apps.apple.com/app/id1")),
                // Not an address anybody can be sent to: not offered.
                ("STEEL_APP_STORE_MICROSOFT", Some("ms-windows-store://pdp/?productid=X")),
                ("STEEL_APP_STORE_MAC", None),
                ("STEEL_APP_DOWNLOAD_VERSION", None),
                ("STEEL_APP_DOWNLOAD_CHANNEL", None),
            ],
            || {
                let offered = available();
                let files: Vec<&str> = offered.iter().filter(|d| d.store.is_none()).map(|d| d.platform.as_str()).collect();
                assert_eq!(files, ["windows", "macos", "linux"]);
                let shops: Vec<(&str, &str)> =
                    offered.iter().filter_map(|d| Some((d.store.as_deref()?, d.platform.as_str()))).collect();
                assert_eq!(shops, [("google_play", "android"), ("app_store", "ios")]);
                assert!(offered.iter().filter(|d| d.store.is_some()).all(|d| d.version.is_none() && d.size_bytes.is_none()));
            },
        );
    }

    #[test]
    fn a_channel_is_named_rather_than_a_version_invented() {
        with_env(
            &[
                (
                    "STEEL_APP_DOWNLOAD_WINDOWS",
                    Some("https://s.test/app/alpha/steel-setup.exe"),
                ),
                ("STEEL_APP_DOWNLOAD_ANDROID", Some("https://s.test/app/alpha/steel.apk")),
                ("STEEL_APP_DOWNLOAD_WINDOWS_SHA256", None),
                ("STEEL_APP_DOWNLOAD_VERSION", None),
                ("STEEL_APP_DOWNLOAD_CHANNEL", Some("alpha")),
            ],
            || {
                let offered = available();
                assert_eq!(offered.len(), 2, "both platforms are on offer, separately");
                for build in &offered {
                    assert_eq!(build.channel.as_deref(), Some("alpha"));
                    // The point of the whole change: no number is invented for an address
                    // that will serve a different build after the next push.
                    assert_eq!(build.version, None);
                }
                assert_eq!(offered[0].platform, "windows");
                assert_eq!(offered[1].platform, "android");
            },
        );
    }

    #[test]
    fn an_operator_who_states_a_version_is_believed_over_the_channel() {
        // Both set is a deployment pinned to one build of a channel. The exact claim wins,
        // and the channel is then not repeated beside it — two facts about one file, of
        // which only one answers "which build is this".
        with_env(
            &[
                ("STEEL_APP_DOWNLOAD_WINDOWS", Some("https://s.test/steel-setup.exe")),
                ("STEEL_APP_DOWNLOAD_ANDROID", None),
                ("STEEL_APP_DOWNLOAD_WINDOWS_SHA256", None),
                ("STEEL_APP_DOWNLOAD_VERSION", Some("0.3.12")),
                ("STEEL_APP_DOWNLOAD_CHANNEL", Some("alpha")),
            ],
            || {
                let offered = available();
                assert_eq!(offered.len(), 1);
                assert_eq!(offered[0].version.as_deref(), Some("0.3.12"));
                assert_eq!(offered[0].channel, None);
            },
        );
    }

    #[test]
    fn a_file_on_this_server_is_served_by_this_server() {
        let dir = tempfile::tempdir().unwrap();
        let installer = dir.path().join("steel_0.1.0_x64_en-US.msi");
        std::fs::write(&installer, b"not really an installer").unwrap();

        with_env(
            &[
                ("STEEL_APP_DOWNLOAD_WINDOWS", Some(installer.to_str().unwrap())),
                ("STEEL_APP_DOWNLOAD_ANDROID", None),
                ("STEEL_APP_DOWNLOAD_WINDOWS_SHA256", None),
                ("STEEL_APP_DOWNLOAD_VERSION", None),
                ("STEEL_APP_DOWNLOAD_CHANNEL", None),
            ],
            || {
                let offered = available();
                assert_eq!(offered.len(), 1);
                // Through this server, because at a venue this machine is the one place
                // the installer definitely is.
                assert_eq!(offered[0].url, "/api/app/download/windows");
                assert_eq!(offered[0].size_bytes, Some(23));
                // Its own version, and here that is a real claim rather than a guess: a
                // file on this disk was put there by the same release that built this
                // binary.
                assert_eq!(offered[0].version, Some(crate::api::current_version().to_string()));
                assert_eq!(file_for("windows").as_deref(), Some(installer.as_path()));
            },
        );
    }

    #[test]
    fn a_configured_file_that_is_not_there_is_not_offered() {
        with_env(
            &[("STEEL_APP_DOWNLOAD_WINDOWS", Some("/no/such/steel-setup.msi"))],
            || assert!(available().is_empty()),
        );
    }

    #[test]
    fn the_saved_name_is_the_one_the_operator_chose() {
        assert_eq!(
            file_name(std::path::Path::new("/srv/steel_0.1.0_x64_en-US.msi")),
            "steel_0.1.0_x64_en-US.msi"
        );
    }
}
