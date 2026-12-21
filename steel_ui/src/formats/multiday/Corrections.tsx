import { Link, useParams } from "@tanstack/react-router";
import { ArrowLeftIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { useEvent } from "@/api/events";
import { changedHighlight, SaveBar } from "@/components/DraftSave";
import { RequestError } from "@/components/RequestError";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useLeaveGuard } from "@/components/useLeaveGuard";
import { eventParams } from "@/lib/eventLinks";
import { stageDate } from "@/lib/stageOrder";
import { cn } from "@/lib/utils";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import type { RoundDoc } from "../roundAnswers";
import { CORRECTIONS } from "./correctionFields";

const words = (value: string) => value.split(/[\s,;]+/).filter(Boolean);

/**
 * **What went wrong in one stage on the day**, at `stage/stages/{stage}/settings`: work for the
 * finish, so a page of its own and not among the race's settings, which hold the rest of a stage.
 * A draft: nothing applies until "Save".
 */
export function Corrections() {
  const { api, event, t, can } = useFormatHost();
  const stages = useCollection<RoundDoc>("stages");
  const { data: summary } = useEvent(event.id);
  const { itemId } = useParams({ strict: false }) as { itemId?: string };
  const stage = stages.items.find((one) => one.id === itemId);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const stored = (key: string) => (Array.isArray(stage?.[key]) ? (stage[key] as unknown[]).join(" ") : "");
  const changed = (key: string) => key in draft && words(draft[key]).join(" ") !== stored(key);
  const dirty = Object.keys(draft).some(changed);
  useLeaveGuard(dirty);

  if (!stage) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="This competition has no such round."
          description="Round settings page for a round id that is not there"
        />
      </p>
    );
  }

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const raceDate = summary.schema?.config?.start_date;
      const { id: _id, day: _day, ...doc } = stage;
      await api.update("stages", stage.id ?? "", {
        ...doc,
        date: stageDate(stage, typeof raceDate === "string" ? raceDate : undefined),
        ...Object.fromEntries(Object.keys(draft).filter(changed).map((key) => [key, words(draft[key])])),
      });
      setDraft({});
    } catch (caught) {
      setError(caught);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="grid gap-4">
      <Link to="/events/$eventId/settings" params={eventParams(event)} className="inline-flex items-center gap-1 justify-self-start text-sm text-muted-foreground hover:text-foreground">
        <ArrowLeftIcon className="size-4" aria-hidden />
        {t("Settings")}
      </Link>
      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="Corrections on the day: {stage}" description="Heading over a stage's corrections: failed controls, clocks, legs that do not count" values={{ stage: stage.name || stage.date }} />
          </CardTitle>
          <CardDescription>
            <FormattedMessage defaultMessage="For every card in the stage. Separate several with a space." description="Under the heading over a stage's corrections" />
          </CardDescription>
        </CardHeader>
        <CardContent>
          <fieldset disabled={!can.manage || saving} className="grid min-w-0 gap-4 sm:grid-cols-2">
            {CORRECTIONS.map(({ key, label, hint }) => (
              <div key={key} className={cn("-mx-2 grid min-w-0 content-start gap-2 rounded-md p-2", changedHighlight(changed(key)))}>
                <Label htmlFor={`stage-${key}`}>{t(label)}</Label>
                <Input id={`stage-${key}`} value={draft[key] ?? stored(key)} placeholder={hint} onChange={(e) => {
                    const { value } = e.currentTarget;
                    setDraft((d) => ({ ...d, [key]: value }));
                  }}
                />
              </div>
            ))}
          </fieldset>
        </CardContent>
      </Card>
      {error ? <RequestError error={error} /> : null}
      {can.manage ? <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setDraft({})} /> : null}
    </div>
  );
}
