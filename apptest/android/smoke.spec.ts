// The APK in an emulator, driven through its webview over adb (Playwright's `_android`).
// Needs a debug build with the frontend embedded and devtools on: docs/TESTING_THE_APP.md,
// "Automated runs".
import { _android, type AndroidDevice, type Page } from "playwright";
import { expect, test } from "@playwright/test";

import { VERSION } from "../shared.mjs";

const PACKAGE = "hu.dornyayse.steel";

let device: AndroidDevice;
let page: Page;

test.beforeAll(async () => {
  // Longer than a test: on a freshly booted emulator Playwright first installs its own helper
  // on the phone, and the app starts cold.
  test.setTimeout(180_000);
  // `STEEL_TEST_DEVICE` names one when several are attached — a build machine's emulator beside
  // somebody's own.
  const wanted = process.env.STEEL_TEST_DEVICE;
  const devices = (await _android.devices()).filter((d) => !wanted || d.serial() === wanted);
  test.skip(devices.length === 0, wanted ? `no device ${wanted} on adb` : "no emulator or phone on adb");
  device = devices[0];
  // From cold, so every run starts where somebody opening the app would.
  await device.shell(`am force-stop ${PACKAGE}`);
  await device.shell(`monkey -p ${PACKAGE} -c android.intent.category.LAUNCHER 1`);
  page = await (await device.webView({ pkg: PACKAGE }, { timeout: 90_000 })).page();
  // The webview starts on the bundled page and moves itself onto the phone's own server.
  await expect.poll(() => page.url(), { timeout: 60_000 }).toMatch(/^http:\/\/localhost:1421\//);
});

test.afterAll(async () => {
  await device?.close();
});

test("the phone serves its own page", async () => {
  const facts = await page.evaluate(() => ({
    origin: location.origin,
    marker: "__STEEL_APP__" in window,
    bridge: "__TAURI_INTERNALS__" in window,
  }));
  expect(facts).toEqual({ origin: "http://localhost:1421", marker: true, bridge: true });
});

test("its server is this build", async () => {
  const answer = await page.evaluate(async () => (await fetch("/api/version")).json());
  expect(answer.version).toBe(VERSION);
});

test("it opens on the races page", async () => {
  await page.goto("http://localhost:1421/");
  // No visible heading since the bar names the page; its name is still the page's `h1`.
  await expect(page.locator("h1").first()).toHaveText(/^(Versenyek|Események|Events)$/);
  await expect.poll(() => new URL(page.url()).pathname).toBe("/events");
});

test("pulling the page down from the top refreshes it", async () => {
  await page.goto("http://localhost:1421/");
  await expect(page.locator("h1").first()).toBeVisible();
  await page.evaluate(() => window.scrollTo(0, 0));
  const content = page.locator("main > div > div").first();
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", y = 0) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: 200, y }] });

  const requests: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.startsWith("/api/")) requests.push(request.url());
  });

  await touch("touchStart", 250);
  for (let y = 265; y <= 490; y += 15) await touch("touchMove", y);
  // The content follows the finger.
  await expect(content).toHaveAttribute("style", /translateY\((?!0px)/);
  await touch("touchEnd");
  await expect(page.locator("main .lucide-refresh-cw.animate-spin")).toBeVisible();
  // It loads the page's data again, then settles back.
  await expect.poll(() => requests.length, { timeout: 10_000 }).toBeGreaterThan(0);
  await expect(content).not.toHaveAttribute("style", /translateY/, { timeout: 15_000 });
});

test("a short pull springs back without refreshing", async () => {
  await page.goto("http://localhost:1421/");
  await expect(page.locator("h1").first()).toBeVisible();
  const content = page.locator("main > div > div").first();
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", y = 0) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: 200, y }] });
  await touch("touchStart", 250);
  for (let y = 260; y <= 320; y += 10) await touch("touchMove", y);
  await touch("touchEnd");
  await page.waitForTimeout(400);
  await expect(page.locator("main .lucide-refresh-cw.animate-spin")).toHaveCount(0);
  await expect(content).not.toHaveAttribute("style", /translateY/);
});
