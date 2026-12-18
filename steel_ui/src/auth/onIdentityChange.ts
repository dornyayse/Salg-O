/**
 * Throwing away answers that were given to somebody else.
 *
 * Every query asks a server a question *as whoever is signed in*, and the answer is cached under
 * a key that says nothing about who asked it: `/api/me` says whether you are an administrator,
 * `/api/cloud` is answered for a machine's own operator when nobody is signed in, an event list
 * is the events *you* can see. The moment the session changes, that cache holds answers to the
 * previous person's version of the question.
 *
 * Signing in reloads nothing — `onAuthStateChanged` fires, the header swaps its links, and every
 * card keeps what it was told while signed out. With a 30-second `staleTime` and no remount,
 * nothing refetches, so the administrator-only controls stayed missing until somebody pressed
 * refresh. Refreshing worked because it threw the whole cache away, which is what this does at
 * the moment that means something.
 *
 * **The first report is not a change.** Firebase restores a session from IndexedDB
 * asynchronously and reports what it found on every page load; every request already waits for
 * that (`api/client.ts`, `authRestored`), so the cache was filled under that session.
 * Invalidating there would refetch the whole page for nothing, on every load. Only a
 * *subsequent* differing uid counts.
 *
 * **Signing out is not signing in.** Signing in keeps the old data on screen until the new
 * answer replaces it — most of it was public, none of it was somebody else's, and a page that
 * empties itself for a beat after a successful sign-in looks like a failure. Signing out removes
 * it: the previous person's events are not something to leave up while a refetch decides whether
 * they are still allowed.
 *
 * Not authorization. The server decides what anybody may see on every request, and a stale cache
 * was never a way past it; this is the screen agreeing with the session it is under.
 */

import type { QueryClient } from "@tanstack/react-query";
import { onAuthStateChanged } from "firebase/auth";
import { useEffect } from "react";

import { getFirebaseAuth } from "@/firebase";

/**
 * Watches the signed-in identity and empties the query cache when it changes.
 *
 * A no-op during SSR and wherever Firebase is not configured, which is why it takes the
 * client rather than calling `useQueryClient` — the root renders the provider, and a hook
 * cannot reach a context its own component supplies.
 */
export function useForgetAnswersOnIdentityChange(queryClient: QueryClient): void {
  useEffect(() => {
    const auth = getFirebaseAuth();
    if (!auth) return;

    // `undefined` until Firebase has reported for the first time, which is distinct from
    // `null` — "nobody is signed in" is an answer, "we have not been told yet" is not.
    let known: string | null | undefined;

    return onAuthStateChanged(auth, (user) => {
      const uid = user?.uid ?? null;
      const settling = known === undefined;
      const changed = known !== uid;
      known = uid;
      if (settling || !changed) return;

      if (uid === null) {
        // Signed out. Remove rather than refetch: see the header.
        queryClient.clear();
        return;
      }
      // Signed in, or swapped for a different account. Ask everything again; what is on
      // screen stays until its own answer comes back.
      void queryClient.invalidateQueries();
    });
  }, [queryClient]);
}
