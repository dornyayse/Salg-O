import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import {
  READOUTS,
  acceptHere,
  addReadsHere,
  compareWithServer,
  dropReadsHere,
  isSynced,
  mirroredDocs,
  readRowsHere,
  verifyingFormats,
} from "./eventSync";
import { journal } from "@/lib/journal";

import { type Backend, apis } from "./client";
import { type IntentOp, type MasterInfo, submitIntent } from "./master";
import { announceRead } from "./readoutArrivals";
import { whenCardReadsAllowed } from "./readoutGate";
import { invalidateEventData } from "./eventData";

/** One punch — mirrors `steel_event::ReadoutPunch`. */
export interface ReadoutPunch {
  /** Seconds since midnight. */
  timestamp: number;
  /** A control code such as "31", or one of START, CHECK, CLEAR, FINISH. */
  control: string;
}

/** A card as read at the finish — mirrors `steel_event::SiReadout`. */
export interface SiReadout {
  id: string;
  card_number: string | null;
  punches: ReadoutPunch[];
  /**
   * Which round this read belongs to, when the sender already knows.
   *
   * A station never sends one — the server stamps it from the event's active stage, or
   * leaves it off entirely on a format whose rounds overlap. It is here for the sender that
   * *does* know: a read typed in by hand, where the person filling the form has just chosen
   * the round. `record_readout` keeps a stage a read arrives with rather than overwriting
   * it, which is what makes that work on mikrosprint, where nothing else stamps one.
   */
  stage_id?: string;
  /** Whose run it is, for the same reason: the person typing it in is the desk. */
  competitor_id?: string;
  /** Whether this read is the one a round's result comes from — see `useDecideReadout`. */
  in_results?: boolean;
  /** When the card was read, RFC 3339. Stamped by the server; absent on older reads. */
  read_at?: string;
  /** A start or finish given by hand, in place of the card's — see `usePunchReadout`. */
  added_punches?: ReadoutPunch[];
  /** A SIAC's battery as the card reported it at this read — `steel_event::CardBatteryRead`. */
  card_battery?: { millivolts?: number | null; low: boolean };
}

const readoutsPath = (eventId: string) => `/api/events/${eventId}/readouts`;

export function useReadouts(eventId: string, backend: Backend = "online") {
  return useQuery({
    queryKey: ["readouts", backend, eventId],
    enabled: Boolean(eventId),
    queryFn: async () =>
      (backend === "online" ? mirroredDocs<SiReadout>(eventId, READOUTS) : undefined) ??
      (await apis[backend].get<SiReadout[]>(readoutsPath(eventId))).data,
  });
}

/**
 * How many card reads the event holds — the number beside "Readout" in the rail.
 *
 * Its own count route rather than a page of the grid, which has the format annotate every read
 * to answer one number.
 *
 * Polled as well as invalidated: reads land from a station on another machine, and nothing
 * on this page wrote them.
 */
export function useReadoutCount(eventId: string, enabled = true, backend: Backend = "online") {
  return useQuery({
    queryKey: ["readouts", backend, eventId, "count"],
    enabled: Boolean(eventId) && enabled,
    retry: false,
    // An event kept by its sync has the reads, and the count with them (`api/eventSync`).
    refetchInterval: () => (backend === "online" && isSynced(eventId) ? false : 30_000),
    queryFn: async () =>
      (backend === "online" ? mirroredDocs(eventId, READOUTS)?.length : undefined) ??
      (await apis[backend].get<{ total?: number }>(`${readoutsPath(eventId)}/count`)).data
        ?.total ?? null,
  });
}

/**
 * Uploads a batch of readouts, exactly as steel_app does when it syncs cards up from
 * the finish. Upserts are keyed by readout id, so re-sending one replaces it rather
 * than duplicating it.
 */
