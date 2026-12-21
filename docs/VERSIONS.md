# Which versions work together

The rule an app, the cloud and a race's data keep to, by semantic version, and what checks it.
Practised from 0.11.2; binding from 1.0.0. How an event's own data moves between versions is in
[EVENT_VERSIONS.md](EVENT_VERSIONS.md).

## The rule

| Difference | Between an app and its server |
|---|---|
| **Major** | Not compatible. |
| **Minor** | The server answers apps up to **two minors behind** it (`compat::MINORS_BACK`), so a deployment may go out while a store is still reviewing the apps. |
| **Patch** | Always compatible. A change that breaks anything is a minor. |

- **The server is never behind a released app.** A release deploys the cloud first. An app ahead
  of its server is an alpha, which is promised nothing and is not refused.
- **1.0.0 is a formal release**, called when the product is ready for it, not the number a
  breaking change earns. Until then the rule is practised with 0 as the major: a break is a
  minor, named as a break in the release it happens in, and the server still answers the two
  minors before it wherever it can.

## What a version may contain

| | API | A race's stored data |
|---|---|---|
| **Patch** | no change an older app could notice | no migration |
| **Minor** | additions; a changed or removed route keeps its old shape for two minors | additions an older app can ignore; nothing an older app reads is moved or removed |
| **Major** | anything | migrations an older app cannot read |

The data half is the harder one. A newer server migrates a race when it is opened
(`migrate::auto`), and an app a minor behind is then handed that race. So a migration that
changes what is already there — as 0.11.0's did, turning relay and mikrosprint races into
stages — belongs to a major, or waits until the apps that hold the race have caught up.

**Not yet checked by a machine:** that a patch carries no API change and no migration, and that
an older app saving a document keeps the fields it does not know. Both are reviewed by hand.

## The handshake

Every client says which version it is, on every request: `X-Steel-Version`
(`compat::VERSION_HEADER`) — the page's build (`api/client.ts`), and the app's own client
(`http_client::builder`). A server that will not answer it says `426 Upgrade Required`:

```json
{ "code": "update_required", "client": "0.8.4", "server": "0.11.2", "oldest_supported": "0.9.0", "ahead": false, "error": "…" }
```

- On every `/api/` route but `/api/version` and `/api/app/downloads`, which a refused app needs
  to learn what the server is and to fetch a newer one.
- `/api/version` carries `oldest_supported` for a client that would rather ask first.
- A client that says nothing is from before the handshake (every app up to 0.11.1) and is let
  through: nothing is promised of it, and refusing it would break what already runs.
- The page remembers a refusal (`lib/updateRequired.ts`) and says so above everything
  (`UpdateRequiredBanner`): in an app, to update it; in a browser, to reload.
- Every server does this, a machine at a venue included, so two apps a major apart do not sync.

## What tries it

**The stable gate drives the previous release against the new cloud** (`stable-gate.yml`, *The
previous release's window*): the newest release before the version being gated is built from
its tag and run through its own tests against the test system, which runs the commit under
test. A release whose cloud an earlier app cannot use does not go out. One release back today;
the second minor back joins once two exist that carry working suites (from 0.11.1).

`cargo test -p steel_event compat` holds the rule itself.
