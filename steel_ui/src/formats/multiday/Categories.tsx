import { JobProgress } from "@/components/JobProgress";
import { useCallback, useEffect, useMemo, useRef, useState, useEffectEvent } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useSnackbar } from "notistack";
import { ChevronDownIcon, ChevronUpIcon, ListOrderedIcon } from "lucide-react";
import { useIntl } from "react-intl";
import { useNavigate, useSearch } from "@tanstack/react-router";

import { type ColumnSpec, rearrangeCachedRows } from "@/api/grid";
import { invalidateEventData } from "@/api/eventData";
import { isLive, useJobs, useStartJob } from "@/api/jobs";
import { usePluginCollection } from "@/api/plugins";
import { DataGrid } from "@/components/DataGrid/DataGrid";
import { markEdited } from "@/components/DataGrid/flash";
import type { GridAction } from "@/components/DataGrid/DataGrid";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { RequestError } from "@/components/RequestError";
import type { ChangeWarning } from "@/components/DataGrid/cells";
import type { RowAction } from "@/components/DataGrid/GridRow";
import type { DialogLayout } from "@/components/DataGrid/RowDialog";
import { orderedStages } from "@/lib/stageOrder";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

import { ClassChips } from "../ClassChips";
import { useCollection } from "../common";
import { useStageFilter } from "./StageFilter";
import { useFormatHost } from "../context";
import { useFormatGrid } from "../grid";
import { ImportEntries } from "../ImportEntries";
import { RunDialog } from "../RunDialog";
import { ImportClassIds } from "./ImportClassIds";
import { useEventRegisters } from "@/api/registry";
import { RegisterFill } from "../RegisterFill";
import { RegisterLookup } from "../RegisterLookup";
import { orderedCategories } from "./categoryOrder";
import { LockedNotice, useLock } from "./lock";
import { DuplicateEntries } from "./DuplicateEntries";
import { ClassMoveDialog, type MoveRequest } from "./ClassMove";
import { ClassMovers } from "./ClassMovers";
import { otherClasses } from "./classMovePlan";
import {
  type Category,
  type Course,
  type StartRow,
  courseMaps,
} from "./courseMaps";