export function useSyncReadouts(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      readouts,
      quiet = false,
    }: {
      eventId: string;
      readouts: SiReadout[];
      /**
       * Stored without announcing each read — no slip, no "whose run?" question. For reads
       * brought in afterwards in bulk, such as a Reader BT's memory, where a slip per card would
       * empty the printer onto the floor.
       */
      quiet?: boolean;
    }) => {
      // Every read this page hands on, whoever made it — a station, the browser's, typed, or
      // invented — at the moment it arrived, which a queued send is not.
      for (const readout of readouts) {
        const punches = readout.punches ?? [];
        journal(
          "station",
          {
            mode: "readout",
            card: readout.card_number ?? null,
            readout_id: readout.id,
            punch_count: punches.length,
            ...(punches.length <= 40 ? { punches } : {}),
          },
          eventId,
        );
      }
      // Held rather than sent when the event runs several rounds and none is chosen: the
      // server would file these under no round at all. See `api/readoutGate.ts`.
      await whenCardReadsAllowed(eventId);
      // Into this page's copy at once, so every screen — and the slip — moves with the card
      // rather than with the server's answer (`api/eventSync`, `docs/SYNC.md`).
      if (backend === "online") addReadsHere(eventId, readouts as unknown as Record<string, unknown>[]);
      let data: Awaited<ReturnType<typeof sendReadouts>>;
      try {
        data = await sendReadouts(eventId, readouts, backend);
      } catch (error) {
        // Refused: off the screens again, which showed it the moment it was read.
        if (backend === "online") dropReadsHere(eventId, readouts.map((r) => r.id));
        throw error;
      }
      // This page put them there, so this page is the one that gets asked about them.
      for (const readout of quiet ? [] : readouts) {
        announceRead({
          eventId,
          id: readout.id,
          cardNumber: readout.card_number ?? null,
        });
      }
      return data;
    },
    onSuccess: (_data, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}

/**
 * Card reads to whoever writes the race: straight in, or — when that meets a loan, or gets no
 * answer at all — as a queued `readout_sync`, the venue's network first and the cloud's queue
 * after, kept in this browser and sent again until some server answers (`submitIntent`).
 *
 * A station page does not post a read twice, so a read that is not taken here is left only on
 * the card. That is what happened to a station on the second laptop during a loan (its page
 * talks to the cloud, which refuses a direct write while a machine has the race), and to any
 * station with the uplink gone. Closed to the internet and mid-hand-over are not refusals for
 * a read either: the first goes across the room, the second waits in the cloud's queue.
 */
async function sendReadouts(
  eventId: string,
  readouts: SiReadout[],
  backend: Backend,
): Promise<{ stored: number; held?: number; queued?: number }> {
  try {
    return (await apis[backend].post<{ stored: number; held?: number }>(readoutsPath(eventId), { readouts })).data;
  } catch (error) {
    const answer = (error as { response?: { status?: number; data?: Record<string, unknown> } }).response;
    const loan = answer?.status === 409 && (answer.data?.master || answer.data?.queue_path || answer.data?.frozen);
    if (answer && !loan) throw error;
    const master = answer?.data?.master
      ? { ...(answer.data.master as MasterInfo), here: answer.data.use_queue === true }
      : null;
    const { intent } = await submitIntent(eventId, { kind: "readout_sync", readouts }, master, backend);
    if (intent.status === "rejected") {
      throw new Error(intent.error ?? "the machine running this event refused the card read");
    }
    const applied = intent.status === "applied" || intent.status === "merged";
    return { stored: applied ? readouts.length : 0, queued: applied ? 0 : readouts.length };
  }
}

/**
 * One answer about a read, to whoever writes the race: straight in, or — when that meets a
 * loan — as a queued change behind the read itself, the venue's network first and the
 * cloud's queue after (`submitIntent`), exactly as the read went. Answers with the read as it
 * now stands, or — still queued — as this page's copy will have it once it is carried out.
 */
async function answerAboutRead(
  eventId: string,
  readoutId: string,
  path: string,
  body: Record<string, unknown>,
  op: IntentOp,
  backend: Backend,
  expect: Partial<SiReadout>,
): Promise<{ read: SiReadout; queued: boolean }> {
  try {
    const { data } = await apis[backend].post<SiReadout>(`${readoutsPath(eventId)}/${readoutId}/${path}`, body);
    return { read: data, queued: false };
  } catch (error) {
    const answer = (error as { response?: { status?: number; data?: Record<string, unknown> } }).response;
    const loan = answer?.status === 409 && (answer.data?.master || answer.data?.queue_path || answer.data?.frozen);
    if (!loan) throw error;
    const master = answer?.data?.master
      ? { ...(answer.data.master as MasterInfo), here: answer.data.use_queue === true }
      : null;
    const { intent } = await submitIntent(eventId, op, master, backend);
    if (intent.status === "rejected") {
      throw new Error(intent.error ?? "the machine running this event refused it");
    }
    const applied = intent.status === "applied" || intent.status === "merged";
    if (applied && intent.result && typeof intent.result === "object") {
      return { read: intent.result as unknown as SiReadout, queued: false };
    }
    const held = (mirroredDocs<SiReadout>(eventId, READOUTS) ?? []).find((r) => r.id === readoutId);
    return { read: { ...(held ?? { id: readoutId, punches: [] }), ...expect } as SiReadout, queued: true };
  }
}

