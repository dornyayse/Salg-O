# Testing steel_app: through the window, not through its server

**The rule: the desktop application is driven through its own webview**, not by pointing a
browser at `http://localhost:1421`.

That page is real and it is tested, but it is a *different surface*: steel_app is a web server
as well as a window, and a browser on `:1421` is the **venue** surface — the phone at the start,
the laptop at registration. Everything that only exists inside the window is absent from it:

- `invoke()` — `greet`, `set_cloud_token`; there is no Tauri IPC in an ordinary tab.
- The `on_new_window` handler that allows the sign-in popup and refuses everything else
  (`open_main_window`) — the thing that took Google sign-in out on Windows.
- `auth/appOrigin.ts` moving the window onto `http://localhost:1421`, and `auth/surface.ts`
  answering **desktop** rather than **venue** — two different sign-in flows.
- The browser SPORTident station, *deliberately suppressed* inside Tauri so it does not fight the
  app's own reader for the port. Enabled in a tab; must not be in the window.

A test that runs in a tab and passes says nothing about any of those, and that failure arrives as
a helper standing at a laptop on a Saturday morning unable to sign in.

## Running it

**This recipe is ONLINE, not APP** — useful for frontend work, wrong for anything gated on the
desktop. The window loads `devUrl` (vite on `:5174`), and a page vite served carries no
`__STEEL_APP__` marker, so `environment()` answers ONLINE and the machine's own cards, the second
window, writing to a card and the slip printer all quietly disappear. It looks like the feature
you are working on is broken.

```bash
cd steel_ui && STEEL_API_TARGET=http://127.0.0.1:1421 npm run dev   # /api defaults to :8080, which is the cloud
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222 \
STEEL_APP_ADDR=127.0.0.1:1421 RUST_LOG=info ./target/debug/steel_app.exe
```

For the **APP** surface, build the bundles and let the app serve them:

```bash
npm --prefix steel_ui run build:app        # both SPA bundles; rust-embed reads them off disk
cargo build -p steel_app --features custom-protocol
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223 \
STEEL_APP_ADDR=127.0.0.1:1421 RUST_LOG=info \
./target/debug/steel_app.exe --cloud https://steel.meshons.hu
```

`custom-protocol` is what stops Tauri reaching for `devUrl`; the window then loads the embedded
bundle and `appOrigin.ts` moves it onto the app's own server, which injects the marker. The cost
is hot reload — re-run `build:app` to see a frontend change.

`STEEL_APP_ADDR` is loopback on purpose: `0.0.0.0` is what a race wants and a firewall prompt is
what a development machine gets for it. `cargo tauri dev` does the dev recipe in one command and
is not required by anything here.

**Do not check the surface with `typeof __STEEL_ENV__` in the console.** Vite *inlines* it at
build time, so the global does not exist at runtime and the check says "undefined" in a perfectly
good APP window. Ask the window something a capability decides:

| Look for | Present in | Absent in |
|---|---|---|
| "Copies on this machine", "Timing station" on the event's settings | APP, APP_HTTP | ONLINE |
| The second-window button in the event bar | APP | everything else |
| "Local network" in the menu | APP, APP_HTTP, APP_MOBILE | ONLINE |

Two notes on ports. `9222` is also what `scripts/android-device.sh inspect` forwards a *phone's*
webview onto — with that forward up, WebView2 cannot bind it and CDP silently gets you the phone
or nothing (`adb forward --remove tcp:9222`). And a second copy of the app cannot have `:1421`,
so pass `--db` and a different `STEEL_APP_ADDR`.

## Driving it: attach over CDP

WebView2 is Chromium and accepts Chromium's remote-debugging flag, which is the whole trick.
`http://127.0.0.1:9222/json` lists exactly one page target, and it is the window — Tauri's IPC
present, the capability rules applying, the surface resolving to desktop.

- Playwright: `chromium.connectOverCDP("http://127.0.0.1:9222")`, then take the existing context
  and its **first page** — a new page in that browser is not the app's window.
