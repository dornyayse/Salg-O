import { useMutation, useQueryClient, useQuery } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import { EVENTS_PATH } from "./events";
import { invalidateEventData } from "./eventData";

/**
 * Moving an event onto another format.
 *
 * A format's shape changes and the events that ran on the old one are still there. The
 * server's half is `steel_event::migrate`, which says why this is an act of the application
 * rather than a script: a write straight into the store reaches no history, no follower, and
 * no laptop mastering the race.
 *
 * **Two calls, and the first is the safe one.** A dry run answers with the whole plan and
 * writes nothing; only a request that says `dry_run: false` does anything. The screen shows
 * the plan first for exactly that reason — the person pressing this is about to rewrite the
 * shape of a race they may be running on Saturday.
 */

/** Mirrors `steel_event::MIGRATIONS_SUFFIX`. */
export const MIGRATIONS_SUFFIX = "migrations";

/** Mirrors `steel_event::migrate_http::MigrationSummary`. */
export interface MigrationSummary {
  id: string;
  label: string;
  describe: string;
  to_format: string;
  to_schema: string;
  /** The version it brings the event to; absent on a move between formats. */
  version?: string;
}

/** One document a migration would write. */
export interface DocWrite {
  collection: string;
  id: string;
  doc: Record<string, unknown>;
}

/** Mirrors `steel_event::migrate::Plan`. */
export interface MigrationPlan {
  writes: DocWrite[];
  readouts: { readout_id: string; stage_id: string | null }[];
  schema?: { plugin_id: string; schema_id: string } | null;
  notes: string[];
}

/** Mirrors `steel_event::migrate::Applied`. */
export interface MigrationApplied {
  /** How to undo the whole thing — one operation in the event's history. */
  operation_id: string;
  documents_written: number;
  readouts_filed: number;
  notes: string[];
}

export type MigrationOutcome =
  | ({ outcome: "planned" } & MigrationPlan)
  | ({ outcome: "applied" } & MigrationApplied);

/**
 * What this event could be moved onto, which is usually nothing.
 *
 * `useQuery` rather than a suspense one: a settings page that cannot load because this
 * answer is slow is worse than a card that appears a moment late, and on a machine with no
 * uplink this is exactly the request that hangs.
 */
export function useMigrations(eventId: string, backend: Backend = "online") {
  return useQuery({
    queryKey: ["migrations", backend, eventId],
    queryFn: async () =>
      (
        await apis[backend].get<MigrationSummary[]>(
          `${EVENTS_PATH}/${eventId}/${MIGRATIONS_SUFFIX}`,
        )
      ).data ?? [],
  });
}

/** Asks what would happen, or makes it happen. */
export function useRunMigration(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, dryRun }: { id: string; dryRun: boolean }) => {
      const { data } = await apis[backend].post<MigrationOutcome>(
        `${EVENTS_PATH}/${eventId}/${MIGRATIONS_SUFFIX}/${id}`,
        { dry_run: dryRun },
      );
      return data;
    },
    onSuccess: (data) => {
      // Only a real run changed anything. Invalidating after a dry run would refetch the
      // event and its documents to show what has not happened.
      if (data.outcome !== "applied") return;
      void queryClient.invalidateQueries({ queryKey: ["events", backend, eventId] });
      void queryClient.invalidateQueries({ queryKey: ["migrations", backend, eventId] });
      invalidateEventData(queryClient, eventId);
    },
  });
}
