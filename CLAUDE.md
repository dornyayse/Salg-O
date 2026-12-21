# CLAUDE.md

Guidance for Claude Code working in this repository.

## Always loaded

@docs/FRONTEND_ENVIRONMENTS.md

Pulled in every session because one codebase is served in **four** places that are
indistinguishable from inside a browser, and the recorded failure is always the same shape:
a check that is *nearly* the right question, correct where it was written, wrong somewhere
nobody looked.

**Two axes. Conflating them is the mistake — a question about one is never evidence about
the other.**

- **Which server answers `/api`** — `steel_ui/src/lib/environment.ts`. ONLINE reaches the
  cloud; APP, APP_HTTP and APP_MOBILE each reach *a machine's own server*. Ask it as a
  capability (`can.administerTheMachine()`, `can.writeToACard()`), never as a signal.
- **Who may write to a race** — `docs/RACE_DAY_SYNC.md`. During a competition one steel_app
  claims the event and is its single writer; everybody else — other apps, the web interface,
  **and steel_online itself** — is a client of that machine. "I am the cloud" says nothing
  about whether this process may write; "I am an app" says nothing about whether it holds
  the lease.

The cloud is where an event lives when nobody has claimed it, and a **follower of its own
event** (`FollowerKind::Cloud`) while somebody has. An app is a peer that can take the
lease, run the race off its own database with no internet, and hand it back. `APP` and
`APP_HTTP` are **one machine seen two ways**; `APP_MOBILE` is a machine of its own, without
the desktop shell (no second window, no in-place updater) and reaching a station only over
USB-OTG.

Read `docs/RACE_DAY_SYNC.md` before changing who may write, and `docs/TESTING_THE_APP.md`
before testing through a page rather than the app's own webview.

## Where to read next

| Working on | Read |
|---|---|
| Anything in the frontend | `docs/FRONTEND_ENVIRONMENTS.md` (above) |
| Who may write during a race | `docs/RACE_DAY_SYNC.md` |
| Acting as an organisation, roles through it, people's and clubs' details | `docs/ACTING_AS.md` |
| Changing a borrowed race from far away (being built) | `docs/BORROWING_MASTER.md` |
| Taking a race over with no internet (designed, not built) | `docs/OFFLINE_TAKEOVER.md` |
| Archiving idle races out of Redis to blob and back, and the bin for deleted races | `docs/ARCHIVING.md` |
| A race's public page — rounds, venues, documents, links | `docs/RACE_PAGE.md` |
| What happens to a card read | `docs/READING_A_CARD.md` |
| Creating a competition: forms, splits, finals, rule sets, draws, course notation (being built) | `docs/COMPETITION_SETUP.md` |
| Entries running some rounds of a series and not others | `docs/ROUNDS_ENTERED.md` |
| Testing steel_app | `docs/TESTING_THE_APP.md` |
| The in-place updater | `docs/AUTO_UPDATE.md` |
| Google Play: the test build every deploy sends, and its one-time setup | `docs/GOOGLE_PLAY.md` |
| Microsoft Store: its installer variant, and submitting | `docs/MICROSOFT_STORE.md` |
| Formats, and what replaced Rhai | `docs/DROPPING_RHAI.md` |
| Event versions, automatic migrations, settings, and the migration changelog | `docs/EVENT_VERSIONS.md` |
| Which app works with which server: the semver rule, the handshake, what tries it | `docs/VERSIONS.md` |
| Slip printing | `docs/PRINTING.md` |
| Files an organisation hosts for others (drivers), and their storage | `docs/ORG_FILES.md` |
| A slip's layout, and its editor | `docs/PRINT_TEMPLATES.md` |
| Keeping an event in the browser — the sync request, local computing, the request budget | `docs/SYNC.md` |
| Deployment | `docs/DEPLOY_AZURE.md` |
| API keys, MCP, OpenAPI — steel driven by an assistant or a script | `docs/AI_ACCESS.md` |
| Bug reports and requests | `docs/FEEDBACK.md` |
| Rate limits | `docs/RATE_LIMITS.md` |
| Usage and load statistics | `docs/STATISTICS.md` |
| Recording a race day to replay it | `docs/REPLAYING_AN_EVENT.md` |
| Caching an event's data, and the rules that keep it safe | `docs/PERFORMANCE.md` |
| What size of server a race needs, and how it is measured | `docs/BENCHMARK.md` |
| The name Salg-O, pronunciation, wordmark | `docs/BRAND.md` |
| A rule that looks arbitrary | `docs/HISTORY.md` — the incident behind it |
| A crate | `steel_db/`, `steel_core/`, `steel_event/` each carry their own `CLAUDE.md` |

## Commands

```bash
cargo test -p steel_db                        # local backend, default
cargo test -p steel_db -- --ignored           # redis tests (needs running Redis)
cargo check -p steel_db --features redis --no-default-features
cargo test -p steel_core                      # change-tracker tests
cargo test -p steel_core --features online --no-default-features -- --ignored  # needs RedisJSON
```

`steel_core`'s `local` / `online` features forward to `steel_db`'s `local` / `redis`.

## Crates

