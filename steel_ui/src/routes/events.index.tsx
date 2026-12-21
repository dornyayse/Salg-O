import { useStateFrom } from "@/lib/useStateFrom";
import { useNow } from "@/lib/now";
import { EventListSettings } from "@/components/EventListSettings";
import { deleteEventText } from "@/lib/deleteEventText";
import { RefreshControls } from "@/components/RefreshControls";
import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import {
  ChevronDownIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  ChevronUpIcon,
  CopyIcon,
  CopyPlusIcon,
  EllipsisVerticalIcon,
  SearchIcon,
  Trash2Icon,
  UploadIcon,
  XIcon,
  CalendarCheckIcon,
} from "lucide-react";
import { useSnackbar } from "notistack";
import { Fragment, useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { FormattedMessage, useIntl } from "react-intl";

import {
  canAdminister,
  canManage,
  type EventsSort,
  type EventSummary,
  eventsQueryParams,
  fetchEventsPage,
  useDeleteEventWhereItLives,
  useDuplicateEvent,
  useEventsInPeriod,
  useJoinEvent,
} from "@/api/events";
import { type EventWhere, useMachineEvents } from "@/api/machineEvents";
import { can } from "@/lib/environment";
import { type EventState, eventState, isoToday } from "@/lib/eventState";
import { recentEvents } from "@/lib/recentEvents";
import { useOrgs, usePublicOrgs } from "@/api/orgs";
import { Boundary } from "@/components/Boundary";
import { useConfirm } from "@/components/Confirm";
import { requestErrorText } from "@/components/RequestError";
import { CreateEventButton } from "@/components/CreateEventButton";
import { EventDialog } from "@/components/EventDialog";
import { useImportBackup } from "@/components/ImportEventButton";
import {
  DemoBadge,
  LocalOnlyBadge,
  VisibilityIcon,
  WhereBadge,
} from "@/components/EventRoles";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableGroupRow,
  DataTableRow,
  DataTableRowLink,
  ROW_ACTION,
  ROW_LINK,
} from "@/components/DataTable";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/menu";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { DatePicker } from "@/components/DatePicker";
import { type Period, isoDay, monthRange, monthsBetween, periodOf, stepMonth, weekOf } from "@/lib/eventPeriod";
import { useEventWindowOpener } from "@/lib/eventWindows";
import { eventHandle, eventParams } from "@/lib/eventLinks";
import { useAuthUser } from "@/auth/useAuth";
import { DelayedFallback } from "@/components/DelayedFallback";
import { usePageTitle } from "@/lib/windowTitle";
import { usePreferences, usePreferencesSettled } from "@/api/preferences";

/** What the list can be narrowed by, and where somebody is in it. */
interface EventsSearch {
  q?: string;
  /** A year, and optionally a month of it; neither means the weeks around today. */
  year?: number;
  /** 1–12, only alongside `year`. */
  month?: number;
  /** The first and last day to show, `YYYY-MM-DD`; either alone leaves the other end open. */
  from?: string;
  to?: string;
  /**
   * The race shown in a dialog over the list. Never what the address bar shows: a row's link
   * masks it as the race's own page (`/events/{handle}/info`), so a reload — which loads the
   * address shown — opens that page on its own, without the list behind it.
   */
  open?: string;
}

export const Route = createFileRoute("/events/")({
  head: () => ({ meta: [{ title: "Events · steel" }] }),
  /**
   * The whole state of the list lives in the address.
   *
   * So a filtered list is a link — "the races we ran in March" is something to send to
   * somebody — it survives a reload, and the back button steps out of a search rather than
   * off the page. Every value is bounded here rather than trusted: these come off a URL,
   * which is the one place text arrives from outside.
   */
  validateSearch: (search: Record<string, unknown>): EventsSearch => {
    const out: EventsSearch = {};
    const text = (value: unknown) =>
      typeof value === "string" && value.length > 0 && value.length <= 100 ? value : undefined;
    out.q = text(search.q);
    const year = Number(search.year);
    if (Number.isInteger(year) && year >= 2000 && year <= 2100) {
      out.year = year;
      const month = Number(search.month);
      if (Number.isInteger(month) && month >= 1 && month <= 12) out.month = month;
    }
    out.from = isoDay(search.from);
    out.to = isoDay(search.to);
    out.open = text(search.open);
    return out;
  },
  component: EventsIndexPage,
});

function EventsIndexPage() {
  const opened = Route.useSearch().open;
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Events",
      description: "Browser tab title of the events list",
    }),
  ]);
  return (
    // A measure of its own inside the page's margins: two columns — the day, the race with its
    // club under it — read badly stretched across a wide screen. Inside rather than on
    // `page-width`, whose max-width is plain CSS and outranks a utility.
    <div className="page-width py-6">
      <div className="mx-auto max-w-6xl">
        {/* No heading: the bar names the page, and the list starts at the top. The page still
            has its name for the window and for assistive technology. */}
        <h1 className="sr-only">
          <FormattedMessage defaultMessage="Events" description="Events page heading" />
        </h1>
        <Boundary fallback={null}>
          <MyEvents />
        </Boundary>
        <Boundary>
          <ListForWhoever />
        </Boundary>
        <EventDialog open={opened} />
      </div>
    </div>
  );
}

/** A race's state as the mark a row carries, in the reader's language. */
function StateMark({ state }: { state: EventState }) {
  const tone: Record<EventState, string> = {
    today: "border-transparent bg-emerald-600/15 text-emerald-800 dark:text-emerald-300",
    announced: "border-transparent bg-sky-500/10 text-sky-700 dark:text-sky-300",
    preparing: "border-transparent bg-amber-500/15 text-amber-800 dark:text-amber-300",
    over: "border-transparent bg-muted text-muted-foreground",
    undated: "border-dashed text-muted-foreground",
  };
  return (
    <Badge variant="outline" className={tone[state]}>
      {state === "today" ? (
        <FormattedMessage defaultMessage="On today" description="Events list, a race's state: it is run today" />
      ) : state === "announced" ? (
        <FormattedMessage defaultMessage="Announced" description="Events list, a race's state: published and still to come" />
      ) : state === "preparing" ? (
        <FormattedMessage defaultMessage="In preparation" description="Events list, a race's state: still to come and not published yet" />
      ) : state === "over" ? (
        <FormattedMessage defaultMessage="Over" description="Events list, a race's state: its last day has passed" />
      ) : (
        <FormattedMessage defaultMessage="No date" description="Events list, a race's state: no day set yet" />
      )}
    </Badge>
  );
}

/**
 * **The reader's own races, above the calendar** — the calendar is every published race, read
 * by its dates, and an organiser opening this page is looking for theirs: the one on today or
 * next, the ones they opened lately on this device (`lib/recentEvents`), then the rest that
 * are theirs or their organisations' (`involved`), the past folded away.
 *
 * **In the app this is the start page**, and it is also where the machine's own copies are:
 * every race held here is listed whoever's it is — one kept on this machine only has no other
 * list to be in, and a race with no date is in no month of the calendar. Each row says where
 * it lives; with the cloud switched off or not answering, the machine's are what there is,
 * and the page says so.
 */