/** Inventing a programme of classes, from the classes grid's own toolbar. */
function InventCategories({ close }: { close: () => void }) {
  const { api, t } = useFormatHost();
  const { locale } = useIntl();
  const [howMany, setHowMany] = useState("40");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const generate = async () => {
    setBusy(true);
    setError(null);
    try {
      const plan = await api.call<{ categories?: unknown[] }>(
        "invent_categories",
        {
          category_count: Number.parseInt(howMany, 10) || 40,
          // The computation is pure and has no clock, so the randomness comes from here.
          seed: Date.now() % 1000000,
          naming: locale.startsWith("hu") ? "hu" : "en",
        },
      );
      // One act in the history, so a programme invented by mistake is one press to undo.
      await api.operation(t("Invented a programme of categories"), async () => {
        for (const category of plan.categories ?? [])
          await api.create("categories", category);
      }, "categories.invent");
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid gap-3">
      <div className="grid gap-1.5">
        <span className="text-sm font-medium">{t("How many")}</span>
        <Input
          type="number"
          min="1"
          max="300"
          value={howMany}
          onChange={(e) => setHowMany(e.currentTarget.value)}
          className="w-28"
        />
      </div>
      <RequestError error={error} />
      <div className="flex gap-2">
        <Button disabled={busy} onClick={() => void generate()}>
          {busy ? t("Inventing…") : t("Invent categories")}
        </Button>
        <Button variant="ghost" onClick={close}>
          {t("Close")}
        </Button>
      </div>
    </div>
  );
}

type Doc = Record<string, unknown> & { id?: string };

/**
 * Categories, as a grid.
 *
 * The columns, who may edit which of them, and what can be sorted, filtered and grouped are
 * declared by the format on the server — so this screen is a name and the server does the
 * rest, including sending one page instead of the whole collection.
 */
export function Categories() {
  const { api, can, t, event, features } = useFormatHost();
  // A course file writes courses from here as well, which the lock on them holds (`lock.tsx`).
  const coursesHeld = useLock("courses_frozen").held;
  const grid = useFormatGrid();
  const CategoryImport = features.categoryImport;
  const { stages } = useStageFilter();
  const [removing, setRemoving] = useState<Doc | null>(null);
  const categories = useCollection<Doc>("categories");
  const ordered = useMemo(() => orderedCategories(categories.items), [categories.items]);

  /**
   * Moves one class a place up or down, and numbers every class 1, 2, 3 in the order that
   * leaves — so a class that never had a place gets one, and no two share. Each move is its
   * own operation, so one undo takes back one move.
   *
   * **Shown at once, saved behind.** The new order goes into the cached list and the grid's
   * cached pages the moment the arrow is pressed; the writes follow one move after another,
   * and the reloads each write sets off are held back so a half-saved order never shows.
   * One reload when the last queued move is saved brings the truth back, whatever it is.
   */
  const queryClient = useQueryClient();
  const { source } = grid("categories");
  const saving = useRef<Promise<void>>(Promise.resolve());
  const queued = useRef(0);
  const { enqueueSnackbar } = useSnackbar();
  const move = useCallback(
    (id: string, by: -1 | 1) => {
      const from = ordered.findIndex((c) => c.id === id);
      const to = from + by;
      if (from < 0 || to < 0 || to >= ordered.length) return;
      const next = [...ordered];
      [next[from], next[to]] = [next[to], next[from]];
      const place = new Map(next.map((c, i) => [String(c.id), i + 1]));
      const writes = next.flatMap((c, i) => (c.position === i + 1 ? [] : [{ ...c, position: i + 1 }]));
      const placed = <T extends Record<string, unknown>>(row: T): T =>
        place.has(String(row.id)) ? { ...row, position: place.get(String(row.id)) } : row;

      markEdited(id);
      const isList = (key: readonly unknown[]) =>
        key[0] === "plugin-data" && key.includes(event.id) && key[key.length - 1] === "categories";
      const isGrid = (key: readonly unknown[]) =>
        key[0] === "grid" && key.includes(event.id) && key.includes("categories");
      queryClient.setQueriesData<Doc[]>({ predicate: (q) => isList(q.queryKey) }, (docs) =>
        Array.isArray(docs) ? docs.map(placed) : docs,
      );
      rearrangeCachedRows(queryClient, source, (rows, query) => {
        const out = rows.map(placed);
        const sort = query?.sort?.[0];
        if (sort?.field !== "position" || query?.group) return out;
        const sorted = orderedCategories(out);
        return sort.dir === "desc" ? sorted.reverse() : sorted;
      });
      // A reload started by a write would land with only some of the moves in it.
      const hold = () =>
        void queryClient.cancelQueries({ predicate: (q) => isList(q.queryKey) || isGrid(q.queryKey) });

      queued.current += 1;
      saving.current = saving.current
        .then(() =>
          api.operation(t("Reordered the categories"), async () => {
            for (const doc of writes) {
              await api.update("categories", String(doc.id), doc);
              hold();
            }
          }, "categories.reorder"),
        )
        .catch((error: unknown) => {
          enqueueSnackbar(error instanceof Error ? error.message : String(error), { variant: "error" });
        })
        .finally(() => {
          queued.current -= 1;
          if (queued.current === 0) invalidateEventData(queryClient, event.id, "categories");
        });
    },
    [api, enqueueSnackbar, event.id, ordered, queryClient, source, t],
  );

  // Moving a class, and removing one, from its own menu and from the right mouse button
  // alike. What removing takes is worked out when the dialog opens, against the event as it
  // is then.
  const rowActions = useCallback(
    (row: Record<string, unknown>): RowAction[] => {
      if (!can.manage) return [];
      const at = ordered.findIndex((c) => c.id === row.id);
      return [
        {
          key: "up",
          label: t("Move up"),
          disabled: at <= 0,
          run: () => move(String(row.id), -1),
        },
        {
          key: "down",
          label: t("Move down"),
          disabled: at < 0 || at === ordered.length - 1,
          run: () => move(String(row.id), 1),
        },
        {
          key: "remove",
          label: t("Remove this category"),
          destructive: true,
          run: () => setRemoving(row as Doc),
        },
      ];
    },
    [can.manage, move, ordered, t],
  );

  // A new class goes to the end of the order, where somebody adding one expects to find it.
  const last = ordered.reduce(
    (max, c) => (typeof c.position === "number" && c.position > max ? c.position : max),
    0,
  );

  /** The place, with an arrow up and an arrow down beside it: how a class is moved. */
  const renderCell = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      if (column.field !== "position") return undefined;
      const at = ordered.findIndex((c) => c.id === row.id);
      const arrow = "size-6 cursor-pointer rounded text-muted-foreground hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-30";
      return (
        <div className="flex items-center gap-1">
          <span className="w-6 tabular-nums">{typeof row.position === "number" ? row.position : "—"}</span>
          {can.manage ? (
            <>
              <button
                type="button"
                className={arrow}
                aria-label={t("Move up")}
                title={t("Move up")}
                disabled={at <= 0}
                onClick={() => void move(String(row.id), -1)}
              >
                <ChevronUpIcon className="mx-auto size-4" aria-hidden />
              </button>
              <button
                type="button"
                className={arrow}
                aria-label={t("Move down")}
                title={t("Move down")}
                disabled={at < 0 || at === ordered.length - 1}
                onClick={() => void move(String(row.id), 1)}
              >
                <ChevronDownIcon className="mx-auto size-4" aria-hidden />
              </button>
            </>
          ) : null}
        </div>
      );
    },
    [can.manage, move, ordered, t],
  );

  const actions: GridAction[] = [];
  if (can.manage && CategoryImport) {
    actions.push({
      key: "courses",
      label: t("Import courses"),
      description: t(
        "What your course planner exported. Categories are matched by name, so importing again after a re-plan updates the courses instead of duplicating the categories.",
      ),
      content: (close) =>
        coursesHeld ? (
          <LockedNotice>{t("The courses are locked. Unlock them on the Courses page to import a course file.")}</LockedNotice>
        ) : (
          <CategoryImport onImported={close} stages={stages} />
        ),
      wide: true,
    });
  }
  if (can.manage) {
    actions.push({
      key: "iof-ids",
      label: t("Import IOF ids"),
      description: t(
        "Any IOF XML list from the entry system. Its categories are matched by name, and the ids it gives them go onto this event's, so the exported start list carries them.",
      ),
      content: (close) => <ImportClassIds close={close} />,
      wide: true,
    });
  }
  if (event.demo && can.manage) {
    actions.push({
      key: "invent-categories",
      demo: true,
      label: t("Invent categories"),
      description: t("A programme of classes to practise on."),
      content: (close) => <InventCategories close={close} />,
    });
  }

  return (
    <>
      <DataGrid
        {...grid("categories")}
        // The heats and finals made of a category are on their own page.
        fixedFilters={[{ field: "base", op: "empty", value: null }]}
        can={can}
        title={t("Categories")}
        cardTitle="name"
        defaultSort={{ field: "position", dir: "asc" }}
        tiebreak={{ field: "name", dir: "asc" }}
        renderCell={renderCell}
        // After each class added in the dialog, the next goes after it — the grid has not
        // refetched yet, so `last` alone would hand two classes the same place.
        newRow={(saved) => ({
          position: Math.max(last, typeof saved?.position === "number" ? saved.position : 0) + 1,
        })}
        actions={actions}
        rowActions={rowActions}
      />
      {removing ? (
        <RemoveCategory category={removing} close={() => setRemoving(null)} />
      ) : null}
    </>
  );
}

