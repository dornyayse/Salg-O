import { createFileRoute } from "@tanstack/react-router";
import { DownloadIcon, Trash2Icon, UploadIcon } from "lucide-react";
import { useRef, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  downloadOrgFile,
  type FileVisibility,
  type OrgFile,
  useDeleteOrgFile,
  useOrgFiles,
  useUpdateOrgFile,
  useUploadOrgFile,
} from "@/api/orgFiles";
import { useOrgProfile } from "@/api/orgs";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

export const Route = createFileRoute("/organisations/$org/files")({
  component: OrgFilesPage,
});

/**
 * Files the organisation hosts for others — drivers, manuals (`steel_event::org_files`).
 * Everybody sees the ones their standing allows; administrators of an organisation a global
 * administrator has allowed to host files upload, retitle, re-share and delete them.
 */
function OrgFilesPage() {
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle).data;
  const files = useOrgFiles(handle);
  const data = files.data;
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Files" description="Heading of an organisation's files page" />
        </h2>
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Drivers and documents {name} shares. Files are not scanned for viruses: check the SHA-256 against the maker's where it publishes one."
            description="What an organisation's files page is, and the warning that files are not scanned"
            values={{ name: profile.name }}
          />
        </p>
      </div>
      {files.isError ? <RequestError error={files.error} /> : null}
      {data?.can_upload ? <UploadCard handle={handle} max={data.max_bytes} extensions={data.extensions} /> : null}
      {data && profile.role && !data.uploads_allowed ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="This organisation does not host files yet: a server administrator has to allow it."
            description="An organisation not yet allowed to host files"
          />
        </p>
      ) : null}
      {data && data.files.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="No files." description="An organisation with no files the caller may see" />
        </p>
      ) : null}
      <div className="grid gap-2">
        {data?.files.map((file) => (
          <FileRow key={file.id} handle={handle} file={file} manage={Boolean(data.can_upload)} />
        ))}
      </div>
    </section>
  );
}

