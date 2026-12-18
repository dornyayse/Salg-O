import { useQuery } from "@tanstack/react-query";

import { fullReadoutRow } from "@/api/readouts";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

import { useFormatHost } from "./context";
import { HalfDayButtons, HandPunches, PunchTable, punchesOf } from "./Punches";
import { asDuration } from "./duration";
import { type PublicSplit } from "./ResultsBoard";
import { Cell, Empty, Row, Table } from "./table";

/**
 * One entry's run, from the entry list: the verdict and time, the splits against the course,
 * and beside them what the card recorded. The read is fetched when opened — an entry list is
 * hundreds of rows and nobody looks at most of their runs.
 */
export function RunDialog({
  readoutId,
  card,
  name,
  status,
  onClose,
}: {
  readoutId: string;
  /** The card it was read from, which is how a read is found (`fullReadoutRow`). */
  card: string;
  name: string;
  /** The verdict as the list shows it, already in words. */
  status: string;
  onClose: () => void;
}) {
  const { event, t } = useFormatHost();
  const read = useQuery({
    queryKey: ["readouts", "run", event.id, readoutId],
    queryFn: async () => {
      const found = await fullReadoutRow(event.id, { id: readoutId, card_number: card });
      // Handed back as given when nothing matched: no punches means not found.
      return found.id === readoutId && Array.isArray(found.punches) ? found : null;
    },
  });
  const row = read.data;
  const splits = (Array.isArray(row?.splits) ? row.splits : []) as PublicSplit[];
  const punches = row ? punchesOf(row) : [];
  const time = typeof row?.result_seconds === "number" ? row.result_seconds : null;

  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="sm:max-w-4xl">
        <DialogHeader>
          <DialogTitle>{t("{name}'s run", { name: name || "—" })}</DialogTitle>
          <DialogDescription>
            {[status, time != null ? asDuration(time) : null, row?.card_number ? t("Card {card}", { card: String(row.card_number) }) : null]
              .filter(Boolean)
              .join(" · ")}
          </DialogDescription>
        </DialogHeader>
        {read.isPending ? (
          <Empty>{t("Loading…")}</Empty>
        ) : !row ? (
          <Empty>{t("The read behind this run is not there any more.")}</Empty>
        ) : (
          <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_16rem]">
            <div className="min-w-0">
              {row.ran_variation ? (
                <p className="mb-2 text-sm font-medium text-red-600 dark:text-red-400">
                  {t("Ran variation {ran} instead of {drawn}", { ran: String(row.ran_variation), drawn: String(row.variation ?? "") })}
                </p>
              ) : row.variation ? (
                <p className="mb-2 text-sm text-muted-foreground">{t("Variation {variation}", { variation: String(row.variation) })}</p>
              ) : null}
              <p className="mb-1 text-xs font-medium text-muted-foreground">{t("Split times")}</p>
              {splits.length === 0 ? (
                <Empty>{t("No splits: the round has no course for this class.")}</Empty>
              ) : (
                <div className="max-h-[60vh] overflow-y-auto">
                  <Table
                    head={[
                      { label: "#", numeric: true },
                      t("Control"),
                      { label: t("Leg"), numeric: true },
                      { label: t("Elapsed"), numeric: true },
                    ]}
                  >
                    {splits.map((split, index) => {
                      // A punch the course did not ask for: shown, and marked as not counting.
                      const extra = split.order === null;
                      // A control the card never reached: the mispunch itself.
                      const missed = (split as { missed?: boolean }).missed === true;
                      return (
                        <Row
                          key={index}
                          className={missed ? "text-red-600 dark:text-red-400" : extra ? "text-muted-foreground" : ""}
                        >
                          <Cell numeric muted>
                            {split.finish ? "—" : (split.order ?? "—")}
                          </Cell>
                          <Cell mono className={extra ? "line-through" : "font-medium"}>
                            {split.finish ? t("Finish") : (split.control ?? "—")}
                          </Cell>
                          <Cell numeric mono muted={split.split_seconds == null && !missed}>
                            {missed ? t("Missing") : asDuration(split.split_seconds)}
                          </Cell>
                          <Cell numeric mono muted={split.seconds == null}>
                            {asDuration(split.seconds)}
                          </Cell>
                        </Row>
                      );
                    })}
                  </Table>
                </div>
              )}
            </div>
            <aside className="min-w-0 border-t pt-3 sm:border-t-0 sm:border-l sm:pt-0 sm:pl-4">
              <p className="mb-1 text-xs font-medium text-muted-foreground">
                {t("The punches on card {card}", { card: String(row.card_number ?? "—") })}
              </p>
              <div className="max-h-[60vh] overflow-y-auto [&_table]:text-[13px] [&_td]:py-1 [&_td]:pr-3 [&_th]:pr-3">
                <PunchTable punches={punches} compact />
              </div>
              <div className="mt-2">
                <HalfDayButtons readoutId={readoutId} card={String(row?.card_number ?? card)} onMoved={() => void read.refetch()} />
                <HandPunches readoutId={readoutId} onChanged={() => void read.refetch()} />
              </div>
            </aside>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
