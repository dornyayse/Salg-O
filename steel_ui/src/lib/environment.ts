/**
 * Which of the four places this bundle is running in.
 *
 * `docs/FRONTEND_ENVIRONMENTS.md` is the description — the four environments, the signals and
 * what each proves, and the rule that a call site asks a capability rather than a signal. This
 * module is that document's implementation and keeps no imports, so
 * `scripts/check-environments.mjs` can load it once per environment in one process.
 *
 * In one line each: **ONLINE** is a browser on the deployment, **APP** the desktop window,
 * **APP_HTTP** a browser pointed at that same machine across the venue network, **APP_MOBILE**
 * the APK — which is a machine of its own, the webview and the server being one process.
 */
export type Environment = "ONLINE" | "APP" | "APP_HTTP" | "APP_MOBILE";

/**
 * What this bundle was built for, before any runtime reconciliation. Everything except the
 * tests and the screen that reports it wants [`environment`].
 */
export function builtFor(): Environment {
  // Absent under a bare `tsx`/`node` run, where a stray import must not throw.
  return typeof __STEEL_ENV__ === "undefined" ? "ONLINE" : __STEEL_ENV__;
}

/**
 * Whether this page is inside one of the app's own webviews. The single copy — and not on its
 * own enough to name an environment, since a bridge says nothing about which server answers.
 */
export function insideTauri(): boolean {
  if (typeof window === "undefined") return false;
  return "__TAURI_INTERNALS__" in window || "__TAURI__" in window;
}

/**
 * Whether the shell around this webview is a phone's. Only ever asked inside a bridge, where
 * the one remaining question is which shell — and where a phone means the APK. There is no
 * build constant for it because there is no separate build: one `beforeBuildCommand` makes the
 * APP bundle for every Tauri target.
 */
function onAPhone(): boolean {
  if (typeof navigator === "undefined") return false;
  return /android/i.test(navigator.userAgent);
}

/**
 * Whether a steel_app's own server served this page: the marker it injects into the
 * `index.html` it serves. Read here rather than through `api/client`'s `servedByApp`, to keep
 * this module import-free.
 */
function servedByAMachine(): boolean {
  if (typeof window === "undefined") return false;
  return (window as unknown as { __STEEL_APP__?: unknown }).__STEEL_APP__ !== undefined;
}

/**
 * Where this page is running: the build's answer plus three runtime corrections.
 *
 * Computed per call, never cached at module load — the desktop app moves itself onto
 * `http://localhost:1421` at start-up (`auth/appOrigin.ts`), and a value captured before that
 * move describes a page that no longer exists.
 */
export function environment(): Environment {
  const built = builtFor();
  // The APK is a machine **by construction**: the webview and the server are one process, so
  // an APK cannot be somebody else's client and has nothing to prove. Deciding this by the
  // marker instead cost two releases — see `docs/HISTORY.md`. The trade is that a phone whose
  // server really is dead shows failing machine screens rather than degrading into a working
  // cloud client, which is what hid both of those releases.
  if (built === "APP" && insideTauri() && onAPhone()) return "APP_MOBILE";
  // Everywhere else an app bundle means *a machine served this page*, and the marker is the
  // only proof. The one case left is the desktop window's first second, before `appOrigin.ts`
  // has moved it onto `http://localhost:1421`.
  if (built !== "ONLINE" && !servedByAMachine()) return "ONLINE";
  if (built === "APP" && !insideTauri()) return "APP_HTTP";
  return built;
}

/**
 * Diagnostic only: an ONLINE bundle finding a machine's marker means a deployment is serving
 * the wrong build, which otherwise shows up as one feature quietly missing.
 */
export function buildMatchesServer(): boolean {
  if (typeof window === "undefined") return true;
  return (builtFor() === "ONLINE") === !servedByAMachine();
}

/** Either way of reaching a steel_app: the window, or a browser on the venue network. */
export function onAMachine(): boolean {
  return environment() !== "ONLINE";
}

/**
 * What each environment may do. Named for the capability rather than the place, so a call site
 * says *why* it is gated and a new environment is one row here instead of a search for
 * `=== "APP"`. Functions, not constants: `environment()` is not stable at module load.
 */
