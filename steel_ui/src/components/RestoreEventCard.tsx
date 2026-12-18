import { Link } from "@tanstack/react-router";
import { TriangleAlertIcon } from "lucide-react";
import { useRef, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useRevertOperation } from "@/api/changes";
import {
  type BackupFile,
  type EventSummary,
  readBackupFile,
  useExportEvent,
  useRestoreEvent,
} from "@/api/events";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/**
 * Putting the whole competition back to a file saved from it earlier — over what is here,
 * so everything done since the file was taken is lost. The server side is
 * `steel_event::restore`.
 *
 * Guarded more heavily than anything else on the page, because it is the one button that
 * throws away a race's work wholesale: the file must be of this event (checked here so the
 * dialog can say so, and again on the server), the dialog says when the file was taken and
 * what it holds, a copy of the event as it is now is saved first unless the person unticks
 * it, and the event's name has to be typed. Afterwards one press undoes it, from here or from
 * the history.
 */
export function RestoreEventCard({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const picker = useRef<HTMLInputElement>(null);
  const [backup, setBackup] = useState<BackupFile | null>(null);
  const [rejected, setRejected] = useState<string | null>(null);
  const [typed, setTyped] = useState("");
  const [saveFirst, setSaveFirst] = useState(true);
  const exportEvent = useExportEvent();
  const restore = useRestoreEvent();
  const revert = useRevertOperation();

  const chosen = async (file: File) => {
    setRejected(null);
    restore.reset();
    revert.reset();
    let read: BackupFile;
    try {
      read = await readBackupFile(file);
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
    if (read.event?.id !== event.id) {
      setRejected(
        intl.formatMessage(
          {
            defaultMessage:
              "That file is of another event (“{name}”). Only a file saved from this event can restore it — another event's file can be read in as a new event on the events page.",
            description: "Error when a restore file belongs to a different event",
          },
          { name: read.event?.name ?? "?" },
        ),
      );
      return;
    }
    setTyped("");
    setSaveFirst(true);
    setBackup(read);
  };

  const confirmed = typed.trim() === event.name.trim();
  const busy = exportEvent.isPending || restore.isPending;

  const run = async () => {
    if (!backup || !confirmed) return;
    try {
      if (saveFirst) await exportEvent.mutateAsync({ id: event.id, slug: event.slug });
      await restore.mutateAsync({ eventId: event.id, file: backup });
      setBackup(null);
    } catch {
      // Shown in the dialog from the mutations' own errors.
    }
  };

  const taken = backup?.exported_at
    ? intl.formatDate(new Date(backup.exported_at), { dateStyle: "long", timeStyle: "short" })
    : "?";
  const documents = Object.values(backup?.plugins ?? {})
    .flatMap((collections) => Object.values(collections))
    .reduce((sum, docs) => sum + (Array.isArray(docs) ? docs.length : 0), 0);
  const entries = Object.values(backup?.plugins ?? {}).reduce(
    (sum, collections) => sum + (Array.isArray(collections.competitors) ? collections.competitors.length : 0),
    0,
  );
  const done = restore.data;

  return (
    <Card className="border-destructive/40">
      <CardHeader>
        <CardTitle className="text-destructive">
          <FormattedMessage
            defaultMessage="Restore from a file"
            description="Heading of the restore-event card"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Puts the whole competition back to how it was when a file was saved from it: entries, start lists, cards read and results. Everything done since that file was saved is lost."
            description="Explanation of restoring an event from a backup file"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid justify-items-start gap-2">
        <input
          ref={picker}
          type="file"
          accept=".json,application/json"
          className="hidden"
          aria-label={intl.formatMessage({
            defaultMessage: "Backup file to restore",
            description: "Accessible name of the restore file picker",
          })}
          onChange={(change) => {
            const file = change.currentTarget.files?.[0];
            change.currentTarget.value = "";
            if (file) void chosen(file);
          }}
        />
        <Button variant="outline" className="text-destructive" disabled={busy} onClick={() => picker.current?.click()}>
          <FormattedMessage
            defaultMessage="Choose a file to restore…"
            description="Button choosing a backup file to restore an event from"
          />
        </Button>
        {rejected ? <p className="text-sm text-destructive">{rejected}</p> : null}
        {done ? (
          <div className="grid gap-2 text-sm">
            <p>
              <FormattedMessage
                defaultMessage="Restored: {written} documents put back, {deleted} removed, {readsWritten} card reads put back, {readsDeleted} removed."
                description="Summary after an event was restored from a file"
                values={{
                  written: done.written,
                  deleted: done.deleted,
                  readsWritten: done.readouts_written,
                  readsDeleted: done.readouts_deleted,
                }}
              />
            </p>
            {done.history ? (
              <p className="text-muted-foreground">
                <FormattedMessage
                  id="hRst01"
                  defaultMessage="{count, plural, one {# entry} other {# entries}} of the change log put back from the file."
                  description="After a restore: how many change-log entries the file brought back"
                  values={{ count: done.history }}
                />
              </p>
            ) : null}
            {revert.isSuccess ? (
              <p className="text-muted-foreground">
                <FormattedMessage
                  defaultMessage="Undone: the event is as it was before the restore."
                  description="Confirmation that a restore was undone"
                />
              </p>
            ) : (
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  disabled={revert.isPending}
                  loading={revert.isPending}
                  onClick={() => revert.mutate({ eventId: event.id, operationId: done.operation })}
                >
                  <FormattedMessage
                    defaultMessage="Undo the restore"
                    description="Button undoing an event restore"
                  />
                </Button>
                <Link to="/events/$eventId/changes/acts" params={{ eventId: event.id }} className="text-muted-foreground underline">
                  <FormattedMessage
                    defaultMessage="or from the history"
                    description="Link to the event history after a restore"
                  />
                </Link>
              </div>
            )}
            <RequestError error={revert.error} />
          </div>
        ) : null}
      </CardContent>

      <Dialog open={backup !== null} onOpenChange={(open) => !open && !busy && setBackup(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle className="flex items-center gap-2 text-destructive">
              <TriangleAlertIcon className="size-5 shrink-0" aria-hidden />
              <FormattedMessage
                defaultMessage="Replace “{name}” with an older copy?"
                description="Title of the restore-event confirmation"
                values={{ name: event.name }}
              />
            </DialogTitle>
            <DialogDescription>
              <FormattedMessage
                defaultMessage="The file was saved on {taken}. The whole competition goes back to how it was then."
                description="When the backup being restored was taken"
                values={{ taken: <strong className="text-foreground">{taken}</strong> }}
              />
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-2 rounded-md border border-destructive/50 bg-destructive/10 p-3 text-sm">
            <p className="font-medium text-destructive">
              <FormattedMessage
                defaultMessage="Everything done since then is lost:"
                description="Lead of the list of what a restore throws away"
              />
            </p>
            <ul className="list-disc pl-5">
              <li>
                <FormattedMessage
                  defaultMessage="entries added or changed since, start lists drawn since"
                  description="What a restore throws away: entries"
                />
              </li>
              <li>
                <FormattedMessage
                  defaultMessage="every card read since, and the results worked out from them"
                  description="What a restore throws away: card reads"
                />
              </li>
              <li>
                <FormattedMessage
                  defaultMessage="the event's name and round settings go back to the file's"
                  description="What a restore throws away: settings"
                />
              </li>
            </ul>
            <p>
              <FormattedMessage
                defaultMessage="Every screen of this event, on every device, shows the older state at once. If the race is running, cards read from now on land in the restored copy."
                description="Warning that a restore reaches every device"
              />
            </p>
          </div>

          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="The file holds {entries} entries, {documents} documents in all and {reads} card reads. Who may see and run the event stays as it is now."
              description="What the backup being restored holds"
              values={{ entries, documents, reads: backup?.readouts?.length ?? 0 }}
            />
          </p>

          <label className="flex items-start gap-2 text-sm">
            <input
              type="checkbox"
              className="mt-0.5"
              checked={saveFirst}
              onChange={(e) => setSaveFirst(e.currentTarget.checked)}
            />
            <FormattedMessage
              defaultMessage="Save the competition as it is now to a file first (recommended)"
              description="Checkbox saving the current event before a restore"
            />
          </label>

          <div className="grid gap-1.5">
            <Label htmlFor="restore-confirm-name">
              <FormattedMessage
                defaultMessage="To confirm, type the event's name: {name}"
                description="Label of the field confirming a restore by typing the event's name"
                values={{ name: <strong>{event.name}</strong> }}
              />
            </Label>
            <Input
              id="restore-confirm-name"
              value={typed}
              autoComplete="off"
              onChange={(e) => setTyped(e.currentTarget.value)}
            />
          </div>

          <RequestError error={exportEvent.error ?? restore.error} />

          <DialogFooter>
            <Button variant="ghost" disabled={busy} onClick={() => setBackup(null)}>
              <FormattedMessage defaultMessage="Cancel" description="Button cancelling an event restore" />
            </Button>
            <Button variant="destructive" disabled={!confirmed || busy} onClick={() => void run()}>
              {busy ? (
                <FormattedMessage defaultMessage="Restoring…" description="Button while an event is being restored" />
              ) : (
                <FormattedMessage
                  defaultMessage="Replace the competition"
                  description="Button confirming an event restore"
                />
              )}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}
