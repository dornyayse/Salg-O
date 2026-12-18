import { useNow } from "@/lib/now";
import { useMemo, useState, useTransition } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  type BlameLine,
  type ChangeRecord,
  type ChangeSource,
  DIFF_PAGE_SIZE,
  type DocumentDiff,
  type OperationRecord,
  PAGE_SIZE,
  useBlame,
  useDiff,
  useEventChanges,
  useEventOperations,
  useRevertOperation,
} from "@/api/changes";
import { Boundary } from "@/components/Boundary";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { UserLabel } from "@/components/UserLabel";
import { Badge } from "@/components/ui/badge";
import { useTimeFormat } from "@/lib/timeFormat";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { ActingAs } from "@/components/ActingAs";
import { useUserNames } from "@/api/users";

/**
 * An event's history, the three ways it is read — each on its own address under
 * `/events/$eventId/changes` (`routes/events.$eventId.changes*.tsx`):
 *
 * **Actions** is the default and the one people want: one line for one thing somebody did,
 * however many writes it took, and an undo that takes all of them. **Every change** is the
 * same history with nothing grouped — what to open when the question is "what exactly
 * happened to this document". **What changed** collapses a window of time to one line per
 * document that is different now.
 */
/**
 * What is different now from how it was, over a window somebody picks.
 *
 * The question this answers — *what happened while I was at the start?* — is answered
 * badly by a list of writes: a competitor edited five times is five near-identical rows.
 * So each document is collapsed to its two ends, and the fields that differ are named.
 */
export function DiffView({
  eventId,
  hours,
  onHours,
}: {
  eventId: string;
  hours: number;
  onHours: (hours: number) => void;
}) {
  // **To the minute, and from the address rather than from state.** The query suspends while
  // it loads, and a component that suspends before its first commit is started again from
  // nothing: a window measured to the millisecond was a new query key every time, so the
  // tab asked again and again — hundreds of requests a second — and never showed anything.
  const minute = Math.floor(useNow() / 60_000) * 60_000;
  const since = new Date(minute - hours * 3600 * 1000).toISOString();
  const { data, hasNextPage, fetchNextPage, isFetchingNextPage } = useDiff(eventId, { since });
  const documents = useMemo(() => {
    const seen = new Set<string>();
    return data.pages
      .flatMap((page) => page.documents)
      .filter((doc) => !seen.has(doc.target) && Boolean(seen.add(doc.target)));
  }, [data.pages]);
  const first = data.pages[0];

  const windows = [1, 4, 12];

  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center gap-2">
        {windows.map((h) => (
          <Button
            key={h}
            size="sm"
            variant={hours === h ? "default" : "outline"}
            onClick={() => onHours(h)}
          >
            <FormattedMessage
              id="changes.window-hours"
              defaultMessage="Last {hours, plural, one {hour} other {# hours}}"
              description="Button choosing how far back the diff looks"
              values={{ hours: h }}
            />
          </Button>
        ))}
        <span className="text-sm text-muted-foreground">
          <FormattedMessage
            id="changes.diff-summary"
            defaultMessage="{documents, plural, one {# document} other {# documents}}, {changes, plural, one {# change} other {# changes}}"
            description="Summary of a diff window"
            values={{ documents: first.total ?? documents.length, changes: first.changes }}
          />
        </span>
      </div>

      {documents.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Nothing changed in that time."
            description="Empty state of the diff view"
          />
        </p>
      ) : (
        <ul className="grid gap-2">
          {documents.map((document) => (
            <li key={`${document.target}`}>
              <DiffCard document={document} />
            </li>
          ))}
        </ul>
      )}

      {hasNextPage ? (
        <div className="flex justify-center">
          <Button
            variant="outline"
            size="sm"
            disabled={isFetchingNextPage}
            onClick={() => void fetchNextPage()}
          >
            <FormattedMessage
              defaultMessage="Show {count} more"
              description="Button loading the next documents of the diff view"
              values={{ count: Math.min(DIFF_PAGE_SIZE, (first.total ?? 0) - documents.length) }}
            />
          </Button>
        </div>
      ) : null}
    </div>
  );
}

