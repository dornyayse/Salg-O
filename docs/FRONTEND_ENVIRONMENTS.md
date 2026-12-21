# Where the frontend is running, and how it knows

`steel_ui` is served in four places that look identical from inside a browser and are not.
This is the single description of what they are and which question to ask when you need to
branch on one. The incidents that made it necessary are in [HISTORY.md](HISTORY.md) —
read them before deciding a rule here is over-careful.

If you are about to write `if (insideTauri())` or `if (servedByApp())`, see
[Which question to ask](#which-question-to-ask) first. A capability probably already means
what you want.

## The four environments

`Environment` in [`steel_ui/src/lib/environment.ts`](../steel_ui/src/lib/environment.ts).

| | **ONLINE** | **APP** | **APP_HTTP** | **APP_MOBILE** |
|---|---|---|---|---|
| Who is looking | anybody, on the web | whoever is at the laptop | a helper on their phone | whoever holds the phone |
| What they loaded | steel_online's page | the desktop app's window | `http://192.168.1.9:1421` | the APK's window |
| What answers `/api` | the cloud | the machine's own server | that same machine | the server inside the phone |
| Tauri bridge | no | **yes** | no | **yes** |
| Served by a steel_app | no | yes | yes | yes — by itself |
| Can hold a race's lease | — | yes | yes (it is the machine's) | yes (its own) |

Two distinctions carry most of the mistakes.

**APP and APP_HTTP are the same machine**, not two installations. The desktop window and the
phone at the start are two clients of one `steel_app`, on one database. What differs is only
what the *page* can reach: the window has a Tauri bridge and the machine's hardware behind
it, the phone has neither.

**APP_MOBILE is a different machine, not a different view of one.** The APK is a peer of the
laptop — its own database, lease and copy of a race — and finds the laptop over mDNS like any
other machine. The two share nothing until one of them syncs.

### Android is a machine (since 0.3.11)

`steel_app/tauri.conf.json` runs one `beforeBuildCommand` for every Tauri target, so the
phone ships the **APP** bundle in a webview — and `steel_app`'s `setup` is not
`#[cfg(desktop)]`-gated, so the same binary opens a database, binds 1421 and serves that
page. What separates APP from APP_MOBILE is not "laptop or phone" but what is *around* the
server:

| | APP | APP_MOBILE |
|---|---|---|
| Own server, database, lease | yes | yes |
| Second window | yes | no — Android gives an app one |
| Replaces itself in place | yes | no — `tauri-plugin-updater` has no mobile build |
| Station on a cable | yes, serial or HID | yes, USB-OTG only — `steel_si`'s serial and HID transports compile out on Android, and `cp210x` over `tauri-plugin-si-usb` replaces them |
| Deployment-wide administration | no | no |

The last row is what the APK visibly *lost* when it stopped being a cloud client: `/api` is
now its own server, which holds one machine's fragment of the world and does not carry those
routes. It gained the machine's own "Settings" (the offline switch, the local network), the trade every steel_app makes.

Signing in on Android is still its own case — Google refuses a webview whatever origin it is
on, and a server behind that webview does not change it. See
[The other axis](#the-other-axis-signing-in).

## The signals, and what each one tells you

Each answers a narrower question than it looks like it does.

| Signal | Where | True in | Says |
|---|---|---|---|
| `__STEEL_ENV__` | baked by Vite | — | which **build** this is, not where it runs |
| `__TAURI_INTERNALS__` | injected by Tauri | APP, APP_MOBILE | there is a Tauri bridge |
| `__STEEL_APP__` | injected by steel_app into the page it serves | APP, APP_HTTP, APP_MOBILE | **a machine served this page** |
| `navigator.userAgent` | the browser | APP_MOBILE | the shell is a phone's |
| `navigator.serial`, `isSecureContext` | the browser | varies | this page may drive a serial port |

`__STEEL_APP__` is the only one meaning "there is a machine behind this page". The bridge
does not — it is equally true in the APK before that machine has answered. Nor does the build
constant: the APP bundle is what Android ships.

The user agent is a weak signal used for one narrow job. By the time it is read the page is
known to be inside a Tauri bridge and the only question left is which shell is around it,
for which there is no build constant because there is no separate build.

```ts
export function environment(): Environment {
  const built = builtFor();                                         // the baked constant
  if (built === "APP" && insideTauri() && onAPhone())
    return "APP_MOBILE";                                            // the APK, by construction
  if (built !== "ONLINE" && !servedByAMachine()) return "ONLINE";    // the window's first second
  if (built === "APP" && !insideTauri()) return "APP_HTTP";          // localhost in a browser
  return built;
}
```

Three corrections, all earned:

1. **An APP bundle in a Tauri bridge on a phone is APP_MOBILE, served or not.** The webview
   and the server are one process: the `.so` the activity loads is the binary that binds
   1421, so an APK cannot be somebody else's client and does not have to prove it is a
   machine. Waiting for the marker instead was unsatisfiable in a release build.
2. **An app bundle no machine served is ONLINE.** Now only the desktop window's first second,
   before [`auth/appOrigin.ts`](../steel_ui/src/auth/appOrigin.ts) moves it from
   `tauri.localhost` onto `http://localhost:1421`.
3. **An APP build with no Tauri bridge is APP_HTTP** — somebody opening `localhost:1421` in
   an ordinary browser on the machine, handed the window's bundle by the Host rule below.

It never goes the other way: an APP_HTTP build stays APP_HTTP inside a window, because it was
built without the decisions APP would make.

What this gives up, knowingly: an APK whose server really is dead shows machine screens whose
requests fail rather than quietly working as a cloud client. A screen of errors names the
machine that is not answering; a working cloud client names nothing, which is how a broken
release survived.

`ensureServedOrigin()` still runs on Android — a page on the machine's own origin talks to
`/api` without leaving it — but no longer decides what the phone *is*.

## Which build goes where

Three builds from one `--mode`; see the header of
[`steel_ui/vite.config.ts`](../steel_ui/vite.config.ts).

| Command | Mode | `__STEEL_ENV__` | Output | Served by |
|---|---|---|---|---|
| `npm run build` | default | `ONLINE` | `dist/` (SSR + client) | steel_online |
| `npm run build:spa` | `spa` | `APP` | `dist/client` | steel_app's window, **and the APK** |
| `npm run build:spa:http` | `spa-http` | `APP_HTTP` | `dist-http/client` | browsers on the venue network |

`build:app` does both SPA builds; `build:all` does all three, **in that order for a reason**:
all three write to `dist/client` and only the SPA build emits a prerendered shell, so
building ONLINE last leaves `dist/client` without the file steel_app serves and embeds, and
giving APP_HTTP its own `outDir` makes its shell list the other build's asset names.
`check:environments` catches both. The story is in [HISTORY.md](HISTORY.md).

**steel_app embeds both SPA bundles and picks per request by `Host`** — `wants_window_bundle`
in [`steel_app/src/lib.rs`](../steel_app/src/lib.rs). `localhost`, `127.0.0.1` and `::1` get
the window's bundle, anything else gets APP_HTTP. Imperfect in exactly one way (a browser on
the machine itself), which correction 3 above fixes.

