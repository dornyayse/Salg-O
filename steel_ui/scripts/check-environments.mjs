#!/usr/bin/env node
/**
 * Holds the three environments to what they claim to be.
 *
 * `steel_ui` is built three times — ONLINE for steel_online, APP for the desktop window,
 * APP_HTTP for a browser pointed at that machine across the venue network. Two things can
 * go wrong with that and neither is loud: a capability can be gated on the wrong
 * environment, and the builds can stop actually differing, at which point every gate is
 * decided by whichever constant got baked in twice.
 *
 * Three kinds of check:
 *
 *   shared     — run for **all three** environments against the real module. Every
 *                capability is asked in every environment, so a new one cannot be added
 *                without saying what it does everywhere.
 *   dedicated  — what makes each environment itself: the capabilities only it has, and
 *                the reconciliation that only APP undergoes.
 *   the builds — that the emitted bundles exist and genuinely differ. Skipped, with a
 *                line saying so, when they have not been built.
 *
 * The module is imported once per environment with `__STEEL_ENV__` set to that value and
 * a cache-busting query, which is the whole reason `lib/environment.ts` is kept free of
 * imports: it can be loaded three times in one process without dragging axios, Firebase
 * or a DOM in with it.
 *
 * Run with `npm run check:environments`. No test framework, matching `check-sportident`
 * and the rest of the checks here. Needs a node that strips TypeScript (24, as the
 * toolchain here is).
 */
import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));

let failures = 0;
const ok = (what) => console.log(`OK   ${what}`);
const fail = (what, detail) => {
  failures += 1;
  console.error(`FAIL ${what}${detail ? `\n     ${detail}` : ""}`);
};
const check = (what, condition, detail) => (condition ? ok(what) : fail(what, detail));

/**
 * Loads `lib/environment.ts` as if it had been built for `env`, with or without a Tauri
 * bridge in the window.
 *
 * `__STEEL_ENV__` is a bare global the bundler substitutes, so setting it on `globalThis`
 * is exactly what the built bundle looks like from the module's side. The query string
 * defeats the ESM cache so each combination gets a fresh evaluation.
 */
let generation = 0;
async function load(env, { tauri = false, servedByMachine = false, phone = false } = {}) {
  globalThis.__STEEL_ENV__ = env;
  // `navigator` is a getter on modern node, so it is replaced rather than assigned to.
  // The user agent is the only thing the module reads off it, and only to tell the APK
  // apart from the desktop window — both of which are the same bundle in a webview.
  Object.defineProperty(globalThis, "navigator", {
    value: { userAgent: phone ? "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit" : "Mozilla/5.0 (Windows NT 10.0)" },
    configurable: true,
    writable: true,
  });
  globalThis.window = {
    ...(tauri ? { __TAURI_INTERNALS__: {} } : {}),
    // The marker steel_app injects into the page it serves. Its absence is what tells the
    // desktop window it has not moved onto its own server yet; on Android it decides
    // nothing, the APK being a machine whether or not its server has answered.
    ...(servedByMachine ? { __STEEL_APP__: { origin: "http://localhost:1421", lan: "" } } : {}),
  };
  generation += 1;
  return import(
    `../src/lib/environment.ts?env=${env}&tauri=${tauri}&served=${servedByMachine}&n=${generation}`
  );
}

const ENVIRONMENTS = ["ONLINE", "APP", "APP_HTTP", "APP_MOBILE"];

// Where each bundle is meant to run: APP inside the window and APP_MOBILE inside the APK's
// webview, APP_HTTP in a browser, all three served by a machine — the phone by the server
// running inside it; ONLINE in a browser on a deployment, served by nothing local.
const NATIVE = {
  ONLINE: { tauri: false, servedByMachine: false },
  APP: { tauri: true, servedByMachine: true },
  APP_HTTP: { tauri: false, servedByMachine: true },
  APP_MOBILE: { tauri: true, servedByMachine: true, phone: true },
};

