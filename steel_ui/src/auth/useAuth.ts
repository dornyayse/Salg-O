import { onAMachine } from "@/lib/environment";
import {
  createUserWithEmailAndPassword,
  GoogleAuthProvider,
  isSignInWithEmailLink,
  onAuthStateChanged,
  sendSignInLinkToEmail,
  signInWithEmailAndPassword,
  signInWithEmailLink,
  signInWithPopup,
  signOut,
  updateProfile,
  type User,
} from "firebase/auth";
import { useEffect, useState } from "react";

import { rememberSignedIn } from "@/auth/hint";
import { collectDesktopSignIn, startDesktopSignIn } from "@/auth/googleDesktop";
import { collectGoogleSignIn, startGoogleInTheSystemBrowser } from "@/auth/googleLoopback";
import { NativeSignInUnavailable, signInWithTheNativePicker } from "@/auth/googleNative";
import { googleFlow } from "@/auth/surface";
import { getFirebaseAuth } from "@/firebase";

/**
 * Tracks the current Firebase user, updating on sign-in/out.
 *
 * During SSR there is no auth instance, so this reports "signed out, still loading":
 * the server renders the signed-out view and the real state arrives on the client once
 * `onAuthStateChanged` fires. Keeping `loading` true initially means the server render
 * and the first client render agree, so hydration does not mismatch.
 */
/** How long a machine's page waits for Firebase to say who is signed in. */
const AUTH_WAIT_MS = 4_000;

export function useAuthUser() {
  const [user, setUser] = useState<User | null>(() => getFirebaseAuth()?.currentUser ?? null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    const auth = getFirebaseAuth();
    if (!auth) {
      return;
    }
    // **On a machine, not for ever.** With a lapsed token Firebase renews it before it says who
    // is signed in, and on a network that neither answers nor fails that is half a minute of
    // nothing — on an app whose races are on its own disk. After a few seconds the page goes
    // on as nobody: the machine's own operator opens its races, and the account arrives when
    // Firebase does.
    const giveUp = onAMachine() ? setTimeout(() => setLoading(false), AUTH_WAIT_MS) : undefined;
    const stop = onAuthStateChanged(auth, (u) => {
      clearTimeout(giveUp);
      setUser(u);
      setLoading(false);
      // Remembered so the next page load can paint the right nav immediately instead
      // of waiting for this callback again.
      rememberSignedIn(Boolean(u));
    });
    return () => {
      clearTimeout(giveUp);
      stop();
    };
  }, []);

  return { user, loading };
}

/** The auth instance, throwing outside the browser. Every function below is triggered
 *  by a user gesture, so they only ever run on the client.
 *
 *  Exported for `auth/googleLoopback.ts`, which finishes a sign-in this file dispatched. */
export function requireAuth() {
  const auth = getFirebaseAuth();
  if (!auth) {
    throw new Error("Firebase Auth is unavailable on the server");
  }
  return auth;
}

/** Email/password sign-in. */
export function signIn(email: string, password: string) {
  return signInWithEmailAndPassword(requireAuth(), email, password);
}

/**
 * Create an account with email/password, optionally setting a display name.
 *
 * Firebase signs the new user in as a side effect, so callers do not sign in again.
 */
export async function register(email: string, password: string, displayName?: string) {
  const credential = await createUserWithEmailAndPassword(requireAuth(), email, password);
  if (displayName) {
    await updateProfile(credential.user, { displayName });
  }
  return credential;
}

/**
 * Raised where Google sign-in cannot be offered at all, rather than where it failed.
 *
 * A distinct type because the two need different words: a failure is "try again", and this
 * is "not from here, use one of these instead". `authErrorId` maps it like a Firebase code
 * so every screen that already renders auth errors renders this one too.
 */
export class GoogleUnavailable extends Error {
  readonly code: string;

  constructor(readonly because: "origin" | "webview" | "starting") {
    super(`Google sign-in is not available here (${because})`);
    this.name = "GoogleUnavailable";
    this.code = `steel/google-${because}`;
  }
}

