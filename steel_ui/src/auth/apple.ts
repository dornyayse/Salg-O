/**
 * **Sign in with Apple** — the same places Google signs in, by the same routes where they can be
 * shared (`auth/surface.ts` decides which).
 *
 * - **The website** (and a venue browser on an origin Firebase accepts): Apple's popup.
 * - **The desktop app and the Android app**: the system browser at the deployment's
 *   `/desktop-sign-in`, and back over loopback (`auth/googleDesktop.ts`). What comes back is
 *   not Apple's ID token, which carries a nonce only that page knows and cannot be replayed
 *   into this window's Firebase, but a Firebase custom token the deployment mints for the
 *   person who just signed in there (`steel_event::handoff_token`).
 * - **A venue browser on a network address**: not offered, as Google is not — Apple accepts
 *   no sign-in from an address that is not a registered domain.
 *
 * Firebase's Apple provider, set up with the Services ID `hu.dornyayse.steel.web`; it is in the
 * free tier with Google and email, so it costs nothing per user.
 */
import { OAuthProvider, reauthenticateWithPopup, revokeAccessToken, signInWithPopup, type User } from "firebase/auth";

import { collectDesktopSignIn, startDesktopSignIn } from "@/auth/googleDesktop";
import { googleFlow } from "@/auth/surface";
import { requireAuth } from "@/auth/useAuth";

export type AppleFlow = { kind: "popup" } | { kind: "desktop-page" } | { kind: "unavailable"; because: "origin" | "starting" };

/** Where Apple can be offered, and how: Google's answer, with Android sent to the deployment's page. */
export function appleFlow(): AppleFlow {
  const google = googleFlow();
  switch (google.kind) {
    case "popup":
      return { kind: "popup" };
    case "desktop-page":
    case "native-then-browser":
    case "system-browser":
      return { kind: "desktop-page" };
    case "unavailable":
      return { kind: "unavailable", because: google.because === "starting" ? "starting" : "origin" };
  }
}

export function appleProvider(): OAuthProvider {
  const provider = new OAuthProvider("apple.com");
  provider.addScope("email");
  provider.addScope("name");
  return provider;
}

/** Signs in with Apple wherever this page is; registration too, as with Google. */
export async function signInWithApple(): Promise<void> {
  const flow = appleFlow();
  if (flow.kind === "popup") {
    await signInWithPopup(requireAuth(), appleProvider());
    return;
  }
  if (flow.kind === "desktop-page") {
    await startDesktopSignIn("apple");
    await collectDesktopSignIn();
    return;
  }
  throw Object.assign(new Error("Apple sign-in is not available here."), { code: `steel/google-${flow.because}` });
}

/** Whether this account signs in with Apple. */
export function usesApple(user: User | null | undefined): boolean {
  return Boolean(user?.providerData.some((p) => p.providerId === "apple.com"));
}

/**
 * **Apple's half of deleting an account**: Apple requires an app that offers Sign in with
 * Apple to revoke the person's Apple tokens when their account is deleted. Asking Apple once
 * more for a token to revoke is the only way to have one, so this is a popup: where there is
 * no popup (the apps), the person is sent to the website to delete instead.
 */
export async function revokeApple(user: User): Promise<void> {
  const result = await reauthenticateWithPopup(user, appleProvider());
  const token = OAuthProvider.credentialFromResult(result)?.accessToken;
  if (token) await revokeAccessToken(requireAuth(), token);
}
