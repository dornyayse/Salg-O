import { type QueryClient, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import { invalidateEventData } from "./eventData";
import { type MasterInfo, submitIntent } from "./master";

/**
 * Work the server is doing on this event's behalf.
 *
 * Mirrors `steel_event::jobs`. The browser asks for a job and then only watches it, which
 * is the whole point: a hundred and eighty writes used to be a hundred and eighty requests
 * from the page, and a reload halfway through left half a field entered with nothing on
 * screen admitting it.
 */

export type JobStatus = "queued" | "running" | "done" | "failed" | "interrupted";

/** Mirrors `steel_event::jobs::Job`, minus the operations — the browser never needs them. */
export interface Job {
  id: string;
  event_id: string;
  label: string;
  status: JobStatus;
  total: number;
  done: number;
  error?: string | null;
  actor_uid: string;
  operation_id: string;
  created_at: string;
  finished_at?: string | null;
  /** Not a job on this server: sent as a change to the machine running the race, and
   * followed in the person's list of changes. Never sent by a server. */
  queued_change?: boolean;
}

/** Whether this job is still going to change something. */
export function isLive(job: Job): boolean {
  return job.status === "queued" || job.status === "running";
}

/** How to apply a plain list of documents a plugin function returned. */
export interface JobApply {
  collection: string;
  mode: "replace" | "append" | "upsert";
}

export type JobRequest =
  | {
      kind: "invent";
      plugin_id: string;
      function: string;
      input?: unknown;
      label: string;
    }
  | {
      kind: "plugin_function";
      plugin_id: string;
      function: string;
      input?: unknown;
      apply?: JobApply;
      label: string;
    }
  | {
      /** The rows ticked in a grid, removed as one job — see `DataGrid`. */
      kind: "bulk_delete";
      plugin_id: string;
      collection: string;
      ids: string[];
      label: string;
    };

const jobsKey = (backend: Backend, eventId: string) => ["event-jobs", backend, eventId];

/**
 * This event's queue.
 *
 * Two speeds. While something is running it polls every two seconds, because a progress
 * bar that moves once every thirty is not a progress bar. When the queue is quiet it falls
 * back to the shared refresh clock's own invalidation and stops asking — a phone left open
 * on a results table should not be making a request every two seconds all afternoon for a
 * list that is empty.
 */
export function useJobs(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: jobsKey(backend, eventId),
    enabled: Boolean(eventId),
    refetchInterval: (query) => {
      const jobs = query.state.data ?? [];
      return jobs.some(isLive) ? 2000 : false;
    },
    queryFn: async () => {
      const { data } = await apis[backend].get<{ jobs: Job[] }>(
        `/api/events/${eventId}/jobs`,
      );
      const jobs = data.jobs ?? [];
      // A job that was running and is not any more has written to the event — four hundred
      // entries invented, or every one removed — and nothing else will say so. Noticed here,
      // where the queue is already being polled, so no screen has to watch its own job.
      const before = queryClient.getQueryData<Job[]>(jobsKey(backend, eventId)) ?? [];
      const wasLive = new Set(before.filter(isLive).map((job) => job.id));
      if (jobs.some((job) => wasLive.has(job.id) && !isLive(job))) {
        invalidateEventData(queryClient, eventId);
      }
      return jobs;
    },
  });
}

/**
 * Puts a job just accepted into the cached queue as running, then asks for the real one.
 *
 * A short job — removing sixty entries — is often finished by the time the queue is next
 * read, and `useJobs` only invalidates the event's data for a job it saw running. Seeding it
 * here is what lets it see that.
 */
function trackJob(queryClient: QueryClient, backend: Backend, eventId: string, job: Job) {
  queryClient.setQueryData<Job[]>(jobsKey(backend, eventId), (jobs = []) => [
    { ...job, status: isLive(job) ? job.status : "queued" },
    ...jobs.filter((other) => other.id !== job.id),
  ]);
  void queryClient.invalidateQueries({ queryKey: jobsKey(backend, eventId) });
}

/**
 * Asks the server to do something long.
 *
 * Resolves when the job is **accepted**, not when it is finished. A caller that awaited
 * completion would be back where this started — a browser holding a request open for two
 * minutes and losing the work if it goes away.
 */
export function useStartJob(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (request: JobRequest): Promise<Job> => {
      try {
        const { data } = await apis[backend].post<Job>(`/api/events/${eventId}/jobs`, request);
        return data;
      } catch (error) {
        // The race is borrowed by a machine somewhere else. The work goes to it as one
        // queued change and runs there against its own data — not as the hundreds of
        // documents this page would compute from a copy that may be minutes old.
        const answer = (error as { response?: { status?: number; data?: Record<string, unknown> } })
          .response;
        const refusal = answer?.data;
        if (
          answer?.status !== 409 ||
          !refusal?.master ||
          !refusal.queue_path ||
          refusal.offline_only ||
          refusal.frozen
        ) {
          throw error;
        }
        const here = refusal.use_queue === true;
        const master = refusal.master as MasterInfo;
        const { intent } = await submitIntent(
          eventId,
          { kind: "job", request },
          here ? { ...master, lan_url: null } : master,
          backend,
        );
        if (intent.status === "rejected") throw new Error(intent.error ?? "refused");
        return {
          id: intent.id,
          event_id: eventId,
          label: request.label,
          status: "queued",
          total: 0,
          done: 0,
          actor_uid: intent.submitted_by,
          operation_id: intent.id,
          created_at: intent.submitted_at,
          queued_change: true,
        };
      }
    },
    onSuccess: (job) => {
      if (job.queued_change) {
        // Followed in the person's list of changes, not in this machine's job queue.
        void queryClient.invalidateQueries({ queryKey: ["event-queue", backend, eventId] });
        return;
      }
      trackJob(queryClient, backend, eventId, job);
    },
  });
}

/** Runs what is left of an interrupted or failed job. */
export function useRetryJob(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (jobId: string) => {
      const { data } = await apis[backend].post<Job>(
        `/api/events/${eventId}/jobs/${jobId}/retry`,
        {},
      );
      return data;
    },
    onSuccess: (job) => trackJob(queryClient, backend, eventId, job),
  });
}

/** Takes a finished job off the list. */
export function useDismissJob(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (jobId: string) => {
      await apis[backend].delete(`/api/events/${eventId}/jobs/${jobId}`);
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: jobsKey(backend, eventId) });
    },
  });
}
