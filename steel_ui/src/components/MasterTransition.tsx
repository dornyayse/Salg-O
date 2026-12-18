import { CheckIcon, Loader2Icon } from "lucide-react";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useEventMaster } from "@/api/master";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";

/** Which way the race is moving. */
export type TransitionKind = "return" | "force" | "take";

/** Past this, the wait is worth explaining and the window may be closed — the work goes on. */
const LONG_MS = 45_000;

/**
 * A race changing hands, step by step, until it has.
 *
 * Handing a race back or taking one is not done when its request answers: the machine sends up
 * what it holds, or copies the race down, on its next pass, and the page heard about it on its
 * next poll — up to half a minute of a screen that did not change, which read as broken. So
 * this stays open, asks every second, and ticks off what has happened. It cannot be dismissed
 * until the move is done, because nothing may be changed meanwhile; after {@link LONG_MS} it
 * says the move is taking long, and may be closed while it finishes in the background.
 */
export function MasterTransition({
  eventId,
  kind,
  requested,
  error,
  onClose,
}: {
  eventId: string;
  kind: TransitionKind;
  /** Whether the request that starts it has been answered. */
  requested: boolean;
  /** Its refusal, if it was refused. */
  error: unknown;
  onClose: () => void;
}) {
  const intl = useIntl();
  const state = useEventMaster(eventId);
  const [startedAt] = useState(() => Date.now());
  const [now, setNow] = useState(() => Date.now());

  const master = state.data?.master ?? null;
  const done =
    requested &&
    (kind === "take" ? Boolean(master && master.phase === "borrowed") : master === null);

  useEffect(() => {
    if (done || error) return;
    const timer = window.setInterval(() => {
      setNow(Date.now());
      void state.refetch();
    }, 1000);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- refetch is stable; ask until done
  }, [done, error]);

  const long = !done && !error && now - startedAt > LONG_MS;
  const closable = done || Boolean(error) || long;

  const steps: { label: string; reached: boolean }[] =
    kind === "take"
      ? [
          { label: intl.formatMessage({ defaultMessage: "Asked for the race", description: "Race moving step: the claim was sent" }), reached: requested },
          {
            label: intl.formatMessage({ defaultMessage: "Copying the race to this machine", description: "Race moving step: the race is copied down" }),
            reached: requested && Boolean(master),
          },
          {
            label: intl.formatMessage({ defaultMessage: "Running on this machine", description: "Race moving step: this machine now runs the race" }),
            reached: done,
          },
        ]
      : kind === "force"
        ? [
            { label: intl.formatMessage({ defaultMessage: "Taken back", description: "Race moving step: the race was forced back to the cloud" }), reached: requested },
            {
              label: intl.formatMessage({ defaultMessage: "Everyone writes to the cloud again", description: "Race moving step: the cloud runs the race again" }),
              reached: done,
            },
          ]
        : [
            { label: intl.formatMessage({ defaultMessage: "Asked to hand it back", description: "Race moving step: the hand-back was requested" }), reached: requested },
            {
              label: intl.formatMessage({ defaultMessage: "Sending up what it holds", description: "Race moving step: the machine sends its changes up" }),
              reached: requested && (master === null || master.phase === "returning"),
            },
            {
              label: intl.formatMessage({ defaultMessage: "Everyone writes to the cloud again", description: "Race moving step: the cloud runs the race again" }),
              reached: done,
            },
          ];
  const current = steps.findIndex((step) => !step.reached);

  return (
    <Dialog open onOpenChange={(next) => !next && closable && onClose()}>
      <DialogContent
        className="sm:max-w-md"
        showCloseButton={closable}
        onInteractOutside={(e) => !closable && e.preventDefault()}
        onEscapeKeyDown={(e) => !closable && e.preventDefault()}
      >
        <DialogHeader>
          <DialogTitle>
            {kind === "take" ? (
              <FormattedMessage defaultMessage="Taking the race" description="Title while a machine takes a race" />
            ) : (
              <FormattedMessage defaultMessage="Giving the race back to the cloud" description="Title while a race goes back to the cloud" />
            )}
          </DialogTitle>
          <DialogDescription>
            <FormattedMessage
              defaultMessage="Nothing can be changed until this is done. It usually takes a few seconds."
              description="Under the title while a race changes hands"
            />
          </DialogDescription>
        </DialogHeader>
        <ol className="grid gap-2">
          {steps.map((step, index) => (
            <li key={step.label} className="flex items-center gap-2 text-sm">
              {step.reached ? (
                <CheckIcon className="size-4 text-emerald-600 dark:text-emerald-400" aria-hidden />
              ) : index === current && !error ? (
                <Loader2Icon className="size-4 animate-spin text-muted-foreground motion-reduce:animate-none" aria-hidden />
              ) : (
                <span className="size-4" aria-hidden />
              )}
              <span className={step.reached ? "" : "text-muted-foreground"}>{step.label}</span>
            </li>
          ))}
        </ol>
        {error ? <RequestError error={error} /> : null}
        {long ? (
          <p className="text-sm text-amber-700 dark:text-amber-400" role="status">
            <FormattedMessage
              defaultMessage="This is taking longer than usual — the machine may be offline or its connection slow. It carries on by itself; you can close this."
              description="When a race takes long to change hands"
            />
          </p>
        ) : null}
        {closable ? (
          <div className="flex justify-end">
            <Button type="button" onClick={onClose}>
              {done ? (
                <FormattedMessage defaultMessage="Done" description="Closes the race-moving window when it finished" />
              ) : (
                <FormattedMessage defaultMessage="Close" description="Closes the race-moving window" />
              )}
            </Button>
          </div>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}
