// Signing in inside the APK with email and password against the real Firebase project. Google on
// Android goes through the platform's account picker, which a test cannot drive.
// docs/TESTING_THE_APP.md, "Automated runs".
import { _android, type AndroidDevice, type Page } from "playwright";
import { expect, test } from "@playwright/test";

import { CLOUD, firebaseSessionInPage, testAccount, whoAmI } from "../shared.mjs";

const PACKAGE = "hu.dornyayse.steel";
const account = testAccount();

let device: AndroidDevice;
let page: Page;

test.beforeAll(async () => {
  // Longer than a test: on a freshly booted emulator Playwright first installs its own helper
  // on the phone, and the app starts cold.
  test.setTimeout(180_000);
  test.skip(!account, "no test account (STEEL_TEST_SECRETS)");
  // `STEEL_TEST_DEVICE` names one when several are attached — a build machine's emulator beside
  // somebody's own.
  const wanted = process.env.STEEL_TEST_DEVICE;
  const devices = (await _android.devices()).filter((d) => !wanted || d.serial() === wanted);
  test.skip(devices.length === 0, wanted ? `no device ${wanted} on adb` : "no emulator or phone on adb");
  device = devices[0];
  // Everything the app holds goes, its session with it, so the test starts signed out. A test
  // device only: this is the phone's database too.
  await device.shell(`pm clear ${PACKAGE}`);
  await device.shell(`monkey -p ${PACKAGE} -c android.intent.category.LAUNCHER 1`);
  page = await (await device.webView({ pkg: PACKAGE }, { timeout: 90_000 })).page();
  await expect.poll(() => page.url(), { timeout: 60_000 }).toMatch(/^http:\/\/localhost:1421\//);
});

test.afterAll(async () => {
  await device?.close();
});

test("email sign-in: the phone and the cloud both know who signed in", async () => {
  await page.goto("http://localhost:1421/login");
  expect(await page.evaluate(firebaseSessionInPage)).toBeNull();

  await page.locator("#login-email").fill(account!.email);
  await page.locator("#login-password").fill(account!.password);
  await page.locator("form button[type=submit]").click();

  await expect
    .poll(async () => (await page.evaluate(firebaseSessionInPage))?.email, { timeout: 20_000 })
    .toBe(account!.email);
  await expect(page).not.toHaveURL(/\/login/, { timeout: 10_000 });
  const signedIn = (await page.evaluate(firebaseSessionInPage))!;

  // The phone's own server, asked from its own page.
  const here = await page.evaluate(async (token) => {
    const response = await fetch("/api/me", { headers: { authorization: `Bearer ${token}` } });
    return { status: response.status, body: response.ok ? await response.json() : null };
  }, signedIn.token);
  expect(here.status).toBe(200);
  expect(here.body.uid).toBe(signedIn.uid);

  // And the cloud, which takes the same token as the same person.
  const cloud = await whoAmI(CLOUD, signedIn.token);
  expect(cloud.status).toBe(200);
  expect(cloud.body.uid).toBe(signedIn.uid);
});