function MyEvents() {
  const { user, loading } = useAuthUser();
  if (loading) return null;
  // Organisations' names need an account to ask with; a machine with nobody signed in still
  // lists its own races, unnamed.
  return user ? <MyEventsNamed /> : <MyEventsList names={NO_NAMES} />;
}

function MyEventsNamed() {
  const orgs = useOrgs();
  const publicOrgs = usePublicOrgs();
  const names = useMemo(
    () => new Map<string, string>([...publicOrgs.data.map((o): [string, string] => [o.id, o.name]), ...orgs.data.map((o): [string, string] => [o.id, o.name])]),
    [orgs.data, publicOrgs.data],
  );
  return <MyEventsList names={names} />;
}

function MyEventsList({ names }: { names: Map<string, string> }) {
  const { user, loading } = useAuthUser();
  const inApp = can.seeBothEventLists();
  const signedIn = Boolean(user);
  const now = useNow();
  const today = isoToday(new Date(now));
  const [hereOnly, setHereOnly] = useState(false);
  const [recent] = useState(recentEvents);

  // The app's own server lists what the machine holds; the cloud is asked for the reader's.
  const mine = useQuery({
    queryKey: ["events", "online", "mine", inApp ? "machine" : "involved"],
    enabled: inApp || signedIn,
    staleTime: 30_000,
    queryFn: async () =>
      (await fetchEventsPage("online", eventsQueryParams(inApp ? { all: true } : { all: true, involved: true }))).items,
  });
  const cloudAsked = useMemo(() => ({ all: true, involved: true }), []);
  const machine = useMachineEvents(mine.data ?? NO_EVENTS, inApp && signedIn, cloudAsked);

  if (loading || (!inApp && !signedIn) || mine.isPending) return null;
  const all = (inApp ? machine.events : (mine.data ?? [])).filter((event) => !hereOnly || machine.here.has(event.id));
  if (all.length === 0 && !inApp) return null;

  const first = (event: EventSummary) => event.days?.first ?? event.date ?? "";
  const byDay = (a: EventSummary, b: EventSummary) => first(a).localeCompare(first(b)) || a.name.localeCompare(b.name);
  const stateOf = (event: EventSummary) => eventState(event, today);
  const onToday = all.filter((event) => stateOf(event) === "today").sort(byDay);
  const coming = all.filter((event) => ["announced", "preparing"].includes(stateOf(event))).sort(byDay);
  const undated = all.filter((event) => stateOf(event) === "undated").sort((a, b) => a.name.localeCompare(b.name));
  const past = all.filter((event) => stateOf(event) === "over").sort((a, b) => byDay(b, a));
  // Now and next: everything on today, and the nearest still to come.
  const lead = [...onToday, ...coming.slice(0, 1)];
  const led = new Set(lead.map((event) => event.id));
  const opened = recent
    .map((key) => all.find((event) => event.id === key || event.slug === key))
    .filter((event): event is EventSummary => Boolean(event) && !led.has(event!.id))
    .slice(0, 5);
  const shown = new Set([...led, ...opened.map((event) => event.id)]);
  const rest = [...coming, ...undated].filter((event) => !shown.has(event.id));
  const earlier = past.filter((event) => !shown.has(event.id));

  const rows = (list: EventSummary[]) =>
    list.map((event, i) => (
      <EventRow
        key={event.id}
        event={event}
        orgName={organisationOf(event, names)}
        where={inApp ? machine.where.get(event.id) : undefined}
        fetchFirst={inApp && !machine.here.has(event.id)}
        striped={i % 2 === 1}
        state={<StateMark state={stateOf(event)} />}
      />
    ));
  const part = (title: React.ReactNode, list: EventSummary[]) =>
    list.length === 0 ? null : (
      <section className="grid gap-2">
        <h3 className="px-1 text-xs font-semibold tracking-wider text-primary uppercase">{title}</h3>
        <MonthCard>{rows(list)}</MonthCard>
      </section>
    );
  // The cloud's half is missing: said, so a short list is not read as "that is all there is".
  const cloudMissing = inApp && signedIn && !machine.cloudReachable;

  return (
    <section className="mb-8 grid gap-4" aria-labelledby="my-events">
      <div className="flex flex-wrap items-center gap-2">
        <h2 id="my-events" className="text-lg font-semibold">
          {inApp ? (
            <FormattedMessage defaultMessage="My races, and this machine's" description="Events page, in the app: heading of the reader's own races and the machine's copies" />
          ) : (
            <FormattedMessage defaultMessage="My races" description="Events page: heading of the reader's own races, above the calendar" />
          )}
        </h2>
        {inApp ? (
          <Button type="button" size="sm" variant={hereOnly ? "default" : "outline"} className="ml-auto h-7" aria-pressed={hereOnly} onClick={() => setHereOnly(!hereOnly)}>
            <FormattedMessage defaultMessage="On this machine" description="Events page, in the app: narrows the reader's races to the ones held on this machine" />
          </Button>
        ) : null}
      </div>
      {cloudMissing ? (
        <p className="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
          <FormattedMessage
            defaultMessage="The cloud is not being asked or is not answering, so only the races held on this machine are listed. They open and work as they are."
            description="Events page, in the app: the cloud's races are missing from the list"
          />
        </p>
      ) : null}
      {all.length === 0 ? (
        <p className="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="No race is held on this machine yet. Create one, or open one from the calendar below." description="Events page, in the app: nothing local and nothing of the reader's" />
        </p>
      ) : null}
      {part(<FormattedMessage defaultMessage="Now and next" description="Events page: the reader's race on today and the nearest to come" />, lead)}
      {part(<FormattedMessage defaultMessage="Opened lately" description="Events page: races opened on this device, newest first" />, opened)}
      {part(<FormattedMessage defaultMessage="Coming up" description="Events page: the rest of the reader's races still to come" />, rest)}
      {earlier.length > 0 ? (
        <details className="group">
          <summary className="cursor-pointer px-1 text-xs font-semibold tracking-wider text-muted-foreground uppercase">
            <FormattedMessage defaultMessage="Earlier ({count})" description="Events page: the reader's past races, folded" values={{ count: earlier.length }} />
          </summary>
          <div className="mt-2">
            <MonthCard>{rows(earlier)}</MonthCard>
          </div>
        </details>
      ) : null}
      <h2 className="mt-4 text-lg font-semibold">
        <FormattedMessage defaultMessage="Calendar" description="Events page: heading of the calendar of every published race, under the reader's own" />
      </h2>
    </section>
  );
}

const NO_EVENTS: EventSummary[] = [];

/**
 * The list for whoever is looking. Signed in: their races, with the names of the clubs they and
 * the public can see. Not signed in: the published races — the directory a spectator handed
 * "the results are on Salg-O" comes for — named by their public organisers, with nothing to
 * create.
 */
function ListForWhoever() {
  const auth = useAuthUser();
  if (auth.loading) return <DelayedFallback className="py-16" />;
  if (!auth.user) return <EventList actions={
        <div className="flex items-center gap-1">
          <RefreshControls bare />
          <EventListSettings />
        </div>
      } names={NO_NAMES} publicOnly />;
  return <SignedInList />;
}

