//! The Model Context Protocol endpoint: steel as tools an assistant can call.
//!
//! Streamable HTTP, stateless: every `POST /api/mcp` carries one JSON-RPC message and is answered
//! with one JSON body. A tool call is **an ordinary request to this server's own routes**,
//! dispatched in-process with the caller's own credential, so it passes through the same
//! handlers, role checks, API-key limits and race-day rules as the interface — nothing here
//! decides who may do what. See [docs/AI_ACCESS.md](../../docs/AI_ACCESS.md).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::{json, Map, Value};
use tower::ServiceExt;

use crate::api::EVENTS_PATH;
use crate::services::Services;

/// Where the endpoint is served.
pub const MCP_PATH: &str = "/api/mcp";

/// Revisions spoken through the `initialize` handshake, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Revisions with no handshake, where every request carries its version in `_meta` and the
/// `MCP-Protocol-Version` header and the server describes itself through `server/discover`.
const MODERN_VERSIONS: &[&str] = &["2026-07-28"];

/// `_meta` keys of the handshake-less revisions.
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// Error codes of the handshake-less revisions.
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

/// The largest message taken. A tool's input is a document or a query, never a file.
const BODY_LIMIT: usize = 4 * 1024 * 1024;

/// The most text one tool answer carries: an assistant's context is the scarce thing.
const ANSWER_LIMIT: usize = 200_000;

/// What an assistant is told about steel when it connects.
const INSTRUCTIONS: &str = "steel times orienteering races. Start with list_events, then \
describe_event: it names the event's format, its collections (with their columns) and its \
functions. Read with query_collection, query_readouts and call_function; results, start lists \
and standings are functions. Times are seconds — durations from the start, clock times from \
midnight. Every write is recorded under one operation per tool call and can be undone with \
revert_operation. A write refused with a warning can be repeated with confirmed: true once the \
person agrees. What you may do is what the key you hold allows.";

/// Mounts `POST /api/mcp` over `router`, which must already carry every route and the auth layers
/// — so the last thing [`crate::http::attach_auth`] does.
pub fn attach(router: Router, services: Option<Arc<Services>>) -> Router {
    // Through the journal like any request the serving edge sees, so a replay of the race day
    // has the assistant's writes in it. The edge's own layer never sees these.
    let inner = match &services {
        Some(_) => router.clone().layer(axum::middleware::from_fn(crate::journal::record)),
        None => router.clone(),
    };
    router.route(
        MCP_PATH,
        axum::routing::post(move |request: Request| {
            let inner = inner.clone();
            let services = services.clone();
            async move { handle(inner, services, request).await }
        })
        // No server-initiated stream and no sessions to end: both are optional in the spec.
        .get(|| async { StatusCode::METHOD_NOT_ALLOWED })
        .delete(|| async { StatusCode::METHOD_NOT_ALLOWED }),
    )
}

/// One caller's way back into the server's own routes.
struct Caller {
    inner: Router,
    services: Option<Arc<Services>>,
    authorization: Option<HeaderValue>,
    peer: Option<ConnectInfo<SocketAddr>>,
}