/** What each environment may do when it is running where it belongs. */
const EXPECTED = {
  ONLINE: {
    openWindows: false,
    // A browser tab beside the one it was opened from.
    openLinksInNewTabs: true,
    useBrowserSerial: true,
    useWebBluetooth: true,
    reachAReaderBt: false,
    administerTheMachine: false,
    signThisMachineIn: false,
    seeBothEventLists: false,
    writeToACard: false,
    // No bridge at all, so there is nothing to ask for a paired printer.
    printThermally: false,
    findBluetoothLePrinters: false,
    offerTheApp: true,
    // A web page has nothing to replace itself with, and the deployment replaces itself
    // by being deployed.
    updateItself: false,
    updateFromPlay: false,
    seeThePhoneServing: false,
    // A browser reloads with its own gesture and its own button.
    pullToRefresh: false,
    // The deployment's own administration belongs to the deployment.
    administerTheDeployment: true,
    // The counters are the cloud's own.
    readUsageStatistics: true,
    // The timings join the cloud's counters.
    reportPerformance: true,
    sharePublicLinks: true,
    keepAPublicProfile: true,
    askForConsent: true,
    sendMachineLogs: false,
    throttleTheNetwork: false,
    // No machine behind a web page; and Chrome prompts before letting one ask loopback.
    askThisMachine: false,
  },
  APP: {
    openWindows: true,
    // The window refuses new windows but the sign-in one.
    openLinksInNewTabs: false,
    // The machine's own reader holds the port; two openers fight over it.
    useBrowserSerial: false,
    // A webview: no Web Bluetooth in WebView2 or WebKitGTK as Tauri runs them.
    useWebBluetooth: false,
    reachAReaderBt: true,
    administerTheMachine: true,
    signThisMachineIn: true,
    seeBothEventLists: true,
    // The window, on a machine with a station on the end of a cable.
    writeToACard: true,
    // Through the print spooler: the receipt printer on a Windows machine is a queue with
    // its vendor's driver, not a serial port, and a `RAW` job is how ESC/POS gets past the
    // driver. macOS and Linux have no implementation and answer with an empty list.
    printThermally: true,
    findBluetoothLePrinters: true,
    offerTheApp: false,
    // The window is the installation, so it is the one surface that can replace it.
    updateItself: true,
    updateFromPlay: false,
    seeThePhoneServing: false,
    // A mouse and a window: nobody pulls a desktop page down.
    pullToRefresh: false,
    administerTheDeployment: false,
    readUsageStatistics: false,
    reportPerformance: false,
    sharePublicLinks: false,
    keepAPublicProfile: false,
    askForConsent: false,
    sendMachineLogs: true,
    throttleTheNetwork: true,
    askThisMachine: true,
  },
  APP_HTTP: {
    openWindows: false,
    // A browser on the venue network: a tab like any other.
    openLinksInNewTabs: true,
    useBrowserSerial: true,
    // Only where the venue machine serves HTTPS; the API itself says so at runtime.
    useWebBluetooth: true,
    reachAReaderBt: true,
    administerTheMachine: true,
    // A phone across the room: the pass is the laptop's, and its route answers loopback.
    signThisMachineIn: false,
    seeBothEventLists: true,
    // A phone on the venue network has no cable to this machine's station.
    writeToACard: false,
    // A page across the venue network has the machine's printers no more than its
    // Bluetooth: it prints through the browser it is in.
    printThermally: false,
    findBluetoothLePrinters: false,
    // The machine it is looking at already has the app installed.
    offerTheApp: false,
    // A phone cannot install software onto the laptop it is pointed at, and restarting
    // that machine's master is not a decision to hand to whoever is holding the phone.
    updateItself: false,
    updateFromPlay: false,
    seeThePhoneServing: false,
    // The phone's browser has its own pull-to-refresh.
    pullToRefresh: false,
    administerTheDeployment: false,
    readUsageStatistics: false,
    reportPerformance: false,
    sharePublicLinks: false,
    keepAPublicProfile: false,
    askForConsent: false,
    sendMachineLogs: false,
    throttleTheNetwork: false,
    askThisMachine: true,
  },
  // The APK, once its own server has answered. A machine like any other — the same Rust
  // binary, its own database, its own lease — inside a shell that has no second window,
  // no updater and no cable.
  APP_MOBILE: {
    // One window is all Android gives an app.
    openWindows: false,
    // The APK's webview, likewise.
    openLinksInNewTabs: false,
    // Android's webview has no Web Serial, and the app's own reader would hold the port
    // anyway if there were one to hold.
    useBrowserSerial: false,
    // Android's WebView has no Web Bluetooth.
    useWebBluetooth: false,
    reachAReaderBt: true,
    // It is a machine, so it has a disk, backups, a deployment to sync with, a network.
    // This is what puts "Local network" on the phone.
    administerTheMachine: true,
    signThisMachineIn: true,
    seeBothEventLists: true,
    // A station plugged into the phone is reached through the platform's USB permission
    // (`tauri-plugin-si-usb`) and driven by `steel_si`'s own CP210x driver. Whether one is
    // actually attached is `/api/station/devices`' question, not this one's.
    writeToACard: true,
    // The one surface `tauri-plugin-bt-print` was written for.
    printThermally: true,
    findBluetoothLePrinters: true,
    // It is the app; there is nothing to offer it.
    offerTheApp: false,
    // `tauri-plugin-updater` does not build for mobile, so the command is registered
    // nowhere here. The phone is told a newer APK exists and handed the link.
    updateItself: false,
    updateFromPlay: true,
    seeThePhoneServing: true,
    // Android's webview has no gesture of its own, and the app no reload button.
    pullToRefresh: true,
    // Its `/api` is now its own server, which holds one machine's fragment of the world
    // and does not carry the deployment-wide routes at all.
    administerTheDeployment: false,
    readUsageStatistics: false,
    reportPerformance: false,
    sharePublicLinks: false,
    keepAPublicProfile: false,
    askForConsent: false,
    sendMachineLogs: true,
    throttleTheNetwork: true,
    askThisMachine: true,
  },
};