const NO_NAMES = new Map<string, string>();

function SignedInList() {
  // The list is asked the way the person set it up the first time, not with the defaults and
  // then again (`api/preferences`, preloaded at sign-in, so this rarely waits).
  const { user } = useAuthUser();
  usePreferencesSettled(user?.uid ?? "");
  // How a grant's id becomes a name. Two sources, because an event is usually organised by a
  // club the person looking at the list is *not* in, and their own memberships alone would
  // leave those rows unattributed. A private club nobody named stays unnamed rather than being
  // disclosed by the row it organises.
  const orgs = useOrgs();
  const publicOrgs = usePublicOrgs();
  const names = useMemo(
    () =>
      new Map<string, string>([
        ...publicOrgs.data.map((org): [string, string] => [org.id, org.name]),
        // Own memberships last, so they win: the same club, and this is the copy whose
        // name the reader recognises.
        ...orgs.data.map((org): [string, string] => [org.id, org.name]),
      ]),
    [orgs.data, publicOrgs.data],
  );
  return <EventList actions={<EventActions />} names={names} />;
}

/**
 * The page's buttons: the usual refresh controls, and creating an event as a split button whose arrow offers
 * importing a backup — the rarer way to the same place, one press further away.
 */
function EventActions() {
  const backup = useImportBackup();
  return (
    <div className="grid justify-items-end gap-1">
      <div className="flex flex-wrap items-center gap-2">
        {/* The refresh button alone: a list of races needs no countdown or interval. */}
        <RefreshControls bare />
        <EventListSettings />
        <BinLink />
        <CreateEventButton
          menu={
            <DropdownMenuItem disabled={backup.pending} onSelect={backup.choose}>
              <UploadIcon className="size-4" aria-hidden />
              <FormattedMessage defaultMessage="Import a backup" description="Button opening the file picker to import an event backup" />
            </DropdownMenuItem>
          }
        />
      </div>
      {backup.element}
    </div>
  );
}

/** The bin: deleted races, restorable for ninety days (`events.bin.tsx`). */
function BinLink() {
  const intl = useIntl();
  const label = intl.formatMessage({ defaultMessage: "Bin", description: "Link to the deleted races, restorable for a while" });
  return (
    <Button asChild variant="ghost" size="sm" title={label} aria-label={label}>
      <Link to="/events/bin">
        <Trash2Icon className="size-4" aria-hidden />
        <span className="hidden sm:inline">{label}</span>
      </Link>
    </Button>
  );
}

/**
 * The events as a list of rows rather than expanded cards.
 *
 * Everything that used to be inline here — members, grants, plugins — now has its own
 * page under the event, so this only has to answer "which one, and what am I on it".
 * That is what lets a row stay one line on a desktop and still make sense stacked on a
 * phone.
 *
 * # The narrowing is the server's, and why the app is the exception
 *
 * Searching, filtering, ordering and paging all happen on the server. They used to happen
 * here, over a list of *every* event the caller could see — which meant the deployment
 * fetched, decided access for and serialised every race ever run in order to draw twenty
 * rows. See `steel_event::event_index` for what answers it now.
 *
 * Inside steel_app the list is the union of two servers — this machine's races and the
 * cloud's — and a union is a list neither of them can page: page two of one plus page two
 * of the other is not page two of the two together. So the app asks both for as much as
 * they will give, narrowed and ordered the same way, and pages the merged result here.
 * That is affordable exactly where the general case was not: a machine holds the handful
 * of races joined onto it, and this is one account rather than a deployment.
 *
 * What this costs against the old behaviour: typing in the search box is a round trip now
 * rather than an instant narrowing of what is on screen, which is why the box is debounced
 * below. It is a real trade, made because a filter applied *after* paging narrows one page
 * instead of the list — "March" would mean "the March races among the twenty you happen to
 * be looking at".
 */