- Playwright MCP: `npx @playwright/mcp@latest --cdp-endpoint http://127.0.0.1:9222`.

The port is a debugger with no authentication: development-only, never something a shipped build
sets. And an empty `/json` list is a failure to *start*, not to attach — `create: false` in
`tauri.conf.json` means the window is built in `setup`, so a run that never reaches `setup` has no
target at all.

**`tauri-driver`** (Tauri's WebDriver shim; on Windows it wraps `msedgedriver`, which must match
the installed WebView2 runtime) *launches* the application per session rather than attaching,
which is what an unattended suite wants — see below.

## Automated runs: `apptest/`

Smoke and sign-in tests of both apps as built, each through its own webview. `npm install` in
`apptest/` first.
They are also the app half of the **stable gate** (`.github/workflows/stable-gate.yml`), which
runs them in the `steel-ci-apptest` image against the test system; `STEEL_TEST_DEVICE` picks the
emulator when several are on `adb`. See [AUTO_UPDATE.md](AUTO_UPDATE.md), *Channels*.

**Sign-in** uses the real Firebase project and a test account, email and password, read from
`STEEL_TEST_EMAIL`/`STEEL_TEST_PASSWORD` or the `KEY=value` file at `STEEL_TEST_SECRETS`
(default `/fast/apptest/secrets.env`, never committed); without one those tests are skipped. A
pass means the window holds a Firebase session and that the machine's own server and the cloud
both take its token as the same uid. Google's own page cannot be driven by a test, so the
desktop's Google test stops there: it checks what the app hands the system browser (a stand-in
`xdg-open` records it) and that a hand-off carrying another window's `state` is refused. On
Android, Google is the platform's account picker and is not tested.

