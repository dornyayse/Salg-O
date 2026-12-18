import { onAMachine } from "@/lib/environment";
import { HardDriveIcon, TriangleAlertIcon } from "lucide-react";
import { FormattedMessage } from "react-intl";

import { useStorageHealth } from "@/api/events";

/**
 * Says when the machine serving this page is in trouble with its own disk.
 *
 * The failures this is about are the quiet ones. A disk that has filled up, a folder gone
 * read-only, a database on a memory stick somebody pulled out: none of them announce
 * themselves, and the way they are found today is that a punch does not save — at the
 * download tent, at the worst moment, to somebody who cannot fix it there.
 *
 * So the machine is asked in advance, and asked by writing rather than by looking, and
 * the answer is put where the operator is already looking rather than in a log.
 *
 * Only on a page a steel_app served: it is that machine's disk, and a browser talking to
 * the cloud can do nothing about a laptop's storage.
 */
export function StorageWarning() {
  const app = onAMachine();
  const health = useStorageHealth(Boolean(app));

  if (!app || !health.data) return null;
  const { writable, low_space, free_bytes, error } = health.data;
  if (writable && !low_space) return null;

  const megabytes = free_bytes == null ? null : Math.round(free_bytes / (1024 * 1024));

  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-destructive/10 px-4 py-2 text-sm lg:px-6"
    >
      {writable ? (
        <HardDriveIcon className="size-4 shrink-0" aria-hidden />
      ) : (
        <TriangleAlertIcon className="size-4 shrink-0" aria-hidden />
      )}
      <span className="font-medium">
        {writable ? (
          <FormattedMessage
            defaultMessage="This machine is nearly out of disk space{space}."
            description="Warning that the venue machine's disk is nearly full"
            values={{ space: megabytes == null ? "" : ` (${megabytes} MB left)` }}
          />
        ) : (
          <FormattedMessage
            defaultMessage="This machine cannot write to its database."
            description="Warning that the venue machine's storage is not accepting writes"
          />
        )}
      </span>
      <span className="text-muted-foreground">
        {writable ? (
          <FormattedMessage
            defaultMessage="When it runs out, punches stop being recorded. Free some space, or take a copy of the event and move to another machine."
            description="What to do about a nearly-full disk"
          />
        ) : (
          <FormattedMessage
            defaultMessage="Nothing typed here is being saved. Take a copy of the event from another machine that has it, and move the race there."
            description="What to do about a machine that cannot write"
          />
        )}
      </span>
      {error ? <span className="font-mono text-xs text-muted-foreground">{error}</span> : null}
    </div>
  );
}
