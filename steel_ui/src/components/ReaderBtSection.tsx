import { BluetoothIcon, DownloadIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import {
  connectReaderBt,
  disconnectReaderBt,
  type ReaderSession,
  readerSessionCards,
  readerSessions,
  useReaderBt,
} from "@/api/readerBtWeb";
import { useReadouts, useSyncReadouts } from "@/api/readouts";
import type { SiCard } from "@/api/station";
import { readoutFromCard } from "@/api/stationReads";
import { Button } from "@/components/ui/button";

/**
 * The SPORTident Reader BT, from this browser over Bluetooth (`api/readerBtWeb`): connect,
 * its battery and firmware, and its memory — the cards it kept, for the reads this page never
 * received. Offered only where the browser can do it; elsewhere it says nothing, because the
 * cable station above is the ordinary way and a paragraph about Bluetooth would be noise.
 */
export function ReaderBtSection({ eventId }: { eventId?: string }) {
  const reader = useReaderBt();
  const [memoryOpen, setMemoryOpen] = useState(false);
  if (reader.unavailable) return null;

  return (
    <div className="grid gap-2 border-t pt-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <BluetoothIcon className="size-4 text-muted-foreground" aria-hidden />
        {reader.connected ? (
          <>
            <span className="font-medium">{reader.name}</span>
            <span className="text-muted-foreground">
              {[
                reader.info ? `v${reader.info.sw_version}` : null,
                reader.battery !== null ? `${reader.battery}%` : null,
              ]
                .filter(Boolean)
                .join(" · ")}
            </span>
            <div className="ml-auto flex gap-2">
              {eventId ? (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => setMemoryOpen((open) => !open)}
                >
                  <DownloadIcon className="size-4" aria-hidden />
                  <FormattedMessage
                    defaultMessage="Reader memory"
                    description="Button opening the Reader BT's memory"
                  />
                </Button>
              ) : null}
              <Button size="sm" variant="outline" onClick={disconnectReaderBt}>
                <FormattedMessage
                  defaultMessage="Disconnect"
                  description="Button releasing the station"
                />
              </Button>
            </div>
          </>
        ) : (
          <>
            <span className="text-muted-foreground">
              <FormattedMessage
                defaultMessage="SPORTident Reader BT, over Bluetooth. Put the Service/OFF card on it, or any card, then connect."
                description="How to connect a Reader BT from the browser"
              />
            </span>
            <Button
              size="sm"
              variant="outline"
              className="ml-auto"
              disabled={reader.connecting}
              loading={reader.connecting}
              onClick={() => void connectReaderBt().catch(() => {})}
            >
              <FormattedMessage
                defaultMessage="Connect a Reader BT"
                description="Button connecting a Reader BT over Bluetooth"
              />
            </Button>
          </>
        )}
      </div>
      {reader.error ? (
        <p role="alert" className="text-destructive">
          {reader.error}
        </p>
      ) : null}
      {reader.connected && memoryOpen && eventId ? (
        <ReaderMemory eventId={eventId} />
      ) : null}
    </div>
  );
}

/**
 * The reader's sessions, newest first, and a session's cards against the reads the event
 * already has: the missing ones can be added, quietly — no slip and no question per card.
 */
function ReaderMemory({ eventId }: { eventId: string }) {
  const [sessions, setSessions] = useState<ReaderSession[] | null>(null);
  const [cards, setCards] = useState<{
    session: number;
    cards: SiCard[];
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [added, setAdded] = useState<number | null>(null);
  const reads = useReadouts(eventId);
  const sync = useSyncReadouts();

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  };

  // A card already read with the same punches is the same read; the server keeps one either
  // way (`create_if_new`), this only decides what to offer.
  const known = new Set(
    (reads.data ?? []).map(
      (r) =>
        `${r.card_number}:${r.punches.map((p) => `${p.control}@${p.timestamp}`).join(",")}`,
    ),
  );
  const missing = (cards?.cards ?? [])
    .map((card) => readoutFromCard(card))
    .filter(
      (r) =>
        !known.has(
          `${r.card_number}:${r.punches.map((p) => `${p.control}@${p.timestamp}`).join(",")}`,
        ),
    );

  return (
    <div className="grid gap-2 rounded-md border p-3">
      {sessions === null ? (
        <Button
          size="sm"
          variant="outline"
          disabled={busy}
          loading={busy}
          onClick={() =>
            void run(async () => setSessions(await readerSessions()))
          }
        >
          <FormattedMessage
            defaultMessage="Read the reader's session list"
            description="Button listing the Reader BT's memory sessions"
          />
        </Button>
      ) : (
        <ul className="grid gap-1">
          {sessions
            .filter((s) => s.readouts > 0)
            .map((s) => (
              <li key={s.session} className="flex items-center gap-2">
                <span>
                  <FormattedMessage
                    id="reader-bt.session"
                    defaultMessage="Session {session}: {count, plural, one {# card} other {# cards}}"
                    description="One session of the Reader BT's memory"
                    values={{ session: s.session, count: s.readouts }}
                  />
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  className="ml-auto"
                  disabled={busy}
                  onClick={() =>
                    void run(async () => {
                      setAdded(null);
                      setCards({
                        session: s.session,
                        cards: await readerSessionCards(s.session),
                      });
                    })
                  }
                >
                  <FormattedMessage
                    defaultMessage="Open"
                    description="Button opening one Reader BT session"
                  />
                </Button>
              </li>
            ))}
        </ul>
      )}
      {cards ? (
        <div className="flex flex-wrap items-center gap-2 border-t pt-2">
          <span>
            <FormattedMessage
              id="reader-bt.cards-in-session"
              defaultMessage="{count, plural, one {# card} other {# cards}} in session {session}, {missing, plural, =0 {all of them already here} one {# not here yet} other {# not here yet}}."
              description="What a Reader BT session holds against the event's reads"
              values={{
                count: cards.cards.length,
                session: cards.session,
                missing: missing.length,
              }}
            />
          </span>
          {missing.length > 0 ? (
            <Button
              size="sm"
              className="ml-auto"
              disabled={busy}
              loading={busy}
              onClick={() =>
                void run(async () => {
                  await sync.mutateAsync({
                    eventId,
                    readouts: missing,
                    quiet: true,
                  });
                  setAdded(missing.length);
                })
              }
            >
              <FormattedMessage
                id="reader-bt.add-reads"
                defaultMessage="Add {count, plural, one {# read} other {# reads}}"
                description="Button adding the Reader BT session's missing reads to the event"
                values={{ count: missing.length }}
              />
            </Button>
          ) : null}
        </div>
      ) : null}
      {added !== null ? (
        <p className="text-muted-foreground">
          <FormattedMessage
            id="reader-bt.reads-added"
            defaultMessage="{count, plural, one {# read} other {# reads}} added."
            description="Confirmation after adding reads from the Reader BT's memory"
            values={{ count: added }}
          />
        </p>
      ) : null}
      {error ? (
        <p role="alert" className="text-destructive">
          {error}
        </p>
      ) : null}
    </div>
  );
}
