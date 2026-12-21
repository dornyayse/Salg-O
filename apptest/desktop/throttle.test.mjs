// The debug network throttle (`steel_event/src/throttle.rs`, `steel_ui/src/lib/throttle.ts`):
// chosen on the settings page (once "Local network"), held by the machine, shown on every page while it is on, and
// applied to the window's own requests to the cloud. docs/TESTING_THE_APP.md, "Slowing the uplink
// down". The machine's own connections are tested in steel_event (`throttle::tests`,
// `three_machines` with `STEEL_THROTTLE`).
import { after, before, test, afterEach } from "node:test";
import assert from "node:assert/strict";

import { CLOUD } from "../shared.mjs";
import { launchApp, ORIGIN, keepEvidence } from "./app.mjs";

afterEach(async (t) => {
  if (t.passed === false && app?.browser) await keepEvidence(app.browser, `throttle-${t.name}`);
});

let app;
before(async () => {
  app = await launchApp();
});
after(async () => {
  await app?.close();
});

const state = () => app.browser.execute(async () => await window.__TAURI_INTERNALS__.invoke("network_throttle_state"));
const timedCloudFetch = () =>
  app.browser.execute(async (cloud) => {
    const started = performance.now();
    await fetch(`${cloud}/api/version`, { cache: "no-store" }).catch(() => null);
    return performance.now() - started;
  }, CLOUD);

test("Slow 4G is chosen on the settings page and held by the machine", async () => {
  await app.browser.url(`${ORIGIN}/settings`);
  const card = await app.browser.$("//*[contains(text(), 'Internet lassítása') or contains(text(), 'Slow the internet down')]/ancestor::*[@data-slot='card'][1]");
  await card.waitForDisplayed({ timeout: 20_000 });
  assert.equal((await state()).throttle.latency_ms, 0);
  // The settings page is longer than the window now, and a list opened from a box at the
  // window's edge opens partly outside it: the card to the middle first.
  await card.scrollIntoView({ block: "center" });
  await (await card.$("button[role='combobox']")).click();
  const option = await app.browser.$("//*[@role='option'][.//text()[contains(., 'Lassú 4G') or contains(., 'Slow 4G')]]");
  await option.waitForDisplayed({ timeout: 5_000 });
  await option.scrollIntoView({ block: "nearest" });
  await option.click();
  await app.browser.waitUntil(async () => (await state()).throttle.latency_ms === 563, {
    timeout: 5_000,
    timeoutMsg: "the machine never took the setting",
  });
  // The test's cloud is on this machine (`CLOUD`), which the throttle spares unless told.
  await (await app.browser.$("#throttle-local")).click();
  await app.browser.waitUntil(async () => (await state()).throttle.include_local === true, { timeout: 5_000 });
});

test("while it is on, every page says so", async () => {
  await app.browser.url(`${ORIGIN}/`);
  const banner = await app.browser.$("//*[contains(text(), 'tesztelés miatt le van lassítva') or contains(text(), 'slowed down for testing')]");
  await banner.waitForDisplayed({ timeout: 15_000 });
  assert.match(await banner.getText(), /Lassú 4G|Slow 4G/, JSON.stringify(await state()));
});

test("the window's own requests to the cloud are held to it", async () => {
  const slowed = await timedCloudFetch();
  assert.ok(slowed >= 560, `a request to the cloud took ${Math.round(slowed)} ms under Slow 4G`);
});

test("the banner turns it off", async () => {
  const off = await app.browser.$("//button[.//text()[contains(., 'Kikapcsolás') or contains(., 'Turn off')]]");
  await off.click();
  await app.browser.waitUntil(async () => (await state()).throttle.latency_ms === 0, { timeout: 5_000 });
  const banners = await app.browser.$$("//*[contains(text(), 'tesztelés miatt le van lassítva') or contains(text(), 'slowed down for testing')]");
  assert.equal(banners.length, 0);
  const quick = await timedCloudFetch();
  assert.ok(quick < 560, `still slow once off: ${Math.round(quick)} ms`);
});

test("a drop-out started by hand holds the window's cloud requests until it passes", async () => {
  // Nothing slowed, only the drop-out — and the test's cloud is on this machine (`CLOUD`).
  await app.browser.execute(
    async () =>
      await window.__TAURI_INTERNALS__.invoke("network_throttle_set", {
        throttle: { include_local: true },
      }),
  );
  await app.browser.url(`${ORIGIN}/settings`);
  const seconds = await app.browser.$("input[type='number'][max='600']");
  await seconds.waitForDisplayed({ timeout: 20_000 });
  await seconds.setValue("3");
  await (await app.browser.$("//button[.//text()[contains(., 'Kapcsolat megszakítása most') or contains(., 'Drop the connection now')]]")).click();
  await app.browser.waitUntil(async () => (await state()).outage_ends_in_ms > 0, { timeout: 5_000 });
  const dropped = await app.browser.$("//*[contains(text(), 'Kapcsolat megszakadt') or contains(text(), 'Connection dropped')]");
  await dropped.waitForDisplayed({ timeout: 5_000 });
  const held = await timedCloudFetch();
  assert.ok(held >= 1500, `a request during the drop-out took ${Math.round(held)} ms`);
  await app.browser.waitUntil(async () => (await state()).outage_ends_in_ms === null, { timeout: 10_000 });
  const after = await timedCloudFetch();
  assert.ok(after < 560, `still held after the drop-out: ${Math.round(after)} ms`);
});

test("set from elsewhere — another window, a script — the banner still says so", async () => {
  // Straight to the machine, past this window's own store: as the app's other window would.
  await app.browser.execute(
    async () =>
      await window.__TAURI_INTERNALS__.invoke("network_throttle_set", {
        throttle: { latency_ms: 165, down_kbps: 8100, up_kbps: 1350 },
      }),
  );
  const banner = await app.browser.$("//*[contains(text(), 'tesztelés miatt le van lassítva') or contains(text(), 'slowed down for testing')]");
  await banner.waitForDisplayed({ timeout: 10_000 });
  assert.match(await banner.getText(), /Gyors 4G|Fast 4G/);
  await app.browser.execute(async () => await window.__TAURI_INTERNALS__.invoke("network_throttle_set", { throttle: {} }));
  await banner.waitForDisplayed({ reverse: true, timeout: 10_000 });
});
