import { useNow } from "@/lib/now";
import { CheckCircle2, Clock, CloudUpload, Inbox, XCircle } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { FormattedMessage, FormattedRelativeTime, useIntl } from "react-intl";
import { useQueryClient } from "@tanstack/react-query";

import type { EventSummary } from "@/api/events";
import { invalidateEventData } from "@/api/eventData";
import {
  type ChangeIntent,
  type IntentOp,
  type MasterRoute,
  type MasterState,
  flushUnsent,
  useDecideIntent,
  useEventMaster,
  useMyChangeActions,
  useMyChanges,
  machineLabel,
} from "@/api/master";
import { type Unsent, unsentOf, watchUnsent } from "@/api/outbox";
import { CorrectChange } from "@/components/CorrectChange";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Drawer,
  DrawerContent,
  DrawerDescription,
  DrawerHeader,
  DrawerTitle,
} from "@/components/ui/drawer";
import { cn } from "@/lib/utils";

/**
 * The person's own changes that have not simply gone in: on their way, refused, or waiting
 * for somebody to say which version is right.
 *
 * A change accepted into a queue looks exactly like one applied — the operator types a
 * competitor, the screen says nothing, and the row is not in the list because it does not
 * exist yet. So it is said out loud, on every screen of the event, for as long as anything
 * is on its way, and the list behind it is where each change can be followed, taken back,
 * sent again or put away. `docs/BORROWING_MASTER.md`, *What people see*.
 */
export function OutboxBanner({ event }: { event: EventSummary }) {
  const now = useNow();
  const queryClient = useQueryClient();
  const master = useEventMaster(event.id);
  const mine = useMyChanges(event.id);
  const unsent = useSyncExternalStore(watchUnsent, () => unsentOf(event.id), () => []);
  const [open, setOpen] = useState(false);

  // A reload with changes still in this browser: send them again, under the ids they have.
  useEffect(() => {
    if (unsentOf(event.id).length) void flushUnsent(event.id);
  }, [event.id]);

  const items = Array.isArray(mine.data) ? mine.data : [];
  const ids = new Set(items.map((i) => i.id));
  const notSent = unsent.filter((u) => !ids.has(u.id));
  const waiting = items.filter((i) => i.status === "pending");
  const refused = items.filter((i) => i.status === "rejected");
  const toSettle = items.filter((i) => i.status === "conflicted");

  // An applied change is refreshed into the screens once the copy they read has it — not on
  // the receipt alone, which can arrive before the push that carries it.
  const shown = useRef(new Set<string>());
  useEffect(() => {
    let moved = false;
    for (const intent of items) {
      if (!(intent.status === "applied" || intent.status === "merged")) continue;
      if (shown.current.has(intent.id) || !visibleHere(intent, master.data)) continue;
      shown.current.add(intent.id);
      moved = true;
    }
    if (moved) invalidateEventData(queryClient, event.id);
  });

  const outstanding = waiting.length + notSent.length;
  if (outstanding === 0 && refused.length === 0 && toSettle.length === 0) return null;

  const machine = master.data?.master ? machineLabel(master.data.master) : undefined;
  const oldest = [...waiting.map((i) => i.submitted_at), ...notSent.map((u) => u.saved_at)]
    .map((at) => Date.parse(at))
    .filter((t) => Number.isFinite(t))
    .sort()[0];

  return (
    <>
      <div
        className={cn(
          "flex flex-wrap items-center gap-x-3 gap-y-1 border-b px-4 py-2 text-sm lg:px-6",
          refused.length + toSettle.length > 0 ? "bg-destructive/10" : "bg-amber-500/10",
        )}
        role="status"
      >
        {outstanding > 0 ? (
          <span className="flex items-center gap-1.5">
            <Clock className="size-4" aria-hidden />
            {machine ? (
              <FormattedMessage
                id="outbox.mine.waiting"
                defaultMessage="{count, plural, one {# of your changes has not reached {machine} yet} other {# of your changes have not reached {machine} yet}}"
                description="How many of this person's changes are on their way to the machine running the race"
                values={{ count: outstanding, machine }}
              />
            ) : (
              <FormattedMessage
                id="outbox.mine.waiting.cloud"
                defaultMessage="{count, plural, one {# of your changes has not been taken yet} other {# of your changes have not been taken yet}}"
                description="How many of this person's changes no server has taken yet"
                values={{ count: outstanding }}
              />
            )}
            {oldest ? (
              <span className="text-muted-foreground">
                <FormattedMessage
                  defaultMessage="(oldest {when})"
                  description="How long the oldest queued change has waited"
                  values={{
                    when: (
                      <FormattedRelativeTime
                        value={(oldest - now) / 1000}
                        numeric="auto"
                        updateIntervalInSeconds={30}
                      />
                    ),
                  }}
                />
              </span>
            ) : null}
          </span>
        ) : null}
        {refused.length + toSettle.length > 0 ? (
          <span className="flex items-center gap-1.5 font-medium">
            <XCircle className="size-4" aria-hidden />
            <FormattedMessage
              id="outbox.mine.refused"
              defaultMessage="{count, plural, one {# was refused or needs a decision} other {# were refused or need a decision}}"
              description="How many of this person's changes were refused or conflicted"
              values={{ count: refused.length + toSettle.length }}
            />
          </span>
        ) : null}
        <Button size="sm" variant="outline" className="ml-auto h-7" onClick={() => setOpen(true)}>
          <Inbox className="size-4" aria-hidden />
          <FormattedMessage defaultMessage="My changes" description="Button opening the list of this person's changes" />
        </Button>
      </div>
      <MyChanges
        event={event}
        open={open}
        onOpenChange={setOpen}
        items={items}
        notSent={notSent}
        state={master.data}
      />
    </>
  );
}

