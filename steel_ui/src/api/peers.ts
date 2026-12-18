import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { apis } from "./client";

/** Mirrors `steel_event::api::PEERS_PATH` / `PEERS_SEARCH_PATH`. */
export const PEERS_PATH = "/api/peers";
export const PEERS_SEARCH_PATH = "/api/peers/search";

/** One steel machine that answered a search — mirrors `steel_event::api::Peer`. */
export interface Peer {
  /**
   * The name on the network, `{role}@{hostname}-{tag}`.
   *
   * An identifier, not a label — the tag is there so two machines called the same thing do
   * not collide on the wire. Nothing shows this to anybody; see [`peerName`].
   */
  instance: string;
  /** Its mDNS hostname, e.g. `steel-app-steel-laptop-a1b2c3-1421.local.` */
  host: string;
  port: number;
  /** Addresses it can be reached on. Loopback and link-local are already filtered out. */
  addresses: string[];
  /** TXT metadata it advertised: `name`, `version`, `role`. */
  properties: Record<string, string>;
}

/**
 * Which machine this is, in the words somebody would use.
 *
 * The `name` property, which is the plain hostname and is **allowed to be the same on two
 * machines** — two identically imaged laptops out of the same cupboard both call themselves
 * `steel-laptop`, and that is not a problem to solve, it is a fact to display. What tells
 * them apart on screen is the address next to it.
 *
 * Falls back to the network name for a machine on an older build, which advertised no
 * `name`; the tail after `@` is the hostname there.
 */
export function peerName(peer: Peer): string {
  const advertised = peer.properties.name?.trim();
  if (advertised) return advertised;
  const at = peer.instance.lastIndexOf("@");
  return at > 0 ? peer.instance.slice(at + 1) : peer.instance;
}

/**
 * What makes this one machine rather than another: where it actually is.
 *
 * Names repeat and are meant to; an address and port is a single place, so it is what a
 * list is keyed on and what the server deduplicates by.
 */
export function peerKey(peer: Peer): string {
  return `${peer.addresses.join(",")}:${peer.port}`;
}

/** Where a browser would go to reach it. Empty when it advertised no dialable address. */
export function peerUrl(peer: Peer): string | null {
  const address = peer.addresses[0];
  if (!address) return null;
  // A bare IPv6 address needs brackets before it is a host in a URL.
  const host = address.includes(":") ? `[${address}]` : address;
  return `http://${host}:${peer.port}`;
}

/**
 * What the last search found, without going near the network.
 *
 * Always the **local** backend: the question is which machines *this* machine can see, and
 * a deployment in a datacentre shares no network with a venue. Empty before a search has
 * been run, which is a true answer rather than a missing one — nobody has looked yet.
 */
export function useLastFoundPeers(enabled: boolean) {
  return useQuery({
    queryKey: ["peers"],
    enabled,
    retry: false,
    // Never on its own: the whole point is that looking is something a person asks for.
    // `peers` is also in `autoRefresh`'s never-refreshed list, so the page clock leaves it
    // alone too.
    staleTime: Infinity,
    refetchOnWindowFocus: false,
    queryFn: async () => (await apis.local.get<Peer[]>(PEERS_PATH)).data,
  });
}

/**
 * Look for other steel machines on this network, now.
 *
 * A mutation rather than a query, and that is the point of this whole module: searching is
 * an act. It puts multicast traffic on somebody's venue wifi and takes about three seconds
 * to answer, so it happens when a person presses a button and at no other time — not on
 * mount, not on focus, not on a timer. React Query would happily do all three to a query.
 *
 * The answer replaces what was there rather than adding to it. A machine that has been shut
 * down does not send a goodbye anybody is guaranteed to hear, so a list that only grew would
 * keep offering a laptop that went home an hour ago.
 */
export function useSearchForPeers() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => (await apis.local.post<Peer[]>(PEERS_SEARCH_PATH)).data,
    onSuccess: (peers) => queryClient.setQueryData(["peers"], peers),
  });
}
