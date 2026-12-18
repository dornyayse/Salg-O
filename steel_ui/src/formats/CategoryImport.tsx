import { AstroidIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, FormattedNumber, useIntl } from "react-intl";

import { type Backend, apis } from "@/api/client";
import { SAMPLE_COURSE_FILES } from "@/formats/sampleCourses";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";

/** One class the file describes, as the server planned it. Mirrors `PlannedCategory`. */
export interface PlannedCategory {
  name: string;
  existing_id?: string | null;
  /** The existing class chosen for this one by hand, which the server honours over the name. */
  mapped_to?: string | null;
  course: string;
  controls: string[];
  length_metres?: number | null;
  climb_metres?: number | null;
  has_start: boolean;
}

/** Mirrors `steel_event::category_import::ImportPlan`. */
export interface ImportPlan {
  event?: string | null;
  creator?: string | null;
  categories: PlannedCategory[];
  /** The classes the event already has, to map the file's onto. */
  existing?: { id: string; name: string }[];
  /** Which field of the class document the courses land in — see `targets`. */
  controls_field?: string;
  /**
   * Whether this format keeps the file's start code at the head of a class's controls.
   *
   * Said by the server rather than worked out here, because it is the format's answer and
   * this component is shared by all of them. A course that marks no start is a **warning**
   * for a format that arranges its start list from that code, and an ordinary course for a
   * format whose start box has no code at all — mikrosprint, where the clock starts on the
   * card's own START punch. Absent means the old behaviour, which is the first kind.
   */
  start_leads_the_controls?: boolean;
}

/** The choice in a row's class picker that makes a class rather than using one. */
const NEW = "";

/** Mirrors `steel_event::plugin_http::ImportResult`. */
interface ImportResult {
  created: number;
  updated: number;
  courses_created?: number;
  courses_updated?: number;
}

/**
 * Importing classes and their courses from a Purple Pen or OCAD file.
 *
 * This is **host** UI, handed to any plugin whose manifest asks for the
 * `category_import` feature. Reading a course file is the same job in every format
 * steel runs, so it lives here and a plugin renders it where it belongs on its own
 * screen, rather than four bundles each shipping their own.
 *
 * Two steps on purpose. A course file and an event routinely disagree — a class
 * renamed since the courses were drawn, a course with no start marked, classes the
 * planner never heard of — and none of that is safe to resolve automatically. So the
 * file is read into a plan, the plan is shown with what it would create and what it
 * would overwrite, and nothing is written until someone has looked at it.
 */