/** Whether the copy this page reads already holds an applied change. */
function visibleHere(intent: ChangeIntent, state: MasterState | undefined): boolean {
  const at = intent.applied_position;
  if (!state?.master || state.is_master || !at) return true;
  return state.master.session_id === at.session_id && state.head_seq >= at.seq;
}

function MyChanges({
  event,
  open,
  onOpenChange,
  items,
  notSent,
  state,
}: {
  event: EventSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  items: ChangeIntent[];
  notSent: Unsent[];
  state: MasterState | undefined;
}) {
  const actions = useMyChangeActions(event.id);
  const decide = useDecideIntent();
  const route: MasterRoute | null = state?.master ? { ...state.master, here: state.is_master } : null;
  const error = actions.withdraw.error ?? actions.dismiss.error ?? actions.resend.error ?? decide.error;

  return (
    <Drawer open={open} onOpenChange={onOpenChange}>
      <DrawerContent side="right">
        <DrawerHeader>
          <DrawerTitle>
            <FormattedMessage defaultMessage="My changes" description="Title of the list of this person's changes" />
          </DrawerTitle>
          <DrawerDescription>
            <FormattedMessage
              defaultMessage="What you changed that has not simply gone in yet."
              description="Description of the list of this person's changes"
            />
          </DrawerDescription>
        </DrawerHeader>
        {error ? <RequestError error={error} /> : null}
        <ul className="grid gap-2">
          {notSent.map((u) => (
            <li key={u.id} className="grid gap-1 rounded-md border px-3 py-2">
              <ChangeLabel op={u.op} />
              <Badge variant="outline" className="justify-self-start gap-1">
                <CloudUpload className="size-3" aria-hidden />
                <FormattedMessage
                  defaultMessage="Not sent yet — trying again"
                  description="State of a change this browser holds and no server has taken"
                />
              </Badge>
            </li>
          ))}
          {items.map((intent) => (
            <li key={intent.id} className="grid gap-1.5 rounded-md border px-3 py-2">
              <ChangeLabel op={intent.op} />
              <ChangeState intent={intent} state={state} />
              {intent.error ? <RefusalText error={intent.error} items={items} /> : null}
              {intent.decision && intent.status !== "rejected" ? (
                <p className="text-xs text-muted-foreground">{intent.decision}</p>
              ) : null}
              <div className="flex flex-wrap gap-1.5">
                {intent.status === "pending" && !intent.collected_at ? (
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={actions.withdraw.isPending}
                    loading={actions.withdraw.isPending}
                    onClick={() => actions.withdraw.mutate(intent.id)}
                  >
                    <FormattedMessage defaultMessage="Take back" description="Withdraw a change that has not been collected" />
                  </Button>
                ) : null}
                {intent.status === "rejected" ? (
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={actions.resend.isPending}
                    loading={actions.resend.isPending}
                    onClick={() => actions.resend.mutate({ intent, master: route })}
                  >
                    <FormattedMessage defaultMessage="Send again" description="Resend a refused change as a new one" />
                  </Button>
                ) : null}
                {intent.status === "rejected" ? (
                  <CorrectChange
                    eventId={event.id}
                    intent={intent}
                    busy={actions.resend.isPending}
                    onSend={(op) => actions.resend.mutate({ intent, master: route, op })}
                  />
                ) : null}
                {intent.status === "conflicted" ? (
                  <>
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={decide.isPending}
                      onClick={() => decide.mutate({ eventId: event.id, intentId: intent.id, take: "theirs" })}
                    >
                      <FormattedMessage
                        defaultMessage="Keep what is there"
                        description="Settle a conflict by dropping this person's own edit"
                      />
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={decide.isPending}
                      onClick={() => decide.mutate({ eventId: event.id, intentId: intent.id, take: "mine" })}
                    >
                      <FormattedMessage defaultMessage="Use mine" description="Settle a conflict with this person's own edit" />
                    </Button>
                  </>
                ) : null}
                {intent.status !== "pending" && intent.status !== "conflicted" ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={actions.dismiss.isPending}
                    onClick={() => actions.dismiss.mutate(intent.id)}
                  >
                    <FormattedMessage defaultMessage="Put away" description="Dismiss an answered change from the list" />
                  </Button>
                ) : null}
              </div>
            </li>
          ))}
        </ul>
      </DrawerContent>
    </Drawer>
  );
}

