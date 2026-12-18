import { CheckIcon, Loader2Icon, XIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { isLive, useJobs } from "@/api/jobs";

/**
 * One job, where it was started: what it is, how far it has got, and how it ended.
 *
 * The bar's counter (`JobQueueButton`) says *something* is running on every screen; this says
 * so on the screen whose button started it, which is where somebody waits — a draw, a removal,
 * an invented field. Shown until closed, so a failure is not missed by looking away; a job that
 * finished is said once and can be put away.
 */
export function JobProgress({
  eventId,
  jobId,
  onClose,
}: {
  eventId: string;
  jobId: string;
  onClose: () => void;
}) {
  const intl = useIntl();
  const jobs = useJobs(eventId);
  const job = jobs.data?.find((j) => j.id === jobId);
  if (!job) return null;

  const live = isLive(job);
  const failed = job.status === "failed" || job.status === "interrupted";
  const share = job.total > 0 ? Math.min(100, Math.round((job.done / job.total) * 100)) : null;

  return (
    <div
      role="status"
      aria-live="polite"
      className={`flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border px-3 py-2 text-sm ${
        failed ? "border-destructive/40 bg-destructive/5" : "bg-muted/40"
      }`}
    >
      {live ? (
        <Loader2Icon className="size-4 animate-spin text-muted-foreground motion-reduce:animate-none" aria-hidden />
      ) : failed ? (
        <XIcon className="size-4 text-destructive" aria-hidden />
      ) : (
        <CheckIcon className="size-4 text-emerald-600 dark:text-emerald-400" aria-hidden />
      )}
      <span className="font-medium">{job.label}</span>
      {live ? (
        <span className="text-muted-foreground tabular-nums">
          {job.total > 0 ? `${job.done} / ${job.total}` : null}
        </span>
      ) : failed ? (
        <span className="text-destructive">{job.error ?? ""}</span>
      ) : (
        <span className="text-muted-foreground">
          <FormattedMessage defaultMessage="done" description="After a job's label, when it finished" />
        </span>
      )}
      {live && share !== null ? (
        <span className="h-1.5 min-w-24 flex-1 overflow-hidden rounded-full bg-muted" aria-hidden>
          <span className="block h-full bg-primary transition-[width]" style={{ width: `${share}%` }} />
        </span>
      ) : null}
      {!live ? (
        <button
          type="button"
          className="ml-auto cursor-pointer text-muted-foreground hover:text-foreground"
          aria-label={intl.formatMessage({ defaultMessage: "Put away", description: "Closes a finished job's line" })}
          onClick={onClose}
        >
          <XIcon className="size-4" aria-hidden />
        </button>
      ) : null}
    </div>
  );
}
