//! The endpoint end to end: a real router, a real key, the tools over the ordinary routes.

use super::*;
use crate::auth::tests::{mint, verifier_with_test_key};
use crate::{attach_events, attach_plugins, attach_readouts, http};
use steel_core::Core;

const PROJECT: &str = "steel-test-project";

fn services() -> (Arc<Services>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("db.redb")).unwrap();
    (Services::shared(core), dir)
}

fn app(services: &Arc<Services>) -> Router {
    let r = attach_events(http::router(), services.clone());
    let r = attach_plugins(r, services.clone());
    let r = attach_readouts(r, services.clone());
    let r = crate::audit::attach_audit(r, services.clone());
    let r = crate::attach_users(r, services.clone());
    http::attach_auth(r, Arc::new(verifier_with_test_key()), services.super_admins.clone(), Some(services.clone()))
}

fn token(uid: &str) -> String {
    let now = jsonwebtoken::get_current_timestamp();
    mint(&json!({
        "sub": uid, "aud": PROJECT, "iss": format!("https://securetoken.google.com/{PROJECT}"),
        "iat": now, "exp": now + 3600,
    }))
}

async fn send(app: &Router, method: &str, uri: &str, bearer: Option<&str>, body: Option<Value>, origin: Option<&str>) -> (StatusCode, Value) {
    let mut req = axum::http::Request::builder().method(method).uri(uri).header("host", "steel.test");
    if let Some(bearer) = bearer {
        req = req.header("authorization", format!("Bearer {bearer}"));
    }
    if let Some(origin) = origin {
        req = req.header("origin", origin);
    }
    let req = match body {
        Some(body) => req.header("content-type", "application/json").body(Body::from(body.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned())))
}

/// A tool call's answer, decoded from the text content it comes back as.
async fn tool(app: &Router, key: &str, name: &str, arguments: Value) -> (bool, Value) {
    let (status, body) = send(app, "POST", MCP_PATH, Some(key), Some(json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments },
    })), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let result = &body["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    let value = serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()));
    (result["isError"] == true, value)
}

struct Race {
    app: Router,
    services: Arc<Services>,
    event: String,
    reader: String,
    writer: String,
    _dir: tempfile::TempDir,
}

async fn race() -> Race {
    let (services, dir) = services();
    let app = app(&services);
    let (status, made) = send(&app, "POST", EVENTS_PATH, Some(&token("anna")), Some(json!({
        "name": "Saturday Cup",
        "schema": {
            "plugin_id": "multiday", "schema_id": "individual",
            "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
        },
    })), None).await;
    assert!(status.is_success(), "{made}");
    let event = made["id"].as_str().unwrap().to_owned();
    let mut keys = Vec::new();
    for role in ["viewer", "manager"] {
        let (status, key) = send(&app, "POST", crate::api::ME_API_KEYS_PATH, Some(&token("anna")),
            Some(json!({ "name": role, "role": role })), None).await;
        assert_eq!(status, StatusCode::CREATED, "{key}");
        keys.push(key["secret"].as_str().unwrap().to_owned());
    }
    let writer = keys.pop().unwrap();
    let reader = keys.pop().unwrap();
    Race { app, services, event, reader, writer, _dir: dir }
}

#[tokio::test]
async fn it_introduces_itself_and_lists_its_tools() {
    let race = race().await;
    let (status, body) = send(&race.app, "POST", MCP_PATH, Some(&race.reader), Some(json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test" } },
    })), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(body["result"]["serverInfo"]["name"], "steel");

    let (status, _) = send(&race.app, "POST", MCP_PATH, Some(&race.reader),
        Some(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })), None).await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let (_, body) = send(&race.app, "POST", MCP_PATH, Some(&race.reader),
        Some(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })), None).await;
    let names: Vec<&str> = body["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"describe_event") && names.contains(&"revert_operation"), "{names:?}");
}

