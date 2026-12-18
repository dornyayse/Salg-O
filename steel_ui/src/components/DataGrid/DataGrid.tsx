import { usePinned } from "@/lib/useStateFrom";
import { useStateFrom } from "@/lib/useStateFrom";
import { useLatest } from "@/lib/useLatest";
import { JobProgress } from "@/components/JobProgress";
import * as React from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  AstroidIcon,
  ChevronDownIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  ChevronUpIcon,
  MoreHorizontalIcon,
  PlusIcon,
  SearchIcon,
} from "lucide-react";
import { useSnackbar } from "notistack";
import { FormattedMessage, useIntl } from "react-intl";

import {
  type ColumnSpec,
  type Filter,
  type Direction,
  type GridQuery,
  type GridMode,
  type GridSource,
  freeNumbers,
  gridKey,
  useCollectionDocs,
  useDeleteRow,
  useGridPage,
  usePatchCell,
  useColumnValues,
  useCreateReference,
  useReferenceLabels,
  useSaveRow,
} from "@/api/grid";
import { isLive, useJobs, useStartJob } from "@/api/jobs";
import { useConfirm } from "@/components/Confirm";
import { type ChangeWarning, canEdit, type OptionBadge } from "@/components/DataGrid/cells";
import { ColumnFilter } from "@/components/DataGrid/ColumnFilter";
import {
  ColumnChooser,
  arrangeColumns,
  columnPreferenceKey,
  defaultHidden,
} from "@/components/DataGrid/ColumnChooser";
import {
  GridRow,
  MODIFIED_WIDTH,
  type RowAction,
} from "@/components/DataGrid/GridRow";

export type { RowAction };
import { useGridState } from "@/components/DataGrid/urlState";
import { type DialogLayout, RowDialog } from "@/components/DataGrid/RowDialog";
import { markEdited, useRowFlashes } from "@/components/DataGrid/flash";
import { DelayedFallback } from "@/components/DelayedFallback";
import { RequestError } from "@/components/RequestError";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/menu";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useOnRefresh } from "@/lib/autoRefresh";
import { cn } from "@/lib/utils";

/**
 * One list, everywhere.
 *
 * Every screen that shows records used to build its own table, its own search box and its
 * own edit form — five bundles, four screens each, all slightly different and all fetching
 * the whole collection to show fifty rows of it. This is that, once: rows on a wide
 * container, cards on a narrow one, editing under the column's own permission, selection
 * for bulk work, and sorting, grouping, filtering, search and paging all resolved by the
 * server.
 *
 * # Rows or cards is decided by the *container*
 *
 * `@container`, not a viewport breakpoint. This is rendered full width, inside a plugin
 * panel, and beside a rail — the viewport says nothing about how much room it actually
 * has, and a phone-shaped grid on a desktop inside a narrow column is right while a table
 * squeezed into 300px is not.
 *
 * # Columns come from the server
 *
 * Including which ones this reader may edit. The grid hides an editor somebody may not
 * use, but that is only the courtesy — the write is checked again on the way in, so the
 * interface being wrong cannot become a permission being wrong.
 */
/** One thing a collection can be given, as a button and the dialog behind it. */
export interface GridAction {
  key: string;
  label: React.ReactNode;
  /** Sentence under the dialog title, saying what the file or the tool actually does. */
  description?: React.ReactNode;
  /** The dialog's body. `close` is handed in so a finished import can shut it. */
  content: (close: () => void) => React.ReactNode;
  /** A wider dialog, for a body that previews a table. */
  wide?: boolean;
  /** Offered only on a demo event: drawn in the demo colour, so it is never taken for a real one. */
  demo?: boolean;
}

/**
 * Something the selection can be handed to. `run` acts at once; `content` opens a dialog
 * first, for an act that needs a value — "set vacant places to 2" — before it can be done.
 */
export type BulkAction =
  | { label: string; run: (ids: string[]) => void | Promise<void> }
  | {
      label: string;
      description?: React.ReactNode;
      /** The dialog's body, given the rows chosen when it opened. */
      content: (ids: string[], close: () => void) => React.ReactNode;
    };

/** What a new record starts with; see [`DataGrid`]'s `newRow`. */
export type NewRow = Record<string, unknown> | ((saved?: Record<string, unknown>) => Record<string, unknown>);

