import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import type { Role } from "./events";
import type { OrgRole, Visibility } from "./orgs";

/** Mirrors `steel_event::SUPER_ADMIN_*_PATH`. */
export const SUPER_ADMIN_OVERVIEW_PATH = "/api/super-admin/overview";
export const SUPER_ADMIN_ORGS_PATH = "/api/super-admin/organisations";
export const SUPER_ADMIN_EVENTS_PATH = "/api/super-admin/events";
export const SUPER_ADMIN_USERS_PATH = "/api/super-admin/users";

export interface AdminOverview {
  organisations: number;
  public_organisations: number;
  events: number;
  public_events: number;
  pending_invitations: number;
  pending_join_requests: number;
}

export interface AdminOrgSummary {
  id: string;
  name: string;
  short_name?: string;
  slug: string;
  visibility: Visibility;
  member_count: number;
  invitation_count: number;
  join_request_count: number;
  own_role: OrgRole | null;
}

export interface AdminEventSummary {
  id: string;
  name: string;
  slug: string;
  visibility: Visibility;
  member_count: number;
  org_grant_count: number;
  own_role: Role | null;
  /** The day it is run, where its format records one. Absent from an older server. */
  date?: string | null;
  /** When it was last worked on. */
  touched_at?: string;
}

/**
 * One person, as an administrator sees them — mirrors `steel_event::AdminUserSummary`.
 *
 * Everybody steel has a cached profile for, which is everybody who has signed in at least
 * once: Firebase holds the accounts and steel never asks it anything, so an invited
 * address that has never been used is not here. The page says so, because a list of users
 * that quietly omits some is worse than no list.
 */
/**
 * Why somebody administers this deployment. Mirrors `steel_event::admin_grants::AdminSource`.
 *
 * The difference is not decoration: `configured` comes from the server's environment and
 * comes back on the next restart, so the application cannot take it away and does not offer
 * to. Only a `granted` administrator can be removed here.
 */
export type AdminSource = "configured" | "granted";

export interface AdminUserSummary {
  uid: string;
  email: string | null;
  email_verified: boolean;
  name: string | null;
  picture: string | null;
  first_seen: string;
  last_seen: string;
  organisation_count: number;
  event_count: number;
  super_admin: boolean;
  admin_source?: AdminSource | null;
  /**
   * Created by an administrator and not signed in since.
   *
   * Such a row's `first_seen` is when the account was *made*, not when anybody turned up,
   * so the columns say so rather than showing a time that reads as a visit.
   */
  never_signed_in?: boolean;
}

/**
 * These queries are only mounted once `/api/me` has reported `super_admin`, so a
 * non-admin never issues them — the server answers 404 either way, but there is no
 * point provoking it on every page load.
 */
export function useAdminOverview(backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["admin-overview", backend],
    queryFn: async () => (await apis[backend].get<AdminOverview>(SUPER_ADMIN_OVERVIEW_PATH)).data,
  });
}

export function useAdminOrgs(backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["admin-orgs", backend],
    queryFn: async () => (await apis[backend].get<AdminOrgSummary[]>(SUPER_ADMIN_ORGS_PATH)).data,
  });
}

export function useAdminUsers(backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["admin-users", backend],
    queryFn: async () => (await apis[backend].get<AdminUserSummary[]>(SUPER_ADMIN_USERS_PATH)).data,
  });
}

/**
 * Making somebody an account, from the deployment's own administration.
 *
 * Mirrors `steel_event::firebase_accounts_http`. Always against the cloud: the route needs
 * the service-account key, and that key is on one server — a venue machine has no such
 * route and must not have one.
 *
 * **A 404 here means "not offered", not "went wrong".** The route only exists on a
 * deployment configured with the key, so the dialog reads that status as a sentence about
 * configuration rather than as a failure. Every other error carries the server's own words,
 * which are written for the administrator reading them.
 */
export const SUPER_ADMIN_ACCOUNTS_PATH = "/api/super-admin/accounts";

export interface NewAccount {
  email: string;
  password: string;
  display_name?: string;
  email_verified: boolean;
}

export interface CreatedAccount {
  uid: string;
  email: string;
  /** The name as stored — trimmed, and absent when the box was left empty. */
  display_name?: string | null;
}

export function useCreateAccount() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (account: NewAccount) =>
      (await apis.online.post<CreatedAccount>(SUPER_ADMIN_ACCOUNTS_PATH, account)).data,
    // The server records the profile as it creates the account, so the row is there to be
    // fetched — marked as not signed in yet. It used to be absent until its owner first
    // opened the application, which read as the creation having quietly failed.
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["admin-users"] }),
  });
}

/**
 * Making somebody an administrator of the deployment, or unmaking one.
 *
 * Mirrors `steel_event::super_admin_http::set_admin`, whose refusals — the last
 * administrator, an administrator set in the server's configuration, a uid nobody has ever
 * signed in with — arrive as 400s carrying the sentence to show.
 */
export function useSetAdmin() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ uid, admin }: { uid: string; admin: boolean }) =>
      (
        await apis.online.put<AdminUserSummary>(
          `${SUPER_ADMIN_USERS_PATH}/${encodeURIComponent(uid)}/admin`,
          { admin },
        )
      ).data,
    onSuccess: () => {
      // The list carries the badge and the source, and `/api/me` decides whether the whole
      // administration is visible — which matters when somebody has just stepped down.
      queryClient.invalidateQueries({ queryKey: ["admin-users"] });
      queryClient.invalidateQueries({ queryKey: ["me"] });
    },
  });
}