function EventList({
  actions,
  names: known,
  publicOnly = false,
}: {
  actions: React.ReactNode;
  /** Organisation id to name, for the line under each race's name. */
  names: Map<string, string>;
  /** Not signed in: the published directory. */
  publicOnly?: boolean;
}) {
  const search = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  const intl = useIntl();
  // A calendar: by the day it is run, earliest first, over a stretch of weeks — see
  // `lib/eventPeriod` for which stretch, and why it is shaped the way it is.
  const sort: EventsSort = "date_asc";
  const now = useNow();
  const today = useMemo(() => new Date(now), [now]);
  const period = periodOf(search.year, search.month, today, { from: search.from, to: search.to });
  // The organiser filter is gone (the toolbar keeps the name and the dates); the query still
  // takes a list, and an empty one asks for every organiser.
  const orgIds = useMemo<string[]>(() => [], []);
  const inApp = can.seeBothEventLists();

  // Practice events only for somebody who asked to see them (`api/preferences`): left out by
  // the server, and again below for a machine too old to know the parameter.
  const { preferences } = usePreferences();
  const asked = useMemo(
    () => ({
      q: search.q,
      from: period.from || undefined,
      to: period.to || undefined,
      sort,
      orgs: orgIds,
      ...(preferences.events_show_demo ? {} : { demo: false as const }),
    }),
    [search.q, period.from, period.to, orgIds, preferences.events_show_demo],
  );
  // **The list follows the filters a moment behind.** A new month, page, filter or setting is
  // a new query, and a suspending query that has not answered yet would hand the whole page —
  // the filter panel with it — to the loading state, a blank between two lists. Deferred, the
  // rows on screen stay (dimmed, `stale`) while the next ones are fetched, and the panel never
  // goes anywhere. **Everything the list is asked with goes into `asked`**, or a change to it
  // skips this and blanks the page.
  const narrowing = useDeferredValue(asked);
  const stale = narrowing !== asked;
  const showDemo = narrowing.demo !== false;
  // **Every race in the period, not a page of them** (`all`): this is a calendar, read by
  // its dates, and a stretch of weeks is a list a page can hold. Inside the app this is the
  // *machine's* list — `online` means "whoever served this page", and that is the app
  // itself — and `useMachineEvents` adds the cloud's half, asked the same way.
  const everything = useMemo(() => ({ ...narrowing, all: true }), [narrowing]);
  // The months the period covers, when it has both ends and is not years long — off the
  // period being shown, so a month's heading arrives with its races. Walked one by one: an
  // empty month shows as empty, and the list is fetched a month at a time, so widening the
  // period by one fetches that one (`useEventsInPeriod`).
  const months = useMemo(() => monthsBetween(narrowing.from ?? "", narrowing.to ?? ""), [narrowing.from, narrowing.to]);
  const events = useEventsInPeriod("online", everything, inApp ? null : months, publicOnly);
  const machine = useMachineEvents(events.data.items, inApp && !publicOnly, everything);


  const set = useCallback(
    (changed: Partial<EventsSearch>) => {
      void navigate({
        search: (prev) => ({ ...prev, ...changed }),
        // The list changes in place: a new filter or another month is not a new page to read
        // from the top, and the router scrolls there on every navigation unless told not to.
        resetScroll: false,
        replace: true,
      });
    },
    [navigate],
  );

  // What is in the box, which is not yet what is being asked for.
  //
  // Searching used to narrow a list already on the screen, so every keystroke could apply
  // at once. It is a request now, and one per character would be a queue of round trips
  // whose answers can arrive out of order — so the box keeps up with the typing and the
  // address follows a moment later. Reading `search.q` back on the way in is what makes
  // the back button, a pasted link and "clear filters" still move the box.
  const [typed, setTyped] = useStateFrom(search.q ?? "");
  useEffect(() => {
    const pending = (typed.trim() || undefined) ?? undefined;
    if (pending === search.q) return;
    const timer = setTimeout(() => set({ q: pending }), 250);
    return () => clearTimeout(timer);
  }, [typed, search.q, set]);

  // The names the caller's lists gave, and those the published directory sends with each race.
  const names = useMemo(() => {
    const all = new Map(known);
    for (const event of events.data.items as (EventSummary & { organisers?: { id: string; name: string }[] })[]) {
      for (const org of event.organisers ?? []) if (!all.has(org.id)) all.set(org.id, org.name);
    }
    return all;
  }, [known, events.data.items]);

  // The app's two halves arrive each already ordered, but a merge of two ordered lists is
  // not ordered; on a deployment the server's order is the order.
  const merged = useMemo(() => {
    const shown = showDemo ? machine.events : machine.events.filter((event) => !event.demo);
    if (!inApp) return shown;
    const byDate = (a: EventSummary, b: EventSummary) => {
      // A race with no date sorts last whichever way round, rather than counting as the
      // beginning of time and burying the ones that have one.
      const left = a.date ?? "";
      const right = b.date ?? "";
      if (!left && !right) return 0;
      if (!left) return 1;
      if (!right) return -1;
      return left.localeCompare(right);
    };
    return [...shown].sort(byDate);
  }, [inApp, machine.events, showDemo]);
  const slice = merged;
  const total = merged.length;
  // More matched than the server sends at once (`ALL_LIMIT`): said, so a long open-ended
  // stretch does not look complete when it is not.
  const cut = !inApp && events.data.total > events.data.items.length;

  const filtered =
    Boolean(search.q) ||
    Boolean(search.year) ||
    Boolean(search.from) ||
    Boolean(search.to);
  // "Nothing here at all" and "nothing matches what you typed" are different things to
  // say, and the server no longer sends the unfiltered list to tell them apart — so a
  // narrowed list that came back empty is the second, and an unnarrowed one the first.
  const empty = total === 0;

  const clearable = filtered || period.kind !== "window";
  const toolbar = (
    <FilterToolbar
      actions={actions}
      search={
        <div className="relative min-w-0 flex-1 basis-40 sm:max-w-64">
          <SearchIcon
            className="pointer-events-none absolute top-1/2 left-2 size-4 -translate-y-1/2 text-muted-foreground"
            aria-hidden
          />
          <Input
            value={typed}
            className="h-8 pl-8"
            onChange={(event) => setTyped(event.currentTarget.value)}
            placeholder={intl.formatMessage({
              defaultMessage: "Search by name or organisation",
              description: "Placeholder of the events search box",
            })}
            aria-label={intl.formatMessage({
              defaultMessage: "Search by name or organisation",
              description: "Placeholder of the events search box",
            })}
          />
        </div>
      }
      period={<PeriodBar period={period} onChange={(from, to) => set({ from, to, year: undefined, month: undefined })} />}
      clear={
        clearable ? (
          <Button
            variant="ghost"
            size="icon"
            className="size-8 shrink-0"
            onClick={() => void navigate({ search: {} as EventsSearch, replace: true })}
            aria-label={intl.formatMessage({ defaultMessage: "Clear filters", description: "Removes every events filter" })}
            title={intl.formatMessage({ defaultMessage: "Clear filters", description: "Removes every events filter" })}
          >
            <XIcon aria-hidden />
          </Button>
        ) : null
      }
    />
  );

  // **A month more at either end.** The list is a stretch of calendar, so reading on is
  // widening it: the month before the stretch starts, or after it ends, joins the list —
  // the period's own fields move with it. Only where that end of the period is set.
  const monthBefore = period.from
    ? (() => {
        const d = new Date(`${period.from}T00:00:00`);
        const before = new Date(d.getFullYear(), d.getMonth() - 1, 1);
        return monthRange(before.getFullYear(), before.getMonth() + 1);
      })()
    : null;
  const monthAfter = period.to
    ? (() => {
        const d = new Date(`${period.to}T00:00:00`);
        const next = new Date(d.getFullYear(), d.getMonth() + 1, 1);
        return monthRange(next.getFullYear(), next.getMonth() + 1);
      })()
    : null;
  const monthName = (iso: string) => intl.formatDate(new Date(`${iso}T00:00:00`), { year: "numeric", month: "long" });
  const widen = (range: { from?: string; to?: string }) =>
    set({ from: range.from ?? (period.from || undefined), to: range.to ?? (period.to || undefined), year: undefined, month: undefined });
  // **Rows landing above what is being read push it down**, so the month that was first is
  // held where it was on the screen: its position is noted before the earlier month is asked
  // for, and the page scrolls by however far it moved once that month is in.
  const held = useRef<{ anchor: string; top: number; from: string | undefined } | null>(null);
  const holdInPlace = (anchor: string | undefined) => {
    const row = anchor ? document.querySelector(`[data-anchor="${anchor}"]`) : null;
    held.current = anchor && row ? { anchor, top: row.getBoundingClientRect().top, from: narrowing.from } : null;
  };
  useLayoutEffect(() => {
    const hold = held.current;
    // Once the earlier rows are in: the period's start has moved and the list caught up.
    if (!hold || stale || narrowing.from === hold.from) return;
    const row = document.querySelector(`[data-anchor="${hold.anchor}"]`);
    if (row) window.scrollBy(0, row.getBoundingClientRect().top - hold.top);
    held.current = null;
  });
  // Plain words rather than another framed bar: the list's only frame is its own.
  const loadEarlier = monthBefore ? (
    <Button
      variant="ghost"
      className="w-full text-muted-foreground hover:text-foreground"
      disabled={stale}
      onClick={() => {
        holdInPlace(months?.[0]);
        widen({ from: monthBefore.from });
      }}
    >
      <ChevronUpIcon aria-hidden />
      <FormattedMessage
        defaultMessage="Load {month}"
        description="Events list: adds the month before the period to the list, naming it"
        values={{ month: monthName(monthBefore.from) }}
      />
    </Button>
  ) : null;
  const loadLater = monthAfter ? (
    <Button
      variant="ghost"
      className="w-full text-muted-foreground hover:text-foreground"
      disabled={stale}
      onClick={() => widen({ to: monthAfter.to })}
    >
      <ChevronDownIcon aria-hidden />
      <FormattedMessage
        defaultMessage="Load {month}"
        description="Events list: adds the month after the period to the list, naming it"
        values={{ month: monthName(monthAfter.from) }}
      />
    </Button>
  ) : null;

  // The rows for a run of events: a heavier line where a week starts — how a calendar is
  // read, "this weekend", "the one after" — and, where `headings`, a heading where the month
  // changes (the months are headed by their own rows when the period is walked month by month).
  const rows = (list: EventSummary[], headings: boolean) =>
    list.map((event, i) => {
      const before = list[i - 1]?.date;
      const month = event.date?.slice(0, 7);
      const newMonth = headings && Boolean(month) && month !== before?.slice(0, 7);
      const newWeek = !newMonth && Boolean(event.date && before) && weekOf(event.date!) !== weekOf(before!);
      return (
        <Fragment key={event.id}>
          {newMonth ? (
            <DataTableGroupRow span={2} trailing={RESPONSIVE_COLUMNS}>
              <MonthName day={event.date!} />
            </DataTableGroupRow>
          ) : null}
          <EventRow
            event={event}
            anchor={`event-${event.id}`}
            orgName={organisationOf(event, names)}
            where={machine.where.get(event.id)}
            fetchFirst={inApp && !machine.here.has(event.id)}
            weekStarts={newWeek}
            striped={i % 2 === 1}
          />
        </Fragment>
      );
    });

  return (
    <div className="grid min-w-0 grid-cols-1 content-start gap-4">
      {toolbar}
      {loadEarlier}
      {/* The merged total, not the local list: in the app those are different, and testing
          the wrong one showed "no events yet" over a page that had the cloud's races on it
          — which is the complaint this merge was written to fix, made worse. */}
      {empty && !months && !filtered ? (
        <div className="rounded-lg border border-dashed p-10 text-center">
          <p className="text-sm text-muted-foreground">
            {/* The window around today always narrows, so an empty one is a quiet
                fortnight, not an empty account: say which dates, and where else to look. */}
            <FormattedMessage
              defaultMessage="No events between {from} and {to}. Load another month, or choose other dates."
              description="Empty state of the events list over the default stretch of calendar"
              values={{
                from: intl.formatDate(new Date(`${period.from}T00:00:00`), { month: "short", day: "numeric" }),
                to: intl.formatDate(new Date(`${period.to}T00:00:00`), { month: "short", day: "numeric" }),
              }}
            />
          </p>
        </div>
      ) : empty && !months ? (
        <div className="rounded-lg border border-dashed p-10 text-center">
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="No events match what you are looking for."
              description="Empty state when every event is filtered out"
            />
          </p>
        </div>
      ) : (
        <>
          {/* A card per month, its name above it rather than a band inside it: a month is the
              unit somebody scrolls by. No heading row (a date and a name need no labels), no
              line between the two columns. */}
          <div className={cn("grid gap-6 transition-opacity", stale && "opacity-60")}>
            {months
              ? // Every month of the period, in order — one with no races says so rather than
                // vanishing from the calendar.
                months.map((month) => {
                    const inMonth = slice.filter((event) => event.date?.startsWith(month));
                    // A month the period cuts into: which of its days are shown, and the rest
                    // a small press away at whichever end is missing.
                    const [year, mm] = month.split("-").map(Number);
                    const lastDay = new Date(year, mm, 0).getDate();
                    const startDay = narrowing.from?.startsWith(month) ? Number(narrowing.from.slice(8)) : 1;
                    const endDay = narrowing.to?.startsWith(month) ? Number(narrowing.to.slice(8)) : lastDay;
                    return (
                      <section key={month} data-anchor={month} className="grid gap-2">
                        <h2 className="px-1 text-xs font-semibold tracking-wider text-primary uppercase">
                          <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                            <MonthName day={`${month}-01`} />
                            {startDay > 1 || endDay < lastDay ? (
                              <span className="font-normal tracking-normal text-muted-foreground normal-case">
                                <FormattedMessage
                                  defaultMessage="(only {from}–{to})"
                                  description="Events list: a month heading where the period shows only some of the month's days"
                                  values={{ from: startDay, to: endDay }}
                                />
                              </span>
                            ) : null}
                          </span>
                        </h2>
                        <MonthCard>
                          {startDay > 1 ? (
                            <LoadRestRow
                              up
                              disabled={stale}
                              onClick={() => {
                                // Its earlier days land under the heading, above what is read.
                                holdInPlace(inMonth[0] ? `event-${inMonth[0].id}` : month);
                                widen({ from: `${month}-01` });
                              }}
                            >
                              <FormattedMessage
                                defaultMessage="Load the start of the month ({from}–{to})"
                                description="Events list: loads the days of a partly shown month before the period's start"
                                values={{ from: 1, to: startDay - 1 }}
                              />
                            </LoadRestRow>
                          ) : null}
                          {inMonth.length ? (
                            rows(inMonth, false)
                          ) : (
                            <tr className="border-b">
                              <td colSpan={2} className="px-3 py-3 text-sm text-muted-foreground italic">
                                {/* "Matching" only where something but the dates narrows the list. */}
                                {search.q ? (
                                  <FormattedMessage
                                    defaultMessage="No matching competitions this month."
                                    description="Events list: a month of the period with no race matching the filters"
                                  />
                                ) : (
                                  <FormattedMessage
                                    defaultMessage="No competitions this month."
                                    description="Events list: a month of the period with no races"
                                  />
                                )}
                              </td>
                            </tr>
                          )}
                          {endDay < lastDay ? (
                            <LoadRestRow
                              disabled={stale}
                              onClick={() => widen({ to: `${month}-${String(lastDay).padStart(2, "0")}` })}
                            >
                              <FormattedMessage
                                defaultMessage="Load the end of the month ({from}–{to})"
                                description="Events list: loads the days of a partly shown month after the period's end"
                                values={{ from: endDay + 1, to: lastDay }}
                              />
                            </LoadRestRow>
                          ) : null}
                        </MonthCard>
                      </section>
                    );
                  })
              : <MonthCard>{rows(slice, true)}</MonthCard>}
            {/* Races with no day, or none inside the months walked: after the calendar. */}
            {months && slice.some((event) => !months.some((m) => event.date?.startsWith(m))) ? (
              <MonthCard>{rows(slice.filter((event) => !months.some((m) => event.date?.startsWith(m))), false)}</MonthCard>
            ) : null}
          </div>
          {cut ? (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Showing the first {shown} of {total}. Narrow the period to see the rest."
                description="Events list: an open-ended period matched more races than are sent at once"
                values={{ shown: events.data.items.length, total: events.data.total }}
              />
            </p>
          ) : null}
        </>
      )}
      {loadLater}
    </div>
  );
}