function DiffCard({ document }: { document: DocumentDiff }) {
  const shown = (document.after ?? document.before) as Record<string, unknown> | null;
  const name =
    (shown?.name as string | undefined) ?? (shown?.id as string | undefined) ?? document.target;

  return (
    <Card>
      <CardContent className="grid gap-2 py-4">
        <div className="flex flex-wrap items-center gap-2">
          <Badge
            variant={
              document.change === "removed"
                ? "destructive"
                : document.change === "added"
                  ? "default"
                  : "secondary"
            }
          >
            {document.change === "added" ? (
              <FormattedMessage defaultMessage="Added" description="A document was created" />
            ) : document.change === "removed" ? (
              <FormattedMessage defaultMessage="Removed" description="A document was deleted" />
            ) : document.change === "changed" ? (
              <FormattedMessage defaultMessage="Changed" description="A document was edited" />
            ) : (
              <FormattedMessage
                defaultMessage="Back as it was"
                description="A document was touched and ended up unchanged"
              />
            )}
          </Badge>
          <span className="font-medium">{name}</span>
          <SourceBadge source={document.source} />
          <span className="ml-auto text-xs text-muted-foreground">
            <FormattedMessage
              id="changes.document-changes"
              defaultMessage="{count, plural, one {# change} other {# changes}}"
              description="How many changes one document had in a window"
              values={{ count: document.changes }}
            />
          </span>
        </div>

        {document.fields.length > 0 ? (
          <p className="text-sm">
            <FormattedMessage
              defaultMessage="Different: {fields}"
              description="Which fields of a document differ across a window"
              values={{ fields: document.fields.join(", ") }}
            />
          </p>
        ) : null}

        <div className="flex flex-wrap items-center gap-2">
          {document.actors.map((actor) => (
            <UserLabel key={actor.uid} uid={actor.uid} name={actor.name} />
          ))}
        </div>
      </CardContent>
    </Card>
  );
}

/**
 * Who last set each field of one document.
 *
 * Opened from a change rather than searched for, because the way this question arises is
 * always "this row is wrong" — the person is already looking at the thing.
 */
function BlamePanel({ eventId, target }: { eventId: string; target: string }) {
  const { data } = useBlame(eventId, target);

  if (data.fields.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="This document is gone, so there are no fields to attribute."
          description="Blame panel for a deleted document"
        />
      </p>
    );
  }

  return (
    <ul className="grid gap-1">
      {data.fields.map((line) => (
        <BlameRow key={line.field} line={line} />
      ))}
    </ul>
  );
}

function BlameRow({ line }: { line: BlameLine }) {
  const { dateTime } = useTimeFormat();
  return (
    <li className="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-sm">
      <span className="font-mono text-xs text-muted-foreground">{line.field}</span>
      <span className="font-medium">{JSON.stringify(line.value)}</span>
      {line.actor ? (
        <span className="ml-auto flex items-center gap-2">
          <UserLabel uid={line.actor.uid} name={line.actor.name} />
          {line.timestamp ? (
            <span className="text-xs text-muted-foreground">
              {dateTime(new Date(line.timestamp))}
            </span>
          ) : null}
          {line.operation_label ? (
            <span className="text-xs text-muted-foreground">{line.operation_label}</span>
          ) : null}
        </span>
      ) : (
        <span className="ml-auto text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="not recorded here"
            description="A field whose last change predates this event's history"
          />
        </span>
      )}
    </li>
  );
}

