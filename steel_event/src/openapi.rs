//! `GET /api/openapi.json`: the routes a script or a website calls, described.
//!
//! Curated rather than generated: of the server's routes a few dozen are for callers outside
//! steel, and the rest — leases, replication, pairing, handover — are machinery between steel's
//! own processes that a description would only invite somebody to depend on. A test holds every
//! path here to a route the server really serves. What a format's collections and functions
//! hold is not here but in `GET /api/events/{event}/plugins`, because it depends on the event.
//! See [docs/AI_ACCESS.md](../../docs/AI_ACCESS.md).

use serde_json::{json, Map, Value};

/// Where the description is served.
pub const OPENAPI_PATH: &str = "/api/openapi.json";

/// The description, for this build.
pub fn document() -> Value {
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "steel",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Orienteering event timing. Authenticate with an API key made on your profile \
                page — `Authorization: Bearer steel_ak_…` — which acts as you, capped by the role it was \
                given. Refusals for lack of a role answer 404, the same as a missing event. An event is \
                addressed by its id or its slug. Times are seconds: durations from the start, clock \
                times from midnight. For an AI assistant, the MCP endpoint at /api/mcp wraps these routes \
                as tools.",
        },
        "servers": [{ "url": "/" }],
        "security": [{ "bearer": [] }],
        "components": {
            "securitySchemes": {
                "bearer": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "An API key (steel_ak_…), or a Firebase ID token.",
                },
            },
            "parameters": {
                "event": path_param("event", "The event's id or its slug."),
                "format": path_param("format", "The format id, from GET /api/events/{event}/plugins (`multiday`)."),
                "collection": path_param("collection", "A collection the format declares (`competitors`, `categories`, …)."),
                "doc": path_param("doc", "The document's id."),
                "function": path_param("function", "A function the format declares (`compute_stage`, `public_view`, …)."),
                "operation": path_param("operation", "An operation's id, from GET /api/events/{event}/operations."),
                "org": path_param("org", "The organisation's id or its slug."),
                "file": path_param("file", "A file's id, from GET /api/organisations/{org}/files."),
                "confirmed": {
                    "name": "confirmed", "in": "query", "schema": { "type": "boolean" },
                    "description": "Go ahead past a warning the format raised about this change.",
                },
            },
            "schemas": {
                "PrinterProfile": {
                    "type": "object",
                    "required": ["encoding"],
                    "properties": {
                        "name": { "type": "string", "description": "A part of the printer's name, letters and digits only, case aside." },
                        "mac": { "type": "string", "description": "One printer by Bluetooth address, AA:BB:CC:DD:EE:FF." },
                        "encoding": { "type": "string", "enum": ["cp852", "cp1250", "iso8859-2", "cp850", "utf8"] },
                        "code_page": { "type": "integer", "description": "The ESC t number, for a single-byte encoding." },
                        "cutter": { "type": "boolean", "description": "false for a printer with a tear bar only." },
                        "note": { "type": "string" },
                    },
                },
                "PrintingSettings": {
                    "type": "object",
                    "properties": {
                        "printers": { "type": "array", "items": { "$ref": "#/components/schemas/PrinterProfile" } },
                        "templates": {
                            "type": "object",
                            "description": "The slip per event type (schema id): its HTML and the document it was compiled from.",
                            "additionalProperties": { "type": "object", "properties": { "html": { "type": "string" }, "doc": {} } },
                        },
                        "active_org": { "type": "string", "description": "A user's only: the organisation whose printers and slips apply wherever they print." },
                    },
                },
                "GridQuery": {
                    "type": "object",
                    "properties": {
                        "page": { "type": "integer", "minimum": 0 },
                        "size": { "type": "integer", "minimum": 1 },
                        "q": { "type": "string", "description": "Free text over the searchable columns." },
                        "filters": { "type": "array", "items": { "$ref": "#/components/schemas/Filter" } },
                        "sort": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["field"],
                                "properties": {
                                    "field": { "type": "string" },
                                    "dir": { "type": "string", "enum": ["asc", "desc"] },
                                },
                            },
                        },
                        "group": { "type": "string", "description": "A groupable field." },
                    },
                },
                "Filter": {
                    "type": "object",
                    "required": ["field"],
                    "properties": {
                        "field": { "type": "string" },
                        "op": { "type": "string", "enum": ["eq", "ne", "contains", "gt", "lt", "empty", "not_empty", "in"] },
                        "value": {},
                    },
                },
                "GridPage": {
                    "type": "object",
                    "properties": {
                        "rows": { "type": "array", "items": { "type": "object" } },
                        "total": { "type": "integer", "description": "Rows matched before paging." },
                        "page": { "type": "integer" },
                    },
                },
                "Document": {
                    "type": "object",
                    "description": "A format's document. Its fields are the collection's columns, from GET /api/events/{event}/plugins.",
                    "additionalProperties": true,
                },
                "Role": { "type": "string", "enum": ["viewer", "timekeeper", "manager", "owner"] },
            },
        },
        "paths": paths(),
    })
}