console.log("-- shared: every capability, in every environment");
for (const env of ENVIRONMENTS) {
  const mod = await load(env, NATIVE[env]);
  check(`${env} reports itself`, mod.environment() === env, `got ${mod.environment()}`);
  for (const [capability, want] of Object.entries(EXPECTED[env])) {
    const got = mod.can[capability]();
    check(`${env}: can.${capability}() is ${want}`, got === want, `got ${got}`);
  }
  // Every capability in the table is asked above; this catches one added to the module
  // and not to the table, which would otherwise go unchecked in all three.
  const missing = Object.keys(mod.can).filter((name) => !(name in EXPECTED[env]));
  check(
    `${env}: the table covers every capability`,
    missing.length === 0,
    `not in the table: ${missing.join(", ")}`,
  );
}

console.log("\n-- dedicated: Android before its own server has answered");
{
  // The APK carries the APP bundle — one `beforeBuildCommand` serves every Tauri target —
  // and loads it out of the package at startup, before `appOrigin` has moved the webview
  // onto `http://localhost:1421`. It is a machine throughout: the server is inside the
  // same process as the webview, so the only question the marker could answer is *when*
  // that server started answering, which is not the question `environment()` asks.
  //
  // This check used to assert the opposite — that an unserved APK is ONLINE — and the
  // reasoning was that a phone whose server never came up should degrade to a working
  // cloud client. What it degraded to in practice was a release APK that had never once
  // been a machine: `usesCleartextTraffic` is false in Tauri's release Gradle template, so
  // the poll for `http://localhost:1421` was refused before it left the webview and the
  // marker could not arrive however long anybody waited. The assertion held, the phone was
  // offered the cloud's controls, and nothing said so.
  const starting = await load("APP", { tauri: true, servedByMachine: false, phone: true });
  check(
    "an APK whose server has not answered yet is still APP_MOBILE",
    starting.environment() === "APP_MOBILE",
    `got ${starting.environment()}: the server is in the same process as this webview`,
  );
  check(
    "...so it administers the machine it is running",
    starting.can.administerTheMachine() === true,
    "a request that fails names the machine that is not answering; a cloud client names nothing",
  );
  check(
    "...and is not offered the app as a download",
    starting.can.offerTheApp() === false,
    "the Android app was being offered an installer for itself",
  );
  check(
    "...and is not offered the browser's serial port",
    starting.can.useBrowserSerial() === false,
    "an Android webview has no Web Serial; offering it is how this failure showed up",
  );

  // The desktop keeps the old rule, and this is the case it was written for: the window
  // in the second before `appOrigin` moves it onto the server this same process is running.
  // There the marker is worth waiting for — the page is loaded from the bundle over
  // `tauri.localhost`, and until it moves it is not on the machine's origin at all.
  const window = await load("APP", { tauri: true, servedByMachine: false });
  check(
    "the window before it moves origin is not yet a machine",
    window.environment() === "ONLINE",
  );
}

