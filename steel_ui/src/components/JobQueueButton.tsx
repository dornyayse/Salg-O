import { AlertTriangleIcon, CheckIcon, ListChecksIcon, LoaderIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  type Job,
  isLive,
  useDismissJob,
  useJobs,
  useRetryJob,
} from "@/api/jobs";
import { RelativeTime } from "@/components/RelativeTime";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { cn } from "@/lib/utils";

/**
 * What the server is doing for this event, and how far it has got.
 *
 * # Why it is in the bar
 *
 * The work it reports is no longer happening on the page that asked for it. That is the
 * point of moving it to the server — but it means the page that asked can be closed, and
 * then nothing on screen would account for a hundred and eighty entries appearing. A
 * counter in the bar is on every screen of the event, so wherever somebody is when the
 * work finishes, the answer is in the same place.
 *
 * # What it shows
 *
 * A number while jobs are running, nothing while they are not — an icon that is always
 * lit is an icon nobody looks at. Inside: what each job is, how far, and for the two
 * unhappy endings what to do about it. An interrupted job offers Retry, which runs only
 * the part that never happened.
 */
export function JobQueueButton({ eventId }: { eventId: string }) {
  const intl = useIntl();
  const { data: jobs } = useJobs(eventId);
  const all = jobs ?? [];
  const running = all.filter(isLive);
  const needsAttention = all.filter(
    (job) => job.status === "failed" || job.status === "interrupted",
  );

  // Nothing has ever run on this event: no icon at all rather than an empty one. A
  // control that does nothing is a control somebody presses once and learns to ignore.
  if (all.length === 0) return null;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          // Idle, it is history, and on a phone the bar's room is the event's name's: shown
          // there only while something runs or needs a decision.
          className={cn(
            "relative shrink-0",
            running.length === 0 && needsAttention.length === 0 && "hidden sm:inline-flex",
          )}
          aria-label={intl.formatMessage(
            {
              // An explicit id, and it has to be. The formatjs Vite plugin and the
              // `formatjs extract` CLI generate *different* hashes for an ICU plural —
              // the plugin asked for "IOzhvC" while extraction wrote "c42uJh" — so a
              // generated id leaves the message permanently untranslated, showing the
              // raw id where the label should be. Every other message in this file
              // matches; only the plural does not. Naming it takes the hash out of the
              // argument entirely.
              id: "jobQueue.button",
              defaultMessage:
                "{running, plural, =0 {What the server has been doing} other {# still running}}",
              description: "Label of the job queue button in the event bar",
            },
            { running: running.length },
          )}
        >
          {running.length > 0 ? (
            <LoaderIcon className="size-4 animate-spin" aria-hidden />
          ) : needsAttention.length > 0 ? (
            <AlertTriangleIcon className="size-4 text-amber-600" aria-hidden />
          ) : (
            <ListChecksIcon className="size-4" aria-hidden />
          )}
          {running.length > 0 ? (
            <span className="tabular-nums text-xs">{running.length}</span>
          ) : null}
        </Button>
      </PopoverTrigger>

      <PopoverContent align="end" className="w-80 p-0">
        <p className="border-b px-4 py-3 text-sm font-medium">
          <FormattedMessage
            defaultMessage="What the server is doing"
            description="Heading of the job queue"
          />
        </p>
        <ul className="max-h-80 divide-y overflow-y-auto">
          {all.map((job) => (
            <li key={job.id} className="px-4 py-3">
              <JobRow eventId={eventId} job={job} />
            </li>
          ))}
        </ul>
        <p className="border-t px-4 py-2 text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="This work carries on if you close the page."
            description="Footnote of the job queue explaining that jobs are server-side"
          />
        </p>
      </PopoverContent>
    </Popover>
  );
}

function JobRow({ eventId, job }: { eventId: string; job: Job }) {
  const retry = useRetryJob(eventId);
  const dismiss = useDismissJob(eventId);
  const live = isLive(job);
  // Guarded because a job with nothing in it would divide by zero, and because `done` can
  // briefly exceed a stale `total` between two polls.
  const percent = job.total > 0 ? Math.min(100, Math.round((job.done / job.total) * 100)) : 0;

  return (
    <div className="grid gap-1.5">
      <div className="flex items-baseline justify-between gap-2">
        <span className="min-w-0 flex-1 truncate text-sm font-medium">{job.label}</span>
        <span className="shrink-0 text-xs text-muted-foreground">
          <RelativeTime at={job.finished_at || job.created_at} />
        </span>
      </div>

      {live ? (
        <>
          {/* A bar rather than only a number: at a glance "most of the way" is the
              question being asked, not "how many exactly". */}
          <div className="h-1.5 overflow-hidden rounded-full bg-muted">
            <div
              className="h-full rounded-full bg-primary transition-[width] duration-500"
              style={{ width: `${percent}%` }}
            />
          </div>
          <span className="text-xs tabular-nums text-muted-foreground">
            <FormattedMessage
              defaultMessage="{done} of {total}"
              description="Progress of a running job"
              values={{ done: job.done, total: job.total }}
            />
          </span>
        </>
      ) : job.status === "done" ? (
        <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <CheckIcon className="size-3.5" aria-hidden />
          <FormattedMessage
            defaultMessage="Finished · {total} written"
            description="A job that completed"
            values={{ total: job.total }}
          />
        </span>
      ) : (
        <>
          <span className="text-xs text-amber-700 dark:text-amber-500">
            {job.status === "interrupted" ? (
              <FormattedMessage
                defaultMessage="Stopped after {done} of {total}. The server restarted."
                description="A job interrupted by a restart"
                values={{ done: job.done, total: job.total }}
              />
            ) : (
              <FormattedMessage
                defaultMessage="Stopped after {done} of {total}."
                description="A job that failed partway"
                values={{ done: job.done, total: job.total }}
              />
            )}
          </span>
          {/* The plugin's own words, when it refused something. It is the only thing on
              this panel that says what to actually fix. */}
          {job.error ? (
            <span className="text-xs text-muted-foreground">{job.error}</span>
          ) : null}
        </>
      )}

      {!live ? (
        <div className="flex gap-2 pt-0.5">
          {job.done < job.total ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="h-7 text-xs"
              disabled={retry.isPending}
              loading={retry.isPending}
              onClick={() => retry.mutate(job.id)}
            >
              <FormattedMessage
                defaultMessage="Run the rest"
                description="Button retrying the unfinished part of a job"
              />
            </Button>
          ) : null}
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className={cn("h-7 text-xs text-muted-foreground")}
            disabled={dismiss.isPending}
            loading={dismiss.isPending}
            onClick={() => dismiss.mutate(job.id)}
          >
            <FormattedMessage
              defaultMessage="Dismiss"
              description="Button removing a finished job from the queue"
            />
          </Button>
        </div>
      ) : null}
    </div>
  );
}
