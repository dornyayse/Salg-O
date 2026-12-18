import { createFileRoute, useParams } from "@tanstack/react-router";
import { HardDriveDownloadIcon } from "lucide-react";
import { lazy, Suspense, useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useMutation } from "@tanstack/react-query";

import { useBrowserStation } from "@/api/browserStation";
import { canRecord, useEvent } from "@/api/events";
import { readerBtUnavailable } from "@/api/readerBtAvailable";
import { type SiReadout, usePunchReadout, useReadouts, useSyncReadouts } from "@/api/readouts";
import { type SiCard, type StationPunch, useReadStationBackup, useStationStatus } from "@/api/station";
import { readoutFromCard } from "@/api/stationReads";
import { RequestError } from "@/components/RequestError";
import { StationDescription } from "@/components/StationDescription";
import { Button } from "@/components/ui/button";
import { can } from "@/lib/environment";
import { useTimeFormat } from "@/lib/timeFormat";
import { cn } from "@/lib/utils";

/** Loaded only where a Reader BT can be used: its Bluetooth client and WebAssembly are its own download. */
const ReaderBtSection = lazy(() => import("@/components/ReaderBtSection").then((m) => ({ default: m.ReaderBtSection })));

export const Route = createFileRoute("/events/$eventId/sportident")({
  head: () => ({ meta: [{ title: "SPORTident · steel" }] }),
  component: SportidentPage,
});

/**
 * The race's SPORTident tools beyond reading cards at the finish: a station's own memory, the
 * punches stations send by themselves, and the Reader BT. The station dialog in the bar stays
 * the place to connect one; this is where a race secretary settles "did this card punch here?".
 */
function SportidentPage() {
  const { eventId } = useParams({ from: "/events/$eventId/sportident" });
  const { data: event } = useEvent(eventId);
  const reader = { unavailable: readerBtUnavailable() };

  if (!canRecord(event.role)) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Only those who may record card reads can use the SPORTident tools."
          description="Shown on the SPORTident page to somebody who may not use it"
        />
      </p>
    );
  }

  return (
    <section className="grid gap-6">
      <h2 className="text-xl font-semibold">
        <FormattedMessage defaultMessage="SPORTident" description="Heading of an event's SPORTident page" />
      </h2>
      <StationMemory eventId={eventId} />
      <SentPunches />
      <div className="grid gap-2">
        <h3 className="font-semibold">
          <FormattedMessage defaultMessage="Reader BT" description="Heading of the Reader BT part of the SPORTident page" />
        </h3>
        {reader.unavailable === null ? (
          <Suspense fallback={null}>
            <ReaderBtSection eventId={eventId} />
          </Suspense>
        ) : null}
        {reader.unavailable === "app" ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="A Reader BT is connected from Chrome or Edge on the race's website; the app cannot reach one yet."
              description="Where a Reader BT can be used, shown inside the app"
            />
          </p>
        ) : reader.unavailable === "insecure" ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Bluetooth needs a secure page: open the race on its https address."
              description="Reader BT unavailable on a plain-http page"
            />
          </p>
        ) : reader.unavailable === "unsupported" ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="This browser cannot use Bluetooth. Chrome or Edge can, on a computer or an Android phone."
              description="Reader BT unavailable in this browser"
            />
          </p>
        ) : null}
      </div>
    </section>
  );
}

/** What the event's reads say about one punch from a station's memory. */
type OnCard = "no_read" | "on_card" | "added" | "missing";

/** What the event's reads say about one card from a readout station's memory. */
type CardState = "read" | "read_differently" | "not_read";

const punchKey = (punches: { control: string; timestamp: number }[]) =>
  punches.map((p) => `${p.control}@${p.timestamp}`).join(",");

