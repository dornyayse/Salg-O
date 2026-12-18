import { getApps, initializeApp } from "firebase/app";
import {
  type Auth,
  browserLocalPersistence,
  browserPopupRedirectResolver,
  getAuth,
  indexedDBLocalPersistence,
  initializeAuth,
} from "firebase/auth";

// Firebase web config. The apiKey is a public client identifier (not a secret) — it is
// safe to ship in the bundle; access is gated by Firebase security rules + auth.
export const firebaseConfig = {
  apiKey: "AIzaSyA1MBYCg0rRMAMYJsjkiIJq3sASj3-raOA",
  // The deployment's own name rather than `steel-77f4f.firebaseapp.com`, so Google's account
  // chooser says it is signing in to salg-o.hu. Firebase Hosting serves the handler there
  // (`auth.salg-o.hu` is connected to the project's Hosting site); the domain is authorised in
  // Firebase and `https://auth.salg-o.hu/__/auth/handler` is a redirect URI on the web client.
  authDomain: "auth.salg-o.hu",
  projectId: "steel-77f4f",
  storageBucket: "steel-77f4f.firebasestorage.app",
  messagingSenderId: "846623071851",
  appId: "1:846623071851:web:8c0252a5d44dd65bb49b2e",
  // Only consumed by Firebase Analytics, which this app does not initialise. Kept so
  // enabling analytics later needs no config change.
  measurementId: "G-KL7SXEWGEB",
};

/**
 * The Firebase Auth instance, or `null` when running on the server.
 *
 * Firebase Auth needs browser APIs (IndexedDB for persistence) and there is no
 * signed-in user during SSR — the ID token lives in the browser. Callers must handle
 * `null` and treat it as "signed out"; the client re-renders with the real user once
 * `onAuthStateChanged` fires after hydration.
 *
 * Initialization is lazy and idempotent, so importing this module on the server (which
 * SSR does for every route) has no side effects.
 */
export function getFirebaseAuth(): Auth | null {
  if (typeof window === "undefined") {
    return null;
  }
  const app = getApps()[0] ?? initializeApp(firebaseConfig);
  if (auth) return auth;

  // Persistence, stated rather than inherited.
  //
  // `getAuth` picks one by trying IndexedDB, then localStorage, then **memory** — and
  // memory is the one that matters, because it works perfectly until the application is
  // closed and then behaves exactly like somebody who never signed in. A webview is
  // precisely where the first two can be unavailable, so the silent fallback is likeliest
  // in the desktop app and on Android.
  //
  // Naming both in order gets the same behaviour with the memory step removed: if neither
  // store is usable this throws, and a sign-in that cannot be remembered says so at
  // start-up instead of on the next morning.
  try {
    auth = initializeAuth(app, {
      persistence: [indexedDBLocalPersistence, browserLocalPersistence],
      // Named, and this is the part that is easy to miss: `getAuth` supplies a resolver
      // from platform defaults, `initializeAuth` supplies **none** unless told. Without it
      // `signInWithPopup` and `signInWithRedirect` have nothing to open a window with and
      // fail — which is how stating the persistence broke Google sign-in on the cloud,
      // where nothing else about that flow had changed.
      popupRedirectResolver: browserPopupRedirectResolver,
    });
  } catch {
    // Already initialised — a second call in the same page, or a hot reload. `getAuth`
    // returns the existing instance with the persistence it was given the first time.
    auth = getAuth(app);
  }
  return auth;
}

/** Held so persistence is chosen once; `initializeAuth` throws if called twice. */
let auth: Auth | null = null;