/**
 * Google sign-in. Doubles as registration: Firebase creates the account on first use, so
 * there is no separate Google "sign up" path.
 *
 * One line of dispatch, and then four flows that share nothing but the provider. Which one
 * applies is decided in `auth/surface.ts`, where the reasoning about the four places this
 * page runs in lives; this file is only what each of them does.
 */
export async function signInWithGoogle(): Promise<void> {
  const flow = googleFlow();
  switch (flow.kind) {
    case "popup":
      return signInThroughABrowserPopup();
    case "system-browser":
      return signInThroughTheSystemBrowser();
    case "desktop-page":
      return signInThroughTheDeploymentsPage();
    case "native-then-browser":
      return signInWithThePlatformPicker();
    case "unavailable":
      throw new GoogleUnavailable(flow.because);
  }
}

/**
 * The cloud, and a browser on the machine itself.
 *
 * An ordinary popup on an origin Firebase accepts. The page keeps its state, which matters
 * on a form somebody has half filled in.
 */
async function signInThroughABrowserPopup(): Promise<void> {
  await signInWithPopup(requireAuth(), provider());
}

/**
 * The Android app, when its own account picker cannot be used (`signInWithThePlatformPicker`).
 *
 * The system browser signs the person in and the result comes back over loopback to the app's
 * own server — see `auth/googleLoopback.ts` for the three hops and what makes them safe. This
 * replaced a popup that worked on the desktop and could never work on Android, because Google
 * refuses a webview whatever origin it is on.
 *
 * Two calls rather than one, and the wait is the reason: opening the browser returns
 * immediately, and then somebody is away in another application for as long as it takes them.
 * The caller shows that state instead of appearing to have hung.
 */
async function signInThroughTheSystemBrowser(): Promise<void> {
  // No fallback. A browser that could not be reached — no deployment to ask for a client id,
  // nothing registered for a URL — is said as such: the desktop once fell back to a sign-in
  // window of its own here, quietly, which is the window people did not want.
  await startGoogleInTheSystemBrowser();
  // Past this point the browser is open and the person is signing in there.
  await collectGoogleSignIn();
}


/**
 * The desktop app: the default browser, at the deployment's own sign-in page for it, and back
 * over loopback — `auth/googleDesktop.ts`. Needs no deployment chosen on the machine: the
 * production one signs it in when none is.
 */
async function signInThroughTheDeploymentsPage(): Promise<void> {
  await startDesktopSignIn();
  await collectDesktopSignIn();
}

/**
 * Android: the platform's own account picker, and the browser if it cannot be used.
 *
 * The fallback is not a nicety. Credential Manager needs Play Services and an Android OAuth
 * client registered against *this build's signing key* — so a locally built APK and a shipped
 * one can differ, and a de-Googled phone has neither. None of that is something a person
 * signing in should have to know, so it is tried and the browser catches what it cannot do.
 *
 * A dismissal is not a fallback. Somebody who closed the sheet has answered, and opening a
 * browser at them next would be the application arguing.
 */
async function signInWithThePlatformPicker(): Promise<void> {
  try {
    await signInWithTheNativePicker();
    return;
  } catch (error) {
    if (!(error instanceof NativeSignInUnavailable)) throw error;
    // Worth a line: this is the difference between a phone that will always use the sheet and
    // one that will always use the browser, and it is otherwise invisible.
    console.info(`the native Google picker is unavailable (${error.because}); using the browser`);
  }
  await signInThroughTheSystemBrowser();
}

function provider() {
  const p = new GoogleAuthProvider();
  p.setCustomParameters({ prompt: "select_account" });
  return p;
}

/** Sign the current user out. */
export function signOutUser() {
  return signOut(requireAuth());
}

/**
 * Where the address is stashed between requesting a sign-in link and following it.
 *
 * Firebase requires the email again when the link is opened, to stop a leaked link
 * from being usable on its own. Keeping it here makes the common case — same browser,
 * same device — a single click; opening the link elsewhere falls back to asking.
 */
