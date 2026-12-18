// What both suites share: the build's version, the test account, and how to read a page's
// Firebase session. docs/TESTING_THE_APP.md, "Automated runs".
import { existsSync, readFileSync } from "node:fs";

/** The workspace version: what `/api/version` of a build from this tree must say. */
// Anywhere in the section, not only on its first line: `license` came to stand before it.
export const VERSION = /\[workspace\.package\][^[]*?\nversion = "([^"]+)"/.exec(
  readFileSync(new URL("../Cargo.toml", import.meta.url), "utf8"),
)[1];

/** The application's name as its windows show it — `steel_ui/src/lib/brand.ts`. */
export const APP_NAME = /APP_NAME = "([^"]+)"/.exec(
  readFileSync(new URL("../steel_ui/src/lib/brand.ts", import.meta.url), "utf8"),
)[1];

/** Where the cloud the apps are pointed at answers, as the test machine reaches it. */
export const CLOUD = process.env.STEEL_TEST_CLOUD ?? "http://127.0.0.1:5174";

/**
 * The email-and-password account the sign-in tests use, or `null` when none is configured —
 * the tests that need one are skipped rather than failed. From `STEEL_TEST_EMAIL` and
 * `STEEL_TEST_PASSWORD`, else from the `KEY=value` file at `STEEL_TEST_SECRETS`
 * (default `/fast/apptest/secrets.env`). Never committed.
 */
export function testAccount() {
  const file = process.env.STEEL_TEST_SECRETS ?? "/fast/apptest/secrets.env";
  const fromFile = existsSync(file)
    ? Object.fromEntries(
        readFileSync(file, "utf8")
          .split("\n")
          .map((line) => line.trim())
          .filter((line) => line && !line.startsWith("#") && line.includes("="))
          .map((line) => [line.slice(0, line.indexOf("=")).trim(), line.slice(line.indexOf("=") + 1).trim()]),
      )
    : {};
  const email = process.env.STEEL_TEST_EMAIL ?? fromFile.STEEL_TEST_EMAIL;
  const password = process.env.STEEL_TEST_PASSWORD ?? fromFile.STEEL_TEST_PASSWORD;
  return email && password ? { email, password } : null;
}

/**
 * Runs in the page: the signed-in Firebase user as persistence holds it (`src/firebase.ts` —
 * IndexedDB first, localStorage behind it), or `null`. Self-contained, because it is shipped
 * to the page as source by both WebDriver and Playwright.
 */
export async function firebaseSessionInPage() {
  const pick = (value) =>
    value && value.uid ? { uid: value.uid, email: value.email ?? null, token: value.stsTokenManager?.accessToken ?? null } : null;
  const fromIndexedDb = await new Promise((resolve) => {
    const open = indexedDB.open("firebaseLocalStorageDb");
    open.onerror = () => resolve(null);
    open.onsuccess = () => {
      const db = open.result;
      if (!db.objectStoreNames.contains("firebaseLocalStorage")) return resolve(null);
      const all = db.transaction("firebaseLocalStorage", "readonly").objectStore("firebaseLocalStorage").getAll();
      all.onerror = () => resolve(null);
      all.onsuccess = () => resolve(all.result.map((row) => pick(row.value)).find(Boolean) ?? null);
    };
  });
  if (fromIndexedDb) return fromIndexedDb;
  for (let i = 0; i < localStorage.length; i += 1) {
    const key = localStorage.key(i);
    if (key?.startsWith("firebase:authUser:")) return pick(JSON.parse(localStorage.getItem(key)));
  }
  return null;
}

/** `GET /api/me` at `origin` with a Firebase ID token: who that server takes the token for. */
export async function whoAmI(origin, token) {
  const response = await fetch(`${origin}/api/me`, { headers: { authorization: `Bearer ${token}` } });
  return { status: response.status, body: response.ok ? await response.json() : null };
}