/** The history as the acts that made it, newest first. */
export function OperationList({ eventId }: { eventId: string }) {
  const [offset, setOffset] = useState(0);
  const [paging, startPaging] = useTransition();
  const { data } = useEventOperations(eventId, { offset });

  const from = data.total === 0 ? 0 : data.offset + 1;
  const to = Math.min(data.offset + data.operations.length, data.total);

  if (data.total === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Nothing has been recorded for this event yet."
          description="Empty state of the event history"
        />
      </p>
    );
  }

  return (
    <div className="grid gap-4" aria-busy={paging}>
      <ul className="grid gap-3">
        {data.operations.map((operation) => (
          <li key={operation.id}>
            <OperationCard eventId={eventId} operation={operation} />
          </li>
        ))}
      </ul>
      <Pager
        from={from}
        to={to}
        total={data.total}
        more={data.more}
        paging={paging}
        hasPrevious={data.offset > 0}
        hasNext={data.more ?? data.offset + data.operations.length < data.total}
        onNewer={() => startPaging(() => setOffset(Math.max(0, offset - PAGE_SIZE)))}
        onOlder={() => startPaging(() => setOffset(offset + PAGE_SIZE))}
      />
    </div>
  );
}

/**
 * One act: what it was called, who did it, what it touched, and an undo.
 *
 * The undo is offered on everything rather than on a chosen few, because the server is
 * the one that knows whether it can be done cleanly — it refuses when anything the act
 * touched has been edited since, and says which documents moved. Hiding the button would
 * mean guessing that here, with worse information.
 */
function OperationCard({
  eventId,
  operation,
}: {
  eventId: string;
  operation: OperationRecord;
}) {
  const intl = useIntl();
  const confirm = useConfirm();
  const revert = useRevertOperation();
  const { dateTime } = useTimeFormat();
  const [open, setOpen] = useState(false);
  const when = new Date(operation.ended_at);

  const undo = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Undo “{what}”?",
          description: "Title of the undo-operation confirmation",
        },
        { what: describe(operation, intl) },
      ),
      // The body below is plain ASCII on purpose. A message that combines a plural with
      // a character outside ASCII gets one id from `formatjs extract` and a different
      // one from the bundler, so it never finds its translation and the *id* renders in
      // the dialog — which is how this one shipped. See `scripts/check-translations.mjs`.
      description: intl.formatMessage(
        {
          id: "changes.undo-body",
          defaultMessage:
            "{count, plural, one {Its one change is reversed} other {All # of its changes are reversed}}, and the undo is itself recorded, so it can be undone in turn. If anything it touched has been edited since, nothing is changed and you are told what moved.",
          description: "Body of the undo-operation confirmation",
        },
        { count: operation.changes },
      ),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Undo",
        description: "Button undoing an act in the history",
      }),
      destructive: true,
    });
    if (ok) revert.mutate({ eventId, operationId: operation.id, within: { since: operation.started_at, until: operation.ended_at } });
  };

  return (
    <Card>
      <CardHeader className="gap-2">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <CardTitle className="text-base">{describe(operation, intl)}</CardTitle>
            <p className="mt-1 text-xs text-muted-foreground">
              <FormattedMessage
                id="changes.operation-changes"
                defaultMessage="{count, plural, one {# change} other {# changes}}"
                description="How many changes one act made"
                values={{ count: operation.changes }}
              />
            </p>
          </div>
          <div className="flex shrink-0 flex-col items-end gap-1">
            <div className="flex flex-wrap justify-end gap-1">
              {operation.sources.map((source, index) => (
                <SourceBadge key={index} source={source} />
              ))}
            </div>
            <span className="text-xs text-muted-foreground">
              {dateTime(when)}
            </span>
          </div>
        </div>
      </CardHeader>

      <CardContent className="grid gap-3">
        <div className="flex flex-wrap items-center gap-2">
          {operation.actor ? (
            <>
              <UserLabel uid={operation.actor.uid} name={operation.actor.name} />
              <ActingAs orgId={operation.acting_org} role={operation.acting_org_role} />
            </>
          ) : (
            <span className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="<app>Salg-O</app> itself"
                description="Attribution of a change the server made on nobody's behalf"
              />
            </span>
          )}
          <div className="ml-auto flex gap-2">
            <Button size="sm" variant="ghost" onClick={() => setOpen(!open)}>
              {open ? (
                <FormattedMessage
                  defaultMessage="Hide changes"
                  description="Button collapsing the changes of one act"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Show changes"
                  description="Button expanding the changes of one act"
                />
              )}
            </Button>
            <Button size="sm" variant="outline" disabled={revert.isPending} loading={revert.isPending} onClick={undo}>
              <FormattedMessage
                defaultMessage="Undo"
                description="Button undoing an act in the history"
              />
            </Button>
          </div>
        </div>

        {revert.isError ? <RequestError error={revert.error} /> : null}

        {open ? (
          <ul className="grid gap-2 border-t pt-3">
            {operation.entries.map((entry) => (
              <li key={`${entry.namespace}:${entry.change_key}`}>
                <ChangeCard entry={entry} />
              </li>
            ))}
            {operation.truncated ? (
              <li className="text-xs text-muted-foreground">
                <FormattedMessage
                  defaultMessage="Showing the most recent {shown} of {total}. Switch to every change to see them all."
                  description="Note that an act's changes are truncated"
                  values={{ shown: operation.entries.length, total: operation.changes }}
                />
              </li>
            ) : null}
          </ul>
        ) : null}
      </CardContent>
    </Card>
  );
}

