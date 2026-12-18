/**
 * Signing in with Google by opening a real browser and catching it on the way back.
 *
 * **Not a popup**: RFC 8252 requires the system browser and Google enforces it, refusing an
 * embedded webview. The desktop popup worked only because its window is a webview Firebase was
 * persuaded to accept, leaving two fragile halves — an origin somebody has to keep authorised,
 * and a session handed back across window boundaries. Here the user sees their real browser, with
 * their Google session, password manager and second factor.
 *
 * Three hops:
 *
 * 1. **The app opens the browser** at Google, telling it to come back to
 *    `{this app's origin}/auth/callback` — the app's own HTTP server, which is why this needs no
 *    new infrastructure.
 * 2. **The browser lands on that server**, which serves `routes/auth.callback.tsx`. That page runs
 *    in *Chrome*, a different process sharing no storage, so it cannot sign in on the app's
 *    behalf: it posts the authorization code to the machine (`google_handoff.rs`).
 * 3. **The app window collects it**, exchanges the code through the deployment (which holds the
 *    client secret) and hands Google's ID token to Firebase. An ordinary session comes out.
 *
 * **What makes the loopback safe**, a loopback port being reachable by every other process on the
 * machine: **PKCE** — the verifier never leaves this window, so a stolen redirect is a code that
 * cannot be spent — and **`state`**, generated and checked here, so a code from somebody else's
 * sign-in planted in the handoff slot is discarded rather than adopted. Neither is enforced only
 * here: `google_oauth.rs` refuses a code with no verifier, and the handoff slot is loopback-only.
 */

import { GoogleAuthProvider, signInWithCredential } from "firebase/auth";

import { cloudBase } from "@/api/client";
import { openExternally } from "@/lib/openExternally";

import { requireAuth } from "./useAuth";

/** Google's authorization endpoint. */
const GOOGLE_AUTH = "https://accounts.google.com/o/oauth2/v2/auth";

/** Mirrors `steel_event::GOOGLE_OAUTH_PATH`. */
const CLOUD_OAUTH_PATH = "/api/auth/google";
/** Mirrors `steel_event::GOOGLE_HANDOFF_PATH`, on this machine. */
const HANDOFF_PATH = "/api/auth/google/handoff";
/** Mirrors `steel_event::google_oauth::CALLBACK_PATH`. */
export const CALLBACK_PATH = "/auth/callback";

/**
 * Where the PKCE verifier and the state wait while the browser is away.
 *
 * `sessionStorage` and not `localStorage`: this is one attempt by one window, and a verifier
 * left behind by an abandoned sign-in should not outlive the window that started it. The app
 * does not navigate away while waiting, so nothing needs it to survive a reload.
 */
const PENDING = "steel.googleLoopback";

interface Pending {
  verifier: string;
  state: string;
  redirectUri: string;
}

/** How long to keep asking the machine whether the browser has come back. */
const WAIT_MS = 300_000;
const POLL_MS = 1_000;

function randomUrlSafe(bytes: number): string {
  const raw = new Uint8Array(bytes);
  crypto.getRandomValues(raw);
  return base64Url(raw);
}

/** base64url without padding, which is what PKCE and OAuth both want. */
function base64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

async function challengeFor(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return base64Url(new Uint8Array(digest));
}

/** The client id, from the deployment. Public by design — it is in every page that uses one. */
async function clientId(): Promise<string> {
  const base = await cloudBase();
  if (!base) {
    throw new Error(
      "This machine has no deployment configured, so it cannot sign in with Google. " +
        "Choose one first, or sign in with an email address.",
    );
  }
  const res = await fetch(`${base}${CLOUD_OAUTH_PATH}`, { cache: "no-store" });
  if (!res.ok) {
    throw new Error(
      "This deployment does not offer Google sign-in from an app. " +
        "Sign in with an email address, or from another device.",
    );
  }
  const { client_id: id } = (await res.json()) as { client_id?: string };
  if (!id) throw new Error("The deployment returned no Google client id.");
  return id;
}

/**
 * Open the browser at Google. Returns once the browser has been asked to open, which is long
 * before anybody has signed in — [`collectGoogleSignIn`] is the other half.
 */