fn path_param(name: &str, description: &str) -> Value {
    json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" }, "description": description })
}

fn param(name: &str) -> Value {
    json!({ "$ref": format!("#/components/parameters/{name}") })
}

fn query(name: &str, kind: &str, description: &str) -> Value {
    json!({ "name": name, "in": "query", "schema": { "type": kind }, "description": description })
}

fn ok(description: &str) -> Value {
    json!({ "200": { "description": description, "content": { "application/json": { "schema": {} } } } })
}

fn schema_ok(description: &str, schema: &str) -> Value {
    json!({ "200": { "description": description, "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{schema}") } } } } })
}

fn body(schema: Value) -> Value {
    json!({ "required": true, "content": { "application/json": { "schema": schema } } })
}

fn op(summary: &str, parameters: Vec<Value>, responses: Value) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("summary".into(), json!(summary));
    if !parameters.is_empty() {
        out.insert("parameters".into(), Value::Array(parameters));
    }
    out.insert("responses".into(), responses);
    out
}

fn with_body(mut op: Map<String, Value>, request: Value) -> Value {
    op.insert("requestBody".into(), request);
    Value::Object(op)
}

/// Every path described, with the methods it takes. The test below asks the router about each.
fn paths() -> Value {
    let event = || param("event");
    let data = || vec![param("event"), param("format"), param("collection")];
    let document = || vec![param("event"), param("format"), param("collection"), param("doc")];
    let doc_ref = json!({ "$ref": "#/components/schemas/Document" });
    json!({
        "/api/version": {
            "get": Value::Object({ let mut o = op("The server's version.", vec![], ok("The version.")); o.insert("security".into(), json!([])); o }),
        },
        "/api/me": {
            "get": op("Who the credential belongs to.", vec![], ok("uid, name, and whether an administrator (never, for a key).")),
        },
        "/api/events": {
            "get": op("The events the caller can open.", vec![
                query("q", "string", "Text in the name or slug."),
                query("sort", "string", "recent, date or date_asc."),
                query("from", "string", "Earliest race day, YYYY-MM-DD."),
                query("to", "string", "Latest race day, YYYY-MM-DD."),
                query("formats", "string", "Comma-separated format ids."),
                query("orgs", "string", "Comma-separated organisation ids: events any of them holds a grant on."),
                query("visibility", "string", "public or private."),
                query("limit", "integer", "Page size."),
                query("offset", "integer", "Rows to skip."),
            ], ok("{items, total}.")),
        },
        "/api/events/{event}": {
            "get": op("One event: its name, schema, members and the caller's role.", vec![event()], ok("The event.")),
            "patch": with_body(op("Renames it. Manager and up.", vec![event()], ok("The event.")),
                body(json!({ "type": "object", "required": ["name"], "properties": { "name": { "type": "string" } } }))),
        },
        "/api/events/{event}/public": {
            "get": Value::Object({ let mut o = op("A published event, as anybody may see it.", vec![event()], ok("The public summary.")); o.insert("security".into(), json!([{}, { "bearer": [] }])); o }),
        },
        "/api/events/{event}/plugins": {
            "get": op("The event's formats, each with the collections (and their columns) and functions it declares.", vec![event()], ok("The formats.")),
        },
        "/api/events/{event}/readiness": {
            "get": op("What the event's format says still needs doing.", vec![event()], ok("The checks.")),
        },
        "/api/events/{event}/plugins/{format}/data/{collection}": {
            "get": op("Every document in a collection.", data(), ok("The documents.")),
            "post": with_body(op("Adds a document. Answers it with its id.", data(),
                json!({ "201": { "description": "The document as stored." } })), body(doc_ref.clone())),
        },
        "/api/events/{event}/plugins/{format}/data/{collection}/query": {
            "post": with_body(op("One page of a collection, filtered and sorted on the server.", data(), schema_ok("The page.", "GridPage")),
                body(json!({ "$ref": "#/components/schemas/GridQuery" }))),
        },
        "/api/events/{event}/plugins/{format}/data/{collection}/{doc}": {
            "put": with_body(op("Replaces a document.", [document(), vec![param("confirmed")]].concat(), ok("The document as stored.")), body(doc_ref.clone())),
            "patch": with_body(op("Changes one field; the column's own edit permission applies.", [document(), vec![param("confirmed")]].concat(), ok("The document as stored.")),
                body(json!({ "type": "object", "required": ["field", "value"], "properties": { "field": { "type": "string" }, "value": {} } }))),
            "delete": op("Deletes a document.", document(), json!({ "204": { "description": "Deleted." } })),
        },
        "/api/events/{event}/plugins/{format}/call/{function}": {
            "post": with_body(op("Runs a format function — results, start lists, standings, previews of an import. It computes and never writes.",
                vec![param("event"), param("format"), param("function")], ok("What the function answers.")),
                json!({ "required": false, "content": { "application/json": { "schema": {} } } })),
        },
        "/api/events/{event}/readouts": {
            "get": op("Every card read at the event.", vec![event()], ok("The card reads.")),
        },
        "/api/events/{event}/readouts/query": {
            "post": with_body(op("One page of the card reads.", vec![event()], schema_ok("The page.", "GridPage")),
                body(json!({ "$ref": "#/components/schemas/GridQuery" }))),
        },
        "/api/events/{event}/operations": {
            "get": op("The event's history grouped into operations, newest first. Manager and up.", vec![
                event(),
                query("limit", "integer", "Page size."),
                query("offset", "integer", "Rows to skip."),
                query("actor", "string", "Only this uid's."),
                query("collection", "string", "Only changes to this collection."),
            ], ok("{operations, total, limit, offset}.")),
        },
        "/api/events/{event}/operations/{operation}/revert": {
            "post": op("Undoes a whole operation, or refuses (409) if anything it touched changed since.",
                vec![event(), param("operation")], ok("The revert, itself an operation.")),
        },
        "/api/events/{event}/changes": {
            "get": op("Every change to the event, newest first. Manager and up.", vec![
                event(),
                query("limit", "integer", "Page size."),
                query("offset", "integer", "Rows to skip."),
            ], ok("The changes.")),
        },
        "/api/events/{event}/export": {
            "get": op("The whole event as one file. Manager and up.", vec![event()], ok("The export.")),
        },
        "/api/organisations": {
            "get": op("The organisations the caller belongs to, with their roles in each.", vec![], ok("The organisations.")),
        },
        "/api/organisations/{org}/profile": {
            "get": op("One organisation as the caller may see it: name, description, website, member count, and the caller's role.",
                vec![param("org")], ok("The profile.")),
        },
        "/api/organisations/{org}/files": {
            "get": Value::Object({ let mut o = op("The files the organisation hosts that the caller may download — drivers, documents — with each one's size and SHA-256.",
                vec![param("org")], ok("{files, can_upload, uploads_allowed, configured, max_bytes, extensions}.")); o.insert("security".into(), json!([{}, { "bearer": [] }])); o }),
        },
        "/api/organisations/{org}/files/{file}/download": {
            "get": Value::Object({ let mut o = op("A hosted file's bytes, as an attachment. Members' files need a member's credential; public ones none.",
                vec![param("org"), param("file")], json!({ "200": { "description": "The file.", "content": { "application/octet-stream": {} } } })); o.insert("security".into(), json!([{}, { "bearer": [] }])); o }),
        },
        "/api/organisations/{org}/printing": {
            "get": op("The organisation's registered printers and its slip per event type. Members.", vec![param("org")], schema_ok("The settings.", "PrintingSettings")),
        },
        "/api/me/printing": {
            "get": op("The caller's own printers and slips, and the organisation they print for.", vec![], schema_ok("The settings.", "PrintingSettings")),
        },
        "/api/printer-profiles": {
            "get": Value::Object({ let mut o = op("The deployment's printer list: what each printer model needs, by name or Bluetooth address.",
                vec![], json!({ "200": { "description": "The list.", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/PrinterProfile" } } } } } })); o.insert("security".into(), json!([])); o }),
        },
        "/api/mcp": {
            "post": with_body(op("The Model Context Protocol endpoint (streamable HTTP, one JSON-RPC message per request).", vec![], ok("The JSON-RPC answer.")),
                body(json!({ "type": "object" }))),
        },
    })
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::auth::tests::verifier_with_test_key;
    use crate::{http, Services};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use std::sync::Arc;
    use tower::ServiceExt;

    /// Every described path and method reaches a handler. The router's own answer to a path it
    /// does not have is an empty 404, and to a method it does not take a 405; a handler's
    /// refusal of a caller with no credential is neither.
    #[tokio::test]
    async fn every_described_route_is_served() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(steel_core::Core::open(dir.path().join("db.redb")).unwrap());
        let r = http::router();
        let r = crate::attach_events(r, services.clone());
        let r = crate::attach_plugins(r, services.clone());
        let r = crate::attach_readouts(r, services.clone());
        let r = crate::attach_audit(r, services.clone());
        let r = crate::attach_export(r, services.clone());
        let r = crate::attach_users(r, services.clone());
        let r = crate::attach_orgs(r, services.clone());
        let r = crate::attach_printing(r, services.clone());
        let r = crate::attach_printer_profiles(r, services.clone());
        let r = crate::attach_org_files(r, services.clone(), Some(crate::FileStore::Dir(dir.path().join("files"))));
        let app = http::attach_auth(r, Arc::new(verifier_with_test_key()), services.super_admins.clone(), Some(services.clone()));

        let doc = document();
        let paths = doc["paths"].as_object().unwrap();
        assert!(paths.len() > 15);
        for (path, methods) in paths {
            let concrete = path
                .replace("{event}", "0123456789abcdef0123456789abcdef")
                .replace("{format}", "multiday")
                .replace("{collection}", "competitors")
                .replace("{doc}", "x")
                .replace("{function}", "public_view")
                .replace("{operation}", "op")
                .replace("{org}", "some-club")
                .replace("{file}", "f");
            for method in methods.as_object().unwrap().keys() {
                let request = Request::builder()
                    .method(method.to_uppercase().as_str())
                    .uri(&concrete)
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap();
                let response = app.clone().oneshot(request).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
                assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "{method} {path}");
                assert!(
                    !(status == StatusCode::NOT_FOUND && bytes.is_empty()),
                    "{method} {path} is not a route"
                );
            }
        }
    }

    #[test]
    fn every_reference_resolves() {
        let doc = document();
        let text = doc.to_string();
        for piece in text.split("\"$ref\":\"#/components/").skip(1) {
            let reference = piece.split('"').next().unwrap();
            let (kind, name) = reference.split_once('/').unwrap();
            assert!(doc["components"][kind][name].is_object(), "{reference} is not defined");
        }
    }
}