/**
 * What to call an act.
 *
 * The client's own label when it gave one — the words on the button somebody pressed.
 * Otherwise the first entry's operation name, which is what a single unlabelled write is:
 * "Event renamed" reads better than a uuid, and every write has one.
 */
export function describe(operation: OperationRecord, intl: ReturnType<typeof useIntl>): string {
  if (operation.label) return operation.label;
  const first = operation.entries[0];
  // An operation this interface has no words for is a change to the event, not its code name.
  if (first?.op) {
    const named = opName(first.op, intl);
    if (named) return named;
  }
  return intl.formatMessage({
    defaultMessage: "Changed this event",
    description: "Fallback name for an act with no label",
  });
}

export function ChangeList({ eventId }: { eventId: string }) {
  const [offset, setOffset] = useState(0);
  // In a transition the current page stays on screen while the next one loads, rather
  // than the whole list falling back to a spinner on every click.
  const [paging, startPaging] = useTransition();
  const { data } = useEventChanges(eventId, { offset });
  // The entries carry who by id; their names are asked for once per page.
  const { nameFor } = useUserNames(data.entries.flatMap((e) => (e.actor && !e.actor.name ? [e.actor.uid] : [])));

  const from = data.total === 0 ? 0 : data.offset + 1;
  const to = Math.min(data.offset + data.entries.length, data.total);
  const hasPrevious = data.offset > 0;
  const hasNext = data.more ?? data.offset + data.entries.length < data.total;

  if (data.total === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Nothing has been recorded for this event yet."
          description="Empty state of the event history"
        />
      </p>
    );
  }

  return (
    <div className="grid gap-4" aria-busy={paging}>
      <ul className="grid gap-3" data-pending={paging ? "" : undefined}>
        {data.entries.map((entry) => (
          <li key={`${entry.namespace}:${entry.change_key}`}>
            <ChangeCard entry={entry} eventId={eventId} nameFor={nameFor} />
          </li>
        ))}
      </ul>

      <Pager
        from={from}
        to={to}
        total={data.total}
        more={data.more}
        paging={paging}
        hasPrevious={hasPrevious}
        hasNext={hasNext}
        onNewer={() => startPaging(() => setOffset(Math.max(0, offset - PAGE_SIZE)))}
        onOlder={() => startPaging(() => setOffset(offset + PAGE_SIZE))}
      />
    </div>
  );
}

