import { onAMachine } from "@/lib/environment";
import {
  keepPreviousData,
  useMutation,
  useQuery,
  useQueryClient,
  useSuspenseQuery,
} from "@tanstack/react-query";

import { apis } from "./client";
import { statusOf } from "./retry";
import { cloudBase } from "./pairing";

/**
 * Organisations live in the deployment and nowhere else.
 *
 * Every other API here takes a backend, because a race genuinely exists in two places —
 * on the machine running it and in the cloud — and which one you are asking matters. A
 * club does not: it is a directory of who belongs to what, and a venue laptop holding its
 * own opinion about that would answer differently from the same person's browser, with no
 * way to tell which was right. So the machine stopped serving these routes
 * (`attach_venue_machine_api`) and this module talks to the deployment directly, whether
 * the page came from the cloud or from an app.
 */


/**
 * The deployment, reached the way `machineEvents` reaches it: an absolute URL through the
 * same axios instance, so the token interceptor and the shell guard still apply and only
 * the host differs.
 *
 * On steel_online there is no other host — `cloudBase()` is empty there — and the request
 * stays relative, which is the same server. In the app it is the deployment the machine
 * syncs with. On a machine with no deployment at all it stays relative too and meets the
 * 404 the machine now answers for clubs, which is the truth: there is no directory to show.
 */
export async function onCloud() {
  const base = await cloudBase();
  const at = (path: string) => (base ? `${base}${path}` : path);
  return {
    // From a machine a read of the cloud ends, answered or not: a network that neither
    // answers nor refuses would otherwise hold a page that is waiting on it for ever.
    get: async <T,>(path: string, params?: Record<string, string | number>) => {
      if (!onAMachine()) return apis.online.get<T>(at(path), { params });
      // It did not answer a moment ago: said at once, not waited for again by every list
      // that names an organisation — which were one wait after another.
      if (Date.now() < cloudSilentUntil) throw new Error("the cloud is not answering");
      try {
        const answer = await apis.online.get<T>(at(path), { params, timeout: CLOUD_READ_MS });
        cloudSilentUntil = 0;
        return answer;
      } catch (error) {
        if (statusOf(error) === undefined) cloudSilentUntil = Date.now() + CLOUD_SILENT_MS;
        throw error;
      }
    },
    post: <T,>(path: string, body?: unknown, config?: Parameters<typeof apis.online.post>[2]) =>
      apis.online.post<T>(at(path), body, config),
    patch: <T,>(path: string, body?: unknown) => apis.online.patch<T>(at(path), body),
    put: <T,>(path: string, body?: unknown, config?: Parameters<typeof apis.online.put>[2]) =>
      apis.online.put<T>(at(path), body, config),
    delete: <T,>(path: string) => apis.online.delete<T>(at(path)),
  };
}

/** How long a machine's page waits for the cloud to answer a read. */
const CLOUD_READ_MS = 6_000;
/** After a read with no answer at all, how long the cloud is taken to be silent. */
const CLOUD_SILENT_MS = 30_000;
let cloudSilentUntil = 0;

/** Mirrors `steel_event::ORGS_PATH` and friends. */
export const ORGS_PATH = "/api/organisations";
export const PUBLIC_ORGS_PATH = "/api/organisations/public";
export const ORG_INVITATIONS_PATH = "/api/organisations/invitations";
export const ORG_PROFILE_SUFFIX = "profile";

/** Organisation roles, least to most capable — mirrors `steel_event::org::OrgRole`. */
export const ORG_ROLES = ["member", "staff", "admin", "owner"] as const;
export type OrgRole = (typeof ORG_ROLES)[number];

export type Visibility = "private" | "public";

export interface OrgMember {
  uid: string;
  role: OrgRole;
}

export interface OrgInvitation {
  email: string;
  role: OrgRole;
  created_at: string;
}

export interface OrgJoinRequest {
  uid: string;
  email: string | null;
  created_at: string;
}

