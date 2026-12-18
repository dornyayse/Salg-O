import { useEffect, useRef } from "react";

import { useStateFrom } from "@/lib/useStateFrom";
import { journal } from "@/lib/journal";

import type { Backend } from "./client";
import { type ReadoutPunch, type SiReadout, useSyncReadouts } from "./readouts";
import { familyFromNumber } from "@/lib/sportident";

import { type SiCard, type SiCardPunch, useStationStatus } from "./station";
import { useBrowserStation } from "./browserStation";
import { hexId } from "@/lib/randomId";

/**
 * Cards read on this machine's station, recorded onto the event that is open.
 *
 * The station belongs to a machine and a readout belongs to an event, so something has to
 * join them, and the honest answer is the event somebody has open: it is the one they are
 * running, and it is the only thing on this screen that knows whether the race lives in
 * the cloud or on this machine. Both work — the readout goes to whichever API the event is
 * being read from.
 *
 * # Why it cannot double-record
 *
 * Every page with the event open does this, which is the point — the laptop at the finish
 * and a phone at the download tent are both watching the same station — and it means the
 * same card read gets posted more than once. That is safe by construction rather than by
 * arrangement: the server files readouts under a fingerprint of the card number and every
 * punch (`steel_event::SiReadout::fingerprint`), so the second arrival of one read is
 * recognised as the same read and collapses into the first. Two *different* reads of the
 * same card — cleared and run again — have different fingerprints and are both kept.
 *
 * # What it does not do
 *
 * Nothing here retries. A read the server refuses — the event is not taking cards, or this
 * person may not record — is not posted again on the next poll, because a loop that keeps
 * pushing a refused card at a closed finish is worse than the silence. The station's own
 * feed still has it, and it is still on the card. A read that met a loan, or no answer at
 * all, is not refused: `useSyncReadouts` queues it, and the outbox sends it until it lands.
 */
/**
 * **Where this window's recording of `eventId` starts**: the station's newest event when the
 * competition was opened here, so what the station read before — for another competition, or
 * for none — is not posted into this one. Kept per window (`sessionStorage`), so reloading
 * the same competition mid-race keeps its mark and still catches up on what it missed;
 * opening another competition takes a new mark. By the station's own clock, never the
 * page's: a phone at the venue keeps its own time.
 *
 * Returns `undefined` until the first look at the station, when nothing may be recorded.
 */
function useRecordingFrom(source: string, eventId: string, ats: string[] | undefined): string | undefined {
  const key = `steel:station-from:${source}`;
  // Taken once per competition, the first time the station has been looked at: what this
  // window kept for it, else the station's newest event then. Not taken again as more arrive.
  const ready = Boolean(eventId) && ats !== undefined;
  const [mark] = useStateFrom<string | undefined>(ready ? markFor(key, eventId, ats ?? []) : undefined, ready ? eventId : "");
  useEffect(() => {
    if (!ready || mark === undefined) return;
    try {
      window.sessionStorage.setItem(key, JSON.stringify({ eventId, at: mark }));
    } catch {
      // Kept for this page only.
    }
  }, [ready, key, eventId, mark]);
  return mark;
}

/** The mark this window kept for `eventId`, or the newest of `ats` when it kept none. */
function markFor(key: string, eventId: string, ats: string[]): string {
  type Held = { eventId?: string; at?: string } | null;
  let held: Held = null;
  try {
    held = JSON.parse(window.sessionStorage.getItem(key) ?? "null") as Held;
  } catch {
    held = null;
  }
  return held?.eventId === eventId && typeof held.at === "string"
    ? held.at
    : ats.reduce((newest, at) => (Date.parse(at) > Date.parse(newest || "0") ? at : newest), "");
}

/** Whether a station event came after the mark — see [`useRecordingFrom`]. */
const after = (at: string, mark: string) => mark === "" || Date.parse(at) > Date.parse(mark);

