import { useHydrated } from "@/lib/useHydrated";
import { can } from "@/lib/environment";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import axios from "axios";
import { useMemo } from "react";

import { API_BASE_URLS, type Backend, apis } from "./client";

/** What a helper signed in at the venue may be — mirrors `steel_event::VenueRole`. */
export type VenueRole = "viewer" | "timekeeper" | "manager";

/** A helper currently signed in — mirrors `steel_event::VenueSession`. */
export interface VenueSession {
  uid: string;
  name: string;
  /** The three digits the master issued with this sign-in. */
  tag?: string;
  role: VenueRole;
  event_id: string;
  issued_at: string;
  expires_at: string;
}

/** How an event lets people in at the venue — mirrors `steel_event::VenueState`. */
export interface VenueState {
  /** Absent when venue sign-in has never been set up for this event. */
  enabled?: boolean;
  default_role?: VenueRole;
  /** Names the master has given a role of their own, lower-cased. */
  people?: Record<string, VenueRole>;
  session_hours?: number;
  updated_at?: string;
  updated_by?: string;
  sessions: VenueSession[];
  min_passphrase: number;
}

/** Where the venue routes live: only a steel_app serves them. */
const venueBase = (backend: Backend) => API_BASE_URLS[backend] ?? "";

/**
 * How this event lets people in, and who is in right now.
 *
 * Asked of the machine running the event — the cloud does not serve these routes at all,
 * by design — so a browser talking only to the cloud gets nothing and the card stays
 * hidden, which is the right answer there.
 */
export function useVenueAccess(eventId: string, backend: Backend = "online") {
  return useQuery({
    queryKey: ["venue-access", backend, eventId],
    // Only where a machine is behind the page: the cloud serves no such route, and asking it
    // anyway was a 404 every half minute from every settings page open online.
    enabled: Boolean(eventId) && can.administerTheMachine(),
    retry: false,
    refetchInterval: (query) => (query.state.status === "error" ? false : 30_000),
    queryFn: async () => {
      const { data } = await apis[backend].get<VenueState>(
        `/api/events/${eventId}/venue`,
      );
      return { ...data, sessions: Array.isArray(data?.sessions) ? data.sessions : [] };
    },
  });
}

/** Sets or changes the phrase. Changing it ends every session issued under the old one. */
export function useSetVenueAccess(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      passphrase,
      defaultRole,
      sessionHours,
    }: {
      eventId: string;
      passphrase: string;
      defaultRole: VenueRole;
      sessionHours?: number;
    }) => {
      const { data } = await apis[backend].put<VenueState>(`/api/events/${eventId}/venue`, {
        passphrase,
        default_role: defaultRole,
        session_hours: sessionHours,
      });
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["venue-access", backend] }),
  });
}

/** Stops letting people in this way, and ends every session. */
export function useDisableVenueAccess(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (eventId: string) => {
      const { data } = await apis[backend].delete<VenueState>(`/api/events/${eventId}/venue`);
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["venue-access", backend] }),
  });
}

/** Gives one person a role of their own, or removes them so they take the default. */
export function useSetVenuePerson(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      name,
      role,
    }: {
      eventId: string;
      name: string;
      role: VenueRole | null;
    }) => {
      const { data } = await apis[backend].put<VenueState>(
        `/api/events/${eventId}/venue/people`,
        { name, role },
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["venue-access", backend] }),
  });
}

/** What a sign-in hands back — mirrors `steel_event::IssuedSession`. */
export interface IssuedSession {
  token: string;
  uid: string;
  name: string;
  /** The three digits the master issued with this sign-in. */
  tag?: string;
  /** `Anna#546` — what the race calls this person. */
  handle?: string;
  role: VenueRole;
  expires_at: string;
}

/**
 * What to call a helper on screen.
 *
 * Always the tagged handle where there is one, never the bare name: the tag exists so
 * that two people called Anna are told apart, which only works if it is shown.
 */