async fn handle(inner: Router, services: Option<Arc<Services>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if !origin_allowed(&parts.headers) {
        // A page in a browser reaching a machine's own server would arrive as its operator.
        return (StatusCode::FORBIDDEN, "an MCP client is not a web page").into_response();
    }
    let caller = Caller {
        inner,
        services,
        authorization: parts.headers.get(header::AUTHORIZATION).cloned(),
        peer: parts.extensions.get::<ConnectInfo<SocketAddr>>().cloned(),
    };

    // Who this is, asked the way the interface asks: a key, a session, or the keyboard.
    let (status, _) = caller.request(Method::GET, crate::api::ME_PATH, None, None).await;
    if status != StatusCode::OK {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "send an API key: Authorization: Bearer steel_ak_…",
        )
            .into_response();
    }

    let Ok(bytes) = axum::body::to_bytes(body, BODY_LIMIT).await else {
        return rpc_error(Value::Null, -32700, "the message could not be read");
    };
    let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
        return rpc_error(Value::Null, -32700, "the message is not JSON");
    };
    if !message.is_object() {
        return rpc_error(Value::Null, -32600, "one JSON-RPC message per request");
    }
    let Some(id) = message.get("id").cloned() else {
        // A notification, or a response to something we never asked: nothing to answer.
        return StatusCode::ACCEPTED.into_response();
    };
    let method = message.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = message.get("params").cloned().unwrap_or(Value::Null);

    // A request naming its version in `_meta` is of the handshake-less revisions: checked as
    // they ask, answered with `resultType` and the server's identity on every result.
    let modern = params.get("_meta").and_then(|m| m.get(META_VERSION)).is_some();
    if modern && let Err(refusal) = modern_checks(&parts.headers, method, &params) {
        let (code, text, data) = refusal;
        return rpc_failure(StatusCode::BAD_REQUEST, id, code, &text, data);
    }

    let result = match method {
        "initialize" if !modern => Ok(initialize(&params)),
        "server/discover" => Ok(discover()),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call_tool(&caller, &params).await,
        _ => Err((-32601, format!("no method {method}"))),
    };
    match result {
        Ok(mut result) => {
            if modern && let Some(object) = result.as_object_mut() {
                object.insert("resultType".into(), json!("complete"));
                object.insert("_meta".into(), json!({ META_SERVER_INFO: server_info() }));
            }
            axum::Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
        }
        // An unknown method is a 404 in the handshake-less revisions, an ordinary error before.
        Err((code, message)) if modern && code == -32601 => rpc_failure(StatusCode::NOT_FOUND, id, code, &message, None),
        Err((code, message)) => rpc_error(id, code, &message),
    }
}

type Refusal = (i64, String, Option<Value>);

/// What a handshake-less request must carry: a version this server speaks, the client's
/// capabilities, and headers that agree with the body — `MCP-Protocol-Version`, `Mcp-Method`,
/// and for a tool call `Mcp-Name`. A proxy routing on the headers must not be told one thing
/// while the server does another.
fn modern_checks(headers: &HeaderMap, method: &str, params: &Value) -> Result<(), Refusal> {
    let meta = &params["_meta"];
    let version = meta[META_VERSION].as_str().unwrap_or_default();
    if !MODERN_VERSIONS.contains(&version) {
        return Err((
            UNSUPPORTED_VERSION,
            format!("protocol version {version} is not spoken here"),
            Some(json!({ "supported": supported_versions(), "requested": version })),
        ));
    }
    if !meta.get(META_CAPABILITIES).is_some_and(Value::is_object) {
        return Err((-32602, format!("_meta carries no {META_CAPABILITIES}"), None));
    }
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if header("mcp-protocol-version") != Some(version) {
        return Err((HEADER_MISMATCH, "the MCP-Protocol-Version header does not match _meta".into(), None));
    }
    if header("mcp-method") != Some(method) {
        return Err((HEADER_MISMATCH, "the Mcp-Method header does not match the method".into(), None));
    }
    if method == "tools/call" && header("mcp-name") != params["name"].as_str() {
        return Err((HEADER_MISMATCH, "the Mcp-Name header does not match the tool".into(), None));
    }
    Ok(())
}

fn supported_versions() -> Vec<&'static str> {
    MODERN_VERSIONS.iter().chain(PROTOCOL_VERSIONS).copied().collect()
}

fn server_info() -> Value {
    json!({ "name": "steel", "version": env!("CARGO_PKG_VERSION") })
}

/// `server/discover`: what this server speaks and offers, without a handshake.
fn discover() -> Value {
    json!({
        "supportedVersions": supported_versions(),
        "capabilities": { "tools": {} },
        "instructions": INSTRUCTIONS,
        // The same for everybody and for a build's life: cacheable, and an hour is short.
        "ttlMs": 3_600_000,
        "cacheScope": "public",
    })
}

