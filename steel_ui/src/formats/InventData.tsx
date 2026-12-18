import { JobProgress } from "@/components/JobProgress";
import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { FormattedMessage, useIntl } from "react-intl";

import { type Backend, apis } from "@/api/client";
import { useEvent } from "@/api/events";
import { useJobs, useStartJob } from "@/api/jobs";
import type { PluginSummary } from "@/api/plugins";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/** The two functions this panel drives. A plugin gets the panel by declaring them. */
const INVENT_ENTRIES = "invent_entries";
const INVENT_PUNCHES = "invent_punches";

/** Whether this plugin can invent a field, i.e. whether the panel has anything to do. */
export function canInventData(plugin: PluginSummary): boolean {
  const names = new Set((plugin.manifest.functions ?? []).map((f) => f.name));
  return names.has(INVENT_ENTRIES) || names.has(INVENT_PUNCHES);
}

/**
 * Inventing a field to run the event on, for testing the flow end to end.
 *
 * Host UI, offered to any plugin that declares `invent_entries` / `invent_punches` —
 * keyed off the declaration and never off which plugin this is, so a second format that
 * wants a test field writes two script functions and gets this for free.
 *
 * **Nothing here is a shortcut.** The work is done by the server (`steel_event::jobs`),
 * which writes every entry through the ordinary plugin data path, so the plugin's
 * `validate` runs on every one; the cards go through the same readouts funnel steel_app
 * posts real SI reads to. Ranking them is then the plugin's own `compute_results` against
 * those cards. What this replaces is the twenty minutes of typing before the interesting
 * half of the flow starts — not any of the code under test.
 *
 * This panel asks and then lets go. It used to run the loop itself, and a reload halfway
 * through left half a field entered; the queue in the event bar is where it is watched
 * now, and it survives the page being closed.
 *
 * Super admins only. Invented runners in a real event's entry list would be somewhere
 * between confusing and a published start list with people in it who do not exist.
 */
/**
 * One parameter: a label, a bounded number, and a line saying what it does.
 *
 * The hint is the point. A demo tool whose fields are unexplained numbers gets used at its
 * defaults forever, and the defaults cannot suit both somebody trying a start list of
 * forty and somebody testing what two thousand entries do to the results screen.
 *
 * **Defined here rather than inside `InventData`.** A component declared in another
 * component's body is a *new type* on every render, so React unmounts the old one and
 * mounts a fresh input — which loses the caret after every single keystroke. It looked
 * like the field was rejecting input; it was being replaced.
 */
function Parameter({
  id,
  label,
  hint,
  value,
  onChange,
  min,
  max,
}: {
  id: string;
  label: React.ReactNode;
  hint: React.ReactNode;
  value: string;
  onChange: (next: string) => void;
  min: number;
  max: number;
}) {
  return (
    <div className="grid gap-1">
      <Label htmlFor={id} className="text-xs">
        {label}
      </Label>
      <Input
        id={id}
        type="number"
        min={min}
        max={max}
        value={value}
        onChange={(e) => onChange(e.currentTarget.value)}
        className="h-9"
      />
      <span className="text-[11px] leading-tight text-muted-foreground">{hint}</span>
    </div>
  );
}

