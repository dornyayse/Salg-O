import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";

import { type PrintingSettings, storeLevelSettings } from "@/print/printerProfileMatch";

import { onCloud, ORGS_PATH, type PublicOrgSummary } from "./orgs";
import { useActingOrgId } from "@/api/acting";
import { ADMINISTRATOR } from "@/lib/actingOrg";

/** Mirrors `steel_event::printing::ME_PRINTING_PATH` and `ORG_PRINTING_SUFFIX`. */
const ME_PRINTING_PATH = "/api/me/printing";
const orgPrintingPath = (id: string) => `${ORGS_PATH}/${encodeURIComponent(id)}/printing`;

const EMPTY: PrintingSettings = { printers: [], templates: {} };

/** The caller's own printers and slips, and which organisation they print for. */
export function useMyPrinting(enabled = true) {
  return useQuery({
    queryKey: ["printing", "me"] as const,
    queryFn: async () => ({ ...EMPTY, ...(await (await onCloud()).get<PrintingSettings>(ME_PRINTING_PATH)).data }),
    enabled,
    staleTime: 5 * 60_000,
    retry: false,
  });
}

/** An organisation's printers and slips: its members read them, its administrators write them. */
export function useOrgPrinting(orgId: string | null | undefined) {
  return useQuery({
    queryKey: ["printing", "org", orgId ?? ""] as const,
    queryFn: async () => ({ ...EMPTY, ...(await (await onCloud()).get<PrintingSettings>(orgPrintingPath(orgId ?? ""))).data }),
    enabled: Boolean(orgId),
    staleTime: 5 * 60_000,
    retry: false,
  });
}

export function useSaveMyPrinting() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: async (settings: PrintingSettings) =>
      (await (await onCloud()).put<PrintingSettings>(ME_PRINTING_PATH, settings)).data,
    onSuccess: (saved) => {
      client.setQueryData(["printing", "me"], saved);
      void client.invalidateQueries({ queryKey: ["printing", "org"] });
    },
  });
}

export function useSaveOrgPrinting(orgId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: async (settings: PrintingSettings) =>
      (await (await onCloud()).put<PrintingSettings>(orgPrintingPath(orgId), settings)).data,
    onSuccess: (saved) => client.setQueryData(["printing", "org", orgId], saved),
  });
}

/**
 * Keeps this device's copies of the levels a slip is printed with — the user's own and the
 * organisation they act as — fresh while a competition or the printer settings are open. What is
 * kept is what prints, so a venue whose uplink went prints with the last copy; a level that
 * answered "none" (no active organisation) is forgotten rather than kept stale.
 */
export function usePrintingLevels(enabled = true) {
  const mine = useMyPrinting(enabled);
  // The organisation this browser acts as (`docs/ACTING_AS.md`); the setting it replaced, for
  // somebody who has not settled on one yet.
  const acting = useActingOrgId();
  const active = (acting === ADMINISTRATOR ? null : acting) ?? mine.data?.active_org ?? null;
  const org = useOrgPrinting(enabled ? active : null);
  const profile = useQuery({
    queryKey: ["org-profile", active ?? ""] as const,
    queryFn: async () => (await (await onCloud()).get<PublicOrgSummary>(`${ORGS_PATH}/${encodeURIComponent(active ?? "")}/profile`)).data,
    enabled: enabled && Boolean(active),
    staleTime: 30 * 60_000,
    retry: false,
  });
  useEffect(() => {
    if (mine.data) storeLevelSettings("user", mine.data);
  }, [mine.data]);
  useEffect(() => {
    if (!mine.isSuccess) return;
    if (!active) storeLevelSettings("org", null);
    else if (org.data) storeLevelSettings("org", { ...org.data, name: profile.data?.name });
  }, [mine.isSuccess, active, org.data, profile.data?.name]);
  return { mine, org, active, orgName: profile.data?.name };
}
