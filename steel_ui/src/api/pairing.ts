import axios from "axios";
import { signInWithCustomToken } from "firebase/auth";

import { getFirebaseAuth } from "@/firebase";

import { apis, cloudBase } from "./client";

/**
 * Signing in where Google will not sign anybody in.
 *
 * The Android app and a browser on a venue machine's network address cannot use Google —
 * see `auth/surface.ts` for whose rules those are. So the sign-in happens in an ordinary
 * browser on the deployment's own domain, and this is how the result gets back here.
 *
 * The device makes a secret, sends only its hash, and shows a short code. Somebody signs in
 * elsewhere and types that code. The device then presents the secret and receives a Firebase
 * **custom token**, which it exchanges for an ordinary session — after which nothing in the
 * application knows a pairing happened.
 *
 * **The secret never leaves this device.** That is what makes the code safe to be short
 * enough to read out: overhearing it, or guessing it, gets nobody a session, because
 * collecting needs the secret and only the device that started the pairing has it.
 *
 * Always against the **cloud**, never the local machine: pairing needs the key that mints
 * tokens, and that key is on one server. A venue machine has no pairing to offer and its
 * copy of these routes does not exist.
 */

export const PAIRING_PATH = "/api/auth/pairing";

/**
 * Where the cloud is, from here.
 *
 * Neither surface that needs pairing can assume the ordinary answer. A relative request from
 * the Android app goes to its own bundle, and one from a venue browser goes to the **venue
 * machine** — which has no pairing routes and must not have them, since it would need the
 * key that mints sessions. Both have to reach the one server that does.
 *
 * It now lives in `api/client` beside the other two addresses, because the same question is
 * asked by the app's event list and by the routing that decides which server answers for an
 * event. Re-exported here so that this module still reads as the place the requirement is
 * explained, and so its callers are unchanged.
 */
export { cloudBase, forgetCloudBase } from "./client";

/**
 * The two calls a device with **no session** makes, sent straight to the cloud.
 *
 * A bare axios rather than `apis.online`: that instance attaches a Firebase token and waits
 * for the auth state to settle before every request, and a device that is trying to *get* a
 * session has neither. Nothing here is authenticated — starting a pairing needs nothing, and
 * collecting is guarded by the secret.
 */
async function ask<T>(
  method: "get" | "post",
  path: string,
  options: { body?: unknown; headers?: Record<string, string> } = {},
): Promise<T> {
  const base = await cloudBase();
  const response = await axios.request<T>({
    method,
    url: `${base}${path}`,
    data: options.body,
    headers: options.headers,
  });
  // The same refusal `api/client.ts` applies to every other request, repeated here because
  // this one deliberately does not go through that instance. A server that does not offer
  // pairing used to answer these with **200 and the web page**, which parses as nothing and
  // would have put an undefined code on screen for somebody to read out. Servers no longer
  // do that; one on an older build still does.
  const kind = String(response.headers?.["content-type"] ?? "");
  if (kind.includes("html")) {
    throw new Error("this server does not offer signing in from another device");
  }
  return response.data;
}

/** Mirrors `steel_event::pairing_http::VERIFIER_HEADER`. */
const VERIFIER_HEADER = "X-Steel-Pairing-Verifier";

export interface PairingStarted {
  code: string;
  expires_at: string;
  expires_in_seconds: number;
}

export type PairingState =
  | { state: "waiting" }
  | { state: "ready"; custom_token: string; uid: string }
  | { state: "gone" };

export interface DeviceDescription {
  kind: string;
  name: string;
}

/** What a pairing looks like while it is in progress, held by the screen showing it. */
export interface Pairing {
  code: string;
  verifier: string;
  expiresAt: number;
}

/**
 * A secret only this device will ever hold.
 *
 * `crypto.getRandomValues` rather than `Math.random`, which is not unpredictable and is
 * exactly the sort of thing that is fine until it is the only thing guarding a session.
 */
function makeVerifier(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** SHA-256, hex — the same shape `steel_event::pairing::hash_of` produces. */
async function hashOf(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Ask the cloud for a pairing. Returns the code to show and the secret to keep. */
export async function startPairing(device: DeviceDescription): Promise<Pairing> {
  const verifier = makeVerifier();
  const data = await ask<PairingStarted>("post", PAIRING_PATH, {
    body: { verifier_hash: await hashOf(verifier), device },
  });
  return {
    code: data.code,
    verifier,
    expiresAt: Date.now() + data.expires_in_seconds * 1000,
  };
}

/**
 * Ask whether anybody has approved it yet.
 *
 * The secret goes in a header rather than the path, so it stays out of access logs, proxy
 * logs and browser history — all three of which keep URLs.
 */
export async function askAboutPairing(pairing: Pairing): Promise<PairingState> {
  return ask<PairingState>("get", `${PAIRING_PATH}/${encodeURIComponent(pairing.code)}`, {
    headers: { [VERIFIER_HEADER]: pairing.verifier },
  });
}

/**
 * Wait for it, and sign in when it arrives.
 *
 * Polls rather than holding a connection open: this runs on a phone in somebody's pocket
 * and on a laptop at a finish, and a socket that dropped while the screen was off is a
 * sign-in that never completes with nothing to show for it. Asking again costs one small
 * request every few seconds for a few minutes.
 */
export async function waitForPairing(
  pairing: Pairing,
  options: { signal?: AbortSignal; everySeconds?: number } = {},
): Promise<"signed-in" | "expired" | "cancelled"> {
  const every = (options.everySeconds ?? 3) * 1000;
  for (;;) {
    if (options.signal?.aborted) return "cancelled";
    if (Date.now() > pairing.expiresAt) return "expired";

    const state = await askAboutPairing(pairing);
    if (state.state === "ready") {
      const auth = getFirebaseAuth();
      if (!auth) throw new Error("Firebase Auth is unavailable here");
      // The one line the whole exchange exists for. From here the session is an ordinary
      // Firebase one: `onAuthStateChanged` fires, tokens refresh, every request is signed
      // the same way as after any other sign-in.
      await signInWithCustomToken(auth, state.custom_token);
      return "signed-in";
    }
    if (state.state === "gone") return "expired";

    await new Promise((resolve) => setTimeout(resolve, every));
  }
}

/** What the approval page shows about a code before anybody approves it. */
export interface PairingRequest {
  code: string;
  device: DeviceDescription;
  expires_at: string;
}

export async function describePairing(code: string): Promise<PairingRequest> {
  const { data } = await apis.online.get<PairingRequest>(
    `${PAIRING_PATH}/${encodeURIComponent(code)}/request`,
  );
  return data;
}

/** Hand this signed-in account to whoever is holding the code. */
export async function approvePairing(code: string): Promise<void> {
  await apis.online.post(`${PAIRING_PATH}/approve`, { code });
}

/** `H7K2QXAB` shown as `H7K2-QXAB`, which is how it gets read out and typed back. */
export function readable(code: string): string {
  return code.length === 8 ? `${code.slice(0, 4)}-${code.slice(4)}` : code;
}
