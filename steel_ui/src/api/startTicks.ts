import { useLatest } from "@/lib/useLatest";
import { isSynced, mirroredDocs, syncEvent } from "./eventSync";
import { useQueryClient } from "@tanstack/react-query";
import { useSnackbar } from "notistack";
import * as React from "react";
import { useIntl } from "react-intl";

import { useEvent } from "./events";
import { invalidateEventData } from "./eventData";
import { type MasterRoute, useEventMaster } from "./master";
import { requestErrorText } from "@/components/RequestError";
import { createPluginDataApi } from "@/formats/api";
import { journal } from "@/lib/journal";
import { orderedStages } from "@/lib/stageOrder";
import {
  clockSeconds,
  clockText,
  rememberedLead,
  roundDateIfNotToday,
  roundMidnight,
  secondsIntoRound,
} from "@/formats/multiday/startClock";
import { decideTick, tickDoc } from "@/formats/multiday/startDesk";
import { classIn } from "@/formats/multiday/stageClasses";
import { laneOf, lanesOn, rememberedLane, type StartLane } from "@/formats/multiday/laneClasses";

/**
 * A card held to the reader at the start, ticked off on the Start check screen.
 *
 * The same document that screen writes when somebody presses "Started" (`start_checks`,
 * `${stage}-${competitor}`), merged onto what is there so a comment or a late minute given
 * earlier survives, for the round the event is on. Through the format's own data API with the
 * event's master behind it, so a borrowed race queues the tick like any other write.
 */
export type StartTick =
  /** `lateBy`: whole minutes past their start, and `startsAt` it as a clock time — see `decideTick`. */
  | { kind: "started"; card: string; name: string; competitorId: string; lateBy: number; startsAt: string | null }
  | { kind: "already"; card: string; name: string; competitorId: string }
  /**
   * Here before being called — before their start minute less the box's lead (the Start check
   * screen's "Szólítás"). Not ticked: they are sent back, and the card held again when they
   * are called ticks them then.
   */
  | EarlyArrival
  | StrangerAtStart
  | { kind: "no_round"; card: string };

/**
 * A card at the start that no entry holds — a borrowed stick, a hired one handed over at the
 * last moment, or somebody who was never entered. Nothing is written: somebody decides, in
 * `CardAtStartDialog`, whose it is or enters them.
 */
export interface StrangerAtStart {
  kind: "unknown";
  eventId: string;
  card: string;
  stageId: string;
  /** The round's zero, seconds after midnight. */
  zero: number;
  /** The round's midnight, for "now" on the round's own clock — see `startClock`. */
  midnight: number | null;
}

/**
 * Here before being called — before their start minute less the box's lead (the Start check
 * screen's "Szólítás"). Nothing is written: somebody decides, in `EarlyArrivalDialog`, whether
 * to send them back or let them in — at their own time, or at a new one.
 */
export interface EarlyArrival {
  kind: "early";
  eventId: string;
  card: string;
  name: string;
  competitorId: string;
  stageId: string;
  /** The round's zero, seconds after midnight, for turning a time into a start minute. */
  zero: number;
  startsAt: string;
  calledAt: string;
  /** What the start check already says about them, so a comment is added to, not replaced. */
  comment: string;
  /**
   * Set when the question is not the clock but the lane: this device serves `served`, and
   * their class is in `theirs` (empty: in no lane). Asked the same way — tick them here, or
   * send them over and change nothing.
   */
  lane?: { theirs: string; served: string };
}

interface Entry {
  id?: string;
  name?: string;
  si_card?: string | number | null;
  category_id?: string;
  round_classes?: Record<string, string>;
}
interface Check {
  id?: string;
  stage_id?: string;
  competitor_id?: string;
  status?: string;
  at?: string;
  new_card?: string;
  [field: string]: unknown;
}
interface Stage {
  id?: string;
  date?: string;
  day?: number;
  zero_time?: string;
}
interface Row {
  competitor_id?: string;
  stage_id?: string;
  start_minute?: number;
}