**Linux desktop** — `npm run test:desktop`. WebdriverIO through `tauri-driver`, which wraps
WebKitGTK's `WebKitWebDriver` (Debian: `webkit2gtk-driver`; `cargo install tauri-driver`).
Playwright cannot drive WebKitGTK. Each run launches the app on a fresh database, on `$DISPLAY`
(default `:99`, an Xvfb), inside `dbus-run-session`. Two things that otherwise hang the session
instead of failing it: WebdriverIO 9 asks for WebDriver BiDi unless told
`wdio:enforceWebDriverClassic`, and a copy of the app already holding `:1421` must be stopped
first. `STEEL_APP_BINARY` and `STEEL_TEST_CLOUD` override the binary and the `--cloud` it is given.
**Every card family** (`desktop/card-families.test.mjs`, `android/card-families.spec.ts`): on a
race of the machine's own shaped like a Mátrix one (free start, cards not tied), the demo
station invents a card as each family a station reads (SI5 to SIAC, its settings' card type), the
page reads it from that family's memory layout, the desk assigns it through the dialog, and the
stored read must hold the course, survive being read again, and keep what a wrong run got wrong.
`STEEL_TEST_APP_LOG` keeps the desktop app's log.

The tray test (`desktop/tray.test.mjs`, needs `wmctrl`) claims a demo race for a fixed
`STEEL_INSTANCE_ID` and closes the window through the window manager; an Xvfb has no tray, so
the icon and its menu are left to a real desktop.

**Android** — `npm run test:android`, with an emulator or a phone on `adb` and the APK installed.
Playwright's `_android` attaches to the webview over adb; touch goes in through CDP's
`Input.dispatchTouchEvent`. The APK has to be a debug build made for it:

```bash
cd steel_app && cargo tauri android init && cp -r icons/android/* gen/android/app/src/main/res/
CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=false \
cargo tauri android build --debug --apk --target x86_64 --features tauri/devtools \
  --config '{"build":{"beforeBuildCommand":""}}'
```

Debug assertions off because `rust-embed` in a debug build reads the frontend **off the build
machine's disk at run time** — on a phone that page is "steel_ui not built". `tauri/devtools`
keeps the webview inspectable once they are off. An x86_64 emulator needs `/dev/kvm`; Android
14's stock image carries WebView 113, older than any phone in use, so a layout difference there
is not yet a bug.

## Slowing the uplink down

A browser's developer tools throttle a page; nothing throttles what the **machine** sends — the
race's sync, the WebSocket, sign-in refreshes — so the app carries its own, for testing only
(`steel_event/src/throttle.rs`). *Local network* → *Slow the internet down (testing)*. Desktop
app and APK (`can.throttleTheNetwork`); not a venue browser, whose own tools slow only the phone.

| Setting | What it does |
|---|---|
| Round trip, jitter | half each way per chunk; jitter is random on top, order kept |
| Download, upload | paced in tenths of a second |
| Packet loss | **as TCP sees it**: the relay carries a byte stream, so a lost packet is a retransmission stall (at least 200 ms or the round trip, doubling when lost again), everything behind it waiting in line — never missing data |
| Drop-outs | about every *n* seconds (half to one and a half times, at random), lasting *m*; or **now**, by hand, for a number of seconds |
| A drop-out cuts | resets every connection; otherwise they **hang** until it passes, as with no signal, and each request runs into its own timeout |
| This network too | by default machines on the LAN are spared, decided by the address a name resolved to — so Offline is the venue that lost its uplink and kept its wifi |

Presets: Chrome's Fast 4G, Slow 4G and 3G with Chrome's figures; *Unstable mobile* (Slow 4G,
400 ms jitter, 2 % loss, 30 s drop-out every two minutes); *Weak signal* (900 ms, 250/100 kbit/s,
5 % loss, 30 s every minute); Offline; Custom.

- **Held in memory**, never saved: closing the app turns it off. A banner says so on every page
  while it is on, counts a drop-out down, and turns it all off.
- While on, every `http_client` request leaves through a relay on loopback; the WebSocket dials
  the same relay. Changing it rebuilds the shared client and reconnects the socket.
- The window's own requests to the cloud (the merged race list, organisations) are held in the
  page (`lib/throttle.ts`) — by the same figures, approximately.
- `steel_venue` takes `STEEL_THROTTLE` as JSON, for the process test
  (`three_machines`, `sync_latency_during_a_busy_finish`). `apptest/desktop/throttle.test.mjs`
  drives the card.

**What it showed** (one machine, ten-second interval, a card every half second; drop-outs
compressed to every ~10 s for 5 s so a run sees several):

| Link | home → tent p50 / p90 | tent → cloud p50 / p90 |
|---|---|---|
| none | 0.2 / 0.3 s | 0.3 / 0.3 s |
| Slow 4G | 2.0 / 2.2 s | 2.8 / 2.9 s |
| Unstable, drop-outs hang | 3.5 / 7.9 s | 4.7 / 9.3 s |
| Unstable, drop-outs cut | 9.5 / 12.8 s | 10.6 / 13.4 s |

A pass is a handful of sequential round trips, which is what Slow 4G multiplies; a drop-out that
cuts costs more than one that hangs, because the pass under way fails and starts again from the
beginning, where a hung one carries on. **A failed pass is tried again after a second**, backing
off to three (`sync.rs`, `RETRY_FIRST`, `RETRY_MOST`) — it used to wait the whole interval — and
the pass after it **catches up** (RACE_DAY_SYNC.md, *The link*). Nothing was lost or doubled in
any run.

`backlog_after_a_drop_out` (`three_machines`): cards every half second through a thirty-second
cutting drop-out on the unstable link, until the cloud holds them all. Before both: 7.8–8.7 s after
the link came back; the retry alone: about 3 s; with catching up: 0.8–0.9 s.

## What is still tested in a browser

The surfaces whose real home *is* a browser — cloud, and venue reached across the network. They
live in `steel_ui/tests/`. `scripts/check-auth-surface.mjs` is the table of which surface is
which; when a change touches sign-in, that table and the window are both part of the answer.
