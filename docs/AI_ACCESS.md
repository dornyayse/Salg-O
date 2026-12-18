# Driving steel from an assistant or a script

Two doors onto the same server, for two kinds of caller:

- **MCP** (`/api/mcp`) — for an AI assistant: Claude Desktop, claude.ai, Claude Code, Cursor. A
  short list of tools shaped like tasks ("who is still out", "results of a class"), not one
  tool per route.
- **OpenAPI** (`/api/openapi.json`) — for a person writing a script or a website: the routes
  themselves, described.

Both are served by steel_online and by every steel_app, over that server's own database, and
both sit on the ordinary routes: whatever a request through them does, it does through the same
handlers, role checks and race-day rules (`docs/RACE_DAY_SYNC.md`) as the interface.

## API keys

Neither kind of caller can hold a Firebase session — it belongs to a browser and expires
hourly — so both present a key: `Authorization: Bearer steel_ak_…`.

**A key acts as the person who made it, and never as more.** It carries three limits, chosen
when it is made on the profile page:

| Limit | Values | Applied in |
|---|---|---|
| Role | viewer (read only), timekeeper, manager — **never owner** | `access::role_from_parts`: the caller's role on an event is `min(held, cap)` |
| Event | every event the person can open, or one | the same place: any other event is no access at all |
| Expiry | 7, 30, 90, 365 days, or never | `api_keys::verify` |

Because the cap is applied where every role is decided, no route needs to know keys exist. A
ceiling limits and never grants: a manager key held by somebody with no role on a race opens
nothing there.

Three things are closed to a key whatever its role:

- **Administration.** `SuperAdmins::contains` answers no for a key, so an administrator's key
  is an ordinary person's.
- **Anything no event role governs** — making an event, importing a file as a new one,
  organisations, pairing a device, making or listing keys. `api_keys::gate` refuses these with
  a 403 before the handler runs, by route (`may_reach`): reads go wherever the person could
  read, writes only to `/api/events/{id}/…` and to `/api/mcp`.
- **The machinery that moves a race between machines** — the lease (`master`), `join`,
  `handover`, a machine's `venue` pass. Those are an operator's acts at a machine, and join and
  handover forward the caller's credential to the cloud.
- **Owning.** Deleting a race, changing who may touch it: owner-only, and a key is at most a
  manager.

A key's email is never carried — an address claims invitations and can name an administrator,
and a key must do neither. Its name is the owner's, so the history reads as the person, and
using a key never rewrites the owner's stored profile. A person holds at most 50 keys.

**Where keys live.** In the database of the server that issued them. A key made on the cloud
opens nothing on a laptop at the venue and the other way round; on a machine, the person at its
own keyboard needs no key at all (`local_operator`).

**Storage.** The secret is shown once and kept as a SHA-256, found by that hash
(`api_key_hashes`). A fast hash is right for 256 random bits; argon2 is for phrases people
choose. `last_used_at` is written at most every fifteen minutes. Keys issued before 0.7.0 —
when nothing checked them — carry no role and open nothing; the list says so.

## MCP (`mcp.rs`)

Streamable HTTP, **stateless**: each `POST /api/mcp` is one JSON-RPC message answered with one JSON
body; a notification gets `202`; `GET` is `405`, since nothing is pushed. No session id, so any
replica answers. Mounted by `http::attach_auth` as its last act, so every server has it.

**Two eras of the protocol, both spoken** (checked against the specification 2026-12-03):

- **With a handshake** — 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05: `initialize` negotiates
  (an unknown revision is offered the newest), then `tools/list` and `tools/call`.
