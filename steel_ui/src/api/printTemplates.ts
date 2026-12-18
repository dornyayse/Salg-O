import { useMutation, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import type { SlipDoc } from "@/print/doc";
import type { StoredTemplate } from "@/print/template";

import { onAMachine } from "@/lib/environment";

import { type Backend, apis, cloudBase } from "./client";

/**
 * The slip each event type prints.
 *
 * One template per event type — the schema an organiser picks — and one for the whole
 * deployment rather than one per race: a club's slip is the club's slip, whichever of this
 * year's races it comes out of.
 *
 * Reading is for anybody signed in, because whoever is at the finish printing them is
 * usually the person with the fewest rights on the event. Writing is refused by the server
 * to anybody who is not a global administrator.
 */

/** Mirrors `steel_event::api::PRINT_TEMPLATES_PATH`. */
export const PRINT_TEMPLATES_PATH = "/api/print-templates";

/** Mirrors `steel_event::TemplateSummary`. */
export interface TemplateSummary extends StoredTemplate {
  schema_id: string;
  schema_name: string;
  format_id: string;
  format_name: string;
  customised: boolean;
  updated_at?: string;
}

/**
 * Mirrors `steel_event::PrintTemplate` — and carries **both** representations.
 *
 * `html` is the wire's floor, so a steel_app on an older build still gets paper; `doc` is
 * what the editor and the thermal compiler read. `print/template.ts` decides which of them
 * a given template actually is.
 */
export interface PrintTemplate extends StoredTemplate {
  schema_id: string;
  customised: boolean;
  updated_at?: string;
}

/** Every event type this deployment carries, with its slip. For the editor. */
export function usePrintTemplates(backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["print-templates", backend],
    queryFn: async () =>
      (await apis[backend].get<TemplateSummary[]>(PRINT_TEMPLATES_PATH)).data ?? [],
  });
}

/** The key one event type's slip is cached under, shared by the loader in `print/`. */
export function printTemplateKey(schemaId: string, backend: Backend = "online") {
  return ["print-template", backend, schemaId] as const;
}

/** Fetches one event type's slip. Used by the printer, which loads it on first use. */
export async function fetchPrintTemplate(
  schemaId: string,
  backend: Backend = "online",
): Promise<PrintTemplate> {
  const path = `${PRINT_TEMPLATES_PATH}/${schemaId}`;
  // **On a machine, the cloud's slip.** A template is the deployment's — edited on the cloud,
  // and nothing syncs it down — so a machine's own server only ever holds the built-in one:
  // the APK and the desktop app printed that whatever had been saved. Asked of the cloud, then
  // remembered on this device, so a finish whose uplink has gone still prints the club's slip;
  // the machine's own answer only for a device that has never reached the cloud.
  if (onAMachine()) {
    const base = await cloudBase();
    if (base) {
      try {
        const { data } = await apis[backend].get<PrintTemplate>(path, { baseURL: base });
        remember(schemaId, data);
        return data;
      } catch {
        const held = remembered(schemaId);
        if (held) return held;
      }
    }
  }
  const { data } = await apis[backend].get<PrintTemplate>(path);
  remember(schemaId, data);
  return data;
}

/** How often an open competition asks whether its format's slip has changed. */
export const SLIP_REFRESH_MS = 5 * 60_000;

/**
 * The format's slip, **from this device first**: the copy kept from the last time it was
 * fetched is what prints, at once, and the server is asked in the background — every few
 * minutes while a competition is open, and when somebody presses refresh. A slip never waits
 * on the network once this device has seen one, which over a venue's uplink was most of the
 * time a slip took.
 */
export function useSlipTemplateCache(schemaId: string | undefined) {
  const held = schemaId ? heldPrintTemplate(schemaId) : null;
  return useQuery({
    queryKey: printTemplateKey(schemaId ?? ""),
    queryFn: () => fetchPrintTemplate(schemaId ?? ""),
    enabled: Boolean(schemaId),
    initialData: held?.template,
    initialDataUpdatedAt: held?.fetchedAt,
    staleTime: SLIP_REFRESH_MS,
    refetchInterval: SLIP_REFRESH_MS,
    refetchIntervalInBackground: true,
  });
}

/** The copy of a format's slip this device holds, and when it was fetched. */
export function heldPrintTemplate(schemaId: string): { template: PrintTemplate; fetchedAt: number } | null {
  const template = remembered(schemaId);
  if (!template) return null;
  let fetchedAt = 0;
  try {
    fetchedAt = Number(localStorage.getItem(`${HELD_KEY(schemaId)}.at`) ?? 0);
  } catch {
    // Unknown: old enough to be refreshed at once.
  }
  return { template, fetchedAt };
}

const HELD_KEY = (schemaId: string) => `steel.printTemplate.${schemaId}`;

function remember(schemaId: string, template: PrintTemplate) {
  try {
    localStorage.setItem(HELD_KEY(schemaId), JSON.stringify(template));
    localStorage.setItem(`${HELD_KEY(schemaId)}.at`, String(Date.now()));
  } catch {
    // Storage full or refused: the next print asks the cloud again.
  }
}

function remembered(schemaId: string): PrintTemplate | null {
  try {
    const held = localStorage.getItem(HELD_KEY(schemaId));
    return held ? (JSON.parse(held) as PrintTemplate) : null;
  } catch {
    return null;
  }
}

export function useSavePrintTemplate(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      schemaId,
      html,
      doc,
    }: {
      schemaId: string;
      html: string;
      doc?: SlipDoc;
    }) => {
      // Both, always, and the HTML is the one the editor just compiled from the document —
      // see `PrintTemplate`. A save that sent only the document would be a slip an older
      // machine cannot print.
      const { data } = await apis[backend].put<PrintTemplate>(
        `${PRINT_TEMPLATES_PATH}/${schemaId}`,
        { html, doc },
      );
      return data;
    },
    onSuccess: (_data, { schemaId }) => {
      void queryClient.invalidateQueries({ queryKey: ["print-templates", backend] });
      void queryClient.invalidateQueries({ queryKey: ["print-template", backend, schemaId] });
    },
  });
}

/** Puts an event type back on the built-in default. */
export function useResetPrintTemplate(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (schemaId: string) => {
      await apis[backend].delete(`${PRINT_TEMPLATES_PATH}/${schemaId}`);
    },
    onSuccess: (_data, schemaId) => {
      void queryClient.invalidateQueries({ queryKey: ["print-templates", backend] });
      void queryClient.invalidateQueries({ queryKey: ["print-template", backend, schemaId] });
    },
  });
}
