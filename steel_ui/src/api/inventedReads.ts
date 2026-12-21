import { useLatest } from "@/lib/useLatest";
import { useQueryClient } from "@tanstack/react-query";
import { journal } from "@/lib/journal";
import { type ReadFamily, cardNumberIn, familyFromNumber } from "@/lib/sportident";

import { type CardMemory, readCardFrom } from "./browserStation";
import { READOUTS, addReadsHere, isSynced, mirroredDocs, syncEvent } from "./eventSync";
import { type SiReadout, useSyncReadouts } from "./readouts";
import { readoutFromCard } from "./stationReads";
import * as React from "react";

import { type Backend, apis } from "./client";
import { announceRead } from "./readoutArrivals";
import { whenCardReadsAllowed } from "./readoutGate";
import { hexId } from "@/lib/randomId";

/**
 * Producing the card reads a station would have produced.
 *
 * The plugin knows the courses, so it builds the punches — `invent_readout`, one card at a
 * time — and this posts what comes back through the ordinary readouts route, exactly as a
 * real station's reads arrive. Nothing here knows what a control is; everything here knows
 * *which* card to ask for next.
 *
 * # What the system is not told
 *
 * A borrowed stick is the interesting case: somebody ran their course carrying a card that
 * is not theirs. The read that lands carries a number no entry holds, so the finish cannot
 * match it — which is the situation being rehearsed. The operator is told whose run it
 * really was, in the notice over the controls, because they are the one checking whether
 * the software noticed.
 *
 * # Stages that overlap
 *
 * A card is read once into the stage the finish is on, unless the race's stages overlap
 * (`rounds_overlap`): then `rounds` holds them, and empty it changes nothing below.
 *
 * Where there are rounds, the *run* rather than the person is what this hands
 * out: a card with no read is waiting for the first round and a card with one is waiting for
 * the second. Which of them a read belongs to is worked out here, from what that card has
 * already done, rather than passed in — because the caller is a timer firing over whatever
 * screen the operator happens to be on, and it is the one thing that cannot know.
 */

export type Outcome =
  | "clean"
  | "missing_control"
  | "wrong_order"
  /** The course completed in order, with a wrong post or two punched along the way. */
  | "extra_control"
  /** Went out and never punched the finish. */
  | "no_finish"
  | "no_start_punch"
  /** A card no entry holds, with a run nobody made. */
  | "unknown_card"
  | "empty_card";

export interface InventedRead {
  /** The card as it was read — not necessarily the card that competitor was issued. */
  cardNumber: string;
  /** Whose run it actually was, as far as *we* know. The event may not be able to tell. */
  competitorId: string | null;
  competitorName: string | null;
  /** The class it was run in, for the notice. */
  categoryName: string | null;
  outcome: Outcome;
  /** True when the card number is not the one this competitor holds. */
  borrowed: boolean;
  /**
   * The round this run belongs to, for the formats that run somebody more than once.
   *
   * Null where the format has one run each, or where the desk decides the round rather than
   * the card. Worked out from what the card had already done, which is the same rule the
   * results use to read it back.
   */
  round: string | null;
  /** The plugin's own words for how the run went. */
  note: string;
  at: number;
}

/**
 * The parts of a read that only a race whose stages overlap has.
 *
 * Both are shares out of a hundred, and both are meaningless where a card is read once — so
 * they are given only there. See `components/InventedOverlap.tsx`.
 */
export interface RehearsalDraw {
  /**
   * How often the draw picks somebody back for their second run rather than starting a new
   * card. Ignored by a format that declares no rounds.
   */
  secondRunPercent?: number;
  /**
   * How often a clean *second* run picks up wrong controls instead — the outcome that
   * finishes the course and costs seconds rather than ending the run.
   */
  extraControlPercent?: number;
}

export interface Entry {
  id: string;
  name?: string;
  last_name?: string;
  first_name?: string;
  si_card?: string | number | null;
  category_id?: string;
}

/**
 * A card number no entry holds, so nothing downstream can match it — a SIAC unless the station
 * was asked for another family (`InventedStationSettings.cardFamily`).
 */