/** One month's races: a soft card, ruled only between races. */
function MonthCard({ children }: { children: React.ReactNode }) {
  return (
    <DataTable className="rounded-xl border-border/70 bg-card shadow-sm [&_td]:border-l-0 [&_[data-row-link]]:font-semibold">
      <colgroup>
        <col className="w-[7rem] sm:w-40" />
        <col />
      </colgroup>
      <DataTableBody>{children}</DataTableBody>
    </DataTable>
  );
}

/**
 * Who puts it on, as names: its organisers (`Event::organisers`), or the clubs holding a
 * grant on a race from before those could be named, joined — "Dornyay SE · Bükki TE".
 *
 * A club the reader cannot name — a private one they are not in — is left out rather than
 * shown as an id: a row of hex answers no question anybody scanning a list has.
 */
function organisationOf(event: EventSummary, names: Map<string, string>): string | undefined {
  const ids = event.organisers?.length ? event.organisers : (event.org_grants ?? []).map((g) => g.org_id);
  const named = [...new Set(ids)].map((id) => names.get(id)).filter((n): n is string => Boolean(n));
  return named.length ? named.join(" · ") : undefined;
}


/**
 * One event in the list, and what the right button offers on it.
 *
 * The menu exists for the two-screen way of running a race: the list is where somebody
 * picks the race, and on the desktop app that pick can be "over there, in its own window"
 * rather than "here, instead of what I am looking at". Left-click is unchanged and is
 * still the answer for everybody else.
 *
 * In a browser the row is returned bare, with no menu wrapped round it. There is nothing
 * to offer there — windows are the desktop app's alone — and taking the right button away
 * from somebody to show them a menu with nothing on it is worse than leaving them the one
 * their browser already gives them.
 */
