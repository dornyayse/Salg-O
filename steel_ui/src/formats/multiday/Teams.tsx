import { useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDownIcon, CircleAlertIcon, UsersIcon, XIcon } from "lucide-react";
import { useIntl } from "react-intl";

import { invalidateEventData } from "@/api/eventData";
import { useConfirm } from "@/components/Confirm";
import { DataGrid } from "@/components/DataGrid/DataGrid";
import type { RowAction } from "@/components/DataGrid/GridRow";
import { ValuePicker, type PickerOption } from "@/components/DataGrid/ValuePicker";
import { JobProgress } from "@/components/JobProgress";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/menu";
import { useStartJob } from "@/api/jobs";
import { useNow } from "@/lib/now";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";
import { ErrorLine, Section, useCollection } from "../common";
import { useFormatGrid } from "../grid";

interface Team {
  id?: string;
  name?: string;
  category_id?: string | null;
  club?: string;
}

/** What the format says of the teams — `steel_formats::multiday::teams::check_teams`. */
interface Checked {
  form: string;
  teams: { id: string; size: number; category_id: string; notes: { message: string; values: Record<string, string | number> }[] }[];
  without_team: number;
  /** How many categories and runners the places would change. */
  to_place: number;
  line_ups: { stage: string; date: string; time: string }[];
}

/** The championships there are categories for (`rules::TEAM_CHAMPIONSHIPS`), by the form they are run in. */
const CHAMPIONSHIPS: Record<string, { id: string; name: string }[]> = {
  sum: [{ id: "ocsb", name: "Team championship (OCSB)" }],
  collect: [{ id: "pcsb", name: "Collecting team championship (PCSB)" }],
  relay: [
    { id: "ovb", name: "Relay championship (OVB)" },
    { id: "oevb", name: "Club relay championship (OEVB)" },
    { id: "orvb", name: "Sprint relay championship (ORVB)" },
  ],
};

interface Starter {
  id?: string;
  name?: string;
  last_name?: string;
  first_name?: string;
  club?: string;
  category_id?: string;
  team_id?: string | null;
  team_place?: number | null;
  vacant?: boolean;
}

const nameOf = (s: Starter) =>
  s.name?.trim() || [s.last_name, s.first_name].filter(Boolean).join(" ") || "—";

/**
 * **Teams**, for a competition the settings say is run in teams (`use_teams`).
 *
 * The teams are a grid like every other list — named, added and counted there. Who is in one
 * is the starters whose `team_id` points at it, so a starter is in one team at most and adding
 * somebody already in a team moves them; the chosen team's members are edited under the grid.
 *
 * Where the result is the teams' (`multiday::teams`) a member has a place in it, what does not fit
 * about a line-up is said beside the team, and whole clubs can be put into teams at once.
 */