/**
 * A card held at the start that no entry had — `start_strangers`, one per card per round,
 * removed when somebody says whose it is or that it is nobody's.
 */
export interface StrayCard {
  id: string;
  stage_id: string;
  card: string;
  /** When it was first held, and last held. */
  first_at?: string;
  at?: string;
  /** How many times it has been held. */
  times?: number;
}

export const STRAYS = "start_strangers";

export const strangerId = (stageId: string, card: string) => `${stageId}-${card}`;

/** The format that keeps start checks. One today; a format that keeps none has no start to tick. */
const START_FORMAT = "multiday";

/** What ticking a card off needs: the format's data API with the master behind it, and fresh lists. */
function useStartData(eventId: string) {
  const queryClient = useQueryClient();
  const { data: event } = useEvent(eventId);
  const runs = event.schema?.plugin_id === START_FORMAT;
  const masterState = useEventMaster(event.id, "online", runs);
  const route: MasterRoute | null = masterState.data?.master
    ? { ...masterState.data.master, here: Boolean(masterState.data.is_master) }
    : null;
  const masterRef = useLatest(route);

  const api = React.useMemo(
    () =>
      createPluginDataApi(
        event.id,
        START_FORMAT,
        "online",
        masterRef,
        (collection) => invalidateEventData(queryClient, event.id, collection),
      ),
    [event.id, queryClient, masterRef],
  );

  /**
   * A collection, from the query cache when it is fresh enough for `staleMs`. Fresh means the
   * event's sync brought up to date (a few bytes when nothing moved, what changed when
   * something did) and its copy read — not the whole collection asked for again, which every
   * tick did: on a race morning, every runner's tick re-read every start check so far.
   */
  const list = React.useCallback(
    async <T,>(collection: string, staleMs: number): Promise<T[]> => {
      const queryKey = ["plugin-data", "start-ticks", event.id, START_FORMAT, collection];
      try {
        return await queryClient.fetchQuery({
          queryKey,
          queryFn: async () => {
            if (isSynced(event.id)) {
              await syncEvent(event.id);
              const copy = mirroredDocs<T>(event.id, collection);
              if (copy) return copy;
            }
            return api.list<T>(collection);
          },
          staleTime: staleMs,
        });
      } catch (error) {
        // **The server not answering never costs a tick.** A card at the start is decided on
        // the last answer this page holds, and its write goes through the queue and the
        // outbox, which keep it until a server takes it. Throwing here dropped the card with a
        // "try again" the runner had already walked past: 53 of 579 ticks in a race whose
        // cloud answered 502 for two forty-second spells (docs/HISTORY.md, *Start ticks lost
        // to a cloud that answered 502*).
        const held = queryClient.getQueryData<T[]>(queryKey);
        if (held) return held;
        throw error;
      }
    },
    [api, event.id, queryClient],
  );

  const activeStage = event.active_stage ?? null;
  /** The round being started: the one the event is on, or its first day before anybody chose. */
  const roundNow = React.useCallback(async () => {
    if (activeStage) return activeStage;
    const stages = await list<Stage>("stages", 60_000);
    return orderedStages(stages)[0]?.id ?? null;
  }, [activeStage, list]);

  const configZero = String(event.schema?.config?.zero_time ?? "");
  const raceDate = String(event.schema?.config?.start_date ?? "");
  /**
   * When each runner of a round starts, as seconds after midnight: a minute the start moved
   * them to (a late start) first, then their own, then the drawn one, after the round's zero.
   */
  const startTimes = React.useCallback(
    async (stageId: string, checks: Check[]) => {
      const [stages, rows] = await Promise.all([list<Stage>("stages", 60_000), list<Row>("start_list", 30_000)]);
      const stage = stages.find((s) => s.id === stageId);
      const zero = clockSeconds(stage?.zero_time) ?? clockSeconds(configZero) ?? 10 * 3600;
      const midnight = roundMidnight(stage, raceDate);
      const minutes = new Map<string, number>();
      for (const row of rows) {
        if (row.stage_id === stageId && row.competitor_id && typeof row.start_minute === "number") {
          if (!minutes.has(row.competitor_id)) minutes.set(row.competitor_id, row.start_minute);
        }
      }
      for (const check of checks) {
        if (check.stage_id === stageId && check.competitor_id && typeof check.start_minute === "number") {
          minutes.set(check.competitor_id, check.start_minute);
        }
      }
      const at = new Map<string, number>();
      for (const [id, minute] of minutes) at.set(id, zero + minute * 60);
      return Object.assign(at, { zero, midnight });
    },
    [list, configZero, raceDate],
  );

  return { runs, api, list, roundNow, startTimes, id: event.id };
}

