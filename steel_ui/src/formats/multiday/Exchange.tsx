import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { orderedStages } from "@/lib/stageOrder";

import { useEvent } from "@/api/events";
import { inWorldRanking } from "@/lib/rulebooks";

import { useFormatHost } from "../context";
import { ErrorLine, Field, Section, useCollection } from "../common";
import { FileButton } from "../FileButton";
import { exportFileName } from "../table";
import { download } from "./download";
import { WorldRankingExport } from "./WorldRankingExport";

interface Stage {
  id?: string;
  name?: string;
  day?: number;
}

/**
 * What goes out to the rest of the sport, and the one file that comes in here.
 *
 * Entry lists come *in* on the entries screen, where the thing they fill is; courses come in on
 * the courses screen. What is left is the two lists a race publishes and the backup the start
 * unit wrote, none of which belongs on a screen somebody operates the race from. Cards nobody
 * claims are the finish's, behind the warning in its toolbar (`UnclaimedReads`).
 */
export function Exchange() {
  const { api, t, can, event } = useFormatHost();
  // Where the race's level says it counts in the world ranking (Settings).
  const ranked = inWorldRanking(useEvent(event.id).data.schema?.config);
  const stages = useCollection<Stage>("stages");
  const ordered = orderedStages(stages.items);
  const [stageId, setStageId] = useState("");
  const chosen = stageId || String(ordered[0]?.id ?? "");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [imported, setImported] = useState<string | null>(null);
  // OE's multi-day shape: every round so far and the overall standings. Off by default, because
  // a round's own results are what the entry system takes, and what OE exports for a day.
  const [standings, setStandings] = useState(false);
  // A championship and what is run beside it are two races to the federation: asked where a
  // category says it is none of the race's own (`standing`).
  const beside = useCollection<{ standing?: string }>("categories").items.some((c) => c.standing);
  const [which, setWhich] = useState("all");

  const exportOne = async (fn: string, name: string, extra: Record<string, unknown> = {}) => {
    setBusy(fn);
    setError(null);
    try {
      const xml = await api.call<string>(fn, { stage_id: chosen, ...extra });
      // Named for the competition, and the stage where there are several.
      const stage = ordered.length > 1 ? ordered.find((s) => String(s.id) === chosen)?.name : null;
      download(
        exportFileName([event.name, stage], name),
        typeof xml === "string" ? xml : JSON.stringify(xml),
      );
    } catch (err) {
      setError(err);
    } finally {
      setBusy(null);
    }
  };

  const importPunches = async (file: File) => {
    setBusy("punches");
    setError(null);
    setImported(null);
    try {
      const csv = await file.text();
      const plan = await api.call<{ punches?: unknown[]; read?: number }>("read_check_punches", {
        csv,
        stage_id: chosen,
      });
      await api.operation(t("Imported a punch backup"), async () => {
        for (const punch of plan.punches ?? []) await api.create("start_punches", punch);
      }, "start_punches.import");
      setImported(
        t("Stored {stored} of {read} rows.")
          .replace("{stored}", String(plan.punches?.length ?? 0))
          .replace("{read}", String(plan.read ?? 0)),
      );
    } catch (err) {
      setError(err);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="grid gap-4">
      <Field label={t("Stage")}>
        <Select value={chosen} onValueChange={setStageId}>
          <SelectTrigger size="sm" className="w-full sm:max-w-sm">
            <SelectValue placeholder={t("Pick a stage")} />
          </SelectTrigger>
          <SelectContent>
            {ordered.map((s) => (
              <SelectItem key={s.id} value={String(s.id)}>
                {s.name ?? s.id}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </Field>

      <Section
        title={t("Out")}
        description={t(
          "Start lists and results in the interchange format the rest of the sport reads. Courses and entries come in on the screens they fill.",
        )}
      >
        {beside ? (
          <Field label={t("Categories in the results")}>
            <Select value={which} onValueChange={setWhich}>
              <SelectTrigger size="sm" className="w-full sm:max-w-sm">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t("Every category")}</SelectItem>
                <SelectItem value="main">{t("The race's own categories")}</SelectItem>
                <SelectItem value="side">{t("The side race: side and unranked categories")}</SelectItem>
              </SelectContent>
            </Select>
          </Field>
        ) : null}
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            disabled={busy !== null || !chosen}
            onClick={() => void exportOne("export_start_list", "start-list.xml")}
          >
            {t("Start list as IOF XML")}
          </Button>
          <Button
            variant="outline"
            disabled={busy !== null || !chosen}
            onClick={() => void exportOne("export_results", which === "side" ? "results-side.xml" : "results.xml", { standings, ...(beside && which !== "all" ? { categories: which } : {}) })}
          >
            {t("Results for MTFSZ, as IOF XML")}
          </Button>
        </div>
        {ordered.length > 1 ? (
          <div className="flex items-center gap-2">
            <Switch id="export-standings" checked={standings} onCheckedChange={setStandings} />
            <Label htmlFor="export-standings" className="text-sm">
              {t("Results with the earlier stages and the overall standings")}
            </Label>
          </div>
        ) : null}
      </Section>

      {ranked ? <WorldRankingExport stageId={chosen} stage={ordered.length > 1 ? ordered.find((s) => String(s.id) === chosen)?.name : null} /> : null}

      {can.record ? (
        <Section
          title={t("The start unit's backup")}
          description={t(
            "What the unit at the start recorded is the only thing that says somebody actually set off. Without it, everybody drawn and not read looks the same — including the ones who went home.",
          )}
        >
          <div>
            <FileButton
              accept=".csv,.txt,text/csv,text/plain"
              disabled={busy !== null || !chosen}
              onFile={(file) => void importPunches(file)}
            >
              {t("Load the punch backup")}
            </FileButton>
          </div>
          {imported ? <p className="text-sm">{imported}</p> : null}
        </Section>
      ) : null}

      <ErrorLine error={error} />
    </div>
  );
}
