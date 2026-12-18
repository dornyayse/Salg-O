import type * as React from "react";
import { useNavigate } from "@tanstack/react-router";
import { UploadIcon } from "lucide-react";
import { useRef, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type BackupFile, readBackupFile, useImportEvent } from "@/api/events";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";

/**
 * "Import a backup", and the file picker behind it.
 *
 * Sits beside "New event" because that is usually what it is: a way to end up with an
 * event you own. When the event is already on this machine the server refuses and says the
 * file can be merged instead, and that offer is made here as a second question — put back
 * what is missing, and leave everything else alone.
 *
 * Two questions rather than a mode picked up front, because the first one is the common
 * case and the second only arises for somebody who already has the event: asking everybody
 * to choose between "import" and "merge" before they have picked a file would make the
 * ordinary path harder to explain in order to prepare for the rare one.
 */
export function ImportEventButton() {
  const backup = useImportBackup();
  return (
    <div className="grid justify-items-end gap-1">
      <Button
        variant="outline"
        disabled={backup.pending}
        loading={backup.pending}
        onClick={backup.choose}
      >
        <UploadIcon aria-hidden className="size-4" />
        <FormattedMessage
          defaultMessage="Import a backup"
          description="Button opening the file picker to import an event backup"
        />
      </Button>
      {backup.element}
    </div>
  );
}

/**
 * Importing a backup without its button: `choose` opens the file picker, and `element` — the
 * hidden picker and what went wrong — has to be rendered somewhere near whatever calls it, a
 * menu item for instance (`CreateEventButton`'s menu).
 */
export function useImportBackup(): { choose: () => void; pending: boolean; element: React.ReactNode } {
  const intl = useIntl();
  const confirm = useConfirm();
  const navigate = useNavigate();
  const importEvent = useImportEvent();
  const picker = useRef<HTMLInputElement>(null);
  // A file that is not one of ours never reaches the server, so its complaint is ours to
  // make. Separate from the mutation's error, which is the server's.
  const [rejected, setRejected] = useState<string | null>(null);

  const chosen = async (file: File) => {
    setRejected(null);
    importEvent.reset();

    let backup: BackupFile;
    try {
      backup = await readBackupFile(file);
    } catch (err) {
      setRejected(
        (err as Error).message === "notJson"
          ? intl.formatMessage({
              defaultMessage: "That file is not readable as a backup.",
              description: "Error when a chosen import file is not valid JSON",
            })
          : intl.formatMessage({
              defaultMessage: "That is not a Salg-O event file.",
              description: "Error when a chosen import file is not a steel backup",
            }),
      );
      return;
    }

    // Named, so the person confirms the race in front of them rather than a filename.
    const name = backup.event?.name?.trim();
    const ok = await confirm({
      title: name
        ? intl.formatMessage(
            {
              defaultMessage: "Import “{name}”?",
              description: "Title of the import-event confirmation",
            },
            { name },
          )
        : intl.formatMessage({
            defaultMessage: "Import this backup?",
            description: "Title of the import confirmation when the file names no event",
          }),
      description: intl.formatMessage({
        defaultMessage:
          "It comes in as a new event that you own, with the entries, cards and results the file holds. Nothing already here is changed — if this event is already on this machine, the import is refused.",
        description: "Body of the import-event confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Import",
        description: "Button confirming an event import",
      }),
    });
    if (!ok) return;

    importEvent.mutate(
      { file: backup },
      {
        onSuccess: (imported) =>
          navigate({ to: "/events/$eventId", params: { eventId: imported.id } }),
        onError: (error) => void offerMerge(error, backup),
      },
    );
  };

  /**
   * The second question, asked only when the first was refused for the one reason that
   * has a way forward: this event is already here.
   */
  const offerMerge = async (error: unknown, backup: BackupFile) => {
    const response = (error as { response?: { status?: number; data?: unknown } }).response;
    const data = response?.data as { can_merge?: boolean } | undefined;
    if (response?.status !== 409 || !data?.can_merge) return;

    const name = backup.event?.name?.trim();
    const ok = await confirm({
      title: name
        ? intl.formatMessage(
            {
              defaultMessage: "Merge this file into “{name}”?",
              description: "Title of the merge-backup confirmation",
            },
            { name },
          )
        : intl.formatMessage({
            defaultMessage: "Merge this file into the event already here?",
            description: "Title of the merge confirmation when the file names no event",
          }),
      description: intl.formatMessage({
        defaultMessage:
          "Anything in the file that is missing here is put back — entries deleted by mistake, cards that were lost. Anything already here is left exactly as it is, including work done since the file was taken, and the whole merge is one entry in the history that can be undone in one press.",
        description: "Body of the merge-backup confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Merge",
        description: "Button confirming a backup merge",
      }),
    });
    if (!ok) return;

    importEvent.mutate(
      { file: backup, mode: "merge" },
      {
        onSuccess: (imported) =>
          navigate({ to: "/events/$eventId", params: { eventId: imported.id } }),
      },
    );
  };

  const element = (
    <>
      <input
        ref={picker}
        type="file"
        accept=".json,application/json"
        className="hidden"
        onChange={(change) => {
          const file = change.currentTarget.files?.[0];
          // Cleared either way, so choosing the same file twice after a refusal still
          // fires a change event.
          change.currentTarget.value = "";
          if (file) void chosen(file);
        }}
      />
      {rejected ? (
        <p role="alert" className="text-sm text-destructive">
          {rejected}
        </p>
      ) : null}
      <RequestError error={importEvent.error} />
    </>
  );
  return { choose: () => picker.current?.click(), pending: importEvent.isPending, element };
}