/** What a change was, in a line: the entry's name where it has one. */
/** How the server words a refusal for a create that never happened — `change_queue::DEPENDS_ON_REFUSED`. */
const DEPENDS_ON_REFUSED = "depends on a refused change: ";

/**
 * Why a change was refused. One reason is the application's own and is said in the reader's
 * language, naming the earlier change when it is still on the list: an edit of an entry whose
 * creation was refused or taken back.
 */
function RefusalText({ error, items }: { error: string; items: ChangeIntent[] }) {
  if (!error.startsWith(DEPENDS_ON_REFUSED)) {
    return <p className="text-xs text-destructive">{error}</p>;
  }
  const earlier = items.find((i) => i.id === error.slice(DEPENDS_ON_REFUSED.length));
  return (
    <div className="grid gap-0.5 text-xs text-destructive">
      <FormattedMessage
        defaultMessage="It changes something an earlier change of yours was to create, and that one was refused or taken back. Send that one again first."
        description="Why a queued edit was refused: the create it depends on was refused or withdrawn"
      />
      {earlier ? (
        <span className="text-muted-foreground">
          <ChangeLabel op={earlier.op} />
        </span>
      ) : null}
    </div>
  );
}

function ChangeLabel({ op }: { op: IntentOp }) {
  if (op.kind === "job") {
    return <p className="text-sm font-medium">{op.request.label}</p>;
  }
  if (op.kind === "readout_sync") {
    return (
      <p className="text-sm font-medium">
        <FormattedMessage
          defaultMessage="{count, plural, one {A card read} other {# card reads}}"
          description="A queued change carrying card reads"
          id="outbox.readouts"
          values={{ count: op.readouts.length }}
        />
      </p>
    );
  }
  if (op.kind === "readout_delete") {
    return (
      <p className="text-sm font-medium">
        <FormattedMessage defaultMessage="A card read deleted" description="A queued change deleting a card read" />
      </p>
    );
  }
  if (op.kind === "readout_assign" || op.kind === "readout_decide" || op.kind === "readout_punch") {
    return (
      <p className="text-sm font-medium">
        {op.kind === "readout_assign" ? (
          <FormattedMessage defaultMessage="A card read given its runner" description="A queued change naming whose run a card read was" />
        ) : op.kind === "readout_decide" ? (
          <FormattedMessage defaultMessage="Whether a card read counts" description="A queued change deciding whether a card read is the one its result comes from" />
        ) : op.control === "START" ? (
          <FormattedMessage defaultMessage="A start time given by hand" description="A queued change giving a card read a start time by hand" />
        ) : (
          <FormattedMessage defaultMessage="A finish time given by hand" description="A queued change giving a card read a finish time by hand" />
        )}
      </p>
    );
  }
  const doc = "doc" in op ? (op.doc as Record<string, unknown> | null) : null;
  const name = typeof doc?.name === "string" && doc.name ? doc.name : "doc_id" in op ? op.doc_id : "";
  return (
    <p className="text-sm">
      <span className="font-medium">
        {op.kind === "plugin_create" ? (
          <FormattedMessage defaultMessage="Added" description="A change that creates a document" />
        ) : op.kind === "plugin_update" ? (
          <FormattedMessage defaultMessage="Changed" description="A change that edits a document" />
        ) : (
          <FormattedMessage defaultMessage="Removed" description="A change that deletes a document" />
        )}
      </span>{" "}
      {name}
      <span className="ml-1.5 text-xs text-muted-foreground">{op.collection}</span>
    </p>
  );
}