/**
 * Removing one class, and what goes with it.
 *
 * Drawn, it stays: the minutes and maps were handed out for it. Otherwise its entries are
 * moved to another class first — an entry with no class can be neither drawn nor read — and
 * its vacant places go with it. One operation, so one undo brings all of it back; the server
 * refuses the same removal unless the class is empty and undrawn (`check_delete`).
 */
function RemoveCategory({
  category,
  close,
}: {
  category: Doc;
  close: () => void;
}) {
  const { api, t } = useFormatHost();
  const categories = useCollection<Doc>("categories");
  const competitors = useCollection<Doc>("competitors");
  const startList = useCollection<Doc>("start_list");
  const [target, setTarget] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const id = String(category.id ?? "");
  const name = String(category.name ?? "").trim() || t("this category");
  const loading =
    categories.loading || competitors.loading || startList.loading;
  const drawn = startList.items.some((row) => row.category_id === id);
  const mine = competitors.items.filter((c) => c.category_id === id);
  const entries = mine.filter((c) => c.vacant !== true);
  const vacant = mine.length - entries.length;
  const others = orderedCategories(categories.items.filter((c) => c.id && c.id !== id));

  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.operation(t("Removed {name}", { name }), async () => {
        for (const entry of entries) {
          await api.update("competitors", String(entry.id), {
            ...entry,
            category_id: target,
          });
        }
        await api.remove("categories", id);
      }, "categories.remove");
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const description = drawn
    ? t("Its start list is drawn, so it stays.")
    : [
        entries.length > 0
          ? t("Its {count} entries are moved to the category you choose.", {
              count: entries.length,
            })
          : null,
        vacant > 0
          ? t("Its {count} vacant places are removed with it.", {
              count: vacant,
            })
          : null,
        t("It is taken off its courses."),
      ]
        .filter(Boolean)
        .join(" ");

  return (
    <AlertDialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>
            {drawn
              ? t("{name} cannot be removed", { name })
              : t("Remove {name}?", { name })}
          </AlertDialogTitle>
          {!loading ? (
            <AlertDialogDescription>{description}</AlertDialogDescription>
          ) : null}
        </AlertDialogHeader>
        {!loading && !drawn && entries.length > 0 ? (
          <div className="flex flex-col gap-1.5">
            <span className="text-sm font-medium">
              {t("Move its entries to")}
            </span>
            <Select value={target} onValueChange={setTarget} disabled={busy}>
              <SelectTrigger className="w-full">
                <SelectValue placeholder={t("Choose a category")} />
              </SelectTrigger>
              <SelectContent>
                {others.map((c) => (
                  <SelectItem key={String(c.id)} value={String(c.id)}>
                    {String(c.name ?? c.id)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        ) : null}
        <RequestError error={error} />
        <AlertDialogFooter>
          <AlertDialogCancel disabled={busy}>
            {drawn ? t("Close") : t("Cancel")}
          </AlertDialogCancel>
          {!drawn ? (
            <Button
              variant="destructive"
              disabled={loading || busy || (entries.length > 0 && !target)}
              onClick={() => void remove()}
            >
              {busy ? t("Removing…") : t("Remove it")}
            </Button>
          ) : null}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/**
 * Every entry gone, on a practice event — the way back to an empty field after inventing one.
 *
 * Demo events only: on a real race this is the button that loses a club's entry list, and the
 * grid's own selection already removes what somebody chose. A server job like that selection's
 * delete, so it is one act in the history and one press undoes it; the dialog stays open until
 * the job has finished, so the grid it closes onto is already empty.
 */
function RemoveAllEntries({ close }: { close: () => void }) {
  const { api, t, event, formatId } = useFormatHost();
  const startJob = useStartJob(event.id);
  const [ids, setIds] = useState<string[] | null>(null);
  const [watching, setWatching] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [shownJob, setShownJob] = useState<string | null>(null);
  const jobs = useJobs(watching ? event.id : "");

  useEffect(() => {
    let live = true;
    api
      .list<Doc>("competitors")
      .then((all) => live && setIds(all.flatMap((c) => (c.id ? [c.id] : []))))
      .catch((err: unknown) => live && setError(err));
    return () => {
      live = false;
    };
  }, [api]);

  // The job ending: an error is said here; done closes the dialog, which is the parent's.
  const watchedJob = watching ? jobs.data?.find((j) => j.id === watching) : undefined;
  const [done, setDone] = useState<string | null>(null);
  if (watching && watchedJob && !isLive(watchedJob)) {
    if (watchedJob.status === "done") setDone(watching);
    else setError(watchedJob.error ?? watchedJob.status);
    setWatching(null);
  }
  const closeWhenDone = useEffectEvent(() => close());
  useEffect(() => {
    if (done) closeWhenDone();
  }, [done]);

  const remove = async () => {
    if (!ids?.length) return;
    setError(null);
    try {
      const job = await startJob.mutateAsync({
        kind: "bulk_delete",
        plugin_id: formatId,
        collection: "competitors",
        ids,
        label: t("Removing all {count} entries", { count: ids.length }),
      });
      setWatching(job.id);
      setShownJob(job.id);
    } catch (err) {
      setError(err);
    }
  };

  const busy = startJob.isPending || watching !== null;
  return (
    <div className="grid gap-3">
      <p className="text-sm">
        {ids === null
          ? t("Counting the entries…")
          : ids.length === 0
            ? t("There are no entries to remove.")
            : t("All {count} entries of this event will be removed.", {
                count: ids.length,
              })}
      </p>
      <RequestError error={error} />
      {shownJob ? <JobProgress eventId={event.id} jobId={shownJob} onClose={() => setShownJob(null)} /> : null}
      <div className="flex gap-2">
        <Button
          variant="destructive"
          disabled={busy || !ids?.length}
          onClick={() => void remove()}
        >
          {busy ? t("Removing…") : t("Remove all entries")}
        </Button>
        <Button variant="ghost" disabled={busy} onClick={close}>
          {t("Close")}
        </Button>
      </div>
    </div>
  );
}

/**
 * Entries, as a grid.
 *
 * Same story as the classes: the server declares the columns and answers with one page.
 */
export function Entries() {
  const { can, t, event, features, formatId } = useFormatHost();
  const grid = useFormatGrid();
  const InventData = features.inventData;
  // With no register chosen in the competition's settings there is nothing to fill from.
  const registers = useEventRegisters(event.id);

  const actions: GridAction[] = [];
  if (can.manage) {
    actions.push({
      key: "import-entries",
      label: t("Import entries"),
      description: t(
        "An IOF XML entry list, as every other program in the sport exports it.",
      ),
      content: (close) => <ImportEntries close={close} />,
    });
  }
  if (can.manage && registers.length > 0) {
    actions.push({
      key: "fill-from-register",
      label: t("Fill from the register"),
      description: t(
        "The cards, years and clubs entries are missing, from the competitor register, where it is sure who they are.",
      ),
      content: (close) => <RegisterFill close={close} fields={REGISTER_FILLS} sourced />,
      wide: true,
    });
  }
  if (event.demo && can.record && InventData) {
    actions.push({
      key: "invent-entries",
      demo: true,
      label: t("Invent entries"),
      description: t(
        "A field of competitors to practise on, spread across the classes the way a real entry list is.",
      ),
      content: (close) => <InventData onInvented={close} />,
    });
  }
  if (event.demo && can.manage) {
    actions.push({
      key: "remove-all-entries",
      removes: true,
      demo: true,
      label: t("Remove all entries"),
      description: t(
        "A practice event only. Removed as one act, so the history can bring them back.",
      ),
      content: (close) => <RemoveAllEntries close={close} />,
    });
  }

  /**
   * A vacancy, drawn where its name would be.
   *
   * An entry with nobody in it yet has no name, and an empty cell in a list of people reads
   * as something gone wrong rather than as a place being held. It says what it is instead —
   * and stays quiet about it once somebody has typed a name in, because from that moment it
   * is an ordinary entry that happens to still carry the flag.
   */
  // The run whose splits are open — declared before the cells that open one.
  const [run, setRun] = useState<{ readoutId: string; card: string; name: string; status: string } | null>(null);
  const renderCell = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      // A start on a whole minute reads as the minute — "80", not "80:00"; the seconds only
      // when a card's start punch has some.
      if (column.field === "start_offset_seconds") {
        const seconds = row.start_offset_seconds;
        if (typeof seconds !== "number") return undefined;
        const sign = seconds < 0 ? "-" : "";
        const whole = Math.abs(Math.round(seconds));
        const rest = whole % 60;
        return (
          <span className="tabular-nums">
            {rest === 0
              ? `${sign}${whole / 60}`
              : `${sign}${Math.floor(whole / 60)}:${String(rest).padStart(2, "0")}`}
          </span>
        );
      }
      // Where the details came from, as a badge per source, so an entry typed by hand (none)
      // stands apart from one an entry list or the register wrote.
      if (column.field === "data_source") {
        const sources = String(row.data_source ?? "")
          .split("+")
          .map((source) => source.trim())
          .filter(Boolean);
        if (sources.length === 0) return undefined;
        return (
          <span className="flex min-w-0 flex-wrap gap-0.5">
            {sources.map((source) => (
              <Badge
                key={source}
                variant="outline"
                className="px-1.5 py-0 text-[11px] font-normal"
                title={
                  source === "MTFSZ" && row.register_id
                    ? t("From the {source} register, id {id}", { source, id: String(row.register_id) })
                    : t("From {source}", { source })
                }
              >
                {source}
              </Badge>
            ))}
          </span>
        );
      }
      // The verdict of their run, which opens the run — splits and punches — where there is a
      // read behind it.
      if (column.field === "run_status") {
        const status = String(row.run_status ?? "");
        if (!status) return undefined;
        const label = column.options?.find((o) => o.value === status)?.label ?? status;
        const readoutId = typeof row.run_readout_id === "string" ? row.run_readout_id : "";
        const card = String(row.run_card ?? "");
        const tone =
          status === "OK" ? "text-emerald-700 dark:text-emerald-400" : status === "MP" ? "text-red-600 dark:text-red-400" : "";
        if (!readoutId) return <span className={tone}>{label}</span>;
        return (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className={`-mx-2 h-7 max-w-full justify-start truncate px-2 underline-offset-4 hover:underline ${tone}`}
            title={t("See the splits and punches")}
            onClick={() =>
              setRun({ readoutId, card, name: String(row.name ?? ""), status: label })
            }
          >
            <ListOrderedIcon className="size-3.5 shrink-0" aria-hidden />
            {label}
          </Button>
        );
      }
      if (column.field !== "name") return undefined;
      const named = String(row.name ?? "").trim();
      if (named !== "" || row.vacant !== true) return undefined;
      return (
        <span className="text-muted-foreground italic">{t("Vacant")}</span>
      );
    },
    [t],
  );

  const warnChange = useClassChangeWarning();

  // **A class changed where it is more than one value** — several rounds, a draw, maps
  // counted — is the rounds' dialog's to ask about and write (`ClassMove`), not a cell's.
  const [moving, setMoving] = useState<MoveRequest | null>(null);
  const useDocs = <T,>(name: string) => usePluginCollection<T>(event.id, formatId, name).data;
  const stageDocs = useDocs<{ id?: string; name?: string; day?: number }>("stages");
  const drawnRows = useDocs<Doc>("start_list");
  const courseDocs = useDocs<Course>("courses");
  const classDocs = useDocs<Category>("categories");
  const byRound =
    (stageDocs?.length ?? 0) > 1 ||
    (drawnRows?.length ?? 0) > 0 ||
    (courseDocs ?? []).some((c) => typeof c.maps_printed === "number");
  const takeChange = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>, value: unknown) => {
      if (column.field !== "category_id" || !byRound || row.vacant === true || !row.id) return false;
      const from = String(row.category_id ?? "");
      const to = value === null || value === undefined ? "" : String(value);
      if (!from || !to || from === to) return false;
      setMoving({ entry: row as Doc, to });
      return true;
    },
    [byRound],
  );
  const rowActions = useCallback(
    (row: Record<string, unknown>): RowAction[] =>
      can.manage && byRound && row.vacant !== true
        ? [{ key: "class-by-round", label: t("Another class for a round…"), run: () => setMoving({ entry: row as Doc }) }]
        : [],
    [byRound, can.manage, t],
  );
  // The class cell says where a round is run elsewhere: "F21A · 2. forduló: F21B".
  const renderValue = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      if (column.field !== "category_id" || !row.round_classes) return undefined;
      const rounds = orderedStages(stageDocs ?? []);
      const others = otherClasses(row as Doc, rounds.map((s) => String(s.id)), classDocs ?? []);
      if (others.length === 0) return undefined;
      const className = (id: string) => String((classDocs ?? []).find((c) => c.id === id)?.name ?? id);
      return (
        <span className="inline-flex min-w-0 items-center gap-1.5">
          <span className="truncate">{className(String(row.category_id ?? ""))}</span>
          <Badge variant="outline" className="shrink-0 border-sky-500/50 text-sky-700 dark:text-sky-300">
            {others.map((o) => `${rounds.find((s) => s.id === o.stageId)?.name || t("Stage")}: ${className(o.classId)}`).join(", ")}
          </Badge>
        </span>
      );
    },
    [stageDocs, classDocs, t],
  );

  // One class or every class, as on the results board and in the address the same way —
  // `?class=` — so a link to "the M21 entries" is one somebody can send.
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { class?: string };
  const chosen = typeof search.class === "string" ? search.class : "";
  const classes = orderedCategories(
    usePluginCollection<{ id?: string; name?: string; position?: number }>(
      event.id,
      formatId,
      "categories",
    ).data ?? [],
  );
  const setClass = (id: string) =>
    void navigate({
      to: ".",
      replace: true,
      // Back to the first page: page nine of every class is nothing in one of them.
      search: ((prev: Record<string, unknown>) => ({
        ...prev,
        class: id || undefined,
        page: undefined,
      })) as never,
    });

  const dialogLayout = useEntryDialogLayout(can.record);

  return (
    <>
    {run ? <RunDialog {...run} onClose={() => setRun(null)} /> : null}
    {moving ? <ClassMoveDialog request={moving} onClose={() => setMoving(null)} /> : null}
    <DuplicateEntries />
    <ClassMovers onOpen={(entry) => setMoving({ entry })} />
    <DataGrid
      {...grid("competitors")}
      title={t("Starters")}
      takeChange={takeChange}
      rowActions={rowActions}
      renderValue={renderValue}
      dialogLayout={dialogLayout}
      // Grouped by class while there are several to tell apart.
      defaultGroup={chosen ? undefined : "category_id"}
      defaultSort={{ field: "name", dir: "asc" }}
      actions={actions}
      renderCell={renderCell}
      // On a phone, how their run went before their club and card.
      cardFirst={["run_status", "run_seconds"]}
      warnChange={warnChange}
      fixedFilters={
        chosen ? [{ field: "category_id", op: "eq", value: chosen }] : undefined
      }
      // An entry added while one class is showing is in that class.
      newRow={chosen ? { category_id: chosen } : undefined}
      notice={
        classes.length > 1
          ? () => (
              <ClassChips
                classes={classes}
                value={chosen}
                onChange={setClass}
              />
            )
          : undefined
      }
    />
    </>
  );
}

