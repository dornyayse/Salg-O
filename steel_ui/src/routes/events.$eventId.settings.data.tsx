import { migrationChangelog, migrationLabel, migrationLine } from "@/components/migrationText";
import { useFormatTranslators } from "@/formats/catalog";
import { onAMachine } from "@/lib/environment";
import { deleteEventText } from "@/lib/deleteEventText";
import { createFileRoute, useNavigate, useParams } from "@tanstack/react-router";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  canAdminister,
  canManage,
  type EventSummary,
  useBackups,
  useDeleteEvent,
  useDownloadBackup,
  useEvent,
  useExportEvent,
  useTakeBackup,
} from "@/api/events";
import {
  useMigrations,
  useRunMigration,
  type MigrationApplied,
  type MigrationPlan,
} from "@/api/migrations";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { OpenOnAnotherDevice } from "@/components/OpenOnAnotherDevice";
import { VenueAccessCard } from "@/components/VenueAccessCard";
import { WriteCardSection } from "@/components/WriteCard";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { EventVersionCard } from "@/components/EventVersion";
import { RestoreEventCard } from "@/components/RestoreEventCard";

export const Route = createFileRoute("/events/$eventId/settings/data")({
  component: EventSettingsPage,
});

function EventSettingsPage() {
  const { eventId } = useParams({ from: "/events/$eventId/settings/data" });
  const { data: event } = useEvent(eventId);

  if (!canManage(event.role)) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Only managers and owners can change an event's settings."
          description="Shown to a viewer or timekeeper on the event settings page"
        />
      </p>
    );
  }

  return (
    <div className="grid gap-4">
      {/* The name, who can read it and whether it is a demo are competition settings now,
          on the format's "Versenybeállítások" page with the rest of them. */}
      {/* Only where there is somewhere to go, which is almost never — see the component. */}
      <MigrationCard event={event} />
      <EventVersionCard event={event} />
      <BackupCard event={event} />
      <MachineBackupsCard event={event} />
      {/* The station and the printer are the bar's (`StationPill`, `PrinterPill`), on every
          page of the race; they are not settings. Links went to the race page. */}
      {/* The same cable writing a card, in the app's own window on a demo event only. */}
      <WriteCardSection demo={Boolean(event.demo)} />
      {/* Where the helpers' phones go, and what gets them in: one thought. */}
      <OpenOnAnotherDevice />
      <VenueAccessCard event={event} />
      <RestoreEventCard event={event} />
      {canAdminister(event.role) ? <DangerZone event={event} /> : null}
    </div>
  );
}

/**
 * Moving this competition onto another format.
 *
 * **The card is not there unless there is somewhere to go**, which for almost every event is
 * the case: an event created on the shape this build offers has no migration and this is
 * silence rather than a card explaining that nothing applies.
 *
 * The plan is shown before anything is written, because the plan *is* the dry run — the same
 * call, the same code on the server — and because the person pressing this is about to
 * rewrite the shape of a race they may be running on Saturday. What it does not need is an
 * undo of its own: every write carries one operation, so the event's own history undoes the
 * whole thing.
 */
