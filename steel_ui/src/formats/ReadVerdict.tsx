import { cn } from "@/lib/utils";

/** How a verdict is coloured: what counts, what does not, and what is waiting for somebody. */
const TONE: Record<string, string> = {
  OK: "border-emerald-600/30 bg-emerald-600/10 text-emerald-800 dark:text-emerald-300",
  OOC: "border-sky-600/30 bg-sky-600/10 text-sky-800 dark:text-sky-300",
  RUNNING: "border-sky-600/30 bg-sky-600/10 text-sky-800 dark:text-sky-300",
  MP: "border-red-600/30 bg-red-600/10 text-red-700 dark:text-red-300",
  DSQ: "border-red-600/30 bg-red-600/10 text-red-700 dark:text-red-300",
  DNF: "border-amber-600/40 bg-amber-500/10 text-amber-800 dark:text-amber-300",
  OT: "border-amber-600/40 bg-amber-500/10 text-amber-800 dark:text-amber-300",
  DNS: "border-amber-600/40 bg-amber-500/10 text-amber-800 dark:text-amber-300",
  NOTIME: "border-amber-600/40 bg-amber-500/10 text-amber-800 dark:text-amber-300",
};
/** Somebody has to say something before this read is anybody's result. */
const WAITING = "border-dashed border-amber-600/60 text-amber-800 dark:text-amber-300";
const QUIET = "border-border text-muted-foreground";
const SETTLED = new Set(["SUPERSEDED", "IGNORED"]);

/**
 * **What a card read came to, at a glance**: the verdict as a coloured mark, and for a
 * mispunch the controls still owed — the two things a finish asks of every card. One mark,
 * drawn the same in the list of reads and at the head of a read's own sheet.
 */
export function ReadVerdict({
  status,
  label,
  missing,
  owedLabel,
  className,
}: {
  /** What the codes beside a mispunch are, in words: their tooltip. */
  owedLabel?: string;
  status: string;
  /** The verdict in words, in the reader's language. */
  label: string;
  /** The controls a mispunch still owes, in course order. */
  missing?: unknown;
  className?: string;
}) {
  const owed = Array.isArray(missing) ? missing.map(String).filter(Boolean) : [];
  const tone = TONE[status] ?? (SETTLED.has(status) ? QUIET : status ? WAITING : QUIET);
  return (
    <span className={cn("inline-flex max-w-full min-w-0 items-center gap-1.5", className)}>
      <span className={cn("truncate rounded-md border px-1.5 py-0.5 text-xs font-medium", tone)}>{label || "—"}</span>
      {status === "MP" && owed.length > 0 ? (
        <span className="truncate font-mono text-xs text-red-700 tabular-nums dark:text-red-300" title={owedLabel}>
          {owed.join(", ")}
        </span>
      ) : null}
    </span>
  );
}