console.log("\n-- dedicated: Android, served by the server inside it");
{
  const phone = await load("APP", { tauri: true, servedByMachine: true, phone: true });
  check(
    "a served APP bundle in a webview on a phone is APP_MOBILE",
    phone.environment() === "APP_MOBILE",
    `got ${phone.environment()}`,
  );
  check(
    "...so it administers the machine it is running",
    phone.can.administerTheMachine() === true,
    "this is what puts Local network on the phone",
  );
  check(
    "...and does not offer the deployment's administration",
    phone.can.administerTheDeployment() === false,
    "its /api is now its own server, which does not carry those routes",
  );
  check(
    "...and can reach a station plugged into it",
    phone.can.writeToACard() === true,
    "the platform grants the descriptor and steel_si drives the bridge; see transport/cp210x",
  );
  check(
    "...and still cannot replace itself in place",
    phone.can.updateItself() === false,
    "Google Play updates the phone; a Play app may not replace itself any other way",
  );
  check(
    "...and does not open a second window",
    phone.can.openWindows() === false,
    "Android gives an app one window",
  );

  // Read out *before* the next `load`, which replaces the globals the module reads at call
  // time — `phone.can.openWindows()` afterwards would be answering about the desktop.
  const onThePhone = {
    machine: phone.can.administerTheMachine(),
    windows: phone.can.openWindows(),
  };

  // The same bundle, the same machine, a desktop around it: the two differ only in the
  // shell, which is the whole reason APP_MOBILE exists as a separate answer.
  const desktop = await load("APP", { tauri: true, servedByMachine: true, phone: false });
  check(
    "the same bundle served on a desktop is APP",
    desktop.environment() === "APP",
    `got ${desktop.environment()}`,
  );
  check(
    "...and it is the shell that differs, not the machine",
    desktop.can.administerTheMachine() === onThePhone.machine &&
      desktop.can.openWindows() !== onThePhone.windows,
    "APP and APP_MOBILE should agree about the machine and differ about the window",
  );
}

console.log("\n-- dedicated: the reconciliation only APP undergoes");
{
  const app = await load("APP", { tauri: false, servedByMachine: true });
  check(
    "an APP build with no Tauri bridge is APP_HTTP",
    app.environment() === "APP_HTTP",
    "somebody opening localhost:1421 in an ordinary browser is handed the window's bundle",
  );
  check("...and so cannot open windows", app.can.openWindows() === false);
  check("...but is still a machine", app.can.administerTheMachine() === true);

  const httpInWindow = await load("APP_HTTP", { tauri: true, servedByMachine: true });
  check(
    "an APP_HTTP build inside the window stays APP_HTTP",
    httpInWindow.environment() === "APP_HTTP",
    "it must not claim capabilities its build did not include",
  );

  const online = await load("ONLINE", { tauri: true, servedByMachine: true });
  check(
    "an ONLINE build is ONLINE wherever it is",
    online.environment() === "ONLINE",
    "only APP is ever reconciled",
  );
}