- `steel_db` — shared database layer.
- `steel_core` — shared core layer.
- `steel_formats` — **the formats themselves**: what each declares (collections, columns,
  stages, schemas) and what each computes (results, start lists, standings). No HTTP, no
  storage: a format is handed the documents it declared and the cards that were read, and
  returns JSON. Replaced the Rhai plugin system (`docs/DROPPING_RHAI.md`).
- `steel_event` — one event.
- `steel_online` — events in the cloud. **Redis, always**, with **RedisJSON**: every value is
  a JSON document and `steel_db` speaks `JSON.GET`/`JSON.SET`. Redis 8's official image
  carries the module; a distribution's `redis-server` package does not, and the failure is an
  unknown-command error on the first write rather than at startup. There is no `local`
  feature: a deployment built on redb comes up on a file no other replica can see.
- `steel_app` — one event, locally or in the cloud. **Test through its own webview**, never
  by opening `http://localhost:1421` in a browser — that is the venue surface, a different
  one. `docs/TESTING_THE_APP.md`.
- `steel_si`, `steel_ui` — SPORTident transports, and the frontend.

**There is no single-race format.** `multiday` runs one round or five: `single_race` and
`mass_start` are its schemas alongside `stage_race` and `two_round`, and a single race is a
series with one round in it. The separate `orienteering` format was deleted in 0.4.11 — it was
a second implementation of entries, courses, a draw, a finish and a results table, and the two
had already drifted (the start box, the entry-list import, the card-read screens). Anything
that reads like "the single race does X" belongs to a schema now, not to a format.

## Rules that bind code in more than one crate

**Every event-scoped tracked write takes an `Actor`** — `Actor::user(uid)`,
`Actor::from_claims(&claims)` or `Actor::system()`. A required argument, not ambient state,
so a new write on an event, its readouts or its plugin data must pass one.

**Gate on a capability, never on a signal.** `can.administerTheMachine()`, not
`insideTauri()`. `scripts/check-environments.mjs` asserts every capability in all four
environments and refuses a new one that does not say what it means everywhere.

**A host feature that only makes sense for one format is declared by that format** — an
optional entry on `FormatDefinition` (`steel_ui/src/formats/index.ts`) that the format's
folder fills in, rendered by the host without asking which format it is. Worked example:
`hiredCards`, filled in by `formats/multiday/index.tsx`. Never gate on a server manifest flag that happens
to be true for one format today.

**One HTTPS client.** `steel_event/src/http_client.rs`, with compiled-in roots. A test fails
the build if anything else constructs a client — on Android the platform verifier panics.

## The event shell (`steel_ui`)

While an event is open the application's bar *is* that event's bar (`EventBar`): its name,
its badges, the station, one way out, and none of the general navigation. Leaving is
confirmed — nothing is unsaved, but an event is a context and dropping out of it at the
finish tent means finding the way back through a list.

Navigation is one list in two shapes: `EventNav` as a rail from `lg` up, and the same
component in `layout="list"` inside a **drawer** behind the bar's menu on a phone. There was
a bottom tab bar as well (`EventTabs`, deleted in 0.4.12) carrying the overview and the
format's first stages with the rest behind "All sections" — two navigations for one set of
destinations, and the bar could never hold more than a handful, so the sections a race needs
late in the day were always the ones behind the overflow.
`StationPill` puts the reader's state in the bar on every screen — grey for none, green for
listening, pulsing when a card was just read — and one tap opens the station.

**Several races may be open at once** on the desktop app (`EventWindowButton`, or
right-clicking a row in the events list). The safeguard is that **every window says which
race and which page it is showing, in its title** — `steel_ui/src/lib/windowTitle.ts`
mirrors `<title>` onto the native window. Android has no second window and gets the tab bar.

## Signing in

`steel_ui/src/auth/surface.ts` names four surfaces, and they are not one flow with four
skins: what differs is whether a browser can be reached at all, and whether Firebase will
accept the origin.

| Surface | Where | How |
|---|---|---|
| `cloud` | a browser on the deployment's domain | ordinary popup |
| `venue` | a browser pointed at a steel_app across the network | passphrase or pairing; Google is **not offered**, because `192.168.1.9` is not a domain anybody can authorise (`localhost` excepted) |
| `desktop` | the app's window | the default browser at the deployment's `/desktop-sign-in`, back over loopback |
| `android` | the APK | the platform's account picker, browser behind it |

`scripts/check-auth-surface.mjs` guards the table.

**Google sign-in happens outside the webview, because RFC 8252 and Google require it.** Desktop:
`auth/googleDesktop.ts` opens the default browser at the deployment's `/desktop-sign-in`, which
signs in with Google's popup in an in-memory Firebase instance of its own and redirects to
`http://localhost:1421/auth/desktop-callback` with the ID token in the fragment (to loopback
only); that page posts it to the machine (`google_handoff.rs`, desktop slot, loopback-only,
single-use, `state`-checked). Needs no deployment chosen on the machine — production signs it
in when none is. Android: `auth/googleNative.ts` uses Credential Manager through
`tauri-plugin-google-auth`, with `auth/googleLoopback.ts` behind it for a phone with no Play
Services — PKCE to `/auth/callback`, the code exchanged by the deployment (`google_oauth.rs`),
which holds the client **secret**. All end in `signInWithCredential`. **Apple** (`auth/apple.ts`)
takes the same routes — popup on the web, the deployment's page for both apps — but carries a
Firebase custom token back, minted for a sign-in at most five minutes old (`handoff_token.rs`),
because Apple's ID token cannot be replayed.