export function useStartTicks(eventId: string) {
  const { runs, api, list, roundNow, startTimes, id: eventKey } = useStartData(eventId);
  return React.useCallback(
    async (card: string): Promise<StartTick | null> => {
      if (!runs) return null;
      const number = card.trim();
      const stageId = await roundNow();
      if (!stageId) return { kind: "no_round", card: number };

      // Fresh: somebody may have just ticked this runner by hand, or changed the card.
      const checks = await list<Check>("start_checks", 0);
      const entries = await list<Entry>("competitors", 30_000);
      const times = await startTimes(stageId, checks);
      const decided = decideTick({
        card: number,
        stageId,
        checks,
        entries,
        startsAt: times,
        now: secondsIntoRound(times.midnight),
        leadMinutes: rememberedLead(),
      });
      if (decided.kind === "unknown") {
        // On the start's list of strays until somebody says whose it is: a dialog waved off
        // with "not now", or answered on another phone, must not be the only trace of it.
        const id = strangerId(stageId, number);
        const before = (await list<StrayCard>(STRAYS, 0)).find((s) => s.id === id);
        const at = new Date().toISOString();
        await api.command("start.stray_card", () =>
          api.update(STRAYS, id, {
            id,
            stage_id: stageId,
            card: number,
            first_at: before?.first_at ?? at,
            at,
            times: (before?.times ?? 0) + 1,
          }),
        );
        return { kind: "unknown", eventId, card: number, stageId, zero: times.zero, midnight: times.midnight };
      }

      const entry = decided.entry as Entry & { id: string };
      const id = `${stageId}-${entry.id}`;
      const before = checks.find((c) => c.id === id);
      const name = entry.name ?? number;
      if (decided.kind === "already") return { kind: "already", card: number, name, competitorId: entry.id };
      // The day as well when it is not today: "14:40" a fortnight early is not "14:40".
      const date = roundDateIfNotToday(times.midnight);
      const when = (seconds: number) => (date ? `${date} ${clockText(seconds)}` : clockText(seconds));
      // **Another lane's runner** at a device serving one lane: not ticked, asked about —
      // they may be at the wrong table, or the tables may be helping each other out.
      const servedId = rememberedLane(eventKey, stageId);
      if (servedId) {
        const lanes = lanesOn(await list<StartLane>("start_lanes", 30_000), stageId);
        const served = lanes.find((lane) => lane.id === servedId);
        const classId = classIn(entry, stageId);
        if (served && !(served.category_ids ?? []).includes(classId)) {
          const startsAt = "startsAt" in decided && decided.startsAt !== null ? when(decided.startsAt) : "";
          return {
            kind: "early",
            eventId,
            card: number,
            name,
            competitorId: entry.id,
            stageId,
            zero: times.zero,
            startsAt,
            calledAt: decided.kind === "early" ? clockText(decided.calledAt) : "",
            comment: typeof before?.comment === "string" ? before.comment : "",
            lane: { theirs: String(laneOf(lanes, classId)?.name ?? ""), served: String(served.name ?? "") },
          };
        }
      }
      if (decided.kind === "early") {
        return {
          kind: "early",
          eventId,
          card: number,
          name,
          competitorId: entry.id,
          stageId,
          zero: times.zero,
          startsAt: when(decided.startsAt),
          calledAt: clockText(decided.calledAt),
          comment: typeof before?.comment === "string" ? before.comment : "",
        };
      }
      // Which card ticked them is kept, so moving that card to whoever really held it undoes
      // the tick (`tickedByCard`).
      await api.command("start.tick", () =>
        api.update("start_checks", id, tickDoc(before, stageId, entry.id, number, new Date().toISOString())),
      );
      return {
        kind: "started",
        card: number,
        name,
        competitorId: entry.id,
        lateBy: decided.lateBy,
        startsAt: decided.startsAt === null ? null : clockText(decided.startsAt),
      };
    },
    [runs, list, roundNow, api, startTimes, eventId, eventKey],
  );
}

