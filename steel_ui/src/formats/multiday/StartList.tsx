import { JobProgress } from "@/components/JobProgress";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useState, useEffectEvent } from "react";

import { ChevronDownIcon } from "lucide-react";

import { useConfirm } from "@/components/Confirm";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/menu";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

import type { ColumnSpec } from "@/api/grid";
import { isLive, useJobs, useStartJob } from "@/api/jobs";
import { DataGrid } from "@/components/DataGrid/DataGrid";
import type { RowAction } from "@/components/DataGrid/GridRow";
import { ClassMoveDialog, type MoveRequest } from "./ClassMove";

import { useFormatHost } from "../context";
import { useFormatGrid } from "../grid";
import { invalidateEventData } from "@/api/eventData";
import { orderedStages } from "@/lib/stageOrder";

import { ClubLinks, RankingImport, StartListCheck } from "./DrawRules";
import { SparePerClass } from "./SparePerClass";
import { StartListGaps } from "./StartListGaps";

import { FileButton } from "../FileButton";
import { PrintableMenu } from "../PrintableMenu";
import { exportFileName } from "../table";
import { PRINTABLE_SHEETS } from "./sheets";
import { ErrorLine, Field, useCollection } from "../common";
import { useDay } from "../day";

interface Stage {
  id?: string;
  name?: string;
  kind?: string;
  day?: number;
  /** Two stages on one day are told apart by the hour they start. */
  zero_time?: string;
}

interface Row {
  id?: string;
  stage_id?: string;
  category_id?: string;
  competitor_id?: string | null;
  start_minute?: number;
  method?: string;
}

/**
 * One stage's start list, drawn three ways.
 *
 * A stage race draws a list per day and how it is drawn changes with the day: the first is a
 * draw, the middle ones are seeded by the standings so far — worst first, so the leaders
 * finish together — and the last is usually a pursuit, where everybody starts at their
 * deficit and the first over the line wins. The three shapes a club actually uses.
 *
 * Redrawing is a real button rather than something to be done by deleting rows: a draw gets
 * redone when late entries arrive, which is most mornings. It asks first, because the times
 * it replaces may already have been read out.
 */