function StationMemory({ eventId }: { eventId: string }) {
  const machine = can.administerTheMachine();
  const status = useStationStatus(machine);
  const machineRead = useReadStationBackup();
  // A station on this page's own cable, when no machine holds one.
  const browser = useBrowserStation();
  const browserRead = useMutation({ mutationFn: () => browser.readBackup() });
  const viaMachine = machine && Boolean(status.data?.connected);
  const viaBrowser = !viaMachine && browser.connected;
  const read = viaMachine ? machineRead : browserRead;
  const reads = useReadouts(eventId);
  const punch = usePunchReadout();
  const sync = useSyncReadouts();
  const time = useTimeFormat();
  const intl = useIntl();
  const [onlyFlagged, setOnlyFlagged] = useState(false);
  const [card, setCard] = useState("");
  const [addedCards, setAddedCards] = useState<Set<string>>(new Set());

  // The event's reads, by card.
  const readsByCard = useMemo(() => {
    const byCard = new Map<string, SiReadout[]>();
    for (const r of reads.data ?? []) {
      if (!r.card_number) continue;
      byCard.set(r.card_number, [...(byCard.get(r.card_number) ?? []), r]);
    }
    return byCard;
  }, [reads.data]);

  const near = (p: { control: string; timestamp: number }, sp: StationPunch) =>
    p.control === String(sp.code) && Math.abs(p.timestamp - sp.time_of_day) <= 2;

  const verdict = (sp: StationPunch): OnCard => {
    const held = readsByCard.get(String(sp.card));
    if (!held) return "no_read";
    if (held.some((r) => r.punches.some((p) => near(p, sp)))) return "on_card";
    if (held.some((r) => (r.added_punches ?? []).some((p) => near(p, sp)))) return "added";
    return "missing";
  };

  // The read a missing punch belongs to: the one whose start and finish enclose it, else the
  // latest read of the card.
  const readFor = (sp: StationPunch): SiReadout | undefined => {
    const held = readsByCard.get(String(sp.card)) ?? [];
    const enclosing = held.find((r) => {
      const start = r.punches.find((p) => p.control === "START")?.timestamp;
      const finish = r.punches.find((p) => p.control === "FINISH")?.timestamp;
      return start !== undefined && finish !== undefined && start <= sp.time_of_day && sp.time_of_day <= finish;
    });
    return enclosing ?? [...held].sort((a, b) => (a.read_at ?? "").localeCompare(b.read_at ?? "")).at(-1);
  };

  const cardState = (c: SiCard): CardState => {
    const held = readsByCard.get(String(c.number));
    if (!held) return "not_read";
    const key = punchKey(readoutFromCard(c).punches);
    return held.some((r) => punchKey(r.punches) === key) ? "read" : "read_differently";
  };

  const matches = (number: number) => !card || String(number).includes(card.trim());
  const punches = (read.data?.punches ?? [])
    .map((sp) => ({ sp, verdict: verdict(sp) }))
    .filter(({ sp }) => matches(sp.card))
    .filter(({ verdict }) => !onlyFlagged || verdict === "missing");
  const cards = (read.data?.cards?.cards ?? [])
    .map((c) => ({ c, state: cardState(c) }))
    .filter(({ c }) => matches(c.number))
    .filter(({ state }) => !onlyFlagged || state !== "read");

  const addCard = async (c: SiCard) => {
    await sync.mutateAsync({ eventId, readouts: [readoutFromCard(c)], quiet: true });
    setAddedCards((done) => new Set(done).add(punchKey(readoutFromCard(c).punches) + c.number));
  };

  return (
    <div className="grid gap-3">
      <h3 className="font-semibold">
        <FormattedMessage defaultMessage="A station's memory" description="Heading of the station backup memory part" />
      </h3>
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Every station keeps what it did: a control, start or finish station each punch it gave, a readout station each card it read. Plug it into this machine in place of the reader and read its memory. A punch the card's read lacks, and a card this event has no read of, are flagged; nothing is added until you say so."
          description="What reading a station's memory is for"
        />
      </p>
      {!viaMachine && !viaBrowser && !machine && !browser.supported ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Needs the steel app on the computer the station is plugged into, or Chrome or Edge with the station on this computer's cable."
            description="Station memory needs the app or a browser that can drive a cable"
          />
        </p>
      ) : !viaMachine && !viaBrowser ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Connect the station first, from the station button in the bar."
            description="Station memory: nothing connected"
          />
        </p>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={read.isPending} loading={read.isPending} onClick={() => read.mutate()}>
            <HardDriveDownloadIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Read the station's memory" description="Button reading a station's backup memory" />
          </Button>
          {read.isPending ? (
            <span className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="This takes a while for a full memory. Do not put cards on the station meanwhile."
                description="Shown while a station's memory is being read"
              />
            </span>
          ) : null}
        </div>
      )}
      {read.isError ? <RequestError error={read.error} /> : null}
      {punch.isError ? <RequestError error={punch.error} /> : null}
      {sync.isError ? <RequestError error={sync.error} /> : null}
      {read.data ? (
        <div className="grid gap-2">
          <StationDescription station={read.data.station} problems={[]} />
          <div className="flex flex-wrap items-center gap-3 text-sm">
            {read.data.cards ? (
              <span>
                <FormattedMessage
                  id="station-memory.cards"
                  defaultMessage="{count, plural, one {# card} other {# cards}}, {flagged, plural, =0 {every one already read here} one {# not read here, or read differently} other {# not read here, or read differently}}."
                  description="How many cards a readout station's memory holds, and how many the event lacks"
                  values={{
                    count: read.data.cards.cards.length,
                    flagged: read.data.cards.cards.filter((c) => cardState(c) !== "read").length,
                  }}
                />
              </span>
            ) : (
              <span>
                <FormattedMessage
                  id="station-memory.count"
                  defaultMessage="{count, plural, one {# punch} other {# punches}}, {missing, plural, =0 {none missing from a read} one {# missing from the card's read} other {# missing from the cards' reads}}."
                  description="How many punches a station's memory holds, and how many the reads lack"
                  values={{
                    count: read.data.punches.length,
                    missing: read.data.punches.filter((p) => verdict(p) === "missing").length,
                  }}
                />
              </span>
            )}
            <input
              className="h-8 w-32 rounded-md border bg-background px-2"
              inputMode="numeric"
              placeholder={intl.formatMessage({ defaultMessage: "Card", description: "Station memory column" })}
              aria-label={intl.formatMessage({
                defaultMessage: "Find a card",
                description: "Filter of the station memory by card number",
              })}
              value={card}
              onChange={(e) => setCard(e.target.value)}
            />
            <label className="flex items-center gap-1.5">
              <input type="checkbox" checked={onlyFlagged} onChange={(e) => setOnlyFlagged(e.target.checked)} />
              <FormattedMessage defaultMessage="Only the flagged ones" description="Filter: what the event's reads lack" />
            </label>
          </div>

          {read.data.cards ? (
            <table className="w-full text-sm">
              <thead className="text-left text-muted-foreground">
                <tr>
                  <th className="py-1 pr-3 font-normal">
                    <FormattedMessage defaultMessage="Card" description="Station memory column" />
                  </th>
                  <th className="py-1 pr-3 font-normal">
                    <FormattedMessage defaultMessage="Start" description="Station memory column: the card's start" />
                  </th>
                  <th className="py-1 pr-3 font-normal">
                    <FormattedMessage defaultMessage="Finish" description="Station memory column: the card's finish" />
                  </th>
                  <th className="py-1 pr-3 font-normal">
                    <FormattedMessage defaultMessage="Controls" description="Station memory column: how many control punches" />
                  </th>
                  <th className="py-1 font-normal">
                    <FormattedMessage defaultMessage="In this event" description="Station memory column: whether the event has this read" />
                  </th>
                </tr>
              </thead>
              <tbody>
                {cards.map(({ c, state }, i) => {
                  const added = addedCards.has(punchKey(readoutFromCard(c).punches) + c.number);
                  return (
                    <tr key={i} className={cn("border-t", state !== "read" && !added && "bg-amber-500/10")}>
                      <td className="py-1 pr-3 tabular-nums">{c.number}</td>
                      <td className="py-1 pr-3 tabular-nums">{time.clockSeconds(c.start?.time_of_day)}</td>
                      <td className="py-1 pr-3 tabular-nums">{time.clockSeconds(c.finish?.time_of_day)}</td>
                      <td className="py-1 pr-3 tabular-nums">{c.punches.length}</td>
                      <td className="py-1">
                        {state === "read" || added ? (
                          <FormattedMessage defaultMessage="read" description="Station memory: the event has this read" />
                        ) : (
                          <span className="flex flex-wrap items-center gap-2">
                            <span className="font-medium text-amber-700 dark:text-amber-400">
                              {state === "not_read" ? (
                                <FormattedMessage defaultMessage="not read here" description="Station memory: the event has no read of this card" />
                              ) : (
                                <FormattedMessage
                                  defaultMessage="read, with other punches"
                                  description="Station memory: the event's read of this card differs"
                                />
                              )}
                            </span>
                            <Button size="sm" variant="outline" disabled={sync.isPending} onClick={() => void addCard(c)}>
                              <FormattedMessage defaultMessage="Add as a read" description="Button adding a card from a station's memory as a read" />
                            </Button>
                          </span>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          ) : (
            <table className="w-full text-sm">
              <thead className="text-left text-muted-foreground">
                <tr>
                  <th className="py-1 pr-3 font-normal">
                    <FormattedMessage defaultMessage="Date" description="Station memory column" />
                  </th>
                  <th className="py-1 pr-3 font-normal">
                    <FormattedMessage defaultMessage="Time" description="Station memory column" />
                  </th>
                  <th className="py-1 pr-3 font-normal">
                    <FormattedMessage defaultMessage="Card" description="Station memory column" />
                  </th>
                  <th className="py-1 font-normal">
                    <FormattedMessage defaultMessage="On the card's read" description="Station memory column" />
                  </th>
                </tr>
              </thead>
              <tbody>
                {punches.map(({ sp, verdict }, i) => {
                  const target = verdict === "missing" ? readFor(sp) : undefined;
                  return (
                    <tr key={i} className={cn("border-t", verdict === "missing" && "bg-amber-500/10")}>
                      <td className="py-1 pr-3 tabular-nums">{sp.date ? sp.date.join("-") : ""}</td>
                      <td className="py-1 pr-3 tabular-nums">{time.clockSeconds(sp.time_of_day)}</td>
                      <td className="py-1 pr-3 tabular-nums">{sp.card}</td>
                      <td className="py-1">
                        {verdict === "on_card" ? (
                          <FormattedMessage defaultMessage="yes" description="Station memory: the punch is on the card's read" />
                        ) : verdict === "added" ? (
                          <FormattedMessage defaultMessage="added by hand" description="Station memory: the punch was given to the read by hand" />
                        ) : verdict === "missing" ? (
                          <span className="flex flex-wrap items-center gap-2">
                            <span className="font-medium text-amber-700 dark:text-amber-400">
                              <FormattedMessage defaultMessage="missing" description="Station memory: the card's read lacks this punch" />
                            </span>
                            {target ? (
                              <Button
                                size="sm"
                                variant="outline"
                                disabled={punch.isPending}
                                onClick={() =>
                                  punch.mutate({
                                    eventId,
                                    readoutId: target.id,
                                    control: String(sp.code),
                                    timestamp: sp.time_of_day,
                                  })
                                }
                              >
                                <FormattedMessage defaultMessage="Add to the read" description="Button giving a read the punch a station's memory has" />
                              </Button>
                            ) : null}
                          </span>
                        ) : (
                          <FormattedMessage defaultMessage="no read of this card" description="Station memory: the event has no read of this card" />
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
          {read.data.cards && read.data.cards.skipped.length > 0 ? (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                id="station-memory.skipped"
                defaultMessage="{count, plural, one {# card} other {# cards}} in the memory could not be decoded: {numbers}."
                description="Cards found in a readout station's memory and not decoded"
                values={{ count: read.data.cards.skipped.length, numbers: read.data.cards.skipped.join(", ") }}
              />
            </p>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/** Punches stations in autosend sent to the machine's station or this page's, newest first. */
function SentPunches() {
  const machine = can.administerTheMachine();
  const status = useStationStatus(machine);
  const browser = useBrowserStation();
  const time = useTimeFormat();
  const fromMachine = (status.data?.events ?? []).filter((e) => e.type === "punch" && e.punch);
  const fromBrowser = browser.events
    .map((e) => e.event)
    .filter((e): e is Extract<typeof e, { type: "punch" }> => e.type === "punch" && Boolean(e.punch));
  const sent = [...fromMachine, ...fromBrowser].reverse();
  if (!machine && !browser.supported) return null;
  return (
    <div className="grid gap-2">
      <h3 className="font-semibold">
        <FormattedMessage defaultMessage="Punches sent by stations" description="Heading of the autosent punches part" />
      </h3>
      {sent.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="None yet. A station set to autosend — a start or a radio control on a cable to this machine — sends each punch here as it happens."
            description="No autosent punches yet"
          />
        </p>
      ) : (
        <ul className="grid gap-1 text-sm tabular-nums">
          {sent.map((e, i) => (
            <li key={i}>
              <FormattedMessage
                defaultMessage="{time} · control {code} · card {card}"
                description="One autosent punch"
                values={{
                  time: time.clockSeconds(e.punch?.time_of_day),
                  code: e.punch?.code,
                  card: e.punch?.card,
                }}
              />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