/**
 * Letting somebody in who came early: ticked off now, at a new start minute if one is given
 * (stored as the start check's own, the way a late start is), with the comment as written.
 */
export function useAdmitEarly(eventId: string) {
  const { api, list } = useStartData(eventId);
  return React.useCallback(
    async (arrival: EarlyArrival, change: { minute: number | null; comment: string }) => {
      const id = `${arrival.stageId}-${arrival.competitorId}`;
      const checks = await list<Check>("start_checks", 0);
      const before = checks.find((c) => c.id === id);
      const doc: Check = {
        ...before,
        id,
        stage_id: arrival.stageId,
        competitor_id: arrival.competitorId,
        status: "started",
        at: new Date().toISOString(),
      };
      if (change.minute !== null) doc.start_minute = change.minute;
      if (change.comment) doc.comment = change.comment;
      else delete doc.comment;
      await api.command("start.admit_early", () => api.update("start_checks", id, doc));
    },
    [api, list],
  );
}

// ---- early arrivals waiting for somebody to decide -----------------------------------

let early: EarlyArrival[] = [];
const earlyListeners = new Set<() => void>();
const earlyChanged = () => {
  for (const listener of earlyListeners) listener();
};

/** Asks about one; a card held again while it is waiting replaces the question, not adds one. */
export function askAboutEarly(arrival: EarlyArrival) {
  early = [...early.filter((a) => a.competitorId !== arrival.competitorId), arrival];
  earlyChanged();
}

export function answeredEarly(arrival: EarlyArrival) {
  early = early.filter((a) => a !== arrival);
  earlyChanged();
}

/** The first early arrival on this event still waiting for an answer. */
export function useEarlyArrival(eventId: string): EarlyArrival | null {
  const all = React.useSyncExternalStore(
    (onChange) => {
      earlyListeners.add(onChange);
      return () => {
        earlyListeners.delete(onChange);
      };
    },
    () => early,
    () => early,
  );
  return all.find((a) => a.eventId === eventId) ?? null;
}

// ---- cards nobody holds, waiting for somebody to say whose ---------------------------

let strangers: StrangerAtStart[] = [];
const strangerListeners = new Set<() => void>();
const strangersChanged = () => {
  for (const listener of strangerListeners) listener();
};

/** Asks about one; the same card held again while it waits replaces the question. */
export function askAboutStranger(stranger: StrangerAtStart) {
  strangers = [...strangers.filter((s) => s.card !== stranger.card), stranger];
  strangersChanged();
}

export function answeredStranger(stranger: StrangerAtStart) {
  strangers = strangers.filter((s) => s !== stranger);
  strangersChanged();
}

/** The first card on this event nobody holds, still waiting for an answer. */
export function useStrangerAtStart(eventId: string): StrangerAtStart | null {
  const all = React.useSyncExternalStore(
    (onChange) => {
      strangerListeners.add(onChange);
      return () => {
        strangerListeners.delete(onChange);
      };
    },
    () => strangers,
    () => strangers,
  );
  return all.find((s) => s.eventId === eventId) ?? null;
}

/** An entry as the dialog about an unknown card offers it. */
export interface StartEntry {
  id: string;
  name?: string;
  last_name?: string;
  first_name?: string;
  club?: string;
  si_card?: string | number | null;
  category_id?: string;
  vacant?: boolean;
}

