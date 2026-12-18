import { useMutation, useQueryClient } from "@tanstack/react-query";

import { cloudBase } from "@/api/client";
import { onCloud } from "@/api/orgs";

/** Mirrors `steel_formats::RoundInfo`. */
export interface RoundInfo {
  id: string;
  name: string;
  /** Its name in a link (`?round=kozeptav`), where the format makes one. */
  slug?: string;
  /** `YYYY-MM-DD`. */
  date?: string | null;
  /** `HH:MM`. */
  time?: string | null;
}

/** Mirrors `steel_event::event_info::Venue`. */
export interface Venue {
  id?: string;
  /** A round's id; none for the race as a whole. */
  round?: string | null;
  name: string;
  address?: string;
  lat?: string | null;
  lon?: string | null;
}

/** Mirrors `steel_event::event_info::EntryPeriod`. */
export interface EntryPeriod {
  name: string;
  /** `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`. */
  from: string;
  to: string;
}

/** Mirrors `steel_event::event_info::NamedLink`. */
export interface NamedLink {
  round?: string | null;
  title: string;
  url: string;
}

/** Mirrors `steel_event::event_info::EventInfo`. */
export interface EventInfo {
  venues?: Venue[];
  entry_periods?: EntryPeriod[];
  links?: NamedLink[];
}

/** Mirrors `steel_event::event_info::EventDocument`. */
export interface EventDocument {
  id: string;
  round?: string | null;
  title: string;
  name: string;
  size: number;
  sha256: string;
  uploaded_at: string;
}

export const DOCUMENT_EXTENSIONS = ["pdf", "jpg", "jpeg", "png", "webp"] as const;
export const MAX_DOCUMENT_BYTES = 20 * 1024 * 1024;

const path = (eventId: string) => `/api/events/${encodeURIComponent(eventId)}`;

/** A document's address — on the deployment, which keeps them, wherever this page is. */
export async function documentUrl(eventId: string, documentId: string): Promise<string> {
  return `${await cloudBase()}${path(eventId)}/documents/${encodeURIComponent(documentId)}`;
}

/**
 * Writes to what a race's page says go to the deployment, whose page it is
 * (`docs/RACE_PAGE.md`), and every view of the race is asked again after.
 */
function useRacePageMutation<A, R>(work: (api: Awaited<ReturnType<typeof onCloud>>, args: A) => Promise<R>) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (args: A) => work(await onCloud(), args),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["public-event"] });
      void queryClient.invalidateQueries({ queryKey: ["events"] });
    },
  });
}

export function useSetEventInfo() {
  return useRacePageMutation(async (api, { eventId, info }: { eventId: string; info: EventInfo }) =>
    (await api.put(`${path(eventId)}/info`, info)).data,
  );
}

export function useUploadDocument() {
  return useRacePageMutation(
    async (api, { eventId, file, title, round }: { eventId: string; file: File; title: string; round?: string | null }) => {
      const query = new URLSearchParams({ name: file.name, title, ...(round ? { round } : {}) });
      return (
        await api.post<EventDocument>(`${path(eventId)}/documents?${query}`, file, {
          headers: { "Content-Type": file.type || "application/octet-stream" },
        })
      ).data;
    },
  );
}

export function useUpdateDocument() {
  return useRacePageMutation(
    async (api, { eventId, documentId, title, round }: { eventId: string; documentId: string; title?: string; round?: string }) =>
      (await api.patch<EventDocument>(`${path(eventId)}/documents/${encodeURIComponent(documentId)}`, { title, round })).data,
  );
}

export function useDeleteDocument() {
  return useRacePageMutation(async (api, { eventId, documentId }: { eventId: string; documentId: string }) => {
    await api.delete(`${path(eventId)}/documents/${encodeURIComponent(documentId)}`);
  });
}

/**
 * A logo made small enough to send, its shape kept: fitted inside `size` pixels and kept as WebP,
 * which holds a transparent background as a JPEG would not.
 */
async function fittedPicture(file: File, size = 512): Promise<Blob> {
  const bitmap = await createImageBitmap(file);
  const scale = Math.min(1, size / Math.max(bitmap.width, bitmap.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(bitmap.width * scale);
  canvas.height = Math.round(bitmap.height * scale);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no canvas");
  ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  return await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("could not encode"))), "image/webp", 0.9),
  );
}

/** A race's logo, or none: managers', kept by the deployment. */
export function useSetEventLogo() {
  return useRacePageMutation(async (api, { eventId, file }: { eventId: string; file: File | null }) => {
    if (!file) {
      await api.delete(`${path(eventId)}/logo`);
      return;
    }
    await api.put(`${path(eventId)}/logo`, await fittedPicture(file), { headers: { "Content-Type": "image/webp" } });
  });
}

/** A race's logo's address — by its id, on the deployment — or none. */
export function eventLogoUrl(base: string, eventId: string, version?: string | null): string | null {
  return version ? `${base}/api/avatars/event/${encodeURIComponent(eventId)}?v=${encodeURIComponent(version)}` : null;
}
