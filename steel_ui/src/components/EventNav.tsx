import { Link, useMatchRoute } from "@tanstack/react-router";
import {
  ChartColumnIcon,
  ChevronDownIcon,
  DatabaseIcon,
  DotIcon,
  HistoryIcon,
  NewspaperIcon,
  ShieldIcon,
  type LucideIcon,
} from "lucide-react";
import { Fragment, type ReactNode, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { canManage, canRecord, type EventSummary } from "@/api/events";
import { type StageSpec, useEventPlugins, useStageCount } from "@/api/plugins";
import { useReadoutCount } from "@/api/readouts";
import { SportidentMark } from "@/components/PlatformLogos";
import { useStationLight } from "@/components/StationPill";
import { useFormatTranslators } from "@/formats/catalog";
import { nativeFormat } from "@/formats";
import { can } from "@/lib/environment";
import { eventParams } from "@/lib/eventLinks";

/**
 * The rail: the stages of running this event, then the event's own administration.
 *
 * The stages come first and are listed individually rather than folded behind one link,
 * because they are the reason the event exists. Before this, reaching the entry list
 * meant Overview → Functionality → the plugin → a tab inside it, which put the day's
 * actual work three clicks below renaming the event.
 *
 * One markup for both shapes: a horizontal strip that scrolls sideways on a phone, and
 * the same lists stacked into a sticky rail from `lg` up. Two renderings would be two
 * things to keep in step, and the desktop rail is the one that gets used.
 */
export function EventNav({
  event,
  layout = "rail",
}: {
  event: EventSummary;
  /** `rail` is the desktop sidebar; `list` is the same links stacked in a sheet. */
  layout?: "rail" | "list";
}) {
  const intl = useIntl();
  const { data: enabled } = useEventPlugins(event.id);
  // A plugin's display name and its stage labels are its own strings, so they are
  // translated against its catalogue rather than the app's.
  const t = useFormatTranslators();
  const manage = canManage(event.role);
  const params = eventParams(event);
  // The dot below says reads are arriving, so it needs a station listening — the same answer
  // the bar's pill gives — and not only a round chosen for them.
  const { connected: listening } = useStationLight(event.id, Boolean(event.demo));

  // The plugin that runs this event, as opposed to any that merely accompany it. Its
  // stages are the event's own workflow; another plugin's screens are a side room.
  const format = event.schema
    ? enabled.find((plugin) => plugin.id === event.schema?.plugin_id)
    : undefined;
  // A stage the format put at a host address (`stageRoutes`) is linked, and lit, there; two at
  // one address are one line.
  const moved = nativeFormat(format?.id)?.stageRoutes ?? {};
  const all = format?.manifest.stages ?? [];
  const stages = all.filter((stage, i) => !moved[stage.id] || all.findIndex((one) => moved[one.id] === moved[stage.id]) === i);
  const icons = nativeFormat(format?.id)?.stageIcons ?? {};
  const [collapsed, toggle] = useCollapsedGroups();
  const matchRoute = useMatchRoute();

  // Only called with a format: there are no stages without one.
  const formatId = format?.id ?? "";
  const stageLink = (stage: StageSpec) => (
      <Link
      key={stage.id}
      {...(moved[stage.id]
        // Exactly there: the host's own pages are under the same address.
        ? { to: moved[stage.id], params, activeOptions: { exact: true } }
        : { to: "/events/$eventId/stage/$stageId" as const, params: { ...eventParams(event), stageId: stage.id } })}
      className={navLink}
    >
      <RailIcon icon={icons[stage.id]} />
      <span className="truncate">{t(formatId, stage.label)}</span>
      {/* Where card reads are landing. Green because it is a live state rather
          than a setting — somebody glancing at the rail from across the desk
          needs to know which round the finish is feeding without reading
          anything, and a card read into the wrong round is found hours later. */}
      {/* A stage whose rounds are rows holds none of their ids itself, so the
          dot marks the stage the rounds belong to — a series' finish, with the
          day named in the bar beside it. Testing the stage id alone left the
          rail dark all day on the one format where the question is asked most. */}
      {listening &&
      event.active_stage &&
      (event.active_stage === stage.id || Boolean(stage.rounds_from)) ? (
        <span
          className="ml-1.5 inline-flex size-2 shrink-0 rounded-full bg-emerald-500"
          title={intl.formatMessage({
            defaultMessage: "Card reads are going here",
            description: "Tooltip on the dot marking the stage readouts land in",
          })}
        />
      ) : null}
      {stage.collection ? (
        <StageCount
          eventId={event.id}
          pluginId={formatId}
          stage={stage}
          activeStage={event.active_stage}
        />
      ) : stage.counts_readouts ? (
        <ReadoutCount eventId={event.id} />
      ) : null}
    </Link>
  );

  // Those marked are manager-and-above on the server, so offering them to a viewer would only
  // lead to a page explaining that it was refused.
  type HostItem = { to: HostRoute; icon: LucideIcon | typeof SportidentMark; label: ReactNode };
  const only = (items: (HostItem | false)[]) => items.filter((item): item is HostItem => item !== false);
  // What the race's public page says beyond its name: venues, documents, links.
  const hostSettingsBefore = only([
    manage && {
      to: "/events/$eventId/page",
      icon: NewspaperIcon,
      label: <FormattedMessage defaultMessage="Competition page" description="Race page editor: heading" />,
    },
  ]);
  const hostSettingsAfter = only([
    {
      to: "/events/$eventId/settings/access",
      icon: ShieldIcon,
      label: (
        <FormattedMessage
          defaultMessage="Access control"
          description="Event section: who may act on this event — members and organisations"
        />
      ),
    },
    manage && {
      to: "/events/$eventId/settings/data",
      icon: DatabaseIcon,
      label: <FormattedMessage defaultMessage="Data management" description="Event section: versions, copies, restoring and deleting" />,
    },
  ]);
  const administration = only([
    // The station's memory and the punches stations send: a race secretary's tools, for
    // whoever may record reads.
    canRecord(event.role) && {
      to: "/events/$eventId/sportident",
      icon: SportidentMark,
      label: <FormattedMessage defaultMessage="SPORTident" description="Event section: station memory, sent punches, Reader BT" />,
    },
    manage && {
      to: "/events/$eventId/changes",
      icon: HistoryIcon,
      label: <FormattedMessage defaultMessage="History" description="Link into an event's audit trail" />,
    },
    manage &&
      can.readUsageStatistics() && {
        to: "/events/$eventId/stats",
        icon: ChartColumnIcon,
        label: <FormattedMessage defaultMessage="Statistics" description="Event section: how the event has been used" />,
      },
  ]);
  // Folded, a group still shows the page somebody is on.
  const shownIn = (key: string) => (item: HostItem) =>
    !collapsed.has(key) || Boolean(matchRoute({ to: item.to, params, fuzzy: true }));
  const hostLink = (item: HostItem) => (
    <Link key={item.to} to={item.to} params={params} className={navLink}>
      <RailIcon icon={item.icon} />
      <span className="truncate">{item.label}</span>
    </Link>
  );

  return (
    <nav
      aria-label={event.name}
      // Named and marked so the headings below can tell the two shapes apart in CSS rather
      // than by being handed the layout through four components that do not otherwise care.
      data-layout={layout}
      className={
        layout === "list"
          ? "group/nav flex flex-col gap-1"
          : // Desktop only. A phone gets this same list, in the drawer behind the bar's
            // menu — the `list` layout above — because a strip of links that scrolls
            // sideways at the top of a small screen is the hardest thing on it to hit and
            // the easiest to miss.
            //
            // **A column of its own that scrolls by itself**, beside the content column, both
            // under the bar (`routes/events.$eventId.tsx`). It used to be sticky in a page that
            // scrolled as a whole, and the footer pushed it up under the bar on a short page.
            // Two plain scrolling columns have nothing to slide under.
"group/nav hidden lg:flex lg:min-h-0 lg:overflow-y-auto lg:overscroll-contain lg:w-52 lg:shrink-0 lg:flex-col lg:gap-1 lg:border-r lg:px-3 lg:pt-4 lg:pb-16"
      }
    >
      {format ? (
        <>
          {groupRuns(stages).map((run) => {
            const key = `${format.id}:${run.group ?? ""}`;
            // Folded, a group still shows the page somebody is on: a rail with nothing lit
            // leaves them not knowing where they are.
            const shownStages = run.stages.filter(
              (stage) =>
                !collapsed.has(key) ||
                (moved[stage.id]
                  ? matchRoute({ to: moved[stage.id], params, fuzzy: true })
                  : matchRoute({ to: "/events/$eventId/stage/$stageId", params: { ...params, stageId: stage.id } })),
            );
            // **Stages a format left ungrouped stand above every heading** — the race's home,
            // which is where one starts rather than a section of anything.
            if (run.group === null)
              return <Fragment key="">{run.stages.map(stageLink)}</Fragment>;
            // **A format's "Settings" group is the race's settings, which the host joins**: its
            // public page first, the format's own pages, then who has access and the race's
            // own settings — one place for everything set up once, rather than half of it under
            // Administration.
            const settings = run.group === SETTINGS_GROUP;
            return (
              <Fragment key={run.group}>
                <RailLabel collapsed={collapsed.has(key)} onToggle={() => toggle(key)}>
                  {t(format.id, run.group)}
                </RailLabel>
                {settings ? hostSettingsBefore.filter(shownIn(key)).map(hostLink) : null}
                {shownStages.map(stageLink)}
                {settings ? hostSettingsAfter.filter(shownIn(key)).map(hostLink) : null}
              </Fragment>
            );
          })}
        </>
      ) : null}

      {/* A format with no settings group of its own: the host's settings stand as one. */}
      {format && stages.some((stage) => stage.group === SETTINGS_GROUP) ? null : (
        <>
          <RailLabel collapsed={collapsed.has(SETTINGS_KEY)} onToggle={() => toggle(SETTINGS_KEY)}>
            <FormattedMessage defaultMessage="Settings" description="Rail heading above a race's settings" />
          </RailLabel>
          {[...hostSettingsBefore, ...hostSettingsAfter].filter(shownIn(SETTINGS_KEY)).map(hostLink)}
        </>
      )}
      <RailRule />

      <RailLabel collapsed={collapsed.has(EVENT_GROUP)} onToggle={() => toggle(EVENT_GROUP)}>
        <FormattedMessage
          defaultMessage="Administration"
          description="Rail heading above an event's own administration"
        />
      </RailLabel>
      {administration.filter(shownIn(EVENT_GROUP)).map(hostLink)}
    </nav>
  );
}

/**
 * The stages split into the runs that share a group, in declaration order.
 *
 * One pass, no sorting and no map keyed by group name, because the manifest is validated
 * to declare each group in a single run — so a change of group is the end of one heading
 * and the start of the next, and the rail shows the stages in the order the plugin meant
 * them to happen rather than the order a hash map happened to yield.
 */
function groupRuns(stages: StageSpec[]): { group: string | null; stages: StageSpec[] }[] {
  const runs: { group: string | null; stages: StageSpec[] }[] = [];
  for (const stage of stages) {
    const group = stage.group ?? null;
    const last = runs.at(-1);
    if (last && last.group === group) last.stages.push(stage);
    else runs.push({ group, stages: [stage] });
  }
  return runs;
}

/**
 * How many documents a stage is holding.
 *
 * Read from the same endpoint the stage itself reads, so the number in the rail and the
 * number of rows on screen cannot disagree. Silent when it cannot be read: a count is
 * decoration, and a viewer who may not read a collection should see a rail without a
 * number rather than an error beside a link that works.
 */
function StageCount({
  eventId,
  pluginId,
  stage,
  activeStage,
}: {
  eventId: string;
  pluginId: string;
  stage: StageSpec;
  activeStage?: string | null;
}) {
  const count = useStageCount(eventId, pluginId, stage, activeStage);
  if (count == null) return null;
  return (
    <span className="ml-auto shrink-0 tabular-nums text-xs text-muted-foreground">{count}</span>
  );
}

/** How many cards have been read, beside the stage that shows them. Silent as above. */
function ReadoutCount({ eventId }: { eventId: string }) {
  const count = useReadoutCount(eventId).data;
  if (count == null) return null;
  return (
    <span className="ml-auto shrink-0 tabular-nums text-xs text-muted-foreground">{count}</span>
  );
}

/**
 * A small caps heading over a run of sections.
 *
 * Drawn in the rail and in the **drawer**, hidden nowhere else. It used to be `lg:block`,
 * which was right while the phone's copy of this list lived in a cramped centred dialog and
 * wrong the moment it became a full-height panel: fifteen destinations in one unbroken column
 * is a list to read, the same fifteen under "Setup", "Entries" and "Results" is a shape you
 * recognise — which is the whole reason a format declares the groups.
 */
function RailLabel({
  children,
  collapsed,
  onToggle,
}: {
  children: ReactNode;
  collapsed: boolean;
  onToggle: () => void;
}) {
  return (
    <button
      type="button"
      aria-expanded={!collapsed}
      onClick={onToggle}
      className="hidden w-full cursor-pointer items-center gap-1 rounded-md px-3 pt-2 pb-1 text-left text-[0.6875rem] font-semibold tracking-wider text-muted-foreground uppercase first:pt-0 hover:text-foreground group-data-[layout=list]/nav:flex lg:flex"
    >
      <span className="min-w-0 flex-1 truncate">{children}</span>
      <ChevronDownIcon
        className={`size-3.5 shrink-0 transition-transform ${collapsed ? "-rotate-90" : ""}`}
        aria-hidden
      />
    </button>
  );
}

/** A section's icon, or a quiet dot where the format named none. */
function RailIcon({ icon: Icon = DotIcon }: { icon?: LucideIcon | typeof SportidentMark }) {
  return <Icon className="size-4 shrink-0" aria-hidden />;
}

/** The rail's own group, beside the format's. */
const EVENT_GROUP = "event";

/**
 * The group a format names to have its pages sit with the race's settings — the host's public
 * page, access and settings join it (multiday's competition settings and rounds). The name is
 * the format's catalogue key, so the heading reads in its language.
 */
const SETTINGS_GROUP = "Settings";
/** Where the host's settings group is folded, when no format group holds them. */
const SETTINGS_KEY = "event:settings";

type HostRoute =
  | "/events/$eventId/page"
  | "/events/$eventId/settings/access"
  | "/events/$eventId/settings/data"
  | "/events/$eventId/sportident"
  | "/events/$eventId/changes"
  | "/events/$eventId/stats";

/** Where folded groups are remembered: per device, like the rest of how the rail looks. */
const COLLAPSED_KEY = "steel.nav.collapsed";

/**
 * Which groups are folded, by `format:group` (or `event`). Every event of a format folds
 * alike, because the rail is the same shape on all of them and somebody who never opens
 * "Results" while setting races up folds it once.
 */
function useCollapsedGroups(): [Set<string>, (key: string) => void] {
  const [held, setHeld] = useState<Set<string>>(() => {
    try {
      const raw = localStorage.getItem(COLLAPSED_KEY);
      return new Set(raw ? (JSON.parse(raw) as string[]) : []);
    } catch {
      return new Set();
    }
  });
  const toggle = (key: string) =>
    setHeld((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      try {
        localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next]));
      } catch {
        // Held for this page if it cannot be remembered.
      }
      return next;
    });
  return [held, toggle];
}

/** A vertical hairline in the phone strip, a horizontal one in the desktop rail. */
function RailRule() {
  return (
    <span
      aria-hidden
      className="mx-1 w-px shrink-0 self-stretch bg-border lg:mx-0 lg:my-2 lg:h-px lg:w-auto lg:self-auto"
    />
  );
}

/**
 * The active state is expressed with `data-[status=active]:` rather than TanStack's
 * `activeProps`, which appends a second className. Two Tailwind utilities for the same
 * property are decided by stylesheet order, not by which was appended last, so an
 * appended `text-accent-foreground` may simply lose to `text-muted-foreground`. The
 * attribute variant raises specificity instead, which is order-independent — and the
 * router sets `data-status="active"` on the anchor either way.
 */
const navLink =
  "flex shrink-0 items-center gap-2 truncate rounded-md px-3 py-1.5 text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground data-[status=active]:bg-accent data-[status=active]:font-medium data-[status=active]:text-accent-foreground lg:max-w-full";