/** Shared by both views, which page identically. */
export function Pager({
  from,
  to,
  total,
  more,
  paging,
  hasPrevious,
  hasNext,
  onNewer,
  onOlder,
}: {
  from: number;
  to: number;
  total: number;
  /** Older entries follow, so `total` is only how far the server has read — not shown. */
  more?: boolean;
  paging: boolean;
  hasPrevious: boolean;
  hasNext: boolean;
  onNewer: () => void;
  onOlder: () => void;
}) {
  return (
    <div className="flex items-center justify-between gap-3 border-t pt-4">
      <span className="text-sm text-muted-foreground">
        {/* A total that is only how far the server read is the page's end plus one; a
            larger one was counted, and is worth showing. */}
        {more && total <= to + 1 ? (
          <FormattedMessage
            defaultMessage="Showing {from}–{to}"
            description="Range label of the history pager while older entries follow and their number is not known"
            values={{ from, to }}
          />
        ) : (
          <FormattedMessage
            defaultMessage="Showing {from}–{to} of {total}"
            description="Range label of the history pager"
            values={{ from, to, total }}
          />
        )}
      </span>
      <div className="flex gap-2">
        <Button size="sm" variant="outline" disabled={!hasPrevious || paging} onClick={onNewer}>
          <FormattedMessage
            defaultMessage="Newer"
            description="Button paging towards more recent history"
          />
        </Button>
        <Button size="sm" variant="outline" disabled={!hasNext || paging} onClick={onOlder}>
          <FormattedMessage
            defaultMessage="Older"
            description="Button paging towards older history"
          />
        </Button>
      </div>
    </div>
  );
}

/**
 * One recorded change.
 *
 * The headline is the semantic operation (`rename_event`), because that is what someone
 * auditing the event actually did. The storage-level method and path are kept, in
 * smaller type, for the cases the headline cannot distinguish — two writes to different
 * fields of the same document share an op only rarely, but when they do the path is what
 * tells them apart.
 */
function ChangeCard({ entry, eventId, nameFor }: { entry: ChangeRecord; eventId?: string; nameFor?: (uid: string) => string | null }) {
  const { dateTime } = useTimeFormat();
  const when = new Date(entry.timestamp);
  const [blaming, setBlaming] = useState(false);

  return (
    <Card>
      <CardHeader className="gap-2">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            {/* What was written where, for whoever needs it, on hover — not a line of code
                under every title. */}
            <CardTitle className="text-base" title={`${entry.method}${entry.path ? ` ${entry.path}` : ""} · ${entry.target}`}>
              <OperationLabel entry={entry} />
            </CardTitle>
          </div>
          <div className="flex shrink-0 flex-col items-end gap-1">
            <SourceBadge source={entry.source} />
            <span className="text-xs text-muted-foreground">
              {dateTime(when)}
            </span>
          </div>
        </div>
      </CardHeader>

      <CardContent className="grid gap-3">
        <div className="flex items-center gap-2">
          {entry.actor ? (
            <>
              <UserLabel uid={entry.actor.uid} name={entry.actor.name ?? nameFor?.(entry.actor.uid) ?? null} />
              <ActingAs orgId={entry.acting_org} role={entry.acting_org_role} />
            </>
          ) : (
            <span className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="<app>Salg-O</app> itself"
                description="Attribution of a change the server made on nobody's behalf"
              />
            </span>
          )}
        </div>

        <ValueDiff entry={entry} />

        {/* Only where the page knows the event: the card is also rendered inside an
            act, where it is one of several and the question is about the act. */}
        {eventId ? (
          <div className="grid gap-2">
            <Button
              size="sm"
              variant="ghost"
              className="justify-self-start"
              onClick={() => setBlaming(!blaming)}
            >
              {blaming ? (
                <FormattedMessage
                  defaultMessage="Hide who set what"
                  description="Button collapsing the blame panel"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Who set what"
                  description="Button showing who last set each field of the changed document"
                />
              )}
            </Button>
            {blaming ? (
              <Boundary>
                <BlamePanel eventId={eventId} target={entry.target} />
              </Boundary>
            ) : null}
          </div>
        ) : null}
      </CardContent>
    </Card>
  );
}

/**
 * The operations this interface has words for, by the name the server records.
 *
 * Shared by the flat view and the grouped one, so an act named by its first change and a
 * change named on its own read identically. A name that is not here shows verbatim rather
 * than being guessed at — new write sites appear without this file being touched, and a
 * wrong friendly name is worse than a true unfriendly one.
 */