Two mistakes that each cost a working sign-in, and one that cost it on Windows —
`docs/HISTORY.md`, *Signing in*.

**Pairing, for where Google will not go** (`steel_event/src/pairing.rs`). A device sends the
hash of a secret it just made and shows a short code; somebody signs in on an ordinary
browser at the deployment's domain and types that code; the device presents the secret and
receives a Firebase **custom token**, which it exchanges for an ordinary session. Nothing
downstream knows a pairing happened — no second identity system, no route accepting two
kinds of token. The code ties the account to *this* device; the secret, which never leaves
it, is what makes a short code safe. Residual risk is somebody being talked into typing a
code that is not theirs, so the approval page names the device, approving is a separate
press, and a URL may prefill the code but never approve it.

**Venue stays passphrase-first.** Pairing needs the internet, and the venue surface exists
because it might not be there; a Firebase session needs the network about hourly to refresh,
so a helper paired at nine is signed out at ten when the uplink drops. The passphrase has
neither property.

## The service-account key

`FIREBASE_SERVICE_ACCOUNT` (`custom_token.rs`) is the first secret in steel that can *mint*
an identity rather than verify one: it can make a session for any account in the project. So
it is mounted by **steel_online only**, and by mounting rather than by a check — a venue
machine carrying it would be that key in a car boot. No key means no routes, and both
surfaces say so and fall back to email. The cloud's address reaches clients through
`/api/version` (`cloud`), because a relative request from the APK goes to its own bundle and
one from a venue browser goes to the venue machine.

The same key makes accounts (`firebase_accounts.rs`). `POST {SUPER_ADMIN_ACCOUNTS_PATH}` —
administrators only, mounted in the same branch as pairing so the two cannot get out of step
— creates one email-and-password account for the person who has to time Saturday's race, has
no account, and cannot use Google because the club laptop signs in as the club. Ordinary from
the moment it exists. Deliberately **one at a time and nothing else**: no listing,
resetting or bulk import, because Firebase's console does all of those and each would widen
what reaching an administrator's session is worth. The one deletion is a person's own
(`account_deletion.rs`, `DELETE /api/me/account`, public page `/delete-account`, both stores
require it): refused while they are the only owner of a race or club or the last
administrator, and steel's records go before Firebase's so a failure can be retried.

## Who administers the deployment

Two halves, kept apart because only one is safe to change at runtime
(`super_admin.rs`, `admin_grants.rs`).

`STEEL_SUPER_ADMIN_UIDS` / `_EMAILS` are read once at start-up and are the **floor**: the
application cannot remove one, and the page says "from configuration" rather than offering a
button the next restart would undo. On top of that an administrator may promote or demote
from `super-admin/users` (`PUT {SUPER_ADMIN_USER_ADMIN_PATH}`, confirmed in the UI).

A grant may **not** remove the last administrator (with none left the only way back is an
environment variable and a restart, which on somebody else's deployment is a support
ticket), remove a configured one, or promote a uid steel has never seen. Stepping down while
somebody else remains is allowed.

Grants live in the database and are mirrored into `SuperAdmins` behind an `Arc<RwLock<_>>`,
so every clone sees a change at once and the check in `access.rs` — which runs on every event
and organisation request — stays synchronous rather than becoming a database read. Cost: a
**15-second window** (`admin_grants::REFRESH`) before another replica notices. The replica
that made the change applies it immediately.

## Replacing a machine's own copy

`docs/AUTO_UPDATE.md`. The desktop window fetches a signed NSIS installer from a public blob,
verifies it against a minisign key compiled into the build, and restarts into it. **Two
orderings are the whole of the correctness and both fail silently**: Authenticode before
minisign, and the installer uploaded before the manifest that names it.

Two channels, `stable` and `alpha`, are two prefixes on one container; an alpha's version
carries the **run number before the commit**, so semver orders two alphas by when they were
built. The install is withheld while `GET /api/machine/races` says this machine is mastering
something: the lease survives a restart, the station, the queue and the window do not.

**Android has no updater of its own** (since 0.8.48): Google Play updates it, and a Play app may
not replace itself any other way; the banner asks Play through its in-app updates. Every deploy also sends an App Bundle to Play's internal
testing track, signed with the APK's key, which Play holds as the app signing key and which
therefore must never change. `docs/GOOGLE_PLAY.md`.

## House style for comments and docs

One fact, one home. Long-form explanation lives in `docs/`; a module header says what the
module is and points at the doc rather than restating it; a `///` earns its place by saying
something the signature does not. Incident narrative goes to `docs/HISTORY.md`, not into the
file it happened in. `npm run check:docs` enforces the header budgets and the
always-loaded ceiling.
