import { useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { BracesIcon, CopyIcon, EllipsisVerticalIcon, InfoIcon, Undo2Icon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { CHANGES_SUFFIX, useRevertOperation, type ChangePage, type ChangeRecord, type OperationRecord } from "@/api/changes";
import { apis, forView } from "@/api/client";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/menu";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { documentName, fieldChanges, isObject, kindOf, shortValue, type Vocabulary } from "@/lib/historyDiff";

/**
 * **One act, all of it** — behind two buttons on a row of the changes page. "JSON" is the act
 * as the server keeps it, every change in full, for whoever wants the raw record; "Details" is
 * everything about it that can be put in words: who, from what, where it was made and how it
 * travelled, and each change field by field with nothing cut short.
 *
 * A third, "Undo", is the history's revert (`POST operations/{id}/revert`): all of the act or
 * none, refused when anything it touched has moved since, and itself recorded — so it shows up
 * on top as an act of its own, which can be undone in turn. A refusal opens with its reason.
 *
 * The history list carries a sample of a large act's changes, so both ask for the whole of it
 * when opened (`changes?operation=`). A change recorded before acts had ids has no act to ask
 * for and is shown as the list has it — a single change, complete.
 */

/**
 * Every change of one act — the server pages by 200. Asked within the act's own window
 * (`since`/`until`, its first and last change), so the server reads that stretch of the
 * history rather than all of it.
 */
async function allChangesOf(eventId: string, operation: OperationRecord): Promise<ChangeRecord[]> {
  const entries: ChangeRecord[] = [];
  for (let offset = 0; ; offset += 200) {
    const { data } = await apis.online.get<ChangePage>(`/api/events/${eventId}/${CHANGES_SUFFIX}`, {
      params: { operation: operation.id, since: operation.started_at, until: operation.ended_at, limit: 200, offset },
      ...forView("change-details"),
    });
    entries.push(...data.entries);
    const more = data.more ?? entries.length < data.total;
    if (!data.entries.length || !more) return entries;
  }
}

function useWholeAct(eventId: string, operation: OperationRecord, open: boolean) {
  const own = !operation.id.startsWith("change:");
  return useQuery({
    queryKey: ["event-operations", "online", eventId, "whole", operation.id],
    queryFn: () => allChangesOf(eventId, operation),
    enabled: open && own && (operation.truncated || operation.entries.length < operation.changes),
    staleTime: Infinity,
  });
}

/** What the page has already worked out about the act, so the dialog says it the same way. */
export interface ActWords {
  title: string;
  who: string;
  device: string | null;
  /** Where it was made and how it travelled, in a sentence. */
  where: string;
  words: Vocabulary;
  recordName: (collection: string) => string;
}

export function ChangeButtons({ eventId, operation, act }: { eventId: string; operation: OperationRecord; act: ActWords }) {
  const intl = useIntl();
  const [open, setOpen] = useState<"json" | "details" | "refused" | null>(null);
  const confirm = useConfirm();
  const revert = useRevertOperation();
  // A change recorded before acts had ids has no act to undo.
  const undoable = !operation.id.startsWith("change:");
  const undo = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        { defaultMessage: "Undo “{what}”?", description: "Title of the undo-operation confirmation" },
        { what: act.title },
      ),
      description: intl.formatMessage(
        {
          id: "changes.undo-body",
          defaultMessage:
            "{count, plural, one {Its one change is reversed} other {All # of its changes are reversed}}, and the undo is itself recorded, so it can be undone in turn. If anything it touched has been edited since, nothing is changed and you are told what moved.",
          description: "Body of the undo-operation confirmation",
        },
        { count: operation.changes },
      ),
      confirmLabel: intl.formatMessage({ defaultMessage: "Undo", description: "Button undoing an act in the history" }),
      destructive: true,
    });
    const label = intl.formatMessage({ defaultMessage: "Undo: {what}", description: "History: the label an undo is recorded under, naming what it undid" }, { what: act.title });
    const within = operation.id.startsWith("change:") ? undefined : { since: operation.started_at, until: operation.ended_at };
    if (ok) revert.mutate({ eventId, operationId: operation.id, label, within }, { onError: () => setOpen("refused") });
  };
  const whole = useWholeAct(eventId, operation, open === "json" || open === "details");
  const entries = whole.data ?? operation.entries;
  const small = "h-6 px-1.5 text-[11px] text-muted-foreground hover:text-foreground";
  return (
    <>
      {/* On a phone the three are one "⋯": the row's text needs the width more than they do. */}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="size-8 shrink-0 p-0 text-muted-foreground sm:hidden"
            aria-label={intl.formatMessage({ defaultMessage: "What to do with this change", description: "History: the menu of one change on a phone" })}
          >
            <EllipsisVerticalIcon className="size-4" aria-hidden />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent>
          <DropdownMenuItem onSelect={() => setOpen("details")}>
            <InfoIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Details" description="History: button opening a change's details" />
          </DropdownMenuItem>
          {undoable ? (
            <DropdownMenuItem onSelect={() => void undo()} disabled={revert.isPending}>
              <Undo2Icon className="size-4" aria-hidden />
              <FormattedMessage defaultMessage="Undo" description="Button undoing an act in the history" />
            </DropdownMenuItem>
          ) : null}
          <DropdownMenuItem onSelect={() => setOpen("json")}>
            <BracesIcon className="size-4" aria-hidden />
            JSON
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <div className="hidden shrink-0 gap-0.5 sm:flex">
        <Button type="button" variant="ghost" size="sm" className={small} onClick={() => setOpen("details")}
          title={intl.formatMessage({ defaultMessage: "Everything about this change, in words", description: "History: tooltip of the button opening a change's details" })}>
          <InfoIcon className="size-3" aria-hidden />
          <span className="hidden md:inline">
            <FormattedMessage defaultMessage="Details" description="History: button opening a change's details" />
          </span>
        </Button>
        {undoable ? (
          <Button type="button" variant="ghost" size="sm" className={small} onClick={undo} disabled={revert.isPending} loading={revert.isPending}
            title={intl.formatMessage({ defaultMessage: "Undo this act, all of it", description: "History: tooltip of the button undoing an act" })}>
            <Undo2Icon className="size-3" aria-hidden />
            <span className="hidden md:inline">
              <FormattedMessage defaultMessage="Undo" description="Button undoing an act in the history" />
            </span>
          </Button>
        ) : null}
        <Button type="button" variant="ghost" size="sm" className={small} onClick={() => setOpen("json")}
          title={intl.formatMessage({ defaultMessage: "This change as it is stored", description: "History: tooltip of the button opening a change's raw record" })}>
          <BracesIcon className="size-3" aria-hidden />
          <span className="hidden md:inline">JSON</span>
        </Button>
      </div>
      <Dialog open={open !== null} onOpenChange={(on) => !on && setOpen(null)}>
        <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-3xl">
          <DialogHeader>
            <DialogTitle className="pr-6">{act.title}</DialogTitle>
            <DialogDescription className="font-mono text-xs">{operation.id}</DialogDescription>
          </DialogHeader>
          {whole.isFetching ? (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage defaultMessage="Loading every change of this act…" description="History: a change's dialog is fetching the whole act" />
            </p>
          ) : null}
          {whole.isError ? (
            <p className="text-sm text-destructive">
              <FormattedMessage
                defaultMessage="Only part of this act could be loaded; what the list had is shown."
                description="History: a change's dialog could not fetch every change of a large act"
              />
            </p>
          ) : null}
          {open === "refused" ? (
            <div className="grid gap-2 text-sm">
              <p>
                <FormattedMessage defaultMessage="Nothing was undone." description="History: the undo was refused; first line of its dialog" />
              </p>
              {movedOn(revert.error) ? (
                <p role="alert" className="text-destructive">
                  <FormattedMessage
                    id="hMoved1"
                    defaultMessage="{count, plural, one {# record it changed has been edited since} other {# records it changed have been edited since}}, so undoing it would take those edits with it."
                    description="History: why an undo was refused — documents the act touched were changed afterwards"
                    values={{ count: movedOn(revert.error) }}
                  />
                </p>
              ) : (
                <RequestError error={revert.error} />
              )}
            </div>
          ) : null}
          {open === "json" ? <RawAct operation={{ ...operation, entries, truncated: !whole.data && operation.truncated }} /> : null}
          {open === "details" ? <ActDetails operation={operation} entries={entries} act={act} /> : null}
        </DialogContent>
      </Dialog>
    </>
  );
}

