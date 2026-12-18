import { useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

import { orderedStages } from "@/lib/stageOrder";

import { useFormatHost } from "../context";
import { ErrorLine, Field, Section, useCollection, useReplaceCollection } from "../common";
import { ALL_STAGES, useDay } from "../day";
import { asDuration } from "../duration";

interface ChaseRow {
  id?: string;
  competitor_id?: string;
  start_seconds?: number;
  chased?: boolean;
}

/**
 * The chasing start for the final stage.
 *
 * The leader starts first and everyone else starts at the time they trail, so the first
 * across the line on the final stage wins. Anyone without a complete series cannot be chased
 * into position and goes off after the chase field, which the row says.
 */
export function Chase() {
  const { api, can, t } = useFormatHost();
  const chase = useCollection<ChaseRow>("chase_starts");
  const stages = useCollection<{ id?: string; name?: string; day?: number }>("stages");
  const competitors = useCollection<{ id?: string; name?: string }>("competitors");
  const replaceWith = useReplaceCollection();
  const [day, setDay] = useDay();
  const [ownFinal, setOwnFinal] = useState("");
  const finalStage = day === ALL_STAGES ? ownFinal : day;
  const [error, setError] = useState<unknown>(null);

  const compute = async () => {
    try {
      const rows = await api.call<unknown[]>("chasing_starts", { final_stage_id: finalStage });
      await replaceWith("chase_starts", chase.items, rows, t("Recalculated the chasing starts"));
      setError(null);
      await chase.reload();
    } catch (err) {
      setError(err);
    }
  };

  const name = (id?: string) => competitors.items.find((c) => c.id === id)?.name ?? id ?? "";
  const ordered = [...chase.items].sort(
    (a, b) => (a.start_seconds ?? 0) - (b.start_seconds ?? 0),
  );

  return (
    <Section
      title={t("Chasing start")}
      description={t(
        "The leader starts first and everyone else starts at the time they trail, so the first across the line on the final stage wins.",
      )}
      actions={
        can.manage ? (
          <div className="flex items-end gap-2">
            <Field label={t("Final stage")}>
              <Select
                value={finalStage}
                onValueChange={day === ALL_STAGES ? setOwnFinal : setDay}
              >
                <SelectTrigger size="sm" className="w-48">
                  <SelectValue placeholder={t("Pick")} />
                </SelectTrigger>
                <SelectContent>
                  {orderedStages(stages.items).map((s) => (
                      <SelectItem key={s.id} value={String(s.id)}>
                        {s.name}
                      </SelectItem>
                    ))}
                </SelectContent>
              </Select>
            </Field>
            <Button onClick={() => void compute()} disabled={!finalStage}>
              {t("Draw chase")}
            </Button>
          </div>
        ) : null
      }
    >
      {ordered.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("No chase drawn yet.")}</p>
      ) : (
        <ul className="grid gap-1">
          {ordered.map((row) => (
            <li
              key={row.competitor_id}
              className="flex items-center gap-3 border-t py-1 text-sm"
            >
              <span className="w-20 font-mono tabular-nums">
                {`+${asDuration(row.start_seconds)}`}
              </span>
              <span className="flex-1">{name(row.competitor_id)}</span>
              {row.chased === false ? (
                <Badge variant="outline">{t("behind the chase")}</Badge>
              ) : null}
            </li>
          ))}
        </ul>
      )}
      <ErrorLine error={error} />
    </Section>
  );
}