#[tokio::test]
async fn nobody_and_no_web_page_gets_in() {
    let race = race().await;
    let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
    let (status, _) = send(&race.app, "POST", MCP_PATH, None, Some(ping.clone()), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send(&race.app, "POST", MCP_PATH, Some("steel_ak_nonsense"), Some(ping.clone()), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send(&race.app, "POST", MCP_PATH, Some(&race.reader), Some(ping.clone()), Some("https://evil.example")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Not even its own: under DNS rebinding a foreign page's origin matches the host.
    let (status, _) = send(&race.app, "POST", MCP_PATH, Some(&race.reader), Some(ping.clone()), Some("https://steel.test")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&race.app, "POST", MCP_PATH, Some(&race.reader), Some(ping), None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn an_assistant_finds_the_race_and_reads_it() {
    let race = race().await;
    let (error, listed) = tool(&race.app, &race.reader, "list_events", json!({})).await;
    assert!(!error, "{listed}");
    assert_eq!(listed["events"][0]["name"], "Saturday Cup");
    assert!(listed["events"][0].get("members").is_none(), "the member roll is left out");

    // By name, as a person would say it.
    let (error, described) = tool(&race.app, &race.reader, "describe_event", json!({ "event": "saturday cup" })).await;
    assert!(!error, "{described}");
    assert_eq!(described["role"], "viewer", "the key's ceiling, not anna's ownership");
    let format = &described["formats"][0];
    assert_eq!(format["id"], "multiday");
    assert!(format["collections"].as_array().unwrap().iter().any(|c| c["name"] == "competitors"));
    assert!(format["functions"].as_array().unwrap().iter().any(|f| f["name"] == "compute_stage"));

    let (error, page) = tool(&race.app, &race.reader, "query_collection",
        json!({ "event": race.event, "collection": "competitors" })).await;
    assert!(!error, "{page}");
    assert_eq!(page["total"], 0);
}

#[tokio::test]
async fn a_read_only_key_cannot_write_through_the_tools_and_a_writer_can_and_undo_it() {
    let race = race().await;
    let entry = json!({ "event": race.event, "collection": "categories", "document": { "name": "F21" } });

    let (error, said) = tool(&race.app, &race.reader, "create_document", entry.clone()).await;
    assert!(error, "a read-only key wrote: {said}");

    let (error, made) = tool(&race.app, &race.writer, "create_document", entry).await;
    assert!(!error, "{made}");
    let (_, page) = tool(&race.app, &race.reader, "query_collection",
        json!({ "event": race.event, "collection": "categories" })).await;
    assert_eq!(page["total"], 1);

    // The history is a manager's to read.
    let (error, _) = tool(&race.app, &race.reader, "recent_operations", json!({ "event": race.event })).await;
    assert!(error);
    let (error, history) = tool(&race.app, &race.writer, "recent_operations", json!({ "event": race.event })).await;
    assert!(!error, "{history}");
    let ours = history["operations"].as_array().unwrap().iter()
        .find(|op| op["label"] == "Assistant: create_document").cloned().expect("the write is its own operation");
    let op = ours["id"].as_str().unwrap().to_owned();

    let (error, undone) = tool(&race.app, &race.writer, "revert_operation", json!({ "event": race.event, "operation_id": op })).await;
    assert!(!error, "{undone}");
    let (_, page) = tool(&race.app, &race.reader, "query_collection",
        json!({ "event": race.event, "collection": "categories" })).await;
    assert_eq!(page["total"], 0);
}

/// An event the assistant named wrongly is the tool's answer, which the assistant reads and acts
/// on; a tool there is none of is the client's mistake, a protocol error.
#[tokio::test]
async fn an_unknown_event_is_an_answer_and_an_unknown_tool_a_protocol_error() {
    let race = race().await;
    let (error, said) = tool(&race.app, &race.reader, "describe_event", json!({ "event": "no such race" })).await;
    assert!(error);
    assert!(said.as_str().unwrap().contains("list_events"), "{said}");
    let (status, body) = send(&race.app, "POST", MCP_PATH, Some(&race.reader), Some(json!({
        "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "no_such_tool", "arguments": {} },
    })), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["error"]["code"], -32602, "{body}");
}

/// A request of the handshake-less revision, with the headers it must carry.
async fn modern(app: &Router, key: &str, method: &str, params: Value, headers: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut req = axum::http::Request::builder()
        .method("POST")
        .uri(MCP_PATH)
        .header("host", "steel.test")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json");
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let mut params = params;
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
    let res = app.clone().oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

/// The handshake-less revision: discovery with no `initialize`, results that say they are
/// complete and who answered, a tool call by its headers — and refusals where the headers and
/// the body disagree or the version is not one spoken here.
#[tokio::test]
async fn the_handshake_less_revision_is_spoken() {
    let race = race().await;
    let key = race.reader.as_str();
    let headers = |method: &'static str| vec![("mcp-protocol-version", "2026-07-28"), ("mcp-method", method)];

    let (status, body) = modern(&race.app, key, "server/discover", json!({}), &headers("server/discover")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let result = &body["result"];
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["supportedVersions"][0], "2026-07-28");
    assert_eq!(result["supportedVersions"][1], "2025-11-25");
    assert!(result["capabilities"]["tools"].is_object());
    assert_eq!(result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "steel");

    let (status, body) = modern(&race.app, key, "tools/list", json!({}), &headers("tools/list")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["result"]["tools"].as_array().unwrap().len() > 10);

    let mut call = headers("tools/call");
    call.push(("mcp-name", "list_events"));
    let (status, body) = modern(&race.app, key, "tools/call", json!({ "name": "list_events", "arguments": {} }), &call).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["isError"], false, "{body}");
    assert_eq!(body["result"]["resultType"], "complete");

    // The tool named in the header is not the one in the body.
    let mut wrong = headers("tools/call");
    wrong.push(("mcp-name", "delete_document"));
    let (status, body) = modern(&race.app, key, "tools/call", json!({ "name": "list_events", "arguments": {} }), &wrong).await;
    assert_eq!((status, body["error"]["code"].clone()), (StatusCode::BAD_REQUEST, json!(-32020)));

    // No Mcp-Method header at all.
    let (status, body) = modern(&race.app, key, "tools/list", json!({}), &[("mcp-protocol-version", "2026-07-28")]).await;
    assert_eq!((status, body["error"]["code"].clone()), (StatusCode::BAD_REQUEST, json!(-32020)));

    // A method there is none of.
    let (status, body) = modern(&race.app, key, "resources/list", json!({}), &headers("resources/list")).await;
    assert_eq!((status, body["error"]["code"].clone()), (StatusCode::NOT_FOUND, json!(-32601)));

    // A version not spoken here names the ones that are.
    let mut req_params = json!({});
    req_params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": "1900-01-01", "io.modelcontextprotocol/clientCapabilities": {} });
    let req = axum::http::Request::builder()
        .method("POST").uri(MCP_PATH).header("host", "steel.test")
        .header("authorization", format!("Bearer {key}")).header("content-type", "application/json")
        .header("mcp-protocol-version", "1900-01-01").header("mcp-method", "tools/list")
        .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": req_params }).to_string()))
        .unwrap();
    let res = race.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let body: Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert_eq!(body["error"]["code"], -32022);
    assert_eq!(body["error"]["data"]["requested"], "1900-01-01");
}

/// The handshake still works for the revisions that have one, and the newest of them is offered
/// to a client asking for a revision this server does not know.
#[tokio::test]
async fn the_handshake_still_negotiates() {
    let race = race().await;
    for (asked, given) in [("2025-11-25", "2025-11-25"), ("2025-06-18", "2025-06-18"), ("2099-01-01", "2025-11-25")] {
        let (status, body) = send(&race.app, "POST", MCP_PATH, Some(&race.reader), Some(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": asked, "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } },
        })), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["result"]["protocolVersion"], given);
        assert!(body["result"].get("resultType").is_none(), "the handshake revisions have no resultType");
    }
}


/// An assistant reading a race writes nothing: looking it up is not somebody opening it, which
/// would move it up the owner's list with two writes on every tool call.
#[tokio::test]
async fn reading_a_race_writes_nothing() {
    let race = race().await;
    let core = race.services.events.core_handle_ref();
    let before = crate::activity::of(core, &race.event).await.unwrap();
    for name in ["describe_event", "event_readiness", "query_readouts"] {
        let (error, answer) = tool(&race.app, &race.reader, name, json!({ "event": race.event })).await;
        assert!(!error, "{name}: {answer}");
    }
    let (error, answer) = tool(&race.app, &race.reader, "query_collection", json!({ "event": race.event, "collection": "categories" })).await;
    assert!(!error, "{answer}");
    assert_eq!(crate::activity::of(core, &race.event).await.unwrap(), before);
}

/// How long each read tool takes against an event with a few hundred documents, per call over
/// repeated calls — the cost an assistant's conversation pays. Run on demand:
/// `cargo test -p steel_event --all-features --release --lib mcp::tests::bench -- --ignored --nocapture`.
#[tokio::test]
#[ignore]
async fn bench_read_tools() {
    let race = race().await;
    let anna = token("anna");
    for i in 0..400 {
        let (status, made) = send(&race.app, "POST", &format!("{EVENTS_PATH}/{}/plugins/multiday/data/categories", race.event),
            Some(&anna), Some(json!({ "name": format!("Class {i}") })), None).await;
        assert!(status.is_success(), "{made}");
    }
    let slug_or_name = "Saturday Cup";
    let cases: Vec<(&str, Value)> = vec![
        ("list_events", json!({})),
        ("describe_event", json!({ "event": race.event })),
        ("describe_event", json!({ "event": slug_or_name })),
        ("query_collection", json!({ "event": race.event, "collection": "categories", "size": 50 })),
        ("query_collection", json!({ "event": slug_or_name, "collection": "categories", "size": 50 })),
        ("query_readouts", json!({ "event": race.event })),
        ("event_readiness", json!({ "event": race.event })),
        ("recent_operations", json!({ "event": race.event })),
    ];
    const ROUNDS: u32 = 30;
    for (name, args) in cases {
        let key = if name == "recent_operations" { &race.writer } else { &race.reader };
        let (error, answer) = tool(&race.app, key, name, args.clone()).await;
        assert!(!error, "{name}: {answer}");
        let started = std::time::Instant::now();
        for _ in 0..ROUNDS {
            tool(&race.app, key, name, args.clone()).await;
        }
        let per = started.elapsed() / ROUNDS;
        eprintln!("BENCH {name:<18} {:<12} {:>8.2} ms", if args["event"] == slug_or_name { "by name" } else { "" }, per.as_secs_f64() * 1000.0);
    }
}