/** The fields a runner entered at the start is made from. */
export interface NewStarter {
  last_name: string;
  first_name: string;
  club: string;
  category_id: string;
}

/**
 * Answering a card nobody holds: whose it is, or a new entry holding it — and ticked off as
 * started either way, because they are standing at the box with it.
 *
 * **Somebody entered** has their card changed to this one, on the entry and on the start
 * check (`new_card` / `old_card`), exactly as "Change card" on the Start check screen does: the
 * finish reads this card against them from now on. **Somebody new** is entered with it and
 * sent off at the next whole minute — the start check's own minute, the way a late start is —
 * unless their class is a free start, which needs no minute. One operation each, so one undo.
 */
export function useAnswerStranger(eventId: string) {
  const { api, list, startTimes } = useStartData(eventId);
  const intl = useIntl();
  /**
   * Who could be holding it: everybody, with when each starts in this round and whether the
   * start has already dealt with them — the runner with a stray card is nearly always the one
   * being called, so the dialog puts those first.
   */
  const entries = React.useCallback(
    async (stageId: string) => {
      const [people, classes, checks] = await Promise.all([
        list<StartEntry>("competitors", 0),
        list<{ id: string; name?: string; free_start?: boolean }>("categories", 30_000),
        list<Check>("start_checks", 0),
      ]);
      const times = await startTimes(stageId, checks);
      const dealtWith = new Set(
        checks.filter((c) => c.stage_id === stageId && c.status).map((c) => String(c.competitor_id)),
      );
      return { people, classes, startsAt: times as Map<string, number>, dealtWith, now: secondsIntoRound(times.midnight) };
    },
    [list, startTimes],
  );

  /** Off the list of strays, if it is on it — a card from before the list existed is not. */
  const settleStray = React.useCallback(
    async (stranger: StrangerAtStart) => {
      const id = strangerId(stranger.stageId, stranger.card);
      const strays = await list<StrayCard>(STRAYS, 0);
      if (strays.some((s) => s.id === id)) await api.remove(STRAYS, id);
    },
    [api, list],
  );

  const answer = React.useCallback(
    async (stranger: StrangerAtStart, who: { competitorId: string } | { entry: NewStarter }) => {
      const checks = await list<Check>("start_checks", 0);
      const at = new Date().toISOString();
      if ("competitorId" in who) {
        const people = await list<StartEntry>("competitors", 0);
        const entry = people.find((p) => p.id === who.competitorId);
        if (!entry) throw new Error("that entry is no longer there");
        const id = `${stranger.stageId}-${entry.id}`;
        const before = checks.find((c) => c.id === id);
        const oldCard = String(entry.si_card ?? "");
        await api.operation(
          intl.formatMessage({
            defaultMessage: "Card changed at the start",
            description: "History label: an unknown card at the start given to an entered runner",
          }),
          async () => {
            await api.update("competitors", entry.id, { ...entry, si_card: stranger.card });
            await api.update("start_checks", id, {
              ...before,
              id,
              stage_id: stranger.stageId,
              competitor_id: entry.id,
              status: "started",
              at,
              new_card: stranger.card,
              old_card: oldCard,
            });
            await settleStray(stranger);
          }, "start.stranger_given_card",
        );
        return entry.name || [entry.last_name, entry.first_name].filter(Boolean).join(" ");
      }
      const classes = await list<{ id: string; free_start?: boolean }>("categories", 30_000);
      const free = classes.find((c) => c.id === who.entry.category_id)?.free_start === true;
      const now = secondsIntoRound(stranger.midnight);
      const minute = Math.max(0, Math.ceil((now - stranger.zero) / 60));
      await api.operation(
        intl.formatMessage({
          defaultMessage: "Runner entered at the start",
          description: "History label: a new entry made at the start for an unknown card",
        }),
        async () => {
          const created = await api.create<{ id: string }>("competitors", {
            ...who.entry,
            si_card: stranger.card,
          });
          const id = `${stranger.stageId}-${created.id}`;
          await api.update("start_checks", id, {
            id,
            stage_id: stranger.stageId,
            competitor_id: created.id,
            status: "started",
            at,
            ...(free ? {} : { start_minute: minute }),
          });
          await settleStray(stranger);
        }, "start.stranger_entered",
      );
      return [who.entry.last_name, who.entry.first_name].filter(Boolean).join(" ");
    },
    [api, list, intl, settleStray],
  );

  return { entries, answer };
}

