// A machine running a race keeps serving with its window closed (`steel_app/src/tray.rs`): the
// window hides instead of quitting while the lease is held, comes back when it is let go, and
// closing quits again after that. The tray icon itself needs a desktop with a tray, which an
// Xvfb has not; what is checked here is what the race depends on. Needs `wmctrl`.
import { execFileSync } from "node:child_process";
import { after, before, test, afterEach } from "node:test";
import assert from "node:assert/strict";

import { APP_NAME } from "../shared.mjs";
import { DISPLAY, launchApp, ORIGIN, keepEvidence } from "./app.mjs";

// A failure's screenshot and overlays, for the stable gate's artifact (`keepEvidence`).
afterEach(async (t) => {
  if (t.passed === false && app?.browser) await keepEvidence(app.browser, `tray-${t.name}`);
});

const INSTANCE = "apptest-tray";
/** As long as the tray loop takes to notice, and a little more. */
const NOTICE = 13_000;

let app;
let slug;
before(async () => {
  app = await launchApp({ env: { STEEL_INSTANCE_ID: INSTANCE } });
  // A demo race made by the machine's own operator — loopback, no account — and claimed for this
  // instance, which is what makes it "held here".
  const made = await fetch(`${ORIGIN}/api/events`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      name: "Tray test (deletable)",
      demo: true,
      schema: { plugin_id: "multiday", schema_id: "individual", config: { start_date: "2026-01-01" } },
    }),
  });
  assert.ok(made.ok, await made.clone().text());
  slug = (await made.json()).slug;
});
after(async () => {
  await app?.close();
});

const wmctrl = (...args) => execFileSync("wmctrl", args, { env: { ...process.env, DISPLAY } }).toString();
const windows = () => wmctrl("-l").split("\n").filter((line) => line.includes(APP_NAME));
const alive = async () => (await fetch(`${ORIGIN}/api/version`).catch(() => null))?.ok ?? false;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

test("while it holds a race, closing the window hides it and the server keeps answering", async () => {
  const claimed = await fetch(`${ORIGIN}/api/events/${slug}/master`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ instance_id: INSTANCE, instance_name: "apptest" }),
  });
  assert.ok(claimed.ok, `claim: ${claimed.status}`);
  await sleep(NOTICE);
  assert.equal(windows().length, 1);

  // Through the window manager, as the close button does — not a kill.
  wmctrl("-c", APP_NAME);
  await sleep(3_000);
  assert.equal(windows().length, 0, "the window is still on screen");
  assert.ok(await alive(), "the server went down with the window");
});

test("letting the race go brings the hidden window back", async () => {
  const released = await fetch(`${ORIGIN}/api/events/${slug}/master?instance_id=${INSTANCE}`, { method: "DELETE" });
  assert.ok(released.ok, `release: ${released.status}`);
  await sleep(NOTICE);
  assert.equal(windows().length, 1, "the window stayed hidden with nothing to bring it back by");
});

test("holding nothing, closing the window quits", async () => {
  wmctrl("-c", APP_NAME);
  await sleep(4_000);
  assert.equal(await alive(), false, "the app kept running with no race to serve");
});
