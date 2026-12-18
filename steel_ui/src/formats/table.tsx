import type { ReactNode } from "react";

import { Badge } from "@/components/ui/badge";

/**
 * The small table a format's own screens are built from.
 *
 * Not `DataGrid`: that is for a *collection* — the server declares its columns, pages it and
 * checks who may edit which cell. These are the tables a format computes rather than stores,
 * where the rows are an answer and there is nothing to edit.
 */

/** One heading: a label, and whether its column is numbers. */
export type Heading = string | { label: string; numeric?: boolean };

export function Table({ head, children }: { head: Heading[]; children?: ReactNode }) {
  return (
    <div className="overflow-x-auto">
      {/* At least the width of the card, and wider when the columns need it, so a narrow
          screen scrolls the table sideways instead of squashing every name onto two lines
          and clipping the status off the end. */}
      <table className="w-max min-w-full border-collapse text-sm">
        <thead>
          <tr className="border-b text-left text-xs uppercase tracking-wide text-muted-foreground">
            {head.map((cell, i) => (
              <th
                key={i}
                className={`py-1.5 pr-3 font-medium ${
                  typeof cell === "object" && cell.numeric ? "text-right" : ""
                }`}
              >
                {typeof cell === "object" ? cell.label : cell}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </div>
  );
}

export function Row({ children, className = "" }: { children?: ReactNode; className?: string }) {
  return <tr className={`border-b last:border-0 hover:bg-muted/40 ${className}`}>{children}</tr>;
}

export function Cell({
  children,
  numeric = false,
  muted = false,
  mono = false,
  className = "",
}: {
  children?: ReactNode;
  numeric?: boolean;
  muted?: boolean;
  mono?: boolean;
  className?: string;
}) {
  return (
    <td
      className={[
        "py-1.5 pr-3 align-middle",
        numeric ? "text-right tabular-nums" : "",
        mono ? "font-mono text-xs" : "",
        muted ? "text-muted-foreground" : "",
        className,
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {children}
    </td>
  );
}

/** Nothing to show, said in a sentence rather than left blank. */
export function Empty({ children }: { children?: ReactNode }) {
  return <p className="text-sm text-muted-foreground">{children}</p>;
}

/**
 * What a result's status is called, and how loudly. `OK` is unmarked — most rows are OK.
 *
 * "RUNNING" is the one worth spelling out: it is not a failure, it is a person who has not
 * come back yet, and reading it as an abbreviation next to DNS and DSQ makes it look like
 * one.
 */
export function StatusBadge({
  status,
  t,
}: {
  status?: string;
  t: (message: string) => string;
}) {
  if (!status || status === "OK") return null;
  const words: Record<string, string> = {
    RUNNING: t("still out"),
    MP: t("mispunch"),
    OT: t("over the time limit"),
    DNF: t("retired"),
    DNS: t("did not start"),
    DSQ: t("disqualified"),
    OOC: t("out of competition"),
    NOTIME: t("no timing"),
  };
  const bad = status === "MP" || status === "DSQ";
  return <Badge variant={bad ? "destructive" : "outline"}>{words[status] ?? status}</Badge>;
}

/** Minutes past the zero hour as `h:mm`, which is how start times are read out loud. */
export function asClock(minute: number | null | undefined): string {
  if (minute == null) return "—";
  return `${Math.floor(minute / 60)}:${String(minute % 60).padStart(2, "0")}`;
}

/** Seconds since midnight as a clock time, for a punch. */
export function timeOfDay(seconds: number | null | undefined): string {
  if (seconds == null) return "—";
  const total = Math.max(0, Math.floor(Number(seconds)));
  return [total / 3600, (total % 3600) / 60, total % 60]
    .map((n) => String(Math.floor(n)).padStart(2, "0"))
    .join(":");
}

/**
 * A file's name off what it is of — `Salgo-Kupa-2026_results.xml` — folded to plain ASCII,
 * which every system a file is sent on to accepts. Empty parts are left out.
 */
export function exportFileName(parts: (string | null | undefined)[], what: string): string {
  const fold = (part: string) =>
    part
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .replace(/[^A-Za-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "");
  return [...parts.map((p) => fold(p ?? "")), what].filter(Boolean).join("_");
}

/** A file the browser saves, rather than XML opened in a tab. */
export function download(name: string, contents: string | Uint8Array, type = "application/xml") {
  const url = URL.createObjectURL(new Blob([contents as BlobPart], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}

/** Shared by the file pickers, which the browser styles unusably by default. */
export const FILE_INPUT_CLASS =
  "block w-full cursor-pointer text-sm file:mr-3 file:cursor-pointer file:rounded-md file:border file:border-input file:bg-background file:px-3 file:py-1.5 file:text-sm";