/**
 * The card of the next runner due at the start and not yet ticked off — earliest drawn
 * minute first — for the demo reader, which plays the queue at the start the way the real
 * one would hear it. `null` when everybody drawn into the round has been dealt with.
 */
export function useNextStarter(eventId: string) {
  const { runs, list, roundNow, startTimes, id: eventKey } = useStartData(eventId);
  return React.useCallback(
    /**
     * The earliest runner already called and not yet dealt with. `early` asks instead for
     * somebody not called for at least another minute — the demo bringing a runner too soon.
     * `left` is everybody still to come, called or not, so a caller can tell "nobody due yet"
     * from "nobody left". `otherLane` asks for somebody whose class is not in the lane this
     * device serves — the demo bringing a runner to the wrong table — called or not.
     */
    async (options: { early?: boolean; otherLane?: boolean } = {}): Promise<{ card: string | null; left: number }> => {
      if (!runs) return { card: null, left: 0 };
      const stageId = await roundNow();
      if (!stageId) return { card: null, left: 0 };
      const [checks, entries] = await Promise.all([list<Check>("start_checks", 0), list<Entry>("competitors", 30_000)]);
      const dealtWith = new Set(
        checks.filter((c) => c.stage_id === stageId && c.status).map((c) => c.competitor_id),
      );
      const times = await startTimes(stageId, checks);
      const byId = new Map(entries.map((e) => [e.id, e]));
      const cardOf = (id: string) => String(byId.get(id)?.si_card ?? "").trim();
      const lead = rememberedLead() * 60;
      const now = secondsIntoRound(times.midnight);
      const waiting = [...times.entries()]
        .filter(([id]) => !dealtWith.has(id) && cardOf(id))
        .sort((a, b) => a[1] - b[1]);
      if (options.otherLane) {
        const served = lanesOn(await list<StartLane>("start_lanes", 0), stageId).find(
          (lane) => lane.id === rememberedLane(eventKey, stageId),
        );
        if (!served) return { card: null, left: 0 };
        const mine = new Set(served.category_ids ?? []);
        // Everybody not ticked off, the free starters too: they have no minute and are in `entries`.
        const others = entries.filter((e) => {
          const id = String(e.id ?? "");
          return id && !dealtWith.has(id) && cardOf(id) && !mine.has(classIn(e, stageId));
        });
        // Somebody already called first, so the question is the lane and not the clock.
        const called = others.find((e) => (times.get(String(e.id)) ?? -Infinity) - lead <= now);
        const pick = called ?? others[0];
        return { card: pick ? cardOf(String(pick.id)) : null, left: others.length };
      }
      const pick = waiting.find(([, at]) => (options.early ? at - lead > now + 60 : at - lead <= now));
      return { card: pick ? cardOf(pick[0]) : null, left: waiting.length };
    },
    [runs, list, roundNow, startTimes, eventKey],
  );
}

/** One runner the start is waiting for, as the clock-following demo start plays them. */
export interface QueuedStarter {
  competitorId: string;
  card: string;
  /** Start, seconds after the round's midnight. */
  startsAt: number;
  /** When the box calls them: the start less the lead. */
  calledAt: number;
}

/**
 * The round's start as it stands: everybody drawn with a card and not yet dealt with, and
 * the clock on the same scale — seconds after the round's midnight on this device. For the
 * demo start that brings runners to the line when their minute comes round.
 */
