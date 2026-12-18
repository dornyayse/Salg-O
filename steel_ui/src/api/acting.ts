import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState, useSyncExternalStore } from "react";

import { cloudBase } from "@/api/client";
import { forgetEveryCopy } from "@/api/eventSync";
import { useMe } from "@/api/me";
import { ORGS_PATH, onCloud, type OrgRole, type OrgSummary } from "@/api/orgs";
import { ADMINISTRATOR, actingOrg, onActingOrgChange, setActingOrg } from "@/lib/actingOrg";

const ACTING_PATH = "/api/me/acting-org";

/** The organisations this person belongs to, without suspending — the bar draws before they come. */
export function useMyOrgs(enabled: boolean) {
  return useQuery({
    queryKey: ["orgs"] as const,
    enabled,
    queryFn: async () => (await (await onCloud()).get<OrgSummary[]>(ORGS_PATH)).data,
  });
}

/** The organisation this browser acts as, kept in step with `lib/actingOrg`. */
export function useActingOrgId(): string | null {
  const [org, setOrg] = useState(actingOrg());
  useEffect(() => onActingOrgChange(setOrg), []);
  return org;
}

/**
 * Settles which organisation this browser acts as (`docs/ACTING_AS.md`): the one it had, if the
 * person still belongs to it; else the account's remembered choice; else — for an administrator
 * of the deployment — the administrator, as they were before there was a choice; else their
 * first organisation. Mounted once, for a signed-in person.
 */
export function useSettleActingOrg(enabled: boolean) {
  const orgs = useMyOrgs(enabled);
  const me = useMe("online", enabled);
  const current = useActingOrgId();
  const administrator = Boolean(me.data?.can_administer);
  useEffect(() => {
    if (!enabled || !orgs.data || !me.data) return;
    const may = (id: string | null | undefined) =>
      Boolean(id) && (id === ADMINISTRATOR ? administrator : orgs.data!.some((o) => o.id === id));
    if (may(current)) return;
    if (orgs.data.length === 0 && !administrator) {
      setActingOrg(null);
      return;
    }
    let cancelled = false;
    void (async () => {
      let chosen: string | undefined;
      try {
        chosen = (await (await onCloud()).get<{ org_id?: string }>(ACTING_PATH)).data.org_id;
      } catch {
        // An older server: the default will do.
      }
      if (cancelled) return;
      setActingOrg(may(chosen) ? chosen! : administrator ? ADMINISTRATOR : orgs.data![0].id);
    })();
    return () => {
      cancelled = true;
    };
  }, [enabled, orgs.data, me.data, administrator, current]);
}

/** A switch under way, for the overlay that covers it (`components/ActingSwitch`). */
export interface Switching {
  /** What is being switched to, as the menu named it; none when another tab did it. */
  to: string | null;
  since: number;
}

let switching: Switching | null = null;
let nextLabel: string | null = null;
const switchListeners = new Set<() => void>();

function setSwitching(next: Switching | null) {
  switching = next;
  for (const listen of switchListeners) listen();
}

export function useSwitching(): Switching | null {
  return useSyncExternalStore(
    (listen) => {
      switchListeners.add(listen);
      return () => switchListeners.delete(listen);
    },
    () => switching,
    () => null,
  );
}

/** The overlay is done: what the switch reloaded has arrived. */
export function endSwitching() {
  setSwitching(null);
}

/** Switches the organisation this person acts as, here and on their account. What was seen as the
 *  old one goes with it — `useForgetOnActingChange`. `label` is what the overlay calls it. */
export function useChooseActingOrg() {
  return useMutation({
    mutationFn: async ({ orgId, label }: { orgId: string; label: string }) => {
      nextLabel = label;
      setActingOrg(orgId);
      await (await onCloud()).put(ACTING_PATH, { org_id: orgId });
    },
  });
}

/**
 * Whenever the organisation acted as changes — the menu, a settle, another tab — nothing seen
 * as the old one is kept: every query is reset rather than invalidated (an invalidated query
 * keeps its data on screen while it asks, and keeps it when the answer is a refusal), and
 * every race's kept copy starts over. Not for the first settle, when nothing was seen as
 * anybody else. Mounted once, at the root.
 */
export function useForgetOnActingChange() {
  const queryClient = useQueryClient();
  useEffect(() => {
    let was = actingOrg();
    return onActingOrgChange((now) => {
      const before = was;
      was = now;
      if (before === null || before === now) return;
      setSwitching({ to: nextLabel, since: Date.now() });
      nextLabel = null;
      forgetEveryCopy();
      void queryClient.resetQueries();
    });
  }, [queryClient]);
}

/**
 * The acting organisation and the person's role in it, from their organisations — or that they
 * act as the deployment's administrator, and whether they may.
 */
export function useActingOrg(enabled: boolean): {
  org: OrgSummary | null;
  role: OrgRole | null;
  orgs: OrgSummary[];
  administrator: boolean;
  canAdminister: boolean;
} {
  const orgs = useMyOrgs(enabled);
  const me = useMe("online", enabled);
  const id = useActingOrgId();
  const org = orgs.data?.find((o) => o.id === id) ?? null;
  const canAdminister = Boolean(me.data?.can_administer);
  return { org, role: org?.role ?? null, orgs: orgs.data ?? [], administrator: canAdminister && id === ADMINISTRATOR, canAdminister };
}

/** The deployment's address, for a picture's `src` — empty on the deployment itself. */
export function useCloudBase() {
  return useQuery({ queryKey: ["cloud-base"], queryFn: cloudBase, staleTime: Infinity }).data ?? "";
}