/**
 * **An entry's card about to change: its runs stay its own.** Every read the old number gives
 * the entry now is assigned to it by name first, so a card changed on the second morning —
 * their own forgotten, one hired at the desk — cannot take the first day's run away from them
 * and leave it on the log as a card nobody holds.
 *
 * Only what the number gives *this* entry: a stick lent across days is the other holder's on
 * their day, and those reads are left to the number. Asked of the server's own answer
 * (`readoutRowsForCard`), which already applies that rule.
 *
 * The entries are `competitors` and the card is `si_card` in every format that reads cards;
 * the two callers are the grid's writes, which know neither format nor field otherwise.
 */
export async function keepReadsOnCardChange(
  eventId: string,
  entryId: string,
  oldCard: string,
  newCard: string,
  backend: Backend = "online",
): Promise<void> {
  const old = oldCard.trim();
  if (!old || old === newCard.trim()) return;
  const rows = await readoutRowsForCard(eventId, old, backend);
  for (const row of rows) {
    const readoutId = String(row.id ?? "");
    if (!readoutId || row.competitor_id !== entryId) continue;
    const body = { competitor_id: entryId };
    await answerAboutRead(eventId, readoutId, "assign", body, { kind: "readout_assign", readout_id: readoutId, ...body }, backend, body);
  }
}

/**
 * **An entry about to change class: the rounds it has already run stay in the class they were
 * run in.** Returns the entry's `round_classes` with the old class recorded for every round a
 * read of theirs is in (and not already recorded), or `null` when nothing needs keeping — a
 * class corrected before anything was run is simply corrected.
 *
 * Read off the server's own answer for their card, like `keepReadsOnCardChange`: a read the
 * round has a result for, not one that is somebody else's today or ignored.
 */
export async function classesKeptOnClassChange(
  eventId: string,
  before: Record<string, unknown> | null | undefined,
  newClass: unknown,
  backend: Backend = "online",
): Promise<Record<string, string> | null> {
  const old = String(before?.category_id ?? "");
  const card = String(before?.si_card ?? "").trim();
  if (!before || !old || old === String(newClass ?? "")) return null;
  const had = (before.round_classes as Record<string, string> | undefined) ?? {};
  const kept = { ...had };
  const run = new Set<string>();
  let added = false;
  for (const row of card ? await readoutRowsForCard(eventId, card, backend) : []) {
    const stage = String(row.stage_id ?? "");
    const result = String(row.result ?? "");
    if (row.competitor_id === before.id && stage) run.add(stage);
    if (row.competitor_id !== before.id || !stage || kept[stage]) continue;
    if (["NOT_ENTERED", "NO_ROUND", "IGNORED", "UNASSIGNED", "UNCLAIMED", "UNCHOSEN"].includes(result)) continue;
    kept[stage] = old;
    added = true;
  }
  // A heat or a final of the old class they have not run is no place for them any more.
  for (const stage of Object.keys(had)) {
    if (run.has(stage)) continue;
    delete kept[stage];
    added = true;
  }
  return added ? kept : null;
}

/**
 * Says whose run a card is, or that it is nobody's.
 *
 * `competitorId` is the entry, or `null` to detach the read from everybody. There is no
 * third call for "let the card number decide again": once somebody has answered, the number
 * does not get to overrule them — putting a read back is assigning it to that person.
 *
 * Everything downstream reads these — the round, the results, the standings — so the whole
 * grid is invalidated rather than the one row patched. The row's own answer is not the only
 * thing that changed: taking a read away from a runner moves everybody's place in the class.
 */
