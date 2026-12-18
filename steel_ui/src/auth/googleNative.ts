/**
 * Google sign-in the way the platform does it, which on Android is the system account picker.
 *
 * # Why this exists beside the loopback flow
 *
 * `auth/googleLoopback.ts` works on a phone — it opens Chrome, the person signs in, the code
 * comes back to the server inside the APK. What it does not do is feel like a phone. The app
 * disappears, a browser tab appears with the Android status bar over it, and afterwards there
 * is a tab left behind that cannot close itself because no script opened it.
 *
 * Android's **Credential Manager** is the native answer: a bottom sheet listing the accounts
 * already on the device, one tap, no browser, nothing left over. It hands back a Google ID
 * token — which is exactly what the loopback flow works so hard to obtain — so everything from
 * there is unchanged. `signInWithCredential`, an ordinary Firebase session, nothing downstream
 * any the wiser.
 *
 * That is the shape worth noticing: the two flows differ only in how the ID token is *got*.
 * The ending is shared, which is why having both costs little.
 *
 * # What it needs, and what happens when it is not there
 *
 * Credential Manager verifies the calling application, so Google has to know it: an Android
 * OAuth client in the project registered against the package name **and the signing key's
 * SHA-1**. That last part has a consequence worth writing down — a locally built APK is signed
 * with a different key from the shipped one, so a build that works on a developer's phone can
 * fail on a released one and the other way round.
 *
 * It also needs Play Services, which a de-Googled phone has not got.
 *
 * Neither is a failure worth showing somebody. Both mean *this* way of signing in is not
 * available on *this* device, and the loopback flow still is — so this reports that it could
 * not be used and the caller falls back. A person signing in should not have to know which of
 * two mechanisms their phone supports.
 */

import { GoogleAuthProvider, signInWithCredential } from "firebase/auth";

import { cloudBase } from "@/api/client";

import { requireAuth } from "./useAuth";

/** Mirrors `steel_event::GOOGLE_OAUTH_PATH`. */
const CLOUD_OAUTH_PATH = "/api/auth/google";

/**
 * Raised when the native picker cannot be used on this device.
 *
 * Its own type so the caller can tell "not available here" from "the sign-in failed", which
 * need opposite responses: the first falls back silently, the second is somebody's answer.
 */
export class NativeSignInUnavailable extends Error {
  constructor(readonly because: string) {
    super(`the native Google sign-in cannot be used here (${because})`);
    this.name = "NativeSignInUnavailable";
  }
}

/**
 * The OAuth client id, from the deployment.
 *
 * The same one the loopback flow uses, and deliberately so: Credential Manager wants a **web**
 * client id as its `serverClientId` — the audience the ID token is minted for — and that is
 * what `GOOGLE_OAUTH_CLIENT_ID` is. The Android client registered against the signing key is a
 * separate entry that Google matches on its own; the app never names it.
 */
async function clientId(): Promise<string> {
  const base = await cloudBase();
  if (!base) throw new NativeSignInUnavailable("no deployment is configured on this machine");
  const res = await fetch(`${base}${CLOUD_OAUTH_PATH}`, { cache: "no-store" });
  if (!res.ok) throw new NativeSignInUnavailable("this deployment does not offer Google sign-in");
  const { client_id: id } = (await res.json()) as { client_id?: string };
  if (!id) throw new NativeSignInUnavailable("the deployment returned no client id");
  return id;
}

/**
 * Sign in through the platform's own picker.
 *
 * Throws [`NativeSignInUnavailable`] when the mechanism is missing rather than when the
 * sign-in failed, so a caller can fall back without swallowing a real refusal. Anything else —
 * a person dismissing the sheet, a network failure — is raised as itself.
 */
export async function signInWithTheNativePicker(): Promise<void> {
  const id = await clientId();

  let tokens;
  try {
    const { signIn } = await import("@choochmeque/tauri-plugin-google-auth-api");
    tokens = await signIn({
      clientId: id,
      // `native` is Credential Manager. The plugin's other mode is an OAuth2 web flow that
      // wants a client secret in the application, which is the thing steel deliberately keeps
      // on the deployment — see `google_oauth.rs`. Never that one.
      flowType: "native",
      // `openid` is what makes Google mint an ID token at all; the other two are what Firebase
      // fills a profile from. Nothing further: this is an identity, not permission to act on
      // somebody's Google account.
      scopes: ["openid", "email", "profile"],
    });
  } catch (error) {
    // The plugin cannot tell "no Play Services" from "no matching Android client" from "the
    // SHA-1 is not registered" in a way worth branching on, and the answer to all three is the
    // same: use the other flow. A dismissal is the case that must *not* be swallowed, and it
    // is recognisable — Credential Manager says so in as many words.
    const text = error instanceof Error ? error.message : String(error);
    if (/cancel|dismiss|user.?declin/i.test(text)) throw error;
    throw new NativeSignInUnavailable(text.slice(0, 200));
  }

  if (!tokens.idToken) {
    // An access token without an ID token is no use here: Firebase is being asked who this
    // person is, not for permission to call Google on their behalf.
    throw new NativeSignInUnavailable("the picker returned no ID token");
  }

  await signInWithCredential(requireAuth(), GoogleAuthProvider.credential(tokens.idToken));
}