export const can = {
  /** A second desktop window. APP only — Android has one window and no way to make another. */
  openWindows: () => environment() === "APP",
  /**
   * Open a link in a new browser tab (`target="_blank"`). Anywhere a browser is the page's
   * shell; not inside the app's window or the APK, where the webview refuses every new window
   * but the sign-in one and the link would do nothing at all.
   */
  openLinksInNewTabs: () => environment() === "ONLINE" || environment() === "APP_HTTP",
  /**
   * Drive a station over Web Serial from the page (secure context still required, see
   * `api/browserStation`). Suppressed inside an app, where the machine's own reader holds the
   * port and two openers fight; and Android's webview has no Web Serial at all.
   */
  useBrowserSerial: () => environment() !== "APP" && environment() !== "APP_MOBILE",
  /**
   * Reach a SPORTident Reader BT over Web Bluetooth from the page (secure context and
   * Chromium still required, see `api/readerBtWeb`). Not inside an app: the desktop window's
   * webviews and Android's have no Web Bluetooth, and there the app's own reader is the way.
   */
  useWebBluetooth: () => environment() !== "APP" && environment() !== "APP_MOBILE",
  /**
   * Ask **the machine** to find and hold a Reader BT over Bluetooth as its station
   * (`POST /api/station/bluetooth-scan`). Every machine: the desktop app through `btleplug`, the
   * APK through `tauri-plugin-ble-reader`, and a phone at the venue driving that machine's
   * station. Not the website, which has no machine (it has Web Bluetooth instead).
   */
  reachAReaderBt: () => environment() !== "ONLINE",
  /**
   * Controls describing *this machine*: its disk, backups, station, which deployment it syncs
   * with, whether it is offline. Every app surface — each is looking at a machine.
   */
  administerTheMachine: () => onAMachine(),
  /**
   * Sign this machine itself in to the race's master with the race's phrase
   * (`steel_event/src/venue_pass.rs`). The machine's own keyboard only — the route answers
   * loopback — so APP and APP_MOBILE; APP_HTTP is a phone across the room, and the pass is the
   * laptop's, not the phone's.
   */
  signThisMachineIn: () => environment() === "APP" || environment() === "APP_MOBILE",
  /**
   * Ask the machine at loopback anything at all (`apis.local` on 127.0.0.1). Not from a browser
   * on the deployment, where no machine is behind the page: the request could only fail, and
   * current Chrome holds a public page's request to a local address behind a "local network
   * access" prompt — which `useSignedIn` then waited on, so a signed-in page never drew. The APK
   * before its server has answered reads as ONLINE and is still a machine, hence the bridge.
   */
  askThisMachine: () => environment() !== "ONLINE" || insideTauri(),
  /** Merge the cloud's event list into the machine's own; on ONLINE they are one server. */
  seeBothEventLists: () => onAMachine(),
  /**
   * Write a rehearsal run onto the card on this machine's station. Needs the Tauri bridge,
   * which excludes APP_HTTP — a browser across the room from the cable.
   *
   * APP_MOBILE is included since the station's bridge chip got a driver
   * (`steel_si::transport::cp210x`, `tauri-plugin-si-usb`): a phone with a station plugged into
   * it is a machine with a station. Having the capability is still not having the hardware —
   * `/api/station/devices` is what answers that honestly.
   */
  writeToACard: () => environment() === "APP" || environment() === "APP_MOBILE",
  /**
   * Choose a printer and send it ESC/POS rather than opening a print dialog. Both machines with
   * a shell, reaching a printer by unrelated routes: Android through a Bluetooth *pairing*
   * (`tauri-plugin-bt-print`), Windows through the *spooler* as a `RAW` job
   * (`steel_app/src/windows_printers.rs`). What they share is that steel can put the bytes on
   * the paper itself, so the picker is worth showing.
   *
   * Not "is a printer set up" — the platform answers that, honestly, with an empty list. macOS
   * and Linux slips go through the window's print dialog.
   */
  printThermally: () => environment() === "APP" || environment() === "APP_MOBILE",
  /**
   * Search for Bluetooth LE printers through the app's own radio and print to one with no
   * pairing — btleplug on a desktop (`steel_app/src/ble_printer.rs`), the print plugin's
   * `BleWriter` on Android. Both apps; a web page has Web Bluetooth instead
   * ([`useWebBluetooth`]), and a venue browser reaches neither.
   */
  findBluetoothLePrinters: () => environment() === "APP" || environment() === "APP_MOBILE",
  /**
   * Offer the application as a download — everywhere except *inside* an application, which is
   * wider than "served by a machine": not the window (it is the download), not a venue browser
   * (that machine has it), and not the APK. `insideTauri()` is here for the last one: a phone
   * whose server has not come up reads as ONLINE and is still an application.
   */
  offerTheApp: () => environment() === "ONLINE" && !insideTauri(),
  /**
   * Replace this installation in place. APP only, each other environment excluded for its own
   * reason: **APP_HTTP** is a page that cannot install software onto a laptop across the room,
   * and would put the restart of the race's master in the hands of whoever holds the phone;
   * **ONLINE** has nothing installed to be out of date; **APP_MOBILE** has a machine and a
   * bridge and no updater behind it: the phone is updated by Google Play, and a Play app may
   * not replace itself any other way (`docs/GOOGLE_PLAY.md`).
   */
  updateItself: () => environment() === "APP",
  /**
   * Ask Google Play whether a newer version is waiting, and install it on a press. APP_MOBILE
   * only: the APK is the one thing here Play installs. A copy put on the phone from the
   * website rather than Play answers so itself, and the banner says nothing.
   * `tauri-plugin-play-update`.
   */
  updateFromPlay: () => environment() === "APP_MOBILE",
  /**
   * Ask whether the notice that this phone is running a race can be seen, and put a refused
   * notification permission right. The APK only: it is Android's foreground service, which
   * keeps the phone serving in the background (`tauri-plugin-keep-running`). A desktop window
   * stays up by itself, and a browser has no say in a machine's notifications.
   */
  seeThePhoneServing: () => environment() === "APP_MOBILE",
  /**
   * Pull the page down from its top to load it again. The APK only: Android's webview has no
   * pull-to-refresh of its own and no reload button, while a browser has both and the desktop
   * window has neither a finger nor a habit of pulling (`components/PullToRefresh.tsx`).
   */
  pullToRefresh: () => environment() === "APP_MOBILE",
  /**
   * Reach the deployment-wide administrator surface — every organisation, event and user, the
   * print templates, the readout emulator. ONLINE only: a steel_app holds one machine's copy of
   * a handful of races, so the same screens there would answer from a fragment and every number
   * would disagree with the one the same person read in a browser. The routes are unmounted on
   * venue machines, so this gate is not the enforcement — it is what stops the application
   * offering a page that would 404.
   */
  administerTheDeployment: () => environment() === "ONLINE",
  /**
   * Read an event's usage statistics — requests, people, card reads, errors by the hour. ONLINE
   * only: the counters are steel_online's (`steel_event/src/stats.rs`, mounted there alone), and
   * a machine counts nothing, so the page would 404 on every app surface.
   */
  readUsageStatistics: () => environment() === "ONLINE",
  /**
   * Send this page's timings — loads, screens, API calls (`lib/perf.ts`). ONLINE only, for the
   * same reason as reading them: the routes and the counters are steel_online's, and a machine
   * would answer every report with a 404.
   */
  reportPerformance: () => environment() === "ONLINE",
  /**
   * Offer a public race's link, preview pictures and share buttons. ONLINE only: the address to
   * share is the deployment's, which a machine's page is not on — a link to `localhost:1421` or
   * `192.168.1.9` shared to Facebook reaches nobody — and the pictures are drawn by steel_online
   * (`steel_online/src/preview.rs`).
   */
  sharePublicLinks: () => environment() === "ONLINE",
  /**
   * Keep a public profile (`steel_event::public_profile`). ONLINE only: the profile is the
   * deployment's, and a machine's own server has no such route.
   */
  keepAPublicProfile: () => environment() === "ONLINE",
  /**
   * Ask the visitor's consent, and load what it allows — analytics, Google's map (`consent/`).
   * ONLINE only: the website is what is visited and measured; the desktop app, the APK and a
   * venue browser load nothing that needs consent, and a referrer-locked map key would not work
   * on their addresses anyway.
   */
  askForConsent: () => environment() === "ONLINE",
  /**
   * Switch this machine's log upload on or off (`steel_app::log_upload`). The two apps: it is a
   * setting of the program running here, reached through the Tauri bridge — a venue browser has
   * no bridge and the website has no machine.
   */
  sendMachineLogs: () => environment() === "APP" || environment() === "APP_MOBILE",
  /**
   * Slow this machine's link to the cloud down, for testing (`steel_event::throttle`). The two
   * apps: a setting of the program running here, through the Tauri bridge. A browser has its
   * own throttling in its developer tools, and a venue browser's would slow the phone, not the
   * machine.
   */
  throttleTheNetwork: () => environment() === "APP" || environment() === "APP_MOBILE",
} as const;
