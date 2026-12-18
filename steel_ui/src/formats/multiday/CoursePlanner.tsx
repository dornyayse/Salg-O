import { MaximizeIcon, MinusIcon, PlusIcon, XIcon } from "lucide-react";
import { useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";
import type { CourseItem } from "./CourseEditor";
import {
  addBlock,
  addOption,
  type Edit,
  legsOf,
  listsOf,
  type Place,
  removeFrom,
  removeItem,
  removeOption,
  SPINE,
  type Target,
} from "./courseShape";

/** One control of the stage's course file — `iof::IofControl`. */
export interface Placed extends Place {
  code: string;
  kind: string;
}

/** A variation's colour, by its letter: the same on the drawing, in the blocks and in the list. */
const COLOURS = ["#7c3aed", "#d97706", "#0284c7", "#059669", "#e11d48", "#65a30d", "#c026d3", "#475569"];
export const colourOf = (letter: string) => COLOURS[(letter.charCodeAt(0) - 65 + COLOURS.length * 4) % COLOURS.length];

interface View {
  x: number;
  y: number;
  w: number;
  h: number;
}

function around(points: Place[]): View {
  const xs = points.map((p) => p.x);
  const ys = points.map((p) => -p.y);
  const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const pad = Math.max(60, (x1 - x0) * 0.08, (y1 - y0) * 0.08);
  return { x: x0 - pad, y: y0 - pad, w: x1 - x0 + 2 * pad, h: y1 - y0 + 2 * pad };
}

/**
 * **The course on the ground**: every control of the stage's course file where it is, the legs of
 * this course between them, a line for each way through a block of variations. No map is drawn and
 * none is needed: what is judged here is how the variations compare. Pressing a control puts it into
 * the part of the course chosen beside the drawing.
 */
export function CourseDrawing({ places, start, finish, items, only, onPress }: {
  places: Placed[];
  start?: Place;
  finish?: Place;
  items: CourseItem[];
  /** A variation's controls, to show alone. */
  only?: string[];
  onPress?: (code: string) => void;
}) {
  const { t } = useFormatHost();
  const byCode = new Map(places.map((p) => [p.code, p]));
  const placeOf = (code: string) => byCode.get(code);
  const legs = legsOf(items, placeOf, start, finish);
  const alone = only ? legsOf(only.map((control) => ({ control })), placeOf, start, finish) : null;
  const used = new Set(items.flatMap((item) => ("control" in item ? [item.control] : listsOf(item).flatMap(([, list]) => list))));
  const collecting = new Set(items.flatMap((item) => ("collect" in item ? item.collect : [])));
  const onIt = [...places.filter((p) => used.has(p.code)), ...(used.size > 0 ? [start, finish].filter((p) => p !== undefined) : [])];
  const whole = around(places);
  const controls = places.filter((p) => p.kind !== "Start" && p.kind !== "Finish");
  const [view, setView] = useState<View>(() => (onIt.length > 2 ? around(onIt) : whole));
  const drag = useRef<{ x: number; y: number; view: View } | null>(null);
  const zoom = (by: number) =>
    setView((v) => ({ x: v.x + (v.w * (1 - by)) / 2, y: v.y + (v.h * (1 - by)) / 2, w: v.w * by, h: v.h * by }));
  // Symbols keep their size on the screen, whatever is in view.
  const u = Math.max(view.w, view.h * 1.2) / 100;
  const line = (leg: { from: Place; to: Place }) => {
    const [dx, dy] = [leg.to.x - leg.from.x, leg.to.y - leg.from.y];
    const length = Math.hypot(dx, dy) || 1;
    const gap = Math.min(1.7 * u, length / 3);
    return {
      x1: leg.from.x + (dx / length) * gap,
      y1: -(leg.from.y + (dy / length) * gap),
      x2: leg.to.x - (dx / length) * gap,
      y2: -(leg.to.y - (dy / length) * gap),
    };
  };
  return (
    <div className="relative min-h-80 min-w-0 overflow-hidden rounded-md border bg-card lg:min-h-[26rem]">
      <svg
        viewBox={`${view.x} ${view.y} ${view.w} ${view.h}`}
        className="block h-80 w-full touch-none select-none lg:h-[26rem]"
        role="group"
        aria-label={t("The course's controls")}
        onPointerDown={(e) => {
          drag.current = { x: e.clientX, y: e.clientY, view };
        }}
        onPointerMove={(e) => {
          const from = drag.current;
          if (!from || Math.hypot(e.clientX - from.x, e.clientY - from.y) < 4) return;
          const box = e.currentTarget.getBoundingClientRect();
          const scale = Math.max(from.view.w / box.width, from.view.h / box.height);
          setView({ ...from.view, x: from.view.x - (e.clientX - from.x) * scale, y: from.view.y - (e.clientY - from.y) * scale });
        }}
        onPointerUp={(e) => {
          const from = drag.current;
          drag.current = null;
          if (!from || !onPress || Math.hypot(e.clientX - from.x, e.clientY - from.y) >= 4) return;
          // The nearest control, where several are under one finger.
          const inverse = e.currentTarget.getScreenCTM()?.inverse();
          if (!inverse) return;
          const at = new DOMPoint(e.clientX, e.clientY).matrixTransform(inverse);
          const near = controls
            .map((c) => ({ code: c.code, away: Math.hypot(c.x - at.x, -c.y - at.y) }))
            .sort((a, b) => a.away - b.away)[0];
          if (near && near.away <= 3 * u) onPress(near.code);
        }}
        onPointerLeave={() => {
          drag.current = null;
        }}
      >
        {legs.map((leg, i) => (
          <line
            key={i}
            {...line(leg)}
            stroke={leg.letter ? colourOf(leg.letter) : "#a21caf"}
            strokeWidth={0.35 * u}
            strokeDasharray={leg.loose ? `${u} ${0.8 * u}` : undefined}
            opacity={alone ? 0.18 : 0.9}
          />
        ))}
        {alone?.map((leg, i) => <line key={`a${i}`} {...line(leg)} stroke="#a21caf" strokeWidth={0.6 * u} />)}
        {start ? (
          <path
            d={`M ${start.x} ${-start.y - 1.8 * u} l ${1.6 * u} ${2.7 * u} h ${-3.2 * u} z`}
            fill="none"
            stroke="#a21caf"
            strokeWidth={0.35 * u}
          />
        ) : null}
        {finish ? (
          <g fill="none" stroke="#a21caf" strokeWidth={0.35 * u}>
            <circle cx={finish.x} cy={-finish.y} r={1.1 * u} />
            <circle cx={finish.x} cy={-finish.y} r={1.6 * u} />
          </g>
        ) : null}
        {controls.map((p) => {
            const mine = used.has(p.code);
            return (
              <g
                key={p.code}
                role={onPress ? "button" : undefined}
                tabIndex={onPress ? 0 : undefined}
                aria-label={t("Control {code}", { code: p.code })}
                className={cn("outline-none", onPress && "cursor-pointer focus-visible:[&_circle]:fill-primary/30")}
                onKeyDown={(e) => {
                  if (e.key !== "Enter" && e.key !== " ") return;
                  e.preventDefault();
                  onPress?.(p.code);
                }}
              >
                <circle
                  cx={p.x}
                  cy={-p.y}
                  r={1.4 * u}
                  fill={collecting.has(p.code) ? "#f59e0b33" : "transparent"}
                  className={mine ? "" : "stroke-muted-foreground/50"}
                  stroke={mine ? "#a21caf" : undefined}
                  strokeWidth={(mine ? 0.35 : 0.2) * u}
                />
                <text
                  x={p.x + 1.8 * u}
                  y={-p.y - 1.2 * u}
                  fontSize={2.3 * u}
                  className={mine ? "fill-foreground font-semibold" : "fill-muted-foreground"}
                >
                  {p.code}
                </text>
              </g>
            );
          })}
      </svg>
      <div className="absolute top-2 right-2 flex gap-1">
        <Button type="button" size="icon" variant="outline" className="size-8" aria-label={t("Closer")} onClick={() => zoom(0.75)}>
          <PlusIcon />
        </Button>
        <Button type="button" size="icon" variant="outline" className="size-8" aria-label={t("Further")} onClick={() => zoom(1.33)}>
          <MinusIcon />
        </Button>
        <Button type="button" size="icon" variant="outline" className="size-8" aria-label={t("All the controls")} onClick={() => setView(whole)}>
          <MaximizeIcon />
        </Button>
      </div>
    </div>
  );
}

/**
 * **The course as its parts**, each a place the next control can go to: the main line after any
 * control, a way through a block, the shared controls of a collecting block. What is chosen is
 * ringed; a block is added there too.
 */
export function CourseParts({ items, target, lengths, onEdit, onTarget }: {
  items: CourseItem[];
  target: Target;
  /** How long each way through a block is, by the block's place in the course. */
  lengths: Record<number, Record<string, number | null>>;
  onEdit: (edit: Edit) => void;
  onTarget: (target: Target) => void;
}) {
  const { t } = useFormatHost();
  const isAfter = (at: number) => "after" in target && target.after === at;
  const isIn = (item: number, part: string) => "item" in target && target.item === item && target.part === part;
  const ring = "ring-2 ring-primary ring-offset-1 ring-offset-background";
  const partName = (item: CourseItem, part: string) =>
    "variation" in item ? part : part === SPINE ? t("in order") : "collect" in item ? t("anybody, any time") : t("any order");
  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap items-center gap-1.5">
        <button
          type="button"
          aria-pressed={isAfter(-1)}
          onClick={() => onTarget({ after: -1 })}
          className={cn("cursor-pointer rounded border border-dashed px-1.5 py-0.5 text-xs text-muted-foreground", isAfter(-1) && ring)}
        >
          {t("Start")}
        </button>
        {items.map((item, at) => {
          if ("control" in item) {
            return (
              <button
                key={at}
                type="button"
                aria-pressed={isAfter(at)}
                onClick={() => onTarget({ after: at })}
                className={cn("cursor-pointer rounded border bg-card px-1.5 py-0.5 font-mono text-xs", isAfter(at) && ring)}
              >
                {item.control}
              </button>
            );
          }
          const options = "variation" in item;
          const known = Object.values(lengths[at] ?? {}).filter((n): n is number => n != null);
          const shortest = known.length > 0 ? Math.min(...known) : null;
          return (
            <div key={at} className={cn("grid gap-1 rounded-md border-2 p-1.5", options ? "border-violet-400 dark:border-violet-500" : "border-dashed border-amber-400 dark:border-amber-500")}>
              {listsOf(item).map(([part, controls]) => {
                const length = lengths[at]?.[part];
                return (
                  <div key={part} className="flex flex-wrap items-center gap-1">
                    <button
                      type="button"
                      aria-pressed={isIn(at, part)}
                      onClick={() => onTarget({ item: at, part })}
                      className={cn("min-w-6 cursor-pointer rounded px-1.5 py-0.5 text-xs", options ? "font-bold text-white" : "border text-muted-foreground", isIn(at, part) && ring)}
                      style={options ? { backgroundColor: colourOf(part) } : undefined}
                    >
                      {partName(item, part)}
                    </button>
                    {controls.map((code, i) => (
                      <button
                        key={code}
                        type="button"
                        title={t("Take {code} out", { code })}
                        onClick={() => onEdit(removeFrom(items, at, part, i))}
                        className="group inline-flex cursor-pointer items-center gap-0.5 rounded border bg-card px-1.5 py-0.5 font-mono text-xs"
                      >
                        {code}
                        <XIcon className="size-3 text-muted-foreground group-hover:text-destructive" aria-hidden />
                      </button>
                    ))}
                    {controls.length === 0 ? <span className="text-xs text-muted-foreground">—</span> : null}
                    {options && length != null ? (
                      <span className="ml-1 text-xs text-muted-foreground tabular-nums">
                        {length} m{shortest !== null && length > shortest ? ` (+${length - shortest})` : ""}
                      </span>
                    ) : null}
                    {options && listsOf(item).length > 2 ? (
                      <button type="button" className="cursor-pointer text-muted-foreground hover:text-destructive" aria-label={t("Take variation {letter} out", { letter: part })} onClick={() => onEdit(removeOption(items, at, part))}>
                        <XIcon className="size-3" aria-hidden />
                      </button>
                    ) : null}
                  </div>
                );
              })}
              <div className="flex items-center gap-2 text-xs">
                {options ? (
                  <button type="button" className="cursor-pointer underline" onClick={() => onEdit(addOption(items, at))}>
                    {t("Another way")}
                  </button>
                ) : null}
                <button type="button" className="cursor-pointer underline" onClick={() => onTarget({ after: at })} aria-pressed={isAfter(at)}>
                  {isAfter(at) ? t("continuing here") : t("Continue after it")}
                </button>
                <button type="button" className="ml-auto cursor-pointer text-muted-foreground underline hover:text-destructive" onClick={() => onEdit(removeItem(items, at))}>
                  {t("Take the block out")}
                </button>
              </div>
            </div>
          );
        })}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs text-muted-foreground">{t("Add a block:")}</span>
        <Button type="button" size="sm" variant="outline" onClick={() => onEdit(addBlock(items, target, { variation: { A: [], B: [] } }))}>
          {t("Variation")}
        </Button>
        <Button type="button" size="sm" variant="outline" onClick={() => onEdit(addBlock(items, target, { free: [] }))}>
          {t("Free order")}
        </Button>
        <Button type="button" size="sm" variant="outline" onClick={() => onEdit(addBlock(items, target, { spine: [], collect: [] }))}>
          {t("Collecting")}
        </Button>
        {"after" in target && target.after >= 0 && items[target.after] && "control" in items[target.after] ? (
          <Button type="button" size="sm" variant="ghost" className="ml-auto" onClick={() => onEdit(removeItem(items, target.after))}>
            {t("Take {code} out", { code: (items[target.after] as { control: string }).control })}
          </Button>
        ) : null}
      </div>
    </div>
  );
}
