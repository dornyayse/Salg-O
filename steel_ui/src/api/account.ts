import axios from "axios";

import { cloudBase } from "./client";
import { getFirebaseAuth } from "@/firebase";

/** Mirrors `steel_event::ME_ACCOUNT_PATH`. */
export const ME_ACCOUNT_PATH = "/api/me/account";

/** Mirrors `steel_event::account_deletion::Blocker`. */
export type Blocker =
  | { kind: "only_owner_of_event"; id: string; slug: string; name: string }
  | { kind: "only_owner_of_organisation"; id: string; slug: string; name: string }
  | { kind: "configured_administrator" }
  | { kind: "last_administrator" };

/** Mirrors `steel_event::account_deletion::Deleted`. */
export interface Deleted {
  events: number;
  organisations: number;
  api_keys: number;
}

/**
 * Deleting an account is the cloud's, wherever the page is: only steel_online holds the key
 * that deletes a Firebase account (`steel_event::account_deletion`). So this goes straight to
 * the cloud, as pairing does, rather than through `apis.online` — which on a machine is the
 * machine. With the account's own fresh token, never a venue phrase or an API key.
 */
async function ask<T>(method: "get" | "delete"): Promise<T> {
  const user = getFirebaseAuth()?.currentUser;
  if (!user) throw new Error("not signed in");
  const token = await user.getIdToken(true);
  const response = await axios.request<T>({
    method,
    url: `${await cloudBase()}${ME_ACCOUNT_PATH}`,
    headers: { Authorization: `Bearer ${token}` },
  });
  if (String(response.headers?.["content-type"] ?? "").includes("html")) {
    throw new Error("this server does not offer deleting an account");
  }
  return response.data;
}

export const deletionCheck = () => ask<{ blockers: Blocker[] }>("get");
export const deleteAccount = () => ask<Deleted>("delete");