function VisibilityPicker({ value, onChange, id, disabled }: { value: FileVisibility; onChange: (v: FileVisibility) => void; id?: string; disabled?: boolean }) {
  const intl = useIntl();
  const label = (v: FileVisibility) =>
    v === "members"
      ? intl.formatMessage({ defaultMessage: "Members", description: "File visibility: the organisation's members" })
      : v === "signed_in"
        ? intl.formatMessage({ defaultMessage: "Anybody signed in", description: "File visibility: anybody signed in" })
        : intl.formatMessage({ defaultMessage: "Anybody", description: "File visibility: anybody, signed in or not" });
  return (
    <Select value={value} disabled={disabled} onValueChange={(v) => onChange(v as FileVisibility)}>
      <SelectTrigger id={id} className="w-48">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {(["members", "signed_in", "public"] as const).map((v) => (
          <SelectItem key={v} value={v}>
            {label(v)}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

function UploadCard({ handle, max, extensions }: { handle: string; max: number; extensions: string[] }) {
  const upload = useUploadOrgFile(handle);
  const input = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<File | null>(null);
  const [title, setTitle] = useState("");
  const [visibility, setVisibility] = useState<FileVisibility>("members");
  const tooBig = file ? file.size > max : false;
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Upload a file" description="Card: uploading a file for the organisation" />
        </CardTitle>
      </CardHeader>
      <CardContent>
        <form
          className="grid gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            if (!file) return;
            upload.mutate(
              { file, title: title.trim(), visibility },
              {
                onSuccess: () => {
                  setFile(null);
                  setTitle("");
                  if (input.current) input.current.value = "";
                },
              },
            );
          }}
        >
          <div className="grid gap-1.5">
            <Label htmlFor="org-file">
              <FormattedMessage defaultMessage="File" description="Label of the file chooser" />
            </Label>
            <input
              id="org-file"
              ref={input}
              type="file"
              accept={extensions.map((e) => `.${e}`).join(",")}
              className="text-sm"
              onChange={(e) => setFile(e.target.files?.[0] ?? null)}
            />
            <p className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="At most {mb} MB; {kinds}."
                description="Limits on an uploaded file"
                values={{ mb: Math.round(max / 1024 / 1024), kinds: extensions.join(", ") }}
              />
            </p>
          </div>
          <div className="flex flex-wrap items-end gap-3">
            <div className="grid min-w-56 flex-1 gap-1.5">
              <Label htmlFor="org-file-title">
                <FormattedMessage defaultMessage="What it is" description="Label of an uploaded file's title" />
              </Label>
              <Input id="org-file-title" value={title} maxLength={200} placeholder="PT-210 USB driver" onChange={(e) => setTitle(e.target.value)} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="org-file-visibility">
                <FormattedMessage defaultMessage="Who may download it" description="Label of an uploaded file's visibility" />
              </Label>
              <VisibilityPicker id="org-file-visibility" value={visibility} onChange={setVisibility} />
            </div>
            <Button type="submit" disabled={!file || tooBig || upload.isPending} loading={upload.isPending}>
              <UploadIcon className="size-4" aria-hidden />
              <FormattedMessage defaultMessage="Upload" description="Button uploading a file" />
            </Button>
          </div>
          {tooBig ? (
            <p role="alert" className="text-sm text-destructive">
              <FormattedMessage defaultMessage="This file is larger than allowed." description="A chosen file over the size limit" />
            </p>
          ) : null}
          {upload.isError ? <RequestError error={upload.error} /> : null}
        </form>
      </CardContent>
    </Card>
  );
}

function size(bytes: number) {
  return bytes >= 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} kB`;
}

function FileRow({ handle, file, manage }: { handle: string; file: OrgFile; manage: boolean }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const update = useUpdateOrgFile(handle);
  const remove = useDeleteOrgFile(handle);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  return (
    <Card>
      <CardContent className="grid gap-2 py-3">
        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-0 flex-1">
            <p className="truncate font-medium">{file.title || file.name}</p>
            <p className="truncate text-xs text-muted-foreground">
              {file.title ? `${file.name} · ` : ""}
              {size(file.size)} · {file.uploaded_at.slice(0, 10)}
            </p>
            <p className="truncate font-mono text-[11px] text-muted-foreground" title={file.sha256}>
              SHA-256 {file.sha256}
            </p>
          </div>
          {manage ? (
            <VisibilityPicker
              value={file.visibility}
              disabled={update.isPending}
              onChange={(visibility) => update.mutate({ id: file.id, visibility })}
            />
          ) : null}
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            loading={busy}
            onClick={() => {
              setBusy(true);
              setError(null);
              downloadOrgFile(handle, file)
                .catch(setError)
                .finally(() => setBusy(false));
            }}
          >
            <DownloadIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Download" description="Button downloading an organisation's file" />
          </Button>
          {manage ? (
            <Button
              size="icon"
              variant="ghost"
              aria-label={intl.formatMessage({ defaultMessage: "Delete", description: "Button deleting an organisation's file" })}
              disabled={remove.isPending}
              onClick={async () => {
                const ok = await confirm({
                  title: intl.formatMessage({ defaultMessage: "Delete {name}?", description: "Title of the delete-file confirmation" }, { name: file.name }),
                  description: intl.formatMessage({
                    defaultMessage: "Nobody can download it afterwards.",
                    description: "Body of the delete-file confirmation",
                  }),
                  confirmLabel: intl.formatMessage({ defaultMessage: "Delete", description: "Button deleting an organisation's file" }),
                  destructive: true,
                });
                if (ok) remove.mutate(file.id);
              }}
            >
              <Trash2Icon className="size-4" aria-hidden />
            </Button>
          ) : null}
        </div>
        {error ? <RequestError error={error} /> : null}
        {update.isError ? <RequestError error={update.error} /> : null}
        {remove.isError ? <RequestError error={remove.error} /> : null}
      </CardContent>
    </Card>
  );
}