export function Teams() {
  const { api, can, event, t } = useFormatHost();
  const grid = useFormatGrid();
  const props = grid("teams");
  const confirm = useConfirm();
  const queryClient = useQueryClient();
  const teams = useCollection<Team>("teams");
  const starters = useCollection<Starter>("competitors");
  const classes = useCollection<{ id?: string; name?: string }>("categories");
  const [chosen, setChosen] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [job, setJob] = useState<string | null>(null);
  const startJob = useStartJob(event.id);
  const checked = useQuery({
    queryKey: ["event-runs", event.id, "check_teams"],
    queryFn: () => api.call<Checked>("check_teams"),
    staleTime: 5_000,
  }).data;
  const race = ["sum", "collect", "relay"].includes(checked?.form ?? "");
  const about = (id?: string) => checked?.teams.find((x) => x.id === id);

  const people = useMemo(() => starters.items.filter((s) => !s.vacant), [starters.items]);
  const teamName = (id?: string | null) => teams.items.find((team) => team.id === id)?.name;
  const className = (id?: string) => classes.items.find((c) => c.id === id)?.name;
  const team = teams.items.find((x) => x.id === chosen);

  const run = async (work: () => Promise<unknown>) => {
    try {
      await work();
      setError(null);
    } catch (err) {
      setError(err);
    } finally {
      invalidateEventData(queryClient, event.id);
      await Promise.all([teams.reload(), starters.reload()]);
    }
  };

  const setTeam = (starter: Starter, teamId: string | null, place: number | null = null) =>
    api.update("competitors", starter.id ?? "", { ...starter, team_id: teamId, ...(race ? { team_place: place } : {}) });

  /** A plan of the format's, carried out: teams of clubs, places' categories, a championship's. */
  const carryOut = async (fn: string, label: string, input: Record<string, unknown> = {}) => {
    setError(null);
    try {
      const started = await startJob.mutateAsync({ kind: "plugin_function", plugin_id: "multiday", function: fn, input, label });
      setJob(started.id);
    } catch (err) {
      setError(err);
    }
  };

  /** Its members are let go first, so nobody is left pointing at a team that is gone. */
  const remove = async (gone: Team) => {
    const members = people.filter((s) => s.team_id === gone.id);
    const yes = await confirm({
      title: t("Delete the team {name}?", { name: gone.name ?? "" }),
      description:
        members.length > 0
          ? t("Its {count} members stay entered, without a team.", { count: members.length })
          : undefined,
      confirmLabel: t("Delete the team"),
      destructive: true,
    });
    if (!yes) return;
    if (chosen === gone.id) setChosen(null);
    await run(async () => {
      for (const member of members) await setTeam(member, null);
      await api.remove("teams", gone.id ?? "");
    });
  };

  const rowActions = (row: Record<string, unknown>): RowAction[] => {
    const found = teams.items.find((x) => x.id === row.id);
    if (!found) return [];
    const actions: RowAction[] = [
      { key: "members", label: t("Members"), run: () => setChosen(found.id ?? null) },
    ];
    if (can.manage) {
      actions.push({
        key: "remove",
        label: t("Delete the team"),
        destructive: true,
        run: () => void remove(found),
      });
    }
    return actions;
  };

  /** The way to a team's members, on the row where it is found. */
  const rowExtra = (row: Record<string, unknown>) => {
    const notes = about(String(row.id))?.notes ?? [];
    return (
    <Button
      variant={chosen === row.id ? "secondary" : "ghost"}
      size="sm"
      onClick={() => setChosen(chosen === row.id ? null : String(row.id))}
    >
      {notes.length > 0 ? <CircleAlertIcon className="text-amber-600 dark:text-amber-400" aria-label={t("Something is not right")} /> : <UsersIcon />}
      {t("Members")}
    </Button>
    );
  };

  const members = team
    ? people
        .filter((s) => s.team_id === team.id)
        .sort((a, b) => (race ? (a.team_place || 99) - (b.team_place || 99) : 0) || nameOf(a).localeCompare(nameOf(b)))
    : [];
  const size = Math.max(about(team?.id)?.size ?? 3, members.length);
  const freePlace = Array.from({ length: size + 1 }, (_, i) => i + 1).find((n) => !members.some((m) => m.team_place === n)) ?? null;
  /** A place taken from somebody is swapped with them. */
  const setPlace = async (member: Starter, place: number) => {
    const holder = members.find((m) => m.team_place === place && m.id !== member.id);
    if (holder) await api.update("competitors", holder.id ?? "", { ...holder, team_place: member.team_place ?? null });
    await api.update("competitors", member.id ?? "", { ...member, team_place: place });
  };
  /** The same runner on one more leg (V 2.4.2, 2×2 and 3×3): an entry of its own on the same card. */
  const anotherLeg = ({ id: _id, ...member }: Starter) => api.create("competitors", { ...member, team_place: freePlace });
  // The category's own first: that is whom a place is filled from.
  const teamCategory = about(team?.id)?.category_id ?? team?.category_id ?? "";
  const options: PickerOption[] = team
    ? people
        .filter((s) => s.team_id !== team.id)
        .map((s) => {
          const now = teamName(s.team_id);
          return {
            value: s.id ?? "",
            label: [nameOf(s), s.club].filter(Boolean).join(" · "),
            hint: now ? t("now in {team}", { team: now }) : className(s.category_id),
          };
        })
        .sort((a, b) => a.label.localeCompare(b.label))
    : [];
  if (race && teamCategory) {
    const own = new Set(people.filter((s) => s.category_id === teamCategory && !s.team_id).map((s) => s.id));
    options.sort((a, b) => Number(own.has(b.value)) - Number(own.has(a.value)));
  }
  const unassigned = people.filter((s) => !s.team_id || !teamName(s.team_id)).length;

  return (
    <div className="grid gap-4">
      <DataGrid
        {...props}
        title={t("Teams")}
        notice={() => (
          <div className="grid gap-1">
            {race && can.manage ? (
              <div className="flex flex-wrap items-center gap-2 pb-1">
                <Button variant="outline" size="sm" disabled={unassigned === 0} onClick={() => void carryOut("make_teams", t("Put the clubs' runners into teams"))}>
                  <UsersIcon />
                  {t("Put the clubs' runners into teams")}
                </Button>
                {(checked?.to_place ?? 0) > 0 ? (
                  <Button size="sm" onClick={() => void carryOut("place_members", t("Put the runners in the categories of their places"))}>
                    {t("Put the runners in the categories of their places")}
                  </Button>
                ) : null}
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button variant="ghost" size="sm">
                      {t("Championship categories")}
                      <ChevronDownIcon />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    {(CHAMPIONSHIPS[checked?.form ?? ""] ?? []).map((c) => (
                      <DropdownMenuItem
                        key={c.id}
                        onClick={() => void carryOut("team_categories", t("Categories of: {name}", { name: t(c.name) }), { championship: c.id })}
                      >
                        {t(c.name)}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            ) : null}
            {job ? <JobProgress eventId={event.id} jobId={job} onClose={() => setJob(null)} /> : null}
            {(checked?.line_ups ?? []).map((l) => (
              <LineUps key={`${l.stage}-${l.date}`} {...l} />
            ))}
            <p className="text-sm text-muted-foreground">
              {t("A runner is in one team at most: adding somebody who is already in a team moves them.")}{" "}
              {t("{without} of {all} starters without a team.", { without: unassigned, all: people.length })}
            </p>
            <ErrorLine error={error} />
          </div>
        )}
        defaultSort={{ field: "name", dir: "asc" }}
        rowActions={rowActions}
        rowExtra={rowExtra}
        selectable={false}
        // The chosen team's members open under the grid: a list of recent changes between the
        // two would push them off the screen.
        showRecent={false}
      />

      {team ? (
        <Section
          title={t("Members of {team}", { team: team.name ?? "" })}
          actions={
            <Button variant="ghost" size="icon" aria-label={t("Close")} onClick={() => setChosen(null)}>
              <XIcon />
            </Button>
          }
        >
          {(about(team.id)?.notes ?? []).map((note) => (
            <p key={`${note.message}-${JSON.stringify(note.values)}`} className="flex items-center gap-1.5 text-sm text-amber-700 dark:text-amber-400">
              <CircleAlertIcon className="size-4 shrink-0" aria-hidden />
              {t(note.message, note.values)}
            </p>
          ))}
          {members.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t("Nobody in this team yet.")}</p>
          ) : (
            <ul className="grid gap-1">
              {members.map((member) => (
                <li key={member.id} className="flex min-w-0 items-center gap-2 text-sm">
                  {race ? (
                    <select
                      aria-label={t("Place of {name} in the team", { name: nameOf(member) })}
                      className="h-7 shrink-0 rounded border bg-card px-1 text-sm tabular-nums"
                      disabled={!can.manage}
                      value={member.team_place ?? ""}
                      onChange={(e) => {
                        const place = Number(e.currentTarget.value);
                        void run(() => setPlace(member, place));
                      }}
                    >
                      {member.team_place ? null : <option value="">–</option>}
                      {Array.from({ length: Math.max(size, member.team_place ?? 0) }, (_, i) => (
                        <option key={i} value={i + 1}>
                          {i + 1}.
                        </option>
                      ))}
                    </select>
                  ) : null}
                  <span className="min-w-0 flex-1 truncate">
                    {nameOf(member)}
                    <span className="text-muted-foreground">
                      {[member.club, className(member.category_id)]
                        .filter(Boolean)
                        .map((part) => ` · ${part}`)
                        .join("")}
                    </span>
                  </span>
                  {can.manage && checked?.form === "relay" && members.length < size ? (
                    <Button variant="ghost" size="sm" className="h-7" onClick={() => void run(() => anotherLeg(member))}>
                      {t("Runs another leg")}
                    </Button>
                  ) : null}
                  {can.manage ? (
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-7"
                      aria-label={t("Remove {name} from the team", { name: nameOf(member) })}
                      onClick={() => void run(() => setTeam(member, null))}
                    >
                      <XIcon />
                    </Button>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
          {can.manage ? (
            <div className="max-w-md">
              <ValuePicker
                value={null}
                options={options}
                placeholder={t("Add a starter…")}
                clearable={false}
                onSelect={(id) => {
                  const starter = people.find((s) => s.id === id);
                  if (starter) void run(() => setTeam(starter, team.id ?? null, freePlace));
                }}
              />
            </div>
          ) : null}
        </Section>
      ) : null}
    </div>
  );
}

/** Until when a stage's line-ups may change, and that it has passed. */
function LineUps({ stage, date, time }: Checked["line_ups"][number]) {
  const { t } = useFormatHost();
  const now = useNow(60_000);
  const intl = useIntl();
  const at = new Date(`${date}T${time}`);
  const passed = now > at.getTime();
  const day = intl.formatDate(at, { month: "long", day: "numeric" });
  return (
    <p className={cn("text-sm", passed ? "text-amber-700 dark:text-amber-400" : "text-muted-foreground")}>
      {passed
        ? t("{stage}: line-ups closed on {date} at {time}. A change now is the organisers' decision.", { stage, date: day, time })
        : t("{stage}: line-ups close on {date} at {time}.", { stage, date: day, time })}
    </p>
  );
}
