import { useQuery } from "@tanstack/react-query";
import { useDeferredValue, useState } from "react";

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
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";
import { exportFileName } from "../table";
import { CourseDrawing, CourseParts, type Placed } from "./CoursePlanner";
import { type Edit, press, type Target, write } from "./courseShape";

/** One part of a course as the format reads it — `multiday::course::Item`. */
export type CourseItem =
  | { control: string }
  | { variation: Record<string, string[]> }
  | { free: string[] }
  | { spine: string[]; collect: string[] };

export interface ReadCourse {
  error?: string;
  items?: CourseItem[];
  variations?: { code: string; controls: string[]; length_m?: number | null }[];
  /** Each block of variations, by its place in the course: how long every way through it is. */
  blocks?: { item: number; lengths: Record<string, number | null> }[];
  tried?: { missing: string[]; variation: string; ran?: string | null };
}

/** A course's document, as much of it as its editor needs. */
export interface CourseDoc {
  id?: string;
  stage_id?: string;
  number?: number | string;
  controls?: (string | number)[];
  notation?: string | null;
  map_start?: string;
  map_finish?: string;
  [key: string]: unknown;
}

const Chip = ({ children, className }: { children: React.ReactNode; className?: string }) => (
  <span className={cn("rounded border bg-card px-1.5 py-0.5 font-mono text-xs", className)}>{children}</span>
);

/** A course drawn: controls one after another, variations as lanes, blocks boxed and named. */
export function CourseBlocks({ items }: { items: CourseItem[] }) {
  const { t } = useFormatHost();
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {items.map((item, i) => {
        if ("control" in item) return <Chip key={i}>{item.control}</Chip>;
        if ("variation" in item) {
          return (
            <div key={i} className="grid gap-1 rounded-md border-2 border-violet-400 p-1.5 dark:border-violet-500">
              {Object.entries(item.variation).map(([letter, controls]) => (
                <div key={letter} className="flex items-center gap-1">
                  <span className="w-4 text-center text-xs font-bold text-violet-700 dark:text-violet-300">{letter}</span>
                  {controls.length > 0 ? controls.map((c) => <Chip key={c}>{c}</Chip>) : <span className="text-xs text-muted-foreground">—</span>}
                </div>
              ))}
            </div>
          );
        }
        const free = "free" in item ? item.free : item.collect;
        return (
          <div key={i} className="grid gap-1 rounded-md border-2 border-dashed border-amber-400 p-1.5 dark:border-amber-500">
            {"spine" in item ? (
              <div className="flex flex-wrap items-center gap-1">
                <span className="text-xs text-muted-foreground">{t("in order")}</span>
                {item.spine.map((c) => <Chip key={c}>{c}</Chip>)}
              </div>
            ) : null}
            <div className="flex flex-wrap items-center gap-1">
              <span className="text-xs text-muted-foreground">{"spine" in item ? t("anybody, any time") : t("any order")}</span>
              {free.map((c) => <Chip key={c}>{c}</Chip>)}
            </div>
          </div>
        );
      })}
    </div>
  );
}

/**
 * **One course, written as a line of controls** with variations, free-order and collecting blocks
 * in it (`docs/COMPETITION_SETUP.md`, *Courses*). What is typed is read as it is typed: its
 * variations are listed, and a card can be tried against it as at the finish. Where the stage's
 * course file said where the controls are, the course is drawn and put together on the drawing
 * (`CoursePlanner`), and its variations are measured against each other. Both are one line of text.
 */
