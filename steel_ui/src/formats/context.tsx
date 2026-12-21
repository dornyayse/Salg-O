import { createContext, useContext } from "react";

import type { Role } from "@/api/events";
import type { PluginDataApi, PluginHostFeatures } from "@/formats/api";

/**
 * What every screen of a format is given.
 *
 * Deliberately smaller than the plugin host it replaces. A screen is an ordinary component
 * in this app now, so it imports `DataGrid`, `useRefreshClock` and `useTimeFormat`
 * directly rather than being handed a wrapped copy of each — the boundary those wrappers
 * existed to cross is gone. What is left is the handful of facts a screen cannot work out
 * for itself: which event this is, who is reading it, whether this is the page a spectator
 * opened, and which stage the URL names.
 */
export interface FormatHost {
  /** The format's own id, which is also the storage namespace its documents live in. */
  formatId: string;
  event: {
    id: string;
    name: string;
    slug: string;
    role: Role;
    /** A practice event, where the invented-data tools are offered. */
    demo: boolean;
  };
  /** Reading and writing this format's collections, routed to whoever holds the event. */
  api: PluginDataApi;
  /**
   * What this reader may do, already collapsed for a race closed to the internet.
   *
   * A screen asks `can.manage` to decide whether to draw a form, so the one flag it
   * already respects is how a closed-off race is shown without every screen learning a
   * new concept.
   */
  can: { manage: boolean; record: boolean; administer: boolean };
  /** This format's strings, in the reader's language. */
  t: (message: string, values?: Record<string, unknown>) => string;
  /** Which stage this page is, `null` before the URL names one. */
  stage: string | null;
  /** Go to another stage — a navigation on the operating screens, a parameter in public. */
  openStage: (id: string) => void;
  /** Whether the host is already listing the stages, so a screen must not draw them again. */
  stagesInRail: boolean;
  /** Whether this is the event's public page rather than the screens it is run from. */
  isPublic: boolean;
  /**
   * Whether the person looking organises this race — also on its public page, where `can` is
   * all no because nothing there is written. What an organiser is offered on a page anybody
   * reads (live results, for a screen left showing).
   */
  organises: boolean;
  /** Facilities the host provides that this format declared it wants. */
  features: PluginHostFeatures;
}

const FormatContext = createContext<FormatHost | null>(null);

export const FormatProvider = FormatContext.Provider;

/** The host, from inside one of a format's screens. */
export function useFormatHost(): FormatHost {
  const host = useContext(FormatContext);
  if (!host) {
    throw new Error("a format screen was rendered outside FormatMount");
  }
  return host;
}