export function useStartQueue(eventId: string) {
  const { runs, list, roundNow, startTimes } = useStartData(eventId);
  return React.useCallback(async (): Promise<{
    stageId: string | null;
    now: number;
    waiting: QueuedStarter[];
  }> => {
    if (!runs) return { stageId: null, now: 0, waiting: [] };
    const stageId = await roundNow();
    if (!stageId) return { stageId: null, now: 0, waiting: [] };
    const [checks, entries] = await Promise.all([list<Check>("start_checks", 0), list<Entry>("competitors", 30_000)]);
    const dealtWith = new Set(checks.filter((c) => c.stage_id === stageId && c.status).map((c) => c.competitor_id));
    const times = await startTimes(stageId, checks);
    const byId = new Map(entries.map((e) => [e.id, e]));
    const lead = rememberedLead() * 60;
    const waiting: QueuedStarter[] = [];
    for (const [id, startsAt] of times) {
      const card = String(byId.get(id)?.si_card ?? "").trim();
      // No card is nobody to hold one to the box: a vacant place, or an entry still unfinished.
      if (dealtWith.has(id) || !card) continue;
      waiting.push({ competitorId: id, card, startsAt, calledAt: startsAt - lead });
    }
    waiting.sort((a, b) => a.startsAt - b.startsAt);
    return { stageId, now: secondsIntoRound(times.midnight), waiting };
  }, [runs, list, roundNow, startTimes]);
}

/**
 * Ticks a card off and says what happened, in a notice the person at the start can read off
 * the screen while the runner is still in front of them: who it was, that they were already
 * ticked, or that no entry holds the card.
 */
export function useStartTicksWithNotice(eventId: string) {
  const tick = useStartTicks(eventId);
  const intl = useIntl();
  const { enqueueSnackbar } = useSnackbar();
  return React.useCallback(
    async (card: string): Promise<StartTick | null> => {
      let result: StartTick | null;
      try {
        result = await tick(card);
      } catch (e) {
        enqueueSnackbar(requestErrorText(e, intl), { variant: "error" });
        return null;
      }
      if (!result) return null;
      journal(
        "station",
        {
          mode: "start",
          card: result.card,
          outcome: result.kind,
          ...("competitorId" in result ? { competitor_id: result.competitorId } : {}),
          ...("stageId" in result ? { stage_id: result.stageId } : {}),
        },
        eventId,
      );
      // Somebody decides about an early runner, and about a card nobody holds, in a dialog
      // rather than a notice.
      if (result.kind === "early") {
        askAboutEarly(result);
        return result;
      }
      if (result.kind === "unknown") {
        askAboutStranger(result);
        return result;
      }
      // Late is said, not decided: the drawn minute stands unless the start gives them a new
      // one, which is a Late start on the Start check screen.
      const late = result.kind === "started" && result.lateBy > 0;
      const say = {
        started: () =>
          result.kind === "started" && late
            ? intl.formatMessage(
                {
                  defaultMessage: "Started {minutes} min late: {name} ({card}), due at {time}",
                  description: "Notice: a card at the start ticked off a runner whose start minute had passed",
                },
                { minutes: result.lateBy, name: result.name, card: result.card, time: result.startsAt ?? "" },
              )
            : intl.formatMessage(
                { defaultMessage: "Started: {name} ({card})", description: "Notice: a card at the start ticked its runner off" },
                { name: result.kind === "started" ? result.name : "", card: result.card },
              ),
        already: () =>
          intl.formatMessage(
            { defaultMessage: "Already started: {name} ({card})", description: "Notice: a card at the start whose runner was already ticked" },
            { name: result.kind === "already" ? result.name : "", card: result.card },
          ),
        no_round: () =>
          intl.formatMessage({
            defaultMessage: "This event has no round to start yet",
            description: "Notice: a card at the start on an event with no stages",
          }),
      }[result.kind]();
      enqueueSnackbar(say, {
        variant: result.kind === "started" && !late ? "success" : result.kind === "already" ? "info" : "warning",
      });
      return result;
    },
    [tick, intl, enqueueSnackbar, eventId],
  );
}
