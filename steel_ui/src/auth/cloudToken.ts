import { onAuthStateChanged, type User } from "firebase/auth";
import { useEffect } from "react";

import { getFirebaseAuth } from "@/firebase";
import { insideTauri } from "@/lib/environment";

/**
 * Hands the signed-in session down to the desktop app's sync loop.
 *
 * The loop that keeps this machine and the cloud in step runs in the Rust half of
 * steel_app, and talking to the cloud needs a signed-in identity — but the only place a
 * Firebase session exists is here, in the window.
 *
 * Two things go down, and the second is the one that matters. The **ID token** is what
 * the loop sends, and it lasts an hour. The **refresh token** is the session itself: with
 * one, the machine mints its own ID tokens and keeps syncing after this window is closed.
 * Without it, a laptop left at the finish went quiet an hour after somebody shut the lid.
 *
 * Handing the refresh token to the process that is already running on the same machine,
 * as the same user, is not a new exposure: it is the credential this browser is storing
 * anyway, moved to the half of the app that needs to keep working.
 *
 * Outside Tauri this does nothing at all, because in a browser there is no local loop to
 * hand anything to.
 */
export function useCloudTokenHandoff() {
  useEffect(() => {
    const auth = getFirebaseAuth();
    if (!auth || !isTauri()) {
      return;
    }

    let cancelled = false;
    let timer: ReturnType<typeof setInterval> | undefined;

    const push = async (user: User | null) => {
      const token = user ? await user.getIdToken() : null;
      // Only on sign-in and sign-out: a periodic refresh renews the ID token and must not
      // resend — or clear — the session behind it.
      const refreshToken = user ? user.refreshToken : null;
      if (cancelled) return;
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_cloud_token", { token, refreshToken });
    };

    /// Renews only the ID token, leaving the stored session alone.
    const renew = async (user: User | null) => {
      const token = user ? await user.getIdToken() : null;
      if (cancelled) return;
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_cloud_token", { token, refreshToken: undefined });
    };

    const stop = onAuthStateChanged(auth, (user) => {
      void push(user);
      clearInterval(timer);
      if (!user) return;
      // Firebase ID tokens last an hour. Refreshing well inside that means the loop
      // never holds an expired one, which would look to it exactly like the cloud
      // refusing a machine that has lost the race.
      timer = setInterval(() => void renew(auth.currentUser), 30 * 60 * 1000);
    });

    return () => {
      cancelled = true;
      clearInterval(timer);
      stop();
    };
  }, []);
}

/** Whether this window is the desktop app rather than a browser tab. */
const isTauri = insideTauri;
