import { useLatest } from "@/lib/useLatest";
import { CreditCardIcon } from "lucide-react";
import * as React from "react";
import { FormattedMessage } from "react-intl";
import { useQueryClient } from "@tanstack/react-query";

import { invalidateEventData } from "@/api/eventData";
import { useEvent } from "@/api/events";
import { type MasterRoute, useEventMaster } from "@/api/master";
import { useArrivedReads } from "@/api/readoutArrivals";
import { rowForRead } from "@/api/readouts";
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
import { createPluginDataApi } from "@/formats/api";
import { nativeFormat } from "@/formats";

/** A finish read of a hired card nobody has taken back yet. */
interface Hired {
  readId: string;
  competitorId: string;
  name: string;
  card: string;
  category: string;
}

/**
 * Reads somebody answered "not yet" for, so the same card does not ask again on every screen
 * change. For the life of the page: a reload asks again, which for a card still out is right.
 */
const putOff = new Set<string>();

/**
 * **A hired card read at the finish stops the desk**: the runner is standing there with the
 * event's card, and the next place it goes is home with them.
 *
 * Finish reads only — the announcement this listens to is the card reader's at the finish
 * (`api/readouts`), and a card held at the start box ticks the start check without one. Asked
 * of reads the format says are hired and not returned (`hired_card`, `hired_card_returned` on
 * the read's row), and offered for the format that declares where "returned" is kept
 * (`FormatDefinition.hiredCards`). "Taken back" ticks it on the entry, so the entries list
 * filtered on it after the race is the cards still out; "not yet" writes nothing.
 *
 * Mounted on every screen of the event, like the start's questions, because the finish does
 * not wait for the finish screen to be open.
 */
export function HiredCardDialog({ eventId }: { eventId: string }) {
  const queryClient = useQueryClient();
  const { data: event } = useEvent(eventId);
  const pluginId = event.schema?.plugin_id ?? null;
  const hired = nativeFormat(pluginId)?.hiredCards;
  const [queue, setQueue] = React.useState<Hired[]>([]);
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState<unknown>(null);

  const masterState = useEventMaster(event.id, "online", Boolean(hired));
  const route: MasterRoute | null = masterState.data?.master
    ? { ...masterState.data.master, here: Boolean(masterState.data.is_master) }
    : null;
  const masterRef = useLatest(route);
  const api = React.useMemo(
    () =>
      pluginId
        ? createPluginDataApi(
            event.id,
            pluginId,
            "online",
            masterRef,
            (collection) => invalidateEventData(queryClient, event.id, collection),
          )
        : null,
    [event.id, pluginId, queryClient, masterRef],
  );

  useArrivedReads(
    [eventId, event.id, event.slug],
    (read) => {
      if (!hired || putOff.has(read.id)) return;
      void rowForRead(eventId, read)
        .then((row) => {
          if (!row || row.hired_card !== true || row.hired_card_returned === true) return;
          const competitorId = String(row.competitor_id ?? "");
          if (!competitorId) return;
          setQueue((waiting) =>
            waiting.some((w) => w.competitorId === competitorId)
              ? waiting
              : [
                  ...waiting,
                  {
                    readId: read.id,
                    competitorId,
                    name: String(row.competitor ?? ""),
                    card: String(row.card_number ?? read.cardNumber ?? ""),
                    category: String(row.category ?? ""),
                  },
                ],
          );
        })
        .catch(() => {
          // The read landed; a row not found yet is the format's a moment later, and the
          // finish screen shows the card either way.
        });
    },
    { replay: true },
  );

  const current = queue[0];
  if (!current || !hired || !api) return null;

  const next = () => {
    setError(null);
    setQueue((waiting) => waiting.slice(1));
  };
  const later = () => {
    putOff.add(current.readId);
    next();
  };
  const takenBack = async () => {
    setBusy(true);
    setError(null);
    try {
      const entries = await api.list<Record<string, unknown>>(hired.collection);
      const entry = entries.find((e) => String(e.id ?? "") === current.competitorId);
      if (entry) {
        await api.update(hired.collection, current.competitorId, { ...entry, [hired.returnedField]: true });
      }
      next();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && later()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <CreditCardIcon className="size-5 text-amber-600" aria-hidden />
            <FormattedMessage
              defaultMessage="Hired card — take it back"
              description="Title of the dialog shown when a hired SI card is read at the finish"
            />
          </DialogTitle>
          <DialogDescription>
            <FormattedMessage
              defaultMessage="{name} ({category}) ran with the event's card {card}. Collect it before they leave the finish."
              description="Body of the hired-card dialog at the finish"
              values={{
                name: <strong className="text-foreground">{current.name}</strong>,
                category: current.category,
                card: <span className="font-mono text-foreground">{current.card}</span>,
              }}
            />
          </DialogDescription>
        </DialogHeader>
        <RequestError error={error} />
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={later}>
            <FormattedMessage
              defaultMessage="Not yet"
              description="Hired-card dialog: the card was not taken back yet; nothing is recorded"
            />
          </Button>
          <Button type="button" disabled={busy} onClick={() => void takenBack()} autoFocus>
            <FormattedMessage
              defaultMessage="Card taken back"
              description="Hired-card dialog: confirms the hired card was collected, and records it"
            />
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