/** One empty list, so a collection still loading does not rebuild every memo below it. */
const EMPTY: Doc[] = [];

/** What a vacant place still has: the class it holds a map in, and a bib to go with it. */
const VACANT_FIELDS = new Set(["category_id", "vacant", "bib"]);

/**
 * The entry dialog: the class first, whether this is a vacant place right under it, and
 * nothing a place nobody holds has no use for — a name, a club, a card. Under the class, the
 * maps there are for it in every stage, so a late entry is taken knowing whether a map is
 * waiting.
 */
function useEntryDialogLayout(canRecord: boolean): DialogLayout {
  return useMemo(
    () => ({
      // A person from the register, filled in at a pick — not for a place nobody holds.
      lead: (draft, patch, fields) =>
        canRecord && draft.vacant !== true ? <RegisterLookup draft={draft} patch={patch} fields={fields} /> : null,
      first: ["category_id", "vacant"],
      sticky: ["vacant"],
      hidden: (field, draft) =>
        draft.vacant === true && !VACANT_FIELDS.has(field),
      note: (field, draft) =>
        field === "category_id" &&
        typeof draft.category_id === "string" &&
        draft.category_id ? (
          <MapsNote categoryId={draft.category_id} />
        ) : null,
    }),
    [canRecord],
  );
}