export function CategoryImport({
  eventId,
  pluginId,
  backend = "online",
  onImported,
  demo = false,
  targets,
  stages,
  stage,
}: {
  eventId: string;
  pluginId: string;
  backend?: Backend;
  onImported?: () => void;
  /** True on a practice event, where invented course files are on offer. */
  demo?: boolean;
  /**
   * Where a file's courses may be put, when the format has more than one place.
   *
   * A mikrosprint class runs one course in the qualification and a different one in the
   * final, and a course planner produces those as two files — so the importer has to ask
   * which one this is. Absent (every other format), the courses go where the manifest says
   * and nothing is asked.
   */
  targets?: { field: string; label: string }[];
  /**
   * The stages the courses may be for, for a format whose courses are documents of their own
   * per stage (multiday): the file becomes that stage's courses, and the classes it names are
   * only created. `stage` is the one chosen to begin with.
   */
  stages?: { id: string; label: string }[];
  stage?: string;
}) {
  const intl = useIntl();
  // Sample files are invented data, so they belong on a practice event and nowhere else.
  // They were behind a super-admin check, which is the wrong axis entirely: it kept them
  // from the club secretary learning the importer and offered them to the one person who
  // does not need them. What they feed is checked by the server exactly as a real upload
  // is, so nothing here is a way round anything.

  const [plan, setPlan] = useState<ImportPlan | null>(null);
  const [target, setTarget] = useState<string | null>(null);
  const chosenTarget = target ?? targets?.[0]?.field ?? null;
  const [pickedStage, setPickedStage] = useState<string | null>(null);
  const chosenStage = pickedStage ?? stage ?? stages?.[0]?.id ?? null;
  const noStage = stages !== undefined && !chosenStage;
  const [skipped, setSkipped] = useState<Set<string>>(new Set());
  // The file's class name → the event's class it goes onto, or NEW. Starts as the server
  // matched by name; changed by hand in the preview.
  const [mapping, setMapping] = useState<Record<string, string>>({});
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<ImportResult | null>(null);

  const base = `/api/events/${eventId}/plugins/${pluginId}/features/category_import`;

  /** Asks the server what this XML would change. Shared by the picker and the samples. */
  const planFrom = async (xml: string) => {
    setBusy(true);
    setDone(null);
    try {
      const { data } = await apis[backend].post<ImportPlan>(`${base}/plan`, {
        xml,
      });
      setPlan(data);
      setSkipped(new Set());
      setMapping(Object.fromEntries(data.categories.map((c) => [c.name, c.existing_id ?? NEW])));
      setError(null);
    } catch (e) {
      setPlan(null);
      setError(e);
    } finally {
      setBusy(false);
    }
  };

  const read = async (file: File | undefined) => {
    if (!file) return;
    await planFrom(await file.text());
  };

  const chosen = (plan?.categories ?? []).filter((c) => !skipped.has(c.name));
  const existing = plan?.existing ?? [];
  const targetOf = (c: PlannedCategory) => mapping[c.name] ?? c.existing_id ?? NEW;
  // Which of the event's classes a ticked row already goes onto, so no two go onto one.
  const takenBy = new Map<string, string>();
  for (const c of chosen) if (targetOf(c) !== NEW) takenBy.set(targetOf(c), c.name);
  const created = chosen.filter((c) => targetOf(c) === NEW).length;
  // The event's classes this file says nothing about — kept as they are, and worth seeing.
  const missing = existing.filter((e) => !takenBy.has(e.id));

  const write = async () => {
    if (!plan || chosen.length === 0 || noStage) return;
    setBusy(true);
    try {
      const { data } = await apis[backend].post<ImportResult>(`${base}/apply`, {
        ...plan,
        categories: chosen.map((c) => {
          const to = targetOf(c);
          return to === NEW
            ? { ...c, existing_id: null, mapped_to: null }
            : { ...c, existing_id: to, mapped_to: to };
        }),
        // Only sent where the format offers a choice; otherwise the manifest decides and
        // the request looks exactly as it did before this existed.
        controls_field: chosenTarget ?? undefined,
        stage_id: stages ? chosenStage : undefined,
      });
      setDone(data);
      setPlan(null);
      setError(null);
      onImported?.();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };

  const toggle = (name: string) =>
    setSkipped((current) => {
      const next = new Set(current);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });

  // Only worth saying where the head of the list is going to be treated as a start box. Where
  // it is not, a file marking no start is simply a file describing a course.
  const startLeads = plan?.start_leads_the_controls !== false;
  const missingStart = startLeads
    ? chosen.filter((c) => !c.has_start).length
    : 0;

  return (
    <div className="grid gap-3">
      <div className="grid gap-1.5">
        <label
          className="text-sm font-medium"
          htmlFor={`course-file-${pluginId}`}
        >
          <FormattedMessage
            defaultMessage="Course file"
            description="Label of the IOF course-file picker"
          />
        </label>
        <input
          id={`course-file-${pluginId}`}
          type="file"
          accept=".xml,text/xml,application/xml"
          disabled={busy}
          onChange={(e) => {
            read(e.currentTarget.files?.[0]);
            // Cleared so choosing the same file twice fires `change` again — a
            // re-export under the same name is exactly when someone re-imports.
            e.currentTarget.value = "";
          }}
          className="block w-full cursor-pointer text-sm file:mr-3 file:cursor-pointer file:rounded-md file:border file:border-input file:bg-background file:px-3 file:py-1.5 file:text-sm"
        />
        <p className="text-xs text-muted-foreground">
          {stages ? (
            <FormattedMessage
              defaultMessage="IOF XML as Purple Pen and OCAD export it. Each course of the file becomes a course of the stage, with its classes on it and without the start; a class this event lacks is added."
              description="Help text under the course-file picker, for courses kept per stage"
            />
          ) : (
            <FormattedMessage
              defaultMessage="IOF XML as Purple Pen and OCAD export it. Each class takes its course's controls; a class this event already has keeps everything else about it."
              description="Help text under the course-file picker"
            />
          )}
        </p>
      </div>

      {/* Invented course files, on a demo event, for anybody who may add a class.
          They were super-admin-only, which meant the one person who did not need them
          could reach them and the club secretary learning the importer could not. They
          are made-up data, so they stay off a real race entirely. */}
      {demo ? <SampleFiles busy={busy} onPick={planFrom} /> : null}

      {error ? <RequestError error={error} /> : null}

      {done && stages ? (
        <p className="rounded-md border border-emerald-600/40 bg-emerald-600/10 px-3 py-2 text-sm">
          <FormattedMessage
            id="import.courses.result"
            defaultMessage="{courses, plural, one {# course added} other {# courses added}}, {changed, plural, one {# updated} other {# updated}}{created, plural, =0 {} one {; # new class} other {; # new classes}}."
            description="Result line after a course file was imported as one stage's courses"
            values={{
              courses: done.courses_created ?? 0,
              changed: done.courses_updated ?? 0,
              created: done.created,
            }}
          />
        </p>
      ) : done ? (
        <p className="rounded-md border border-emerald-600/40 bg-emerald-600/10 px-3 py-2 text-sm">
          <FormattedMessage
            id="import.result"
            defaultMessage="{created, plural, =0 {} one {# class added} other {# classes added}}{both, select, yes {, } other {}}{updated, plural, =0 {} one {# class updated} other {# classes updated}}."
            description="Result line after a course file was imported"
            values={{
              created: done.created,
              updated: done.updated,
              both: done.created > 0 && done.updated > 0 ? "yes" : "no",
            }}
          />
        </p>
      ) : null}

      {plan ? (
        <div className="grid gap-3 rounded-md border p-3">
          <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-sm">
            <span className="font-medium">
              <FormattedMessage
                id="import.classes.count"
                defaultMessage="{count, plural, one {# class in this file} other {# classes in this file}}"
                description="Heading of the import preview"
                values={{ count: plan.categories.length }}
              />
            </span>
            {plan.creator ? (
              <span className="text-xs text-muted-foreground">
                {plan.creator}
              </span>
            ) : null}
            {plan.event ? (
              <span className="text-xs text-muted-foreground">
                {plan.event}
              </span>
            ) : null}
          </div>
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              id="import.mapping.summary"
              defaultMessage="{created, plural, one {# new class} other {# new classes}}, {matched, plural, one {# onto a class of this event} other {# onto classes of this event}}, {missing, plural, one {# class of this event not in the file} other {# classes of this event not in the file}}."
              description="Summary of how the classes of a course file map onto the event's"
              values={{ created, matched: chosen.length - created, missing: missing.length }}
            />
          </p>

          {missingStart > 0 ? (
            <p className="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs">
              <FormattedMessage
                id="import.no.start.warning"
                defaultMessage="{count, plural, one {# course marks no start control} other {# courses mark no start control}}, so their first code is being read as the start. Check those before importing."
                description="Warning shown when a course file marks no start control"
                values={{ count: missingStart }}
              />
            </p>
          ) : null}

          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-sm">
              <thead>
                <tr className="border-b text-left text-[0.7rem] uppercase tracking-wide text-muted-foreground">
                  <th className="w-8 py-1.5 pr-2 font-medium" />
                  <th className="py-1.5 pr-3 font-medium">
                    <FormattedMessage
                      defaultMessage="Class"
                      description="Import preview column: class name"
                    />
                  </th>
                  <th className="py-1.5 pr-3 font-medium">
                    <FormattedMessage
                      defaultMessage="In this event"
                      description="Import preview column: the event's class a class of the file goes onto"
                    />
                  </th>
                  <th className="py-1.5 pr-3 font-medium">
                    <FormattedMessage
                      defaultMessage="Course"
                      description="Import preview column: course name"
                    />
                  </th>
                  <th className="py-1.5 pr-3 font-medium">
                    <FormattedMessage
                      defaultMessage="Controls"
                      description="Import preview column: the control codes"
                    />
                  </th>
                  <th className="py-1.5 pr-3 text-right font-medium">
                    <FormattedMessage
                      defaultMessage="Length"
                      description="Import preview column: course length"
                    />
                  </th>
                </tr>
              </thead>
              <tbody>
                {plan.categories.map((category) => {
                  const included = !skipped.has(category.name);
                  const to = targetOf(category);
                  const isNew = to === NEW;
                  return (
                    <tr
                      key={category.name}
                      className={`border-b last:border-b-0 ${included ? "" : "opacity-45"} ${
                        included && isNew ? "bg-emerald-500/10" : ""
                      }`}
                    >
                      <td className="py-1.5 pr-2">
                        <input
                          type="checkbox"
                          className="cursor-pointer"
                          checked={included}
                          onChange={() => toggle(category.name)}
                          aria-label={intl.formatMessage(
                            {
                              defaultMessage: "Import {name}",
                              description:
                                "Checkbox label for one row of the import preview",
                            },
                            { name: category.name },
                          )}
                        />
                      </td>
                      <td className="py-1.5 pr-3 font-medium">
                        {category.name}
                      </td>
                      <td className="py-1.5 pr-3">
                        <div className="flex items-center gap-1.5">
                          <select
                            className="h-8 max-w-[11rem] rounded-md border border-input bg-background px-2 text-sm"
                            value={to}
                            disabled={!included}
                            onChange={(e) => {
                              const value = e.currentTarget.value;
                              setMapping((current) => ({ ...current, [category.name]: value }));
                            }}
                            aria-label={intl.formatMessage(
                              {
                                defaultMessage: "Class of this event for {name}",
                                description: "Label of the class picker on one row of the import preview",
                              },
                              { name: category.name },
                            )}
                          >
                            {/* A row the server matched — by name, or by a name the class was
                                given in an earlier file — is that class; the server would match
                                it again rather than make a second one. */}
                            {category.existing_id ? null : (
                              <option value={NEW}>
                                {intl.formatMessage(
                                  {
                                    defaultMessage: "New class: {name}",
                                    description: "Picker choice that creates the file's class in the event",
                                  },
                                  { name: category.name },
                                )}
                              </option>
                            )}
                            {existing.map((e) => {
                              const other = takenBy.get(e.id);
                              return (
                                <option key={e.id} value={e.id} disabled={other !== undefined && other !== category.name}>
                                  {other !== undefined && other !== category.name
                                    ? intl.formatMessage(
                                        {
                                          defaultMessage: "{name} (taken by {other})",
                                          description: "Picker choice for an event class another row already goes onto",
                                        },
                                        { name: e.name, other },
                                      )
                                    : e.name}
                                </option>
                              );
                            })}
                          </select>
                          {isNew ? (
                            <Badge className="bg-emerald-600 text-white hover:bg-emerald-600">
                              <FormattedMessage
                                defaultMessage="new"
                                description="Badge: this import creates a class"
                              />
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td className="py-1.5 pr-3 text-muted-foreground">
                        {category.course}
                      </td>
                      <td className="max-w-[22rem] truncate py-1.5 pr-3 font-mono text-xs">
                        {!startLeads || category.has_start ? null : (
                          <Badge
                            variant="outline"
                            className="mr-1.5 align-middle text-[0.65rem]"
                          >
                            <FormattedMessage
                              defaultMessage="no start"
                              description="Badge on a course whose file marked no start control"
                            />
                          </Badge>
                        )}
                        {category.controls.slice(!startLeads && category.has_start ? 1 : 0).join(" ")}
                      </td>
                      <td className="py-1.5 pr-3 text-right tabular-nums text-muted-foreground">
                        {category.length_metres ? (
                          <FormattedNumber
                            value={category.length_metres / 1000}
                            maximumFractionDigits={1}
                            minimumFractionDigits={1}
                          />
                        ) : (
                          "—"
                        )}
                        {category.length_metres ? " km" : null}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {missing.length > 0 ? (
            <div className="grid gap-1.5 rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-xs">
              <p className="font-medium">
                <FormattedMessage
                  id="import.missing.classes"
                  defaultMessage="{count, plural, one {# class of this event is not in the file} other {# classes of this event are not in the file}}"
                  description="Heading of the list of event classes a course file does not mention"
                  values={{ count: missing.length }}
                />
              </p>
              <p className="text-muted-foreground">
                {stages ? (
                  <FormattedMessage
                    defaultMessage="This file gives them no course on the stage. Put a class of the file onto one of them above if it is the same class under another name."
                    description="What happens to event classes a per-stage course file does not mention"
                  />
                ) : (
                  <FormattedMessage
                    defaultMessage="Nothing about them changes. Put a class of the file onto one of them above if it is the same class under another name."
                    description="What happens to event classes a course file does not mention"
                  />
                )}
              </p>
              <div className="flex flex-wrap gap-1">
                {missing.map((e) => (
                  <Badge key={e.id} variant="outline" className="border-amber-500/70 bg-amber-500/15">
                    {e.name}
                  </Badge>
                ))}
              </div>
            </div>
          ) : null}

          {/* Which round this file is the course for. Asked here rather than before the
              file is read, because the plan on screen is what tells somebody which of the
              two they are looking at. */}
          {targets && targets.length > 1 ? (
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <span className="text-muted-foreground">
                <FormattedMessage
                  defaultMessage="These courses are for"
                  description="Label of the round chooser in the course importer"
                />
              </span>
              {targets.map((option) => (
                <label key={option.field} className="flex cursor-pointer items-center gap-1.5">
                  <input
                    type="radio"
                    className="size-4 accent-primary"
                    checked={chosenTarget === option.field}
                    onChange={() => setTarget(option.field)}
                  />
                  {option.label}
                </label>
              ))}
            </div>
          ) : null}

          {/* Which stage this file is the courses of. Asked beside the plan for the same
              reason as the round above: a second day's file looks like the first's. */}
          {stages && stages.length > 1 ? (
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <span className="text-muted-foreground">
                <FormattedMessage
                  defaultMessage="These courses are for the stage"
                  description="Label of the stage chooser in the course importer"
                />
              </span>
              {stages.map((option) => (
                <label key={option.id} className="flex cursor-pointer items-center gap-1.5">
                  <input
                    type="radio"
                    className="size-4 accent-primary"
                    checked={chosenStage === option.id}
                    onChange={() => setPickedStage(option.id)}
                  />
                  {option.label}
                </label>
              ))}
            </div>
          ) : null}
          {noStage ? (
            <p className="text-sm text-destructive">
              <FormattedMessage
                defaultMessage="Add a stage first: a course belongs to a stage."
                description="Shown by the course importer when the event has no stage yet"
              />
            </p>
          ) : null}

          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              onClick={write}
              disabled={busy || chosen.length === 0 || noStage}
            >
              <FormattedMessage
                id="import.submit"
                defaultMessage="Import {count, plural, one {# class} other {# classes}}"
                description="Button applying the course import"
                values={{ count: chosen.length }}
              />
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setPlan(null)}
              disabled={busy}
            >
              <FormattedMessage
                defaultMessage="Cancel"
                description="Button discarding an import preview"
              />
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}

/**
 * Invented course files, offered to super admins.
 *
 * Each one goes through the same `/plan` request a real upload does, so what they prove
 * about the importer is true of a real file. They exist because testing this otherwise
 * means opening a course planner and drawing courses, which nobody does to check a
 * button — so in practice the path would go untested.
 */
function SampleFiles({
  busy,
  onPick,
}: {
  busy: boolean;
  onPick: (xml: string) => void | Promise<void>;
}) {
  return (
    <div className="grid gap-2 rounded-md border border-dashed border-demo px-3 py-2.5">
      <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
        <span className="flex items-center gap-1.5 text-sm font-medium text-demo">
          <AstroidIcon className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Sample course files"
            description="Heading of the invented course files offered to super admins"
          />
        </span>
        <span className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Made-up courses, for trying the importer without a file from a course planner."
            description="Explains who sees the sample course files and why they exist"
          />
        </span>
      </div>
      <div className="flex flex-wrap gap-2">
        {SAMPLE_COURSE_FILES.map((sample) => (
          <Button
            key={sample.id}
            type="button"
            size="sm"
            variant="demo"
            disabled={busy}
            title={sample.description}
            onClick={() => onPick(sample.xml)}
          >
            {sample.label}
          </Button>
        ))}
      </div>
    </div>
  );
}
