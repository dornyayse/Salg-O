import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { useCloudBase } from "@/api/acting";
import { ORGS_PATH, onCloud } from "@/api/orgs";

/** Mirrors `steel_event::person::SiCard`. */
export interface SiCard {
  number: string;
  label: string;
}

/** Mirrors `steel_event::person::PersonView`. */
export interface PersonView {
  first_name: string;
  last_name: string;
  nickname: string;
  nickname_from_name: boolean;
  /** Three digits, once the nickname has one. */
  tag?: string | null;
  si_cards: SiCard[];
}

const DETAILS = "/api/me/details";
const AVATAR = "/api/me/avatar";

/** The signed-in person's details. */
export function useMyDetails(enabled = true) {
  return useQuery({
    queryKey: ["my-details"],
    enabled,
    queryFn: async () => (await (await onCloud()).get<PersonView>(DETAILS)).data,
  });
}

export function useSaveMyDetails() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (change: { first_name: string; last_name: string; nickname: string; si_cards: SiCard[] }) =>
      (await (await onCloud()).put<PersonView>(DETAILS, change)).data,
    onSuccess: (saved) => {
      queryClient.setQueryData(["my-details"], saved);
      void queryClient.invalidateQueries({ queryKey: ["users"] });
    },
  });
}

/** `LastnameFirstname`, as the server makes a nickname nobody chose (`steel_event::person`). */
export function nicknameFrom(first: string, last: string): string {
  return [...`${last}${first}`].filter((c) => /[\p{L}\p{N}]/u.test(c)).slice(0, 32).join("");
}

/** "Kovács Anna" — family name first — or nothing. */
export function fullName(details: PersonView | undefined): string | null {
  if (!details) return null;
  const name = `${details.last_name.trim()} ${details.first_name.trim()}`.trim();
  return name || null;
}

/** When the signed-in person's own picture last changed (for its address), or none uploaded. */
export function useMyAvatarVersion(enabled = true) {
  return useQuery({
    queryKey: ["my-avatar"],
    enabled,
    queryFn: async () => (await (await onCloud()).get<{ version?: string | null }>(AVATAR)).data.version ?? null,
  });
}

/** A person's picture: theirs, else their Gravatar — 404 with neither, and the page draws initials. */
export function useAvatarUrl(uid: string | null | undefined, version?: string | null): string | null {
  const base = useCloudBase();
  if (!uid) return null;
  return `${base}/api/avatars/user/${encodeURIComponent(uid)}${version ? `?v=${encodeURIComponent(version)}` : ""}`;
}

export function useOrgLogoUrl(orgId: string | null | undefined, version?: string | null): string | null {
  const base = useCloudBase();
  if (!orgId) return null;
  return `${base}/api/avatars/org/${encodeURIComponent(orgId)}${version ? `?v=${encodeURIComponent(version)}` : ""}`;
}

/**
 * A picture made small enough to send: drawn into a square of `size` pixels, cropped to its
 * middle, as a JPEG — a phone photo is megabytes, and what is shown is a circle in a bar.
 */
export async function squarePicture(file: File, size = 256): Promise<Blob> {
  const bitmap = await createImageBitmap(file);
  const side = Math.min(bitmap.width, bitmap.height);
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no canvas");
  ctx.drawImage(bitmap, (bitmap.width - side) / 2, (bitmap.height - side) / 2, side, side, 0, 0, size, size);
  return await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("could not encode"))), "image/jpeg", 0.85),
  );
}

export function useSetMyAvatar() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (file: File | null) => {
      const api = await onCloud();
      if (!file) {
        await api.delete(AVATAR);
        return null;
      }
      const blob = await squarePicture(file);
      return (await api.put<{ version?: string }>(AVATAR, blob, { headers: { "Content-Type": "image/jpeg" } })).data.version ?? null;
    },
    onSuccess: (version) => queryClient.setQueryData(["my-avatar"], version),
  });
}

export function useSetOrgLogo(orgId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (file: File | null) => {
      const api = await onCloud();
      const path = `${ORGS_PATH}/${encodeURIComponent(orgId)}/logo`;
      if (!file) {
        await api.delete(path);
        return null;
      }
      const blob = await squarePicture(file);
      return (await api.put<{ version?: string }>(path, blob, { headers: { "Content-Type": "image/jpeg" } })).data.version ?? null;
    },
    onSuccess: (version) => queryClient.setQueryData(["org-logo", orgId], version ?? Date.now().toString()),
  });
}
