import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { onAMachine } from "@/lib/environment";

import { apis } from "./client";
import { forgetCloudBase } from "./pairing";

/** Mirrors `steel_event::CLOUD_PATH`. */
export const CLOUD_PATH = "/api/cloud";
export const CLOUD_OFFLINE_PATH = "/api/cloud/offline";

/** Mirrors `steel_event::cloud_choice::CloudSource`. */
export type CloudSource = "stored" | "environment" | "none";

/**
 * Mirrors `steel_event::cloud_choice::CloudKind`.
 *
 * The distinction under the words people use for it. A label like "Development" carries it
 * for whoever chose the name and for nobody else.
 */
export type CloudKind = "real" | "test";

/** Mirrors `steel_event::cloud_choice::CloudChoice`. */
export interface CloudChoice {
  label: string;
  url: string;
  /**
   * Absent from an older machine, which is why every reader defaults it to `"real"` rather
   * than rendering "unknown" — see `CloudKind::unstated` for why that way round.
   */
  kind?: CloudKind;
}

/** Mirrors `steel_event::CloudChoiceState`. */
export interface CloudChoiceState {
  current: string | null;
  /** Whether this machine has been switched off the network. */
  offline: boolean;
  /** What it would sync with if it were not, so a screen can name what turning it on does. */
  configured: string | null;
  source: CloudSource;
  environment: string | null;
  /** Whether the deployment in force is real or somewhere to practise; absent when unknown. */
  current_kind?: CloudKind | null;
  choices: CloudChoice[];
}

/**
 * Which deployment this machine syncs with.
 *
 * Always the **local** backend, and that is not a detail. Inside steel_app the page is
 * served by the app itself, so `online` and `local` are the same origin and either would
 * appear to work — but this route exists on the machine and nowhere else, and naming the
 * one that means "the machine in front of me" is what keeps it working the day somebody
 * opens the app's pages from another device on the venue network.
 *
 * Readable by anybody the machine accepts — the address is no secret and the offline
 * state is what a helper at the finish needs — so `enabled` is only about *where*: this
 * route exists on a machine and nowhere else.
 */
export function useCloudChoice(enabled: boolean) {
  return useQuery({
    queryKey: ["cloud-choice"],
    enabled,
    retry: false,
    queryFn: async () => (await apis.local.get<CloudChoiceState>(CLOUD_PATH)).data,
  });
}

/**
 * Takes this machine off the network, or puts it back on.
 *
 * Deliberately **not** administrator-gated, unlike choosing a deployment — the server
 * accepts it from anybody it accepts at all. The person who knows the uplink has gone is
 * at the finish, and gating this on the cloud's administrators would be circular, since
 * being offline is the state in which the cloud cannot be asked who they are.
 *
 * The whole cache goes: every list that came from the cloud is now unavailable, and every
 * one that came from the machine is now the only answer.
 */
export function useSetOffline() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (offline: boolean) =>
      (await apis.local.put<CloudChoiceState>(CLOUD_OFFLINE_PATH, { offline })).data,
    onSuccess: (state) => {
      forgetCloudBase();
      queryClient.setQueryData(["cloud-choice"], state);
      void queryClient.invalidateQueries();
    },
  });
}

/**
 * Points this machine at a deployment. `null` clears the choice back to `STEEL_CLOUD_URL`.
 *
 * Everything the app has already read from the old deployment is now the wrong answer —
 * the event list above all — so the whole cache goes rather than the one key. The sync
 * loop picks the change up on its next pass without the app being restarted.
 */
export function useChooseCloud() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (url: string | null) =>
      (await apis.local.put<CloudChoiceState>(CLOUD_PATH, { url })).data,
    onSuccess: (state) => {
      // Whatever was remembered about where the cloud is now names the previous one.
      forgetCloudBase();
      queryClient.setQueryData(["cloud-choice"], state);
      void queryClient.invalidateQueries();
    },
  });
}

/**
 * Whether the deployment behind this page is real or somewhere to practise.
 *
 * Read off `/api/version`, which every surface already has and which now carries the
 * answer, so a badge in the bar costs no request of its own.
 *
 * Which server is asked is the whole subtlety. **On a machine** the question is "what does
 * this machine sync with", so it is the machine's own version route — the same one that
 * reports the address. **On the deployment** there is nothing to sync with and the question
 * is "what am I", which that server answers from `STEEL_DEPLOYMENT_KIND`. Asking the wrong
 * one is not a wrong answer but no answer: `apis.local` on a page the cloud served points
 * at a loopback port with nothing behind it.
 *
 * Never retried and never an error anybody sees. A missing badge is the honest rendering of
 * "nothing said", which is also what an older machine and an unmarked deployment produce.
 */
export function useCloudKind() {
  const machine = onAMachine();
  return useQuery({
    queryKey: ["cloud-kind", machine],
    retry: false,
    staleTime: 60_000,
    queryFn: async () => {
      const api = machine ? apis.local : apis.online;
      const { data } = await api.get<{ cloud_kind?: CloudKind }>("/api/version");
      return data?.cloud_kind ?? null;
    },
  });
}