export function useRecordStationReads(
  eventId: string,
  enabled: boolean,
  backend: Backend = "online",
  /**
   * In start mode (`api/stationMode`), a card arriving is a runner at the start: handed here
   * by number the moment it lands, and nothing is stored as a read — the card has no run on
   * it yet.
   */
  atTheStart?: (card: string) => void,
) {
  const status = useStationStatus(enabled);
  const sync = useSyncReadouts(backend);
  // What has already been sent, by the moment the station recorded it — which is unique
  // per event and survives the ring dropping older ones.
  const sent = useRef(new Set<string>());

  const events = status.data?.events;
  const mark = useRecordingFrom("machine", eventId, events?.map((e) => e.at));
  useEffect(() => {
    if (!enabled || !eventId || !events || mark === undefined) return;

    for (const event of events) {
      if (sent.current.has(event.at)) continue;
      // Read before this competition was opened here: another competition's, or nobody's.
      if (!after(event.at, mark)) continue;
      if (atTheStart) {
        if (event.type !== "card_inserted" || event.number === undefined) continue;
        sent.current.add(event.at);
        journal("station", { mode: "start", source: "station", card: String(event.number), station_at: event.at }, eventId);
        atTheStart(String(event.number));
        continue;
      }
      if (event.type !== "card_read" || !event.card) continue;
      sent.current.add(event.at);
      journal("station", { mode: "readout", source: "station", card: String(event.card.number), station_at: event.at }, eventId);
      sync.mutate({ eventId, readouts: [readoutFromCard(event.card, new Date(event.at))] });
    }

    // The station keeps the last minute or so; this set would otherwise grow for as long
    // as the page is open. Anything dropped from the ring can never arrive again.
    if (sent.current.size > 512) {
      const keep = new Set(events.map((e) => e.at));
      sent.current = new Set([...sent.current].filter((at) => keep.has(at)));
    }
    // `sync` is a stable mutation object; including it would re-run this on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [events, eventId, enabled, mark, Boolean(atTheStart)]);

  return sync;
}

/**
 * Cards read on a station **this browser** drives (`api/browserStation`), recorded onto the
 * event that is open — the same as [`useRecordStationReads`] for a machine's station, and
 * through the same mutation, so the round gate, the outbox and the duplicate fingerprint all
 * apply. At the start a card ticks its runner instead, by the number it was inserted as.
 */
export function useRecordBrowserStationReads(
  eventId: string,
  enabled: boolean,
  atTheStart?: (card: string) => void,
) {
  const station = useBrowserStation();
  const sync = useSyncReadouts("online");
  const sent = useRef(new Set<string>());
  const mark = useRecordingFrom("browser", eventId, station.events.map((e) => e.at));
  useEffect(() => {
    if (!enabled || !eventId || mark === undefined) return;
    for (const { at, event } of station.events) {
      const key = `${at}:${event.type}`;
      if (sent.current.has(key)) continue;
      if (!after(at, mark)) continue;
      if (atTheStart) {
        if (event.type !== "card_inserted") continue;
        sent.current.add(key);
        journal("station", { mode: "start", source: "browser", card: String(event.number), station_at: at }, eventId);
        atTheStart(String(event.number));
        continue;
      }
      if (event.type !== "card_read") continue;
      sent.current.add(key);
      journal("station", { mode: "readout", source: "browser", card: String(event.card.number), station_at: at }, eventId);
      sync.mutate({ eventId, readouts: [readoutFromCard(event.card, new Date(at))] });
    }
    // `sync` is a stable mutation object; including it would re-run this on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [station.events, eventId, enabled, mark, Boolean(atTheStart)]);
}

/**
 * A decoded card as the readout the event stores — mirrors
 * `steel_event::SiReadout::from_card`, including the order: clear, check, start, the
 * controls in card order, then finish. A punch with no time is not a punch.
 */
export function readoutFromCard(card: SiCard, readAt: Date = new Date()): SiReadout {
  const punches: ReadoutPunch[] = [];
  for (const special of [card.clear, card.check, card.start]) {
    const punch = readoutPunch(special);
    if (punch) punches.push(punch);
  }
  for (const control of card.punches) {
    const punch = readoutPunch(control);
    if (punch) punches.push(punch);
  }
  const finish = readoutPunch(card.finish);
  if (finish) punches.push(finish);
  if (familyFromNumber(card.number) === "si5") {
    const at = secondsOfDay(Number.isNaN(readAt.getTime()) ? new Date() : readAt);
    for (const punch of punches) punch.timestamp = onTheRaceClock(punch.timestamp, at);
  }

  return {
    id: hexId(),
    card_number: String(card.number),
    punches,
    ...(card.battery ? { card_battery: { millivolts: card.battery.millivolts ?? null, low: card.battery.low } } : {}),
  };
}

/** One punch, or nothing when it carries no time — mirrors `ReadoutPunch::from_si`. */
function readoutPunch(punch: SiCardPunch | null | undefined): ReadoutPunch | null {
  if (!punch || punch.time_of_day === null || punch.time_of_day === undefined) return null;
  return { timestamp: punch.time_of_day, control: controlOf(punch) };
}

/** The control a punch names — mirrors `steel_event::readout::control_string`. */
function controlOf(punch: SiCardPunch): string {
  switch (punch.kind) {
    case "Start":
      return "START";
    case "Finish":
      return "FINISH";
    case "Check":
      return "CHECK";
    case "Clear":
      return "CLEAR";
    default:
      return String(punch.code);
  }
}

const HALF_DAY = 12 * 3600;
/** A station clock a few minutes ahead of this device's still lands on the right half. */
const CLOCK_GRACE = 15 * 60;

/**
 * An SI5 time on the clock the race runs on.
 *
 * An SI5 keeps a 12-hour clock with no AM/PM, so 12:03 reads back as 00:03 — a run across
 * noon finished twelve hours before it started, and one begun after noon was timed against
 * a start eleven hours later. The card was punched within the half-day before it was read,
 * so each time is the later of its two readings that is not after the read. Done here, on
 * the device beside the station, because this is where the race's clock is: the server
 * that stores the read may be in another time zone.
 */
export function onTheRaceClock(seconds: number, readAtSecondsOfDay: number): number {
  if (seconds < 0 || seconds >= HALF_DAY) return seconds;
  const afternoon = seconds + HALF_DAY;
  return afternoon <= readAtSecondsOfDay + CLOCK_GRACE ? afternoon : seconds;
}

function secondsOfDay(at: Date): number {
  return at.getHours() * 3600 + at.getMinutes() * 60 + at.getSeconds();
}