const EMAIL_FOR_LINK_KEY = "steel-email-for-link";

/**
 * Email a passwordless sign-in link.
 *
 * Note this is a *link*, not a numeric code: the Firebase JS SDK has no email one-time
 * code flow. `continueUrl` is where the link lands, and its domain must appear in
 * Firebase Auth → Settings → Authorized domains or the send is rejected.
 */
export function sendEmailSignInLink(email: string, continueUrl: string) {
  try {
    localStorage.setItem(EMAIL_FOR_LINK_KEY, email);
  } catch {
    // Storage unavailable — completing the link will just ask for the address again.
  }
  return sendSignInLinkToEmail(requireAuth(), email, {
    url: continueUrl,
    // Complete the sign-in inside this app rather than bouncing to a Firebase-hosted page.
    handleCodeInApp: true,
  });
}

/** Whether `href` is a Firebase sign-in link, so the page knows to complete a sign-in. */
export function isEmailSignInLink(href: string) {
  const auth = getFirebaseAuth();
  return auth ? isSignInWithEmailLink(auth, href) : false;
}

/** The address remembered when the link was requested, if this is the same browser. */
export function rememberedLinkEmail(): string | null {
  try {
    return localStorage.getItem(EMAIL_FOR_LINK_KEY);
  } catch {
    return null;
  }
}

/**
 * Finish a passwordless sign-in from the link the user followed.
 *
 * `email` must match the address the link was issued for; Firebase rejects a mismatch,
 * which is what stops an intercepted link from signing someone else in.
 */
export async function completeEmailLinkSignIn(href: string, email: string) {
  const credential = await signInWithEmailLink(requireAuth(), email, href);
  try {
    localStorage.removeItem(EMAIL_FOR_LINK_KEY);
  } catch {
    // Nothing to clean up if storage is unavailable.
  }
  return credential;
}

/**
 * Maps a Firebase auth error to one of our translatable message ids.
 *
 * Firebase's own `message` strings are English-only and leak internals ("Firebase:
 * Error (auth/invalid-credential)"), so the UI never shows them directly. Anything
 * unrecognised falls back to a generic id.
 */
export function authErrorId(error: unknown): string {
  const code =
    typeof error === "object" && error !== null && "code" in error
      ? String((error as { code: unknown }).code)
      : "";

  switch (code) {
    case "auth/invalid-email":
      return "invalidEmail";
    case "auth/missing-password":
    case "auth/weak-password":
      return "weakPassword";
    case "auth/email-already-in-use":
      return "emailInUse";
    // Modern Firebase collapses wrong-password and unknown-user into invalid-credential
    // so the form cannot be used to probe which emails are registered.
    case "auth/invalid-credential":
    case "auth/wrong-password":
    case "auth/user-not-found":
      return "invalidCredentials";
    case "auth/too-many-requests":
      return "tooManyRequests";
    case "auth/popup-closed-by-user":
    case "auth/cancelled-popup-request":
      return "popupClosed";
    case "auth/unauthorized-domain":
      return "unauthorizedDomain";
    case "auth/operation-not-allowed":
      return "providerDisabled";
    case "auth/invalid-action-code":
    case "auth/expired-action-code":
      return "linkExpired";
    case "auth/invalid-continue-uri":
    case "auth/unauthorized-continue-uri":
      return "unauthorizedDomain";
    case "auth/network-request-failed":
      return "networkError";
    // One account per email: somebody who signed up with Google picks Apple with the same
    // address (or the other way round).
    case "auth/account-exists-with-different-credential":
      return "otherWayIn";
    // Not Firebase's: raised by `signInWithGoogle` where the surface cannot offer it at all
    // (`auth/surface.ts`). Carried through the same channel so every screen that renders an
    // auth failure renders these without knowing about them.
    case "steel/google-webview":
      return "googleNeedsABrowser";
    case "steel/google-origin":
      return "googleNeedsAName";
    case "steel/google-starting":
      return "googleStarting";
    default:
      return "unknown";
  }
}
