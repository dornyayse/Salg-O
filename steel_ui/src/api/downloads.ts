import { useQuery } from "@tanstack/react-query";

import { API_BASE_URLS, type Backend, apis } from "./client";

/** One build of the desktop app — mirrors `steel_event::AppDownload`. */
export interface AppDownload {
  /** `windows`, `android`, `macos`, `linux`, `ios`. The interface keys off this rather than
   * off the label, which is prose. */
  platform: string;
  label: string;
  /** An absolute URL, or a path on the server that answered — see {@link downloadHref}. */
  url: string;
  /**
   * The build on offer, when the server can know which one that is — a file on its own
   * disk, or a version an operator stated. Absent for a **rolling** address, which is the
   * ordinary case now: `.../alpha/steel-setup.exe` is whatever the last push produced, and
   * a number printed over it would be wrong by the next one. {@link channel} is what that
   * case carries instead.
   */
  version?: string | null;
  /** `alpha`, `stable` — which channel a rolling address follows. */
  channel?: string | null;
  size_bytes?: number | null;
  sha256?: string | null;
  /**
   * `google_play`, `microsoft_store`, `app_store`, `mac_app_store` where this is the app's
   * page in a shop rather than a file. Absent for a file.
   */
  store?: string | null;
}

/**
 * The builds this deployment offers.
 *
 * Asked of the server rather than compiled into the bundle, because the link points at
 * the current release and changes every time one is cut — a URL baked into a static
 * bundle could only be changed by rebuilding and redeploying the whole frontend.
 *
 * A deployment that offers nothing answers with an empty list, and the interface then
 * says nothing at all rather than showing a button that downloads a 404.
 */
export function useAppDownloads(backend: Backend = "online") {
  return useQuery({
    queryKey: ["app-downloads", backend],
    // It changes when a release is cut, which is not while somebody is looking at the
    // page. Cached for the session.
    staleTime: 60 * 60 * 1000,
    queryFn: async () => {
      const { data } = await apis[backend].get<AppDownload[]>("/api/app/downloads");
      // A deployment that predates this route answers with the SPA's own HTML — the
      // frontend's catch-all — and axios hands that back as a string. Rendering it as a
      // list then throws inside the component and takes the whole page down with it, so
      // anything that is not a list is treated as "nothing on offer".
      return Array.isArray(data) ? data : [];
    },
  });
}

/**
 * The address to point a link at.
 *
 * A build hosted by the server itself comes back as a path, because the server does not
 * know which of its addresses this browser reached it on — a venue laptop is on an IP the
 * server cannot guess. Resolving it here, against the API base this client is already
 * using, is the only place that information exists.
 */
export function downloadHref(download: AppDownload, backend: Backend = "online"): string {
  if (/^https?:\/\//.test(download.url)) {
    return download.url;
  }
  const base = API_BASE_URLS[backend] ?? "";
  return `${base.replace(/\/$/, "")}${download.url}`;
}

/**
 * The size in the largest unit that does not lie about it, or `null` when the server did
 * not say.
 *
 * Rounding everything up to whole megabytes reported a 313-byte file as "1 MB", which is
 * exactly the kind of small wrongness that makes somebody stop trusting the rest of the
 * page.
 */
export function humanSize(download: AppDownload): string | null {
  const bytes = download.size_bytes;
  if (!bytes) return null;
  if (bytes >= 1024 * 1024) return `${Math.round(bytes / (1024 * 1024))} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}
