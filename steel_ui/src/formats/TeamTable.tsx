import { Fragment } from "react";

import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { asDuration } from "./duration";
import { statusWord } from "./statusWord";
import { isTeamRace, type PublicTeam, type PublicTeamMember } from "./teamRows";

type Translate = (message: string, values?: Record<string, string | number>) => string;

/**
 * Each team: its place and result, and under it the runners it is made of. In a race between
 * teams they come by category and a member says how their part went; the table beside an
 * individual race is one list, each team with the times that count.
 */
export function TeamTable({ teams, classes, form, t }: {
  teams: PublicTeam[];
  classes: { id?: string; name?: string }[];
  form?: string;
  t: Translate;
}) {
  const race = isTeamRace(form);
  const className = (id?: string) => classes.find((c) => String(c.id) === String(id))?.name ?? "";
  const heading = (team: PublicTeam, i: number) => race && (i === 0 || teams[i - 1].class_id !== team.class_id);
  return (
    <Card className="overflow-x-auto p-0">
      <table className="w-full text-sm">
        <thead>
          <tr className="border-b text-left text-xs uppercase text-muted-foreground">
            <th className="w-px px-2 py-2 font-medium">
              <span className="sm:hidden">#</span>
              <span className="hidden sm:inline">{t("Place")}</span>
            </th>
            <th className="w-full px-2 py-2 font-medium">{t("Team")}</th>
            <th className="px-2 py-2 text-right font-medium">{t("Time")}</th>
            <th className="px-2 py-2 text-right font-medium">{t("Behind")}</th>
          </tr>
        </thead>
        <tbody>
          {teams.map((team, i) => (
            <Fragment key={team.id}>
              {heading(team, i) ? (
                <tr className="border-b bg-muted/60">
                  <th colSpan={4} className="px-2 py-1.5 text-left font-semibold">
                    {className(team.class_id) || t("No class")}
                  </th>
                </tr>
              ) : null}
              <tr className="border-t bg-muted/30 align-top">
                <td className="px-2 py-1.5 font-semibold tabular-nums">{team.place != null ? `${team.place}.` : ""}</td>
                <td className="px-2 py-1.5">
                  <div className="font-semibold">
                    {team.bib ? <span className="mr-1.5 text-muted-foreground tabular-nums">{team.bib}</span> : null}
                    {team.name}
                  </div>
                  <div className="text-xs text-muted-foreground">{race ? note(team, t) : counted(team, t)}</div>
                </td>
                <td className="px-2 py-1.5 text-right font-semibold tabular-nums">
                  {race && team.status && team.status !== "OK" ? (
                    <span className="font-normal text-muted-foreground">{statusWord(team.status, t)}</span>
                  ) : (
                    asDuration(team.time_seconds)
                  )}
                </td>
                <td className="px-2 py-1.5 text-right tabular-nums text-muted-foreground">
                  {team.diff_seconds ? `+${asDuration(team.diff_seconds)}` : ""}
                </td>
              </tr>
              {(team.members ?? []).map((member, nth) => (
                <tr
                  key={member.competitor_id ?? nth}
                  data-me-member={member.competitor_id}
                  className={cn("text-xs", !race && !member.counts && "text-muted-foreground")}
                >
                  <td className="px-2 py-0.5 text-right tabular-nums text-muted-foreground">{race ? `${member.place_in_team || nth + 1}.` : ""}</td>
                  <td className="px-2 py-0.5">
                    {member.name}
                    {className(member.class_id) && member.class_id !== team.class_id ? (
                      <span className="text-muted-foreground"> · {className(member.class_id)}</span>
                    ) : null}
                    {member.restarted ? <span className="text-amber-700 dark:text-amber-400"> · {t("restarted")}</span> : null}
                  </td>
                  <td className={cn("px-2 py-0.5 text-right tabular-nums", member.counts && "font-medium")}>{own(member, race, t)}</td>
                  <td className="px-2 py-0.5 text-right whitespace-nowrap tabular-nums text-muted-foreground">
                    {member.after_seconds != null ? `${asDuration(member.after_seconds)} (${member.after_place ?? "–"}.)` : ""}
                  </td>
                </tr>
              ))}
            </Fragment>
          ))}
        </tbody>
      </table>
    </Card>
  );
}

/** A member's own time, or why there is none. */
function own(member: PublicTeamMember, race: boolean, t: Translate) {
  if (member.time_seconds != null) return asDuration(member.time_seconds);
  return race && member.status ? <span className="text-muted-foreground">{statusWord(member.status, t)}</span> : "—";
}

function counted(team: PublicTeam, t: Translate) {
  return team.complete
    ? t("{counted} times added up", { counted: team.counted ?? 0 })
    : t("{finished} finished, not enough to be placed", { finished: team.finished ?? 0 });
}

/** What there is to say of a team in a race: how many are home, what nobody has punched. */
function note(team: PublicTeam, t: Translate) {
  const parts = [];
  if (team.status === "RUNNING") parts.push(t("{finished} of {size} finished", { finished: team.finished ?? 0, size: team.size ?? 0 }));
  if (team.missing?.length && (team.finished ?? 0) > 0) parts.push(t("nobody has {controls} yet", { controls: team.missing.join(", ") }));
  if (team.restarted) parts.push(t("placed after the teams that changed over"));
  return parts.join(" · ");
}