console.log("\n-- dedicated: the emitted builds");
const BUILDS = [
  { env: "APP", dir: "dist/client", script: "npm run build:spa" },
  { env: "APP_HTTP", dir: "dist-http/client", script: "npm run build:spa:http" },
];

async function bundleText(dir) {
  const assets = path.join(root, dir, "assets");
  const names = await readdir(assets);
  const parts = await Promise.all(
    names
      .filter((name) => name.endsWith(".js"))
      .map((name) => readFile(path.join(assets, name), "utf8")),
  );
  return parts.join("\n");
}

async function exists(p) {
  try {
    await stat(path.join(root, p));
    return true;
  } catch {
    return false;
  }
}

const present = [];
for (const build of BUILDS) {
  if (await exists(path.join(build.dir, "assets"))) present.push(build);
  else console.log(`--   ${build.env}: not built (${build.script}), skipping`);
}

// One built and not the other is not "partly built", it is the failure mode of the move.
// `build:spa:http` writes into `dist/client` and renames it, so running the two in the
// wrong order leaves APP_HTTP present and the window's bundle gone — which is a compile
// error in steel_app ("unable to find your web assets") a long way from its cause.
const builtEnvs = present.map((b) => b.env);
if (builtEnvs.includes("APP_HTTP") && !builtEnvs.includes("APP")) {
  fail(
    "the APP bundle is missing while APP_HTTP is present",
    "`build:spa:http` moves `dist/client` away; run `npm run build:app`, which orders them",
  );
}

for (const build of present) {
  const shellPath = path.join(build.dir, "index.html");
  const hasShell = await exists(shellPath);
  check(`${build.env} emitted a shell`, hasShell);
  if (!hasShell) continue;

  // Every module the shell asks for, in the bundle the shell was emitted into.
  //
  // The check that would have caught the worst bug this design has had. Both SPA builds
  // were written to separate output directories, which looked tidy — but Start prerenders
  // the shell from a preview server rooted at the *default* output, so the APP_HTTP shell
  // came out listing the APP build's asset names. The bundle was present, the shell was
  // present, the two builds differed, and every check passed. On a phone the server
  // answered each missing module with `index.html`, the browser refused it on MIME, and
  // the venue surface was a blank page with the header on it.
  const shell = await readFile(shellPath, "utf8");
  const refs = [...new Set(shell.match(/assets\/[A-Za-z0-9_\-.]+\.js/g) ?? [])];
  const missing = [];
  for (const ref of refs) {
    if (!(await exists(path.join(build.dir, ref)))) missing.push(ref);
  }
  check(
    `${build.env}: every module its shell asks for is in its bundle (${refs.length})`,
    refs.length > 0 && missing.length === 0,
    refs.length === 0
      ? "the shell references no modules at all, which cannot be right"
      : `missing from ${build.dir}: ${missing.slice(0, 3).join(", ")}`,
  );
}

if (present.length === 2) {
  const [app, http] = await Promise.all(present.map((b) => bundleText(b.dir)));
  // The one that would make the third build pointless if it broke: same code, one
  // constant different, so the outputs must not be identical.
  check(
    "the two app builds differ",
    app !== http,
    "both SPA builds emitted the same bundle, so the environment constant did not differ",
  );
}

console.log(
  failures === 0 ? "\nthe environments agree with their builds" : `\n${failures} problem(s)`,
);
process.exit(failures === 0 ? 0 : 1);