export function unmatchedCard(entries: Entry[], family: ReadFamily = "siac"): string {
  const taken = new Set(entries.map((e) => String(e.si_card ?? "")));
  for (let attempt = 0; attempt < 1000; attempt += 1) {
    const candidate = String(cardNumberIn(family));
    if (!taken.has(candidate)) return candidate;
  }
  // A thousand collisions in a range of a million means something is very wrong with the
  // entries rather than with the draw; the caller still gets a number and the read still
  // fails to match, which is what it was asked for.
  return String(9_000_000 + Math.floor(Math.random() * 999_999));
}

export function displayName(entry: Entry | undefined): string | null {
  if (!entry) return null;
  const composed = [entry.last_name, entry.first_name]
    .filter(Boolean)
    .join(" ")
    .trim();
  return composed || (typeof entry.name === "string" ? entry.name : null);
}

/** What `invent_readout` answers: the run, and the card's raw memory where a station reads such a card. */
export interface InventedCard {
  readout?: { card_number?: string; punches?: unknown[] };
  memory?: CardMemory;
}

/**
 * **Reads an invented card as a real one is read**, and says which read it became.
 *
 * With the card's memory it goes through the station's decoder (`readCardFrom`, the loop a
 * card on the cable goes through), `readoutFromCard` and the station's own mutation (`store`)
 * — the round gate, the page's copy, the outbox, the announcement that prints the slip — so a
 * delay anywhere on the way from card to slip shows here too. A card no station reads (a
 * tCard, a number in no range) has no memory and is posted as the read it is.
 */
export async function readInventedCard(
  eventId: string,
  backend: Backend,
  data: InventedCard,
  cardNumber: string,
  store: (readouts: SiReadout[]) => Promise<unknown>,
): Promise<string | null> {
  if (!data.readout) return null;
  let storedId: string | null = null;
  if (data.memory) {
    // **Read as a real card is.** The server sends the card's memory, not the read: it goes
    // through the station's decoder (`readCardFrom`, the loop a card on the cable goes
    // through), `readoutFromCard` and the station's own mutation — the round gate, the
    // copy, the outbox, the announcement that prints the slip — so a delay anywhere on
    // the way from card to slip shows here too. Timed into the journal.
    const asked = performance.now();
    const card = await readCardFrom(data.memory);
    const decoded = performance.now();
    // Read a few seconds after the finish, as a runner would hand it in: an SI5 keeps a
    // twelve-hour clock, and the readout places its punches by when it was read.
    const finish = (data.readout.punches as { control?: string; timestamp?: number }[] | undefined)?.find(
      (p) => p.control === "FINISH",
    )?.timestamp;
    const readAt = new Date();
    if (typeof finish === "number") readAt.setHours(0, 0, finish % 86_400 + 5, 0);
    const readout = readoutFromCard(card, readAt);
    await store([readout]);
    storedId = readout.id;
    journal(
      "station",
      {
        mode: "invented",
        card: readout.card_number,
        readout_id: readout.id,
        decode_ms: Math.round(decoded - asked),
        store_ms: Math.round(performance.now() - decoded),
      },
      eventId,
    );
  } else {
    // A card no station reads (a tCard, a number in no range): the read as invented.
    // An invented card is a card: if the event runs several rounds and none is chosen,
    // this waits with the real ones rather than being filed under no round.
    await whenCardReadsAllowed(eventId);
    const stored = {
      id: hexId(),
      card_number: data.readout.card_number ?? cardNumber,
      punches: data.readout.punches ?? [],
    };
    // Into the page's copy first, as a station's read goes (`api/eventSync`).
    if (backend === "online") addReadsHere(eventId, [stored]);
    await apis[backend].post(`/api/events/${eventId}/readouts`, {
      readouts: [stored],
    });
    storedId = stored.id;
    // And the server's copy back, which is what everything still asking the server waits for.
    if (backend === "online") void syncEvent(eventId);
    // An invented card is a card. The screen that produced it is the one that gets asked
    // whose run it was, exactly as it would be for a real one.
    announceRead({ eventId, id: stored.id, cardNumber: stored.card_number });
  }
  return storedId;
}

/**
 * Everything the invented station needs to produce one read, and the act of producing it.
 *
 * Deliberately not a React Query mutation: this is driven by a timer as much as by a
 * button, and what it needs — who has been read already — has to be *fresh at the moment
 * the timer fires* rather than as of the last render.
 */