function EventRow({
  event,
  orgName,
  where,
  fetchFirst = false,
  weekStarts = false,
  striped = false,
  anchor,
  state,
}: {
  event: EventSummary;
  orgName?: string;
  where?: EventWhere;
  /** Where the race is in its life, as a word before its other marks ("my races" only). */
  state?: React.ReactNode;
  /** The first race of a new week, which gets a heavier line above it. */
  weekStarts?: boolean;
  /** Every other race of a month, faintly tinted, so the eye keeps its row across the page. */
  striped?: boolean;
  /** Found by this (`data-anchor`), to hold it in place while rows land above it. */
  anchor?: string;
  /**
   * This race is in the cloud and not on this machine yet, so opening it means fetching it
   * first. Every event screen reads the server that served the page, and without this the
   * row led to a 404 on a race the list had just shown.
   */
  fetchFirst?: boolean;
}) {
  const intl = useIntl();
  const { enqueueSnackbar } = useSnackbar();
  const { available, open } = useEventWindowOpener();
  const navigate = useNavigate();
  const join = useJoinEvent();
  const confirm = useConfirm();
  const remove = useDeleteEventWhereItLives();
  const duplicate = useDuplicateEvent();

  // Fetched on the way in rather than behind a button of its own. Clicking a race in the
  // app means "work on this one here", and a list that showed it and then refused to open
  // it would be answering a question nobody asked. `join` copies the event document and
  // nothing else — it does not claim the race, which is a separate decision with its own
  // button on the event's own page.
  //
  // The slug and the id stay in the title attribute: they answer a question nobody has
  // while scanning, and are one hover away for quoting an id in a bug report.
  const title = `${event.slug}\n${event.id}`;
  const way = fetchFirst ? (
    <button
      type="button"
      data-row-link=""
      title={title}
      className={cn(ROW_LINK, "block max-w-full cursor-pointer truncate text-left")}
      disabled={join.isPending}
      onClick={() => {
        join.mutate(event.id, {
          onSuccess: () => void navigate({ to: "/events/$eventId", params: eventParams(event) }),
          onError: () =>
            enqueueSnackbar(
              intl.formatMessage({
                defaultMessage:
                  "That race is not open to this account on this machine. It is in the cloud, where you can reach it in a browser.",
                description: "A cloud event could not be opened on the machine",
              }),
              { variant: "warning" },
            ),
        });
      }}
    >
      {event.name}
    </button>
  ) : (
    // Its own page, where the way into the organiser view waits for anybody holding a role —
    // in a dialog over the list, while the address bar shows the page's own address (`mask`):
    // closing it is the list exactly as it was, and a reload opens the page on its own.
    <DataTableRowLink
      to="/events"
      search={(prev) => ({ ...prev, open: eventHandle(event) })}
      // `unmaskOnReload`: a reload is the shown address, the page on its own — the router would
      // otherwise put the list and its dialog back.
      mask={{ to: "/events/$eventId/info", params: eventParams(event), unmaskOnReload: true }}
      resetScroll={false}
      title={title}
    >
      {event.name}
    </DataTableRowLink>
  );

  const cells = (
    <EventCells
      event={event}
      orgName={orgName}
      where={where}
      way={way}
      state={state}
    />
  );

  // Deleting is offered on a **demo** race only, and only to somebody who could already
  // delete it from its settings page. Demo events are the ones that pile up — every trial
  // of a format leaves one — and they are the ones where "are you sure" is a formality
  // rather than a real question. A real race is deleted from inside itself, where the
  // screen has room to say what goes with it.
  const canDelete = event.demo && canAdminister(event.role);
  // A copy to practise on, for whoever could take the race's file — the same thing, read
  // straight back in as a demo of their own.
  const canDuplicate = canManage(event.role);

  // Nothing to offer, so no menu: taking the right button away from somebody to show them
  // an empty menu is worse than leaving them the one their browser already gives them.
  // This used to test `available` alone, which was the same thing back when opening a
  // window was the only item.
  const rowClass = cn(weekStarts && "[&>td]:border-t-2 [&>td]:border-t-border", striped && "bg-foreground/[0.03] dark:bg-foreground/[0.05]");
  if (!available && !canDelete && !canDuplicate)
    return (
      <DataTableRow className={rowClass} data-anchor={anchor}>
        {cells}
      </DataTableRow>
    );

  const openInWindow = async () => {
    // The slug, so the second window's address bar reads like the first's.
    const refused = await open(eventHandle(event));
    // The list has nowhere to put a line of explanation next to the row that was
    // clicked, and a menu that closes on a refusal with nothing said reads as a menu
    // that did the thing.
    if (refused) enqueueSnackbar(refused, { variant: "warning" });
  };

  const duplicateEvent = () => {
    const name = intl.formatMessage(
      { defaultMessage: "{name} (demo)", description: "Name given to a demo copy of an event" },
      { name: event.name },
    );
    duplicate.mutate(
      { id: event.id, name, machineOnly: where === "local" },
      {
        onSuccess: (copy) => {
          enqueueSnackbar(
            intl.formatMessage(
              {
                defaultMessage: "Made \u201C{name}\u201D, a demo copy you can practise on.",
                description: "Snackbar after duplicating an event as a demo",
              },
              { name: copy.name },
            ),
            { variant: "success" },
          );
          void navigate({ to: "/events/$eventId", params: eventParams(copy) });
        },
        onError: (error) =>
          enqueueSnackbar(requestErrorText(error, intl) ?? "", { variant: "error" }),
      },
    );
  };

  const deleteEvent = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Delete \u201C{name}\u201D?",
          description: "Title of the delete-event confirmation",
        },
        { name: event.name },
      ),
      description: deleteEventText(intl, event.demo),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Delete",
        description: "Button deleting an event",
      }),
      destructive: true,
    });
    if (!ok) return;
    remove.mutate(
      { id: event.id, machineOnly: where === "local" },
      {
        // The list is the whole of the interface here — there is no page left behind to
        // put an error on — so both outcomes are said in a snackbar. A failure especially:
        // the row simply staying put is exactly what a slow refresh looks like.
        onError: (error) =>
          enqueueSnackbar(requestErrorText(error, intl) ?? "", { variant: "error" }),
      },
    );
  };

  // One list, two ways in: the right button, and the ⋯ beside the name for a touch screen
  // or anybody who never thinks to right-click.
  const items: RowMenuItem[] = [];
  if (available)
    items.push({
      key: "window",
      icon: <CopyPlusIcon className="size-4" aria-hidden />,
      label: (
        <FormattedMessage
          defaultMessage="Open in a new window"
          description="Right-click action on an event in the list"
        />
      ),
      run: () => void openInWindow(),
    });
  if (canDuplicate)
    items.push({
      key: "duplicate",
      icon: <CopyIcon className="size-4" aria-hidden />,
      label: (
        <FormattedMessage
          id="events.duplicate-as-demo"
          defaultMessage="Duplicate as a demo event"
          description="Right-click action copying an event into a new demo event"
        />
      ),
      disabled: duplicate.isPending,
      run: () => duplicateEvent(),
    });
  if (canDelete)
    items.push({
      key: "delete",
      icon: <Trash2Icon className="size-4" aria-hidden />,
      // An explicit id, for the reason the count on the results directory has one: the
      // extractor and the bundler hash this source differently and `check:message-ids`
      // catches the result — a menu item that reads `sC4dwI`. Both tools take a given id
      // verbatim.
      label: (
        <FormattedMessage
          id="events.delete-demo"
          defaultMessage="Delete demo event"
          description="Right-click action deleting a demo event from the list"
        />
      ),
      destructive: true,
      run: () => void deleteEvent(),
    });

  const menuButton = (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className={cn(
            ROW_ACTION,
            "grid size-7 shrink-0 cursor-pointer place-items-center rounded text-muted-foreground hover:bg-accent/40 hover:text-foreground",
          )}
          aria-label={intl.formatMessage({
            defaultMessage: "More actions",
            description: "Events list: the ⋯ button opening an event's menu",
          })}
          title={intl.formatMessage({
            defaultMessage: "More actions",
            description: "Events list: the ⋯ button opening an event's menu",
          })}
        >
          <EllipsisVerticalIcon className="size-4" aria-hidden />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {items.map((item) => (
          <DropdownMenuItem
            key={item.key}
            destructive={item.destructive}
            disabled={item.disabled}
            onSelect={item.run}
          >
            {item.icon}
            {item.label}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <DataTableRow className={rowClass} data-anchor={anchor}>
          <EventCells
            event={event}
            orgName={orgName}
            where={where}
            way={way}
            menu={menuButton}
            state={state}
          />
        </DataTableRow>
      </ContextMenuTrigger>
      <ContextMenuContent>
        {items.map((item) => (
          <ContextMenuItem
            key={item.key}
            destructive={item.destructive}
            disabled={item.disabled}
            onSelect={item.run}
          >
            {item.icon}
            {item.label}
          </ContextMenuItem>
        ))}
      </ContextMenuContent>
    </ContextMenu>
  );
}

/** One thing to do with a race in the list, offered on both of its menus. */
interface RowMenuItem {
  key: string;
  icon: React.ReactNode;
  label: React.ReactNode;
  run: () => void;
  destructive?: boolean;
  disabled?: boolean;
}

/**
 * The cells of a row. The row and its menu are its caller's, above.
 *
 * Organising a race, and whether it is a demo, private, or on this machine only, are said
 * in words beside the name rather than in a column of their own: read with the name they
 * qualify, not against whichever row the eye happened to be on.
 */
function EventCells({
  event,
  orgName,
  where,
  way,
  menu,
  state,
}: {
  event: EventSummary;
  orgName?: string;
  where?: EventWhere;
  state?: React.ReactNode;
  /** The name, as the row's way in. */
  way: React.ReactNode;
  /** The row's ⋯ menu, at the end of the name cell — the right button's menu, for a finger. */
  menu?: React.ReactNode;
}) {
  const badges = (
    <>
      {state}
      {/* Soft rather than solid: on nearly every row of an organiser's list, a loud label is
          the loudest thing on the page and says the least. */}
      {canManage(event.role) ? (
        <Badge variant="secondary" className="border-transparent bg-sky-500/10 text-sky-700 dark:text-sky-300">
          <FormattedMessage
            defaultMessage="Organiser"
            description="Marks an event the reader may run, beside its name"
          />
        </Badge>
      ) : null}
      <DemoBadge demo={event.demo} className="border-transparent bg-demo/10 text-demo dark:text-violet-300" />
      {event.visibility === "private" ? <VisibilityIcon visibility="private" /> : null}
      <WhereBadge where={where} localOnly={event.local_only} />
      <LocalOnlyBadge localOnly={event.local_only} />
    </>
  );
  const hasBadges =
    Boolean(state) ||
    canManage(event.role) || event.demo || event.visibility === "private" || Boolean(where) || Boolean(event.local_only);
  return (
    <>
      {/* The day it is run, first: it is what a race is looked up by, and what the list
          is ordered by. When a format records no date there is nothing honest to put
          here, so nothing is. */}
      <DataTableCell className="whitespace-nowrap tabular-nums text-muted-foreground max-sm:px-1.5">
        <span className="flex items-center gap-1.5 max-sm:gap-0.5">
          {event.date ? <DayTile day={event.date} /> : null}
        </span>
      </DataTableCell>
      <DataTableCell>
        <div className="flex min-w-0 items-start gap-2">
          <div className="grid min-w-0 flex-1 gap-0.5">
            {/* The name wraps rather than being cut: on a phone it is the whole row. */}
            <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 [&_[data-row-link]]:whitespace-normal [&_[data-row-link]]:break-words">
              <div className="min-w-0">{way}</div>
              <div className="hidden flex-wrap items-center gap-1 sm:flex">{badges}</div>
            </div>
            {/* Who runs it, under its name — and on a phone the badges beside it. */}
            {orgName || hasBadges ? (
              <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
                {orgName ? <span className="min-w-0 truncate">{orgName}</span> : null}
                <span className="flex flex-wrap items-center gap-1 sm:hidden">{badges}</span>
              </div>
            ) : null}
          </div>
          {menu ? <div className="shrink-0">{menu}</div> : null}
        </div>
      </DataTableCell>
    </>
  );
}

/**
 * The columns a narrow screen drops, as the classes that drop them — none since the
 * organisation moved under the name. A row that spans the others ends with these as empty
 * cells; see `DataTableGroupRow`.
 */
const RESPONSIVE_COLUMNS: string[] = [];

/**
 * A race's whole date — "2026. dec. 2." over "szerda"; on a phone "2026. 12. 02." — on a
 * tint that says where it stands: green ahead, solid green today, grey once it has been.
 * Whole, because a day of the month alone reads as any month's once the list is scrolled.
 */
function DayTile({ day }: { day: string }) {
  const intl = useIntl();
  const now = useNow();
  const parsed = new Date(`${day}T00:00:00`);
  if (Number.isNaN(parsed.getTime())) return <>{day}</>;
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  const when = parsed.getTime() === today.getTime() ? "today" : parsed < today ? "past" : "ahead";
  return (
    <time
      dateTime={day}
      title={intl.formatDate(parsed, { dateStyle: "full" })}
      className={cn(
        "grid min-w-0 flex-1 rounded-md px-2 py-1 leading-tight tabular-nums",
        when === "today" && "bg-primary text-primary-foreground",
        when === "ahead" && "bg-primary/10 text-primary",
        when === "past" && "bg-foreground/[0.06] text-muted-foreground",
      )}
    >
      <span className="text-xs font-semibold sm:hidden">
        {intl.formatDate(parsed, { year: "numeric", month: "2-digit", day: "2-digit" })}
      </span>
      <span className="hidden text-sm font-semibold sm:inline">{intl.formatDate(parsed, { dateStyle: "medium" })}</span>
      <span className="text-[11px] sm:text-xs">
        {when === "today" ? (
          <FormattedMessage defaultMessage="today" description="Events list: under a race's date when it is run today" />
        ) : (
          intl.formatDate(parsed, { weekday: "long" })
        )}
      </span>
    </time>
  );
}

/** "2026. szeptember", for the heading above a month's races. */
function MonthName({ day }: { day: string }) {
  const intl = useIntl();
  const parsed = new Date(`${day.slice(0, 7)}-01T00:00:00`);
  return <>{intl.formatDate(parsed, { year: "numeric", month: "long" })}</>;
}

/**
 * Which stretch of the calendar is showing, and the way to another: the month before, this
 * month, the month after — the federation list's three buttons — and a year and month to
 * jump to. With nothing chosen it says the dates of the window around today.
 */
/** A row inside a partly shown month offering the rest of it — the same at either end. */
function LoadRestRow({
  up = false,
  disabled,
  onClick,
  children,
}: {
  up?: boolean;
  disabled: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <tr className="border-b">
      <td colSpan={2} className="px-3 py-1.5">
        <Button variant="ghost" size="sm" className="h-6 px-2 text-xs" disabled={disabled} onClick={onClick}>
          {up ? <ChevronUpIcon aria-hidden /> : <ChevronDownIcon aria-hidden />}
          {children}
        </Button>
      </td>
    </tr>
  );
}

/**
 * The filters, on a toolbar floating under the app bar while the list scrolls under it: the
 * name, the dates, a way to clear both — and the page's own buttons at its end, so the top of
 * the page is one strip rather than a sidebar and a header. Wraps onto a second line on a phone.
 */
function FilterToolbar({
  search,
  period,
  clear,
  actions,
}: {
  search: React.ReactNode;
  period: React.ReactNode;
  clear: React.ReactNode;
  actions: React.ReactNode;
}) {
  return (
    <>
      {/* A phone's toolbar has no room for the buttons: they sit above it, and scroll away. */}
      <div className="flex justify-end sm:hidden">{actions}</div>
      <div className="sticky top-[calc(var(--bar-offset)+0.5rem)] z-20 flex flex-wrap items-center gap-2 rounded-xl border bg-card/90 p-2 shadow-md backdrop-blur supports-[backdrop-filter]:bg-card/75">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
          {search}
          {clear}
          {period}
        </div>
        <div className="ml-auto hidden shrink-0 items-center gap-2 sm:flex">{actions}</div>
      </div>
    </>
  );
}

function PeriodBar({
  period,
  onChange,
}: {
  period: Period;
  /** A range — either end `undefined` for open — or both `undefined` for the weeks around today. */
  onChange: (from: string | undefined, to: string | undefined) => void;
}) {
  const intl = useIntl();
  const now = new Date(useNow());
  const thisYear = now.getFullYear();
  const thisMonth = monthRange(thisYear, now.getMonth() + 1);
  const go = (by: -1 | 1) => {
    const next = stepMonth(period, by);
    const range = monthRange(next.year, next.month);
    onChange(range.from, range.to);
  };
  const isThisMonth = period.from === thisMonth.from && period.to === thisMonth.to;
  const day = (iso: string) =>
    intl.formatDate(new Date(`${iso}T00:00:00`), { month: "short", day: "numeric" });
  // The fields show the stretch in force, the window's too, so changing one end of it keeps
  // the other rather than dropping back to an open range.
  const from = period.from;
  const to = period.to;
  const windowTitle = intl.formatMessage(
    {
      defaultMessage: "This month and next: {from} – {to}",
      description: "Events: the default stretch of calendar, with its dates",
    },
    { from: day(period.from), to: day(period.to) },
  );

  return (
    // One compact row: the month before, the two days, the month after, and this month. The
    // default stretch (this month and next) is what clearing the filters goes back to.
    <div
      className="flex w-full min-w-0 items-center gap-1 max-sm:gap-0.5 sm:w-auto"
      title={period.kind === "window" ? windowTitle : undefined}
    >
      <Button
        variant="ghost"
        size="icon"
        className="size-8 shrink-0 max-sm:size-7"
        onClick={() => go(-1)}
        aria-label={intl.formatMessage({ defaultMessage: "Previous month", description: "Events: show the month before" })}
        title={intl.formatMessage({ defaultMessage: "Previous month", description: "Events: show the month before" })}
      >
        <ChevronLeftIcon aria-hidden />
      </Button>
      {/* Steel's own picker (`DatePicker`): the browser's set the value as somebody only paged
          to another month. */}
      <DatePicker
        id="events-from"
        compact
        className="h-8 min-w-0 flex-1 shrink justify-center text-foreground max-sm:px-1 sm:w-auto sm:flex-none sm:justify-start"
        value={from}
        max={to || undefined}
        onChange={(day) => onChange(day, isoDay(to))}
        placeholder={intl.formatMessage({ defaultMessage: "From", description: "Events filter: the first day of the period" })}
      />
      <span className="text-muted-foreground" aria-hidden>
        –
      </span>
      <DatePicker
        id="events-to"
        compact
        className="h-8 min-w-0 flex-1 shrink justify-center text-foreground max-sm:px-1 sm:w-auto sm:flex-none sm:justify-start"
        value={to}
        min={from || undefined}
        onChange={(day) => onChange(isoDay(from), day)}
        placeholder={intl.formatMessage({ defaultMessage: "To", description: "Events filter: the last day of the period" })}
      />
      <Button
        variant="ghost"
        size="icon"
        className="size-8 shrink-0 max-sm:size-7"
        onClick={() => go(1)}
        aria-label={intl.formatMessage({ defaultMessage: "Next month", description: "Events: show the month after" })}
        title={intl.formatMessage({ defaultMessage: "Next month", description: "Events: show the month after" })}
      >
        <ChevronRightIcon aria-hidden />
      </Button>
      <Button
        variant={isThisMonth ? "secondary" : "ghost"}
        size="sm"
        className="h-8 shrink-0 px-2 max-sm:w-7 max-sm:px-0"
        onClick={() => onChange(thisMonth.from, thisMonth.to)}
        aria-label={intl.formatMessage({ defaultMessage: "This month", description: "Events: show the current month" })}
        title={intl.formatMessage({ defaultMessage: "This month", description: "Events: show the current month" })}
      >
        {/* A calendar's "today" on a phone, the words where there is room. */}
        <CalendarCheckIcon className="sm:hidden" aria-hidden />
        <span className="hidden sm:inline">
          <FormattedMessage defaultMessage="This month" description="Events: show the current month" />
        </span>
      </Button>
    </div>
  );
}
