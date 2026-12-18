import { useMutation, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import { apis } from "@/api/client";
import type { PublicEvent } from "@/api/publicEvents";

/** Mirrors `steel_event::public_profile::ProfileSettings`. */
export interface ProfileSettings {
  enabled: boolean;
  /** The address, `/users/{handle}`; empty until first saved. */
  handle: string;
  bio: string;
}

/** Mirrors `steel_event::public_profile::BIO_LIMIT`. */
export const BIO_LIMIT = 500;

/** Mirrors `steel_event::public_profile::ProfilePage`. */
export interface ProfilePage {
  handle: string;
  name: string;
  picture?: string;
  bio: string;
  enabled: boolean;
  is_self: boolean;
  organisations: { name: string; slug: string }[];
  competitions: PublicEvent[];
}

const MINE = "/api/me/public-profile";

/** The caller's own public-profile settings (`steel_event::public_profile`). */
export function useMyPublicProfile() {
  return useQuery({
    queryKey: ["my-public-profile"],
    queryFn: async () => (await apis.online.get<ProfileSettings>(MINE)).data,
  });
}

export function useSaveMyPublicProfile() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (change: { enabled: boolean; bio: string }) => (await apis.online.put<ProfileSettings>(MINE, change)).data,
    onSuccess: (saved) => {
      queryClient.setQueryData(["my-public-profile"], saved);
      void queryClient.invalidateQueries({ queryKey: ["profile-page"] });
    },
  });
}

/** A person's public page, as the caller may see it. Keyed by who asks: `is_self` is theirs. */
export function useProfilePage(handle: string, uid: string) {
  return useSuspenseQuery({
    queryKey: ["profile-page", handle, uid],
    queryFn: async () => (await apis.online.get<ProfilePage>(`/api/users/${encodeURIComponent(handle)}/public`)).data,
  });
}
