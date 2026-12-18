import { useQuery } from "@tanstack/react-query";

import { type Backend, apis } from "./client";

/** Mirrors `steel_event::USERS_PATH`. */
export const USERS_PATH = "/api/users";

/** Mirrors `steel_event::PublicUser` — no email, by design. */
export interface PublicUser {
  uid: string;
  name: string | null;
  picture: string | null;
  /** Before the `@` of the address, for an account with no name. */
  email_name?: string | null;
  /** The whole address — sent to a deployment administrator only. */
  email?: string | null;
  /** Nickname and tag, `KovacsAnna#000` (`steel_event::person`). */
  nickname?: string | null;
}

/**
 * Resolves uids to display names.
 *
 * A uid is only known once that person has signed in at least once — steel copies the
 * profile from their verified token, it cannot ask Firebase about strangers. Unknown
 * uids are simply missing from the map, and callers fall back to showing the uid.
 */
export function useUserNames(uids: string[], backend: Backend = "online") {
  // Sorted and de-duplicated so the query key is stable regardless of member order.
  const unique = Array.from(new Set(uids)).sort();

  const query = useQuery({
    queryKey: ["users", backend, unique],
    enabled: unique.length > 0,
    // Names change rarely; avoid refetching them alongside every membership edit.
    staleTime: 5 * 60_000,
    queryFn: async () => {
      const { data } = await apis[backend].get<PublicUser[]>(USERS_PATH, {
        params: { uids: unique.join(",") },
      });
      return data;
    },
  });

  const byUid = new Map((query.data ?? []).map((user) => [user.uid, user]));
  return {
    /**
     * The best label available for a uid: their name; with none (an email sign-up), the
     * address for an administrator or what it says before the `@` for anybody else; else
     * nothing, and the caller shows the id.
     */
    nameFor: (uid: string) => {
      const user = byUid.get(uid);
      return user?.name ?? user?.email ?? user?.email_name ?? null;
    },
    userFor: (uid: string) => byUid.get(uid) ?? null,
    isPending: query.isPending,
  };
}
