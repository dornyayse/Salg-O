import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import type { MasterInfo } from "./master";
import { invalidateEventData } from "./eventData";

/** One change a demoted machine still has — mirrors `steel_event::StrandedChange`. */
export interface StrandedChange {
  /** Position in that machine's log. The handle for selecting and sending. */
  seq: number;
  at: string;
  actor_uid?: string | null;
  kind: "write" | "delete" | "readout";
  plugin_id?: string | null;
  collection?: string | null;
  doc_id?: string | null;
  /** What this machine believes the document is. Absent for a deletion. */
  mine?: unknown;
  /** What the machine now in charge holds for the same document. */
  theirs?: unknown;
  /** Whether sending it would replace something different. The field to read before
   * ticking the box. */
  would_overwrite: boolean;
}

/** Everything a demoted machine is still holding — mirrors `steel_event::Handover`. */
export interface Handover {
  session_id: string;
  closed_at?: string | null;
  ended_because?: "released" | "transferred" | "forced" | "lapsed" | null;
  acknowledged_seq: number;
  now_running?: MasterInfo | null;
  /** False when the destination could not be asked, so `theirs` means "not known"
   * rather than "not there". */
  destination_reachable: boolean;
  items: StrandedChange[];
  truncated: boolean;
}

/**
 * What this machine is still holding after being taken off a race.
 *
 * Asked of the **local** server, because that is where the stranded work is: the machine
 * that was demoted is the only one with a copy. In a browser that is not on such a
 * machine the request simply fails and the card renders nothing, which is the correct
 * answer to "is anything stranded here".
 */
export function useHandover(eventId: string, backend: Backend = "local") {
  return useQuery({
    queryKey: ["handover", backend, eventId],
    enabled: Boolean(eventId),
    // Polled, because this appears the moment somebody elsewhere takes the race away —
    // there is nothing local to notice it. Not after a failure: a cloud page on a computer
    // running no app asks once, rather than failing every half minute of a race day (Salgó
    // Kupa 2026: 263 of the day's 758 page errors were this).
    refetchInterval: (query) => (query.state.status === "error" ? false : 30_000),
    retry: false,
    queryFn: async () => {
      const { data } = await apis[backend].get<Handover>(
        `/api/events/${eventId}/handover`,
      );
      return { ...data, items: Array.isArray(data?.items) ? data.items : [] };
    },
  });
}

/** What became of each change sent on — mirrors `steel_event::SendResult`. */
export interface SendResult {
  seq: number;
  status?: string | null;
  error?: string | null;
}

/** Sends the ticked changes to whoever is running the event now. */
export function useSendHandover(backend: Backend = "local") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ eventId, seqs }: { eventId: string; seqs: number[] }) => {
      const { data } = await apis[backend].post<{
        sent: number;
        failed: number;
        results: SendResult[];
      }>(`/api/events/${eventId}/handover`, { seqs });
      return data;
    },
    // What was sent is now the event's data, and the handover list is shorter.
    onSuccess: (_sent, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}

/** Gives up on what is left, without touching this machine's own history of it. */
export function useDiscardHandover(backend: Backend = "local") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (eventId: string) => {
      const { data } = await apis[backend].delete<{ discarded: number }>(
        `/api/events/${eventId}/handover`,
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["handover", backend] }),
  });
}
