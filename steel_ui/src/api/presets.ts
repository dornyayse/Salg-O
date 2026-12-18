import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import type { IntlShape } from "react-intl";

import { PRESET_TEXT, stageName } from "@/lib/presetText";

import { type Backend, apis } from "./client";
import type { ConfigField, EventSchemaOption } from "./events";

/** Mirrors `steel_event::api::PRESETS_PATH` and `SUPER_ADMIN_PRESETS_PATH`. */
const PRESETS_PATH = "/api/presets";
const SUPER_ADMIN_PRESETS_PATH = "/api/super-admin/presets";

/** A named set of an event's settings — `steel_event::presets::Preset`. */
export interface Preset {
  id: string;
  name: string;
  description: string;
  plugin_id: string;
  schema_id: string;
  config: Record<string, unknown>;
  updated_at?: string;
  /** The slip a competition made from it starts with; absent, the format's template. */
  print_template?: { html: string; doc?: unknown } | null;
  /** The rounds a competition made from it starts with — `steel_event::presets::PresetStage`. */
  stages?: { name: string; day: number; zero_time?: string; settings?: Record<string, unknown> }[] | null;
  /** The organisation whose template it is, offered to its members; absent, the deployment's. */
  org?: string | null;
  /** The federation's championship it is; one made from it starts with `categories`. */
  championship?: string | null;
  /** The championships it is one race of (`woc`), where a level of race has several. */
  series?: string | null;
  categories?: string[];
  /** The categories usually run beside it, made with it unless somebody says not. */
  side_categories?: string[];
}

/** The preset that is only a name — `steel_event::presets::EMPTY`. Its base is the defaults. */
export const EMPTY_PRESET = "empty";

/** The presets an event on `schema` can have: its own, and the empty one. */
export function presetsFor(presets: Preset[] | undefined, schema: { plugin_id: string; id: string } | undefined) {
  return (presets ?? []).filter(
    (p) => p.id === EMPTY_PRESET || (p.plugin_id === schema?.plugin_id && p.schema_id === schema?.id),
  );
}

/** A preset's name in the reader's language; the empty one has no stored name of its own. */
export function presetName(intl: IntlShape, preset: { id: string; name: string; updated_at?: string }) {
  if (preset.id === EMPTY_PRESET) return intl.formatMessage({ defaultMessage: "Empty", description: "Name of the preset that holds no settings" });
  const ours = preset.updated_at ? undefined : PRESET_TEXT[preset.id];
  return ours ? intl.formatMessage(ours.name) : preset.name;
}

/** What it makes, in the reader's language. */
export function presetAbout(intl: IntlShape, preset: Pick<Preset, "id" | "description" | "updated_at">) {
  const ours = preset.updated_at ? undefined : PRESET_TEXT[preset.id];
  return ours ? intl.formatMessage(ours.about) : preset.description;
}

/** A template's stages, named in the reader's language where the template is as it came. */
export const presetStages = (intl: IntlShape, preset: Preset | undefined) =>
  (preset?.stages ?? []).map((stage) => (preset?.updated_at || preset?.org ? stage : { ...stage, name: stageName(intl, stage.name) }));

/** As a form holds an answer: text, a list comma-joined. */
export function answerText(value: unknown): string {
  if (Array.isArray(value)) return value.join(",");
  if (value === null || value === undefined) return "";
  if (typeof value === "object") return stableJson(value);
  return String(value);
}

/** An object as JSON with its keys sorted and empty objects left out — "" when nothing is left — so
 * two equal answers are equal text. */
export function stableJson(value: unknown): string {
  const tidy = (v: unknown): unknown => {
    if (v === null || typeof v !== "object" || Array.isArray(v)) return v;
    const entries = Object.entries(v as Record<string, unknown>)
      .map(([k, inner]) => [k, tidy(inner)] as const)
      .filter(([, inner]) => !(inner && typeof inner === "object" && !Array.isArray(inner) && Object.keys(inner).length === 0))
      .sort(([a], [b]) => a.localeCompare(b));
    return Object.fromEntries(entries);
  };
  const tidied = tidy(value);
  return tidied && typeof tidied === "object" && Object.keys(tidied).length === 0 ? "" : JSON.stringify(tidied);
}

/**
 * What a setting is on a preset — its own answer, else the field's default — as form text. This
 * is the base an event's setting is compared with.
 */
export function baseValue(preset: Preset | undefined, field: ConfigField): string {
  const own = preset?.config[field.key];
  if (own !== undefined) return answerText(own);
  return answerText(field.default ?? (field.kind === "boolean" ? false : ""));
}

/** Every setting of `schema` on `preset`, as form answers. */
export function presetBase(preset: Preset | undefined, schema: EventSchemaOption): Record<string, string> {
  return Object.fromEntries(
    schema.config.filter((f) => !f.creation_only && !f.generated).map((f) => [f.key, baseValue(preset, f)]),
  );
}

export function usePresets(backend: Backend = "online") {
  return useQuery({
    queryKey: ["presets", backend],
    queryFn: async () => (await apis[backend].get<Preset[]>(PRESETS_PATH)).data,
    staleTime: 60_000,
  });
}

/** Keeps a competition as an organisation's template; one of that name there is replaced. */
export function useSaveTemplate() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (template: Omit<Preset, "id"> & { org: string }) => (await apis.online.post<Preset>(PRESETS_PATH, { ...template, id: "" })).data,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["presets"] }),
  });
}

export function useDeleteTemplate() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      await apis.online.delete(`${PRESETS_PATH}/${encodeURIComponent(id)}`);
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["presets"] }),
  });
}

export function useSavePreset() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (preset: Preset) =>
      (await apis.online.put<Preset>(`${SUPER_ADMIN_PRESETS_PATH}/${encodeURIComponent(preset.id)}`, preset)).data,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["presets"] }),
  });
}

export function useDeletePreset() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      await apis.online.delete(`${SUPER_ADMIN_PRESETS_PATH}/${encodeURIComponent(id)}`);
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["presets"] }),
  });
}
