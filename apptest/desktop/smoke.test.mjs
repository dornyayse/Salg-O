// The Linux desktop window as built: served by itself, this version, and the native title kept in
// step with the page's. docs/TESTING_THE_APP.md, "Automated runs".
import { after, before, test, afterEach } from "node:test";
import assert from "node:assert/strict";

import { CLOUD, VERSION } from "../shared.mjs";
import { launchApp, ORIGIN, windowTitles, keepEvidence } from "./app.mjs";

// A failure's screenshot and overlays, for the stable gate's artifact (`keepEvidence`).
afterEach(async (t) => {
  if (t.passed === false && app?.browser) await keepEvidence(app.browser, `smoke-${t.name}`);
});

let app;
before(async () => {
  app = await launchApp();
});
after(async () => {
  await app?.close();
});

test("the window is served by its own machine, with the Tauri bridge", async () => {
  const facts = await app.browser.execute(() => ({
    origin: location.origin,
    marker: "__STEEL_APP__" in window,
    bridge: "__TAURI_INTERNALS__" in window,
  }));
  assert.deepEqual(facts, { origin: ORIGIN, marker: true, bridge: true });
});

test("its server is this build, pointed at the cloud it was given", async () => {
  const answer = await app.browser.execute(async () => (await fetch("/api/version")).json());
  assert.equal(answer.version, VERSION);
  assert.equal(answer.cloud, CLOUD);
});

test("it opens on the races page, and this machine keeps none yet", async () => {
  // The page has no visible heading since the bar names it: its name is there for the window
  // and for assistive technology, so it is read as text content, which a hidden element has.
  const heading = await app.browser.$("h1");
  await heading.waitForExist({ timeout: 15_000 });
  const name = await app.browser.execute(() => document.querySelector("h1")?.textContent?.trim() ?? "");
  assert.match(name, /^(Versenyek|Események|Events)$/);
  assert.equal(new URL(await app.browser.getUrl()).pathname, "/events");
  const races = await app.browser.execute(async () => (await fetch("/api/events")).json());
  assert.equal(Array.isArray(races) ? races.length : races.events?.length, 0);
});

test("the native window title follows the page's", async () => {
  // `lib/windowTitle.ts` mirrors <title> onto the window: the safeguard that tells two open
  // races apart.
  const title = await app.browser.getTitle();
  await app.browser.waitUntil(() => windowTitles().includes(title), {
    timeout: 10_000,
    timeoutMsg: `no window titled "${title}" (have: ${windowTitles().join(" | ")})`,
  });
});
