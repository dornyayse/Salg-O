//! A cloud and two venue machines, as three real processes, over real HTTP.
//!
//! `src/tests_race_day.rs` already drives three machines through a race, but in one
//! process with the routers called directly. That leaves a seam this test closes: the
//! wire. Everything between a client and a server — reqwest, ports, JSON on the way out
//! and back, a machine discovering another machine's address from a lease and reaching it
//! across the network — is exercised here and nowhere else.
//!
//! What runs: `steel_online` and two `steel_venue` binaries (the desktop app's server
//! without its window, mounting the identical routes through
//! `attach_venue_machine_api`), each with its own database in its own temporary
//! directory, on ephemeral ports, with their real sync loops running at one-second ticks.
//! The test is a fourth party: a browser, talking to whichever of them a person would.
//!
//! # Why it needs no Firebase project
//!
//! The servers verify tokens exactly as they do in production — same verifier, same
//! signature check, same `aud`/`iss`/`exp` rules. What changes is *whose* signing keys
//! they hold: `FIREBASE_JWKS_CACHE` points at a file this test writes, containing the
//! repository's throwaway test public key with a refresh deadline in the future, and a
//! verifier does not go to Google for keys that are not yet due. So the tokens here are
//! signed by the matching private key in `tests/data/`, and nothing reaches the internet.
//!
//! # Running it
//!
//! Ignored by default because it starts processes and takes tens of seconds:
//!
//! ```sh
//! cargo build -p steel_online
//! cargo build -p steel_event --all-features --bin steel_venue
//! cargo test -p steel_event --all-features --test three_machines -- --ignored --nocapture
//! ```
//!
//! `steel_online` is a different package, so its binary is found beside this crate's own
//! rather than through `CARGO_BIN_EXE_`; if it has not been built the test says so and
//! fails rather than skipping quietly.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const PROJECT: &str = "steel-test-project";
const TEST_KID: &str = "testkey";
const TEST_PRIV_PEM: &str = include_str!("data/test_rsa_pkcs8.pem");
const TEST_PUB_N: &str = include_str!("data/test_rsa_n.txt");

/// How long any "wait until the machines agree" step is given.
///
/// Generous on purpose: the loops tick once a second, a step can need two or three of
/// them, and a slow machine under a full test run should report a real failure rather
/// than a timeout that means nothing.
const PATIENCE: Duration = Duration::from_secs(45);

// ---- tokens -----------------------------------------------------------------

/// A signed ID token for `uid`, in the shape a Firebase project issues.
fn token(uid: &str) -> String {
    let now = jsonwebtoken::get_current_timestamp();
    let claims = json!({
        "sub": uid,
        "aud": PROJECT,
        "iss": format!("https://securetoken.google.com/{PROJECT}"),
        "iat": now - 10,
        "exp": now + 3600,
        "email": format!("{uid}@example.test"),
    });
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    header.kid = Some(TEST_KID.to_owned());
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(TEST_PRIV_PEM.as_bytes()).unwrap();
    jsonwebtoken::encode(&header, &claims, &key).unwrap()
}

/// Writes the key cache every server reads instead of calling Google.
///
/// The deadline is a year out, which is what keeps the servers offline: a verifier
/// refreshes when its keys are due, and these are not.
fn write_jwks_cache(path: &Path) {
    let year_away = jsonwebtoken::get_current_timestamp() + 365 * 24 * 3600;
    let body = format!(
        r#"{{"keys":[{{"kid":"{TEST_KID}","kty":"RSA","alg":"RS256","use":"sig","n":"{}","e":"AQAB"}}]}}"#,
        TEST_PUB_N.trim()
    );
    let cached = json!({ "body": body, "refresh_after_unix": year_away });
    std::fs::write(path, serde_json::to_vec(&cached).unwrap()).unwrap();
}

// ---- processes --------------------------------------------------------------

/// A port nothing is listening on, by asking the operating system for one and letting go.
///
/// Racy in principle and fine in practice; the alternative is a fixed port, which fails
/// whenever two of these run at once or a previous run has not finished dying.
fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A child process that is killed when the test ends, however it ends.
struct Machine {
    name: &'static str,
    child: Child,
    url: String,
    _dir: tempfile::TempDir,
    /// How it was started, so it can be started again on the same database.
    launch: Option<Command>,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn binary(name: &str) -> PathBuf {
    // Beside this crate's own test binaries, which is where cargo puts every binary of
    // the workspace it has built.
    let venue = PathBuf::from(env!("CARGO_BIN_EXE_steel_venue"));
    let dir = venue.parent().expect("a binary has a directory").to_path_buf();
    let path = dir.join(name);
    assert!(
        path.exists(),
        "{} is not built. Run `cargo build -p steel_online` first — this test drives real \
         processes and cannot build them itself.",
        path.display()
    );
    path
}

impl Machine {
    /// Switched off and on again: the same database, address and configuration.
    fn restart(mut self) -> Self {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let launch = self.launch.as_mut().expect("only a venue machine is restarted");
        self.child = launch.spawn().unwrap_or_else(|e| panic!("restarting {}: {e}", self.name));
        self.wait_ready()
    }