function knownOps(intl: ReturnType<typeof useIntl>): Record<string, string> {
  return {
    create_event: intl.formatMessage({
      defaultMessage: "Event created",
      description: "History entry: an event was created",
    }),
    delete_event: intl.formatMessage({
      defaultMessage: "Event deleted",
      description: "History entry: an event was deleted",
    }),
    assign_si_readout: intl.formatMessage({
      defaultMessage: "Card read given to a runner",
      description: "History entry: a card read was assigned to a runner, or taken off one",
    }),
    decide_si_readout: intl.formatMessage({
      defaultMessage: "Chose which read counts",
      description: "History entry: a read of a run was chosen, ignored or handed back to the round",
    }),
    set_event_settings: intl.formatMessage({
      defaultMessage: "Settings changed",
      description: "History entry: an event's settings were changed",
    }),
    set_event_password: intl.formatMessage({
      defaultMessage: "Results password changed",
      description: "History entry: the password that opens a public event's results was changed",
    }),
    rename_event: intl.formatMessage({
      defaultMessage: "Renamed",
      description: "History entry: an event was renamed",
    }),
    set_member: intl.formatMessage({
      defaultMessage: "Member role set",
      description: "History entry: a member was granted or changed a role",
    }),
    remove_member: intl.formatMessage({
      defaultMessage: "Member removed",
      description: "History entry: a member lost their role",
    }),
    set_org_grant: intl.formatMessage({
      defaultMessage: "Organisation granted access",
      description: "History entry: an organisation was given a role",
    }),
    remove_org_grant: intl.formatMessage({
      defaultMessage: "Organisation access withdrawn",
      description: "History entry: an organisation grant was removed",
    }),
    set_event_visibility: intl.formatMessage({
      defaultMessage: "Visibility changed",
      description: "History entry: an event was made public or private",
    }),
    set_event_plugin: intl.formatMessage({
      defaultMessage: "Functionality turned on or off",
      description: "History entry: a plugin was enabled or disabled for an event",
    }),
    plugin_write: intl.formatMessage({
      defaultMessage: "Document saved",
      description: "History entry: a plugin document was created or updated",
    }),
    plugin_delete: intl.formatMessage({
      defaultMessage: "Document deleted",
      description: "History entry: a plugin document was deleted",
    }),
    create_si_readout: intl.formatMessage({
      defaultMessage: "Card read in",
      description: "History entry: an SI card readout was synced up",
    }),
    delete_si_readout: intl.formatMessage({
      defaultMessage: "Card read deleted",
      description: "History entry: an SI card readout was removed",
    }),
    set_demo_keep: intl.formatMessage({
      defaultMessage: "Demo race in use — kept for another week",
      description: "History entry: a demo race was seen in use, so it is not deleted after a week",
    }),
    set_event_demo: intl.formatMessage({
      defaultMessage: "Demo switched on or off",
      description: "History entry: an event was made a demo, or stopped being one",
    }),
    set_event_demo_cards: intl.formatMessage({
      defaultMessage: "Demo cards set",
      description: "History entry: the SI cards a demo station invents reads for were set",
    }),
    set_event_info: intl.formatMessage({
      defaultMessage: "Race information changed",
      description: "History entry: venues, entry periods or other public information were changed",
    }),
    set_event_documents: intl.formatMessage({
      defaultMessage: "Documents changed",
      description: "History entry: documents were added to or removed from the race page",
    }),
    set_event_links: intl.formatMessage({
      defaultMessage: "Links changed",
      description: "History entry: the links on the race page were changed",
    }),
    set_event_organisers: intl.formatMessage({
      defaultMessage: "Organisers changed",
      description: "History entry: the clubs putting the race on were changed",
    }),
    set_event_preset: intl.formatMessage({
      defaultMessage: "Starting template recorded",
      description: "History entry: the template the race was created from was recorded",
    }),
    set_event_print_template: intl.formatMessage({
      defaultMessage: "Slip layout changed",
      description: "History entry: the race's own slip layout was changed",
    }),
    set_readout_routing: intl.formatMessage({
      defaultMessage: "Where card reads are taken changed",
      description: "History entry: which server takes the race's card reads was changed",
    }),
    event_join: intl.formatMessage({
      defaultMessage: "Race taken onto this machine",
      description: "History entry: a copy of the race was fetched onto a venue machine",
    }),
    event_access_from_cloud: intl.formatMessage({
      defaultMessage: "Members and access copied from the cloud",
      description: "History entry: the machine running the race took the cloud's members and club grants",
    }),
    venue_sign_in: intl.formatMessage({
      defaultMessage: "Helper signed in at the venue",
      description: "History entry: somebody signed in with the race's venue phrase",
    }),
    venue_person_role: intl.formatMessage({
      defaultMessage: "Role given to a venue helper",
      description: "History entry: a role was given to a name signed in with the venue phrase",
    }),
    venue_session_role: intl.formatMessage({
      defaultMessage: "Role given to one venue sign-in",
      description: "History entry: a role was given to one signed-in venue handle",
    }),
    venue_disabled: intl.formatMessage({
      defaultMessage: "Venue sign-in switched off",
      description: "History entry: signing in with the venue phrase was switched off",
    }),
    invite_to_event: intl.formatMessage({
      defaultMessage: "Invited",
      description: "History entry: somebody was invited to the race by email",
    }),
    revoke_event_invitation: intl.formatMessage({
      defaultMessage: "Invitation withdrawn",
      description: "History entry: an invitation to the race was withdrawn",
    }),
    import_event: intl.formatMessage({
      defaultMessage: "Race read in from a file",
      description: "History entry: the race was imported from an export file",
    }),
    import_document: intl.formatMessage({
      defaultMessage: "Read in from a file",
      description: "History entry: a record was restored from an export file",
    }),
    record_migration: intl.formatMessage({
      defaultMessage: "Race updated to a new version of its format",
      description: "History entry: the race's data was moved onto a newer version of its format",
    }),
    punch_si_readout: intl.formatMessage({
      defaultMessage: "Punch added to a card read",
      description: "History entry: a punch was added to a card read by hand",
    }),
    restore_si_readout: intl.formatMessage({
      defaultMessage: "Card read put back",
      description: "History entry: a card read was restored by an undo",
    }),
    restore_document: intl.formatMessage({
      defaultMessage: "Put back by an undo",
      description: "History entry: a record was restored by undoing an act",
    }),
    restore_delete: intl.formatMessage({
      defaultMessage: "Removed by an undo",
      description: "History entry: a record was removed by undoing the act that created it",
    }),
    master_sync: intl.formatMessage({
      defaultMessage: "Sent up from the machine running the race",
      description: "History entry: a change made on the venue machine arrived in the cloud",
    }),
    master_sync_delete: intl.formatMessage({
      defaultMessage: "Removal sent up from the machine running the race",
      description: "History entry: a deletion made on the venue machine arrived in the cloud",
    }),
    follow_apply: intl.formatMessage({
      defaultMessage: "Copied from the machine running the race",
      description: "History entry: a change copied onto this machine from the one running the race",
    }),
    follow_apply_delete: intl.formatMessage({
      defaultMessage: "Removal copied from the machine running the race",
      description: "History entry: a deletion copied onto this machine from the one running the race",
    }),
    seed_plugin: intl.formatMessage({
      defaultMessage: "Starting records created",
      description: "History entry: the records a new race starts with were created",
    }),
    seed_from_cloud: intl.formatMessage({
      defaultMessage: "Copied from the cloud",
      description: "History entry: the machine that took the race copied it from the cloud",
    }),
  };
}

