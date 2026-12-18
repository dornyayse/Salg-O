import * as React from "react";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { READOUTS, mirroredDocs } from "@/api/eventSync";
import { type SiReadout, usePunchReadout, useShiftHalfDay } from "@/api/readouts";
import { familyFromNumber } from "@/lib/sportident";

import { useFormatHost } from "./context";
import { Cell, Empty, Row, Table, timeOfDay } from "./table";

/** One punch, as `steel_event::ReadoutPunch` serialises it. */
interface Punch {
  /** Seconds since midnight. `steel_si` has already folded the card's PM bit in. */
  timestamp?: number;
  /** A control code such as "31", or START / CHECK / CLEAR / FINISH. */
  control?: string;
}

/** The markers that are not a control on a course. */
const MARKERS = new Set(["START", "CHECK", "CLEAR", "FINISH"]);

/** `m:ss`, or `h:mm:ss` once there is an hour to show. Blank for nothing to show. */
function asSplit(seconds: number | null): string {
  if (seconds == null) return "—";
  const whole = Math.max(0, Math.floor(seconds));
  const mm = Math.floor(whole / 60) % 60;
  const ss = whole % 60;
  const hh = Math.floor(whole / 3600);
  const pad = (n: number) => String(n).padStart(2, "0");
  return hh > 0 ? `${hh}:${pad(mm)}:${pad(ss)}` : `${mm}:${pad(ss)}`;
}

/**
 * What is actually on the card, punch by punch.
 *
 * Every screen above this one shows a *reading* of a card — a time, a place, a verdict of
 * OK or MP — and each of those is the format's arithmetic over this list. When somebody
 * disputes one, or when a result is inexplicable, the argument is only ever settled by the
 * punches themselves: which controls, in which order, at what time on the clock.
 *
 * So this shows them raw and adds nothing that is not on the card. The two derived columns
 * are the two subtractions a person would otherwise do on paper — the leg since the
 * previous punch, and the elapsed time since the start — and both are computed from the
 * punch list alone rather than from the result, so a card whose result the format refused
 * to compute still explains itself here.
 *
 * **Order is the card's order, never sorted.** An SI card records punches in the sequence
 * they were made, and that sequence *is* the evidence: two controls visited the wrong way
 * round is precisely the mispunch somebody is here to look at, and a list helpfully put
 * into time order would hide it.
 *
 * Splits are shown against the previous punch of any kind, including CHECK and CLEAR,
 * because those are punches that happened and pretending otherwise would make the times
 * not add up. A leg that comes out negative — which on a card whose clock is not what the
 * station's was can happen — is left as a dash rather than shown as a number that is
 * wrong.
 */
