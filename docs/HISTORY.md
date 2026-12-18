# Incidents, and the rules they left behind

Everything here already happened. It is kept out of `CLAUDE.md` and out of the code on
purpose: a rule is what you need while working, and the story behind it is what you need
only when you are about to argue with the rule. Each entry is *why a rule exists*, so the
rule itself can stay one line where it is enforced.

Nothing in this file is loaded automatically. Read an entry when a rule looks arbitrary,
or before removing one.

---

## Frontend environments

**A Tauri check is not a desktop check.** Twice a bare `"__TAURI_INTERNALS__" in window`
was written to mean "the desktop app". It is true on Android. Once it would have shown a
phone the machine-administration cards for a machine that does not exist; once it would
have offered a phone the card-writing button, invoking a command registered for every
target with no station behind it. → *Gate on a capability, never on a signal.*

**A rule spread over eight copies is right in seven.** Before `lib/environment.ts` there
were seven separate copies of the Tauri test across `auth/`, `lib/` and `api/`. An eighth
appeared in new code within a day of the consolidation, carrying the Android bug above. →
*One module owns the question.*

**The APK reported ONLINE for every release up to 0.3.11.** `rustls-platform-verifier`
cannot answer on Android without a JNI context, and the first HTTPS request — Firebase's
signing keys — happened in the task that goes on to open the database and bind 1421. The
task died there. The phone advertised itself over mDNS, logged a clean start, and served
nothing, so the frontend correctly concluded there was no machine. Three documents then
explained the resulting behaviour as a design ("the APK has no server, no database, no
lease"); every observation was right and the conclusion was wrong. → *`http_client.rs` is
the only place that may build an HTTPS client, with compiled-in roots, enforced by a test
that reads the sources. And: `adb logcat` before a paragraph about why something was never
meant to work.*

**It reported ONLINE again up to 0.4.0, for a different cause with the same shape.** A
release APK carries `android:usesCleartextTraffic="false"` from Tauri's Gradle template,
so the webview was refused every plain-HTTP request — including the one to
`http://localhost:1421` inside its own process. `ensureServedOrigin()` polled for ten
seconds against a wall, and the page marker could never arrive. `cargo tauri android dev`
builds debug, where the flag is true, so every hand-test tested the one configuration that
worked. Somebody with a station plugged in was told *this browser cannot talk to a
station* — Web Serial, on an Android webview, which has none. → *`build-android.yml`
patches the manifest, and an APP bundle in a Tauri bridge on a phone is APP_MOBILE by
construction, served or not.* The cost of that second half is deliberate: a phone whose
server is genuinely dead now shows failing machine screens instead of degrading into a
working cloud client, because that quiet degradation is what hid both bugs.

**Excluding Android twice, in two ways.** `canOpenWindows()` tested the Tauri bridge and
then excluded Android by user agent — a second place that knew Android was special, kept
in step with the first by hand. → *It delegates to `can.openWindows()`, which names APP
alone.* The user agent came back once, in `onAPhone()`, but as the *definition* of
APP_MOBILE rather than as a second exclusion beside it.

**Offering the app to the app.** `DownloadApp` hid itself when a machine had served the
page — right for the window and the venue phone, wrong for the APK, where at the time no
machine had served anything, so it offered an installer for itself. → *"Inside an
application" is wider than "served by a machine": `can.offerTheApp()`.*

**Adding a build broke three jobs that never serve it.** The second `rust-embed` folder
had to exist in the Rust CI job, the Windows build and the Android build. The frontend job
was green throughout — it builds the bundles for real — so the failure named a path
nothing in the failing job had any reason to create.

**Two builds, one output directory.** Giving APP_HTTP its own `outDir` is the obvious
thing and is quietly broken: Start prerenders the shell from a preview server rooted at the
default output, so the APP_HTTP shell came out listing the *other* build's asset names.
Every module 404'd into `index.html`, the browser refused them on MIME, and the venue phone
got a blank page with a header on it — while both bundles existed and genuinely differed.
And `build` after `build:spa` leaves `dist/client` without the shell steel_app embeds,
announcing nothing. → *`check:environments` resolves every module a shell asks for against
its own bundle, and reports "APP emitted a shell".*

**An administrator is not the same as a place to administer.** A steel_app showing the
deployment's admin screens would answer from a fragment: "all events" meaning the ones that
laptop had joined. → *`can.administerTheDeployment()` is the second half of
`me.super_admin`, and the routes are unmounted on venue machines so the interface is not
the only thing enforcing it.*

**A capability can be right and its gate still wrong.** `useLocalOperator` asks the machine
*by trying a request* rather than testing the marker, because the marker is absent in the
window's first second. → *Where a capability can be tested directly, test it.*

## Signing in

**One boolean answered for four situations.** Every version before `auth/surface.ts` asked
"are we in a webview?" and branched two ways. The desktop app ended up on a branch that
could not work from the address it had moved itself to, silently. → *`surfaceKind()` names
four surfaces and `check-auth-surface.mjs` is the table that cannot be collapsed back.*

**Google sign-in was out on Windows and nobody could see why.** Two Rust-side settings,
both failing silently: a webview opens no popup unless the application permits it
(`on_new_window` in `open_main_window`, and the window must be built in `setup` because
that permission can only be given at build time), and the window moves itself onto
`http://localhost:1421` because Firebase will not authorise `tauri.localhost` — which makes
the page *remote* in Tauri's terms, so `capabilities/default.json` must name that origin
under `remote.urls` or the app is served its own frontend and then refused every command it
sends. The sign-in window was never created and the page waited five minutes for it.

**Two ways to lose a working sign-in on Android.** A cancel is not a fallback — somebody who
dismissed the account sheet has answered, and opening a browser at them next is the
application arguing. And `openExternally` must never fall back to `window.open` inside the
app: an Android webview has no second window, so it navigates *the app*, replacing the page
that was waiting for the sign-in to come back.

**Both app surfaces once held that Google could not work on Android at all**, and this
repository's own documentation said so. RFC 8252 is the actual rule: a native application
signs in through the system browser, never an embedded webview. The desktop popup worked
only because Firebase had been persuaded to authorise `localhost`.

**Any web page could be the venue machine's operator (0.4 to 0.7.3).** The operator identity,
the Google handoff and the venue pass all trusted a request for coming from loopback, and a
browser on the laptop is on loopback whatever page it shows. With `CorsLayer::permissive()` a
page from anywhere could call `http://127.0.0.1:1421/api/…` with no credential and read the
answer, as the race's owner; DNS rebinding did the same without even needing CORS. Found in the
security review of the API keys. → *`local_operator::guard`: a loopback request must name this
machine by a local name and, if a browser sent it, come from a local page. The MCP endpoint
refuses any `Origin` at all.*

**Using an API key erased its owner's email.** `/api/me` records the caller's profile from
their claims, and a key's claims carry no email by design. One call through a key wrote the
profile back without its address — which is what invitations and administrators-by-email are
matched on. → *`UserStore::record` leaves the profile alone for a key.*

## Updating a machine in place

**Two orderings, both silent when wrong.** The Authenticode signature must go on *before*
the minisign one — the bundler writes a `.sig` over pre-jsign bytes, so a manifest carrying
it describes a file that no longer exists. And the installer must be uploaded before the
manifest that names it.

## Race-day sync

**The queue works, which is what makes it dangerous.** A change submitted from the cloud
while an app holds the race is accepted and applied later, and the submitter is told
nothing — so a change *appears* to have been made when it is only waiting. → *State 2 was
frozen from 0.3.14 and reopened at 0.5.0 on the condition that the submitter sees the receipt:
`BORROWING_MASTER.md`. The machinery stayed throughout, because it is also what makes the
closed state's refusal correct.*

**A loan that lapsed in the forest.** A borrow lasted ninety seconds past its last heartbeat,
sized for a dead laptop. A laptop with no signal is not dead, it is the race the loan exists
for: ninety seconds into a forest the cloud took the race back and applied whatever was queued
there, while the laptop's own copy of the lease — dated from the same answer — lapsed too, so
it went on taking card reads without logging them, and nothing it wrote that day would ever
have been pushed. Found by walking the day through, before any club ran one. → *0.5.16: a
borrow lasts a day (`BORROW_TTL_SECONDS`); a machine silent for five minutes may be taken over
by a manager, which is what the lapse had quietly been for; and the card shows when the machine
was last heard from instead of a lapse countdown.*

**Signed out of your own race.** The same walk-through, an hour later: the operator at the
finish signed in with Google, the token lapsed, renewing it needs the internet, and every
request from the window to its own server was refused — strict expiry had been "by design for
now" since before a cloud race could be run offline at all. → *0.5.17: a venue machine takes
a lapsed account token from its own keyboard for three days.*

**A stranger to its own claim.** The lease names an instance, and the comment on the id said
steel_app sets `STEEL_INSTANCE_ID` so a restart resumes the race. Nothing set it: every start
of the app was a new machine, so a finish laptop restarted mid-race followed a ghost of
itself. → *0.5.19: a venue machine keeps its id in its own database.*

**Signed out by the cloud's member list.** 0.5.13 made the borrower take the cloud's members
every minute, so a helper given a role at home could work at the venue. The members a venue
machine signs in itself — helpers on the race's phrase — exist nowhere else, and the copy
replaced them: a helper had a minute's work before every request was refused. Found walking
the day through, before a club met it. → *0.5.24: those members are kept across the copy.*

**Start ticks lost to a cloud that answered 502.** The 600-runner race under a slowed uplink
(2026-12-06) lost 31 start ticks while the test system's cloud was restarting, and none while the
tent itself was offline for ten minutes. Reproduced on the Chrome start desk with every `/api`
answer turned into a 502 for two forty-second spells: 53 of 579 ticks gone, each with a
"try again" the runner had already walked past. The write was never the problem — the queue and
the outbox keep a change until a server takes it — but the tick first asks again for the start
checks, the entries and the start list, and a read that failed threw before the write began. →
*`useStartData`'s `list` decides on the last answer it holds when the server does not answer;
and a write straight to the cloud — nobody running the race on a machine — that meets the same
goes into the queue and the outbox instead (13 of 120 lost before, none after).*

**A race taken onto a phone, and in no list on it.** `join` wrote the race straight into the
store, past the events index the list pages by: the race opened by its address and the start
desk worked, but "On this machine" never showed it, for its own operator either. The cloud's
members and grants, and the venue's sign-ins, were written past it the same way. →
*`EventStore::put` stores and indexes; `three_machines` asserts a joined race is listed.*

## Formats

**Rhai's door nobody walked through.** A format could be installed without a release, which
nobody but us ever did, and the toll was paid on every call: 94 seconds and 3,793 documents
across the boundary to draw one results page. → *Formats are Rust; see `DROPPING_RHAI.md`.*

**Gating a host feature on a server manifest flag.** Tempting because the flag happens to be
true for exactly one format today. Its meaning drifts the moment a second format sets it,
and it puts one format's vocabulary — rounds, penalties for a control that is not a
mispunch — into a component shared by all of them. → *A feature that belongs to one format
is declared by that format, as an optional entry on `FormatDefinition`.*

**Three screens for one results table.** The individual format had a board, a "Stage times"
page and an "Overall" page; the last two were the same numbers again with an input in every
row. Two screens showing one thing are two screens that can disagree about it, and a results
table you can type into reads as a form rather than as a result. → *One `results` screen,
0.4.25 — a round of it or the standings, chosen on the page.*

Deleted with them, and not replaced: typing a time for a round run somewhere else, marking a
row mispunch or not-taking-part by hand, handing such a row back to the card, and *drop
worst* on the standings. The `stage_results` collection and its rule are untouched — a stored
document still beats the cards — so a round run elsewhere still arrives through **Import and
export**. What is gone is the by-hand path, which is the one nobody was using.

`public` on a `StageSpec` is the trap here: it reads as "this page is published" and is
actually what the public results page tests before it offers an event at all. It sat on the
two screens that went. → *It moved to the board it describes.*

## Two races on one machine

**Refusing did not work.** Two races side by side look identical and a punch typed into the
wrong one is found hours later, so second windows were refused — which did not stop anybody
running two races from one machine, it sent them to a second copy of the application, which
the database will not allow. → *Every window says which race and which page it shows, in
its title (`windowTitle.ts`). The weaker guarantee, chosen knowingly.*

## Accounts

**A created account was invisible until its owner signed in.** The user list is tokens steel
has *seen*, not a view of Firebase, so creating an account looked like it had quietly
failed. → *`UserStore::record_created` writes it at creation with `never_signed_in`, which
counts as a difference in `differs_from` — otherwise the first real sign-in is skipped by
the nothing-changed short-circuit and the row claims "not signed in" for ever.*

## The cloud's Redis connection

**One production copy lost Redis mid-race and never got it back** (2026-12-04, 15:20, the Gál
Gépszer Kupa that evening). Redis was running; the network between that copy and Redis cut its
one connection — Redis never saw the client go — and a plain multiplexed connection is opened
once: every database request on that copy answered "broken pipe" until the process was
restarted, about one request in three across the three copies. `/api/version` touches no
database, so the site looked up from outside. → *Every connection to Redis is
`steel_db::redis_reconnecting`: a `ConnectionManager` that reopens on the next request after a
drop, with TCP keepalive and `TCP_USER_TIMEOUT` so a connection the network stopped carrying
fails within a minute instead of hanging. The relay's publisher too, which would otherwise
have stopped telling the other copies about changes, silently.*

## A machine's cloud session

**A laptop's sync loop was refused by the cloud for 6–23 minutes every hour** (Gál Gépszer Kupa,
2026-12-04, found afterwards in the race's journal: 442 refused `GET …/master`, hourly from
18:18). The window hands its ID token and the refresh token behind it to the app; the app mints
its own ID tokens from the refresh token before each expires. But the window's half-hourly
renewal sends the ID token alone, and `set_cloud_token` cleared the refresh token whenever one was
held — so half an hour after signing in the machine could no longer sign itself in, and ran on
the window's hourly token until the window's next renewal. → *`CloudCredential::hand_down`: a
renewal keeps the session; only a sign-out (both absent) drops it. Tested.*