/** An org the caller belongs to — mirrors `steel_event::OrgSummary`. */
export interface OrgSummary {
  id: string;
  name: string;
  /** Three to five letters, `BSTK`, where the name will not fit (`steel_event::org`). */
  short_name?: string;
  slug: string;
  /** A few sentences about the club; empty from an older server. */
  description?: string;
  website?: string;
  visibility: Visibility;
  role: OrgRole;
  members: OrgMember[];
  /** Empty unless the caller can manage members; the server withholds them otherwise. */
  invitations: OrgInvitation[];
  join_requests: OrgJoinRequest[];
}

/**
 * An org as anybody who may see it sees it — the public directory, pending invitations and
 * the top of an organisation's page. Carries nothing about anybody but the caller.
 */
export interface PublicOrgSummary {
  id: string;
  name: string;
  /** Three to five letters, `BSTK`, where the name will not fit (`steel_event::org`). */
  short_name?: string;
  slug: string;
  description?: string;
  website?: string;
  member_count: number;
  requested: boolean;
  /** The caller's role, when they are a member. Absent from the unpaged directory. */
  role?: OrgRole;
  /** An invitation to the caller's address is waiting. Absent from an older server. */
  invited?: boolean;
}

/** An organisation's public page — mirrors `steel_event::api::OrgPublicPage`. */
export interface OrgPublicPage {
  id: string;
  name: string;
  /** Three to five letters, `BSTK`, where the name will not fit (`steel_event::org`). */
  short_name?: string;
  slug: string;
  description?: string;
  website?: string;
  visibility: Visibility;
  member_count: number;
  /** The caller's role, when they are a member (an administrator reads as owner). */
  role?: OrgRole | null;
  /** Its public competitions, newest day first — no demos, none behind a password. */
  competitions: import("./publicEvents").PublicEvent[];
}

/**
 * An organisation's public page, for anybody — signed in or not. Keyed by who is asking: the
 * answer's `role` is theirs.
 */
export function useOrgPublicPage(handle: string, uid: string) {
  return useSuspenseQuery({
    queryKey: ["org-public", handle, uid] as const,
    queryFn: async () =>
      (await (await onCloud()).get<OrgPublicPage>(`${ORGS_PATH}/${encodeURIComponent(handle)}/public`)).data,
  });
}

/** One page of the public directory — mirrors `steel_event::PublicOrgsPage`. */
export interface PublicOrgsPage {
  items: PublicOrgSummary[];
  total: number;
}

/** Organisations on one page of the directory. */
export const ORGS_PER_PAGE = 20;

/** Mirrors `OrgRole::can_manage_members`. */
export function canManageMembers(role: OrgRole) {
  return ORG_ROLES.indexOf(role) >= ORG_ROLES.indexOf("admin");
}

/** Mirrors `OrgRole::can_administer`. */
export function canAdministerOrg(role: OrgRole) {
  return ORG_ROLES.indexOf(role) >= ORG_ROLES.indexOf("owner");
}

/** Everything below invalidates these keys, so one mutation refreshes every view. */
const ORG_KEYS = [
  ["orgs"],
  ["public-orgs"],
  ["org-profile"],
  ["org-invitations"],
  ["events"],
  ["admin-orgs"],
  ["admin-overview"],
];

function useOrgMutation<TArgs, TResult>(fn: (args: TArgs) => Promise<TResult>) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: fn,
    onSuccess: () => {
      // Membership changes can also change which events are visible, via org grants.
      for (const key of ORG_KEYS) {
        queryClient.invalidateQueries({ queryKey: key });
      }
    },
  });
}

/**
 * On a machine the organisations are the cloud's, and a page listing the machine's own races
 * must not wait on them or fail with them: unreachable, there are none to name.
 */
async function orNoneOnAMachine<T>(ask: () => Promise<T[]>): Promise<T[]> {
  if (!onAMachine()) return ask();
  try {
    return await ask();
  } catch {
    return [];
  }
}

/**
 * The reader's organisations, and the public ones — **one function each for every query that
 * shares their key** (`["orgs"]`, `["public-orgs"]`): whichever is mounted first is the one
 * that runs, and a second copy without the machine's allowance was the one that hung.
 */