export function PunchesDialog({
  card,
  punches,
  readoutId,
  onMoved,
  onClose,
}: {
  card: string;
  punches: Punch[];
  /** The read these are, for moving an SI5 half a day (`HalfDayButtons`). */
  readoutId?: string;
  onMoved?: (punches: Punch[]) => void;
  onClose: () => void;
}) {
  const { t } = useFormatHost();

  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      {/* Wider than the default, which is sized for a form: this is five columns of
          figures, and wrapping them would defeat reading down one. */}
      <DialogContent className="max-w-2xl">
        <DialogHeader>
          <DialogTitle>
            {t("The punches on card {card}", { card: card || "—" })}
          </DialogTitle>
          <DialogDescription>
            {t(
              "Exactly what the card recorded, in the order it recorded it. The leg and elapsed columns are worked out from these times and from nothing else.",
            )}
          </DialogDescription>
        </DialogHeader>
        {readoutId ? <HalfDayButtons readoutId={readoutId} card={card} onMoved={onMoved} /> : null}
        {readoutId ? <HandPunches readoutId={readoutId} /> : null}

        {punches.length === 0 ? (
          <Empty>{t("This card carries no punches at all.")}</Empty>
        ) : (
          // Its own scroll box: a long course is forty controls and the dialog should not
          // grow past the screen and take its own heading with it.
          <div className="max-h-[60vh] overflow-y-auto">
            <PunchTable punches={punches} />
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}

/**
 * The card's punches as a table, in the card's order — the body of {@link PunchesDialog}, and
 * of anywhere else a read has to explain itself, such as the list of reads nobody claims.
 */
export function PunchTable({ punches, compact = false }: { punches: Punch[]; compact?: boolean }) {
  const { t } = useFormatHost();
  // The clock the elapsed column counts from: the card's own START if it punched one, and
  // otherwise the first punch on it. A card with no start punch still deserves the column
  // — the runner who started on a whistle has an elapsed time, just not one this card can
  // prove.
  const zero = React.useMemo(() => {
    const start = punches.find((p) => p.control === "START");
    return (start ?? punches[0])?.timestamp ?? null;
  }, [punches]);

  if (punches.length === 0) return <Empty>{t("This card carries no punches at all.")}</Empty>;
  return (
    <Table
        head={[
          // Not translated, because it is not a word.
          { label: "#", numeric: true },
          t("Control"),
          t("Time"),
          { label: t("Leg"), numeric: true },
          // Beside a form there is room for the leg, not for both subtractions.
          ...(compact ? [] : [{ label: t("Elapsed"), numeric: true }]),
        ]}
      >
        {punches.map((punch, index) => {
          const previous = punches[index - 1]?.timestamp;
          const at = punch.timestamp;
          const leg =
            at == null || previous == null || at < previous
              ? null
              : at - previous;
          const elapsed =
            at == null || zero == null || at < zero ? null : at - zero;
          const marker = MARKERS.has(punch.control ?? "");
          return (
            <Row key={index}>
              <Cell numeric muted>
                {/* Markers are not controls, so they are not numbered: counting
                    CHECK as leg 1 would make every number on the sheet disagree
                    with the control descriptions in somebody's hand. */}
                {marker
                  ? "—"
                  : punches
                      .slice(0, index + 1)
                      .filter((p) => !MARKERS.has(p.control ?? "")).length}
              </Cell>
              <Cell mono className={marker ? "" : "font-medium"} muted={marker}>
                {punch.control || "—"}
              </Cell>
              <Cell mono>{timeOfDay(at ?? null)}</Cell>
              <Cell numeric mono muted={leg == null}>
                {asSplit(leg)}
              </Cell>
              {compact ? null : (
                <Cell numeric mono muted={elapsed == null}>
                  {asSplit(elapsed)}
                </Cell>
              )}
            </Row>
          );
        })}
      </Table>
  );
}

/** Pulls the punch list off a grid row, which carries it whole for exactly this. */
export function punchesOf(row: Record<string, unknown>): Punch[] {
  const punches = row.punches;
  return Array.isArray(punches) ? (punches as Punch[]) : [];
}

/**
 * Twelve hours back or forward, for an SI5 read only.
 *
 * An SI5 keeps a 12-hour clock with no AM/PM, so which half of the day its punches belong to is
 * decided when the card is read (`api/stationReads.ts`), from when it was read. A card read the
 * next morning, or on a device whose clock is wrong, lands in the wrong half: a run twelve hours
 * long, or one that finished before it started. This moves every punch on the read at once,
 * and the opposite button undoes it. Nothing for any other card, whose punches carry their own
 * AM/PM, or for somebody who may not record reads.
 */
export function HalfDayButtons({
  readoutId,
  card,
  onMoved,
}: {
  readoutId: string;
  card: string;
  /** The read's punches as they are now, for a view holding its own copy. */
  onMoved?: (punches: Punch[]) => void;
}) {
  const { event, can, t } = useFormatHost();
  const shift = useShiftHalfDay();
  if (!can.record || familyFromNumber(Number(card)) !== "si5") return null;
  const move = (forward: boolean) =>
    shift.mutate(
      { eventId: event.id, readoutId, forward },
      { onSuccess: (read) => onMoved?.(read.punches as Punch[]) },
    );
  return (
    <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
      <span>{t("SI5: twelve-hour clock")}</span>
      <Button type="button" variant="outline" size="sm" disabled={shift.isPending} onClick={() => move(false)}>
        {t("−12 hours")}
      </Button>
      <Button type="button" variant="outline" size="sm" disabled={shift.isPending} onClick={() => move(true)}>
        {t("+12 hours")}
      </Button>
      {shift.isError ? <span className="text-destructive">{t("Could not move the times.")}</span> : null}
    </div>
  );
}

/** `hh:mm:ss` typed in, as seconds after midnight; null for anything else. */
function secondsOf(text: string): number | null {
  const parts = text.trim().split(":").map((p) => Number(p));
  if (parts.length < 2 || parts.length > 3 || parts.some((n) => !Number.isInteger(n) || n < 0)) return null;
  const [h, m, s = 0] = parts;
  if (h > 23 || m > 59 || s > 59) return null;
  return h * 3600 + m * 60 + s;
}

/**
 * A start or a finish given **by hand**, for the read these punches came from: a free start
 * whose runner forgot the start unit, a finish that was not set up yet. The card's punches are
 * kept as they were; the round reads the hand-given time in their place
 * (`usePunchReadout`). Somebody who may not record reads sees nothing.
 */
export function HandPunches({
  readoutId,
  onChanged,
}: {
  readoutId: string;
  /** The read as it now stands, for a view holding its own copy. */
  onChanged?: (read: SiReadout) => void;
}) {
  const { event, can, t } = useFormatHost();
  const punch = usePunchReadout();
  const held = (mirroredDocs<SiReadout>(event.id, READOUTS) ?? []).find((r) => r.id === readoutId);
  const given = (control: string) => held?.added_punches?.find((p) => p.control === control)?.timestamp;
  const [typed, setTyped] = React.useState<Record<string, string>>({});
  if (!can.record) return null;

  const row = (control: "START" | "FINISH", label: string) => {
    const current = given(control);
    const value = typed[control] ?? (current == null ? "" : timeOfDay(current));
    const seconds = secondsOf(value);
    const save = (timestamp: number | null) =>
      punch.mutate(
        { eventId: event.id, readoutId, control, timestamp },
        {
          onSuccess: (read) => {
            setTyped((was) => ({ ...was, [control]: timestamp == null ? "" : timeOfDay(timestamp) }));
            onChanged?.(read);
          },
        },
      );
    return (
      <div className="flex flex-wrap items-center gap-2" key={control}>
        <span className="w-28">{label}</span>
        <Input
          className="h-8 w-28 font-mono"
          placeholder="hh:mm:ss"
          value={value}
          onChange={(e) => setTyped((was) => ({ ...was, [control]: e.currentTarget.value }))}
        />
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={punch.isPending || seconds == null || seconds === current}
          onClick={() => seconds != null && save(seconds)}
        >
          {t("Save")}
        </Button>
        {current != null ? (
          <Button type="button" variant="ghost" size="sm" disabled={punch.isPending} onClick={() => save(null)}>
            {t("Remove")}
          </Button>
        ) : null}
      </div>
    );
  };

  return (
    <div className="grid gap-1.5 text-xs text-muted-foreground">
      {row("START", t("Start time by hand"))}
      {row("FINISH", t("Finish time by hand"))}
      <span>{t("In place of the card's own. The card's punches stay as they were.")}</span>
      {punch.isError ? <span className="text-destructive">{t("Could not save the time.")}</span> : null}
    </div>
  );
}