export function InventData({
  eventId,
  pluginId,
  plugin,
  backend = "online",
  onInvented,
  demo = false,
}: {
  eventId: string;
  pluginId: string;
  plugin: PluginSummary;
  backend?: Backend;
  onInvented?: () => void;
  /** True on a practice event, where anybody with a role may invent a field. */
  demo?: boolean;
}) {
  const intl = useIntl();

  const [count, setCount] = useState("60");
  const [busy, setBusy] = useState<null | "entries" | "punches">(null);
  const [error, setError] = useState<unknown>(null);
  const [done, setDone] = useState<string | null>(null);
  // The job just started, followed here as well as in the bar (`JobProgress`).
  const [shownJob, setShownJob] = useState<string | null>(null);
  // Closed when the job has finished rather than when it started, so the progress line is seen
  // and a failure is not closed away with the dialog.
  const activeStage = useEvent(eventId).data.active_stage ?? null;
  const jobs = useJobs(shownJob ? eventId : "");
  const finished = jobs.data?.find((j) => j.id === shownJob)?.status === "done";
  useEffect(() => {
    if (finished) onInvented?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, when it finishes
  }, [finished]);

  const has = (name: string) => (plugin.manifest.functions ?? []).some((f) => f.name === name);
  const startJob = useStartJob(eventId, backend);

  /**
   * Where this format keeps its classes.
   *
   * From the manifest rather than assumed: the bundle that declares a course import names
   * the collection it imports into, and that is the same collection a competitor is entered
   * in. A format that declares neither gets no list and the old behaviour — a number of
   * classes to invent — which is right, because there is nothing to tick.
   */
  const categoryCollection =
    (plugin.manifest.host_features ?? []).find((f) => f.kind === "category_import")?.collection ??
    ((plugin.manifest.collections ?? []).some((c) => c.name === "categories")
      ? "categories"
      : null);

  const categories = useQuery({
    queryKey: ["invent-categories", backend, eventId, pluginId, categoryCollection],
    enabled: Boolean(categoryCollection) && demo,
    queryFn: async () => {
      const { data } = await apis[backend].get<{ id: string; name?: string }[]>(
        `/api/events/${eventId}/plugins/${pluginId}/data/${categoryCollection}`,
      );
      return (data ?? []).filter((c: { id?: string }) => typeof c.id === "string");
    },
  });

  // Every class, until somebody says otherwise: the common case is "fill the whole event",
  // and a panel that starts with nothing ticked makes that the tedious case.
  const [chosen, setChosen] = useState<string[] | null>(null);
  const available = categories.data ?? [];
  const picked = chosen ?? available.map((c) => c.id);

  // Demo events only, and the mount has already decided that. Re-deciding it here, and
  // getting it wrong, is how the demo flag shipped with its main feature invisible to
  // exactly the people it was built for.
  if (!demo) return null;

  /**
   * Asks the **server** for a field, and stops caring what happens next.
   *
   * This used to be a hundred and eighty POSTs from this component, and a reload halfway
   * through left half a field entered with nothing on screen admitting it. Now one request
   * queues the work and the queue in the event bar reports it — which is why there is no
   * spinner here that has to survive anything.
   */
  const inventEntries = async () => {
    const wanted = Number.parseInt(count, 10);
    if (!Number.isFinite(wanted) || wanted < 1) {
      setError(
        new Error(
          intl.formatMessage({
            defaultMessage: "Enter how many entries to invent.",
            description: "Validation on the invented-entries count",
          }),
        ),
      );
      return;
    }
    setBusy("entries");
    setError(null);
    setDone(null);
    try {
      const job = await startJob.mutateAsync({
        kind: "invent",
        plugin_id: pluginId,
        function: INVENT_ENTRIES,
        input: {
          count: wanted,
          // Only when the event has no classes at all: then there is nothing to choose
          // from and the plugin invents a programme to enter the field into.
          category_count: available.length === 0 ? 40 : undefined,
          // Which classes the field goes into. Omitted when every one is ticked, so the
          // plugin sees the same input as before rather than a list that happens to name
          // all of them.
          category_ids:
            available.length > 0 && picked.length < available.length ? picked : undefined,
          // A different demo each time. The script is pure and has no clock of its own,
          // so the randomness has to be handed to it — without this every practice event
          // would have the same classes and the same field.
          seed: Date.now() % 1000000,
          // Birth dates are invented to fit the class, which needs this year — for the same
          // reason: the plugin has no clock.
          year: new Date().getFullYear(),
        },
        label: intl.formatMessage(
          {
            defaultMessage: "Inventing {count} entries",
            description: "Label of the invented-entries job, shown in the queue",
          },
          { count: wanted },
        ),
      });
      setShownJob(job.id);
      // A change queued for the machine running the race is not a job here: nothing to follow.
      if (job.queued_change) onInvented?.();
      setDone(
        intl.formatMessage({
          defaultMessage:
            "The server is entering them. Watch the queue in the bar above; you can leave this page.",
          description: "Result of asking for invented entries",
        }),
      );
    } catch (e) {
      setError(e);
    } finally {
      setBusy(null);
    }
  };

  /**
   * Asks the server for the cards a whole round's drawn field would hand in.
   *
   * Three formats have declared `invent_punches` for a long time and nothing could call it:
   * the constant naming it was read once, to decide whether to draw this panel at all, and
   * the button was never here. So the only way to fill a round was the invented station, one
   * card at a time at seven-second intervals — which is a fine rehearsal of a finish and a
   * poor way to get to the results screen with a field in it.
   *
   * Which round it fills is the format's business and it is not asked here: a series takes
   * the first round still holding somebody unread, so pressing this twice fills both.
   */
  const inventPunches = async () => {
    setBusy("punches");
    setError(null);
    setDone(null);
    try {
      const job = await startJob.mutateAsync({
        kind: "invent",
        plugin_id: pluginId,
        function: INVENT_PUNCHES,
        // The round the card reads go into now — what the button says it invents. Left to the
        // format, it guessed the first round still owed a read, and a round with a non-starter
        // is owed one for ever: it was invented again and again, every card a duplicate.
        input: { seed: Date.now() % 1000000, ...(activeStage ? { stage_id: activeStage } : {}) },
        label: intl.formatMessage({
          defaultMessage: "Inventing the cards a round would read",
          description: "Queue label while invented card reads are being made",
        }),
      });
      setShownJob(job.id);
      // A change queued for the machine running the race is not a job here: nothing to follow.
      if (job.queued_change) onInvented?.();
      setDone(
        intl.formatMessage({
          defaultMessage:
            "The server is reading them in. Watch the queue in the bar above; you can leave this page.",
          description: "Result of asking for invented card reads",
        }),
      );
    } catch (e) {
      setError(e);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="grid gap-3 rounded-md border border-dashed p-3">
      <div>
        <p className="text-sm font-medium">
          <FormattedMessage
            defaultMessage="Invented test data"
            description="Heading of the invented-data panel"
          />
        </p>
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="On a demo event anybody with a role sees this; elsewhere only a global administrator does. Invented entries and card reads go through the same checks as real ones, so what they prove is real — but they are not real people, which is why a demo event can never be published."
            description="Explains who sees the invented-data panel and what it is for"
          />
        </p>
      </div>

      {has(INVENT_ENTRIES) ? (
        <div className="grid gap-2 border-t pt-3">
          <div className="grid gap-3">
            <Parameter
              id="invent-count"
              min={1}
              max={10000}
              value={count}
              onChange={setCount}
              label={
                <FormattedMessage
                  defaultMessage="How many entries"
                  description="Label of the invented-entry count field"
                />
              }
              hint={
                <FormattedMessage
                  defaultMessage="1 to 10,000. Sixty fills a start list; a few thousand is what a championship looks like."
                  description="Hint under the invented-entry count"
                />
              }
            />
          </div>

          {/* Which classes the field goes into. A list of the event's own rather than a
              number, because "how many classes" was a question about a programme that
              already exists — and the answer somebody wanted was "these three". */}
          {available.length > 0 ? (
            <div className="grid gap-1.5">
              <div className="flex items-center justify-between gap-2">
                <Label className="text-xs">
                  <FormattedMessage
                    defaultMessage="Which classes"
                    description="Label of the class picker in the invented-data panel"
                  />
                </Label>
                <div className="flex items-center gap-2 text-xs">
                  <button
                    type="button"
                    className="text-muted-foreground underline"
                    onClick={() => setChosen(available.map((c) => c.id))}
                  >
                    <FormattedMessage
                      defaultMessage="Select all"
                      description="Ticks every class in the invented-data panel"
                    />
                  </button>
                  <button
                    type="button"
                    className="text-muted-foreground underline"
                    onClick={() => setChosen([])}
                  >
                    <FormattedMessage
                      defaultMessage="Clear"
                      description="Unticks every class in the invented-data panel"
                    />
                  </button>
                </div>
              </div>
              <div className="max-h-40 overflow-y-auto rounded-md border p-1">
                {available.map((category) => (
                  <label
                    key={category.id}
                    className="flex cursor-pointer items-center gap-2 rounded-sm px-1.5 py-1 text-sm hover:bg-accent hover:text-accent-foreground"
                  >
                    <input
                      type="checkbox"
                      className="size-4 shrink-0 accent-primary"
                      checked={picked.includes(category.id)}
                      onChange={() =>
                        setChosen(
                          picked.includes(category.id)
                            ? picked.filter((id) => id !== category.id)
                            : [...picked, category.id],
                        )
                      }
                    />
                    <span className="min-w-0 flex-1 truncate">
                      {category.name ?? category.id}
                    </span>
                  </label>
                ))}
              </div>
            </div>
          ) : null}

          <div>
            <Button
              variant="outline"
              disabled={busy !== null || (available.length > 0 && picked.length === 0)}
              onClick={inventEntries}
            >
              <FormattedMessage
                defaultMessage="Invent entries"
                description="Button that creates invented competitors"
              />
            </Button>
          </div>
        </div>
      ) : null}

      {has(INVENT_PUNCHES) ? (
        <div className="grid gap-2 border-t pt-3">
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="The cards everybody drawn into a round would hand in — clean runs, mispunches and retirements in the proportions the format uses. They go through the same route a station's reads do, so the results that come out are the real computation."
              description="Explains the invented card reads button"
            />
          </p>
          <div>
            <Button variant="outline" disabled={busy !== null} onClick={inventPunches}>
              <FormattedMessage
                defaultMessage="Invent a round of card reads"
                description="Button that creates invented card reads for a round"
              />
            </Button>
          </div>
        </div>
      ) : null}

      {done ? <p className="text-sm text-muted-foreground">{done}</p> : null}
      {shownJob ? <JobProgress eventId={eventId} jobId={shownJob} onClose={() => setShownJob(null)} /> : null}
      {error ? <RequestError error={error} /> : null}
    </div>
  );
}