export const fetchOrgs = () => orNoneOnAMachine(async () => (await (await onCloud()).get<OrgSummary[]>(ORGS_PATH)).data);
export const fetchPublicOrgs = () =>
  orNoneOnAMachine(async () => (await (await onCloud()).get<PublicOrgSummary[]>(PUBLIC_ORGS_PATH)).data);

export function useOrgs() {
  return useSuspenseQuery({ queryKey: ["orgs"] as const, queryFn: fetchOrgs });
}

export function usePublicOrgs() {
  return useSuspenseQuery({ queryKey: ["public-orgs"] as const, queryFn: fetchPublicOrgs });
}

/**
 * One page of the public directory, searched on the server.
 *
 * `keepPreviousData` so a page turn or a keystroke keeps the rows on screen until the next
 * answer replaces them, rather than flashing an empty list between the two.
 *
 * A deployment from before paging ignores the parameters and sends the array it always
 * did — public orgs the caller is not in — and that is paged here instead, so the page
 * still works against it, minus the caller's own.
 */
export function usePublicOrgsPage({
  q,
  page,
  perPage = ORGS_PER_PAGE,
}: {
  q?: string;
  page: number;
  perPage?: number;
}) {
  return useQuery({
    queryKey: ["public-orgs", "page", q ?? "", page, perPage] as const,
    placeholderData: keepPreviousData,
    queryFn: async (): Promise<PublicOrgsPage> => {
      const params: Record<string, string | number> = { limit: perPage };
      if (page > 1) params.offset = (page - 1) * perPage;
      if (q) params.q = q;
      const { data } = await (await onCloud()).get<PublicOrgsPage | PublicOrgSummary[]>(
        PUBLIC_ORGS_PATH,
        params,
      );
      if (!Array.isArray(data)) return data;
      const needle = q?.toLowerCase();
      const matching = needle
        ? data.filter((o) => o.name.toLowerCase().includes(needle))
        : data;
      const from = (page - 1) * perPage;
      return { items: matching.slice(from, from + perPage), total: matching.length };
    },
  });
}

/** The top of an organisation's page, by id or slug. 404 for a private org you are not in. */
export function useOrgProfile(handle: string) {
  return useSuspenseQuery({
    queryKey: ["org-profile", handle] as const,
    queryFn: async () =>
      (
        await (await onCloud()).get<PublicOrgSummary>(
          `${ORGS_PATH}/${encodeURIComponent(handle)}/${ORG_PROFILE_SUFFIX}`,
        )
      ).data,
  });
}

/**
 * The whole of an organisation — members, invitations, requests — for a member. Under
 * `["orgs"]` so every mutation's invalidation refreshes it.
 */
export function useOrg(id: string) {
  return useSuspenseQuery({
    queryKey: ["orgs", id] as const,
    queryFn: async () => (await (await onCloud()).get<OrgSummary>(`${ORGS_PATH}/${id}`)).data,
  });
}

export function useMyInvitations() {
  return useSuspenseQuery({
    queryKey: ["org-invitations"] as const,
    queryFn: async () => (await (await onCloud()).get<PublicOrgSummary[]>(ORG_INVITATIONS_PATH)).data,
  });
}

export function useCreateOrg() {
  return useOrgMutation(
    async ({ name, short_name, visibility }: { name: string; short_name: string; visibility: Visibility }) =>
      (await (await onCloud()).post<OrgSummary>(ORGS_PATH, { name, short_name, visibility })).data,
  );
}

export function useRenameOrg() {
  return useOrgMutation(
    async ({ id, name }: { id: string; name: string }) =>
      (await (await onCloud()).patch<OrgSummary>(`${ORGS_PATH}/${id}`, { name })).data,
  );
}

/** The club's description and website — the same `PATCH` that renames it. */
export function useUpdateOrgDetails() {
  return useOrgMutation(
    async ({ id, ...change }: { id: string; description: string; website: string; short_name?: string }) =>
      (await (await onCloud()).patch<OrgSummary>(`${ORGS_PATH}/${id}`, change)).data,
  );
}

export function useSetVisibility() {
  return useOrgMutation(
    async ({ id, visibility }: { id: string; visibility: Visibility }) =>
      (await (await onCloud()).put<OrgSummary>(`${ORGS_PATH}/${id}/visibility`, { visibility })).data,
  );
}