function MigrationCard({ event }: { event: EventSummary }) {
  const migrations = useMigrations(event.id);
  const run = useRunMigration(event.id);
  const [chosen, setChosen] = useState<string | null>(null);

  const intl = useIntl();
  const t = useFormatTranslators();
  // Moves between formats, and onto a newer edition of the rules (`RuleEdition`): version updates
  // run on opening (`EventVersionCard`).
  const offered = (migrations.data ?? []).filter((m) => !m.version);
  if (offered.length === 0) return null;
  const rules = offered.every((m) => m.id.startsWith("rules_"));

  const plan =
    run.data?.outcome === "planned" && chosen ? (run.data as MigrationPlan) : null;
  const applied = run.data?.outcome === "applied" ? (run.data as MigrationApplied) : null;

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          {rules ? (
            <FormattedMessage defaultMessage="A newer edition of the rules" description="Heading of the card offering to move an event to a newer edition of its rulebook" />
          ) : (
            <FormattedMessage
              defaultMessage="Move this competition"
              description="Heading of the card offering to migrate an event onto another format"
            />
          )}
        </CardTitle>
        <CardDescription>
          {rules ? (
            <FormattedMessage
              defaultMessage="There is a newer edition of the rulebook this competition follows. It keeps the one it has unless you move it."
              description="Explains why an event is being offered a newer edition of its rules"
            />
          ) : (
            <FormattedMessage
              defaultMessage="This event was created on a shape <app>Salg-O</app> no longer offers. It keeps working as it is; moving it puts it on the current one."
              description="Explains why an event is being offered a migration"
            />
          )}
        </CardDescription>
      </CardHeader>
      <CardContent className="grid justify-items-start gap-3">
        {offered.map((migration) => (
          <div key={migration.id} className="grid gap-1">
            <p className="font-medium">{migrationLabel(intl, migration.id, migration.label)}</p>
            <p className="text-sm text-muted-foreground">{migrationChangelog(intl, migration.id, migration.describe)}</p>
            <div className="mt-1 flex flex-wrap gap-2">
              <Button
                size="sm"
                variant="outline"
                disabled={run.isPending}
                onClick={() => {
                  setChosen(migration.id);
                  run.mutate({ id: migration.id, dryRun: true });
                }}
              >
                <FormattedMessage
                  defaultMessage="Show what it would do"
                  description="Asks for a migration's plan without running it"
                />
              </Button>
              {plan && chosen === migration.id ? (
                <Button
                  size="sm"
                  disabled={run.isPending}
                  onClick={() => run.mutate({ id: migration.id, dryRun: false })}
                >
                  <FormattedMessage
                    defaultMessage="Move it"
                    description="Runs a migration for real"
                  />
                </Button>
              ) : null}
            </div>
          </div>
        ))}

        {plan ? (
          <div className="grid gap-1 rounded-md border p-3 text-sm">
            <p className="font-medium">
              <FormattedMessage
                defaultMessage="What would happen"
                description="Heading of a migration's plan"
              />
            </p>
            {rules ? null : <p className="text-muted-foreground">
              <FormattedMessage
                // Explicit, because the extractor and the bundler hash a plural
                // differently and the symptom is a six-character word on the screen.
                // See `scripts/check-message-ids.mjs`.
                id="migration.plan.size"
                defaultMessage="{documents, plural, one {# document} other {# documents}} written, {reads, plural, one {# card read} other {# card reads}} filed."
                description="How much a migration would change"
                values={{ documents: plan.writes.length, reads: plan.readouts.length }}
              />
            </p>}
            {plan.notes.map((note) => (
              <p key={note} className="text-muted-foreground">
                {migrationLine(intl, note, (words) => t("multiday", words))}
              </p>
            ))}
            {rules ? null : <p className="text-muted-foreground">
              <FormattedMessage
                defaultMessage="Nothing is deleted. What the event runs on now stays where it is."
                description="Reassures that a migration is additive"
              />
            </p>}
          </div>
        ) : null}

        {applied ? (
          <p className="text-sm">
            <FormattedMessage
              defaultMessage="Moved. It is one act in this event's history, so undoing it there undoes all of it."
              description="Shown after a migration has run"
            />
          </p>
        ) : null}

        <RequestError error={run.error} />
      </CardContent>
    </Card>
  );
}

/**
 * Saving the whole event to a file — the step every club's operating guide ends with.
 *
 * Confirmed, though nothing is destroyed: the file holds the entries, the cards and the
 * results in plain text, and the moment to say so is before it is in somebody's downloads
 * folder rather than after they have emailed it on.
 */
function BackupCard({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const exportEvent = useExportEvent();

  const save = async (history = false) => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Save “{name}” to a file?",
          description: "Title of the export-event confirmation",
        },
        { name: event.name },
      ),
      description: history
        ? intl.formatMessage({
            defaultMessage:
              "The file holds the whole event — entries, cards and results — and every change ever made to it: who changed what, when, and what it was before. All of it is readable text, including competitors' names and clubs and the names of everybody who worked on the race. Anyone you send it to can read all of it. It can be many times the size of an ordinary save.",
            description: "Body of the confirmation of an export with the change log",
          })
        : intl.formatMessage({
            defaultMessage:
              "The file holds the whole event — entries, cards and results — as readable text, including competitors' names and clubs. Anyone you send it to can read all of it.",
            description: "Body of the export-event confirmation",
          }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Save file",
        description: "Button confirming an event export",
      }),
    });
    if (ok) exportEvent.mutate({ id: event.id, slug: event.slug, history });
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage
            defaultMessage="Backup"
            description="Heading of the event backup card"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="One file holding the whole event: how it was set up, who entered, every card read and the results. Keep it, or send it to somebody who needs to look. Saved with the change log, it also holds every change made to the race, and reading it in — as a new event, or over this one — puts that history back too. Putting this event back to one is under “Restore from a file” below; reading one in as a new event is on the events page."
            description="Explanation of what an event backup file contains"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid justify-items-start gap-2">
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" disabled={exportEvent.isPending} loading={exportEvent.isPending} onClick={() => save()}>
            <FormattedMessage
              defaultMessage="Save to a file"
              description="Button exporting an event to a file"
            />
          </Button>
          {/* The same file with the change log in it: what was done, by whom, from what to
              what. Read back by every import and restore that finds it. */}
          <Button variant="outline" disabled={exportEvent.isPending} onClick={() => save(true)}>
            <FormattedMessage
              defaultMessage="Save to a file with the change log"
              description="Button exporting an event to a file together with its change history"
            />
          </Button>
        </div>
        {exportEvent.isSuccess ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Saved as {filename}."
              description="Confirmation that an event backup was downloaded"
              values={{ filename: exportEvent.data.filename }}
            />
          </p>
        ) : null}
        {exportEvent.isError ? <RequestError error={exportEvent.error} /> : null}
      </CardContent>
    </Card>
  );
}

