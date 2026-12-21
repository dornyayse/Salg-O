import { isSynced, mirroredDocs, settledDocs } from "./eventSync";
import { type QueryClient, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import { orderedStages } from "@/lib/stageOrder";

export interface CollectionSpec {
  name: string;
  read: string;
  write: string;
  delete: string;
}

export interface FunctionSpec {
  name: string;
  capability: string;
  description?: string | null;
}

/**
 * A facility the host provides that this plugin asked for.
 *
 * Discriminated by `kind`, matching `steel_event::HostFeature`'s serde tag. The UI keys
 * off the presence of an entry, never off the plugin's id — that is what makes "appears
 * when a plugin requests it" true rather than a hard-coded list of which bundles get
 * which buttons.
 */
export type HostFeature = {
  kind: "category_import";
  collection: string;
  capability: string;
};

/** What a format grants the club that organises an event on it. */
export interface DefaultOrgGrant {
  min_org_role: "member" | "staff" | "admin" | "owner";
  event_role: "viewer" | "timekeeper" | "manager" | "owner";
}

export type CheckSeverity = "info" | "warning" | "blocking";

/** A condition the plugin wants shown above its stages while it holds. */
export interface ReadinessCheck {
  id: string;
  collection: string;
  condition: "empty" | "non_empty";
  severity: CheckSeverity;
  message: string;
  action_label?: string | null;
}

/**
 * One step of running an event, as the plugin wants it offered.
 *
 * The host puts these in its own navigation and links to `#{id}`; the plugin's UI opens
 * the matching section. `label` is one of the plugin's own strings, so it is translated
 * against the bundle's catalogue.
 */
export interface StageSpec {
  id: string;
  label: string;
  /** The collection whose size is worth showing beside the label, if any. */
  collection?: string | null;
  /** A field that, true or filled in, keeps a document out of that count — mirrors `StageSpec::uncounted_when`. */
  uncounted_when?: string | null;
  /** Count only documents whose field holds one of these — mirrors `StageSpec::counted_when`. */
  counted_when?: [string, string[]] | null;
  /** Count only the round being run, by this field — mirrors `StageSpec::counted_in_round`. */
  counted_in_round?: string | null;
  /**
   * The heading this stage sits under, if the plugin groups them.
   *
   * A group is the run of consecutive stages naming it — the manifest is validated so a
   * group cannot be split across two runs, which means the rail can draw headings by
   * walking the list once.
   */
  group?: string | null;
  /**
   * Whether a card read can be filed under this stage — the rounds of the format.
   *
   * A format that declares none is treated as it was before this existed: every stage is
   * offered, so an older bundle keeps its picker.
   */
  receives_readouts?: boolean;
  /** Shows the event's card reads as this stage's count — `StageSpec::counts_readouts`. */
  counts_readouts?: boolean;
  /**
   * Where the rounds under this stage come from, when they are **rows rather than
   * declarations** — mirrors `steel_formats::StageSpec::rounds_from`.
   *
   * Set, and the picker offers that collection's rows in `day` order instead of this stage;
   * `active_stage` then holds a document id and so does every read stamped from it. Why a
   * format would have rounds it cannot name in its source is in
   * `docs/READING_A_CARD.md`.
   *
   * Absent on an older server, which reads as "the stage is the round" — what every format
   * meant before this existed.
   */
  rounds_from?: string | null;
  /**
   * Whether this stage is one the event's public page offers.
   *
   * The results and the start list are what a race hands out; the entry desk and the
   * class setup are not. Declared per stage in the manifest rather than inferred from a
   * name, because which of its own screens a format considers publishable is the
   * format's knowledge.
   */
  public?: boolean;
}

export interface PluginManifest {
  id: string;
  name: string;
  version: string;
  description?: string | null;
  collections: CollectionSpec[];
  functions: FunctionSpec[];
  /** Non-empty exactly when this plugin can start an event — i.e. it is a format. */
  event_schemas?: { id: string; name: string; description?: string | null }[];
  host_features?: HostFeature[];
  default_access?: DefaultOrgGrant | null;
  checks?: ReadinessCheck[];
  /** The steps of running an event on this plugin — mirrors `steel_event::StageSpec`. */
  stages?: StageSpec[];
  /**
   * Whether a card read finds its round from the **card** rather than from a round somebody
   * chose at the desk — mirrors `Format::routes_readouts_by_run_order`.
   *
   * True means this format's rounds overlap, so there is no "round the finish is on" to
   * pick: at any moment one runner is reading out a qualification and the next a final. The
   * round selector and the gate that asks for one are both hidden, and the run's position on
   * the card decides — first run is the qualification, second is the final.
   *
   * Absent on an older server, which reads as false and keeps the picker it had.
   */
  routes_readouts_by_run_order?: boolean;
  /** Locale tags this bundle ships a message catalogue for. */
  locales?: string[];
  /** What a single round can be set to — mirrors `Format::round_settings`. */
  round_settings?: import("./events").ConfigField[];
}

/**
 * The stage opening a competition lands on, and the one carrying the race's machine: the
 * format's welcome page (`home`) where it has one, else its first stage. With no format the
 * stage page says so whatever the id.
 */
export function landingStage(format: PluginSummary | undefined): string {
  const stages = format?.manifest.stages ?? [];
  return (stages.find((s) => s.id === "home") ?? stages[0])?.id ?? "home";
}

/** Mirrors `steel_event::PluginSummary`. The Rhai source is never sent to the browser. */
export interface PluginSummary {
  id: string;
  name: string;
  version: string;
  description: string | null;
  installed_at: string;
  manifest: PluginManifest;
  /** False when the stored script no longer compiles — the plugin is listed but inert. */
  loaded: boolean;
}

/**
 * What the format this event runs declares: its collections, its stages, its columns.
 *
 * Suspense, because there is no partial version of this page. Every consumer used to read
 * it as `plugins.data ?? []`, and an empty array is not "still loading" — it is a complete,
 * confident answer meaning *this event has no stages*. So the nav rail and the tab bar drew
 * themselves empty, the stage route decided the stage did not exist, and then a moment
 * later everything appeared. Suspending says the true thing: nothing here is known yet.
 *
 * The event shell already suspends on the event itself, so this joins that wait rather than
 * adding one.
 */
export function useEventPlugins(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useSuspenseQuery({
    queryKey: ["event-plugins", backend, eventId],
    queryFn: () => eventPlugins(queryClient, backend, eventId),
    staleTime: () => whileSynced(eventId),
  });
}

/**
 * How long a race's format description is taken as current: for good while the page keeps a
 * copy of the race, because its sync brings a new one whenever the race's tag moves
 * (`api/eventSync`) — asking on every screen opened was sixty kilobytes each time.
 */
const whileSynced = (handle: string) => (isSynced(handle) ? Infinity : 0);

const asking = new Map<string, Promise<PluginSummary[]>>();

/**
 * A race's formats, asked **once whichever name the race goes by**. The address names a race
 * by its slug and the screens under it by its id, which were two cache entries and two
 * requests for one answer: a request under way for the other name is joined, and an answer it
 * brought a moment ago is taken.
 */
async function eventPlugins(queryClient: QueryClient, backend: Backend, handle: string): Promise<PluginSummary[]> {
  const names = new Set([handle]);
  for (const [, event] of queryClient.getQueriesData<{ id?: string; slug?: string }>({ queryKey: ["events", backend] })) {
    if (event && typeof event.id === "string" && (event.id === handle || event.slug === handle)) {
      names.add(event.id);
      if (event.slug) names.add(event.slug);
    }
  }
  for (const name of names) {
    const under = asking.get(`${backend}:${name}`);
    if (under) return under;
    if (name === handle) continue;
    const other = queryClient.getQueryState<PluginSummary[]>(["event-plugins", backend, name]);
    if (other?.data && Date.now() - other.dataUpdatedAt < 10_000) return other.data;
  }
  const key = `${backend}:${handle}`;
  const answer = apis[backend]
    .get<PluginSummary[]>(`/api/events/${handle}/plugins`)
    .then((r) => r.data)
    .finally(() => asking.delete(key));
  asking.set(key, answer);
  return answer;
}

/**
 * Whether this event has a start desk — its format shows the `start_check` stage, which a
 * format without one never declares and an event with start times turned off hides
 * (`hidden_when_setting`). What decides whether a station may tick runners off at the start.
 * `undefined` until known, and outside an event.
 */
export function useHasStartDesk(eventId: string | undefined, backend: Backend = "online"): boolean | undefined {
  const queryClient = useQueryClient();
  const { data } = useQuery({
    queryKey: ["event-plugins", backend, eventId],
    enabled: Boolean(eventId),
    queryFn: () => eventPlugins(queryClient, backend, eventId ?? ""),
    staleTime: () => whileSynced(eventId ?? ""),
  });
  if (!eventId || !data) return undefined;
  return data.some((plugin) => plugin.manifest.stages?.some((stage) => stage.id === "start_check"));
}

/** One fired readiness condition, ready to render. Mirrors `steel_event::ReadinessItem`. */
export interface ReadinessItem {
  plugin_id: string;
  plugin_name: string;
  check_id: string;
  severity: CheckSeverity;
  /** English source text. Translated client-side against the declaring plugin's catalogue. */
  message: string;
  action_label?: string | null;
  collection: string;
  count: number;
}

/**
 * What this event's own plugins say still needs doing.
 *
 * Not suspense: a stage is worth showing without it, and a readiness check that is
 * slow to evaluate must not hold back the page it annotates.
 */
export function useEventReadiness(
  eventId: string,
  backend: Backend = "online",
) {
  return useQuery({
    queryKey: ["event-readiness", backend, eventId],
    enabled: Boolean(eventId),
    queryFn: async () =>
      (
        await apis[backend].get<ReadinessItem[]>(
          `/api/events/${eventId}/readiness`,
        )
      ).data,
  });
}

/**
 * One whole (small) collection of a format's documents.
 *
 * The rule this bends — never fetch a whole collection — is about the collection that grows
 * with the size of the race. A series' stages are two rows on Sunday and five at O-Ringen,
 * and the alternative is a bar that cannot name the round it is filing cards into.
 */
export function usePluginCollection<T = Record<string, unknown>>(
  eventId: string,
  pluginId: string | undefined,
  collection: string | undefined,
  backend: Backend = "online",
) {
  return useQuery({
    queryKey: ["plugin-data", backend, eventId, pluginId, collection],
    enabled: Boolean(eventId && pluginId && collection),
    retry: false,
    staleTime: 30_000,
    queryFn: async () =>
      (backend === "online" ? await settledDocs<T>(eventId, collection ?? "") : mirroredDocs<T>(eventId, collection ?? "")) ??
      (
        await apis[backend].get<T[]>(
          `/api/events/${eventId}/plugins/${pluginId}/data/${collection}`,
        )
      ).data,
  });
}

/**
 * The number beside a stage in the rail: its collection's documents, less
 * those the stage says do not count — `uncounted_when`, `counted_when`, and `counted_in_round`
 * for the round being run (the event's active stage, or its first before anybody chose).
 *
 * **Cached as the collection is**: the same query the screens read, so it costs nothing
 * while the start check is open, refetches with the refresh clock, and is redrawn the moment a
 * tick invalidates it — no counter stored anywhere to fall out of step with the ticks.
 */
export function useStageCount(
  eventId: string,
  pluginId: string,
  stage: Pick<StageSpec, "collection" | "uncounted_when" | "counted_when" | "counted_in_round">,
  activeStage: string | null | undefined,
): number | null {
  const docs = usePluginCollection<Record<string, unknown>>(eventId, pluginId, stage.collection ?? undefined).data;
  const roundField = stage.counted_in_round ?? null;
  const stages = usePluginCollection<{ id?: string; date?: string; day?: number; zero_time?: string }>(
    eventId,
    roundField && !activeStage ? pluginId : undefined,
    "stages",
  ).data;
  if (!Array.isArray(docs)) return null;
  const round = roundField ? (activeStage ?? orderedStages(stages ?? [])[0]?.id ?? null) : null;
  if (roundField && !round) return null;
  const [field, values] = stage.counted_when ?? [null, []];
  return docs.filter((doc) => {
    if (stage.uncounted_when) {
      const flag = doc?.[stage.uncounted_when];
      if (flag && flag !== "false") return false;
    }
    if (field && !values.includes(String(doc?.[field] ?? ""))) return false;
    if (roundField && doc?.[roundField] !== round) return false;
    return true;
  }).length;
}

// ---- getting a format onto this machine -------------------------------------

/** What happened to one of an event's formats — mirrors `steel_event::PluginOutcome`. */
export type PluginOutcome =
  | { state: "present"; id: string }
  | { state: "missing"; id: string; why: string };

/** Mirrors `steel_event::EnsureReport`. */
export interface EnsureReport {
  event_id: string;
  plugins: PluginOutcome[];
  ready: boolean;
}