**Every job that compiles `steel_app` needs both folders to exist.** `rust-embed` resolves
them at compile time, so a missing `dist-http/client` is a compile error — including in jobs
that never serve a page, and on Android, which never serves that bundle.

Production serves the **APP** bundle (`deploy.yml` runs `build:spa`, because steel_online
serves a prerendered shell and the default mode emits none). It works only because of
correction 1: the cloud injects no marker, so the page resolves to ONLINE. A wart worth
removing, not a design.

## Which question to ask

Do not re-derive these. Import from `lib/environment`.

| You want to know | Ask | Do **not** ask |
|---|---|---|
| Which environment am I | `environment()` | the raw signals |
| Is there a machine behind this page | `onAMachine()` | `insideTauri()` |
| May I show this machine's own controls | `can.administerTheMachine()` | `servedByApp()` |
| May I open a second window | `can.openWindows()` | `insideTauri()` |
| May I drive a serial port from the page | `can.useBrowserSerial()` | `!insideTauri()` |
| May I write to the card on the station | `can.writeToACard()` | `insideTauri()` |
| Should I merge the cloud's event list in | `can.seeBothEventLists()` | `servedByApp()` |
| May I sign this machine in to a race's master | `can.signThisMachineIn()` | `insideTauri()` |
| May I offer the app as a download | `can.offerTheApp()` | `!servedByApp()` |
| May I show the deployment's admin surface | `can.administerTheDeployment()` | `me.super_admin` alone |
| Is there a Tauri bridge at all | `insideTauri()` | a fresh `in window` test |
| How does one sign in here | `surfaceKind()` | anything in this file |

**Add a capability rather than a comparison.** `can` is named for what a page may *do*, so a
call site states why it is gated and a new environment is one row in one table.
`scripts/check-environments.mjs` asserts every capability in every environment and fails if
one is added to the module and not to its table.

**The marker as data, not as a gate.** Two places call `servedByApp()` directly and both are
correct, because they read a field off the result rather than testing for it: `api/client.ts`
wants the machine's origin, `components/OpenOnAnotherDevice.tsx` wants the LAN address. If
you are not reading a field, it is a gate and belongs in the table above.

**Two different things called `can`.** `can` from `@/lib/environment` is **where** the page
is — functions. `can` from `formats/context.tsx` is **what this user may do** to this event —
plain RBAC booleans. No file uses both today; alias one if you need both.

## The other axis: signing in

[`steel_ui/src/auth/surface.ts`](../steel_ui/src/auth/surface.ts) has its own four-way
`SurfaceKind`: `cloud`, `venue`, `desktop`, `android`. **Not this module, and not to be
merged with it** — it answers whether a popup can exist and whether Firebase will accept the
origin, which is why it splits Android out and why `venue` exists. Merging them would let a
change made for a sign-in bug move a feature gate. They share `insideTauri()` only.
`scripts/check-auth-surface.mjs` guards that table separately.

Rough correspondence, for orientation only: ONLINE→`cloud`, APP→`desktop`,
APP_HTTP→`venue` (`cloud` over `localhost`), APP_MOBILE→`android`.

## Checklist for changing anything here

1. Say which environments the change is for, including the ones you are not thinking about.
2. Express it as a capability in `lib/environment.ts`, not a comparison at the call site.
3. Add the row to `EXPECTED` in `scripts/check-environments.mjs`.
4. Ask what a **phone** does with it, twice: the venue one (APP_HTTP) and the APK
   (APP_MOBILE). They are different and both are easy to forget.
5. `npm run build:all && npm run check:environments`.
6. If you touched anything `rust-embed` points at, remember the jobs that compile `steel_app`
   without serving it.

## Where the pieces are

| | |
|---|---|
| Environments, signals, capabilities | `steel_ui/src/lib/environment.ts` |
| The three builds | `steel_ui/vite.config.ts`, `steel_ui/scripts/build-spa.mjs` |
| Which bundle a request gets | `wants_window_bundle` in `steel_app/src/lib.rs` |
| The page marker | `announce_self` in `steel_app/src/lib.rs`, read by `api/client.ts` |
| The window's origin move | `steel_ui/src/auth/appOrigin.ts` |
| Signing in (separate axis) | `steel_ui/src/auth/surface.ts` |
| Checks | `npm run check:environments`, `npm run check:auth-surface` |
