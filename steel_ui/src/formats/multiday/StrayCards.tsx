import * as React from "react";
import { useParams } from "@tanstack/react-router";

import { askAboutStranger, STRAYS, type StrayCard } from "@/api/startTicks";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { useTimeFormat } from "@/lib/timeFormat";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { StrayAlert } from "../StrayAlert";

/**
 * The start's cards that no entry held, in this round (`start_strangers`).
 *
 * A card that has since become somebody's — changed on the entry, or given at the start — is
 * not listed, whatever the document says: the list is of what is still nobody's, so it cannot
 * go stale by being answered somewhere other than here.
 */
export function StrayCards({
  stageId,
  zero,
  midnight,
  heldCards,
}: {
  stageId: string;
  zero: number;
  midnight: number | null;
  /** Every card an entry holds now, or the start has given somebody in this round. */
  heldCards: Set<string>;
}) {
  const { t, api, can, event } = useFormatHost();
  // The dialog that answers a stray is keyed by the event as the address names it (its slug,
  // usually), which is what the station's ticks are asked under — not the event's id.
  const { eventId: routeEvent } = useParams({ strict: false });
  const strays = useCollection<StrayCard>(STRAYS);
  const { time, dateTime } = useTimeFormat();
  // The day as well when it is not today: a read from last week is not "13:03".
  const when = (at: Date) => (at.toDateString() === new Date().toDateString() ? time(at) : dateTime(at));
  const [error, setError] = React.useState<unknown>(null);
  const [busy, setBusy] = React.useState<string | null>(null);

  const open = React.useMemo(
    () =>
      strays.items
        .filter((s) => s.stage_id === stageId && !heldCards.has(String(s.card ?? "").trim()))
        .sort((a, b) => String(b.at ?? "").localeCompare(String(a.at ?? ""))),
    [strays.items, stageId, heldCards],
  );

  const dismiss = async (stray: StrayCard) => {
    setBusy(stray.id);
    setError(null);
    try {
      await api.command("start.stray_dismissed", () => api.remove(STRAYS, stray.id));
      await strays.reload();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(null);
    }
  };

  return (
    <StrayAlert
      round
      count={open.length}
      label={t("Cards nobody holds")}
      title={t("Cards nobody holds")}
      description={t(
        "Cards held at the start in this round that no entry has. Say whose each is — they are ticked off as started — or take it off the list.",
      )}
    >
      {(close) =>
        open.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("No stray cards in this round.")}</p>
        ) : (
          <div className="grid gap-2">
            <ul className="divide-y rounded-md border">
              {open.map((stray) => (
                <li key={stray.id} className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm">
                  <span className="font-mono font-medium tabular-nums">{stray.card}</span>
                  <span className="text-muted-foreground">
                    {stray.at ? when(new Date(stray.at)) : ""}
                    {(stray.times ?? 1) > 1 ? ` · ${t("held {n} times", { n: stray.times })}` : ""}
                  </span>
                  {can.record ? (
                    <span className="ml-auto flex gap-1">
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        className="h-7"
                        disabled={busy !== null}
                        onClick={() => {
                          close();
                          askAboutStranger({
                            kind: "unknown",
                            eventId: routeEvent ?? event.id,
                            card: stray.card,
                            stageId,
                            zero,
                            midnight,
                          });
                        }}
                      >
                        {t("Whose is it?")}
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        className="h-7"
                        disabled={busy !== null}
                        onClick={() => void dismiss(stray)}
                      >
                        {t("Nobody's")}
                      </Button>
                    </span>
                  ) : null}
                </li>
              ))}
            </ul>
            <RequestError error={error} />
          </div>
        )
      }
    </StrayAlert>
  );
}