export function useAssignReadout(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      readoutId,
      competitorId,
      stageId,
    }: {
      eventId: string;
      readoutId: string;
      competitorId: string | null;
      /**
       * Which round to file it under, when the caller knows.
       *
       * Left out entirely means "leave whatever it has", which is not what `competitorId`
       * does with `null` — see the server's `AssignRequest` for why the two differ. An
       * empty string clears a stamp, putting the read back under the format's own rule.
       */
      stageId?: string;
    }) => {
      const body = {
        competitor_id: competitorId,
        ...(stageId === undefined ? {} : { stage_id: stageId }),
      };
      const { read: data } = await answerAboutRead(
        eventId,
        readoutId,
        "assign",
        body,
        { kind: "readout_assign", readout_id: readoutId, ...body },
        backend,
        { competitor_id: competitorId ?? "", ...(stageId === undefined ? {} : { stage_id: stageId || undefined }) },
      );
      // Said here rather than at the two screens that assign, so both are covered: the
      // dialog at the finish and the row menu somebody uses ten minutes later. A read given
      // a runner is the first moment a slip for it can say anything — see `ArrivedRead`.
      // Detaching announces nothing: a read taken away from everybody has nothing to print.
      // The copy first: the slip announced below is worked out from it.
      if (backend === "online") acceptHere(eventId, READOUTS, data as unknown as Record<string, unknown>);
      if (competitorId) {
        announceRead({
          eventId,
          id: readoutId,
          cardNumber: data.card_number ?? null,
          reason: "assigned",
        });
      }
      return data;
    },
    onSuccess: (_data, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}

/**
 * Says which of a card's reads a round's result comes from.
 *
 * `inResults` is `true` to use this read, `false` to ignore it, and `null` to hand the
 * question back to the round. The third is not padding: a decision made in a hurry at the
 * finish is one somebody wants to take back, and the way back is the round's own rule rather
 * than a guess at what it would have been.
 *
 * Only a round that has been read into twice with *different* punches ever asks. The same
 * card held to the station again stores nothing at all — see the server's `create_if_new` —
 * so there is no row to decide about.
 *
 * The whole grid is invalidated, like assigning: which read counts changes a time, and a
 * time changes everybody's place in the class.
 */
export function useDecideReadout(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      readoutId,
      inResults,
    }: {
      eventId: string;
      readoutId: string;
      inResults: boolean | null;
    }) => {
      const { read } = await answerAboutRead(
        eventId,
        readoutId,
        "in-results",
        { in_results: inResults },
        { kind: "readout_decide", readout_id: readoutId, in_results: inResults },
        backend,
        { in_results: inResults ?? undefined },
      );
      return read;
    },
    onSuccess: (_data, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}

/**
 * Gives a read a start or a finish by hand — a free start whose runner forgot the start
 * punch, a finish unit that was not there yet — or a control the card missed and the
 * station's own memory shows; with `timestamp` `null`, takes it away
 * again. The card's own punches are kept as they were (`steel_event::readout::SiReadout::
 * added_punches`); the round reads the hand-given one in their place.
 */
export function usePunchReadout(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      readoutId,
      control,
      timestamp,
    }: {
      eventId: string;
      readoutId: string;
      /** `START`, `FINISH`, or a control's code — one the station's memory has and the card missed. */
      control: string;
      /** Seconds after midnight, or `null` to go back to the card. */
      timestamp: number | null;
    }) => {
      const held = (mirroredDocs<SiReadout>(eventId, READOUTS) ?? []).find((r) => r.id === readoutId);
      const kept = (held?.added_punches ?? []).filter((p) => p.control !== control);
      const { read } = await answerAboutRead(
        eventId,
        readoutId,
        "punch",
        { control, timestamp },
        { kind: "readout_punch", readout_id: readoutId, control, timestamp },
        backend,
        { added_punches: timestamp === null ? kept : [...kept, { control, timestamp }] },
      );
      if (backend === "online") acceptHere(eventId, READOUTS, read as unknown as Record<string, unknown>);
      return read;
    },
    onSuccess: (_data, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}

/**
 * Moves an SI5 read twelve hours, for when the page put its 12-hour times in the wrong half of
 * the day (`steel_event::readout_http::shift_readout`). The server refuses every other family.
 */
export function useShiftHalfDay(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ eventId, readoutId, forward }: { eventId: string; readoutId: string; forward: boolean }) => {
      const { data } = await apis[backend].post<SiReadout>(`${readoutsPath(eventId)}/${readoutId}/half-day`, { forward });
      return data;
    },
    onSuccess: (_data, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}