export function CourseEditor({ course, close, readOnly }: { course: CourseDoc; close: () => void; readOnly: boolean }) {
  const { api, event, t, can } = useFormatHost();
  const saved = course.notation?.trim() || (course.controls ?? []).join(" ");
  const [text, setText] = useState(saved);
  const [card, setCard] = useState("");
  const [drawn, setDrawn] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  /** An edit made on the drawing, known before the server has read it back. */
  const [drawnItems, setDrawnItems] = useState<{ text: string; items: CourseItem[] } | null>(null);
  const [target, setTarget] = useState<Target | null>(null);
  const [looking, setLooking] = useState<string | null>(null);
  const places = useQuery({
    queryKey: ["event-runs", event.id, "control-positions"],
    queryFn: () => api.list<{ stage_id?: string; controls?: Placed[] }>("control_positions"),
    enabled: can.manage,
    staleTime: 60_000,
  }).data?.find((p) => p.stage_id === course.stage_id)?.controls ?? [];
  const ends = { stage_id: course.stage_id, map_start: course.map_start, map_finish: course.map_finish };
  const asked = useDeferredValue(JSON.stringify({ notation: text.trim() || " ", card, drawn, ...ends }));
  const read = useQuery({
    queryKey: ["course-variations", event.id, asked],
    queryFn: () => api.call<ReadCourse>("course_variations", JSON.parse(asked)),
    placeholderData: (before) => before,
    staleTime: Infinity,
  });
  const { error: wrong, items: readItems = [], variations = [], tried, blocks: measured = [] } = read.data ?? {};
  const several = variations.length > 1;
  const items = drawnItems?.text === text ? drawnItems.items : readItems;
  const edit = ({ items: next, target: to }: Edit) => {
    const written = write(next);
    setDrawnItems({ text: written, items: next });
    setText(written);
    setTarget(to);
  };
  // The end of the course, until another place is chosen.
  const at: Target = target && ("after" in target ? target.after < items.length : target.item < items.length) ? target : { after: items.length - 1 };
  const placed = (code: string | undefined, kind: string) => {
    const of = places.filter((p) => p.kind === kind);
    return places.find((p) => p.code === code) ?? (of.length === 1 ? of[0] : undefined);
  };
  const lengths = Object.fromEntries(measured.map((b) => [b.item, b.lengths]));
  const known = variations.map((v) => v.length_m).filter((n): n is number => n != null);
  const spread = known.length > 1 ? Math.max(...known) - Math.min(...known) : 0;

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      // The controls are worked out from what is typed (`course::settle`).
      const { id, ...doc } = course;
      await api.update("courses", String(id), { ...doc, controls: [], notation: text.trim() });
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  const download = () => {
    const rows = [[t("Variation"), t("Controls"), t("Length")], ...variations.map((v) => [v.code, v.controls.join(" "), v.length_m ?? ""])];
    const url = URL.createObjectURL(new Blob(["﻿" + rows.map((r) => r.join(";")).join("\r\n")], { type: "text/csv" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = exportFileName([event.name, String(course.number ?? "")], "variations.csv");
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && close()}>
      <DialogContent className={places.length > 0 ? "sm:max-w-5xl" : "sm:max-w-3xl"}>
        <DialogHeader>
          <DialogTitle>{t("Course {number}", { number: String(course.number ?? "") })}</DialogTitle>
          <DialogDescription>
            {t("The controls in order, separated by spaces. Blocks go in square brackets and cannot be inside one another.")}
          </DialogDescription>
        </DialogHeader>
        <div className="grid max-h-[72vh] min-w-0 gap-4 overflow-y-auto p-1">
          {places.length > 0 ? (
            <CourseDrawing
              places={places}
              start={placed(course.map_start, "Start")}
              finish={placed(course.map_finish, "Finish")}
              items={items}
              only={variations.find((v) => v.code === looking)?.controls}
              onPress={readOnly ? undefined : (code) => edit(press(items, at, code))}
            />
          ) : null}
          {readOnly ? (
            <CourseBlocks items={items} />
          ) : (
            <CourseParts items={items} target={at} lengths={lengths} onEdit={edit} onTarget={setTarget} />
          )}
          {readOnly ? null : (
            <p className="text-xs text-muted-foreground">
              {places.length > 0
                ? t("Press a control on the drawing to add it where the ring is; press the last one again to take it off.")
                : t("Import the stage's course file again to see the controls drawn and the variations measured: where they are is read from it.")}
            </p>
          )}
          <div className="grid gap-2">
            <Label htmlFor="course-text">{t("Controls")}</Label>
            <textarea
              id="course-text"
              value={text}
              readOnly={readOnly}
              rows={3}
              spellCheck={false}
              onChange={(e) => setText(e.currentTarget.value)}
              className="w-full rounded-md border bg-card px-3 py-2 font-mono text-sm focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
            />
          </div>
          {wrong ? <p className="text-sm font-medium text-red-600 dark:text-red-400">{t(wrong)}</p> : null}
          {several && !wrong ? (
            <div className="grid gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <span className="mr-auto text-sm font-medium">
                  {t("{count} variations", { count: variations.length })}
                  {known.length > 1 ? (
                    <span className="font-normal text-muted-foreground"> · {t("in straight lines, the longest is {spread} m longer than the shortest", { spread })}</span>
                  ) : null}
                </span>
                <Button type="button" size="sm" variant="outline" onClick={download}>
                  {t("Download the list")}
                </Button>
              </div>
              <div className="max-h-40 overflow-y-auto rounded-md border">
                <table className="w-full text-sm">
                  <tbody>
                    {variations.slice(0, 100).map((v) => (
                      <tr
                        key={v.code}
                        className={cn("cursor-pointer border-b last:border-0 hover:bg-accent", looking === v.code && "bg-accent")}
                        onClick={() => setLooking((now) => (now === v.code ? null : v.code))}
                      >
                        <th scope="row" className="px-2 py-1 text-left font-mono">{v.code}</th>
                        {known.length > 0 ? (
                          <td className="px-2 py-1 text-right text-xs whitespace-nowrap tabular-nums">{v.length_m != null ? `${v.length_m} m` : "—"}</td>
                        ) : null}
                        <td className="px-2 py-1 font-mono text-xs">{v.controls.join(" ")}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          ) : null}
          {wrong ? null : (
            <div className="grid gap-2 rounded-md border p-3">
              <p className="text-sm font-medium">{t("Try a card")}</p>
              <div className="flex flex-wrap gap-2">
                <Input
                  aria-label={t("Controls on the card")}
                  className="min-w-0 flex-1 font-mono"
                  value={card}
                  placeholder={variations[0]?.controls.join(" ")}
                  onChange={(e) => setCard(e.currentTarget.value)}
                />
                {several ? (
                  <Input
                    aria-label={t("Variation given")}
                    className="w-32 font-mono uppercase"
                    value={drawn}
                    placeholder={t("Variation")}
                    onChange={(e) => setDrawn(e.currentTarget.value)}
                  />
                ) : null}
              </div>
              {tried ? (
                <p className={cn("text-sm font-medium", tried.missing.length > 0 ? "text-red-600 dark:text-red-400" : "text-emerald-700 dark:text-emerald-400")}>
                  {tried.missing.length === 0
                    ? tried.variation
                      ? t("Valid, variation {variation}", { variation: tried.variation })
                      : t("Valid")
                    : tried.ran
                      ? t("Ran variation {ran} instead of {drawn}", { ran: tried.ran, drawn: tried.variation })
                      : t("Missing: {controls}", { controls: tried.missing.join(", ") })}
                </p>
              ) : null}
            </div>
          )}
          <RequestError error={error ?? read.error} />
        </div>
        <DialogFooter>
          <Button type="button" variant="ghost" disabled={busy} onClick={close}>
            {readOnly ? t("Close") : t("Cancel")}
          </Button>
          {readOnly ? null : (
            <Button type="button" disabled={busy || Boolean(wrong) || text.trim() === saved} loading={busy} onClick={() => void save()}>
              {t("Save")}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