function RawAct({ operation }: { operation: OperationRecord }) {
  const text = JSON.stringify(operation, null, 2);
  const [copied, setCopied] = useState(false);
  return (
    <div className="grid gap-2">
      <div className="flex justify-end">
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={async () => {
            try {
              await navigator.clipboard?.writeText(text);
              setCopied(true);
              setTimeout(() => setCopied(false), 1500);
            } catch {
              // No clipboard on this surface: the text below is selectable.
            }
          }}
        >
          <CopyIcon className="size-3.5" aria-hidden />
          {copied ? (
            <FormattedMessage defaultMessage="Copied" description="History: an id was copied to the clipboard" />
          ) : (
            <FormattedMessage defaultMessage="Copy" description="History: button copying a change's raw record" />
          )}
        </Button>
      </div>
      <pre className="max-h-[65vh] overflow-auto rounded-md border bg-muted/40 p-3 font-mono text-[11px] leading-snug whitespace-pre select-text">{text}</pre>
    </div>
  );
}

/** One fact about the act, as a line of a definition list; absent facts are left out. */
function Fact({ label, children }: { label: ReactNode; children: ReactNode }) {
  if (children === null || children === undefined || children === "") return null;
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </>
  );
}

function ActDetails({ operation, entries, act }: { operation: OperationRecord; entries: ChangeRecord[]; act: ActWords }) {
  const intl = useIntl();
  const when = (at: string | null | undefined) =>
    at ? new Date(at).toLocaleString(intl.locale, { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" }) : null;
  const mark = operation.synced;
  const kindWord = (entry: ChangeRecord) => {
    const kind = kindOf(entry);
    return kind === "created"
      ? intl.formatMessage({ defaultMessage: "added", description: "History details: a change made a record" })
      : kind === "deleted"
        ? intl.formatMessage({ defaultMessage: "removed", description: "History details: a change removed a record" })
        : intl.formatMessage({ defaultMessage: "changed", description: "History details: a change altered a record" });
  };
  const sourceName = (entry: ChangeRecord) =>
    entry.source.kind === "plugin"
      ? act.recordName(entry.source.collection)
      : entry.source.kind === "readouts"
        ? intl.formatMessage({ defaultMessage: "Card read", description: "History: one card read, in a list of synced records" })
        : intl.formatMessage({ defaultMessage: "Event", description: "History: the event document, in a list of synced records" });
  return (
    <div className="grid gap-5 text-sm">
      <dl className="grid grid-cols-[minmax(7rem,auto)_1fr] gap-x-4 gap-y-1.5">
        <Fact label={<FormattedMessage defaultMessage="Label" description="History details: the name the act was given" />}>{operation.label}</Fact>
        <Fact label={<FormattedMessage defaultMessage="Who" description="History details: who made the change" />}>
          {act.who}
          {operation.actor?.uid ? <span className="ml-2 font-mono text-xs text-muted-foreground">{operation.actor.uid}</span> : null}
        </Fact>
        <Fact label={<FormattedMessage defaultMessage="Device" description="History details: what the change was made from" />}>
          {act.device ?? operation.device}
          {act.device && operation.device ? <span className="ml-2 font-mono text-xs text-muted-foreground">{operation.device}</span> : null}
        </Fact>
        <Fact label={<FormattedMessage defaultMessage="Where" description="History details: where the change was made and how it travelled" />}>{act.where}</Fact>
        <Fact label={<FormattedMessage defaultMessage="Made" description="History details: when the change was made, where it was made" />}>{when(mark?.at ?? operation.started_at)}</Fact>
        <Fact label={<FormattedMessage defaultMessage="Asked for online" description="History details: when a change queued online was submitted" />}>{when(mark?.submitted)}</Fact>
        <Fact label={<FormattedMessage defaultMessage="Collected by the machine" description="History details: when the machine running the race took the queued change down" />}>{when(mark?.collected)}</Fact>
        <Fact label={<FormattedMessage defaultMessage="Recorded online" description="History details: when the online copy recorded the change" />}>{when(operation.ended_at)}</Fact>
        <Fact label={<FormattedMessage defaultMessage="Sent up by" description="History details: the machine that pushed the change to the online copy" />}>{mark?.from}</Fact>
        <Fact label={<FormattedMessage defaultMessage="Push" description="History details: the id of the push that carried the change" />}>
          {mark?.push ? <span className="font-mono text-xs">{mark.push}</span> : null}
        </Fact>
        <Fact label={<FormattedMessage defaultMessage="Queued change" description="History details: the id of the queued change it was carried out from" />}>
          {mark?.intent ? <span className="font-mono text-xs">{mark.intent}</span> : null}
        </Fact>
        <Fact label={<FormattedMessage defaultMessage="Undid" description="History details: the id of the act an undo undid" />}>
          {entries.find((entry) => entry.reverted_operation)?.reverted_operation ? (
            <span className="font-mono text-xs">{entries.find((entry) => entry.reverted_operation)!.reverted_operation}</span>
          ) : null}
        </Fact>
        <Fact label={<FormattedMessage defaultMessage="Changes" description="History details: how many changes the act made" />}>{operation.changes}</Fact>
      </dl>
      {entries.map((entry) => {
        const doc = entry.new_value ?? entry.prev_value;
        const name = documentName(doc);
        const fields = fieldChanges(entry.prev_value ?? undefined, entry.new_value ?? undefined, entry.path ? [entry.path.replace(/^\$\.?/, "")] : []);
        return (
          <section key={entry.change_key} className="grid gap-2 border-t pt-3">
            <h3 className="font-medium">
              {sourceName(entry)} · {kindWord(entry)}
              {name ? `: ${name}` : ""}
            </h3>
            <p className="font-mono text-[11px] break-all text-muted-foreground">
              {[entry.target, entry.op ?? entry.method, entry.path, when(entry.timestamp)].filter(Boolean).join(" · ")}
            </p>
            {fields.length ? (
              <table className="w-full text-xs">
                <thead className="text-left text-muted-foreground">
                  <tr>
                    <th className="py-1 pr-3 font-normal">
                      <FormattedMessage defaultMessage="Field" description="History details: column of the changed field" />
                    </th>
                    <th className="py-1 pr-3 font-normal">
                      <FormattedMessage defaultMessage="Before" description="History details: column of the value before the change" />
                    </th>
                    <th className="py-1 font-normal">
                      <FormattedMessage defaultMessage="After" description="History details: column of the value after the change" />
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {fields.map((field) => (
                    <tr key={field.path.join(".")} className="border-t border-border/50 align-top">
                      <td className="py-1 pr-3">{field.path.map((key) => act.words.field(key) ?? key).join(" › ") || "—"}</td>
                      <td className="py-1 pr-3 break-words whitespace-pre-line text-muted-foreground">
                        {field.secret ? "••••" : field.moved ? "" : full(field.from, act.words)}
                      </td>
                      <td className="py-1 break-words whitespace-pre-line">
                        {field.secret
                          ? "••••"
                          : field.moved
                            ? act.words.reordered
                            : full(field.to, act.words)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="text-xs text-muted-foreground">
                <FormattedMessage defaultMessage="Nothing readable changed." description="History details: a change with no field that differs" />
              </p>
            )}
          </section>
        );
      })}
    </div>
  );
}

/**
 * A value in full: words where it is a word, a line per item where it is a list of records —
 * a card's punches, one per line — and JSON for anything else structured. Never cut short.
 */
function full(value: unknown, words: Vocabulary): string {
  if (value === undefined || value === null || value === "") return "—";
  if (Array.isArray(value) && value.some((item) => typeof item === "object" && item !== null))
    return value.map((item) => (isObject(item) ? inline(item, words) : full(item, words))).join("\n");
  if (isObject(value)) return isNamedValue(value) ? String(value.name) : inline(value, words);
  if (typeof value === "string") return words.id(value) ?? words.word(value) ?? value;
  return shortValue(value, words);
}

/** A record on one line: "Kód: 31 · Idő: 36120". */
function inline(record: Record<string, unknown>, words: Vocabulary): string {
  return Object.entries(record)
    .filter(([, v]) => v !== undefined && v !== null && v !== "")
    .map(([key, v]) => `${words.field(key) ?? key}: ${typeof v === "object" ? JSON.stringify(v) : key === "timestamp" ? clockOf(v) : full(v, words)}`)
    .join(" · ");
}

function isNamedValue(value: Record<string, unknown>): value is { name: string } {
  return typeof value.name === "string" && "id" in value;
}

/** A punch's time — seconds since midnight, as the station keeps it — as a clock reads it. */
function clockOf(value: unknown): string {
  if (typeof value !== "number" || value < 0 || value >= 7 * 86400) return String(value);
  const seconds = Math.floor(value) % 86400;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(seconds / 3600))}:${pad(Math.floor((seconds % 3600) / 60))}:${pad(seconds % 60)}`;
}

/** How many records an undo was refused over (409 `moved_on`), or 0 for any other refusal. */
function movedOn(error: unknown): number {
  const data = (error as { response?: { status?: number; data?: { moved_on?: unknown } } } | null)?.response;
  return data?.status === 409 && Array.isArray(data.data?.moved_on) ? data.data.moved_on.length : 0;
}