export function DataGrid({
  source: sourceProp,
  can: canProp,
  title,
  /** Start grouped by this column. The reader can change it if it is `groupable`. */
  defaultGroup,
  defaultSort,
  tiebreak,
  /** Whether to offer the tick boxes at all. */
  selectable: selectionOffered = true,
  /**
   * What the selection can be handed to, beside deleting it.
   *
   * Deleting is built in for a plugin collection — see the handler below — so a bundle
   * gets it without writing anything. `onBulkDelete` overrides it for a source that needs
   * something else (the card reads, which are the host's and have no job kind).
   */
  bulkActions,
  onBulkDelete,
  /**
   * What this collection can be *given*, beside a record typed in by hand.
   *
   * Importing a course file, importing an entry list, inventing a field to practise on:
   * each is a button beside "Add" that opens a dialog the caller fills. Declared by
   * whoever renders the grid rather than built in, because what a collection can be given
   * is the plugin's knowledge — but *where the button lives* is the grid's, and putting it
   * anywhere else is how these ended up on a separate screen nobody found.
   */
  /**
   * Filters the reader cannot remove — the screen's own subject.
   *
   * A round's page is *its* card reads and not the other round's, and that is not a filter
   * somebody chose: it is what the page is. Kept apart from the tick-box filters for that
   * reason, so clearing those cannot empty a page of its point.
   */
  fixedFilters,
  /**
   * A control of the screen's own, beside the search box.
   *
   * For the one question a screen is *about* — which round these courses are for — rather
   * than an arranging control the grid owns. It sits in the toolbar because that is where
   * somebody looks for it; it goes here rather than above the grid so it does not read as a
   * heading, and it is the caller's because only the caller knows what the question is.
   */
  toolbar,
  /**
   * Something the screen has to say or offer about the whole list — start rows naming a
   * removed class, the entries' class chips — under the toolbar. Handed a way to open one of `actions`, so the notice can
   * offer the fix as well as the news.
   */
  notice,
  /** How the add-and-edit dialog arranges the record — see `DialogLayout`. */
  dialogLayout,
  omitColumns,
  hideByDefault,
  cardFirst,
  newRow,
  actions,
  /** Adding is offered only when something can actually be written. */
  canAdd = true,
  /**
   * `query` is the arranged list; `recent` is the change trail's order.
   *
   * A recent grid is the same component with the arranging taken away — see the section it
   * renders below itself.
   */
  mode = "query",
  /**
   * Whether to put the "Recently modified" list under this one. On by default, and off for
   * the recent list itself, which would otherwise render one under itself for ever.
   */
  showRecent = true,
  syncToUrl = true,
  urlKey,
  rowActions,
  renderCell,
  renderValue,
  rowExtra,
  cardTitle,
  warnChange,
  optionBadge,
  arrangement,
  translate,
  className,
}: {
  source: GridSource;
  can: { manage: boolean; record: boolean; administer: boolean };
  title?: React.ReactNode;
  defaultGroup?: string;
  defaultSort?: { field: string; dir: Direction };
  /**
   * What decides between rows the chosen sort calls equal — the name, among classes no
   * one has given a place yet. Sent after the sort, never shown as one.
   */
  tiebreak?: { field: string; dir: Direction };
  selectable?: boolean;
  bulkActions?: BulkAction[];
  onBulkDelete?: (ids: string[]) => void | Promise<void>;
  fixedFilters?: Filter[];
  toolbar?: React.ReactNode;
  notice?: (openAction: (key: string) => void) => React.ReactNode;
  dialogLayout?: DialogLayout;
  /**
   * Columns this screen has no business showing, by field name.
   *
   * The columns come from the server — one list per collection, the same for every screen
   * that draws it — and that is right nearly always. It is wrong when one *stage* of a
   * format cannot have a value at all: the mikrosprint's qualification has no penalties,
   * ever, so a Penalties column there is a column of zeroes that invites somebody to
   * wonder what would put a number in it.
   *
   * Deliberately a screen's decision and not a hidden-by-default flag on the column. The
   * reader can unhide anything they have chosen to hide; this is about a column that has
   * no meaning here, which is not a preference to be overridden.
   */
  omitColumns?: string[];
  /**
   * Columns hidden until the reader turns them on — beside the format's `default_hidden`,
   * for one that only means nothing on *this* event, such as the round where there is one.
   */
  hideByDefault?: string[];
  /**
   * Columns a narrow card shows before the table's order — what somebody holding a phone opened
   * this list for, when the table has it far to the right. The wide table is not reordered.
   */
  cardFirst?: string[];
  /**
   * What a new record starts with — typically a field this screen omits but the record
   * still needs, such as the only stage there is. A function is asked again after each save
   * in the add dialog, with the record just saved: the next one's place in an order follows
   * from it, before the grid has heard about it.
   */
  newRow?: NewRow;
  actions?: GridAction[];
  /**
   * What can be done to one row, in its menu and under the right mouse button.
   *
   * A function of the row rather than a list, because what is on offer depends on what the
   * record is: a card read that belongs to somebody can be taken away from them, and one
   * that belongs to nobody cannot.
   */
  rowActions?: (row: Record<string, unknown>) => RowAction[];
  /**
   * Lets the screen draw one cell itself. `undefined` means "as usual".
   *
   * For the cell that has to *offer* something rather than show it — a read with no runner
   * against it needs a way to give it one, and the place somebody looks for that is the
   * empty space where the name would be.
   */
  renderCell?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => React.ReactNode | undefined;
  /**
   * Draws one cell's *value* itself, inside the grid's own cell: clicking it still edits
   * the field as usual. `undefined` means "as usual".
   */
  renderValue?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => React.ReactNode | undefined;
  /**
   * A control of the screen's own on each row, just before its menu, on a wide row and on a
   * phone's card alike — for the one act a row is worth a button for rather than a line in
   * its menu (the demo's set-to-now on a stage). Not passed to the recent list: a glance at
   * what changed is not where anything is done.
   */
  rowExtra?: (row: Record<string, unknown>) => React.ReactNode;
  /**
   * The column a narrow card is titled by, when the first is not the one that names the
   * record — a class's place in the order comes first, and a card titled "1" says nothing.
   */
  cardTitle?: string;
  /**
   * Why a change needs a second thought, from the screen's own knowledge — an entry moved
   * to a class on another course after the draw. Such a choice is marked in red in the
   * picker, and saving it asks first and then tells the server it was confirmed.
   */
  warnChange?: ChangeWarning;
  /** Drawn beside each choice of a reference column, for one row — see `OptionBadge`. */
  optionBadge?: OptionBadge;
  /**
   * Another grid's column order and hidden set, followed instead of this one's own — the
   * recent list under a grid shows the columns the grid above shows, as they change.
   */
  arrangement?: { order: string[]; hidden: string[] };
  canAdd?: boolean;
  mode?: GridMode;
  showRecent?: boolean;
  /**
   * Whether this grid's state lives in the address bar, so a link, a reload and the back
   * button all keep it. On, because it is what a grid a page is about should do.
   */
  syncToUrl?: boolean;
  /**
   * A name for this grid's parameters, when its page draws more than one.
   *
   * `urlKey="entries"` writes `?entries.q=anna`. The page's main grid leaves it unset and
   * takes the bare names, because `?q=anna` is what a link should look like when there is
   * only one thing it could mean.
   */
  urlKey?: string;
  /**
   * Turns a column's label into this reader's language.
   *
   * A manifest's labels are the *plugin's* strings, translated against the bundle's own
   * catalogue rather than the application's — so the host cannot translate them itself and
   * has to be handed the bundle's translator. Absent (the readouts grid, whose columns are
   * the host's) the labels are already in the right place.
   */
  translate?: (message: string) => string;
  className?: string;
}) {
  const intl = useIntl();
  const confirm = useConfirm();
  const { enqueueSnackbar } = useSnackbar();
  // A recent list has nothing to arrange: no sort to choose, no grouping, no filter and no
  // search. Not disabled controls — absent ones, because a control that is there and does
  // nothing is a question about why.
  const arranged = mode === "query";
  // A recent list has no sort to choose and nothing to group by. It still has a search box
  // and a column chooser, because a round's page is a working screen: "which card was
  // 203457" is a question somebody at the desk actually has, and which columns answer it is
  // theirs to decide.
  const searchable = true;
  // Callers build these inline — `source={{ kind: "collection", ... }}`, `can={{ ... }}` —
  // so they are new objects on every render of whatever holds the grid. Pinned to their
  // contents here, once, so everything below can depend on them without being invalidated
  // by an unrelated render two components up.
  const source = usePinned(
    sourceProp,
    [
      sourceProp.kind,
      sourceProp.eventId,
      (sourceProp as { pluginId?: string }).pluginId,
      (sourceProp as { collection?: string }).collection,
    ].join("\u0000"),
  );
  const can = usePinned(canProp, `${canProp.manage}|${canProp.record}|${canProp.administer}`);
  // No tick boxes on the recent list: a bulk operation is taken on a set somebody chose,
  // and "the twenty rows most recently touched" is not a set anybody chose.
  const selectable = selectionOffered && arranged;

  // Ten on the recent list: it is a glance at what just happened, under a list somebody is
  // actually working in, and fifty rows of it would push that list off the screen.
  const defaults = React.useMemo(
    () => ({
      sort: defaultSort,
      group: defaultGroup,
      size: mode === "recent" ? 10 : 50,
    }),
    [defaultSort, defaultGroup, mode],
  );
  // In the address, so the back button, a reload and a link all keep it — see `urlState.ts`.
  // Field to the values ticked on it. Empty list and absent are the same thing — no filter
  // — which is what makes clearing one a matter of deleting the key.
  const [{ page, size, sort, group, q: committed, ticked }, apply] =
    useGridState(syncToUrl, urlKey, defaults);
  const setPage = (next: number) => apply({ page: next });
  const setSize = (next: number) => apply({ size: next });
  const setSort = (next: { field: string; dir: Direction } | null) =>
    apply({ sort: next });
  const setGroup = (next: string | undefined) => apply({ group: next });
  const setTicked = (field: string, values: string[]) =>
    apply({ ticked: { ...ticked, [field]: values } });

  // The box's own contents, which have to keep up with typing. What is *searched for* is
  // the debounced value below, and that is what reaches the address: a key per character
  // would be a history entry per character even with `replace`.
  // The address changing under the box — the back button, a link opened, another screen
  // navigating — puts its value back in the box. Without it the two disagree and the box
  // shows a search that is no longer being made.
  const [search, setSearch] = useStateFrom(committed);
  const [selected, setSelected] = React.useState<Set<string>>(new Set());
  const [editing, setEditing] = React.useState<{
    id: string;
    field: string;
  } | null>(null);
  const [dialogRow, setDialogRow] = React.useState<Record<
    string,
    unknown
  > | null>(null);
  const [dialogOpen, setDialogOpen] = React.useState(false);
  const [actionKey, setActionKey] = React.useState<string | null>(null);
  // The bulk dialog keeps the ids it was opened with: the selection is cleared on the way
  // in, so the bar does not sit under the dialog offering the same act again.
  const [bulkOpen, setBulkOpen] = React.useState<{
    label: string;
    ids: string[];
  } | null>(null);

  // Typing is not a request per keystroke. 250ms is long enough to swallow a burst and
  // short enough that the list feels attached to the box.
  React.useEffect(() => {
    if (search === committed) return;
    const timer = window.setTimeout(() => apply({ q: search }), 250);
    return () => window.clearTimeout(timer);
    // `apply` closes over the current state and so is new every render; depending on it
    // would restart the timer on every keystroke's re-render and never fire.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [search, committed]);


  const debounced = committed;
  const tickedKey = JSON.stringify(ticked);

  const query: GridQuery = React.useMemo(() => {
    const filters: Filter[] = [
      ...(fixedFilters ?? []),
      ...Object.entries(ticked)
        .filter(([, values]) => values.length > 0)
        .map(([field, values]) => ({
          field,
          op: "in" as const,
          value: values,
        })),
    ];
    return {
      page,
      size,
      sort: arranged && sort
        ? tiebreak && tiebreak.field !== sort.field
          ? [sort, tiebreak]
          : [sort]
        : [],
      q: debounced || undefined,
      group: arranged ? group : undefined,
      filters,
    };
    // `tickedKey` rather than `ticked`: the object is rebuilt on every tick, and depending
    // on it directly would rebuild the query — and so refetch — on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [page, size, sort, debounced, group, arranged, tickedKey, fixedFilters, tiebreak?.field, tiebreak?.dir]);

  const result = useGridPage(source, query, "online", mode);
  // On the shared clock like everything else, so a grid at the finish follows the race.
  useOnRefresh(() => void result.refetch(), "eventId" in source ? source.eventId : undefined);

  // Pinned, because `?? []` is a new array on every render and everything below memoises
  // on it — the translated columns were being rebuilt each time the grid drew.
  // Dropped here rather than at any of the places that draw a column, so nothing
  // downstream can put one back: the arranger, the column chooser and the filter menu all
  // read from this and would otherwise offer a column the screen has said is meaningless.
  const omitted = omitColumns?.join(",") ?? "";
  // **A column only for an event with several of something** (`only_with_several`) — an
  // entry's rounds, on a race run once. Counted through the same reference lookup the
  // cells use, and hidden until the count is known rather than shown and then taken away.
  const several = useReferenceLabels(
    source.kind === "collection" ? source.eventId : "",
    source.kind === "collection" ? source.pluginId : "",
    (result.data?.columns ?? [])
      .filter((c) => c.only_with_several)
      .map((c) => ({
        ...c,
        kind: "reference" as const,
        reference: { collection: c.only_with_several!, label_field: c.reference?.label_field ?? "name" },
      })),
  );
  const rawColumns = React.useMemo(
    () => {
      const columns = (result.data?.columns ?? []).filter(
        (column) => !column.only_with_several || (several.data?.get(column.only_with_several)?.size ?? 0) >= 2,
      );
      if (!omitted) return columns;
      const drop = new Set(omitted.split(","));
      return columns.filter((column) => !drop.has(column.field));
    },
    // `omitted` rather than the array: a fresh `["penalties"]` on every render would
    // rebuild this, and everything below memoises on it.
    [result.data?.columns, omitted, several.data],
  );
  // Labels through the bundle's catalogue, and the select options with them — an option
  // reading "Did not start" in a Hungarian table is the same bug as a heading doing it.
  const allColumns = React.useMemo(
    () =>
      translate
        ? rawColumns.map((column) => ({
            ...column,
            label: translate(column.label),
            empty_label: column.empty_label && translate(column.empty_label),
            options: column.options?.map((option) => ({
              ...option,
              label: translate(option.label),
            })),
            reference: column.reference
              ? {
                  ...column.reference,
                  gone: column.reference.gone && translate(column.reference.gone),
                  unnamed: column.reference.unnamed && translate(column.reference.unnamed),
                }
              : column.reference,
          }))
        : rawColumns,
    [rawColumns, translate],
  );
  // The reader's own set and order, per device — the same shape of choice as the clock
  // format or the refresh interval, and kept the same way.
  const preferenceKey = columnPreferenceKey(source);
  const [preference, setPreference] = React.useState<{
    order: string[];
    hidden: string[];
    /** Whether the reader has said anything at all — see `effectiveHidden`. */
    touched: boolean;
  }>(() => {
    try {
      const raw = window.localStorage.getItem(preferenceKey);
      const parsed = raw ? JSON.parse(raw) : null;
      return {
        order: Array.isArray(parsed?.order) ? parsed.order : [],
        hidden: Array.isArray(parsed?.hidden) ? parsed.hidden : [],
        touched: Boolean(parsed),
      };
    } catch {
      // A device with no storage, or something else's key: the plugin's order is a
      // perfectly good answer and not a reason to fail to draw a table.
      return { order: [], hidden: [], touched: false };
    }
  });
  // Until the reader says something, the plugin's own `default_hidden` decides; afterwards
  // their list is the whole answer, so turning one of those back on sticks.
  // By value: the caller's array is a fresh one each render.
  const heldHideByDefault = usePinned(hideByDefault, hideByDefault?.join(",") ?? "");
  const hiddenColumns = React.useMemo(
    () =>
      preference.touched
        ? preference.hidden
        : [...defaultHidden(allColumns), ...(heldHideByDefault ?? [])],
    [preference.touched, preference.hidden, allColumns, heldHideByDefault],
  );
  const savePreference = (next: { order: string[]; hidden: string[] }) => {
    setPreference({ ...next, touched: true });
    try {
      window.localStorage.setItem(preferenceKey, JSON.stringify(next));
    } catch {
      // Not being able to remember it is not a reason to refuse to do it.
    }
  };
  const resetPreference = () => {
    setPreference({ order: [], hidden: [], touched: false });
    try {
      window.localStorage.removeItem(preferenceKey);
    } catch {
      // As above.
    }
  };
  const columnOrder = arrangement?.order ?? preference.order;
  const columnsHidden = arrangement?.hidden ?? hiddenColumns;
  const columns = React.useMemo(
    () => arrangeColumns(allColumns, columnOrder, columnsHidden),
    [allColumns, columnOrder, columnsHidden],
  );
  // The record dialog shows every field, the ones hidden in the grid too: opening a record
  // is asking for all of it, and a field hidden to keep the table narrow is not one nobody
  // may read or change. In the grid's order, so it reads like the row it opened from.
  const dialogColumns = React.useMemo(
    () => arrangeColumns(allColumns, columnOrder, []),
    [allColumns, columnOrder],
  );
  const omittedColumns = React.useMemo(
    () => (omitted ? omitted.split(",") : undefined),
    [omitted],
  );
  // What the recent list under this grid follows, kept stable so it is not redrawn for nothing.
  const ownArrangement = React.useMemo(
    () => ({ order: preference.order, hidden: hiddenColumns }),
    [preference.order, hiddenColumns],
  );

  const rows = result.data?.rows ?? [];
  const total = result.data?.total ?? 0;
  const groups = result.data?.groups ?? [];

  // Never undefined below, so the row does not branch on whether the screen offered any.
  const rowActionsFor = React.useCallback(
    (row: Record<string, unknown>) => rowActions?.(row) ?? [],
    [rowActions],
  );

  const patch = usePatchCell(source);
  const saveRow = useSaveRow(source);
  const removeRow = useDeleteRow(source);

  // Removing a selection is a *job*, not four hundred requests: one operation in the
  // history, one press to undo, and it finishes whether or not this page is still open.
  const queryClient = useQueryClient();
  const eventId = source.kind === "collection" ? source.eventId : "";
  const startJob = useStartJob(eventId);
  const [watching, setWatching] = React.useState<string | null>(null);
  // The removal started here, shown above the grid until put away (`JobProgress`).
  const [shownJob, setShownJob] = React.useState<string | null>(null);
  const jobs = useJobs(watching ? eventId : "");
  // The server answers the enqueue before it has written anything, so the rows are still
  // there when the request resolves. The queue is already polled at two seconds while
  // something is running; this waits for *this* job to leave that state and refreshes then,
  // rather than guessing at a delay.
  const watchedJob = watching ? jobs.data?.find((j) => j.id === watching) : undefined;
  const [finished, setFinished] = React.useState<string | null>(null);
  if (watching && watchedJob && !isLive(watchedJob)) {
    setFinished(watching);
    setWatching(null);
  }
  // `source` is rebuilt by the caller on every render; its contents are what matter.
  const refreshAfterJob = React.useEffectEvent(() => {
    void queryClient.invalidateQueries({ queryKey: gridKey(source) });
  });
  React.useEffect(() => {
    if (finished) refreshAfterJob();
  }, [finished]);

  const deleteSelection =
    onBulkDelete ??
    (source.kind === "collection"
      ? async (ids: string[]) => {
          const job = await startJob.mutateAsync({
            kind: "bulk_delete",
            plugin_id: source.pluginId,
            collection: source.collection,
            ids,
            // The label is what the queue shows, so it is written here in the reader's
            // language rather than left to the server, which has no idea what they read.
            label: intl.formatMessage(
              {
                defaultMessage:
                  "{count, plural, one {Removing one record} other {Removing # records}}",
                description: "Label of the bulk delete job in the queue",
                id: "dataGrid.bulkDeleteJob",
              },
              { count: ids.length },
            ),
          });
          setWatching(job.id);
          setShownJob(job.id);
        }
      : undefined);

  // Reference columns need their target collection's names. One hook per column is not
  // possible, so the first reference column is resolved here and the rest fall back to
  // showing ids — collections with two reference columns do not exist yet, and a hook in
  // a loop would be a rules-of-hooks violation waiting to happen.
  const suggestColumn = columns.find((c) => c.suggest);
  const suggested = useColumnValues(source, suggestColumn?.field ?? null);
  const suggestions = React.useMemo<Record<string, string[]>>(
    () =>
      suggestColumn && suggested.data
        ? {
            [suggestColumn.field]: suggested.data
              .map((v) => v.value)
              .filter(Boolean),
          }
        : {},
    [suggestColumn, suggested.data],
  );

  // **Every** reference column, not the first: a grid can point at two collections at once
  // (a course belongs to a round and is run by several classes), and naming one of them left
  // the other showing ids.
  const labelSets = useReferenceLabels(
    source.kind === "collection" ? source.eventId : "",
    source.kind === "collection" ? source.pluginId : "",
    source.kind === "collection" ? columns : undefined,
  );
  /**
   * The names for one column's target collection, or nothing while they load.
   *
   * Once they have loaded they are the whole collection, so an id missing from them points
   * at something removed — a class deleted after a start row named it — and reads as
   * "[deleted category]" rather than as an id nobody can read.
   */
  const labelsFor = React.useCallback(
    (column: ColumnSpec | undefined) => {
      const held =
        column?.reference && labelSets.data?.get(column.reference.collection);
      if (!held || !column?.reference) return undefined;
      const gone =
        column.reference.gone ??
        intl.formatMessage({
          defaultMessage: "deleted",
          description:
            "Shown in brackets for a reference to a record that was removed",
        });
      return new LabelsWithGone(held, `[${gone}]`, column.reference.unnamed);
    },
    [labelSets.data, intl],
  );
  // Creating the thing being pointed at is a single-reference affair: "add the class you
  // just typed" makes sense when the cell holds one, and a tick-list has nowhere to type.
  // Never one pointing back into this same collection: typing "5" in "after start row" is
  // not a way to make a start row.
  const referenceColumn = columns.find(
    (c) =>
      c.kind === "reference" &&
      !(source.kind === "collection" && c.reference?.collection === source.collection),
  );
  // Offered only to somebody who may edit the column that points there. The server checks
  // the referenced collection's own write capability again — this only decides whether the
  // row is drawn.
  const createReference = useCreateReference(
    source.kind === "collection" ? source.eventId : "",
    source.kind === "collection" ? source.pluginId : "",
    referenceColumn,
  );
  const createRef = useLatest(createReference);
  const onCreateReference = React.useMemo(
    () =>
      referenceColumn && canEdit(referenceColumn, can)
        ? (name: string) => createRef.current.mutateAsync(name)
        : undefined,
    [referenceColumn, can, createRef],
  );

  // The numbers a row may take depend on its group, so the free ones are worked out per row
  // from the whole collection rather than once per column.
  const numberedColumn = columns.find((c) => c.numbered_within);
  const siblings = useCollectionDocs(
    source,
    Boolean(numberedColumn && canEdit(numberedColumn, can)),
  );
  const numberOptions = React.useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      const group = column.numbered_within ?? "";
      const taken = (siblings.data ?? [])
        .filter((doc) => doc.id !== row.id && doc[group] === row[group])
        .map((doc) => Number(doc[column.field]));
      const { gaps, next } = freeNumbers(taken);
      return [
        ...gaps.map((n) => ({ value: String(n), label: String(n) })),
        {
          value: String(next),
          label: intl.formatMessage(
            {
              id: "WAGhqg",
              defaultMessage: "{number} (next)",
              description: "The next free number offered for a numbered column",
            },
            { number: next },
          ),
        },
      ];
    },
    [siblings.data, intl],
  );

  const referenceOptions = React.useMemo(() => {
    const out: Record<string, { value: string; label: string }[]> = {};
    for (const column of columns) {
      if (column.kind !== "reference" && column.kind !== "references") continue;
      const held =
        column.reference && labelSets.data?.get(column.reference.collection);
      if (!held) continue;
      const barred = column.reference?.not_with ? held.unpickable : undefined;
      out[column.field] = [...held.entries()].filter(([value]) => !barred?.has(value)).map(([value, label]) => ({
        value,
        label: label || column.reference?.unnamed || value,
      }));
    }
    return out;
  }, [columns, labelSets.data]);

  /** Ids to names for each reference column, by field, as the rows want them. */
  const labelsByField = React.useMemo(() => {
    const out: Record<string, Map<string, string>> = {};
    for (const column of columns) {
      const held = labelsFor(column);
      if (held) out[column.field] = held;
    }
    return out;
  }, [columns, labelsFor]);

  const idOf = (row: Record<string, unknown>) =>
    typeof row.id === "string" ? row.id : "";

  // Rows that just changed light up — see `flash.ts`. The view is the query, so turning a
  // page or re-sorting brings rows in without lighting all of them.
  const flashes = useRowFlashes(rows, idOf, `${mode}:${JSON.stringify(query)}`);

  // Every callback a row receives is stable, and every list it receives is memoised:
  // `GridRow` is wrapped in `React.memo`, and a prop rebuilt on each render would defeat it
  // completely — the rows would re-render exactly as they did before, only with more code.
  const toggle = React.useCallback(
    (id: string) =>
      setSelected((current) => {
        const next = new Set(current);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      }),
    [],
  );
  const startEditing = React.useCallback(
    (id: string, field: string) => setEditing({ id, field }),
    [],
  );
  const cancelEditing = React.useCallback(() => setEditing(null), []);

  const allOnPageSelected =
    rows.length > 0 && rows.every((row) => selected.has(idOf(row)));

  /**
   * Says so when a change succeeded and took the row off the screen.
   *
   * The change is applied in the cache immediately, so the cell shows the new value at
   * once; then the page is refetched, and the row may not be in it — a name edited under a
   * sort by name, a class changed under a grouping, a card number typed into a view
   * filtered on "no card yet". Without a word said, that reads as the edit having deleted
   * the record. The recent list below is where it went, which is most of why it exists.
   */
  const noticeIfItLeft = async (id: string) => {
    const { data } = await result.refetch();
    if (!data || data.rows.some((row) => idOf(row) === id)) return;
    enqueueSnackbar(
      arranged && (sort || group || debounced)
        ? intl.formatMessage({
            defaultMessage:
              "Saved. The record is no longer in this view — the sorting or grouping moved it.",
            description:
              "Notice when an edit moved a record out of the arranged view",
          })
        : intl.formatMessage({
            defaultMessage: "Saved. The record is no longer on this page.",
            description:
              "Notice when an edit moved a record off the visible page",
          }),
      { variant: "info" },
    );
  };

  /** Asks about whatever the screen warns of; `null` when the answer was no. */
  const confirmed = async (warnings: string[]): Promise<boolean | null> => {
    if (warnings.length === 0) return false;
    const yes = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Change it anyway?",
        description:
          "Title of the confirmation before a change the screen warns about",
      }),
      description: warnings.join("\n"),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Change it",
        description: "Confirm button of a change the screen warns about",
      }),
    });
    return yes ? true : null;
  };

  const commitCell = async (id: string, column: ColumnSpec, value: unknown) => {
    // An ordered set stays open: arranging it is several moves, each written as it is made,
    // and it closes on Escape or a click elsewhere (`ReferenceTicks`).
    if (!column.reference?.ordered) setEditing(null);
    markEdited(id);
    const row = rows.find((one) => idOf(one) === id);
    const warning = row && warnChange?.(column, row, value);
    const sure = await confirmed(warning ? [warning] : []);
    if (sure === null) return;
    await patch.mutateAsync({
      id,
      field: column.field,
      value,
      confirmed: sure,
    });
    await noticeIfItLeft(id);
  };

  // Every sortable column, the hidden ones too: the list may be sorted by one nobody shows
  // (the entries by their full name), and a picker that cannot name the current sort is blank.
  const sortable = allColumns.filter((c) => c.sortable);
  const groupable = columns.filter((c) => c.groupable);
  // A grouping may name several fields, "interval_minutes,offset_minutes": one heading per
  // combination, keyed the way the server keys it.
  const groupFields = React.useMemo(
    () =>
      group
        ? group
            .split(",")
            .map((f) => f.trim())
            .filter(Boolean)
        : [],
    [group],
  );
  // What a narrow card shows before "Details".
  //
  // The same order as the wide table, which is the reader's arrangement and, failing that,
  // the plugin's declaration. It used to re-sort by the manifest's `priority`, so a column
  // declared last could appear second on a phone — the two layouts disagreed about the
  // order of the same list, and the one somebody had just arranged was the one that lost.
  //
  // `onCard` is every candidate; each card shows the first few that have something to say
  // (`GridRow`). The column the list is grouped by is left out — the group heading above
  // the card already says it — and so is an empty value: a phone card of "Vacant —" lines
  // is three rows spent saying nothing, while the club and the card number wait in Details.
  //
  // The heading is the first column unless the screen names another (`cardTitle`).
  // By value: the caller's array is a fresh one each render.
  const heldCardFirst = usePinned(cardFirst, cardFirst?.join(",") ?? "");
  const { heading, onCard } = React.useMemo(() => {
    const heading = columns.find((c) => c.field === cardTitle) ?? columns[0];
    const candidates = columns.filter((c) => c !== heading && !groupFields.includes(c.field));
    const first = (heldCardFirst ?? [])
      .map((field) => candidates.find((c) => c.field === field))
      .filter((c): c is (typeof candidates)[number] => c !== undefined);
    return {
      heading,
      onCard: [...first, ...candidates.filter((c) => !first.includes(c))],
    };
  }, [columns, groupFields, cardTitle, heldCardFirst]);

  const openRow = React.useCallback((row: Record<string, unknown>) => {
    setDialogRow(row);
    setDialogOpen(true);
  }, []);

  // The commit itself closes over the query, the sort and the grouping, all of which move.
  // A ref keeps the *identity* the rows see fixed while the behaviour stays current — the
  // alternative is a callback that changes every render, which is no callback at all.
  const commitRef = useLatest(commitCell);
  const commitCellStable = React.useCallback(
    (id: string, column: ColumnSpec, value: unknown) =>
      void commitRef.current(id, column, value),
    [commitRef],
  );

  const pages = Math.max(1, Math.ceil(total / Math.max(1, size)));

  // Above the rows and below them: a long page is paged from wherever one is in it.
  const pager = (
    <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
      <span className="tabular-nums">
        <FormattedMessage
          defaultMessage="{from}–{to} of {total}"
          description="Which rows of how many the grid is showing"
          values={{
            from: total === 0 ? 0 : page * size + 1,
            to: Math.min(total, (page + 1) * size),
            total,
          }}
        />
      </span>
      <div className="flex items-center gap-1">
        <Select
          value={String(size)}
          onValueChange={(next) => setSize(Number(next))}
        >
          <SelectTrigger size="sm" className="h-7 w-auto gap-1 text-xs">
            <SelectValue />
          </SelectTrigger>
          <SelectContent align="end">
            {[10, 20, 50, 100, 200].map((n) => (
              <SelectItem key={n} value={String(n)}>
                {n}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="size-7"
          disabled={page === 0}
          onClick={() => setPage(Math.max(0, page - 1))}
          aria-label={intl.formatMessage({
            defaultMessage: "Previous page",
            description: "Grid pagination button",
          })}
        >
          <ChevronLeftIcon className="size-4" aria-hidden />
        </Button>
        <span className="tabular-nums">
          {page + 1}/{pages}
        </span>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="size-7"
          disabled={page + 1 >= pages}
          onClick={() => setPage(page + 1)}
          aria-label={intl.formatMessage({
            defaultMessage: "Next page",
            description: "Grid pagination button",
          })}
        >
          <ChevronRightIcon className="size-4" aria-hidden />
        </Button>
      </div>
    </div>
  );

  return (
    // `@container` and not a viewport query: see the note at the top.
    <div className={cn("@container grid gap-3", className)}>
      <div className="flex flex-wrap items-center gap-2">
        {title ? (
          <h3 className="mr-auto text-base font-semibold">{title}</h3>
        ) : null}

        {toolbar}

        {searchable ? (
          <div className="relative">
            <SearchIcon
              className="pointer-events-none absolute top-1/2 left-2 size-4 -translate-y-1/2 text-muted-foreground"
              aria-hidden
            />
            <Input
              className="h-8 w-44 pl-8"
              value={search}
              onChange={(e) => setSearch(e.currentTarget.value)}
              placeholder={intl.formatMessage({
                defaultMessage: "Search",
                description: "Placeholder of the data grid search box",
              })}
            />
          </div>
        ) : null}

        {arranged && groupable.length > 0 ? (
          <Select
            value={group ?? "__none"}
            onValueChange={(next) =>
              setGroup(next === "__none" ? undefined : next)
            }
          >
            <SelectTrigger size="sm" className="h-8 w-auto gap-1">
              <SelectValue />
            </SelectTrigger>
            <SelectContent align="end">
              <SelectItem value="__none">
                {intl.formatMessage({
                  defaultMessage: "No grouping",
                  description: "Data grid option for showing one flat list",
                })}
              </SelectItem>
              {[defaultGroup, group]
                .filter(
                  (g, i, all): g is string =>
                    !!g?.includes(",") && all.indexOf(g) === i,
                )
                .map((combined) => (
                  <SelectItem key={combined} value={combined}>
                    {intl.formatMessage(
                      {
                        defaultMessage: "By {column}",
                        description: "Data grid grouping option",
                      },
                      {
                        column: combined
                          .split(",")
                          .map(
                            (f) =>
                              allColumns.find((c) => c.field === f)?.label ?? f,
                          )
                          .join(", "),
                      },
                    )}
                  </SelectItem>
                ))}
              {groupable.map((column) => (
                <SelectItem key={column.field} value={column.field}>
                  {intl.formatMessage(
                    {
                      defaultMessage: "By {column}",
                      description: "Data grid grouping option",
                    },
                    { column: column.label },
                  )}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : null}

        {/* On a narrow container the header row is gone, so sorting needs its own
            control — a table you cannot sort on a phone is a table you scroll. */}
        {arranged && sortable.length > 0 ? (
          <Select
            value={sort ? `${sort.field}:${sort.dir}` : "__none"}
            onValueChange={(next) => {
              if (next === "__none") return setSort(null);
              const [field, dir] = next.split(":");
              setSort({ field, dir: dir as Direction });
            }}
          >
            <SelectTrigger size="sm" className="h-8 w-auto gap-1 @2xl:hidden">
              <SelectValue />
            </SelectTrigger>
            <SelectContent align="end">
              <SelectItem value="__none">
                {intl.formatMessage({
                  defaultMessage: "Unsorted",
                  description: "Data grid option for no sorting",
                })}
              </SelectItem>
              {sortable.flatMap((column) => [
                <SelectItem
                  key={`${column.field}:asc`}
                  value={`${column.field}:asc`}
                >
                  {column.label} ↑
                </SelectItem>,
                <SelectItem
                  key={`${column.field}:desc`}
                  value={`${column.field}:desc`}
                >
                  {column.label} ↓
                </SelectItem>,
              ])}
            </SelectContent>
          </Select>
        ) : null}

        {allColumns.length > 1 && !arrangement ? (
          <ColumnChooser
            columns={allColumns}
            order={preference.order}
            hidden={hiddenColumns}
            changed={preference.touched}
            onChange={savePreference}
            onReset={resetPreference}
          />
        ) : null}

        {/* **Not gated on `arranged`.** Everything above this line is the chrome of a table
            somebody arranges — grouping, sorting, the filter chips — and a change trail has
            none of it. An action is a different kind of thing: it acts on the *collection*,
            not on the view of it, and importing courses or typing in a card read makes
            exactly as much sense over a log as over a sorted table.

            It was gated, and the failure was silent in the worst way: the prop is accepted,
            it typechecks, the callback is wired, and the button is simply never drawn. The
            first screen to want one was a `recent` grid, and the button went missing with
            nothing anywhere to say why. */}
        {(actions ?? []).map((action) => (
          <Button
            key={action.key}
            type="button"
            size="sm"
            variant={action.demo ? "demo" : "outline"}
            // Narrow, several of these are folded into the menu below: on a phone they were
            // two rows of buttons above the list, the rarely-used import and the destructive
            // "delete everything" as prominent as "Add".
            className={cn("h-8", (actions?.length ?? 0) > 1 && "hidden @2xl:inline-flex")}
            onClick={() => setActionKey(action.key)}
          >
            {action.demo ? <AstroidIcon aria-hidden /> : null}
            {action.label}
          </Button>
        ))}
        {(actions?.length ?? 0) > 1 ? (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                type="button"
                size="sm"
                variant="outline"
                className="h-8 @2xl:hidden"
                aria-label={intl.formatMessage({
                  defaultMessage: "More actions",
                  description: "Data grid button folding the list's actions into a menu on a narrow screen",
                })}
              >
                <MoreHorizontalIcon className="size-4" aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {(actions ?? []).map((action) => (
                <DropdownMenuItem
                  key={action.key}
                  className={cn(action.demo && "text-demo focus:text-demo")}
                  onSelect={() => setActionKey(action.key)}
                >
                  {action.demo ? <AstroidIcon className="text-demo" aria-hidden /> : null}
                  {action.label}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
        ) : null}

        {arranged && canAdd && columns.some((c) => canEdit(c, can)) ? (
          <Button
            type="button"
            size="sm"
            className="h-8"
            onClick={() => {
              setDialogRow(null);
              setDialogOpen(true);
            }}
          >
            <PlusIcon className="size-4" aria-hidden />
            <FormattedMessage
              defaultMessage="Add"
              description="Data grid add button"
            />
          </Button>
        ) : null}
      </div>

      {notice?.((key) => setActionKey(key))}
      {shownJob && eventId ? <JobProgress eventId={eventId} jobId={shownJob} onClose={() => setShownJob(null)} /> : null}

      {/* No header row down here, so the filters get their own line. */}
      {arranged && columns.some((c) => c.filterable) ? (
        <div className="flex flex-wrap gap-1 @2xl:hidden">
          {columns
            .filter((c) => c.filterable)
            .map((column) => (
              <ColumnFilter
                key={column.field}
                source={source}
                column={column}
                selected={ticked[column.field] ?? []}
                onChange={(values) => setTicked(column.field, values)}
                translate={translate}
                labelFor={
                  column.kind === "reference" || column.kind === "references"
                    ? (value) => labelsFor(column)?.get(value) ?? value
                    : undefined
                }
                withLabel
              />
            ))}
        </div>
      ) : null}

      {/* What is selected, and what can be done with it. Only present when something is
          selected: a bar that is always there is a bar that is always in the way. */}
      {/* Held under the event's bar as the list scrolls: ticking rows is done further down
          the list, and on a phone the bar that acts on them was a screen or more above. */}
      {selectable && selected.size > 0 ? (
        <div className="sticky top-[calc(var(--bar-offset)+0.5rem)] z-20 flex flex-wrap items-center gap-2 rounded-md border bg-card px-3 py-2 text-sm shadow-md">
          <span>
            <FormattedMessage
              defaultMessage="{count} selected"
              description="How many grid rows are selected"
              values={{ count: selected.size }}
            />
          </span>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="h-7"
            onClick={() => setSelected(new Set())}
          >
            {/* Not "Clear": it sits beside the delete button, and in Hungarian both came
                out as "Törlés" — two identical buttons, one of which removes records. */}
            <FormattedMessage
              defaultMessage="Deselect all"
              description="Button clearing the grid selection"
            />
          </Button>
          {(bulkActions ?? []).map((action) => (
            <Button
              key={action.label}
              type="button"
              size="sm"
              variant="outline"
              className="h-7"
              onClick={async () => {
                if ("run" in action) await action.run([...selected]);
                else setBulkOpen({ label: action.label, ids: [...selected] });
                setSelected(new Set());
              }}
            >
              {action.label}
            </Button>
          ))}
          {/* The built-in delete only for whoever may change the collection — which a locked
              list (multiday's `lock.tsx`) says nobody may; a screen's own `onBulkDelete`
              answers for itself. */}
          {deleteSelection && (onBulkDelete || can.manage) ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="h-7 text-destructive"
              onClick={async () => {
                const ok = await confirm({
                  title: intl.formatMessage(
                    {
                      defaultMessage: "Delete {count} records?",
                      description: "Title of the bulk delete confirmation",
                    },
                    { count: selected.size },
                  ),
                  description: intl.formatMessage({
                    defaultMessage:
                      "This runs on the server and appears in the history as one act, so it can be undone in one press.",
                    description: "Body of the bulk delete confirmation",
                  }),
                  confirmLabel: intl.formatMessage({
                    defaultMessage: "Delete",
                    description: "Confirm button of the bulk delete",
                  }),
                  destructive: true,
                });
                if (!ok) return;
                await deleteSelection([...selected]);
                setSelected(new Set());
              }}
            >
              <FormattedMessage
                defaultMessage="Delete"
                description="Bulk delete button in the grid"
              />
            </Button>
          ) : null}
        </div>
      ) : null}

      {pager}

      <RequestError
        error={result.error ?? patch.error ?? removeRow.error ?? startJob.error}
      />

      {result.isPending ? (
        <DelayedFallback className="py-8" />
      ) : rows.length === 0 ? (
        <p className="py-8 text-center text-sm text-muted-foreground">
          {debounced ? (
            <FormattedMessage
              defaultMessage="Nothing matches “{search}”."
              description="Data grid empty state while searching"
              values={{ search: debounced }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="Nothing here yet."
              description="Data grid empty state"
            />
          )}
        </p>
      ) : (
        <div className="overflow-hidden rounded-md border">
          {/* The header exists only where there is room for columns. Below that the
              records are cards and a header row would be a row of labels above nothing. */}
          <div className="hidden @2xl:block">
            <div
              className="flex items-center gap-3 border-b bg-muted/50 px-3 py-2 text-xs font-medium text-muted-foreground"
              role="row"
            >
              {selectable ? (
                <input
                  type="checkbox"
                  className="size-4 shrink-0 accent-primary"
                  checked={allOnPageSelected}
                  aria-label={intl.formatMessage({
                    defaultMessage: "Select everything on this page",
                    description: "Label of the grid select-all box",
                  })}
                  onChange={(e) => {
                    // Read before the updater runs. React nulls `currentTarget` once the
                    // handler returns, and a state updater is called *after* that — so
                    // reaching for the event inside one is a crash whenever the update is
                    // not applied synchronously, which is most of the time.
                    const ticked = e.currentTarget.checked;
                    setSelected((current) => {
                      const next = new Set(current);
                      for (const row of rows) {
                        if (ticked) next.add(idOf(row));
                        else next.delete(idOf(row));
                      }
                      return next;
                    });
                  }}
                />
              ) : null}
              {columns.map((column) => (
                <div
                  key={column.field}
                  className="flex min-w-0 flex-1 items-center gap-1"
                >
                  <button
                    type="button"
                    disabled={!column.sortable}
                    className={cn(
                      "flex min-w-0 flex-1 items-center gap-1 text-left",
                      column.sortable && "hover:text-foreground",
                    )}
                    onClick={() => {
                      if (!column.sortable) return;
                      setSort(
                        sort?.field === column.field
                          ? {
                              field: column.field,
                              dir: sort.dir === "asc" ? "desc" : "asc",
                            }
                          : { field: column.field, dir: "asc" },
                      );
                    }}
                  >
                    <span className="truncate">{column.label}</span>
                    {sort?.field === column.field ? (
                      sort.dir === "asc" ? (
                        <ChevronUpIcon className="size-3" aria-hidden />
                      ) : (
                        <ChevronDownIcon className="size-3" aria-hidden />
                      )
                    ) : null}
                  </button>
                  {/* Beside the name, as a spreadsheet puts it, and only where the
                        column said it could be filtered. */}
                  {arranged && column.filterable ? (
                    <ColumnFilter
                      source={source}
                      column={column}
                      selected={ticked[column.field] ?? []}
                      onChange={(values) => setTicked(column.field, values)}
                      translate={translate}
                      labelFor={
                        column.kind === "reference" ||
                        column.kind === "references"
                          ? (value) => labelsFor(column)?.get(value) ?? value
                          : undefined
                      }
                    />
                  ) : null}
                </div>
              ))}
              {/* Two spacers, not decoration: each row ends with a cell the header has no
                  heading for — when the record was last touched, on a recent list, and the
                  row's own menu button — and without them every column above sits a
                  hundred-odd pixels right of the column below it. */}
              {!arranged ? (
                <span className={cn(MODIFIED_WIDTH, "shrink-0")} />
              ) : null}
              <span className="w-8 shrink-0" />
            </div>
          </div>

          <ul className="divide-y">
            {rows.map((row, index) => {
              const id = idOf(row);
              const groupKey = group ? groupKeyOf(row, groupFields) : null;
              const previousKey =
                group && index > 0
                  ? groupKeyOf(rows[index - 1], groupFields)
                  : null;
              const startsGroup =
                group !== undefined && groupKey !== previousKey;
              const count = groups.find((g) => g.key === groupKey)?.count;

              return (
                <React.Fragment key={id || index}>
                  {startsGroup ? (
                    <li className="sticky top-0 z-10 flex items-center justify-between gap-2 border-b bg-muted/70 px-3 py-1.5 text-xs font-semibold backdrop-blur">
                      <span className="truncate">
                        {groupFields.length > 1
                          ? groupFields
                              .map((field) => {
                                const value = String(row[field] ?? "");
                                const label =
                                  allColumns.find((c) => c.field === field)
                                    ?.label ?? field;
                                return `${label} ${labelsByField[field]?.get(value) ?? (value || "–")}`;
                              })
                              .join(" · ")
                          : group && labelsByField[group]
                            ? (labelsByField[group].get(groupKey ?? "") ??
                              groupKey)
                            : groupKey || (
                                <FormattedMessage
                                  defaultMessage="Not set"
                                  description="Grid group heading for records with no value"
                                />
                              )}
                      </span>
                      {/* The size of the class, not the size of the page. */}
                      {count !== undefined ? (
                        <span className="tabular-nums text-muted-foreground">
                          {count}
                        </span>
                      ) : null}
                    </li>
                  ) : null}

                  <GridRow
                    row={row}
                    id={id}
                    columns={columns}
                    heading={heading}
                    onCard={onCard}
                    can={can}
                    selectable={selectable}
                    selected={selected.has(id)}
                    editingField={editing?.id === id ? editing.field : null}
                    rowActions={rowActionsFor(row)}
                    renderCell={renderCell}
                    renderValue={renderValue}
                    extra={rowExtra?.(row)}
                    flash={flashes.get(id)}
                    labels={labelsByField}
                    referenceOptions={referenceOptions}
                    numberOptions={numberOptions}
                    suggestions={suggestions}
                    warnChange={warnChange}
                    optionBadge={optionBadge}
                    onCreateReference={onCreateReference}
                    createsFor={referenceColumn?.field}
                    showModified={!arranged}
                    onToggle={toggle}
                    onOpen={openRow}
                    onEdit={startEditing}
                    onCommit={commitCellStable}
                    onCancelEdit={cancelEditing}
                  />
                </React.Fragment>
              );
            })}
          </ul>
        </div>
      )}

      {pager}

      <RowDialog
        open={dialogOpen}
        onOpenChange={setDialogOpen}
        columns={dialogColumns}
        row={dialogRow}
        blank={newRow}
        layout={dialogLayout}
        can={can}
        referenceOptions={referenceOptions}
        numberOptions={numberOptions}
        suggestions={suggestions}
        warnChange={warnChange}
        optionBadge={optionBadge}
        onCreateReference={onCreateReference}
                    createsFor={referenceColumn?.field}
        saving={saveRow.isPending}
        error={saveRow.error}
        translate={translate}
        onSave={async (doc) => {
          const id =
            typeof dialogRow?.id === "string" ? dialogRow.id : undefined;
          const before = dialogRow;
          // A new record is warned about too, against itself with the field still empty: a
          // course created onto a class another course has is the same move as one edited.
          const warnings = warnChange
            ? dialogColumns.flatMap((column) => {
                const next = doc[column.field];
                const base = before ?? { ...doc, [column.field]: undefined };
                if (next === base[column.field]) return [];
                return warnChange(column, base, next) ?? [];
              })
            : [];
          const sure = await confirmed(warnings);
          if (sure === null) return false;
          if (id) markEdited(id);
          const saved = (await saveRow.mutateAsync({ id, doc, confirmed: sure })) as
            | { id?: unknown }
            | undefined;
          if (!id && typeof saved?.id === "string") markEdited(saved.id);
          // Same courtesy as an edited cell: a whole-record save can move it out of the
          // view just as easily, and more of it changed.
          if (id) await noticeIfItLeft(id);
          // A new record closes the dialog onto a page it may not be on — sorted elsewhere,
          // filtered out, on page four — so its arrival is said rather than left to be found.
          else {
            const name = typeof doc.name === "string" ? doc.name.trim() : "";
            enqueueSnackbar(
              name
                ? intl.formatMessage(
                    {
                      defaultMessage: "“{name}” added.",
                      description:
                        "Notice after a new record was added from the grid's dialog, naming it",
                    },
                    { name },
                  )
                : intl.formatMessage({
                    defaultMessage: "Added.",
                    description:
                      "Notice after a new record with no name was added from the grid's dialog",
                  }),
              { variant: "success" },
            );
          }
        }}
        onDelete={
          dialogRow && can.manage
            ? async () => {
                const ok = await confirm({
                  title: intl.formatMessage({
                    defaultMessage: "Delete this record?",
                    description:
                      "Title of the single-record delete confirmation",
                  }),
                  confirmLabel: intl.formatMessage({
                    defaultMessage: "Delete",
                    description: "Confirm button of the single-record delete",
                  }),
                  destructive: true,
                });
                if (!ok) return;
                await removeRow.mutateAsync(idOf(dialogRow));
                setDialogOpen(false);
              }
            : undefined
        }
      />

      {/* What has just happened here, under what somebody arranged.

          Always present rather than a thing to open: the case it is for is an edit that
          moved a row out of the view above, and a list somebody has to go and find is no
          use to a person who does not yet know the row went anywhere. It is the same
          component with the arranging taken away, so a cell is edited here exactly as it is
          up there. */}
      <Dialog
        open={actionKey !== null}
        onOpenChange={(open) => !open && setActionKey(null)}
      >
        <DialogContent
          className={cn(
            "max-h-[85svh] overflow-y-auto",
            (actions ?? []).find((a) => a.key === actionKey)?.wide &&
              "sm:max-w-5xl",
          )}
        >
          {(() => {
            const action = (actions ?? []).find((a) => a.key === actionKey);
            if (!action) return null;
            return (
              <>
                <DialogHeader>
                  <DialogTitle>{action.label}</DialogTitle>
                  {action.description ? (
                    <DialogDescription>{action.description}</DialogDescription>
                  ) : null}
                </DialogHeader>
                {/* The grid refreshes when the dialog closes, whatever happened inside it:
                    an import that wrote four hundred entries and a dialog dismissed with
                    nothing done are the same to us, and asking the caller to report which
                    is a rule somebody eventually forgets. */}
                {action.content(() => {
                  setActionKey(null);
                  void queryClient.invalidateQueries({
                    queryKey: gridKey(source),
                  });
                })}
              </>
            );
          })()}
        </DialogContent>
      </Dialog>

      <Dialog
        open={bulkOpen !== null}
        onOpenChange={(open) => !open && setBulkOpen(null)}
      >
        <DialogContent className="max-h-[85svh] overflow-y-auto">
          {(() => {
            const action = (bulkActions ?? []).find(
              (a) => a.label === bulkOpen?.label,
            );
            if (!bulkOpen || !action || "run" in action) return null;
            return (
              <>
                <DialogHeader>
                  <DialogTitle>{action.label}</DialogTitle>
                  {action.description ? (
                    <DialogDescription>{action.description}</DialogDescription>
                  ) : null}
                </DialogHeader>
                {action.content(bulkOpen.ids, () => {
                  setBulkOpen(null);
                  void queryClient.invalidateQueries({
                    queryKey: gridKey(source),
                  });
                })}
              </>
            );
          })()}
        </DialogContent>
      </Dialog>

      {showRecent && arranged ? (
        <RecentSection
          source={source}
          can={can}
          translate={translate}
          omitColumns={omittedColumns}
          renderCell={renderCell}
          renderValue={renderValue}
          warnChange={warnChange}
          optionBadge={optionBadge}
          arrangement={ownArrangement}
        />
      ) : null}
    </div>
  );
}

/**
 * The recent list, kept out of the parent's render.
 *
 * `React.memo` around it and nothing else would do: it is a `DataGrid` of its own with its
 * own query, and without this every keystroke committed above redrew it too — the one list
 * on the page that had no reason to change.
 */
const RecentSection = React.memo(function RecentSection({
  source,
  can,
  translate,
  omitColumns,
  renderCell,
  renderValue,
  warnChange,
  optionBadge,
  arrangement,
}: {
  source: GridSource;
  can: { manage: boolean; record: boolean; administer: boolean };
  translate?: (message: string) => string;
  omitColumns?: string[];
  renderCell?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => React.ReactNode | undefined;
  renderValue?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => React.ReactNode | undefined;
  warnChange?: ChangeWarning;
  /** Drawn beside each choice of a reference column, for one row — see `OptionBadge`. */
  optionBadge?: OptionBadge;
  arrangement: { order: string[]; hidden: string[] };
}) {
  const [open, setOpen] = useRecentOpen();
  const heading = (
    <button
      type="button"
      aria-expanded={open}
      onClick={() => setOpen(!open)}
      className="flex cursor-pointer items-center gap-1.5 text-left hover:text-foreground/80"
    >
      <ChevronRightIcon className={cn("size-4 shrink-0 transition-transform", open && "rotate-90")} aria-hidden />
      <FormattedMessage
        defaultMessage="Recently modified"
        description="Heading of the grid section listing the newest changes"
      />
    </button>
  );
  // **Closed until asked for, and nothing fetched until then.** It was always open under every
  // grid, a second request on every page for a list most visits never looked at. Whether it is
  // open is remembered on the device, so somebody who does use it keeps it.
  // `mb-20`: room after it, so the last thing on the page is not flush with the footer.
  if (!open) return <div className="mt-6 mb-20 border-t pt-4 font-semibold">{heading}</div>;
  return (
    <div className="mt-6 mb-20 border-t pt-4">
      <DataGrid
        source={source}
        can={can}
        mode="recent"
        showRecent={false}
        // The grid above owns the address; this one is a glance under it, and nobody sends
        // a link to it.
        syncToUrl={false}
        selectable={false}
        canAdd={false}
        translate={translate}
        // The same columns as the grid above, in its order, as the reader changes them.
        omitColumns={omitColumns}
        renderCell={renderCell}
        renderValue={renderValue}
        warnChange={warnChange}
        optionBadge={optionBadge}
        arrangement={arrangement}
        title={heading}
      />
    </div>
  );
});

const RECENT_OPEN_KEY = "steel.recentOpen";

/** Whether the "Recently modified" lists are open, on this device, for every grid at once. */
function useRecentOpen(): [boolean, (open: boolean) => void] {
  const [open, setOpenState] = React.useState(() => {
    try {
      return window.localStorage?.getItem(RECENT_OPEN_KEY) === "1";
    } catch {
      return false;
    }
  });
  const setOpen = (next: boolean) => {
    setOpenState(next);
    try {
      window.localStorage?.setItem(RECENT_OPEN_KEY, next ? "1" : "0");
    } catch {
      // Private browsing: open for this visit only.
    }
  };
  return [open, setOpen];
}

/** A row's group key, as the server builds it: the fields' values joined by U+001F. */
function groupKeyOf(row: Record<string, unknown>, fields: string[]): string {
  return fields.map((field) => String(row[field] ?? "")).join("\u001f");
}

/** Ids to names, where an id that is not there — and is not empty — was removed. */
class LabelsWithGone extends Map<string, string> {
  constructor(
    held: Map<string, string>,
    private readonly gone: string,
    /** What a document with an empty label is called; its id when the column does not say. */
    private readonly unnamed?: string,
  ) {
    super(held);
  }

  override get(id: string): string | undefined {
    const label = super.get(id);
    if (label === "") return this.unnamed ?? id;
    return label ?? (id ? this.gone : undefined);
  }
}
