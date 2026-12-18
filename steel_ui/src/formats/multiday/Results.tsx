import { useEvent } from "@/api/events";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

import { useFormatHost } from "../context";
import { orderedStages } from "@/lib/stageOrder";

import { Field, useCollection } from "../common";
import { ALL_STAGES, useDay } from "../day";
import { ExportResults } from "../ExportResults";
import { PrintableMenu } from "../PrintableMenu";
import { ResultsBoard, type PublicStage } from "../ResultsBoard";
import { FinishOrder } from "./FinishOrder";
import { PRINTABLE_SHEETS } from "./sheets";

interface Stage {
  id?: string;
  name?: string;
  day?: number;
  zero_time?: string;
}

/** What the board can be asked for. The picker below names the rounds; these name the two shapes. */
const PUBLIC_STAGES: PublicStage[] = [
  { id: "overall", label: (t) => t("Overall") },
  { id: "stage_results", label: (t) => t("Stage times") },
];

/**
 * The board — one round of it or the standings — and the paper it goes onto.
 *
 * **The same table a spectator reads**, which is the point: an organiser checking the results
 * is checking what the club will see, including what is left out of it.
 *
 * There were three screens here — this one, "Stage times" and "Overall" — and the last two
 * were the same numbers again with an input in every row. Two screens showing one thing is
 * two screens that can disagree about it, and a results table you can type into reads as a
 * form rather than as a result. What went with them is noted in `docs/HISTORY.md`.
 *
 * **The rounds are in the picker, not in the strip.** Every other format publishes a fixed
 * handful of stages and can name them in a strip of buttons; a series' rounds are documents
 * somebody added this morning, so `stage_results` is one published stage that has to be told
 * *which* round — which is what `stage_id` is for, on the request and on the printable link.
 */
export function Results() {
  const { event, t } = useFormatHost();
  const stages = useCollection<Stage>("stages");
  const [day, setDay] = useDay();
  const { data: full } = useEvent(event.id);
  // The same setting that takes the Overall page off the rail — an event that said it has no
  // overall must not be offered one here either, or the picker is a way back to a page the
  // event has switched off. See `hidden_when_setting` on the stage.
  //
  // Nor where there is one round: the standings of a race run once are that race again.
  const ordered = orderedStages(stages.items);
  const hasOverall = String(full.schema?.config?.overall ?? "") !== "none" && ordered.length > 1;

  // Which round, in the address, so "day three's times" is a link somebody can send — and so
  // walking to the times screen and back lands on the same round. Empty is the standings,
  // except where there are none, and then it is the last round rather than an empty page.
  const fallback = String(ordered[ordered.length - 1]?.id ?? "");
  const chosen = day === ALL_STAGES && !hasOverall ? fallback : day;
  const showingOverall = chosen === ALL_STAGES;
  const stageId = showingOverall ? "overall" : "stage_results";
  // One round and no standings: nothing to choose between, so no picker.
  const choices = ordered.length + (hasOverall ? 1 : 0);
  const shownName = showingOverall
    ? t("Overall")
    : String(ordered.find((stage) => String(stage.id) === chosen)?.name ?? "");

  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        {choices > 1 ? (
        <Field label={t("Showing")}>
          <Select
            value={chosen || ALL_OVERALL}
            onValueChange={(value) => setDay(value === ALL_OVERALL ? ALL_STAGES : value)}
          >
            <SelectTrigger size="sm" className="w-full sm:w-64">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {hasOverall ? <SelectItem value={ALL_OVERALL}>{t("Overall")}</SelectItem> : null}
              {ordered.map((stage) => (
                <SelectItem key={stage.id} value={String(stage.id)}>
                  {stage.name || t("Stage")}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </Field>
        ) : null}
        {/* The sheets, from wherever the board is. Carrying the round means the "Stage times"
            sheet is of the round being looked at rather than of whichever one the server
            would have picked. */}
        <div className="ml-auto flex flex-wrap gap-2">
          {showingOverall ? null : <FinishOrder stageId={chosen} />}
          <ExportResults
            stage={stageId}
            params={showingOverall ? undefined : { stage_id: chosen }}
            title={shownName}
          />
          <PrintableMenu
            sheets={PRINTABLE_SHEETS}
            params={showingOverall ? undefined : { stage_id: chosen }}
          />
        </div>
      </div>

      <ResultsBoard
        stages={PUBLIC_STAGES}
        stageId={stageId}
        params={showingOverall ? undefined : { stage_id: chosen }}
      />
    </div>
  );
}

/** Radix refuses an empty option value, and the standings are what an empty day means. */
const ALL_OVERALL = "__overall";
