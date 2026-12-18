import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { apis } from "./client";
import { cloudBase } from "./pairing";
import { ORGS_PATH } from "./orgs";

/** Mirrors `steel_event::org_files::FileVisibility`. */
export type FileVisibility = "members" | "signed_in" | "public";

/** Mirrors `steel_event::org_files::OrgFile`. */
export interface OrgFile {
  id: string;
  org_id: string;
  name: string;
  title: string;
  description: string;
  size: number;
  sha256: string;
  visibility: FileVisibility;
  uploaded_by: string;
  uploaded_at: string;
}

/** Mirrors `steel_event::org_files::FilesAnswer`. */
export interface FilesAnswer {
  files: OrgFile[];
  can_upload: boolean;
  uploads_allowed: boolean;
  configured: boolean;
  max_bytes: number;
  extensions: string[];
}

const filesPath = (org: string) => `${ORGS_PATH}/${encodeURIComponent(org)}/files`;

/** The cloud's address wherever this page runs: files are the deployment's, like organisations. */
async function at(path: string) {
  const base = await cloudBase();
  return base ? `${base}${path}` : path;
}

/** The files an organisation hosts that this caller may see, and whether they may upload. */
export function useOrgFiles(org: string) {
  return useQuery({
    queryKey: ["org-files", org] as const,
    queryFn: async () => (await apis.online.get<FilesAnswer>(await at(filesPath(org)))).data,
    retry: false,
  });
}

function useRefresh(org: string) {
  const client = useQueryClient();
  return () => void client.invalidateQueries({ queryKey: ["org-files", org] });
}

export function useUploadOrgFile(org: string) {
  const refresh = useRefresh(org);
  return useMutation({
    mutationFn: async ({ file, title, visibility }: { file: File; title: string; visibility: FileVisibility }) =>
      (
        await apis.online.post<OrgFile>(await at(filesPath(org)), file, {
          params: { name: file.name, title, visibility },
          headers: { "Content-Type": "application/octet-stream" },
        })
      ).data,
    onSuccess: refresh,
  });
}

export function useUpdateOrgFile(org: string) {
  const refresh = useRefresh(org);
  return useMutation({
    mutationFn: async ({ id, ...patch }: { id: string; title?: string; description?: string; visibility?: FileVisibility }) =>
      (await apis.online.patch<OrgFile>(await at(`${filesPath(org)}/${id}`), patch)).data,
    onSuccess: refresh,
  });
}

export function useDeleteOrgFile(org: string) {
  const refresh = useRefresh(org);
  return useMutation({
    mutationFn: async (id: string) => {
      await apis.online.delete(await at(`${filesPath(org)}/${id}`));
    },
    onSuccess: refresh,
  });
}

/** Lets an organisation host files, or stops it — global administrators only. */
export function useSetUploadsAllowed(org: string) {
  const refresh = useRefresh(org);
  return useMutation({
    mutationFn: async ({ id, allowed }: { id: string; allowed: boolean }) => {
      await apis.online.put(await at(`/api/super-admin/organisations/${encodeURIComponent(id)}/uploads`), { allowed });
    },
    onSuccess: refresh,
  });
}

/**
 * Saves a file through the page — fetched with the caller's credentials, since a members' file
 * is not a link anybody could open, then handed to the browser as a download.
 */
export async function downloadOrgFile(org: string, file: OrgFile) {
  const { data } = await apis.online.get<Blob>(await at(`${filesPath(org)}/${file.id}/download`), { responseType: "blob" });
  const url = URL.createObjectURL(data);
  const link = document.createElement("a");
  link.href = url;
  link.download = file.name;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

/**
 * Whether an organisation is marked as testers — what it and its members make is listed for
 * its members alone (`steel_event::testers`). Asked and set by a global administrator; the
 * server answers anybody else as it would an unknown address.
 */
export function useOrgTesters(id: string, enabled: boolean) {
  return useQuery({
    queryKey: ["org-testers", id],
    enabled,
    retry: false,
    queryFn: async () =>
      (await apis.online.get<{ testers: boolean }>(await at(`/api/super-admin/organisations/${encodeURIComponent(id)}/testers`))).data.testers,
  });
}

export function useSetOrgTesters(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: async (testers: boolean) => {
      await apis.online.put(await at(`/api/super-admin/organisations/${encodeURIComponent(id)}/testers`), { testers });
    },
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["org-testers", id] });
      // Every list of races and of organisations is another list now.
      void client.invalidateQueries({ queryKey: ["events"] });
      void client.invalidateQueries({ queryKey: ["public-events"] });
    },
  });
}
