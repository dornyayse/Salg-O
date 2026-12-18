import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { CalendarDaysIcon, ExternalLinkIcon, MapPinIcon, UsersIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { useCloudBase } from "@/api/acting";
import { eventLogoUrl } from "@/api/eventInfo";
import { type EventSummary, useEventSchemas } from "@/api/events";
import { type PluginSummary, type StageSpec, useStageCount } from "@/api/plugins";
import { presetName } from "@/api/presets";
import { useAuthUser } from "@/auth/useAuth";
import { competitionQuery } from "@/components/EventInfoView";
import { Card, CardContent } from "@/components/ui/card";
import { nativeFormat } from "@/formats";
import { useFormatTranslator } from "@/formats/catalog";
import { eventParams } from "@/lib/eventLinks";
import { LEVELS } from "@/lib/rulebooks";

/**
 * **What the competition is, on the page it opens on**: when, where and whose, from its public
 * page; what level and template, from its settings; and how big it is — the counts the format
 * says measure it (`FormatDefinition.aboutCounts`), each a way to its screen. What is not known
 * is left out, so the card is as short as the race is new.
 */
export function EventInfoCard({ event, format }: { event: EventSummary; format: PluginSummary }) {
  const intl = useIntl();
  const t = useFormatTranslator(format.id);
  const uid = useAuthUser().user?.uid ?? "";
  // Its public page's answer: the rounds, the venues, the organisers by name. Not waited for.
  const page = useQuery({ ...competitionQuery(event.id, uid), retry: false, staleTime: 30_000 }).data;
  const base = useCloudBase();
  const schema = useEventSchemas().data.find((s) => s.plugin_id === event.schema?.plugin_id && s.id === event.schema?.schema_id);

  const day = (iso: string, style: "long" | "medium" = "long") => intl.formatDate(new Date(`${iso}T00:00:00`), { dateStyle: style });
  const rounds = page?.rounds ?? [];
  const days = rounds.map((r) => r.date).filter((d): d is string => Boolean(d)).sort();
  const first = event.days?.first ?? event.date ?? days[0] ?? null;
  const last = event.days?.last ?? days.at(-1) ?? first;
  // One range, as the language writes it: "2027. május 1–2."
  const when = first ? (last && last !== first ? intl.formatDateTimeRange(new Date(`${first}T00:00:00`), new Date(`${last}T00:00:00`), { dateStyle: "long" }) : day(first)) : null;
  const places = (page?.info?.venues ?? []).filter((v) => !v.round).map((v) => v.name).join(", ");
  const organisers = (page?.organisers ?? []).map((o) => o.name).join(", ");
  const logo = eventLogoUrl(base, event.id, page?.logo);

  const levelField = schema?.config.find((f) => f.key === "level");
  // A race in nobody's calendar has no level worth saying.
  const at = String(event.schema?.config?.level ?? "");
  const level = LEVELS[at]?.region === "other" ? undefined : levelField?.options.find((o) => o.value === at);
  const kinds = [level ? t(level.label) : null, event.preset ? presetName(intl, event.preset) : null].filter(Boolean);

  const counted = (nativeFormat(format.id)?.aboutCounts ?? [])
    .map((id) => (format.manifest.stages ?? []).find((stage) => stage.id === id))
    .filter((stage): stage is StageSpec => Boolean(stage));
  const params = eventParams(event);

  return (
    <Card>
      <CardContent className="grid gap-4">
        <div className="flex items-start gap-4">
          {logo ? <img src={logo} alt="" className="size-14 shrink-0 rounded-lg border bg-white object-contain p-1" /> : null}
          <div className="grid min-w-0 gap-1.5">
            <h2 className="text-lg font-medium">{event.name}</h2>
            {kinds.length ? <p className="text-sm text-muted-foreground">{kinds.join(" · ")}</p> : null}
            <ul className="grid gap-1 text-sm">
              {when ? (
                <Line icon={<CalendarDaysIcon className="size-4" aria-hidden />}>
                  <time dateTime={first ?? undefined}>{when}</time>
                </Line>
              ) : null}
              {places ? <Line icon={<MapPinIcon className="size-4" aria-hidden />}>{places}</Line> : null}
              {organisers ? <Line icon={<UsersIcon className="size-4" aria-hidden />}>{organisers}</Line> : null}
            </ul>
          </div>
        </div>

        {/* The stages, where there are several: one is the race's own day above. */}
        {rounds.length > 1 ? (
          <ol className="grid gap-x-6 gap-y-1 text-sm sm:grid-cols-2">
            {rounds.map((round) => (
              <li key={round.id} className="flex min-w-0 items-baseline justify-between gap-3 border-b border-dashed py-1">
                <span className="truncate font-medium">{round.name}</span>
                <span className="shrink-0 tabular-nums text-muted-foreground">
                  {[round.date ? day(round.date, "medium") : null, round.time].filter(Boolean).join(", ")}
                </span>
              </li>
            ))}
          </ol>
        ) : null}

        {counted.length ? (
          <dl className="grid grid-cols-[repeat(auto-fit,minmax(6.5rem,1fr))] gap-2">
            {counted.map((stage) => (
              <Count key={stage.id} event={event} pluginId={format.id} stage={stage} label={t(stage.label)} />
            ))}
          </dl>
        ) : null}

        <div className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
          <Link to="/events/$eventId/info" params={params} className="inline-flex items-center gap-1 underline underline-offset-4">
            <FormattedMessage defaultMessage="The public page" description="Link from the card about a competition to the page spectators see" />
            <ExternalLinkIcon className="size-3.5" aria-hidden />
          </Link>
          {/* Written by those who manage it (`docs/RACE_PAGE.md`). */}
          {event.role !== "manager" && event.role !== "owner" ? null : (
            <>
              <Link to="/events/$eventId/page" params={params} className="underline underline-offset-4">
                <FormattedMessage defaultMessage="Edit the race page" description="Link from the card about a competition to where its venues, documents and links are written" />
              </Link>
              <Link to="/events/$eventId/settings" params={params} className="underline underline-offset-4">
                <FormattedMessage defaultMessage="Settings" description="Link from the card about a competition to its settings" />
              </Link>
            </>
          )}
        </div>
      </CardContent>
    </Card>
  );
}

function Line({ icon, children }: { icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <li className="flex items-start gap-2">
      <span className="mt-0.5 shrink-0 text-muted-foreground">{icon}</span>
      <span className="min-w-0">{children}</span>
    </li>
  );
}

/** One number of the race, the rail's own (`useStageCount`), and the way to what it counts. */
function Count({ event, pluginId, stage, label }: { event: EventSummary; pluginId: string; stage: StageSpec; label: string }) {
  const count = useStageCount(event.id, pluginId, stage, event.active_stage);
  return (
    <Link
      to="/events/$eventId/stage/$stageId"
      params={{ ...eventParams(event), stageId: stage.id }}
      className="grid gap-0.5 rounded-md border bg-muted/30 px-3 py-2 transition-colors hover:border-primary/60"
    >
      <dd className="text-xl font-semibold tabular-nums">{count ?? "–"}</dd>
      <dt className="truncate text-xs text-muted-foreground">{label}</dt>
    </Link>
  );
}