## The document every page boots from

**Every page but the front one was rendered twice** (found in the Gál Gépszer Kupa's journal,
2026-12-04: React error #418 on first load, in the browser and in the app). Each address with no
page of its own was served the front page's prerendered document: its `<main>` held the front
page's content while the first client pass leaves it empty, and its bar marked the logo's link as
the current page while the client marked the page actually open. React threw the document away
and rendered it again. → *The cloud build also emits `_shell.html` (rendered with
`router.isShell()`, which puts nothing in `<main>`), steel_online serves it for any address
without a page of its own, content is rendered on the first pass only in the cloud build's
prerendered pages, and the bar's links say which page is current only after hydration
(`BarLink`).*

## Dropping Rhai, in six stages

All six are done; `DROPPING_RHAI.md` is what the result is. The order was: `steel_formats` with
the trait and mikrosprint only, both systems side by side → mikrosprint's screens native →
**measure** → the other four (qualfinal, relay, multiday, orienteering last, being the largest)
→ delete the engine, registry, bundles, kit, zips, trust and fetch machinery → optimise.

**The measurement stage is the one worth keeping.** A straight translation of the script gave
1.7 s a round and 3.0 s for the overall in a debug build — thirty times better than Rhai's 94
seconds and still not the answer, because the shape that made it slow was never the language.
Every competitor was matched against every card read (four million string comparisons in any
language) and the course was rebuilt from scratch for each of two thousand runners. Three
`HashMap`s built once per call — reads by card number, entries by id, course by class — gave
52 ms in release, 183 ms in debug, on a 5,540-document race. Roughly eighteen hundred times.
The part that matters: the same nested loop inside Rhai was invisible under the cost of
converting the whole event to script values twice.
`steel_formats/tests/public_view_is_fast.rs` is the acceptance test.

**The Windows build was a bare `.exe`** — copy it to a laptop, double-click, nothing installed —
which `tauri-plugin-updater` cannot update. Hence the NSIS installer, published beside the bare
executable rather than instead of it.

## Formats

**A start box at the head of a mikrosprint's control list.** The module copied
orienteering's convention and not its use, and so dropped the first entry of every course and
never looked at it. A class whose final was `41 40 48 46 47` was scored against `40 48 46 47`,
and a card that never went near 41 came back **OK** — the missing control was not merely
unreported, it was not on the course at all. Nothing said so on any screen, the class list
counted five controls, and in a punishment final the fastest wrong run then wins. → *Every code
in a mikrosprint class list is a control to punch; the run is timed from the card's own `START`.*

**A repeated punch at the same post cost a mispunch in the qualification and thirty seconds in
the final**, until it was written down: a box that did not beep and a card held on for a second
go is a runner who never left. → *An extra punch in a row at the control just taken is free.*

## The frontend's API client

**A 200 with the page in it.** Every way this frontend is served resolves an unknown path to
`index.html`, so an API call reaching a server with no API does not fail. On a phone,
`/api/events/public` returned nine thousand characters of HTML, the events list was handed a
*string* where it expected an array, and `for (const event of events)` iterated it one
character at a time — nine thousand empty races under "Finished", none of which existed. The
same reply made `/api/me` an object with no `uid`, so the app did not recognise itself and
showed the web landing page instead of the races on the machine. → *`refuseTheShell` in
`api/client.ts`, one interceptor rather than a guard per call site.*

**A signed-in person answered 401 on their first request.** Firebase's `currentUser` is null
until the session has been read back out of IndexedDB, and every event page fetches during
hydration through the router's optimistic loader. → *`authRestored()` is awaited before the
token is read; it has already resolved for every request after the first.*

## Archiving

**Two replicas archived one race at once, and the archive file went with the one that stood
down** (2026-12-07, 0.10.0, the first hour in production). The storage setting started a new
revision, its two copies started within half a second, and each swept: both froze, copied and
wrote the Salgó Kupa 2026 to `{id}/{second}.jsonl.gz` — one name, since it carried the time to
the second. The first marked the race archived and deleted its keys; the second found the mark,
dropped "its" copy as designed, and deleted the file they shared. Results answered 500 until the
file came back out of blob soft delete. The race-level guard had assumed the copies had different
names. → *Every file name ends in a random suffix; archiving a race, like restoring one, holds its
lock (`archive::locked`), so the second replica waits and finds it archived; taking in races
deleted before the bin runs once, under a lock of its own.*

**A race archived in production could not be brought back** (2026-12-08). Its organiser opened
the Salgó Kupa 2026 and got "race not found": putting its keys back was a `MULTI` per 500 keys, and
those keys span a namespace's hash slot each — which a clustered Redis refuses (`CROSSSLOT`),
whole. The dev stack's Redis is not clustered, so every test passed. Archiving itself worked: it
reads and deletes without a transaction. → *`import_raw` and `delete_keys` are pipelined, a key
per command, no transaction — the restore holds the race's lock and is repeated whole if it
fails; `test_redis_cluster_archive_round_trip` runs against a cluster-mode Redis (it fails on the
old code); and a return that fails answers the race as archived rather than not at all.*

## The event rail and the bar

The rail beside a race's pages was sticky in a page that scrolled as a whole, and scrolled itself
so its foot could be reached on a small laptop. On a short page scrolled to its end the footer
took the foot of the screen and pushed the rail up under the bar (December 2026). Patches piled
up — a height clamped by the footer, a minimum height — until the layout itself changed: from `lg`
up a race's pages are one screen tall, the rail and the content are two columns under the bar
that each scroll by themselves, and the footer is drawn at the end of the content column
(`FooterSlot`). A sticky toolbar inside a page keeps `--bar-offset` clear: the bar's height where
the window scrolls, nothing inside the content column.

**The rail drawn over the bar, the devtools drawer and their button was not ours.** A browser
extension injected `z-index: 200` on `nav` elements. The rail is the one `nav` that is a flex
item, where an unpositioned z-index applies, so it alone rose above everything. Compositing
layers were added and removed chasing it as a Chrome bug, and an earlier "fix" (z-10 and
`isolate` on the rail, November) was very likely the same extension. What found it: the rail's
computed z-index read 200 in the affected browser with no rule in any page stylesheet setting it.
**When a layering bug reproduces in one browser only, read the element's computed z-index there
first, and try a window without extensions.**