fn rpc_failure(status: StatusCode, id: Value, code: i64, message: &str, data: Option<Value>) -> Response {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    (status, axum::Json(json!({ "jsonrpc": "2.0", "id": id, "error": error }))).into_response()
}

fn rpc_error(id: Value, code: i64, message: &str) -> Response {
    axum::Json(json!({
        "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message },
    }))
    .into_response()
}

/// No browser: an MCP client is a program, and sends no `Origin`.
///
/// The spec asks servers to check it, and steel needs it more than most: on a venue machine a
/// request from the machine itself is its operator, and a web page open on that machine is
/// "the machine itself" to a socket. Comparing the origin with `Host` would not do — under DNS
/// rebinding the two agree. `local_operator::guard` covers the rest of the API.
fn origin_allowed(headers: &HeaderMap) -> bool {
    !headers.contains_key(header::ORIGIN)
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
    let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": server_info(),
        "instructions": INSTRUCTIONS,
    })
}

impl Caller {
    /// One request to the server's own routes, as this caller. Answers the status and the
    /// body as JSON (a plain-text body becomes a string).
    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        operation: Option<&(String, String)>,
    ) -> (StatusCode, Value) {
        let mut builder = axum::http::Request::builder().method(method).uri(path);
        if let Some(authorization) = &self.authorization {
            builder = builder.header(header::AUTHORIZATION, authorization.clone());
        }
        if let Some((id, label)) = operation {
            builder = builder
                .header(crate::audit::OPERATION_HEADER, id.as_str())
                .header(crate::audit::OPERATION_LABEL_HEADER, label.as_str());
        }
        let request = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => builder.body(Body::empty()),
        };
        let Ok(mut request) = request else {
            return (StatusCode::BAD_REQUEST, json!("that request could not be made"));
        };
        if let Some(peer) = self.peer {
            request.extensions_mut().insert(peer);
        }
        let Ok(response) = self.inner.clone().oneshot(request).await;
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap_or_default();
        let value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        (status, value)
    }

    /// An event's id from whatever the assistant holds: its id, its slug, or its name exactly.
    async fn event_id(&self, handle: &str) -> Result<String, String> {
        let handle = handle.trim();
        if crate::event_handle::looks_like_an_id(handle) {
            return Ok(handle.to_owned());
        }
        if let Some(services) = &self.services {
            // For the process's life: a slug names one event for ever (`event_handle`), so
            // what was resolved once need not be looked up again on the next tool call.
            static HANDLES: std::sync::OnceLock<crate::event_handle::HandleCache> = std::sync::OnceLock::new();
            let cache = HANDLES.get_or_init(Default::default);
            if let Some(id) = crate::event_handle::resolve(services, cache, handle).await {
                return Ok(id);
            }
        }
        let path = format!("{EVENTS_PATH}?limit=5&q={}", urlencoding(handle));
        let (_, found) = self.request(Method::GET, &path, None, None).await;
        let items = found.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let exact: Vec<&Value> = items
            .iter()
            .filter(|e| e.get("name").and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(handle)))
            .collect();
        match exact.as_slice() {
            [one] => Ok(one["id"].as_str().unwrap_or_default().to_owned()),
            _ => Err(format!("no single event answers to {handle:?}; use list_events and pass its id")),
        }
    }

    /// The event's format: the one asked for, or the only one it runs.
    ///
    /// Read off the event document where this process holds the store — its schema names the
    /// format — rather than by building every format's manifest to be thrown away. Not an
    /// authorization: the request that follows is, and refuses an event the caller may not see
    /// exactly as a missing one. Elsewhere, and for an event with several formats or none, the
    /// formats route answers as before.
    async fn format_of(&self, event: &str, asked: Option<&str>) -> Result<String, String> {
        if let Some(asked) = asked.filter(|a| !a.is_empty()) {
            return Ok(urlencoding(asked));
        }
        if let Some(services) = &self.services
            && let Ok(Some(found)) = services.events.get(event).await
            && let [only] = crate::plugin_http::event_formats(&found).as_slice()
        {
            return Ok(urlencoding(only));
        }
        let (status, formats) =
            self.request(Method::GET, &format!("{EVENTS_PATH}/{event}/plugins"), None, None).await;
        if !status.is_success() {
            return Err(describe_failure(status, &formats));
        }
        let ids: Vec<&str> = formats
            .as_array()
            .map(|all| all.iter().filter_map(|f| f["id"].as_str()).collect())
            .unwrap_or_default();
        match ids.as_slice() {
            [one] => Ok((*one).to_owned()),
            [] => Err("this event runs no format".into()),
            many => Err(format!("this event runs several formats ({}); pass format", many.join(", "))),
        }
    }
}

