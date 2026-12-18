import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { apis } from "./client";
import { useEvent } from "./events";
import { REGISTRY_PATH } from "./grid";

/**
 * The deployment's register of competitors, kept by source — mirrors `steel_event::registry`.
 * Administrators only; 404 to anybody else.
 */
export interface RegistryMeta {
  source: string;
  count: number;
  imported_at: string;
  imported_by: string;
  file_created?: string | null;
  /** The latest import of each kind of file — `iof_xml`, `oe_csv`. */
  files?: Record<string, { count: number; imported_at: string; file_created?: string | null }>;
}

/** Which kind of file a source is fed: each replaces only the people it brought. */
export function registryFileKind(name: string): "oe_csv" | "iof_xml" {
  return /\.csv$/i.test(name) ? "oe_csv" : "iof_xml";
}

/** The sources an import may name — `steel_event::registry::SOURCES`. */
export const REGISTRY_SOURCES = ["MTFSZ"] as const;

export function useRegistrySources() {
  return useQuery({
    queryKey: ["super-admin", "registry"],
    queryFn: async () => (await apis.online.get<RegistryMeta[]>(REGISTRY_PATH)).data,
  });
}

/**
 * Replaces everything one source holds with the people in an IOF competitor list or OE's
 * competitor archive (CSV). The file goes as **bytes**, untouched: the archive is not UTF-8,
 * and reading it as text here would ruin its accents before the server could decode them.
 * The server refuses — replacing nothing — if it cannot read it.
 */
export function useImportRegistry() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ source, file }: { source: string; file: File }) =>
      (
        await apis.online.post<RegistryMeta>(`${REGISTRY_PATH}/${encodeURIComponent(source)}/import`, await file.arrayBuffer(), {
          headers: { "content-type": /\.csv$/i.test(file.name) ? "text/csv" : "application/xml" },
          // A federation's list is megabytes, and read in one go on the other end.
          timeout: 120_000,
        })
      ).data,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["super-admin", "registry"] });
      void queryClient.invalidateQueries({ queryKey: ["grid", "online", "registry"] });
    },
  });
}

/**
 * Empties one source — both its files' people. Entries filled from it keep what was written;
 * "Fill from the register" re-links their register ids once the source is imported again.
 */
export function useResetRegistry() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (source: string) => {
      await apis.online.delete(`${REGISTRY_PATH}/${encodeURIComponent(source)}`);
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["super-admin", "registry"] });
      void queryClient.invalidateQueries({ queryKey: ["grid", "online", "registry"] });
    },
  });
}

/** One person found in the register, as an entry form takes them — `registry::RegistryHit`. */
export interface RegistryHit {
  id: string;
  source: string;
  source_id: string | null;
  /** MTFSZ's database number (the XML list's `HOFPersonId`). */
  hof_id?: string | null;
  /** MTFSZ's competitor code (`7870417AB`) — the OE archive's id, and e-nevezes's `Person/Id`. */
  mtfsz_id?: string | null;
  /** The IOF's number for them. */
  iof_id?: string | null;
  family: string;
  given: string;
  name: string;
  club: string | null;
  birth_year: number | null;
  sex: string | null;
  si_card: string | null;
}

/**
 * People in the register matching what was typed, for an entry form: any role that may enter
 * a runner, on the server that holds the event. Two characters at least; a machine running a
 * race holds no register and answers nothing.
 */
export function useRegisterSearch(eventId: string, query: string) {
  const q = query.trim();
  return useQuery({
    queryKey: ["registry-search", eventId, q],
    enabled: Boolean(eventId) && q.length >= 2,
    staleTime: 60_000,
    retry: false,
    placeholderData: (previous) => previous,
    queryFn: async () =>
      (await apis.online.get<RegistryHit[]>(`/api/events/${encodeURIComponent(eventId)}/registry`, { params: { q } }))
        .data,
  });
}

/** The register's one person for each entry, where there is exactly one — keyed as asked. */
export async function matchRegister(
  eventId: string,
  people: {
    key: string;
    name: string;
    club?: string | null;
    birth_year?: number | null;
    /** The entry system's id for the person; one the register knows finds them outright. */
    person_id?: string | null;
    /** The register id the entry holds; still in the register, it is the answer. */
    register_id?: string | null;
  }[],
): Promise<Record<string, RegistryHit>> {
  return (
    await apis.online.post<Record<string, RegistryHit>>(
      `/api/events/${encodeURIComponent(eventId)}/registry/match`,
      { people },
    )
  ).data;
}

/**
 * What a person from the register writes into an entry: only fields the entry has, and only
 * what the register knows — a person with no card on file does not clear the one typed.
 * Names apart where the entry keeps them apart, whole where it does not.
 */
export function registerPatch(hit: RegistryHit, fields: ReadonlySet<string>): Record<string, unknown> {
  const patch: Record<string, unknown> = {};
  const put = (field: string, value: unknown) => {
    if (fields.has(field) && value !== null && value !== undefined && value !== "") patch[field] = value;
  };
  if (fields.has("last_name") || fields.has("first_name")) {
    put("last_name", hit.family);
    put("first_name", hit.given);
  } else {
    put("name", hit.name);
  }
  put("club", hit.club);
  put("si_card", hit.si_card);
  put("birth_year", hit.birth_year);
  put("iof_id", hit.iof_id);
  // IOF's letters; anything else the register holds is not a gender an entry can take.
  put("sex", hit.sex === "M" || hit.sex === "F" ? hit.sex : null);
  // The register's own id: in its own column where the format has one, else as the entry's
  // person id (the mikrosprint's, which has no other).
  if (fields.has("register_id")) {
    put("register_id", hit.source_id);
    // MTFSZ's code is what an entry list carries as the person's id, so an entry given it
    // here is recognised by the next import of that list.
    put("person_id", hit.mtfsz_id);
  } else put("person_id", hit.source_id);
  return patch;
}

/** `current` with `source` added — the `+`-joined list an entry's `data_source` holds. */
export function withSource(current: unknown, source: string): string {
  const sources = String(current ?? "")
    .split("+")
    .map((s) => s.trim())
    .filter(Boolean);
  if (source && !sources.includes(source)) sources.push(source);
  return sources.join(" + ");
}

/** Says where a person's details came from, on a format whose entries keep that. */
export function registerSource(
  hit: RegistryHit,
  fields: ReadonlySet<string>,
  current: Record<string, unknown>,
): Record<string, unknown> {
  return fields.has("data_source") ? { data_source: withSource(current.data_source, hit.source) } : {};
}

/** The registers an event uses — its setting, or every one where it has none. Empty: none. */
export function useEventRegisters(eventId: string): string[] {
  const { data } = useEvent(eventId);
  return data.registers ?? [...REGISTRY_SOURCES];
}