/** One operation's name in words, if this interface has any for it. */
function opName(op: string, intl: ReturnType<typeof useIntl>): string | undefined {
  return knownOps(intl)[op];
}

/**
 * The operation, in words where we have them and verbatim where we do not.
 *
 * Ops are named by the server, and a plugin's writes all arrive as `plugin_write` — so
 * the fallback is the raw op rather than a guess, which stays honest as new write sites
 * appear without this file being touched.
 */
function OperationLabel({ entry }: { entry: ChangeRecord }) {
  const intl = useIntl();
  const known = knownOps(intl);

  if (entry.op && known[entry.op]) return <>{known[entry.op]}</>;
  // Unnamed here: "Change", with the code name on hover for whoever needs it.
  return (
    <span className="text-muted-foreground" title={entry.op ?? undefined}>
      <FormattedMessage
        defaultMessage="Change"
        description="History entry this interface has no name for"
      />
    </span>
  );
}

function SourceBadge({ source }: { source: ChangeSource }) {
  if (source.kind === "event") {
    return (
      <Badge variant="outline">
        <FormattedMessage
          defaultMessage="Event"
          description="History badge: the change touched the event document"
        />
      </Badge>
    );
  }
  if (source.kind === "readouts") {
    return (
      <Badge variant="secondary">
        <FormattedMessage
          defaultMessage="Readouts"
          description="History badge: the change touched SI card readouts"
        />
      </Badge>
    );
  }
  return (
    <Badge variant="secondary" title={source.plugin_id}>
      {source.collection}
    </Badge>
  );
}

