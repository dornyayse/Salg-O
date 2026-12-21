/**
 * Google sign-in for the desktop app, through the deployment's own page.
 *
 * Three hops, each in the place that can do it:
 *
 * 1. The app's window opens the **default browser** at the deployment's
 *    [`DESKTOP_SIGN_IN_PATH`], with a fresh `state` and where to come back to.
 * 2. That page is on the deployment's domain, which Firebase accepts, so it signs in with
 *    Google's ordinary popup — in a Firebase instance of its own, held in memory, so the
 *    browser's own steel session is neither used nor changed — and sends the browser to this
 *    machine's [`DESKTOP_CALLBACK_PATH`] with Google's ID token in the fragment.
 * 3. That page, served by this machine, posts the token to the machine
 *    (`steel_event::google_handoff`, desktop slot); the window collects it, checks `state`
 *    and gives it to Firebase.
 *
 * The desktop's own route end to end. The cloud's sign-in, the Android picker and the
 * loopback flow Android falls back to (`googleLoopback.ts`) share none of it.
 */

import { GoogleAuthProvider, signInWithCredential, signInWithCustomToken } from "firebase/auth";

import { requireAuth } from "@/auth/useAuth";
import { openExternally } from "@/lib/openExternally";

/** The deployment's page that signs the desktop app in. */
export const DESKTOP_SIGN_IN_PATH = "/desktop-sign-in";
/** Where that page sends the browser back to, on this machine. */
export const DESKTOP_CALLBACK_PATH = "/auth/desktop-callback";
/** Mirrors `steel_event::GOOGLE_DESKTOP_HANDOFF_PATH`. */
const HANDOFF_PATH = "/api/auth/google/desktop-handoff";

const PENDING = "steel.google.desktop";
const WAIT_MS = 300_000;
const POLL_MS = 1_000;

function randomState(): string {
  const raw = new Uint8Array(16);
  crypto.getRandomValues(raw);
  return Array.from(raw, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Which deployment's page: the one chosen on this machine, else the first real one. */
async function deployment(): Promise<string> {
  const { invoke } = await import("@tauri-apps/api/core");
  const base = await invoke<string | null>("desktop_sign_in_cloud");
  if (!base) throw new Error("No deployment is known to sign in with. Sign in with an email address.");
  return base.replace(/\/+$/, "");
}

/**
 * Open the default browser at the deployment's page. Returns as soon as it is open.
 * `provider` is which button the page offers: Google, or Apple (`auth/apple.ts`).
 */
export async function startDesktopSignIn(provider: "google" | "apple" = "google"): Promise<void> {
  const base = await deployment();
  const state = randomState();
  sessionStorage.setItem(PENDING, state);
  const url = new URL(`${base}${DESKTOP_SIGN_IN_PATH}`);
  url.searchParams.set("state", state);
  url.searchParams.set("return", `${window.location.origin}${DESKTOP_CALLBACK_PATH}`);
  if (provider !== "google") url.searchParams.set("provider", provider);
  await openExternally(url.toString());
}

/** Wait for the browser to hand the sign-in back, then sign this window in with it. */
export async function collectDesktopSignIn(): Promise<void> {
  const state = sessionStorage.getItem(PENDING);
  if (!state) throw new Error("No Google sign-in was started from this window.");
  const deadline = Date.now() + WAIT_MS;
  while (Date.now() < deadline) {
    const handoff = await collectOnce();
    if (handoff) {
      if (handoff.state !== state) {
        throw new Error("That sign-in did not belong to this window; nothing was changed.");
      }
      sessionStorage.removeItem(PENDING);
      // Apple's comes back as a session the deployment minted; Google's as its own token.
      if (handoff.custom_token) await signInWithCustomToken(requireAuth(), handoff.custom_token);
      else await signInWithCredential(requireAuth(), GoogleAuthProvider.credential(handoff.id_token ?? ""));
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
  sessionStorage.removeItem(PENDING);
  throw new Error("The browser did not come back. Try again, or sign in with an email address.");
}

interface Handoff {
  state: string;
  id_token?: string;
  custom_token?: string;
}

async function collectOnce(): Promise<Handoff | null> {
  try {
    const res = await fetch(HANDOFF_PATH, { cache: "no-store" });
    if (!res.ok) return null;
    return (await res.json()) as Handoff | null;
  } catch {
    return null;
  }
}

/** Step 3: the browser, back on this machine, posts what the deployment's page sent. */
export async function handOverToTheDesktop(state: string, carried: { idToken?: string; customToken?: string }): Promise<void> {
  const res = await fetch(HANDOFF_PATH, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ state, id_token: carried.idToken, custom_token: carried.customToken }),
  });
  if (!res.ok) throw new Error((await res.text()) || `the app answered ${res.status}`);
}

/**
 * Whether the deployment's page may send a token to `url`: this machine's callback, and only
 * that — a token is an identity for an hour, and anywhere else would be handing it away.
 */
export function isDesktopReturn(url: string): boolean {
  try {
    const parsed = new URL(url);
    return (
      parsed.protocol === "http:" &&
      ["localhost", "127.0.0.1", "[::1]"].includes(parsed.hostname) &&
      parsed.pathname === DESKTOP_CALLBACK_PATH &&
      !parsed.search &&
      !parsed.hash &&
      !parsed.username &&
      !parsed.password
    );
  } catch {
    return false;
  }
}