/** What filling from the register may write into an entry that lacks it. */
const REGISTER_FILLS = ["si_card", "birth_year", "club", "sex", "register_id", "person_id"];

/**
 * The maps there are for one class, stage by stage, under the class in the entry dialog.
 *
 * A component of its own so the whole entry list and start list it counts from are loaded
 * while the dialog is open and not before: the grid behind it pages, and loading every entry
 * in the background to answer a question nobody has asked yet is the load this avoids.
 */
function MapsNote({ categoryId }: { categoryId: string }) {
  const { t, event, formatId } = useFormatHost();
  const useDocs = <T,>(name: string) =>
    usePluginCollection<T>(event.id, formatId, name).data ?? [];
  const stages = useDocs<{ id?: string; name?: string; day?: number }>(
    "stages",
  );
  const courses = useDocs<Course>("courses");
  const categories = useDocs<Category>("categories");
  const competitors = useDocs<Doc>("competitors");
  const startList = useDocs<StartRow>("start_list");

  const lines = orderedStages(stages).flatMap((stage) => {
    const groups = courseMaps(String(stage.id ?? ""), {
      courses,
      categories,
      competitors,
      startList,
    });
    const group = groups.find((g) => g.ids.includes(categoryId));
    const where = stages.length > 1 ? `${stage.name || t("Stage")}: ` : "";
    if (!group)
      return [{ text: `${where}${t("not on a course")}`, short: true }];
    const course = t("course {number}", {
      number: group.course.number ?? group.index + 1,
    });
    if (group.left === null)
      return [
        {
          text: `${where}${course}, ${t("no maps printed yet")}`,
          short: true,
        },
      ];
    return [
      {
        text: `${where}${course}, ${t(
          "{printed} maps printed, {left} left over",
          {
            printed: group.course.maps_printed,
            left: group.left,
          },
        )}`,
        short: group.left <= 0,
      },
    ];
  });
  if (lines.length === 0) return null;
  return (
    <ul className="grid gap-0.5 text-xs text-muted-foreground">
      {lines.map((line, i) => (
        <li key={i} className={line.short ? "text-destructive" : undefined}>
          {line.text}
        </li>
      ))}
    </ul>
  );
}

