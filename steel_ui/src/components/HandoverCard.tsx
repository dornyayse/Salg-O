import { AlertTriangle, Send, Trash2 } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import type { EventSummary } from "@/api/events";
import {
  useDiscardHandover,
  useHandover,
  useSendHandover,
  type StrandedChange,
} from "@/api/handover";
import { machineLabel } from "@/api/master";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";

/**
 * What this machine wrote that nobody else ever received.
 *
 * Only ever appears on a machine that was running the event and has been taken off it —
 * everywhere else the local server either has nothing stranded or is not there at all,
 * and the card renders nothing.
 *
 * It is deliberately prominent and deliberately unticked. These changes are somebody's
 * work, and the machine cannot decide for them: the race has moved on and the version now
 * in charge may be better, may be worse, may be the same competitor entered again by
 * hand. So it shows both and asks.
 */
export function HandoverCard({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const handover = useHandover(event.id);
  const send = useSendHandover();
  const discard = useDiscardHandover();
  const [chosen, setChosen] = useState<Set<number>>(new Set());

  const offer = handover.data;
  if (!offer || offer.items.length === 0) return null;

  const toggle = (seq: number) =>
    setChosen((was) => {
      const next = new Set(was);
      if (next.has(seq)) next.delete(seq);
      else next.add(seq);
      return next;
    });

  const all = () =>
    setChosen((was) =>
      was.size === offer.items.length ? new Set() : new Set(offer.items.map((i) => i.seq)),
    );

  const giveUp = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Give up on these changes?",
        description: "Title of the discard-stranded-changes confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "They stay in this machine's history, but it will stop offering to send them and nobody else will ever receive them.",
        description: "Body of the discard-stranded-changes confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Give up on them",
        description: "Discard stranded changes button",
      }),
      destructive: true,
    });
    if (ok) discard.mutate(event.id);
  };

  return (
    <Card className="border-amber-500/50">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <AlertTriangle className="size-4" aria-hidden />
          <FormattedMessage
            id="handover.heading"
            defaultMessage="{count, plural, one {# change only this machine has} other {# changes only this machine has}}"
            description="Heading of the stranded-changes card"
            values={{ count: offer.items.length }}
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="This machine was running the event and was taken off it before these reached anywhere else. Nothing sends them on its own — pick what should go to the machine running the event now."
            description="Explains what the stranded-changes card is"
          />
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-3">
        {offer.now_running ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="They would go to {machine}."
              description="Names the machine stranded changes would be sent to"
              values={{ machine: <span className="font-medium">{machineLabel(offer.now_running)}</span> }}
            />
          </p>
        ) : (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Nobody is running the event, so they would go to the cloud."
              description="Says where stranded changes go when there is no master"
            />
          </p>
        )}

        {/* Without this, an empty "what it would replace" column reads as "nothing is
            there" when it actually means "could not ask". */}
        {!offer.destination_reachable ? (
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="That machine could not be reached, so what it already holds is not shown below."
              description="Warning that the destination could not be queried"
            />
          </p>
        ) : null}

        <div className="grid gap-1.5">
          {offer.items.map((item) => (
            <StrandedRow
              key={item.seq}
              item={item}
              picked={chosen.has(item.seq)}
              onToggle={() => toggle(item.seq)}
            />
          ))}
        </div>

        {offer.truncated ? (
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Only the first changes are shown. Send these and the rest will appear."
              description="Shown when the stranded list was capped"
            />
          </p>
        ) : null}

        <div className="flex flex-wrap items-center gap-2 border-t pt-3">
          <Button variant="outline" size="sm" onClick={all}>
            {chosen.size === offer.items.length ? (
              <FormattedMessage defaultMessage="Clear all" description="Untick every stranded change" />
            ) : (
              <FormattedMessage defaultMessage="Pick all" description="Tick every stranded change" />
            )}
          </Button>
          <Button
            size="sm"
            disabled={chosen.size === 0 || send.isPending}
            loading={send.isPending}
            onClick={() => send.mutate({ eventId: event.id, seqs: [...chosen] })}
          >
            <Send className="size-4" aria-hidden />
            <FormattedMessage
              id="handover.send"
              defaultMessage="Send {count, plural, one {# change} other {# changes}}"
              description="Send the selected stranded changes"
              values={{ count: chosen.size }}
            />
          </Button>
          <Button variant="ghost" size="sm" onClick={giveUp} disabled={discard.isPending} loading={discard.isPending}>
            <Trash2 className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Give up on them" description="Discard stranded changes" />
          </Button>
        </div>

        {send.data ? (
          <p className="text-sm">
            <FormattedMessage
              id="handover.sent"
              defaultMessage="{sent, plural, one {# change sent} other {# changes sent}}{failed, plural, =0 {} one {, # could not be} other {, # could not be}}."
              description="Result of sending stranded changes"
              values={{ sent: send.data.sent, failed: send.data.failed }}
            />
          </p>
        ) : null}
        {send.isError ? <RequestError error={send.error} /> : null}
        {discard.isError ? <RequestError error={discard.error} /> : null}
      </CardContent>
    </Card>
  );
}

/** One stranded change, with what it would replace. */
function StrandedRow({
  item,
  picked,
  onToggle,
}: {
  item: StrandedChange;
  picked: boolean;
  onToggle: () => void;
}) {
  return (
    <label
      className={cn(
        "flex cursor-pointer flex-wrap items-center gap-2 rounded-md border px-3 py-2 text-sm",
        picked && "border-primary bg-primary/5",
      )}
    >
      <input type="checkbox" className="cursor-pointer" checked={picked} onChange={onToggle} />
      <span className="font-mono text-xs text-muted-foreground">{item.collection ?? item.kind}</span>
      <span className="font-medium">{describe(item)}</span>
      {item.kind === "delete" ? (
        <Badge variant="destructive">
          <FormattedMessage defaultMessage="deletion" description="A stranded change that deletes" />
        </Badge>
      ) : null}
      {/* The one thing worth reading before ticking: sending this does not add to what is
          there, it replaces it. */}
      {item.would_overwrite ? (
        <Badge variant="outline" className="border-amber-500/60">
          <FormattedMessage
            defaultMessage="would replace a different version"
            description="Warns that sending this change overwrites a differing document"
          />
        </Badge>
      ) : null}
    </label>
  );
}

/** A stranded change in a few words: the document's own name where it has one. */
function describe(item: StrandedChange): string {
  const doc = item.mine as Record<string, unknown> | undefined;
  const named = doc && typeof doc.name === "string" ? doc.name : null;
  return named ?? item.doc_id ?? String(item.seq);
}