- **Without one** — **2026-07-28**, the current revision: a request carries its version and the
  client's capabilities in `params._meta` (`io.modelcontextprotocol/protocolVersion`,
  `…/clientCapabilities`) and the `MCP-Protocol-Version`, `Mcp-Method` and, for a tool call,
  `Mcp-Name` headers, which must agree with the body (`-32020`, HTTP 400, when not). A version not
  spoken here is `-32022` naming the ones that are; an unknown method is HTTP 404. `server/discover`
  describes the server (versions, the tools capability, the instructions, cacheable for an hour),
  and every result carries `resultType: "complete"` and the server's identity in `_meta`. Which era
  a request is of is read off its `_meta`, so one endpoint serves both.

A tool there is none of is a protocol error (`-32602`); everything a tool itself refuses — a wrong
event, a format's warning, a role the key lacks — is the tool's answer with `isError`, which the
assistant reads and acts on.

**A tool call is a request to the server's own routes**, made in-process (`oneshot` on the
router as it stood when MCP was mounted, auth layers and all) carrying the caller's own
`Authorization` and peer address. Nothing in `mcp.rs` decides who may do what — a read-only key
asking `create_document` is refused by the same check that refuses the interface. The first
thing each message does is `GET /api/me` the same way: no credential, no answer (`401` with
`WWW-Authenticate: Bearer`).

| Tool | Route |
|---|---|
| `list_events` | `GET /api/events`, plain fields only |
| `describe_event` | `GET /api/events/{id}` + `…/plugins`, outlined: collections with columns, functions with descriptions |
| `event_readiness` | `GET …/readiness` |
| `query_collection`, `query_readouts` | `POST …/query` (50 rows unless asked, at most 200) |
| `call_function` | `POST …/call/{function}` |
| `recent_operations` | `GET …/operations` (manager+) |
| `create_document`, `set_field`, `replace_document`, `delete_document` | the data routes |
| `revert_operation` | `POST …/operations/{id}/revert` |

- **One operation per write tool call**, labelled `Assistant: {tool}`, so the history shows the
  assistant's acts as such and each can be undone with `revert_operation`.
- **A format's warning comes back as the tool's error**, and the tool takes `confirmed: true` to
  go past it — the assistant has to ask the person, which is the point of the warning.
- An event is named by id, slug or exact name; the format is the event's only one unless given.
- Annotations mark reads `readOnlyHint` and deletes, replaces and reverts `destructiveHint`,
  which is what makes a client ask before running them.
- **A request carrying an `Origin` is refused**, whatever it says: an MCP client is a program.
  On a venue machine a request from the machine itself is its operator, a web page open on
  that machine is the machine itself to a socket, and under DNS rebinding a foreign page's
  origin matches the `Host`. The rest of a venue machine's API has `local_operator::guard`.
- **Its writes are journaled** (`docs/REPLAYING_AN_EVENT.md`): the dispatch goes through the
  journal's layer, which otherwise only the serving edge applies.
- Answers are cut at 200 000 characters with a note to page.

On a venue machine an assistant on the laptop itself needs no key (it is the operator);
anything across the network needs a key made on that machine.

## OpenAPI (`openapi.rs`)

`GET /api/openapi.json`, open to anybody like `/api/version`. **Curated, not generated**: the
few dozen routes outside callers use — an event's data, functions, card reads and history; the
caller's organisations, each one's profile and hosted files (`ORG_FILES.md`); and the printing
levels (the deployment's printer list, an organisation's and the caller's printers and slips,
`PRINT_TEMPLATES.md`). All of those are reads, which any key may make. Leases, replication, pairing and handover are steel's own
machinery and are left out so nobody comes to depend on them. Two tests hold it honest: every
described path and method reaches a handler, and every `$ref` resolves. A document's fields
depend on the event's format, so they are described by `GET /api/events/{event}/plugins` rather
than here.

## What these cannot protect against

An assistant reads competitor names, club names and notes that anybody entering a race
typed, and text there can be written as instructions to it. Nothing on the server can tell
an assistant's own decision from one it was talked into, so the limits are the key's: give an
assistant a read-only key unless it is meant to change things, a one-event key for race day,
and an expiry. Every write it makes is one labelled operation that `revert_operation` — or a
person in the history — can undo.
