import { onAMachine } from "@/lib/environment";
import { RadioIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { FormattedMessage } from "react-intl";

import { canManage, useSetReadoutRouting } from "@/api/events";
import {
  holdCardReads,
  releaseCardReads,
  setRoundRequired,
  useCardReadsHeld,
} from "@/api/readoutGate";
import { useBrowserStation } from "@/api/browserStation";
import { useStationMode } from "@/api/stationMode";
import { useStationStatus } from "@/api/station";
import { useReadoutRounds } from "@/components/ReadoutRouting";
import { useFormatTranslators } from "@/formats/catalog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

/**
 * Asks which round a card belongs to, at the moment one is read and nothing has been
 * chosen.
 *
 * The failure this exists for is quiet. A format with several rounds stamps every card
 * with the round the desk selected; with none selected the server has nothing to stamp
 * with and files the read under no round at all. Nothing refuses it and nothing says so —
 * it turns up later as a competitor missing from one result list and present in none.
 *
 * The bar already carries a picker for this (`ReadoutRouting`), and it was not enough: it
 * is a control somebody has to think to use, on a screen they are not looking at, before
 * the first card of a round they have just started. So this asks instead, once, at the one
 * moment the question is certainly on somebody's mind — a card has just been read — and
 * holds that read until it is answered.
 *
 * # Why it cannot be dismissed
 *
 * There is no third option. A card read into no round is the thing being prevented, so
 * "later" would mean carrying on producing exactly the reads this is here to stop.
 * Choosing a round is the way out, and the reads waiting behind it go through the instant
 * one is chosen.
 *
 * # Somebody who cannot answer
 *
 * A helper with no role to manage the event still gets the block, and is told who to ask
 * rather than being offered buttons the server would refuse. That is deliberate: their
 * reads are exactly as mis-filed as anyone else's, and the reads are held rather than
 * lost, so the cost of waiting is a question asked across the tent.
 */
export function ChooseRoundOnCardRead({ eventId }: { eventId: string }) {
  const { event, format, stages, choosable } = useReadoutRounds(eventId);
  const setRouting = useSetReadoutRouting();
  const t = useFormatTranslators();
  const held = useCardReadsHeld(eventId);

  // The day on this device, as a round's own date is written: read once.
  const [today] = useState(() => {
    const now = new Date();
    return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  });
  const app = onAMachine();
  const machine = useStationStatus(Boolean(app));
  const browser = useBrowserStation();

  // Either station, the same as the pill in the bar reads: the one plugged into the
  // machine serving this page, or the one plugged into the computer looking at it.
  const events = machine.data?.connected
    ? (machine.data.events ?? [])
    : browser.events;
  const lastCard = [...events]
    .reverse()
    .find(
      (entry) =>
        ("event" in entry ? entry.event.type : entry.type) === "card_inserted",
    );
  const lastCardAt = lastCard?.at ?? null;

  // The event's own answer, not this component's: a round chosen in the bar, on another
  // tab, or on the machine at the finish, all release it the same way.
  const chosen = Boolean(event.active_stage);
  // A closed finish is a deliberate "no cards now" rather than an unanswered question,
  // and the server refuses those reads outright — so there is nothing here to hold.
  const accepting = event.accepting_readouts !== false;
  // A card at the start is not a read to file, so there is nothing to ask about.
  const mode = useStationMode();
  const shouldAsk = choosable && accepting && !chosen && mode === "readout";

  // What every path that sends a read consults. This is the half that catches the reads
  // nothing here can see coming: an invented station's, or a batch synced up from the
  // finish, neither of which announces itself as a card at a reader.
  useEffect(() => {
    setRoundRequired(eventId, shouldAsk);
    return () => setRoundRequired(eventId, false);
  }, [eventId, shouldAsk]);

  // And this is the half that catches a *real* card, held to a real station. That read is
  // recorded by the machine rather than by this page, so there is nothing to hold — but
  // the question is exactly as urgent, and asking it now is what stops the second card
  // and every card after it from being filed nowhere.
  //
  // Only a *new* card starts it: without the guard, a card read while the question was
  // already answered would re-open it every time the status poll came back.
  const seen = useRef<string | null>(null);
  useEffect(() => {
    if (!lastCardAt || seen.current === lastCardAt) return;
    seen.current = lastCardAt;
    if (shouldAsk) holdCardReads(eventId);
  }, [lastCardAt, shouldAsk, eventId]);

  // Whatever chose the round, the held reads go through.
  useEffect(() => {
    if (chosen || !accepting || !choosable) releaseCardReads(eventId);
  }, [chosen, accepting, choosable, eventId]);

  if (!held || !format) return null;

  const manages = canManage(event.role);

  return (
    <Dialog open>
      <DialogContent
        // No dismissal: see the note above. The escape is choosing a round.
        onEscapeKeyDown={(e) => e.preventDefault()}
        onInteractOutside={(e) => e.preventDefault()}
        onPointerDownOutside={(e) => e.preventDefault()}
        showCloseButton={false}
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <RadioIcon className="size-5 text-emerald-500" />
            <FormattedMessage
              defaultMessage="Which round is this?"
              description="Heading of the dialog asking for a round after a card was read"
            />
          </DialogTitle>
        </DialogHeader>

        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="A card was read and no round is chosen yet. It is held until you say which round it belongs to."
            description="Explanation in the dialog asking for a round after a card was read"
          />
        </p>

        {manages ? (
          <>
            <div className="grid gap-1">
              {stages.map((stage) => (
                <Button
                  key={stage.id}
                  // Today's round stands out: on the day it is nearly always the answer.
                  variant={stage.date === today ? "default" : "outline"}
                  className="justify-between"
                  disabled={setRouting.isPending}
                  loading={setRouting.isPending}
                  onClick={() =>
                    setRouting.mutate({
                      id: eventId,
                      activeStage: stage.id,
                      acceptingReadouts: true,
                    })
                  }
                >
                  {stage.translate ? t(format.id, stage.label) : stage.label}
                  {stage.date === today ? (
                    <span className="text-xs font-normal opacity-80">
                      <FormattedMessage defaultMessage="today" description="Marks the round whose date is today in the round choice after a card read" />
                    </span>
                  ) : null}
                </Button>
              ))}
            </div>
            <p className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Every card read from now on is filed under this one, until you change it in the bar."
                description="Note under the round choices"
              />
            </p>
          </>
        ) : (
          <p className="text-sm">
            <FormattedMessage
              defaultMessage="Ask an organiser to choose the round. Nothing is lost in the meantime — the reads are waiting here and will go through as soon as one is chosen."
              description="What somebody without permission is told when card reads are held"
            />
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
