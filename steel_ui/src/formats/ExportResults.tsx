import { DownloadIcon } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/menu";
import { type Cell, csv, xlsx } from "@/lib/xlsx";

import { useFormatHost } from "./context";
import { behindOf, type PublicRowData, resultOf } from "./ResultsBoard";
import { statusWord } from "./statusWord";
import { download, exportFileName } from "./table";

/**
 * The board as a spreadsheet — CSV, or an Excel workbook — for whoever is going to sort it,
 * mail it on or paste it into the club's own table. The same `public_view` the board reads, so
 * the file says what the screen says, every class, in the board's order.
 */
export function ExportResults({
  stage,
  params,
  title,
}: {
  /** The published stage the board shows. */
  stage: string;
  /** What else the board sent with it — a series' round. */
  params?: Record<string, string>;
  /** What the file is of, for its name: the round, or the standings. */
  title: string;
}) {
  const { api, event, t } = useFormatHost();
  const [busy, setBusy] = useState(false);

  const table = async (): Promise<Cell[][]> => {
    const view = await api.call<{ classes?: { id?: string; name?: string }[]; rows?: PublicRowData[] }>(
      "public_view",
      { stage, ...(params ?? {}) },
    );
    const classes = view.classes ?? [];
    const order = new Map(classes.map((c, i) => [String(c.id ?? ""), i]));
    const name = new Map(classes.map((c) => [String(c.id ?? ""), c.name ?? ""]));
    const rows = [...(view.rows ?? [])]
      .map((row, i) => ({ row, i }))
      .sort(
        (a, b) =>
          (order.get(String(a.row.class_id ?? "")) ?? 1e9) - (order.get(String(b.row.class_id ?? "")) ?? 1e9) ||
          a.i - b.i,
      )
      .map(({ row }) => row);
    return [
      [t("Class"), t("Place"), t("Name"), t("Club"), t("Time"), t("Behind"), t("Status")],
      ...rows.map((row) => [
        name.get(String(row.class_id ?? "")) ?? "",
        row.place ?? null,
        row.name ?? "",
        row.club ?? "",
        row.time_seconds == null ? "" : resultOf(row),
        behindOf(row),
        row.place == null && row.status ? statusWord(row.status, t) : "",
      ]),
    ];
  };

  const save = async (kind: "csv" | "xlsx") => {
    setBusy(true);
    try {
      const rows = await table();
      const file = exportFileName([event.name, title], t("results"));
      if (kind === "csv") download(`${file}.csv`, csv(rows), "text/csv;charset=utf-8");
      else
        download(
          `${file}.xlsx`,
          xlsx(title || t("Results"), rows),
          "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        );
    } finally {
      setBusy(false);
    }
  };

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button type="button" variant="outline" size="sm" disabled={busy} loading={busy}>
          <DownloadIcon className="size-4" aria-hidden />
          {t("Export")}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem onSelect={() => void save("xlsx")}>{t("Excel (.xlsx)")}</DropdownMenuItem>
        <DropdownMenuItem onSelect={() => void save("csv")}>{t("CSV")}</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