fn urlencoding(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A refusal in words an assistant can act on.
fn describe_failure(status: StatusCode, body: &Value) -> String {
    let said = match body {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    match status {
        // Every role check answers 404, so that is what a missing permission looks like.
        StatusCode::NOT_FOUND => format!(
            "not found — or not allowed with this key, which steel answers the same way. {said}"
        ),
        _ => format!("{} {said}", status.as_u16()),
    }
}

// ---- the tools ---------------------------------------------------------------------------

fn event_arg() -> Value {
    json!({ "type": "string", "description": "The event's id, its slug (from its address), or its exact name." })
}

fn format_arg() -> Value {
    json!({ "type": "string", "description": "The format id, only needed when the event runs several." })
}

fn query_args() -> Map<String, Value> {
    let mut args = Map::new();
    args.insert("q".into(), json!({ "type": "string", "description": "Free text over the searchable columns." }));
    args.insert("filters".into(), json!({
        "type": "array",
        "description": "Each {field, op, value}; op is eq, ne, contains, gt, lt, empty, not_empty or in (value an array).",
        "items": { "type": "object" },
    }));
    args.insert("sort".into(), json!({
        "type": "array",
        "description": "Each {field, dir} with dir asc or desc.",
        "items": { "type": "object" },
    }));
    args.insert("page".into(), json!({ "type": "integer", "minimum": 0, "description": "Zero-based." }));
    args.insert("size".into(), json!({ "type": "integer", "minimum": 1, "maximum": 200, "description": "Rows per page, 50 if absent." }));
    args
}

fn tool(name: &str, description: &str, properties: Map<String, Value>, required: &[&str], read_only: bool, destructive: bool) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
        "annotations": {
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "openWorldHint": false,
        },
    })
}