function ChangeState({ intent, state }: { intent: ChangeIntent; state: MasterState | undefined }) {
  const intl = useIntl();
  const machine = (state?.master ? machineLabel(state.master) : undefined) ?? intl.formatMessage({
    defaultMessage: "the machine running the race",
    description: "Stand-in for the name of the machine running the race",
  });
  switch (intent.status) {
    case "pending":
      return (
        <Badge variant="outline" className="justify-self-start gap-1">
          <Clock className="size-3" aria-hidden />
          {intent.collected_at ? (
            <FormattedMessage
              defaultMessage="{machine} has it"
              description="State of a change the machine running the race has collected"
              values={{ machine }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="Waiting for {machine}"
              description="State of a change not yet collected"
              values={{ machine }}
            />
          )}
        </Badge>
      );
    case "applied":
    case "merged":
      return (
        <Badge variant="outline" className="justify-self-start gap-1 border-emerald-500/50">
          <CheckCircle2 className="size-3" aria-hidden />
          {visibleHere(intent, state) ? (
            <FormattedMessage defaultMessage="In the race" description="State of an applied change" />
          ) : (
            <FormattedMessage
              defaultMessage="In the race, arriving here"
              description="State of an applied change this copy does not hold yet"
            />
          )}
        </Badge>
      );
    case "rejected":
      return (
        <Badge variant="destructive" className="justify-self-start">
          <FormattedMessage defaultMessage="Refused" description="State of a refused change" />
        </Badge>
      );
    case "conflicted":
      return (
        <Badge variant="destructive" className="justify-self-start">
          <FormattedMessage
            defaultMessage="Somebody changed the same thing"
            description="State of a conflicted change"
          />
        </Badge>
      );
    case "withdrawn":
      return (
        <Badge variant="secondary" className="justify-self-start">
          <FormattedMessage defaultMessage="Taken back" description="State of a withdrawn change" />
        </Badge>
      );
  }
}