/**
 * The copies the machine at the venue keeps of its own accord.
 *
 * Shown only on a page served by a steel_app, because it is the only thing that has a
 * disk to keep them on — and because "where are my backups" is a question about a
 * particular machine, not about the event. A browser pointed at the cloud sees nothing
 * here, which is honest: the cloud's copy of a race is redundant already.
 *
 * The value of the list is as much reassurance as recovery: an operator can see that the
 * machine took one four minutes ago, which is the thing they would otherwise have to
 * trust.
 */
function MachineBackupsCard({ event }: { event: EventSummary }) {
  const app = onAMachine();
  const backups = useBackups(event.id, Boolean(app));
  const take = useTakeBackup();
  const download = useDownloadBackup();

  if (!app) return null;

  const files = backups.data ?? [];

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage
            defaultMessage="Copies on this machine"
            description="Heading of the machine-backups card"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="This machine saves the whole event to its own disk every so often, so a laptop that dies mid-race loses minutes rather than the day. Any of them can be downloaded from here, or read back in from the events page."
            description="Explanation of automatic machine backups"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" disabled={take.isPending} loading={take.isPending} onClick={() => take.mutate(event.id)}>
            <FormattedMessage
              defaultMessage="Take one now"
              description="Button taking an immediate machine backup"
            />
          </Button>
          {take.isSuccess ? (
            <span className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Saved as {name}"
                description="Confirmation that a machine backup was taken"
                values={{ name: take.data.name }}
              />
            </span>
          ) : null}
        </div>
        {take.isError ? <RequestError error={take.error} /> : null}

        {files.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="No copies yet. The first is taken a few minutes after the machine starts."
              description="Empty state of the machine backups list"
            />
          </p>
        ) : (
          <ul className="grid gap-1">
            {files.map((file) => (
              <li
                key={file.name}
                className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border px-3 py-2 text-sm"
              >
                <span className="font-mono text-xs">{file.name}</span>
                <span className="text-muted-foreground">
                  {file.automatic ? (
                    <FormattedMessage
                      defaultMessage="taken automatically"
                      description="A machine backup the timer took"
                    />
                  ) : (
                    <FormattedMessage
                      defaultMessage="taken by hand"
                      description="A machine backup somebody pressed the button for"
                    />
                  )}
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  className="ml-auto"
                  disabled={download.isPending}
                  loading={download.isPending}
                  onClick={() => download.mutate({ eventId: event.id, name: file.name })}
                >
                  <FormattedMessage
                    defaultMessage="Download"
                    description="Button downloading one machine backup"
                  />
                </Button>
              </li>
            ))}
          </ul>
        )}
        {files.length > 0 ? (
          <p className="font-mono text-xs text-muted-foreground">{files[0].path}</p>
        ) : null}
        {download.isError ? <RequestError error={download.error} /> : null}
      </CardContent>
    </Card>
  );
}

/** Deleting. Owners only, and confirmed. */
function DangerZone({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const navigate = useNavigate();
  const confirm = useConfirm();
  const remove = useDeleteEvent();

  const deleteEvent = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Delete “{name}”?",
          description: "Title of the delete-event confirmation",
        },
        { name: event.name },
      ),
      description: deleteEventText(intl, event.demo),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Delete",
        description: "Button deleting an event",
      }),
      destructive: true,
    });
    // Back to the list: staying would leave the page addressing something that is gone.
    if (ok) remove.mutate(event.id, { onSuccess: () => navigate({ to: "/events" }) });
  };

  return (
    <Card className="border-destructive/40">
      <CardHeader>
        <CardTitle className="text-destructive">
          <FormattedMessage
            defaultMessage="Delete this event"
            description="Heading of the event danger zone"
          />
        </CardTitle>
        <CardDescription>
          {deleteEventText(intl, event.demo)}
        </CardDescription>
      </CardHeader>
      <CardContent className="grid justify-items-start gap-2">
        <Button variant="destructive" disabled={remove.isPending} loading={remove.isPending} onClick={deleteEvent}>
          <FormattedMessage defaultMessage="Delete" description="Button deleting an event" />
        </Button>
        {remove.isError ? <RequestError error={remove.error} /> : null}
      </CardContent>
    </Card>
  );
}