fn props(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn tools() -> Vec<Value> {
    let mut collection_query = query_args();
    collection_query.insert("event".into(), event_arg());
    collection_query.insert("collection".into(), json!({ "type": "string" }));
    collection_query.insert("format".into(), format_arg());
    let mut readout_query = query_args();
    readout_query.insert("event".into(), event_arg());

    vec![
        tool("list_events", "The events this caller can open, most recently worked on first.",
            props(vec![
                ("q", json!({ "type": "string", "description": "Text in the name or slug." })),
                ("limit", json!({ "type": "integer", "minimum": 1, "maximum": 100 })),
            ]), &[], true, false),
        tool("describe_event", "One event: its name, date, the caller's role on it, and per format its collections with their columns and its functions with what each does.",
            props(vec![("event", event_arg())]), &["event"], true, false),
        tool("event_readiness", "What the event's format says still needs doing before the race.",
            props(vec![("event", event_arg())]), &["event"], true, false),
        tool("query_collection", "One page of a collection's documents (entries, categories, courses, …), filtered and sorted on the server.",
            collection_query, &["event", "collection"], true, false),
        tool("query_readouts", "One page of the cards read at the finish, with the punches and whose run each is.",
            readout_query, &["event"], true, false),
        tool("call_function", "Runs one of the format's functions (listed by describe_event) — results, start lists, standings, imports to preview. A function computes; it never writes.",
            props(vec![
                ("event", event_arg()),
                ("function", json!({ "type": "string" })),
                ("input", json!({ "type": "object", "description": "The function's argument, if it takes one." })),
                ("format", format_arg()),
            ]), &["event", "function"], true, false),
        tool("recent_operations", "The event's history, newest first: who changed what, grouped into operations that revert_operation can undo.",
            props(vec![
                ("event", event_arg()),
                ("limit", json!({ "type": "integer", "minimum": 1, "maximum": 100 })),
            ]), &["event"], true, false),
        tool("create_document", "Adds a document to a collection. Answers the document as stored, with its id.",
            props(vec![
                ("event", event_arg()),
                ("collection", json!({ "type": "string" })),
                ("document", json!({ "type": "object" })),
                ("format", format_arg()),
            ]), &["event", "collection", "document"], false, false),
        tool("set_field", "Changes one field of one document — the column's own edit permission applies.",
            props(vec![
                ("event", event_arg()),
                ("collection", json!({ "type": "string" })),
                ("id", json!({ "type": "string" })),
                ("field", json!({ "type": "string" })),
                ("value", json!({ "description": "The new value; null clears it." })),
                ("confirmed", json!({ "type": "boolean", "description": "Go ahead past a warning the person has agreed to." })),
                ("format", format_arg()),
            ]), &["event", "collection", "id", "field", "value"], false, false),
        tool("replace_document", "Replaces a whole document.",
            props(vec![
                ("event", event_arg()),
                ("collection", json!({ "type": "string" })),
                ("id", json!({ "type": "string" })),
                ("document", json!({ "type": "object" })),
                ("confirmed", json!({ "type": "boolean", "description": "Go ahead past a warning the person has agreed to." })),
                ("format", format_arg()),
            ]), &["event", "collection", "id", "document"], false, true),
        tool("delete_document", "Deletes one document. Undone with revert_operation.",
            props(vec![
                ("event", event_arg()),
                ("collection", json!({ "type": "string" })),
                ("id", json!({ "type": "string" })),
                ("format", format_arg()),
            ]), &["event", "collection", "id"], false, true),
        tool("revert_operation", "Undoes a whole operation from recent_operations — all of it or none, refused if anything it touched has changed since.",
            props(vec![
                ("event", event_arg()),
                ("operation_id", json!({ "type": "string" })),
            ]), &["event", "operation_id"], false, true),
    ]
}

/// A tool's answer, or a protocol error for a tool there is none of — what the assistant did
/// wrong is said as a tool's error, what the client did wrong as the protocol's.
async fn call_tool(caller: &Caller, params: &Value) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
    if !tools().iter().any(|tool| tool["name"] == name) {
        return Err((-32602, format!("no tool {name}")));
    }
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    Ok(match run(caller, name, &args).await {
        Ok(answer) => tool_answer(answer, false),
        Err(message) => tool_answer(Value::String(message), true),
    })
}

fn tool_answer(answer: Value, is_error: bool) -> Value {
    let mut text = match &answer {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    if text.len() > ANSWER_LIMIT {
        let mut cut = ANSWER_LIMIT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… cut short: ask for a smaller page or a narrower filter.");
    }
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("{key} is required"))
}

fn path_part(text: &str) -> String {
    urlencoding(text)
}

