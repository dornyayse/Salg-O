import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import { onAMachine } from "@/lib/environment";

import { apis } from "./client";
import type { Role } from "./events";

/** Mirrors `steel_event::SUPER_ADMIN_API_KEYS_PATH`. */
export const SUPER_ADMIN_API_KEYS_PATH = "/api/super-admin/api-keys";

/** Mirrors `steel_event::ME_API_KEYS_PATH`. */
export const ME_API_KEYS_PATH = "/api/me/api-keys";

/** The roles a key may be limited to. Never owner: deleting a race is for a person. */
export const KEY_ROLES = ["viewer", "timekeeper", "manager"] as const satisfies readonly Role[];
export type KeyRole = (typeof KEY_ROLES)[number];

/**
 * One key as its owner or an administrator sees it — mirrors `steel_event::api::ApiKeySummary`.
 *
 * There is no secret here and no hash: the server keeps a SHA-256 and sends neither, so
 * nothing in this browser can call anything. `prefix` is the recognisable head of the
 * secret, which is what tells one row from another when the names were written carelessly.
 */
export interface ApiKeySummary {
  id: string;
  name: string;
  /** Already formatted for showing, e.g. `steel_ak_1a2b3c4d…`. */
  prefix: string;
  created_at: string;
  /** uid of whoever made it, and whom it acts as. */
  created_by: string;
  /** `null` for a key from before keys were checked, which opens nothing. */
  role: KeyRole | null;
  event_id: string | null;
  expires_at: string | null;
  last_used_at: string | null;
}

/** The answer to creating one — the only time the secret exists. */
export interface CreatedApiKey extends ApiKeySummary {
  secret: string;
}

export interface NewApiKey {
  name: string;
  role: KeyRole;
  event_id?: string;
  expires_at?: string;
}

/**
 * Which server a person's own keys live on: the one serving this page. A key made on the
 * cloud opens nothing on a machine, and the other way round.
 */
function own() {
  return onAMachine() ? apis.local : apis.online;
}

const MINE = ["me", "api-keys"] as const;
const ALL = ["super-admin", "api-keys"] as const;

/** The caller's own keys, newest first. */
export function useMyApiKeys() {
  return useSuspenseQuery({
    queryKey: MINE,
    queryFn: async () => (await own().get<ApiKeySummary[]>(ME_API_KEYS_PATH)).data,
  });
}

/** Every key this deployment holds, newest first. Administrators only; 404 to anybody else. */
export function useApiKeys() {
  return useSuspenseQuery({
    queryKey: ALL,
    queryFn: async () => (await apis.online.get<ApiKeySummary[]>(SUPER_ADMIN_API_KEYS_PATH)).data,
  });
}

/**
 * Makes a key acting as the caller.
 *
 * The caller has to keep what comes back: nothing stores the secret, so this response is
 * the only copy of it that will ever exist. The screen that shows it says so.
 */
export function useCreateApiKey() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (key: NewApiKey) =>
      (await own().post<CreatedApiKey>(ME_API_KEYS_PATH, key)).data,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: MINE });
      void queryClient.invalidateQueries({ queryKey: ALL });
    },
  });
}

/** Withdraws one of the caller's keys, or — `all` — any key, as an administrator. */
export function useRevokeApiKey(scope: "mine" | "all") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      if (scope === "all") await apis.online.delete(`${SUPER_ADMIN_API_KEYS_PATH}/${id}`);
      else await own().delete(`${ME_API_KEYS_PATH}/${id}`);
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: MINE });
      void queryClient.invalidateQueries({ queryKey: ALL });
    },
  });
}