/**
 * What the value was, and what it became.
 *
 * Short scalars are shown inline — most of the trail is a renamed event or a changed
 * role, and those read better on one line than in a code block. Anything larger goes
 * behind a disclosure, because a whole-document snapshot would otherwise bury the entry
 * it belongs to.
 */
function ValueDiff({ entry }: { entry: ChangeRecord }) {
  const before = entry.prev_value;
  const after = entry.new_value;

  if (before === undefined && after === undefined) return null;
  if (before === null && after === null) return null;

  const inline = isScalar(before) && isScalar(after);

  if (inline) {
    return (
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <ScalarValue
          value={before}
          absent={
            <FormattedMessage
              defaultMessage="(did not exist)"
              description="Shown where a change created something that was not there before"
            />
          }
        />
        <span aria-hidden className="text-muted-foreground">
          →
        </span>
        <ScalarValue
          value={after}
          absent={
            <FormattedMessage
              defaultMessage="(removed)"
              description="Shown where a change deleted a value"
            />
          }
        />
      </div>
    );
  }

  return (
    <details className="rounded-md border p-3">
      <summary className="cursor-pointer text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Before and after"
          description="Disclosure opening the full values of a change"
        />
      </summary>
      <div className="mt-3 grid gap-3 sm:grid-cols-2">
        <ValueBlock
          label={
            <FormattedMessage
              defaultMessage="Before"
              description="Label of the value a change overwrote"
            />
          }
          value={before}
        />
        <ValueBlock
          label={
            <FormattedMessage
              defaultMessage="After"
              description="Label of the value a change wrote"
            />
          }
          value={after}
        />
      </div>
    </details>
  );
}

function ValueBlock({ label, value }: { label: React.ReactNode; value: unknown }) {
  return (
    <div className="grid gap-1">
      <span className="text-xs font-medium text-muted-foreground">{label}</span>
      {value === null || value === undefined ? (
        <span className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Nothing"
            description="Placeholder where one side of a change has no value"
          />
        </span>
      ) : (
        <pre className="max-h-64 overflow-auto rounded bg-muted p-2 font-mono text-xs">
          {JSON.stringify(value, null, 2)}
        </pre>
      )}
    </div>
  );
}

function ScalarValue({ value, absent }: { value: unknown; absent: React.ReactNode }) {
  const intl = useIntl();
  if (value === null || value === undefined) {
    return <span className="text-muted-foreground">{absent}</span>;
  }
  if (typeof value === "string" && ISO_MOMENT.test(value)) {
    return <span>{intl.formatDate(new Date(value), { dateStyle: "medium", timeStyle: "medium" })}</span>;
  }
  if (typeof value === "boolean") {
    return (
      <span>
        {value
          ? intl.formatMessage({ defaultMessage: "yes", description: "History value: true" })
          : intl.formatMessage({ defaultMessage: "no", description: "History value: false" })}
      </span>
    );
  }
  return <span className={typeof value === "string" ? undefined : "font-mono"}>{String(value)}</span>;
}

/** A moment as the server writes one: `2026-12-06T15:36:41.367Z`. */
const ISO_MOMENT = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/;

/** Whether a value is small enough to read on one line. `null` counts: it is "absent". */
function isScalar(value: unknown): boolean {
  if (value === null || value === undefined) return true;
  if (typeof value === "object") return false;
  return String(value).length <= 60;
}