/**
 * A drawn entry moved to a class on another course: marked in the class picker, and asked
 * about before it is saved — the new course's maps were counted without this runner. The
 * server refuses the same move unless it is confirmed (`check_change`).
 */
function useClassChangeWarning(): ChangeWarning {
  const { t, event, formatId } = useFormatHost();
  // Through the query cache rather than `useCollection`: these answer a question asked when
  // somebody picks a class, and reloading the whole start list on every tick of the clock,
  // on a page that pages its entries, was most of the load the page put on the server.
  // A write anywhere in the event invalidates them (`invalidateEventData`).
  const useDocs = (name: string) =>
    usePluginCollection<Doc>(event.id, formatId, name).data ?? EMPTY;
  const startList = useDocs("start_list");
  const courses = useDocs("courses");
  const stages = useDocs("stages");
  const categories = useDocs("categories");

  const drawn = useMemo(() => {
    const out = new Map<string, Set<string>>();
    for (const row of startList) {
      const who = String(row.competitor_id ?? "");
      const stage = String(row.stage_id ?? "");
      if (!who || !stage) continue;
      out.set(who, (out.get(who) ?? new Set()).add(stage));
    }
    return out;
  }, [startList]);

  return useCallback(
    (column, row, value) => {
      if (column.field !== "category_id") return null;
      const from = String(row.category_id ?? "");
      const to = value === null || value === undefined ? "" : String(value);
      if (!from || !to || from === to) return null;
      const stageIds = drawn.get(String(row.id ?? ""));
      if (!stageIds) return null;
      // As the server reads it: the first course of the stage that names the class.
      const controls = (stage: string, category: string) => {
        const course = courses.find(
          (c) =>
            String(c.stage_id ?? "") === stage &&
            Array.isArray(c.category_ids) &&
            c.category_ids.map(String).includes(category),
        );
        return course
          ? JSON.stringify(
              Array.isArray(course.controls) ? course.controls.map(String) : [],
            )
          : null;
      };
      const name = String(
        categories.find((c) => c.id === to)?.name ?? t("This class"),
      );
      for (const stage of stageIds) {
        const before = controls(stage, from);
        if (before !== null && before === controls(stage, to)) continue;
        return stages.length > 1
          ? t(
              "Already on the start list of {stage}, where {class} runs a different course. There might not be enough maps printed for it.",
              {
                stage: String(
                  stages.find((s) => s.id === stage)?.name ?? stage,
                ),
                class: name,
              },
            )
          : t(
              "Already on the start list, and {class} runs a different course. There might not be enough maps printed for it.",
              { class: name },
            );
      }
      return null;
    },
    [drawn, courses, stages, categories, t],
  );
}