export function useInventedReads(
  eventId: string,
  pluginId: string | undefined,
  options: {
    backend?: Backend;
    /**
     * The rounds one card is run in, in order, when the card's own runs decide which is
     * which. Empty for a format where somebody runs once, or where the desk stamps the round.
     */
    rounds?: string[];
    /**
     * How many times one card is read across a whole day of **this event**.
     *
     * Separate from `rounds`, which the two kinds of format fill in differently and only one
     * of them fills in at all. It used to be `rounds.length`, so a format whose desk stamps
     * the round — every stage race — was read once per card and then declared finished: the
     * station could rehearse the morning and never the afternoon, on the one event shape
     * where the afternoon is the half worth rehearsing.
     */
    runsPerCard?: number;
    /**
     * The cards that go round, where cards are not tied to entries: each read is on one of
     * them, drawn at random (the station's settings, `InventedStation`). Ignored where they are
     * tied.
     */
    cardPool?: string[];
    /**
     * Invent every card as this family — an SI5, a SIAC — so each kind of card memory goes
     * through the station's reading in turn. Unset: whatever card the draw lands on.
     */
    cardFamily?: ReadFamily;
    /**
     * How often, out of a hundred, a read is somebody already read **going again** — for a
     * better time, or to put a mispunch right. Where several classes are allowed the format's
     * own third applies instead; elsewhere nobody ran twice before this existed, so a round
     * that allows second runs (`several_runs`) could never be rehearsed. 0 or absent: never.
     */
    againPercent?: number;
    /**
     * Where cards are not tied to entries, say whose each read was, as the desk would — the
     * same assignment the finish's dialog makes. Without it every invented read waits for
     * somebody to name its runner, and a rehearsal of the results never sees one move.
     */
    assignAsDesk?: boolean;
  } = {},
) {
  const { backend = "online", rounds = [] } = options;
  const runsPerCard = Math.max(1, options.runsPerCard ?? rounds.length);
  const queryClient = useQueryClient();
  // In a ref: the mutation object is new every render, and `invent` is held by a timer.
  const sync = useSyncReadouts(backend);
  const syncRef = useLatest(sync);
  // Read when a card is drawn rather than when `invent` was made: the list changes in the
  // settings while the station runs.
  const poolRef = useLatest(options.cardPool ?? []);
  const familyRef = useLatest(options.cardFamily);
  const deskRef = useLatest({ againPercent: options.againPercent ?? 0, assign: options.assignAsDesk === true });
  /**
   * The field, read once and kept.
   *
   * Rebuilding it per card meant fetching every entry in the event for every read — three
   * and a half thousand documents to produce one card, at seven-second intervals, which
   * pegged the server for as long as the automation ran. The entries do not change while a
   * rehearsal is going on, and the one thing that does — who has been read — is something
   * this knows without asking, because it is the thing doing the reading.
   */
  const field = React.useRef<{
    entries: Entry[];
    categories: { id: string; name?: string }[];
    /**
     * How many times each card has been read — not *whether* it has.
     *
     * A set was enough while a card was read once and then done with. It cannot answer the
     * question a two-round format asks, which is not "has this card been read" but "which of
     * its runs is next": everybody in a final has been read once already, and that read is
     * the qualification they are the final of.
     */
    runs: Map<string, number>;
    /**
     * The same, by runner — what "read" means where cards are not tied to entries, and a card
     * is one of the event's own handed to whoever comes next.
     */
    byEntry: Map<string, number>;
  } | null>(null);

  const load = React.useCallback(async () => {
    if (!pluginId)
      throw new Error("this event runs no format that can invent a card");
    const base = `/api/events/${eventId}/plugins/${pluginId}/data`;
    // From the event's copy when its sync holds one (`api/eventSync`), else asked.
    const copy = <T,>(collection: string) => (backend === "online" ? mirroredDocs<T>(eventId, collection) : undefined);
    const [entries, categories, readouts] = await Promise.all([
      copy<Entry>("competitors") ??
        apis[backend].get<Entry[]>(`${base}/competitors`).then((r) => r.data ?? []),
      copy<{ id: string; name?: string }>("categories") ??
        apis[backend].get<{ id: string; name?: string }[]>(`${base}/categories`).then((r) => r.data ?? []),
      copy<{ card_number?: string | null; competitor_id?: string | null }>(READOUTS) ??
        apis[backend]
          .get<{ card_number?: string | null; competitor_id?: string | null }[]>(`/api/events/${eventId}/readouts`)
          .then((r) => r.data ?? []),
    ]);
    const runs = new Map<string, number>();
    const byEntry = new Map<string, number>();
    for (const readout of readouts) {
      const card = String(readout.card_number ?? "");
      runs.set(card, (runs.get(card) ?? 0) + 1);
      const who = String(readout.competitor_id ?? "");
      if (who) byEntry.set(who, (byEntry.get(who) ?? 0) + 1);
    }
    field.current = { entries, categories, runs, byEntry };
    return field.current;
  }, [eventId, pluginId, backend]);

  /** The field as it stands, fetched the first time and then kept up to date here. */
  const current = React.useCallback(
    async () => field.current ?? (await load()),
    [load],
  );

  /**
   * The runs still to be handed in, each with which run of that card it would be.
   *
   * Zero is the first run of the day, one the second. A card that has had all of them is not
   * here at all, which is what "the station has nobody left to read" means.
   */
  const waitingIn = (held: { entries: Entry[]; runs: Map<string, number>; byEntry: Map<string, number> }, tied: boolean) =>
    held.entries.flatMap((entry) => {
      // Cards not tied to entries: anybody entered runs, on a card that is not theirs.
      if (!tied) {
        const done = held.byEntry.get(entry.id) ?? 0;
        return done < runsPerCard ? [{ entry, run: done }] : [];
      }
      const card = String(entry.si_card ?? "");
      if (card === "") return [];
      const done = held.runs.get(card) ?? 0;
      return done < runsPerCard ? [{ entry, run: done }] : [];
    });

  /**
   * Produces one read and records it.
   *
   * `competitorId` names who; absent, somebody is drawn from those still waiting — and where
   * a card is run twice, `secondRunPercent` says how often that draw reaches for a runner
   * who has already qualified rather than one who has not started. `borrowed` swaps in a card
   * no entry holds — the run still belongs to the competitor and the event has no way to know
   * it.
   *
   * `round` is only listened to where the *desk* decides the round. Where the card decides
   * it, the round is whichever run of that card this is, because any other answer would be
   * the read being built against one course and read back against the other.
   */
  const roundsKey = rounds.join(",");
  const invent = React.useCallback(
    async (
      options: RehearsalDraw & {
        outcome: Outcome;
        borrowed?: boolean;
        competitorId?: string;
        round?: string | null;
        /**
         * Only runners the start ticked off and whose start has passed. The format picks,
         * since it holds the start checks; this device sends its clock.
         */
        startedOnly?: boolean;
      },
    ): Promise<InventedRead | null> => {
      if (!pluginId) return null;
      const held = await current();
      const { entries, categories } = held;
      // The event's setting as the page holds it (`useEvent`'s entry), asked at the moment of
      // the read: somebody may have just changed it.
      const config = queryClient.getQueryData<{
        schema?: { config?: { cards_tied?: unknown; several_categories?: unknown } };
      }>(["events", backend, eventId])?.schema?.config;
      const tied = config?.cards_tied !== false;
      // **Several classes in a round**: somebody already read may run again — a third of the
      // draws, and every one once nobody is left — and the format puts the run on their own
      // class's course or another's (`invent_readout`, which says which).
      const several = config?.several_categories === true;
      const fresh = waitingIn(held, tied);
      const againShare = deskRef.current.againPercent;
      const again =
        several && (fresh.length === 0 || Math.random() < 1 / 3)
          ? held.entries
              .filter((entry) => !tied || String(entry.si_card ?? "") !== "")
              .map((entry) => ({ entry, run: 0 }))
          : // Going again: somebody this station already read, whoever is still waiting.
            !several && againShare > 0 && Math.random() * 100 < againShare
            ? held.entries
                .filter((entry) =>
                  tied
                    ? (held.runs.get(String(entry.si_card ?? "")) ?? 0) > 0
                    : (held.byEntry.get(entry.id) ?? 0) > 0,
                )
                .map((entry) => ({ entry, run: 0 }))
            : [];
      const waiting = again.length ? again : fresh;
      // Cards not tied and nobody entered left (or nobody entered at all): the format runs one
      // of the round's courses by nobody in particular, and the desk adds whoever it was.
      const nobodyLeft = waiting.length === 0 && !tied && !options.competitorId;
      // A card nobody entered is nobody's run: it can be read with nobody left to read.
      const stranger = options.outcome === "unknown_card";
      if (waiting.length === 0 && !nobodyLeft && !stranger) return null;

      // Which run this is. Somebody named is read for whatever they have left; otherwise the
      // draw is between the two queues — cards yet to start, and cards back for their second
      // run — with a preference that only applies while both have somebody in them. Early on
      // nobody has qualified, so everything is a qualification whatever the percentage says.
      const later = waiting.filter((w) => w.run > 0);
      const first = waiting.filter((w) => w.run === 0);
      const wantLater =
        runsPerCard > 1 && Math.random() * 100 < (options.secondRunPercent ?? 50);
      const family = familyRef.current;
      const ofFamily = (card: unknown) => familyFromNumber(Number(card)) === family;
      const queue = (wantLater ? later : first).length
        ? wantLater
          ? later
          : first
        : waiting;
      // Asked for a family, tied: somebody whose own card is one, where anybody left has one.
      const sameFamily = family && tied ? queue.filter((w) => ofFamily(w.entry.si_card)) : [];
      const pool = sameFamily.length ? sameFamily : queue;
      const serverPicks = Boolean(options.startedOnly) && !options.competitorId;
      const drawn = options.competitorId
        ? waiting.find((w) => w.entry.id === options.competitorId)
        : pool[Math.floor(Math.random() * pool.length)];
      if (!drawn && !nobodyLeft && !stranger) return null;
      let chosen: Entry | null = stranger ? null : (drawn?.entry ?? null);
      const round = rounds.length
        ? (rounds[Math.min(drawn?.run ?? 0, rounds.length - 1)] ?? null)
        : (options.round ?? null);

      // A wrong post on a second run, sometimes. Only over a clean draw: a run that was
      // already going to miss a control is demonstrating that instead, and stacking the two
      // would make a card nobody could read an intention off.
      const outcome: Outcome =
        (drawn?.run ?? 0) > 0 &&
        options.outcome === "clean" &&
        Math.random() * 100 < (options.extraControlPercent ?? 0)
          ? "extra_control"
          : options.outcome;

      // Not tied: one of the cards that go round, whoever had it last — of the family asked
      // for, when there is one, or a new card of it.
      const goingRound = family ? poolRef.current.filter(ofFamily) : poolRef.current;
      // Tied, with nobody left holding a card of the family: the run is on a borrowed one.
      const borrowsFamily = Boolean(family) && tied && !options.borrowed && !ofFamily(chosen?.si_card);
      const borrowed = Boolean(options.borrowed) || borrowsFamily;
      const cardNumber =
        borrowed
          ? unmatchedCard([...entries, ...poolRef.current.map((si_card) => ({ id: "", si_card }))], family)
          : tied
            ? String(chosen?.si_card ?? "")
            : (goingRound[Math.floor(Math.random() * goingRound.length)] ??
              (family ? unmatchedCard(entries, family) : ""));
      const { data } = await apis[backend].post<{
        readout?: { card_number?: string; punches?: unknown[] };
        /** The card's raw memory, as a station would read it (`with_card_memory`). */
        memory?: CardMemory;
        note?: string;
        competitor_id?: string | null;
        /** The class whose course was run — another than theirs, where several are allowed. */
        category_id?: string | null;
      }>(`/api/events/${eventId}/plugins/${pluginId}/call/invent_readout`, {
        outcome,
        competitor_id: serverPicks || !chosen ? undefined : chosen.id,
        card_number: borrowed || !tied ? cardNumber || undefined : undefined,
        seed: Math.floor(Math.random() * 1_000_000),
        stage_id: round ?? undefined,
        // Not tied, the format cannot tell from the reads who ran — they land assigned to
        // nobody — so it is told who this station already made up a run for.
        ...(tied ? {} : { exclude_competitors: [...held.byEntry].filter(([, n]) => n >= runsPerCard).map(([id]) => id) }),
        ...(serverPicks
          ? {
              started_only: true,

              // The time of day on this device, which is the start's clock too.
              now_seconds: (() => {
                const d = new Date();
                return d.getHours() * 3600 + d.getMinutes() * 60 + d.getSeconds();
              })(),
              // And its date: a round run yesterday started a day of seconds before this
              // morning, not later today.
              today: (() => {
                const d = new Date();
                const pad = (n: number) => String(n).padStart(2, "0");
                return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
              })(),
            }
          : {}),
      });
      if (!data?.readout) return null;
      if (serverPicks || !chosen) {
        const picked = entries.find((e) => e.id === data.competitor_id);
        if (picked) chosen = picked;
      }

      const storedId: string | null = await readInventedCard(eventId, backend, data, cardNumber, (readouts) =>
        syncRef.current.mutateAsync({ eventId, readouts }),
      );
      // **The desk's answer**, where asked for and the card says nobody's name: the same
      // assignment the finish's dialog makes. A dialog the read raised finds it answered.
      if (deskRef.current.assign && !tied && chosen && storedId) {
        await apis[backend].post(`/api/events/${eventId}/readouts/${storedId}/assign`, { competitor_id: chosen.id });
      }
      // That is one more run on this card, without asking the server who has been read. A
      // borrowed number counts against *itself* rather than against the runner, which is
      // right for both: the number is now used up, and the runner's own card is still waiting
      // for the run the event will be able to see.
      const used = data.readout.card_number ?? cardNumber;
      held.runs.set(used, (held.runs.get(used) ?? 0) + 1);
      if (chosen) held.byEntry.set(chosen.id, (held.byEntry.get(chosen.id) ?? 0) + 1);
      // Everything downstream reads these: the finish, the results, the grids — which the
      // event's sync already tells when it keeps the event.
      if (!(backend === "online" && isSynced(eventId))) {
        void queryClient.invalidateQueries({ queryKey: ["grid"] });
        void queryClient.invalidateQueries({ queryKey: ["readouts"] });
      }

      return {
        cardNumber: data.readout.card_number ?? cardNumber,
        competitorId: chosen?.id ?? null,
        competitorName: displayName(chosen ?? undefined),
        categoryName:
          categories.find((c) => c.id === (data.category_id ?? chosen?.category_id))?.name ?? null,
        outcome,
        // Not tied, every card is somebody else's: the notice says whose run it really was.
        borrowed: borrowed || !tied,
        round,
        note: data.note ?? "",
        at: Date.now(),
      };
    },
    // `rounds` is the format's own list and does not change while an event is open; it is
    // spread into a new array by the caller on every render, so depending on it would rebuild
    // this — and the timer that holds it — on every one.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [eventId, pluginId, backend, current, queryClient, runsPerCard, roundsKey],
  );

  /**
   * Reads one card again, exactly as it was.
   *
   * The double-read: somebody at the finish puts the same stick in twice. What should
   * happen is nothing — one competitor, one time — and whether that is what happens is the
   * thing worth being able to try.
   */
  const repeat = React.useCallback(
    async (last: InventedRead): Promise<InventedRead | null> => {
      const { data } = await apis[backend].get<
        { card_number?: string; punches?: unknown[] }[]
      >(`/api/events/${eventId}/readouts`);
      const held = (data ?? []).find(
        (r) => String(r.card_number ?? "") === last.cardNumber,
      );
      if (!held) return null;
      await apis[backend].post(`/api/events/${eventId}/readouts`, {
        readouts: [
          {
            // A new id: the same card read a second time is a second read, and giving it
            // the first one's id would be an update — which is the bug this is for finding,
            // not a way to hide it.
            id: hexId(),
            card_number: held.card_number,
            punches: held.punches ?? [],
          },
        ],
      });
      void queryClient.invalidateQueries({ queryKey: ["grid"] });
      void queryClient.invalidateQueries({ queryKey: ["readouts"] });
      return { ...last, at: Date.now() };
    },
    [eventId, backend, queryClient],
  );

  return { load, invent, repeat };
}