async fn run(caller: &Caller, name: &str, args: &Value) -> Result<Value, String> {
    // One operation per tool call, so the history reads as the assistant's acts.
    let operation = (uuid::Uuid::new_v4().simple().to_string(), format!("Assistant: {name}"));
    let answer = |status: StatusCode, body: Value| {
        if status.is_success() { Ok(body) } else { Err(describe_failure(status, &body)) }
    };
    match name {
        "list_events" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 100);
            let mut path = format!("{EVENTS_PATH}?sort=recent&limit={limit}");
            if let Some(q) = args.get("q").and_then(Value::as_str).filter(|q| !q.is_empty()) {
                path.push_str(&format!("&q={}", urlencoding(q)));
            }
            let (status, body) = caller.request(Method::GET, &path, None, None).await;
            let body = answer(status, body)?;
            let items: Vec<Value> = body["items"].as_array().cloned().unwrap_or_default().iter().map(scalars).collect();
            Ok(json!({ "total": body["total"], "events": items }))
        }
        "describe_event" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            // `refresh`: an assistant looking a race up is not somebody opening it, which would
            // write twice to move it up their list (`docs/PERFORMANCE.md`, *Smaller answers*).
            let (status, summary) =
                caller.request(Method::GET, &format!("{EVENTS_PATH}/{event}?refresh=true"), None, None).await;
            let summary = answer(status, summary)?;
            let (status, formats) =
                caller.request(Method::GET, &format!("{EVENTS_PATH}/{event}/plugins"), None, None).await;
            let formats = answer(status, formats)?;
            let formats: Vec<Value> = formats.as_array().cloned().unwrap_or_default().iter().map(format_outline).collect();
            let mut out = scalars(&summary);
            out["formats"] = Value::Array(formats);
            Ok(out)
        }
        "event_readiness" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let (status, body) = caller
                .request(Method::GET, &format!("{EVENTS_PATH}/{event}/{}", crate::api::READINESS_SUFFIX), None, None)
                .await;
            answer(status, body)
        }
        "query_collection" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let collection = path_part(text_arg(args, "collection")?);
            let format = caller.format_of(&event, args.get("format").and_then(Value::as_str)).await?;
            let path = format!("{EVENTS_PATH}/{event}/plugins/{format}/data/{collection}/query");
            let (status, body) = caller.request(Method::POST, &path, Some(grid_query(args)), None).await;
            answer(status, body)
        }
        "query_readouts" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let path = format!("{EVENTS_PATH}/{event}/readouts/query");
            let (status, body) = caller.request(Method::POST, &path, Some(grid_query(args)), None).await;
            answer(status, body)
        }
        "call_function" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let function = path_part(text_arg(args, "function")?);
            let format = caller.format_of(&event, args.get("format").and_then(Value::as_str)).await?;
            let input = args.get("input").cloned().unwrap_or(Value::Null);
            let path = format!("{EVENTS_PATH}/{event}/plugins/{format}/call/{function}");
            let (status, body) = caller.request(Method::POST, &path, Some(input), None).await;
            answer(status, body)
        }
        "recent_operations" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 100);
            let path = format!("{EVENTS_PATH}/{event}/{}?limit={limit}", crate::audit::OPERATIONS_SUFFIX);
            let (status, body) = caller.request(Method::GET, &path, None, None).await;
            answer(status, body)
        }
        "create_document" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let collection = path_part(text_arg(args, "collection")?);
            let format = caller.format_of(&event, args.get("format").and_then(Value::as_str)).await?;
            let document = args.get("document").filter(|d| d.is_object()).cloned().ok_or("document must be an object")?;
            let path = format!("{EVENTS_PATH}/{event}/plugins/{format}/data/{collection}");
            let (status, body) = caller.request(Method::POST, &path, Some(document), Some(&operation)).await;
            answer(status, body)
        }
        "set_field" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let collection = path_part(text_arg(args, "collection")?);
            let id = path_part(text_arg(args, "id")?);
            let format = caller.format_of(&event, args.get("format").and_then(Value::as_str)).await?;
            let body = json!({ "field": text_arg(args, "field")?, "value": args.get("value").cloned().unwrap_or(Value::Null) });
            let path = format!("{EVENTS_PATH}/{event}/plugins/{format}/data/{collection}/{id}{}", confirmed(args));
            let (status, body) = caller.request(Method::PATCH, &path, Some(body), Some(&operation)).await;
            answer(status, body)
        }
        "replace_document" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let collection = path_part(text_arg(args, "collection")?);
            let id = path_part(text_arg(args, "id")?);
            let format = caller.format_of(&event, args.get("format").and_then(Value::as_str)).await?;
            let document = args.get("document").filter(|d| d.is_object()).cloned().ok_or("document must be an object")?;
            let path = format!("{EVENTS_PATH}/{event}/plugins/{format}/data/{collection}/{id}{}", confirmed(args));
            let (status, body) = caller.request(Method::PUT, &path, Some(document), Some(&operation)).await;
            answer(status, body)
        }
        "delete_document" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let collection = path_part(text_arg(args, "collection")?);
            let id = path_part(text_arg(args, "id")?);
            let format = caller.format_of(&event, args.get("format").and_then(Value::as_str)).await?;
            let path = format!("{EVENTS_PATH}/{event}/plugins/{format}/data/{collection}/{id}");
            let (status, body) = caller.request(Method::DELETE, &path, None, Some(&operation)).await;
            answer(status, body).map(|_| json!({ "deleted": true, "operation_id": operation.0 }))
        }
        "revert_operation" => {
            let event = caller.event_id(text_arg(args, "event")?).await?;
            let op = path_part(text_arg(args, "operation_id")?);
            let path = format!("{EVENTS_PATH}/{event}/{}/{op}/revert", crate::audit::OPERATIONS_SUFFIX);
            let (status, body) = caller.request(Method::POST, &path, None, Some(&operation)).await;
            answer(status, body)
        }
        _ => Err(format!("no tool {name}")),
    }
}

