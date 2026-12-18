// Launching the Linux window for a test: `tauri-driver` in a D-Bus session of its own, the app on
// a fresh database, and a stand-in `xdg-open` that records what the app asked the system browser
// to open instead of opening it.
import { spawn, execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { remote } from "webdriverio";

import { CLOUD } from "../shared.mjs";

const APP = process.env.STEEL_APP_BINARY ?? "/fast/app-target/debug/steel_app";
export const DISPLAY = process.env.DISPLAY ?? ":99";
export const ORIGIN = "http://localhost:1421";

/** `env` is added to the app's environment — `STEEL_INSTANCE_ID`, say. */
export async function launchApp({ env: extra = {} } = {}) {
  const dataDir = mkdtempSync(join(tmpdir(), "steel-apptest-"));
  // The desktop's "open in the default browser" ends in `xdg-open` (tauri-plugin-opener).
  const opened = join(dataDir, "opened.txt");
  writeFileSync(join(dataDir, "xdg-open"), `#!/bin/sh\nprintf '%s\\n' "$1" >> '${opened}'\n`);
  chmodSync(join(dataDir, "xdg-open"), 0o755);
  const env = {
    ...process.env,
    PATH: `${dataDir}:${process.env.PATH}`,
    DISPLAY,
    LIBGL_ALWAYS_SOFTWARE: "1",
    WEBKIT_DISABLE_COMPOSITING_MODE: "1",
    WEBKIT_DISABLE_DMABUF_RENDERER: "1",
    STEEL_APP_ADDR: "127.0.0.1:1421",
    STEEL_APP_DB: join(dataDir, "steel.redb"),
    // The webview keeps its storage — and with it a Firebase session — under the XDG folders,
    // not beside the database: without these a second run starts signed in as the first.
    XDG_DATA_HOME: join(dataDir, "data"),
    XDG_CONFIG_HOME: join(dataDir, "config"),
    XDG_CACHE_HOME: join(dataDir, "cache"),
    ...extra,
  };
  // WebKitGTK wants a session bus and a headless box has none.
  // `STEEL_TEST_APP_LOG` keeps the app's own log, and the driver's, in that file.
  const log = process.env.STEEL_TEST_APP_LOG;
  const driver = spawn("dbus-run-session", ["--", "tauri-driver"], {
    env: { RUST_LOG: "info", ...env },
    cwd: dataDir,
    stdio: log ? ["ignore", openSync(log, "a"), openSync(log, "a")] : "ignore",
    detached: true,
  });
  await waitForPort(4444);
  const browser = await remote({
    hostname: "127.0.0.1",
    port: 4444,
    logLevel: "error",
    // The first match, as these tests were written: WebdriverIO 10 refuses a selector that
    // matches twice, and text is matched on an element and on the one around it.
    strictSelectors: false,
    capabilities: {
      browserName: "wry",
      // WebdriverIO 9 asks for WebDriver BiDi by default, which WebKitWebDriver does not speak:
      // the session request then waits forever rather than failing.
      "wdio:enforceWebDriverClassic": true,
      "tauri:options": { application: APP, args: ["--cloud", CLOUD] },
    },
  });
  // The window starts on the bundled page and moves itself onto the app's own server.
  await browser.waitUntil(async () => (await browser.getUrl()).startsWith(`${ORIGIN}/`), {
    timeout: 30_000,
    timeoutMsg: "the window never reached its own server",
  });
  return {
    browser,
    /** Every URL the app has handed to the system browser so far. */
    opened: () => (existsSync(opened) ? readFileSync(opened, "utf8").split("\n").filter(Boolean) : []),
    async close() {
      await browser.deleteSession().catch(() => {});
      try {
        process.kill(-driver.pid);
      } catch {
        // Already gone.
      }
      rmSync(dataDir, { recursive: true, force: true });
    },
  };
}

/** Every titled top-level window on the display. */
export function windowTitles() {
  const run = (args) => execFileSync("xdotool", args, { env: { ...process.env, DISPLAY } }).toString();
  try {
    return run(["search", "--name", "."])
      .split("\n")
      .filter(Boolean)
      .map((id) => run(["getwindowname", id]).trim());
  } catch {
    return [];
  }
}

async function waitForPort(port) {
  for (let tries = 0; tries < 50; tries += 1) {
    try {
      await fetch(`http://127.0.0.1:${port}/status`);
      return;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
  throw new Error(`nothing answered on ${port}`);
}

/**
 * What the window showed when a test failed, kept in `apptest/test-results/` — which the stable
 * gate uploads — so a failure on the build machine can be looked at rather than guessed at: a
 * screenshot, the address, and whatever lay over the page (dialogs, toasts). Best effort.
 */
export async function keepEvidence(browser, name) {
  try {
    const { mkdirSync, writeFileSync } = await import("node:fs");
    const dir = new URL("../test-results/", import.meta.url);
    mkdirSync(dir, { recursive: true });
    const safe = name.replace(/[^a-z0-9]+/gi, "-").slice(0, 80);
    await browser.saveScreenshot(new URL(`${safe}.png`, dir).pathname);
    const page = await browser.execute(() => ({
      url: location.href,
      overlays: [...document.querySelectorAll("[role=dialog],[role=alertdialog],[data-sonner-toast],[data-radix-popper-content-wrapper]")]
        .map((el) => (el.textContent ?? "").trim().slice(0, 300)),
    }));
    writeFileSync(new URL(`${safe}.json`, dir), JSON.stringify(page, null, 1));
  } catch {
    // Nothing to keep is not a second failure.
  }
}