export function useDeleteOrg() {
  return useOrgMutation(async (id: string) => {
    await (await onCloud()).delete(`${ORGS_PATH}/${id}`);
  });
}

export function useSetOrgMember() {
  return useOrgMutation(
    async ({ id, uid, role }: { id: string; uid: string; role: OrgRole }) =>
      (
        await (await onCloud()).put<OrgSummary>(
          `${ORGS_PATH}/${id}/members/${encodeURIComponent(uid)}`,
          { role },
        )
      ).data,
  );
}

export function useRemoveOrgMember() {
  return useOrgMutation(
    async ({ id, uid }: { id: string; uid: string }) =>
      (
        await (await onCloud()).delete<OrgSummary>(
          `${ORGS_PATH}/${id}/members/${encodeURIComponent(uid)}`,
        )
      ).data,
  );
}

export function useInvite() {
  return useOrgMutation(
    async ({ id, email, role }: { id: string; email: string; role: OrgRole }) =>
      (await (await onCloud()).post<OrgSummary>(`${ORGS_PATH}/${id}/invitations`, { email, role }))
        .data,
  );
}

export function useRevokeInvitation() {
  return useOrgMutation(
    async ({ id, email }: { id: string; email: string }) =>
      (
        await (await onCloud()).delete<OrgSummary>(
          `${ORGS_PATH}/${id}/invitations/${encodeURIComponent(email)}`,
        )
      ).data,
  );
}

export function useAcceptInvitation() {
  return useOrgMutation(
    async (id: string) =>
      (await (await onCloud()).post<OrgSummary>(`${ORGS_PATH}/${id}/invitations/accept`)).data,
  );
}

export function useDeclineInvitation() {
  return useOrgMutation(async (id: string) => {
    await (await onCloud()).post(`${ORGS_PATH}/${id}/invitations/decline`);
  });
}

export function useRequestJoin() {
  return useOrgMutation(async (id: string) => {
    await (await onCloud()).post(`${ORGS_PATH}/${id}/join`);
  });
}

export function useApproveJoin() {
  return useOrgMutation(
    async ({ id, uid, role }: { id: string; uid: string; role: OrgRole }) =>
      (
        await (await onCloud()).post<OrgSummary>(
          `${ORGS_PATH}/${id}/join_requests/${encodeURIComponent(uid)}`,
          { role },
        )
      ).data,
  );
}

export function useRejectJoin() {
  return useOrgMutation(
    async ({ id, uid }: { id: string; uid: string }) =>
      (
        await (await onCloud()).delete<OrgSummary>(
          `${ORGS_PATH}/${id}/join_requests/${encodeURIComponent(uid)}`,
        )
      ).data,
  );
}

/** The shortest and longest a short name may be — `steel_event::org::SHORT_NAME_LEN`. */
export const SHORT_NAME_LEN = [3, 5] as const;

/** A short name as the server keeps it (upper case), or null when it cannot be one. */
export function checkedShortName(raw: string): string | null {
  const short = raw.trim().toUpperCase();
  const letters = [...short];
  if (letters.length < SHORT_NAME_LEN[0] || letters.length > SHORT_NAME_LEN[1]) return null;
  if (!letters.every((c) => /[\p{L}\p{N}]/u.test(c)) || !letters.some((c) => /\p{L}/u.test(c))) return null;
  return short;
}

/** `short_name_from` in `steel_event::org`: the words' initials, filled to three, cut at five. */
export function shortNameFrom(name: string): string {
  const words = name
    .split(/[^\p{L}\p{N}]+/u)
    .map((w) => [...w])
    .filter((w) => w.length > 0);
  const short = words.map((w) => w[0]);
  if (short.length < SHORT_NAME_LEN[0]) short.push(...words.flatMap((w) => w.slice(1)).slice(0, SHORT_NAME_LEN[0] - short.length));
  while (short.length < SHORT_NAME_LEN[0]) short.push("X");
  if (!short.some((c) => /\p{L}/u.test(c))) short[0] = "X";
  return short.slice(0, SHORT_NAME_LEN[1]).join("").toUpperCase();
}
