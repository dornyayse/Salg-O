import { useState } from "react";
import { FormattedDate, FormattedMessage, useIntl } from "react-intl";
import { Link } from "@tanstack/react-router";

import type { EventSummary } from "@/api/events";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";

import { useFormatTranslators } from "@/formats/catalog";

import { migrationChangelog, migrationLabel, migrationLine } from "./migrationText";

/**
 * An event's data is brought up to the running version when it is opened
 * (`steel_event::migrate::auto`). When an update cannot run by itself, this says so once per
 * session, with what somebody has to change by hand.
 */
export function MigrationBlockedDialog({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const blocked = event.migration_blocked ?? [];
  const key = `steel.migration-blocked.${event.id}.${blocked.map((b) => b.id).join(",")}`;
  const [open, setOpen] = useState(() => {
    if (blocked.length === 0) return false;
    try {
      return sessionStorage.getItem(key) === null;
    } catch {
      return true;
    }
  });
  if (blocked.length === 0) return null;
  const close = () => {
    try {
      sessionStorage.setItem(key, "seen");
    } catch {
      // Asked again on the next open, which is the safe side.
    }
    setOpen(false);
  };

  return (
    <AlertDialog open={open} onOpenChange={(next) => (next ? setOpen(true) : close())}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>
            <FormattedMessage
              defaultMessage="Manual update required"
              description="Title of the dialog shown when an event's data could not be updated automatically"
            />
          </AlertDialogTitle>
          <AlertDialogDescription>
            <FormattedMessage
              defaultMessage="<app>Salg-O</app> could not bring this event up to date by itself. Nothing was changed. Fix the following, then open the event again:"
              description="Explains the manual-update dialog, above the list of what to fix"
            />
          </AlertDialogDescription>
        </AlertDialogHeader>
        <div className="grid gap-3 text-sm">
          {blocked.map((b) => (
            <div key={b.id} className="grid gap-1">
              <p className="font-medium">{migrationLabel(intl, b.id, b.label)}</p>
              <ul className="list-disc space-y-1 pl-5">
                {b.reasons.map((reason) => (
                  <li key={reason}>{migrationLine(intl, reason)}</li>
                ))}
              </ul>
            </div>
          ))}
        </div>
        <AlertDialogFooter>
          <AlertDialogAction onClick={close}>
            <FormattedMessage defaultMessage="Understood" description="Closes the manual-update dialog" />
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/** Which steel version made the event, which its data is on, and every update run on it. */
export function EventVersionCard({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const t = useFormatTranslators();
  const records = [...(event.migrations ?? [])].reverse();
  const blocked = event.migration_blocked ?? [];
  const unknown = (
    <FormattedMessage
      defaultMessage="before versions were recorded"
      description="Stands in for the steel version an old event was created with"
    />
  );

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Version and updates" description="Heading of the event version card" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="When a new version of <app>Salg-O</app> changes how an event's data is kept, the event is updated the first time it is opened. Each update is one act in the event's history."
            description="Description of the event version card"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3 text-sm">
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
          <dt className="text-muted-foreground">
            <FormattedMessage defaultMessage="Created in version" description="Label: the version of the software that created an event" />
          </dt>
          <dd>{event.created_version ? event.created_version : unknown}</dd>
          <dt className="text-muted-foreground">
            <FormattedMessage defaultMessage="Data version" description="Label: the version an event's data was last updated to" />
          </dt>
          <dd>
            {event.migrated_version
              ? event.migrated_version
              : event.created_version
                ? event.created_version
                : unknown}
          </dd>
        </dl>

        {blocked.length > 0 ? (
          <div className="rounded-md border border-amber-300 bg-amber-50 p-3 dark:border-amber-700 dark:bg-amber-950/40">
            <p className="font-medium">
              <FormattedMessage
                defaultMessage="Manual update required"
                description="Title of the dialog shown when an event's data could not be updated automatically"
              />
            </p>
            {blocked.map((b) => (
              <ul key={b.id} className="mt-1 list-disc space-y-1 pl-5">
                {b.reasons.map((reason) => (
                  <li key={reason}>{migrationLine(intl, reason)}</li>
                ))}
              </ul>
            ))}
          </div>
        ) : null}

        {records.length === 0 ? (
          <p className="text-muted-foreground">
            <FormattedMessage defaultMessage="No updates have been run on this event." description="Empty event update history" />
          </p>
        ) : (
          <ol className="grid gap-3">
            {records.map((r) => (
              <li key={`${r.id}-${r.at}`} className="grid gap-1 rounded-md border p-3">
                <div className="flex flex-wrap items-baseline justify-between gap-2">
                  <span className="font-medium">{migrationLabel(intl, r.id, r.label)}</span>
                  <span className="text-xs text-muted-foreground">
                    <FormattedDate value={r.at} dateStyle="medium" timeStyle="short" />
                  </span>
                </div>
                <p className="text-xs text-muted-foreground">
                  {r.version ? (
                    <FormattedMessage
                      defaultMessage="{from} → {to}"
                      description="The versions an update took an event from and to"
                      values={{ from: r.from_version ?? "—", to: r.version }}
                    />
                  ) : null}
                  {" · "}
                  {r.by ? (
                    <FormattedMessage defaultMessage="run by hand" description="An event update somebody ran" />
                  ) : (
                    <FormattedMessage
                      defaultMessage="run automatically on opening"
                      description="An event update steel ran when the event was opened"
                    />
                  )}
                  {" · "}
                  <FormattedMessage
                    // Explicit: the extractor and the bundler hash a plural differently.
                    id="event.version.documents"
                    defaultMessage="{count, plural, one {# document} other {# documents}} changed"
                    description="How many documents an event update wrote"
                    values={{ count: r.documents_written }}
                  />
                </p>
                <p>{migrationChangelog(intl, r.id, r.changelog)}</p>
                {r.notes.length > 0 ? (
                  <details>
                    <summary className="cursor-pointer text-muted-foreground">
                      <FormattedMessage defaultMessage="What changed" description="Disclosure listing an update's changes" />
                    </summary>
                    <ul className="mt-1 list-disc space-y-1 pl-5">
                      {r.notes.map((note) => (
                        <li key={note}>{migrationLine(intl, note, (words) => t("multiday", words))}</li>
                      ))}
                    </ul>
                  </details>
                ) : null}
              </li>
            ))}
          </ol>
        )}
        {records.length > 0 ? (
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Each one is in the event's {history} as “Migration: …”, with every document it changed."
              description="Points from the update list to the event history"
              values={{
                history: (
                  <Link to="/events/$eventId/changes/acts" params={{ eventId: event.id }} className="underline">
                    <FormattedMessage defaultMessage="history" description="Link to the event history, inside a sentence" />
                  </Link>
                ),
              }}
            />
          </p>
        ) : null}
      </CardContent>
    </Card>
  );
}
