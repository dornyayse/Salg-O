import { useSyncExternalStore } from "react";

/**
 * **A server said this page is too old for it** (`steel_event::compat`, `docs/VERSIONS.md`): a
 * `426` with `code: "update_required"`, which any request may get once a deployment has moved
 * more than two minor versions past this build. Remembered for as long as the page lives — it
 * does not become untrue — and shown by `UpdateRequiredBanner`.
 */
export interface UpdateRequired {
  /** This build's version, as the server read it. */
  client: string;
  server: string;
  /** The oldest version that server still answers. */
  oldest: string;
  /** This build is a major version ahead of the server: it is the server that is behind. */
  ahead: boolean;
}

let held: UpdateRequired | null = null;
const listeners = new Set<() => void>();

/** Reads a failed answer; true where it was the server refusing this version. */
export function noteUpdateRequired(status: number | undefined, body: unknown): boolean {
  if (status !== 426 || typeof body !== "object" || body === null) return false;
  const said = body as Record<string, unknown>;
  if (said.code !== "update_required") return false;
  held = { client: String(said.client ?? ""), server: String(said.server ?? ""), oldest: String(said.oldest_supported ?? ""), ahead: said.ahead === true };
  for (const tell of listeners) tell();
  return true;
}

export function useUpdateRequired(): UpdateRequired | null {
  return useSyncExternalStore(
    (tell) => {
      listeners.add(tell);
      return () => listeners.delete(tell);
    },
    () => held,
    () => null,
  );
}