    /// Waits until the server answers, then hands it over. A machine that never comes up
    /// fails here rather than in the middle of the scenario.
    fn wait_ready(self) -> Self {
        let deadline = Instant::now() + PATIENCE;
        let client = reqwest::blocking::Client::new();
        while Instant::now() < deadline {
            if let Ok(res) = client.get(format!("{}/api/version", self.url)).send()
                && res.status().is_success()
            {
                return self;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{} never came up on {}", self.name, self.url);
    }
}

/// The cloud: steel_online, on its own database, with the built-in formats seeded.
fn start_cloud(jwks: &Path) -> Machine {
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    let mut cloud = Command::new(binary("steel_online"));
    // steel_online is Redis, always, and looks on localhost unless told. CI's Redis is a
    // service container reached by name, which is what `STEEL_TEST_REDIS` says.
    if let Ok(redis) = std::env::var("STEEL_TEST_REDIS") {
        cloud.env("STEEL_ONLINE_REDIS_URL", redis);
    }
    let child = cloud
        .env("STEEL_ONLINE_ADDR", format!("127.0.0.1:{port}"))
        .env("STEEL_ONLINE_DB", dir.path().join("cloud.redb"))
        .env("FIREBASE_PROJECT_ID", PROJECT)
        .env("FIREBASE_JWKS_CACHE", jwks)
        .env("RUST_LOG", "warn")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("starting steel_online");
    Machine {
        name: "cloud",
        child,
        url: format!("http://127.0.0.1:{port}"),
        _dir: dir,
        launch: None,
    }
    .wait_ready()
}

/// A machine at the venue: the app's server without its window.
///
/// `STEEL_LAN_URL` is set explicitly because every machine here is on loopback, and a
/// loopback bind publishes no address — correctly, since a real machine listening only to
/// itself has none worth giving anybody. Saying it is what makes the second machine reach
/// the first *directly* rather than through the cloud, which is the path under test.
fn start_venue(
    name: &'static str,
    instance: &str,
    cloud: &Machine,
    jwks: &Path,
    uid: &str,
) -> Machine {
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    let url = format!("http://127.0.0.1:{port}");
    let mut launch = Command::new(binary("steel_venue"));
    launch
        .env("STEEL_VENUE_ADDR", format!("127.0.0.1:{port}"))
        .env("STEEL_APP_DB", dir.path().join("venue.redb"))
        .env("STEEL_INSTANCE_ID", instance)
        .env("STEEL_LAN_URL", &url)
        .env("STEEL_CLOUD_URL", &cloud.url)
        // A bare ID token is exactly what this is for: spent within the hour, and no
        // refresh session to keep alive.
        .env("STEEL_CLOUD_TOKEN", token(uid))
        // One-second ticks keep the arc short; `STEEL_TEST_SYNC_INTERVAL` gives the latency
        // benchmark the production ten.
        .env("STEEL_SYNC_INTERVAL_SECONDS", std::env::var("STEEL_TEST_SYNC_INTERVAL").unwrap_or_else(|_| "1".into()))
        .env("FIREBASE_PROJECT_ID", PROJECT)
        .env("FIREBASE_JWKS_CACHE", jwks)
        // `STEEL_TEST_VENUE_LOG=steel_event::machine_socket=info` shows the link's own lines.
        .env("RUST_LOG", std::env::var("STEEL_TEST_VENUE_LOG").unwrap_or_else(|_| "warn".into()))
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let child = launch.spawn().unwrap_or_else(|e| panic!("starting {name}: {e}"));
    Machine { name, child, url, _dir: dir, launch: Some(launch) }.wait_ready()
}

// ---- talking to them --------------------------------------------------------

/// One request, as a signed-in person's browser would make it.
fn call(
    machine: &Machine,
    method: &str,
    path: &str,
    uid: &str,
    body: Option<Value>,
) -> (reqwest::StatusCode, Value) {
    let client = reqwest::blocking::Client::new();
    let url = format!("{}{path}", machine.url);
    let mut request = match method {
        "GET" => client.get(url),
        "POST" => client.post(url),
        "PUT" => client.put(url),
        "DELETE" => client.delete(url),
        other => panic!("no {other} here"),
    }
    .bearer_auth(token(uid))
    .timeout(Duration::from_secs(20));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().expect("the machine answered");
    let status = response.status();
    let text = response.text().unwrap_or_default();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// Polls until `check` is satisfied, or says what it was still seeing when it gave up.
fn until(what: &str, mut check: impl FnMut() -> Option<String>) {
    let deadline = Instant::now() + PATIENCE;
    let mut last = String::from("(nothing yet)");
    while Instant::now() < deadline {
        match check() {
            None => return,
            Some(seen) => last = seen,
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    panic!("gave up waiting for {what}; last saw {last}");
}

/// The competitors one machine holds, by name, as anybody reading it would see them.
fn names_on(machine: &Machine, event_id: &str, uid: &str) -> Vec<String> {
    let (status, docs) = call(
        machine,
        "GET",
        &format!("/api/events/{event_id}/plugins/multiday/data/competitors"),
        uid,
        None,
    );
    assert!(status.is_success(), "{} refused a read: {docs}", machine.name);
    let mut names: Vec<String> = docs
        .as_array()
        .map(|docs| {
            docs.iter().map(|d| d["name"].as_str().unwrap_or_default().to_owned()).collect()
        })
        .unwrap_or_default();
    names.sort();
    names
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

/// The whole arc, in one test.
///
/// One test rather than four because the expensive part is the three processes and the
/// several seconds of settling between each state; splitting it would multiply that by
/// four to assert the same things in the same order.
#[test]
#[ignore = "starts three processes; run with --ignored after building steel_online"]
fn a_race_across_three_real_machines() {
    let keys = tempfile::tempdir().unwrap();
    let jwks = keys.path().join("jwks.json");
    write_jwks_cache(&jwks);

    let cloud = start_cloud(&jwks);

    // ---- the cloud is the record ----------------------------------------
    let (status, event) = call(
        &cloud,
        "POST",
        "/api/events",
        "alice",
        Some(json!({
            "name": "Three Machines Cup",
            "schema": {
                "plugin_id": "multiday",
                "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
            },
        })),
    );
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {event}");
    let eid = event["id"].as_str().unwrap().to_owned();

    // With nobody running it, a write goes straight in.
    let (status, made) = call(
        &cloud,
        "POST",
        &format!("/api/events/{eid}/plugins/multiday/data/competitors"),
        "alice",
        Some(json!({ "name": "Anna", "category_id": "cat-1" })),
    );
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {made}");

    // ---- a machine takes the race ---------------------------------------
    let finish = start_venue("finish laptop", "laptop-finish", &cloud, &jwks, "alice");

    // Joining is how a cloud event gets onto a machine — and, over this same HTTP, how
    // the machine fetches the format the event runs and checks it against the digest the
    // cloud vouches for. A machine that could not do that could not open the event.
    // Listed once first, as a machine that has been used has been: that builds its events
    // index, and the list pages by the index from then on rather than scanning.
    let _ = call(&finish, "GET", "/api/events?limit=50", "alice", None);
    let (status, joined) =
        call(&finish, "POST", &format!("/api/events/{eid}/join"), "alice", Some(json!({})));
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {joined}");
    assert_eq!(joined["plugins"]["ready"], true, "the format came with it: {joined}");
    // In the machine's list, not only openable: the list is paged by the events index, and a
    // race written past it opened on a phone that never listed it.
    let (_, list) = call(&finish, "GET", "/api/events?limit=50", "alice", None);
    assert!(
        list["items"].as_array().is_some_and(|items| items.iter().any(|e| e["id"] == eid.as_str())),
        "a race taken on is not in the machine's list: {list}"
    );

    // The claim is registered in the cloud; the machine's own loop notices and adopts it.
    let (status, claimed) = call(
        &cloud,
        "PUT",
        &format!("/api/events/{eid}/master"),
        "alice",
        Some(json!({
            "instance_id": "laptop-finish",
            "instance_name": "finish laptop",
            "lan_url": finish.url,
            // Open: this test is about the queue. A fresh claim is closed by default.
            "accepts_cloud_changes": true,
        })),
    );
    assert_eq!(status, reqwest::StatusCode::OK, "got {claimed}");
    assert_eq!(claimed["master"]["phase"], "lending", "nobody writes until the copy is down");
    // The machine's loop copies the race down and starts running it.
    until("the finish laptop to be running the race", || {
        let (_, state) = call(&finish, "GET", &format!("/api/events/{eid}/master"), "alice", None);
        (state["is_master"] != json!(true) || state["master"]["phase"] != json!("borrowed"))
            .then(|| state.to_string())
    });

    // ---- open: the venue writes directly, everyone else queues ----------
    let (status, refused) = call(
        &cloud,
        "POST",
        &format!("/api/events/{eid}/plugins/multiday/data/competitors"),
        "alice",
        Some(json!({ "name": "Nobody", "category_id": "cat-1" })),
    );
    assert_eq!(status, reqwest::StatusCode::CONFLICT, "got {refused}");
    assert!(refused["queue_path"].as_str().unwrap().contains("queue"));

    // Somebody at home. Taken at once, applied when the finish laptop next calls in.
    let (status, queued) =
        call(&cloud, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-home", "Bea")));
    assert_eq!(status, reqwest::StatusCode::ACCEPTED, "got {queued}");
    until("the queued change to be collected and applied", || {
        let (_, receipt) =
            call(&cloud, "GET", &format!("/api/events/{eid}/queue/i-home"), "alice", None);
        (receipt["status"] != json!("applied")).then(|| receipt["status"].to_string())
    });

    // Somebody in the finish tent, whose browser is served by this machine.
    let (status, applied) =
        call(&finish, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-tent", "Csilla")));
    assert_eq!(status, reqwest::StatusCode::OK, "got {applied}");
    assert_eq!(applied["status"], "applied", "no round trip through anywhere");

    // A second machine at the venue, which reaches the first one directly.
    let start = start_venue("start laptop", "laptop-start", &cloud, &jwks, "alice");
    let (status, joined) =
        call(&start, "POST", &format!("/api/events/{eid}/join"), "alice", Some(json!({})));
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {joined}");
    until("the start laptop to copy the race from the finish laptop", || {
        let seen = names_on(&start, &eid, "alice");
        (seen != ["Anna", "Bea", "Csilla"]).then(|| format!("{seen:?}"))
    });

    // And the cloud has everything, so the person at home sees what the race holds.
    until("the cloud to hold everything the race does", || {
        let seen = names_on(&cloud, &eid, "alice");
        (seen != ["Anna", "Bea", "Csilla"]).then(|| format!("{seen:?}"))
    });

    // ---- closed: the venue only ------------------------------------------
    let (status, state) = call(
        &cloud,
        "POST",
        &format!("/api/events/{eid}/master/cloud_changes"),
        "alice",
        Some(json!({ "accepts": false })),
    );
    assert_eq!(status, reqwest::StatusCode::OK, "got {state}");
    assert_eq!(state["master"]["accepts_cloud_changes"], false);

    let (status, refusal) =
        call(&cloud, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-shut", "Dóra")));
    assert_eq!(status, reqwest::StatusCode::CONFLICT, "got {refusal}");
    assert_eq!(refusal["offline_only"], true);

    // The finish tent is untouched, which is the entire point of the setting.
    let (status, applied) =
        call(&finish, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-tent-2", "Emese")));
    assert_eq!(status, reqwest::StatusCode::OK, "got {applied}");
    assert_eq!(applied["status"], "applied");

    // The other machine at the venue keeps copying, and the cloud keeps being updated —
    // a read-only mirror, not a dead one.
    until("the start laptop to see the entry made while the race was closed", || {
        let seen = names_on(&start, &eid, "alice");
        (!seen.contains(&"Emese".to_owned())).then(|| format!("{seen:?}"))
    });
    until("the cloud copy to be updated while the race is closed to it", || {
        let seen = names_on(&cloud, &eid, "alice");
        (!seen.contains(&"Emese".to_owned())).then(|| format!("{seen:?}"))
    });

    // Heartbeats go on all this time. If one reset the switch, the decision would have
    // lasted less than a tick — this is the only test where that is a real heartbeat from
    // a real process rather than a call made by the test itself.
    std::thread::sleep(Duration::from_secs(3));
    let (_, seen) = call(&cloud, "GET", &format!("/api/events/{eid}/master"), "alice", None);
    assert_eq!(seen["master"]["accepts_cloud_changes"], false, "a heartbeat undid it");

    // ---- open again --------------------------------------------------------
    let (status, _) = call(
        &cloud,
        "POST",
        &format!("/api/events/{eid}/master/cloud_changes"),
        "alice",
        Some(json!({ "accepts": true })),
    );
    assert_eq!(status, reqwest::StatusCode::OK);

    let (status, queued) =
        call(&cloud, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-back", "Flóra")));
    assert_eq!(status, reqwest::StatusCode::ACCEPTED, "got {queued}");
    until("the change made after reopening to be applied", || {
        let (_, receipt) =
            call(&cloud, "GET", &format!("/api/events/{eid}/queue/i-back"), "alice", None);
        (receipt["status"] != json!("applied")).then(|| receipt["status"].to_string())
    });

    // The one refused while the race was closed was never recorded, so reopening does not
    // quietly let it in behind everybody.
    let (status, _) = call(&cloud, "GET", &format!("/api/events/{eid}/queue/i-shut"), "alice", None);
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);

    let expected = ["Anna", "Bea", "Csilla", "Emese", "Flóra"];
    assert_eq!(names_on(&finish, &eid, "alice"), expected);
    until("the cloud and the start laptop to agree with the finish laptop", || {
        let cloud_names = names_on(&cloud, &eid, "alice");
        let start_names = names_on(&start, &eid, "alice");
        (cloud_names != expected || start_names != expected)
            .then(|| format!("cloud {cloud_names:?}, start {start_names:?}"))
    });

    // ---- given back --------------------------------------------------------
    // Entered at the finish just before the race is asked back: the drain must carry it.
    let (status, applied) =
        call(&finish, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-last", "Gréta")));
    assert_eq!(status, reqwest::StatusCode::OK, "got {applied}");
    let (status, state) =
        call(&cloud, "POST", &format!("/api/events/{eid}/master/return"), "alice", None);
    assert_eq!(status, reqwest::StatusCode::OK, "got {state}");
    until("the finish laptop to give the race back", || {
        let (_, state) = call(&cloud, "GET", &format!("/api/events/{eid}/master"), "alice", None);
        (!state["master"].is_null()).then(|| state.to_string())
    });
    let expected = ["Anna", "Bea", "Csilla", "Emese", "Flóra", "Gréta"];
    assert_eq!(names_on(&cloud, &eid, "alice"), expected, "nothing was left on the laptop");
    let (status, made) = call(
        &cloud,
        "POST",
        &format!("/api/events/{eid}/plugins/multiday/data/competitors"),
        "alice",
        Some(json!({ "name": "Hanna", "category_id": "cat-1" })),
    );
    assert_eq!(status, reqwest::StatusCode::CREATED, "the cloud is the record again: {made}");
}

/// The venue's uplink goes and stays gone. The finish laptop goes on running the race, and the
/// laptop at the start goes on copying it across the room — also after it is switched off and
/// on again, when there is no cloud to ask where the race is running.
#[test]
#[ignore = "drives real processes: cargo build -p steel_online first"]
fn the_venue_keeps_copying_with_the_internet_gone() {
    let keys = tempfile::tempdir().unwrap();
    let jwks = keys.path().join("jwks.json");
    write_jwks_cache(&jwks);
    let mut cloud = start_cloud(&jwks);

    let (status, event) = call(
        &cloud,
        "POST",
        "/api/events",
        "alice",
        Some(json!({
            "name": "No Signal Cup",
            "schema": {
                "plugin_id": "multiday",
                "schema_id": "individual",
                "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
            },
        })),
    );
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {event}");
    let eid = event["id"].as_str().unwrap().to_owned();

    let finish = start_venue("finish laptop", "laptop-finish", &cloud, &jwks, "alice");
    call(&finish, "POST", &format!("/api/events/{eid}/join"), "alice", Some(json!({})));
    let (status, claimed) = call(
        &cloud,
        "PUT",
        &format!("/api/events/{eid}/master"),
        "alice",
        Some(json!({ "instance_id": "laptop-finish", "instance_name": "finish laptop", "lan_url": finish.url })),
    );
    assert_eq!(status, reqwest::StatusCode::OK, "got {claimed}");
    until("the finish laptop to be running the race", || {
        let (_, state) = call(&finish, "GET", &format!("/api/events/{eid}/master"), "alice", None);
        (state["is_master"] != json!(true) || state["master"]["phase"] != json!("borrowed"))
            .then(|| state.to_string())
    });

    let start = start_venue("start laptop", "laptop-start", &cloud, &jwks, "alice");
    call(&start, "POST", &format!("/api/events/{eid}/join"), "alice", Some(json!({})));
    call(&finish, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-1", "Anna")));
    until("the start laptop to copy the race", || {
        let seen = names_on(&start, &eid, "alice");
        (seen != ["Anna"]).then(|| format!("{seen:?}"))
    });

    // The uplink goes.
    let _ = cloud.child.kill();
    let _ = cloud.child.wait();

    let (status, applied) =
        call(&finish, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-2", "Bea")));
    assert_eq!(status, reqwest::StatusCode::OK, "got {applied}");
    assert_eq!(applied["status"], "applied", "the finish runs the race with no cloud");
    until("the start laptop to copy across the room with no cloud", || {
        let seen = names_on(&start, &eid, "alice");
        (seen != ["Anna", "Bea"]).then(|| format!("{seen:?}"))
    });

    // Switched off and on, still with no cloud to ask where the race is.
    let start = start.restart();
    call(&finish, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-3", "Csilla")));
    until("the restarted start laptop to find the race again", || {
        let seen = names_on(&start, &eid, "alice");
        (seen != ["Anna", "Bea", "Csilla"]).then(|| format!("{seen:?}"))
    });

    // And its own screens, which read from the cloud, can say where the race is instead.
    let (_, state) = call(&start, "GET", &format!("/api/events/{eid}/master"), "alice", None);
    assert_eq!(state["follows"]["instance_id"], "laptop-finish", "got {state}");
    assert_eq!(state["follows"]["lan_url"], json!(finish.url));

    // The start laptop's account token lapses within the hour with no uplink to renew it, so
    // it signs in to the finish with the race's phrase and copies on that.
    let (status, set) = call(
        &finish,
        "PUT",
        &format!("/api/events/{eid}/venue"),
        "alice",
        Some(json!({ "passphrase": "four quiet words", "default_role": "timekeeper" })),
    );
    assert_eq!(status, reqwest::StatusCode::OK, "got {set}");
    let (status, refused) = call(
        &start,
        "POST",
        &format!("/api/events/{eid}/venue/this-machine"),
        "alice",
        Some(json!({ "passphrase": "not the phrase" })),
    );
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "a wrong phrase is refused, got {refused}");
    let (status, pass) = call(
        &start,
        "POST",
        &format!("/api/events/{eid}/venue/this-machine"),
        "alice",
        Some(json!({ "passphrase": "four quiet words", "name": "start laptop" })),
    );
    assert_eq!(status, reqwest::StatusCode::OK, "got {pass}");
    assert!(pass["handle"].as_str().unwrap().starts_with("start laptop#"), "got {pass}");
    assert!(pass.get("token").is_none(), "the screen is never handed the pass itself");
    let (_, held) = call(&start, "GET", &format!("/api/events/{eid}/venue/this-machine"), "alice", None);
    assert_eq!(held["handle"], pass["handle"]);
    call(&finish, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry("i-4", "Dóra")));
    until("the start laptop to copy on its pass", || {
        let seen = names_on(&start, &eid, "alice");
        (seen != ["Anna", "Bea", "Csilla", "Dóra"]).then(|| format!("{seen:?}"))
    });
}

// ---- how long a change takes to cross ----------------------------------------

/// Percentiles of a set of durations, in milliseconds.
fn spread(name: &str, mut ms: Vec<u128>) {
    ms.sort_unstable();
    let at = |p: f64| ms[((ms.len() - 1) as f64 * p).round() as usize];
    println!("{name:<40} n={:<3} p50={:>5} ms  p90={:>5} ms  max={:>5} ms", ms.len(), at(0.5), at(0.9), ms[ms.len() - 1]);
}

/// **The sync's latency, both ways, during a busy finish** — the figure a streaming link has
/// to beat. A cloud and a tent; the tent reads a card every half second; meanwhile changes
/// are queued from home (timed until the tent has applied them) and the tent's own reads are
/// timed until the cloud has them. Prints the spread; asserts nothing beyond arrival.
///
/// ```sh
/// STEEL_TEST_SYNC_INTERVAL=10 STEEL_TEST_REDIS=redis://127.0.0.1:6379/9 \
///   cargo test -p steel_event --all-features --test three_machines sync_latency -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a benchmark over real processes: cargo build -p steel_online first"]
fn sync_latency_during_a_busy_finish() {
    let keys = tempfile::tempdir().unwrap();
    let jwks = keys.path().join("jwks.json");
    write_jwks_cache(&jwks);
    let cloud = start_cloud(&jwks);
    let (status, event) = call(
        &cloud,
        "POST",
        "/api/events",
        "alice",
        Some(json!({ "name": "Latency Cup", "schema": { "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" } } })),
    );
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {event}");
    let eid = event["id"].as_str().unwrap().to_owned();

    let tent = start_venue("tent", "laptop-tent", &cloud, &jwks, "alice");
    let (status, joined) = call(&tent, "POST", &format!("/api/events/{eid}/join"), "alice", Some(json!({})));
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {joined}");
    let (status, claimed) = call(
        &cloud,
        "PUT",
        &format!("/api/events/{eid}/master"),
        "alice",
        Some(json!({ "instance_id": "laptop-tent", "instance_name": "tent", "lan_url": tent.url, "accepts_cloud_changes": true })),
    );
    assert_eq!(status, reqwest::StatusCode::OK, "got {claimed}");
    until("the tent to be running the race", || {
        let (_, state) = call(&tent, "GET", &format!("/api/events/{eid}/master"), "alice", None);
        (state["is_master"] != json!(true) || state["master"]["phase"] != json!("borrowed")).then(|| state.to_string())
    });

    // The busy finish: a card every half second, in the background.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let finish = {
        let (url, eid, stop) = (tent.url.clone(), eid.clone(), stop.clone());
        std::thread::spawn(move || {
            let client = reqwest::blocking::Client::new();
            let mut n = 0u32;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                n += 1;
                let read = json!({ "readouts": [{ "id": format!("bg-{n}"), "card_number": format!("{}", 500_000 + n), "punches": [] }] });
                let _ = client.post(format!("{url}/api/events/{eid}/readouts")).bearer_auth(token("alice")).json(&read).send();
                std::thread::sleep(Duration::from_millis(500));
            }
        })
    };
    std::thread::sleep(Duration::from_secs(3));

    let client = reqwest::blocking::Client::new();
    let get = |m: &Machine, path: &str| -> Value {
        client.get(format!("{}{path}", m.url)).bearer_auth(token("alice")).send().ok().and_then(|r| r.json().ok()).unwrap_or(Value::Null)
    };
    let mut home_to_tent = Vec::new();
    let mut tent_to_cloud = Vec::new();
    for i in 0..20 {
        // From home: queued in the cloud, until the tent holds it.
        let id = format!("i-lat-{i}");
        let asked = Instant::now();
        let (status, _) = call(&cloud, "POST", &format!("/api/events/{eid}/queue"), "alice", Some(entry(&id, &format!("Runner {i}"))));
        assert_eq!(status, reqwest::StatusCode::ACCEPTED);
        loop {
            let docs = get(&tent, &format!("/api/events/{eid}/plugins/multiday/data/competitors"));
            if docs.as_array().is_some_and(|d| d.iter().any(|c| c["name"] == format!("Runner {i}"))) {
                break;
            }
            if asked.elapsed() >= PATIENCE {
                let (_, receipt) = call(&cloud, "GET", &format!("/api/events/{eid}/queue/{id}"), "alice", None);
                let (_, master) = call(&cloud, "GET", &format!("/api/events/{eid}/master"), "alice", None);
                panic!("Runner {i} never reached the tent; the cloud's receipt: {receipt}; its lease: {master}");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        home_to_tent.push(asked.elapsed().as_millis());

        // At the finish: a card read on the tent, until the cloud holds it.
        let rid = format!("lat-{i}");
        let read_at = Instant::now();
        let read = json!({ "readouts": [{ "id": rid, "card_number": format!("{}", 600_000 + i), "punches": [] }] });
        let response = client.post(format!("{}/api/events/{eid}/readouts", tent.url)).bearer_auth(token("alice")).json(&read).send().unwrap();
        assert!(response.status().is_success(), "the tent took the read");
        loop {
            let reads = get(&cloud, &format!("/api/events/{eid}/readouts"));
            if reads.as_array().is_some_and(|r| r.iter().any(|x| x["id"] == rid.as_str())) {
                break;
            }
            assert!(read_at.elapsed() < PATIENCE, "read {i} never reached the cloud");
            std::thread::sleep(Duration::from_millis(25));
        }
        tent_to_cloud.push(read_at.elapsed().as_millis());
        // Spread the samples over the tent's loop rather than in step with it.
        std::thread::sleep(Duration::from_millis(137 * (i % 7) as u64));
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    finish.join().unwrap();
    println!();
    spread("home → tent (queued change applied)", home_to_tent);
    spread("tent → cloud (card read held)", tent_to_cloud);
}


/// **How fast a backlog clears after a drop-out** — the case catching up exists for
/// (`MasterAgent::catching_up`). The tent on an unstable link reads a card every half second;
/// thirty seconds into nothing, the link comes back, and this measures until the cloud holds
/// every card read before then. `STEEL_SYNC_CATCH_UP=off` for the ordinary order, to compare.
///
/// ```sh
/// STEEL_TEST_SYNC_INTERVAL=10 STEEL_TEST_REDIS=redis://127.0.0.1:6379/9 \
///   cargo test -p steel_event --all-features --test three_machines backlog_after -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a benchmark over real processes: cargo build -p steel_online first"]
fn backlog_after_a_drop_out() {
    // The tent's link, unless the caller gave one: unstable mobile, a cutting drop-out 25 s in.
    const LINK: &str = r#"{"latency_ms":563,"jitter_ms":400,"down_kbps":1440,"up_kbps":675,"loss_percent":2,"outage_cut":true,"include_local":true}"#;
    let (after, length) = (25u64, 30u64);
    // SAFETY: set before any venue process starts and read only by them; this test runs alone.
    unsafe {
        std::env::set_var("STEEL_THROTTLE", std::env::var("STEEL_THROTTLE").unwrap_or_else(|_| LINK.into()));
        std::env::set_var("STEEL_THROTTLE_DROP", format!("{after}:{length}"));
    }
    let keys = tempfile::tempdir().unwrap();
    let jwks = keys.path().join("jwks.json");
    write_jwks_cache(&jwks);
    let cloud = start_cloud(&jwks);
    let (status, event) = call(
        &cloud,
        "POST",
        "/api/events",
        "alice",
        Some(json!({ "name": "Drop-out Cup", "schema": { "plugin_id": "multiday", "schema_id": "individual", "config": { "start_date": "2026-08-15" } } })),
    );
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {event}");
    let eid = event["id"].as_str().unwrap().to_owned();
    let started = Instant::now();
    let tent = start_venue("tent", "laptop-tent", &cloud, &jwks, "alice");
    let (status, joined) = call(&tent, "POST", &format!("/api/events/{eid}/join"), "alice", Some(json!({})));
    assert_eq!(status, reqwest::StatusCode::CREATED, "got {joined}");
    let (status, claimed) = call(
        &cloud,
        "PUT",
        &format!("/api/events/{eid}/master"),
        "alice",
        Some(json!({ "instance_id": "laptop-tent", "instance_name": "tent", "lan_url": tent.url, "accepts_cloud_changes": true })),
    );
    assert_eq!(status, reqwest::StatusCode::OK, "got {claimed}");
    until("the tent to be running the race", || {
        let (_, state) = call(&tent, "GET", &format!("/api/events/{eid}/master"), "alice", None);
        (state["is_master"] != json!(true) || state["master"]["phase"] != json!("borrowed")).then(|| state.to_string())
    });

    // A card every half second until the link is back.
    let client = reqwest::blocking::Client::new();
    let back = started + Duration::from_secs(after + length);
    let mut read = Vec::new();
    let mut n = 0u32;
    while Instant::now() < back {
        n += 1;
        let id = format!("drop-{n}");
        let body = json!({ "readouts": [{ "id": id, "card_number": format!("{}", 700_000 + n), "punches": [] }] });
        let response = client.post(format!("{}/api/events/{eid}/readouts", tent.url)).bearer_auth(token("alice")).json(&body).send().unwrap();
        assert!(response.status().is_success(), "the tent took the read");
        read.push(id);
        std::thread::sleep(Duration::from_millis(500));
    }
    let cleared = loop {
        let (_, reads) = call(&cloud, "GET", &format!("/api/events/{eid}/readouts"), "alice", None);
        let held: std::collections::HashSet<&str> = reads.as_array().map(|r| r.iter().filter_map(|x| x["id"].as_str()).collect()).unwrap_or_default();
        if read.iter().all(|id| held.contains(id.as_str())) {
            break back.elapsed();
        }
        assert!(back.elapsed() < PATIENCE * 2, "the backlog never cleared: {} of {} in the cloud", held.len(), read.len());
        std::thread::sleep(Duration::from_millis(100));
    };
    println!(
        "\nbacklog of {} reads cleared {:.1} s after the link came back (catching up {})",
        read.len(),
        cleared.as_secs_f64(),
        if std::env::var("STEEL_SYNC_CATCH_UP").is_ok_and(|v| v.eq_ignore_ascii_case("off")) { "off" } else { "on" }
    );
}
