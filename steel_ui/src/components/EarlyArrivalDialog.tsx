import { AlarmClockIcon } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { answeredEarly, type EarlyArrival, useAdmitEarly, useEarlyArrival } from "@/api/startTicks";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { clockSeconds, clockText, secondsNow } from "@/formats/multiday/startClock";

/**
 * A runner whose card was held at the start before they were called (`api/startTicks`).
 *
 * The official decides, and the two answers are the two things that happen at a start:
 * **send them back** — nothing is written, and the card held again when they are called ticks
 * them as usual — or **let them in**, ticked off now, at their own time or a new one (stored as
 * the start check's minute, the way a late start is), with a comment if there is something to
 * say. Mounted on every screen of the event, because the reader at the start does not wait for
 * the Start check page to be open.
 */
export function EarlyArrivalDialog({ eventId }: { eventId: string }) {
  const arrival = useEarlyArrival(eventId);
  // Keyed, so a second early runner starts from a clean form rather than the first one's.
  return arrival ? <Decide key={`${arrival.competitorId}-${arrival.card}`} arrival={arrival} /> : null;
}

function Decide({ arrival }: { arrival: EarlyArrival }) {
  const intl = useIntl();
  const admit = useAdmitEarly(arrival.eventId);
  const switchId = useId();
  const commentId = useId();
  // Now, rounded up to the next whole minute: the earliest they could actually be sent off.
  const [suggested] = useState(() => clockText(Math.ceil(secondsNow() / 60) * 60));
  const [moving, setMoving] = useState(false);
  const [time, setTime] = useState(suggested);
  const [comment, setComment] = useState(arrival.comment);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const at = clockSeconds(time);
  const minute = at === null ? null : Math.round((at - arrival.zero) / 60);
  const valid = !moving || (minute !== null && minute >= 0);

  // The clock keeps going while somebody reads this; the line that says "now" should too.
  const [now, setNow] = useState(() => clockText(secondsNow()));
  useEffect(() => {
    const timer = window.setInterval(() => setNow(clockText(secondsNow())), 5000);
    return () => window.clearInterval(timer);
  }, []);

  const deny = () => {
    if (!busy) answeredEarly(arrival);
  };
  const letIn = async () => {
    if (!valid) return;
    setBusy(true);
    setError(null);
    try {
      await admit(arrival, { minute: moving ? minute : null, comment: comment.trim() });
      answeredEarly(arrival);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && deny()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <AlarmClockIcon className="size-5 text-amber-600" aria-hidden />
            {arrival.lane ? (
              <FormattedMessage
                defaultMessage="Another lane: {name}"
                description="Title of the dialog about a runner whose card was read at a start lane their class is not in"
                values={{ name: arrival.name }}
              />
            ) : (
              <FormattedMessage
                defaultMessage="Early: {name}"
                description="Title of the dialog about a runner at the start before being called"
                values={{ name: arrival.name }}
              />
            )}
          </DialogTitle>
          <DialogDescription>
            {arrival.lane ? (
              <FormattedMessage
                defaultMessage="Card {card}. {hasLane, select, yes {Their class is in the lane “{theirs}”} other {Their class is in no lane}}; this device serves “{served}”. {hasStart, select, yes {Starts at {start}; it is {now}.} other {}}"
                description="What the dialog knows about a runner read at a start lane that is not theirs"
                values={{
                  card: arrival.card,
                  hasLane: arrival.lane.theirs ? "yes" : "no",
                  theirs: arrival.lane.theirs,
                  served: arrival.lane.served,
                  hasStart: arrival.startsAt ? "yes" : "no",
                  start: arrival.startsAt,
                  now,
                }}
              />
            ) : (
              <FormattedMessage
                defaultMessage="Card {card}. Starts at {start}, called at {call}; it is {now}."
                description="What the early-arrival dialog knows about the runner"
                values={{ card: arrival.card, start: arrival.startsAt, call: arrival.calledAt, now }}
              />
            )}
          </DialogDescription>
        </DialogHeader>

        <div className="grid gap-3 rounded-md border p-3">
          <div className="flex items-center gap-2">
            <label htmlFor={switchId} className="cursor-pointer text-sm font-medium">
              <FormattedMessage
                defaultMessage="Give a new start time"
                description="Switch in the early-arrival dialog: let the runner in at another time"
              />
            </label>
            <Switch id={switchId} className="ml-auto" checked={moving} onCheckedChange={setMoving} />
          </div>
          {moving ? (
            <div className="flex flex-wrap items-center gap-2">
              <Input
                aria-label={intl.formatMessage({
                  defaultMessage: "New start time",
                  description: "Time input in the early-arrival dialog",
                })}
                inputMode="numeric"
                className="w-24 font-mono tabular-nums"
                value={time}
                onChange={(e) => setTime(e.currentTarget.value)}
              />
              {valid ? null : (
                <span className="text-sm text-destructive">
                  <FormattedMessage
                    defaultMessage="Not a time on or after the round's zero"
                    description="Error under the early-arrival dialog's time input"
                  />
                </span>
              )}
            </div>
          ) : null}
          <label htmlFor={commentId} className="text-sm font-medium">
            <FormattedMessage defaultMessage="Comment" description="Label of the comment in the early-arrival dialog" />
          </label>
          <textarea
            id={commentId}
            rows={2}
            value={comment}
            onChange={(e) => setComment(e.currentTarget.value)}
            className="w-full min-w-0 rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
          />
        </div>

        {error ? <RequestError error={error} /> : null}

        <DialogFooter className="gap-2 sm:justify-between">
          <Button variant="outline" disabled={busy} onClick={deny}>
            {arrival.lane ? (
              <FormattedMessage
                defaultMessage="Not here — change nothing"
                description="Button declining to tick off a runner read at a start lane that is not theirs"
              />
            ) : (
              <FormattedMessage
                defaultMessage="Send back — change nothing"
                description="Button refusing an early runner entry to the start"
              />
            )}
          </Button>
          <Button disabled={busy || !valid} onClick={() => void letIn()}>
            {moving ? (
              <FormattedMessage
                defaultMessage="Let in at the new time"
                description="Button letting an early runner in at a new start time"
              />
            ) : (
              arrival.lane ? (
                <FormattedMessage
                  defaultMessage="Tick as started"
                  description="Button ticking off a runner read at a start lane that is not theirs"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Let in"
                  description="Button letting an early runner in at their own start time"
                />
              )
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
