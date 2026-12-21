import { onAMachine } from "@/lib/environment";
import { queryOptions, useMutation, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";

import { onCloud } from "@/api/orgs";
import { useAuthUser } from "@/auth/useAuth";

/** Mirrors `steel_event::preferences::Preferences`: everything off until chosen. */
export interface Preferences {
  events_show_demo: boolean;
}

export const DEFAULT_PREFERENCES: Preferences = { events_show_demo: false };

const PATH = "/api/me/preferences";

// Signed out there is no account to keep them with: this visit's memory, and nothing written
// to the browser — a reload starts from the defaults again.
let visit: Preferences = { ...DEFAULT_PREFERENCES };
const listeners = new Set<() => void>();
const subscribe = (listen: () => void) => {
  listeners.add(listen);
  return () => listeners.delete(listen);
};

function preferencesQuery(uid: string) {
  return queryOptions({
    queryKey: ["preferences", uid],
    // Unreachable from a machine, the defaults: a list of this machine's races does not wait
    // on a preference kept in the cloud.
    queryFn: async () => {
      try {
        return { ...DEFAULT_PREFERENCES, ...(await (await onCloud()).get<Partial<Preferences>>(PATH)).data };
      } catch (error) {
        if (!onAMachine()) throw error;
        return { ...DEFAULT_PREFERENCES };
      }
    },
    staleTime: 5 * 60_000,
  });
}

/**
 * Asked for as soon as somebody is signed in (mounted at the root), so a screen that reads
 * them finds them already here and asks the server the right way the first time — rather
 * than asking with the defaults and again with the choice, the page changing in between.
 */
export function usePreloadPreferences() {
  const { user } = useAuthUser();
  useQuery({ ...preferencesQuery(user?.uid ?? ""), enabled: Boolean(user) });
}

/** Waits (suspends) for the signed-in person's preferences, which are usually here already. */
export function usePreferencesSettled(uid: string) {
  useSuspenseQuery(preferencesQuery(uid));
}

/**
 * The signed-in person's preferences, kept with their account (`steel_event::preferences`),
 * or — signed out — this visit's. `save` takes a change and applies it at once.
 */
export function usePreferences(): { preferences: Preferences; save: (change: Partial<Preferences>) => void; kept: boolean } {
  const { user } = useAuthUser();
  const queryClient = useQueryClient();
  const remembered = useSyncExternalStore(subscribe, () => visit, () => visit);
  const stored = useQuery({ ...preferencesQuery(user?.uid ?? ""), enabled: Boolean(user) });
  const put = useMutation({
    mutationFn: async (next: Preferences) => (await (await onCloud()).put<Preferences>(PATH, next)).data,
    // Shown at once, and put back if the server refused.
    onMutate: (next) => {
      const key = ["preferences", user?.uid ?? ""];
      const was = queryClient.getQueryData<Preferences>(key);
      queryClient.setQueryData(key, next);
      return { was, key };
    },
    onError: (_e, _next, held) => {
      if (held) queryClient.setQueryData(held.key, held.was);
    },
  });

  if (!user) {
    return {
      preferences: remembered,
      kept: false,
      save: (change) => {
        visit = { ...visit, ...change };
        for (const listen of listeners) listen();
      },
    };
  }
  const preferences = stored.data ?? DEFAULT_PREFERENCES;
  return { preferences, kept: true, save: (change) => put.mutate({ ...preferences, ...change }) };
}
