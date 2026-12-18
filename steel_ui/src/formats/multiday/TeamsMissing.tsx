import { useQuery } from "@tanstack/react-query";
import { CircleAlertIcon, CircleCheckIcon } from "lucide-react";

import { cn } from "@/lib/utils";

import { Section } from "../common";
import { useFormatHost } from "../context";
import { statusWord } from "../statusWord";
import type { PublicTeam } from "../teamRows";

/**
 * **What a collecting team has not brought home yet**, at the desk where its runners hand in their
 * cards: a control nobody has been to is worth saying while one of them can still go back, and it
 * costs the team its result once they are all in (V 2.4.4). Teams with nobody home are not listed.
 */
export function TeamsMissing({ stageId }: { stageId: string }) {
  const { api, event, t } = useFormatHost();
  const board = useQuery({
    queryKey: ["readouts", "teams-missing", event.id, stageId],
    queryFn: () => api.call<{ teams?: PublicTeam[] }>("public_view", { stage: "stage_results", stage_id: stageId }),
    staleTime: 2_000,
  });
  const home = (board.data?.teams ?? []).filter((team) => (team.members ?? []).some((m) => m.time_seconds != null || m.status !== "RUNNING"));
  const all = (team: PublicTeam) => !(team.members ?? []).some((m) => m.status === "RUNNING");
  const open = home.filter((team) => !all(team) || team.status !== "OK");
  return (
    <Section title={`${t("Teams coming in")} (${open.length})`}>
      {open.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {home.length === 0 ? t("No team has anybody home yet.") : t("Every team that is home has all its controls.")}
        </p>
      ) : (
        <ul className="grid gap-1 text-sm">
          {open.map((team) => {
            const missing = team.missing ?? [];
            const lost = all(team);
            return (
              <li key={team.id} className="flex flex-wrap items-center gap-x-2">
                {missing.length > 0 || lost ? (
                  <CircleAlertIcon className={cn("size-4", lost ? "text-destructive" : "text-amber-600 dark:text-amber-400")} aria-hidden />
                ) : (
                  <CircleCheckIcon className="size-4 text-primary" aria-hidden />
                )}
                <strong>{team.name}</strong>
                <span className="text-muted-foreground tabular-nums">
                  {t("{finished} of {size} finished", { finished: team.finished ?? 0, size: team.size ?? 0 })}
                </span>
                {missing.length > 0 ? (
                  <span>
                    {t("not punched by anybody yet:")} <strong className="tabular-nums">{missing.join(", ")}</strong>
                  </span>
                ) : lost ? null : (
                  <span className="text-muted-foreground">{t("all the shared controls are in")}</span>
                )}
                {lost ? <span className="text-destructive">{statusWord(team.status ?? "", t)}</span> : null}
              </li>
            );
          })}
        </ul>
      )}
    </Section>
  );
}
