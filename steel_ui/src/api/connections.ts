import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { apis } from "./client";

/** Mirrors `steel_event::connections_http::CONNECTIONS_PATH`. */
export const CONNECTIONS_PATH = "/api/connections";

/** A machine asking to be let in — mirrors `steel_event::connections::ConnectionRequest`. */
export interface ConnectionRequest {
  instance_id: string;
  name: string;
  address: string;
  verifier_hash: string;
  /** Who asked, when an account did. Absent when nobody was signed in over there. */
  asked_by_uid?: string | null;
  asked_by_name?: string | null;
  /** What the machine called itself when nobody was signed in. A **claim**, not a fact. */
  called_itself?: string | null;
  asked_at: string;
}

/** A machine that has been let in — mirrors `steel_event::connections::Connection`. */
export interface Connection {
  instance_id: string;
  name: string;
  address: string;
  asked_by_uid?: string | null;
  asked_by_name?: string | null;
  called_itself?: string | null;
  /** Whether an account vouched for it when it asked, or it spoke for itself. */
  verified: boolean;
  accepted_by_uid: string;
  accepted_at: string;
  last_seen_at?: string | null;
}

/** A machine this one has asked — mirrors `steel_event::connections::OutgoingView`. */
export interface Outgoing {
  instance_id: string;
  name: string;
  address: string;
  /** Whether the other machine has said yes yet. */
  accepted: boolean;
  asked_at: string;
  accepted_at?: string | null;
}

/**
 * Everything here is the **local** backend, and that is the whole point.
 *
 * A connection is a fact about *this machine* — who it has let in, and who it has asked. The
 * cloud has no opinion about it and holds none of it, so asking the deployment would be
 * asking the wrong server a question it cannot answer.
 */
export function useConnectionRequests(enabled: boolean) {
  return useQuery({
    queryKey: ["connection-requests"],
    enabled,
    retry: false,
    // No interval of its own. A request arrives because somebody at another machine pressed
    // a button, so this list does change while nobody here touches the screen — but the page
    // carries the shared clock (`lib/autoRefresh`, shown by `RefreshControls`), and a second
    // timer underneath it would make the countdown a lie: the list would jump between ticks
    // and the number on screen would be describing a different clock from the one that
    // moved it.
    queryFn: async () =>
      (await apis.local.get<ConnectionRequest[]>(`${CONNECTIONS_PATH}/requests`)).data,
  });
}

/** The machines this one has let in. */
export function useConnections(enabled: boolean) {
  return useQuery({
    queryKey: ["connections"],
    enabled,
    retry: false,
    queryFn: async () => (await apis.local.get<Connection[]>(CONNECTIONS_PATH)).data,
  });
}

/**
 * The machines this one has asked.
 *
 * Reading this is also what collects a token that has been granted — the machine tries on
 * every read rather than in a background loop, because the answer arrives when a person
 * presses a button and a screen that is open is when somebody cares.
 */
export function useOutgoingConnections(enabled: boolean) {
  return useQuery({
    queryKey: ["connections-outgoing"],
    enabled,
    retry: false,
    // On the shared clock, like the list above — which also means the countdown is when
    // this machine next tries to collect a token it has been granted, and the refresh
    // button is how somebody waiting for one asks again now.
    queryFn: async () =>
      (await apis.local.get<Outgoing[]>(`${CONNECTIONS_PATH}/outgoing`)).data,
  });
}

/** Say yes to a machine, which mints what its requests will carry from now on. */
export function useAcceptConnection() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (instanceId: string) =>
      (await apis.local.post<Connection>(`${CONNECTIONS_PATH}/requests/${instanceId}`)).data,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["connection-requests"] });
      void queryClient.invalidateQueries({ queryKey: ["connections"] });
    },
  });
}

/** Say no. The machine that asked is told nothing; it simply never gets a token. */
export function useRefuseConnection() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (instanceId: string) => {
      await apis.local.delete(`${CONNECTIONS_PATH}/requests/${instanceId}`);
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["connection-requests"] }),
  });
}

/** Take a connection back. The token that machine holds stops working immediately. */
export function useRemoveConnection() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (instanceId: string) => {
      await apis.local.delete(`${CONNECTIONS_PATH}/${instanceId}`);
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["connections"] }),
  });
}

/**
 * Ask another machine to let this one in.
 *
 * Sent to *this* machine, which does the asking: the secret that proves who collects the
 * token belongs to the machine, not to whichever browser happened to press the button.
 */
export function useAskToConnect() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (peer: {
      instance_id: string;
      name: string;
      address: string;
      /** Required when nobody is signed in here; ignored when somebody is. */
      called_itself?: string;
    }) =>
      (await apis.local.post<Outgoing>(`${CONNECTIONS_PATH}/connect`, peer)).data,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["connections-outgoing"] }),
  });
}

/** Stop asking a machine, and forget anything it granted. */
export function useForgetOutgoing() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (instanceId: string) => {
      await apis.local.delete(`${CONNECTIONS_PATH}/outgoing/${instanceId}`);
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["connections-outgoing"] }),
  });
}
