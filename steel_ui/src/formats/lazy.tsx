import { type ComponentType, Suspense, lazy } from "react";

/**
 * A format's screen, fetched the first time it is shown rather than with the page.
 *
 * The formats registry is imported by nearly every route — the rail, the events list, the
 * print page all ask it something — so a screen imported there is a screen every visitor
 * downloads. This keeps the registry's facts eager and its screens lazy.
 */
export function lazyScreen<M>(load: () => Promise<M>, pick: (module: M) => ComponentType): ComponentType {
  return lazy(async () => ({ default: pick(await load()) }));
}

/** What a screen shows while its code arrives: the space it will take, and nothing to read. */
export function ScreenSuspense({ children }: { children: React.ReactNode }) {
  return <Suspense fallback={<div className="min-h-48" aria-busy="true" />}>{children}</Suspense>;
}

/** The host's grid, for a screen written inline in a format's registry entry. */
export const LazyDataGrid = lazy(async () => ({
  default: (await import("@/components/DataGrid/DataGrid")).DataGrid,
})) as unknown as typeof import("@/components/DataGrid/DataGrid").DataGrid;
