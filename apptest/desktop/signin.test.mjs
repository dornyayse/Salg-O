// Signing in inside the Linux window: email and password against the real Firebase project, and
// Google as far as Google's own page — the part a test cannot drive (docs/TESTING_THE_APP.md,
// "Automated runs"). Each test launches a fresh window, so each starts signed out.
import { afterEach, test } from "node:test";
import assert from "node:assert/strict";

import { CLOUD, firebaseSessionInPage, testAccount, whoAmI } from "../shared.mjs";
import { launchApp, ORIGIN, keepEvidence } from "./app.mjs";

// A failure's screenshot and overlays, for the stable gate's artifact (`keepEvidence`).
afterEach(async (t) => {
  if (t.passed === false && app?.browser) await keepEvidence(app.browser, `signin-${t.name}`);
});

const account = testAccount();
let app;
afterEach(async () => {
  await app?.close();
  app = undefined;
});

const session = () => app.browser.execute(firebaseSessionInPage);

test("email sign-in: the window, its machine and the cloud all know who signed in", { skip: !account && "no test account (STEEL_TEST_SECRETS)" }, async () => {
  app = await launchApp();
  const { browser } = app;
  await browser.url(`${ORIGIN}/login`);
  assert.equal(await session(), null, "a fresh window starts signed out");

  const email = await browser.$("#login-email");
  await email.waitForDisplayed({ timeout: 30_000 });
  await email.setValue(account.email);
  await (await browser.$("#login-password")).setValue(account.password);
  await (await browser.$("form button[type=submit]")).click();

  await browser.waitUntil(async () => (await session())?.email === account.email, {
    timeout: 20_000,
    timeoutMsg: "Firebase never held a session for the test account",
  });
  const signedIn = await session();
  // The page leaves the sign-in form behind.
  await browser.waitUntil(async () => !(await browser.getUrl()).includes("/login"), { timeout: 10_000 });

  // The same token is accepted by the machine's own server and by the cloud, as the same person.
  const here = await whoAmI(ORIGIN, signedIn.token);
  assert.equal(here.status, 200, "the machine refused the window's token");
  assert.equal(here.body.uid, signedIn.uid);
  const cloud = await whoAmI(CLOUD, signedIn.token);
  assert.equal(cloud.status, 200, "the cloud refused the window's token");
  assert.equal(cloud.body.uid, signedIn.uid);
});

test("Google on the desktop: the default browser is sent to the deployment's page, and a hand-off for another window is refused", async () => {
  app = await launchApp();
  const { browser } = app;
  await browser.url(`${ORIGIN}/login`);
  // A first page load in a cold container, with software rendering, takes longer than
  // WebdriverIO's few seconds of patience.
  const google = await browser.$("button*=Google");
  await google.waitForClickable({ timeout: 30_000 });
  await google.click();

  // The app hands the system browser the deployment's own sign-in page (`auth/googleDesktop.ts`).
  await browser.waitUntil(async () => app.opened().length > 0, {
    timeout: 10_000,
    timeoutMsg: "nothing was opened in the system browser",
  });
  const opened = new URL(app.opened()[0]);
  assert.equal(opened.origin, new URL(CLOUD).origin);
  assert.equal(opened.pathname, "/desktop-sign-in");
  assert.ok((opened.searchParams.get("state") ?? "").length >= 16, "no state, or a guessable one");
  assert.equal(opened.searchParams.get("return"), `${ORIGIN}/auth/desktop-callback`);
  const page = await fetch(opened);
  assert.equal(page.status, 200, "the deployment's sign-in page did not load");

  // Somebody else's sign-in arriving at this machine: the window collects it, sees the state is
  // not its own, and changes nothing.
  const handoff = await fetch(`${ORIGIN}/api/auth/google/desktop-handoff`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ state: "not-this-windows-state", id_token: "not-a-token" }),
  });
  assert.ok(handoff.ok, `the hand-off was refused from loopback (${handoff.status})`);
  await browser.waitUntil(
    async () => (await browser.execute(() => document.body.innerText)).includes("did not belong to this window"),
    { timeout: 10_000, timeoutMsg: "the window did not report the foreign hand-off" },
  );
  assert.equal(await session(), null, "a foreign hand-off signed the window in");
});