export function StartList() {
  const { api, can, t, event } = useFormatHost();
  const startList = useCollection<Row>("start_list");
  const grid = useFormatGrid();
  const stages = useCollection<Stage>("stages");
  const competitors = useCollection<{
    id?: string;
    name?: string;
    category_id?: string;
    vacant?: boolean;
    stage_ids?: string[];
  }>("competitors");
  const queryClient = useQueryClient();
  const [day, setDay] = useDay();
  const confirm = useConfirm();
  const [chosenMethod, setMethod] = useState<string | null>(null);
  // Somebody on this list who runs this round in another class: the rounds' dialog.
  const [moving, setMoving] = useState<MoveRequest | null>(null);
  /** Which dialog is open: the draw's settings, or the one that throws a list away. */
  const [asking, setAsking] = useState<"draw" | "discard" | "links" | null>(null);
  // How many printed maps have nobody on them yet. One number for the draw rather than a
  // column on forty classes, and a class that carries its own keeps it.
  const [spare, setSpare] = useState("0");
  // Clubs in time blocks, and the interval where no start row says one.
  const [blocks, setBlocks] = useState("1");
  const [interval, setInterval] = useState("");
  const startRows = useCollection<{ stage_id?: string }>("start_rows");
  // A class's own number, where somebody set one in the per-class view.
  const [spareByClass, setSpareByClass] = useState<Record<string, string>>({});
  const [perClass, setPerClass] = useState(false);
  const [busy, setBusy] = useState(false);
  const startJob = useStartJob(event.id);
  // Watched only while one is running: the queue is polled, and polling it on every start
  // list anybody opens is a request every couple of seconds for a job nobody started.
  const [watching, setWatching] = useState<string | null>(null);
  // The last job started here, shown where it was started until put away (`JobProgress`).
  const [shownJob, setShownJob] = useState<string | null>(null);
  const jobs = useJobs(watching ? event.id : "");
  // The rows land as the runner writes them, so the list is refetched when the job it was
  // watching is no longer among the live ones.
  const live = (jobs.data ?? []).some(
    (job) => job.id === watching && isLive(job),
  );
  // The whole page, not only the start list: a draw also makes spare places, which are
  // entries, and a row naming one shows its id until the entries are read again.
  const [finished, setFinished] = useState<string | null>(null);
  if (watching && !live) {
    setFinished(watching);
    setWatching(null);
  }
  const reloadAfterJob = useEffectEvent(() => {
    void startList.reload();
    void competitors.reload();
    invalidateEventData(queryClient, event.id);
  });
  useEffect(() => {
    if (finished) reloadAfterJob();
  }, [finished]);
  const [error, setError] = useState<unknown>(null);

  // **The stages in their own order** — day, then the hour they start, then the id — which
  // is the order they are in everywhere else. It was whatever the store handed back, so
  // "the first stage" was the second one on this event.
  const ordered = orderedStages(stages.items);
  // **One round is always chosen**, which is what the picker offers and the difference from
  // how this page used to work: "all stages" showed every round's rows in the grid while the
  // draw buttons underneath acted on the first one, and the page had to apologise for it in
  // a sentence. A start list is *of* a round; the results board makes the same choice.
  const stageId = ordered.some((s) => s.id === day)
    ? day
    : (ordered[0]?.id ?? "");
  const stageName = stages.items.find((s) => s.id === stageId)?.name ?? stageId;
  const mine = startList.items.filter((row) => row.stage_id === stageId);
  // A final starts by its qualification unless somebody says otherwise.
  const stageKind = stages.items.find((s) => s.id === stageId)?.kind;
  const isFinal = stageKind === "final";
  const method = chosenMethod ?? (isFinal ? "qualified" : "drawn");
  const courses = useCollection<{ stage_id?: string; notation?: string | null }>("courses");
  const forked = courses.items.some((c) => c.stage_id === stageId && /\[[A-Za-z]\s*:/.test(c.notation ?? ""));
  const hasRows = startRows.items.some((row) => row.stage_id === stageId);

  // How these rows were really drawn — one value normally, more than one when a class fell
  // back on its own.
  const drawnBy = [...new Set(mine.map((row) => row.method ?? "drawn"))].sort();
  const methodLabel = (id: string) =>
    ({
      drawn: t("drawn at random"),
      seeded: t("seeded by the standings"),
      pursuit: t("a pursuit"),
      red_group: t("with a red group"),
      mass: t("a mass start"),
      qualified: t("by the qualification"),
      late: t("late entries placed by hand"),
    })[id] ?? id;

  /** What the last import made of the file, in words, until somebody navigates away. */
  const [imported, setImported] = useState<string | null>(null);

  /**
   * This round's start list as IOF XML.
   *
   * Here as well as on the exchange screen, because this is where somebody *is* when they
   * want it: the list has just been drawn and the next thing that happens to it is being
   * sent somewhere. The exchange screen is where you go when you already know you want a
   * file; this is where you are when you find out.
   */
  const exportList = async () => {
    setBusy(true);
    setError(null);
    try {
      const xml = await api.call<string>("export_start_list", {
        stage_id: stageId,
      });
      const blob = new Blob([typeof xml === "string" ? xml : String(xml)], {
        type: "application/xml",
      });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = exportFileName(
        [event.name, ordered.length > 1 ? stageName : null],
        "start-list.xml",
      );
      a.click();
      URL.revokeObjectURL(url);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  /**
   * Bibs for everybody on this round who has none, stored on the entries.
   *
   * The export numbers a start without a bib by itself (`stage_bibs`), because the entry
   * system refuses a list without them; this writes the same numbers down, so the bib on the
   * runner's chest and the one in the file are one number. Nobody's existing bib changes.
   */
  const assignBibs = async () => {
    setBusy(true);
    setError(null);
    try {
      const plan = await api.call<{ count?: number }>("assign_bibs", { stage_id: stageId });
      if (!plan.count) {
        setImported(t("Everybody on this start list already has a bib."));
        return;
      }
      const ok = await confirm({
        title: t("Give {count} entries a bib?", { count: plan.count }),
        description: t(
          "Each category is numbered from the next round ten, the first from 100, in start order. Bibs already given stay as they are.",
        ),
        confirmLabel: t("Give bibs"),
      });
      if (!ok) return;
      const job = await startJob.mutateAsync({
        kind: "plugin_function",
        plugin_id: "multiday",
        function: "assign_bibs",
        input: { stage_id: stageId },
        label: t("Gave out bibs"),
      });
      setWatching(job.id);
      setShownJob(job.id);
      setImported(t("{count} entries were given a bib.", { count: plan.count }));
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  /**
   * A start list drawn somewhere else, read in.
   *
   * **Confirmed when it would replace rows**, because that is a redraw by another name and
   * the times it overwrites may already have been read out. The plan comes back before
   * anything is written — see `read_start_list` — so the question can say how many rows and
   * how many people in the file this event has never heard of, rather than asking somebody
   * to agree to an unknown.
   *
   * Applied as a job, like the draw and for the same reason: a start list half written by a
   * closed tab is worse than either end of it.
   */
  const importList = async (file: File) => {
    setBusy(true);
    setError(null);
    setImported(null);
    try {
      const xml = await file.text();
      const plan = await api.call<{
        read?: number;
        rows?: { id?: string | null; doc?: Record<string, unknown> }[];
        unknown?: { name?: string }[];
        out_of_range?: number;
        vacant?: number;
      }>("read_start_list", { xml, stage_id: stageId });
      const rows = plan.rows ?? [];
      const strangers = plan.unknown ?? [];
      if (rows.length === 0) {
        setImported(
          t(
            "Nothing to import: none of the {read} people in the file is entered here.",
            {
              read: plan.read ?? 0,
            },
          ),
        );
        return;
      }
      const replacing = rows.filter((row) => row.id).length;
      if (replacing > 0) {
        const ok = await confirm({
          title: t("Replace {n} start times in {stage}?", {
            n: replacing,
            stage: stageName,
          }),
          description: t(
            "The file has {rows} rows for people entered here. {replacing} of them already have a start time in this stage and it will be overwritten — if those times have been read out or printed, they change.",
            { rows: rows.length, replacing },
          ),
          confirmLabel: t("Import them"),
          destructive: true,
        });
        if (!ok) return;
      }
      // No `apply`: the function answers with an operation list of its own, which is what
      // lets one row replace and the next create in the same import.
      const job = await startJob.mutateAsync({
        kind: "plugin_function",
        plugin_id: "multiday",
        function: "read_start_list",
        input: { xml, stage_id: stageId },
        label: t("Imported a start list"),
      });
      setWatching(job.id);
      setShownJob(job.id);
      // The vacant places the file holds, said apart from the people: "Üres" is not a name.
      const vacant = plan.vacant
        ? " " + t("{vacant} of them are vacant places.", { vacant: plan.vacant })
        : "";
      setImported(
        (strangers.length > 0
          ? t(
              "{rows} rows. {strangers} people in the file are not entered here: {names}.",
              {
                rows: rows.length,
                strangers: strangers.length,
                names: strangers
                  .slice(0, 5)
                  .map((s) => s.name ?? "?")
                  .join(", "),
              },
            )
          : t("{rows} rows.", { rows: rows.length })) + vacant,
      );
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  /**
   * A vacancy, drawn where the competitor's name would be.
   *
   * The entry it points at has no name yet, and a reference with no label falls back to its
   * id — so a spare map read as a line of hexadecimal in the middle of a start list. It says
   * what it is instead, exactly as the entries grid does.
   */
  const classActions = (row: Record<string, unknown>): RowAction[] => {
    const who = String(row.competitor_id ?? "");
    // Not a spare place: that is moved between classes on the Maps page.
    if (!can.manage || !who || who.startsWith("spare-")) return [];
    return [
      {
        key: "class-in-this-round",
        label: t("Another class for this round…"),
        run: () => setMoving({ entry: { id: who }, rounds: [stageId] }),
      },
    ];
  };
  const renderCell = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      if (column.field !== "competitor_id") return undefined;
      const entry = competitors.items.find((c) => c.id === row.competitor_id);
      if (!entry?.vacant || String(entry.name ?? "").trim() !== "")
        return undefined;
      return (
        <span className="text-muted-foreground italic">{t("Vacant")}</span>
      );
    },
    [competitors.items, t],
  );

  /**
   * Throwing a drawn list away.
   *
   * **What is shown is what goes** — the stage being looked at, or every stage while the
   * the page is showing — because the list on the screen is the thing somebody means when
   * they press it. A job, like the draw and for the same reason: a start list half deleted by
   * a closed tab is worse than either end of it.
   */
  const discard = async (scope: "stage" | "all") => {
    const doomed = scope === "all" ? startList.items : mine;
    const ids = doomed
      .map((row) => row.id)
      .filter((id): id is string => Boolean(id));
    setAsking(null);
    if (ids.length === 0) return;
    setBusy(true);
    setError(null);
    try {
      const job = await startJob.mutateAsync({
        kind: "bulk_delete",
        plugin_id: "multiday",
        collection: "start_list",
        ids,
        label: t("Threw away the start list"),
      });
      setWatching(job.id);
      setShownJob(job.id);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  /** Variations for everybody on the list, the times as they are: after a course got its blocks. */
  const dealVariations = async () => {
    setError(null);
    try {
      const job = await startJob.mutateAsync({
        kind: "plugin_function",
        plugin_id: "multiday",
        function: "deal_variations",
        input: { stage_id: stageId },
        label: t("Dealt the variations of {stage}", { stage: stageName }),
      });
      watchJob(job.id);
    } catch (err) {
      setError(err);
    }
  };

  const watchJob = (id: string) => {
    setWatching(id);
    setShownJob(id);
  };

  const generate = async () => {
    setBusy(true);
    setError(null);
    setAsking(null);
    try {
      // **One job, spare places and all.** The spare maps used to be made here, in a loop
      // that counted what each class already had and topped it up — which is a read and a
      // write racing each other on a slow connection, and which put half the draw outside
      // the thing that makes the draw resumable. The format mints them now, with ids of its
      // own so a redraw writes the same ones rather than more, and they arrive in the same
      // plan as the rows that name them.
      //
      // **The draw is a job, not eight hundred requests.** It was a loop in this tab —
      // delete every row of the stage, then create every new one — so closing it halfway
      // left a start list half deleted, which is worse than either end of the operation. The
      // function answers with the whole plan and the runner carries it out: one act in the
      // history, one press to undo, and it finishes whether or not this page is still open.
      const job = await startJob.mutateAsync({
        kind: "plugin_function",
        plugin_id: "multiday",
        function: "generate_stage_start_list",
        input: {
          stage_id: stageId,
          method,
          spare: Number.parseInt(spare, 10) || 0,
          ...(method !== "pursuit" && hasRows && Number(blocks) > 1 ? { blocks: Number(blocks) } : {}),
          ...(hasRows || interval.trim() === "" ? {} : { interval_minutes: Math.max(0, Number.parseInt(interval, 10) || 0) }),
          ...(perClass
            ? {
                spare_by_class: Object.fromEntries(
                  Object.entries(spareByClass).map(([id, n]) => [
                    id,
                    Number.parseInt(n, 10) || 0,
                  ]),
                ),
              }
            : {}),
        },
        label: t("Drew the start list for {stage}", { stage: stageName }),
      });
      setWatching(job.id);
      setShownJob(job.id);
      await startList.reload();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  if (stages.items.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">{t("Add a stage first.")}</p>
    );
  }

  return (
    <div className="grid gap-4">
      {shownJob ? <JobProgress eventId={event.id} jobId={shownJob} onClose={() => setShownJob(null)} /> : null}
      {/* **The same head as the results board**, and for the same reason: these are the two
          pages a morning is spent on, one before the race and one after, and a picker that
          sits in a different place with a different word for the same choice is two pages
          that have to be learned separately. Which round on the left, what leaves the page
          on the right. */}
      <div className="flex flex-wrap items-end justify-between gap-3">
        {/* One stage is not a choice: the picker would offer the only round there is. */}
        {ordered.length > 1 ? (
          <Field label={t("Showing")}>
            <Select value={stageId} onValueChange={setDay}>
              <SelectTrigger size="sm" className="w-full sm:w-64">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {ordered.map((stage) => (
                  <SelectItem key={stage.id} value={String(stage.id)}>
                    {stage.name || t("Stage")}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </Field>
        ) : (
          <div />
        )}
        <div className="flex flex-wrap items-center gap-2">
          <PrintableMenu
            sheets={PRINTABLE_SHEETS}
            params={{ stage_id: stageId }}
          />
          <Button
            variant="outline"
            size="sm"
            disabled={busy || !stageId}
            onClick={() => void exportList()}
          >
            {t("Export as IOF XML")}
          </Button>
          {can.manage ? (
            <Button
              variant="outline"
              size="sm"
              disabled={busy || !stageId}
              onClick={() => void assignBibs()}
            >
              {t("Give bibs")}
            </Button>
          ) : null}
          {can.manage ? (
            <FileButton
              accept=".xml,text/xml,application/xml"
              disabled={busy || !stageId}
              onFile={(file) => void importList(file)}
            >
              {t("Import a start list")}
            </FileButton>
          ) : null}
        </div>
      </div>

      <StartListGaps
        stageId={stageId}
        rows={mine}
        entries={competitors.items}
        onChanged={() => {
          void competitors.reload();
          void startList.reload();
          invalidateEventData(queryClient, event.id);
        }}
      />
      {/* **One button with a menu on it**, rather than a row of them. Drawing is what this
          page is for and throwing the list away is the other thing that can happen to it —
          rare, destructive, and belonging beside the draw rather than competing with it for
          the same amount of attention. The chevron is tinted, so the dangerous half of the
          control looks dangerous before it is opened. */}
      {can.manage ? (
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-stretch">
            <Button
              className="rounded-r-none"
              disabled={busy}
              onClick={() => setAsking("draw")}
            >
              {busy
                ? t("Drawing…")
                : mine.length > 0
                  ? t("Draw again")
                  : t("Draw the start list")}
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  className="rounded-l-none border-l border-l-primary-foreground/25 px-2"
                  disabled={busy}
                  aria-label={t("What else can be done to this start list")}
                >
                  <ChevronDownIcon className="size-4" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                {forked ? (
                  <DropdownMenuItem disabled={mine.length === 0} onSelect={() => void dealVariations()}>
                    {t("Deal the variations again")}
                  </DropdownMenuItem>
                ) : null}
                <DropdownMenuItem onSelect={() => setAsking("links")}>
                  {t("Clubs that count as one…")}
                </DropdownMenuItem>
                <DropdownMenuItem
                  destructive
                  disabled={startList.items.length === 0}
                  onSelect={() => setAsking("discard")}
                >
                  {t("Throw the start list away")}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </div>
      ) : null}

      {/* **What a draw is, said before it happens.** The two settings used to sit on the page
          with the button, which made them look like filters on the list below rather than
          what the next press is about to do — and "spare maps per class" in particular is a
          thing that *creates entries*, which is not something to discover afterwards. */}
      <Dialog
        open={asking === "draw"}
        onOpenChange={(open) => setAsking(open ? "draw" : null)}
      >
        <DialogContent className={perClass ? "sm:max-w-3xl" : "sm:max-w-lg"}>
          <DialogHeader>
            <DialogTitle>{t("Draw {stage}", { stage: stageName })}</DialogTitle>
            <DialogDescription>
              {mine.length > 0
                ? t(
                    "Every start time in this stage is replaced. Anything read out, printed or published for it is out of date from that moment.",
                  )
                : t(
                    "Gives everybody entered in this stage a start time, class by class, on the interval their start row says.",
                  )}
            </DialogDescription>
          </DialogHeader>

          {stageKind === "knockout" ? (
            <p className="text-sm text-muted-foreground">
              {t("Each heat starts together, one heat after another, as far apart as the settings say. The list is also made with the heats, on the Heats and finals page.")}
            </p>
          ) : (
          <div className="grid gap-4">
            <div className="grid gap-1.5">
              <Label>{t("How")}</Label>
              <Select value={method} onValueChange={setMethod}>
                <SelectTrigger className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="drawn">{t("Drawn at random")}</SelectItem>
                  {isFinal ? <SelectItem value="qualified">{t("By the qualification, as the settings say")}</SelectItem> : null}
                  <SelectItem value="red_group">{t("Drawn, the best ranked last")}</SelectItem>
                  <SelectItem value="seeded">
                    {t("Seeded by the standings, worst first")}
                  </SelectItem>
                  <SelectItem value="pursuit">
                    {t("Pursuit on accumulated time")}
                  </SelectItem>
                </SelectContent>
              </Select>
              <p className="text-sm text-muted-foreground">
                {method === "drawn"
                  ? t("The order within each class is random.")
                  : method === "qualified"
                  ? t("The order the settings give a final: who has no result in the qualification first, then by place or by time.")
                  : method === "red_group"
                  ? t(
                      "A championship's order for middle and long: the field, then the red group (the best ranked, 15 at most and a third of the class), then the world's top 200, each drawn. A class under ten, or one nobody is ranked in, is drawn at random.",
                    )
                  : method === "seeded"
                    ? t(
                        "The order comes from the standings so far, worst first, so the leaders go last and finish together. A class with no times yet is drawn at random instead, and the list says so.",
                      )
                    : t(
                        "Everybody starts at the time they are behind by, so the first over the line wins. Needs an earlier stage with times in it; without one this is a draw.",
                      )}
              </p>
            </div>

            {method === "red_group" ? <RankingImport onStarted={watchJob} /> : null}

            {hasRows ? (
              method === "pursuit" ? null : (
                <div className="grid gap-1.5">
                  <Label htmlFor="draw-blocks">{t("Time blocks for clubs")}</Label>
                  <Input
                    id="draw-blocks"
                    type="number"
                    min="1"
                    max="12"
                    value={blocks}
                    onChange={(e) => setBlocks(e.currentTarget.value)}
                    className="w-28"
                  />
                  <p className="text-sm text-muted-foreground">
                    {t(
                      "With 2 or more, everybody from one club starts inside one block, so a club can travel together. The classes of a start row then take turns. For long start windows. 1 is an ordinary draw.",
                    )}
                  </p>
                </div>
              )
            ) : (
              <div className="grid gap-1.5">
                <Label htmlFor="draw-interval">{t("Interval (minutes)")}</Label>
                <Input
                  id="draw-interval"
                  type="number"
                  min="0"
                  placeholder={t("by the rules")}
                  value={interval}
                  onChange={(e) => setInterval(e.currentTarget.value)}
                  className="w-40"
                />
                <p className="text-sm text-muted-foreground">
                  {t(
                    "Empty: the shortest the race's rules allow each category, or 2 where they say nothing, and a relay's teams all together. 0 is a mass start.",
                  )}
                </p>
              </div>
            )}

            {/* **This creates entries**, which is the whole reason it is explained here. */}
            <div className="grid gap-1.5">
              <Label>{t("Spare maps per class")}</Label>
              <div className="flex items-center gap-2">
                <Input
                  type="number"
                  min="0"
                  value={spare}
                  onChange={(e) => setSpare(e.currentTarget.value)}
                  className="w-28"
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => setPerClass((on) => !on)}
                >
                  {perClass ? t("Same for every class") : t("Per class")}
                </Button>
              </div>
              {perClass ? (
                <SparePerClass
                  stageId={stageId}
                  every={spare}
                  byClass={spareByClass}
                  onChange={(id, value) =>
                    setSpareByClass((held) => ({ ...held, [id]: value }))
                  }
                />
              ) : (
                <p className="text-sm text-muted-foreground">
                  {t(
                    "Adds this many empty places to every class and draws them in, so a map is printed for each and a late entry gets a real start time instead of being put on the end. Drawing again keeps the same ones rather than adding more.",
                  )}
                </p>
              )}
            </div>
          </div>
          )}

          <DialogFooter>
            <Button
              type="button"
              variant="ghost"
              onClick={() => setAsking(null)}
            >
              {t("Cancel")}
            </Button>
            <Button
              type="button"
              disabled={busy}
              onClick={() => void generate()}
            >
              {mine.length > 0 ? t("Draw again") : t("Draw the start list")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {asking === "links" ? <ClubLinks close={() => setAsking(null)} /> : null}

      {/* Throwing one away asks **which**, because the answer is not always the round on
          screen: a redraw of the whole series starts by emptying all of them, and doing that
          one round at a time is four chances to forget one. */}
      <Dialog
        open={asking === "discard"}
        onOpenChange={(open) => setAsking(open ? "discard" : null)}
      >
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{t("Throw a start list away")}</DialogTitle>
            <DialogDescription>
              {t(
                "The times go, and anything read out or published from them is out of date. Drawing again makes new ones.",
              )}
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-2">
            <Button
              type="button"
              variant="destructive"
              className="justify-start"
              disabled={busy || mine.length === 0}
              onClick={() => void discard("stage")}
            >
              {t("Throw away {stage} ({n} times)", {
                stage: stageName,
                n: mine.length,
              })}
            </Button>
            <Button
              type="button"
              variant="destructive"
              className="justify-start"
              disabled={busy || startList.items.length === 0}
              onClick={() => void discard("all")}
            >
              {t("Throw away every stage ({n} times)", {
                n: startList.items.length,
              })}
            </Button>
          </div>

          <DialogFooter>
            <Button
              type="button"
              variant="ghost"
              onClick={() => setAsking(null)}
            >
              {t("Cancel")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {imported ? <p className="text-sm">{imported}</p> : null}
      <ErrorLine error={error} />

      {mine.length > 0 ? <StartListCheck stageId={stageId} /> : null}

      {/* What the rows were actually drawn by, which is not always what was asked for: a day
          with nothing to seed from, or a class nobody has a time in, falls back to a draw.
          Saying so is the difference between a sensible fallback and a start list that is
          quietly not the one somebody chose. */}
      {drawnBy.length > 1 || (drawnBy.length === 1 && drawnBy[0] !== method) ? (
        <p className="text-sm text-muted-foreground">
          {drawnBy.length > 1
            ? t(
                "Drawn by more than one method: {methods}. A class with no times yet is drawn at random.",
                { methods: drawnBy.map(methodLabel).join(", ") },
              )
            : t("Drawn as: {method}.", { method: methodLabel(drawnBy[0]) })}
        </p>
      ) : null}

      {/* **The drawn list as a grid**, so it can be read the two ways a morning reads it:
          down the minutes, which is the order people leave in and what the start box wants,
          and by class, which is what somebody looking for their own time wants. Grouped by
          minute to begin with, and the reader can switch it. */}
      {moving ? <ClassMoveDialog request={moving} onClose={() => setMoving(null)} /> : null}
      <DataGrid
        {...grid("start_list")}
        renderCell={renderCell}
        rowActions={classActions}
        cardTitle="competitor_id"
        title={undefined}
        defaultSort={{ field: "start_minute", dir: "asc" }}
        fixedFilters={[{ field: "stage_id", op: "eq", value: stageId }]}
        defaultGroup="start_minute"
        omitColumns={forked ? ["stage_id"] : ["stage_id", "variation"]}
        showRecent={false}
      />
    </div>
  );
}