fn confirmed(args: &Value) -> &'static str {
    if args.get("confirmed").and_then(Value::as_bool) == Some(true) { "?confirmed=true" } else { "" }
}

/// The grid query the collection routes take, from a tool's arguments.
fn grid_query(args: &Value) -> Value {
    let size = args.get("size").and_then(Value::as_u64).unwrap_or(50).clamp(1, 200);
    let mut query = json!({ "page": args.get("page").and_then(Value::as_u64).unwrap_or(0), "size": size });
    for key in ["q", "filters", "sort"] {
        if let Some(value) = args.get(key).filter(|v| !v.is_null()) {
            query[key] = value.clone();
        }
    }
    query
}

/// An object's plain fields: what a list of events needs, without its member roll.
fn scalars(value: &Value) -> Value {
    let Some(object) = value.as_object() else { return value.clone() };
    Value::Object(object.iter().filter(|(_, v)| !v.is_object() && !v.is_array()).map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// What an assistant needs of a format's manifest to use the other tools.
fn format_outline(format: &Value) -> Value {
    let manifest = &format["manifest"];
    let collections: Vec<Value> = manifest["collections"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let columns: Vec<Value> = c["columns"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|col| {
                    let mut out = json!({ "field": col["field"], "label": col["label"], "kind": col["kind"] });
                    for key in ["options", "reference", "edit", "computed"] {
                        let given = col.get(key).filter(|v| {
                            !v.is_null() && *v != &json!(false) && v.as_array().is_none_or(|a| !a.is_empty())
                        });
                        if let Some(value) = given {
                            out[key] = value.clone();
                        }
                    }
                    out
                })
                .collect();
            json!({ "name": c["name"], "read": c["read"], "write": c["write"], "delete": c["delete"], "columns": columns })
        })
        .collect();
    let functions: Vec<Value> = manifest["functions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| json!({ "name": f["name"], "description": f["description"], "capability": f["capability"] }))
        .collect();
    json!({
        "id": format["id"],
        "name": format["name"],
        "description": format["description"],
        "collections": collections,
        "functions": functions,
    })
}

#[cfg(all(test, feature = "local"))]
mod tests;