export async function startGoogleInTheSystemBrowser(): Promise<void> {
  const id = await clientId();
  const verifier = randomUrlSafe(32);
  const state = randomUrlSafe(16);
  // This window's own origin, which after `appOrigin` has run is the app's server. Taken from
  // the page rather than built from a constant, so a copy on another port asks to come back
  // to *its* port — and that port has to be among the client's registered redirect URIs.
  const redirectUri = `${window.location.origin}${CALLBACK_PATH}`;

  sessionStorage.setItem(PENDING, JSON.stringify({ verifier, state, redirectUri } as Pending));

  const url = new URL(GOOGLE_AUTH);
  url.searchParams.set("client_id", id);
  url.searchParams.set("redirect_uri", redirectUri);
  url.searchParams.set("response_type", "code");
  // `openid` is what makes Google return an ID token at all; the other two are what Firebase
  // fills a profile from. Nothing else is asked for: this is an identity, not permission to
  // act on somebody's Google account.
  url.searchParams.set("scope", "openid email profile");
  url.searchParams.set("code_challenge", await challengeFor(verifier));
  url.searchParams.set("code_challenge_method", "S256");
  url.searchParams.set("state", state);
  // No refresh token: the app has no use for offline access to Google, and asking for it
  // would add a consent screen line that is not true of what this does.
  url.searchParams.set("access_type", "online");
  // Somebody signing in to a race is often not on their own machine's default account, so
  // the account chooser is shown rather than whoever the browser last used.
  url.searchParams.set("prompt", "select_account");

  await openExternally(url.toString());
}

/**
 * Wait for the browser to come back, then finish the sign-in.
 *
 * Resolves when Firebase has a session — the same session any other flow produces. Rejects
 * with something worth showing if the exchange fails; a person who simply gave up in the
 * browser makes this time out, which is reported as its own thing rather than as a fault.
 */
export async function collectGoogleSignIn(): Promise<void> {
  const raw = sessionStorage.getItem(PENDING);
  if (!raw) throw new Error("No Google sign-in was started from this window.");
  const pending = JSON.parse(raw) as Pending;

  const deadline = Date.now() + WAIT_MS;
  while (Date.now() < deadline) {
    const handoff = await collectOnce();
    if (handoff) {
      // A code for a different sign-in — planted by something else on this machine, or left
      // by an attempt in another window. Discarded rather than adopted, which is the whole
      // job of `state`.
      if (handoff.state !== pending.state) {
        throw new Error("That sign-in did not belong to this window; nothing was changed.");
      }
      sessionStorage.removeItem(PENDING);
      const idToken = await exchange(handoff.code, pending);
      await signInWithCredential(requireAuth(), GoogleAuthProvider.credential(idToken));
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
  sessionStorage.removeItem(PENDING);
  throw new Error("The browser did not come back. Try again, or sign in with an email address.");
}

/** One look at the machine's handoff slot. Absent is the ordinary answer while waiting. */
async function collectOnce(): Promise<{ state: string; code: string } | null> {
  try {
    const res = await fetch(HANDOFF_PATH, { cache: "no-store" });
    if (!res.ok) return null;
    return (await res.json()) as { state: string; code: string } | null;
  } catch {
    // The machine is momentarily unreachable. The loop is the retry.
    return null;
  }
}

/** The deployment turns the code into Google's ID token; it holds the client secret. */
async function exchange(code: string, pending: Pending): Promise<string> {
  const base = await cloudBase();
  const res = await fetch(`${base}${CLOUD_OAUTH_PATH}/exchange`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      code,
      code_verifier: pending.verifier,
      redirect_uri: pending.redirectUri,
    }),
  });
  if (!res.ok) {
    // The deployment passes Google's own words through, and they name the actual fault —
    // an unregistered redirect URI, an expired code. Worth showing rather than flattening.
    throw new Error((await res.text()) || "The deployment could not complete the sign-in.");
  }
  const { id_token: idToken } = (await res.json()) as { id_token?: string };
  if (!idToken) throw new Error("The deployment returned no Google token.");
  return idToken;
}

/**
 * Hand a code to the machine. Called by the callback page, in the **browser**.
 *
 * Relative, because that page was served by the app's own server and so shares its origin —
 * which is also the only origin the machine will accept this from.
 */
export async function handOverToTheApp(state: string, code: string): Promise<void> {
  const res = await fetch(HANDOFF_PATH, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ state, code }),
  });
  if (!res.ok) {
    throw new Error(
      "This page could not reach steel on this machine. Is the app still running?",
    );
  }
}