export function venueHandle(who: { name: string; tag?: string; handle?: string }): string {
  return who.handle || (who.tag ? `${who.name}#${who.tag}` : who.name);
}

/** Changes what one signed-in helper may do, by their handle, for this sign-in only. */
export function useSetVenueSessionRole(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      uid,
      role,
    }: {
      eventId: string;
      uid: string;
      role: VenueRole;
    }) => {
      const { data } = await apis[backend].put<VenueState>(
        `/api/events/${eventId}/venue/sessions`,
        { uid, role },
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["venue-access", backend] }),
  });
}

/** Where a venue session is kept in this browser. */
const VENUE_SESSION_KEY = "steel-venue-session";

/** The session this browser holds, if any. */
export function heldVenueSession(): (IssuedSession & { eventId: string }) | null {
  if (typeof window === "undefined") return null;
  try {
    const raw = window.localStorage?.getItem(VENUE_SESSION_KEY);
    if (!raw) return null;
    const held = JSON.parse(raw);
    // A session that has run out is not one: dropping it here means the interface offers
    // sign-in again rather than failing every request with a token nobody can renew.
    if (!held?.token || Date.parse(held.expires_at) < Date.now()) {
      window.localStorage?.removeItem(VENUE_SESSION_KEY);
      return null;
    }
    return held;
  } catch {
    return null;
  }
}

/**
 * The held session, as React state.
 *
 * `heldVenueSession` reads storage, which does not exist while the page is being rendered
 * on the server or during the first hydrating render — reading it directly there produces
 * markup that says "signed out" and never corrects itself. This starts empty, exactly as
 * the server rendered it, and fills in once the browser is real.
 */
export function useVenueSession() {
  const hydrated = useHydrated();
  return useMemo(() => (hydrated ? heldVenueSession() : null), [hydrated]);
}

/** Remembers a session, or forgets the held one. */
export function holdVenueSession(session: (IssuedSession & { eventId: string }) | null) {
  try {
    if (session) {
      window.localStorage?.setItem(VENUE_SESSION_KEY, JSON.stringify(session));
    } else {
      window.localStorage?.removeItem(VENUE_SESSION_KEY);
    }
    // Everything reads the token through `heldVenueSession` on each request, so a
    // reload is the simplest way to make every open query pick up the change — and
    // signing in or out is exactly when a reload costs nothing.
    window.location.reload();
  } catch {
    /* A browser refusing storage cannot hold a session; sign-in simply will not stick. */
  }
}

/**
 * Signs in with a name and the event's shared phrase.
 *
 * Sent straight to the machine running the event rather than through the shared client:
 * this is the one call that has no token to attach, and it is answered only by a
 * steel_app.
 */
export async function venueSignIn(
  eventId: string,
  name: string,
  passphrase: string,
  backend: Backend = "online",
): Promise<IssuedSession> {
  const base = venueBase(backend).replace(/\/$/, "");
  const { data } = await axios.post<IssuedSession>(
    `${base}/api/events/${eventId}/venue/sign-in`,
    { name, passphrase },
  );
  return data;
}

/** This machine's own sign-in to a race's master — mirrors `steel_event::venue_pass::PassView`. */
export interface MachinePass {
  handle: string;
  role: VenueRole;
  issued_by: string;
  expires_at: string;
}

const passPath = (eventId: string) => `/api/events/${encodeURIComponent(eventId)}/venue/this-machine`;

/** The pass this machine holds for a race, asked of the machine itself. */
export function useMachinePass(eventId: string, enabled: boolean) {
  return useQuery({
    queryKey: ["machine-pass", eventId],
    enabled: enabled && Boolean(eventId),
    retry: false,
    queryFn: async () => (await apis.local.get<MachinePass | null>(passPath(eventId))).data,
  });
}

/** Signs this machine in to the machine running the race, with the race's phrase. */
export function useSignThisMachineIn() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ eventId, passphrase }: { eventId: string; passphrase: string }) =>
      (await apis.local.post<MachinePass>(passPath(eventId), { passphrase })).data,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["machine-pass"] }),
  });
}