/**
 * One card's reads, as the finish screen shows them — the format's reading of each
 * included.
 *
 * A plain function rather than a hook: it answers a question asked *once*, when a read has
 * just landed, and a query subscription for that would go on refetching an answer nobody is
 * looking at any more.
 */
export async function readoutRowsForCard(
  eventId: string,
  cardNumber: string,
  backend: Backend = "online",
): Promise<Record<string, unknown>[]> {
  const { data } = await apis[backend].post<{
    rows?: Record<string, unknown>[];
  }>(`${readoutsPath(eventId)}/query`, {
    page: 0,
    size: 20,
    filters: [{ field: "card_number", op: "eq", value: cardNumber }],
    // The punches and the splits, which a grid's page leaves out: these rows become a slip
    // or a punch list.
    full: true,
  });
  return data?.rows ?? [];
}

/**
 * A grid's row with what the grid's page leaves out — the punches and the splits — for a
 * slip or a punch list. The row as given when the card has no number or the read is gone.
 */
export async function fullReadoutRow(
  eventId: string,
  row: Record<string, unknown>,
  backend: Backend = "online",
): Promise<Record<string, unknown>> {
  const card = String(row.card_number ?? "");
  if (!card) return row;
  const rows =
    (backend === "online" ? await readRowsHere(eventId, card) : undefined) ??
    (await readoutRowsForCard(eventId, card, backend));
  return rows.find((full) => String(full.id ?? "") === String(row.id ?? "")) ?? row;
}

/**
 * The row a read this page just stored turned into.
 *
 * **Not simply the row with that id.** The server files a read under a fingerprint of the
 * card number and every punch (`SiReadout::fingerprint`), so holding the same stick to the
 * station a second time stores nothing new — the read collapses into the one already there,
 * and keeps *its* id rather than the one this page generated. Everything that looked the
 * read up by id therefore found nothing and quietly did nothing: no prompt asking whose card
 * it was, no slip. It works the first time a card is read and never again, which is a
 * miserable shape of bug to be told about.
 *
 * So the id is tried first — it is exact, and right whenever the read was genuinely new —
 * and otherwise the card's most recent run is taken. That is the run the person at the desk
 * is holding, because it is the one they just handed over.
 */
export async function rowForRead(
  eventId: string,
  read: { id: string; cardNumber: string | null },
  backend: Backend = "online",
): Promise<Record<string, unknown> | undefined> {
  if (!read.cardNumber) return undefined;
  // Worked out in this page from its copy when it can be — the slip without a round trip.
  const here = backend === "online" ? await readRowsHere(eventId, read.cardNumber) : undefined;
  const card = read.cardNumber;
  if (here && verifyingFormats())
    void compareWithServer("@read_rows", here, async () => ({ data: await readoutRowsForCard(eventId, card, backend) }));
  const rows = here ?? (await readoutRowsForCard(eventId, read.cardNumber, backend));
  const exact = rows.find((row) => String(row.id ?? "") === read.id);
  if (exact) return exact;
  return [...rows]
    .sort((a, b) => Number(a.started_at ?? 0) - Number(b.started_at ?? 0))
    .at(-1);
}

export function useDeleteReadout(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      readoutId,
    }: {
      eventId: string;
      readoutId: string;
    }) => {
      try {
        await apis[backend].delete(`${readoutsPath(eventId)}/${readoutId}`);
      } catch (error) {
        // Another machine is running the race: the deletion goes to it like every other
        // change to a read, queued, or the copy it keeps goes on counting the read.
        const answer = (error as { response?: { status?: number; data?: Record<string, unknown> } }).response;
        const loan = answer?.status === 409 && (answer.data?.master || answer.data?.queue_path || answer.data?.frozen);
        if (!loan) throw error;
        const master = answer?.data?.master
          ? { ...(answer.data.master as MasterInfo), here: answer.data.use_queue === true }
          : null;
        const { intent } = await submitIntent(eventId, { kind: "readout_delete", readout_id: readoutId }, master, backend);
        if (intent.status === "rejected") throw new Error(intent.error ?? "the machine running this event refused it");
      }
      if (backend === "online") dropReadsHere(eventId, [readoutId]);
    },
    onSuccess: (_data, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}
