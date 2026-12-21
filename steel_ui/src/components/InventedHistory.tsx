import { HistoryIcon, Trash2Icon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, type IntlShape, useIntl } from "react-intl";

import { forgetInvented, useInventedHistory } from "@/api/inventedHistory";
import type { Outcome } from "@/api/inventedReads";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { FAMILY_NAMES, familyFromNumber } from "@/lib/sportident";

/**
 * The invented station's notebook: every card it made on this race, newest first, with what
 * it was meant to be — whose run, how it went, on which card, in which round. For checking a
 * read that landed oddly against the intention behind it (`api/inventedHistory`).
 */
export function InventedHistory({
  eventId,
  roundLabel,
}: {
  eventId: string;
  /** The format's name for a round, or nothing. */
  roundLabel: (id: string | null) => string | null;
}) {
  const intl = useIntl();
  const made = useInventedHistory(eventId);
  const [open, setOpen] = useState(false);
  const title = intl.formatMessage({
    defaultMessage: "Invented reads",
    description: "Button and heading of the invented station's history",
  });

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="relative size-9 rounded-full"
          aria-label={title}
          title={title}
        >
          <HistoryIcon className="size-4" aria-hidden />
          {made.length > 0 ? (
            <span className="absolute -top-0.5 -right-0.5 min-w-4 rounded-full bg-primary px-1 text-[10px] leading-4 text-primary-foreground tabular-nums">
              {made.length}
            </span>
          ) : null}
        </Button>
      </PopoverTrigger>
      <PopoverContent side="top" align="end" className="w-96 max-w-[calc(100vw-2rem)] p-1">
        <div className="flex items-center justify-between gap-2 px-2 py-1.5">
          <p className="text-xs font-medium text-muted-foreground">{title}</p>
          {made.length > 0 ? (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className="h-7 gap-1 px-2 text-xs"
              onClick={() => forgetInvented(eventId)}
            >
              <Trash2Icon className="size-3.5" aria-hidden />
              <FormattedMessage
                defaultMessage="Clear"
                description="Empties the invented station's history on this device"
              />
            </Button>
          ) : null}
        </div>
        {made.length === 0 ? (
          <p className="px-2 pb-2 text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Nothing invented on this race in this browser yet."
              description="Empty state of the invented station's history"
            />
          </p>
        ) : (
          <ul className="max-h-96 overflow-y-auto">
            {made.map((read) => (
              <li key={`${read.at}-${read.cardNumber}`} className="grid gap-0.5 rounded-sm px-2 py-1.5 text-sm">
                <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                  <span className="font-mono text-xs text-muted-foreground tabular-nums">
                    {intl.formatTime(read.at, { hour: "2-digit", minute: "2-digit", second: "2-digit" })}
                  </span>
                  <span className="font-mono text-xs tabular-nums">
                    {FAMILY_NAMES[familyFromNumber(Number(read.cardNumber))] ?? ""} {read.cardNumber}
                  </span>
                  <span className="font-medium">{outcomeLabel(intl, read.outcome)}</span>
                  {roundLabel(read.round) ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-xs">{roundLabel(read.round)}</span>
                  ) : null}
                  {read.borrowed ? (
                    <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-xs text-amber-600 dark:text-amber-400">
                      <FormattedMessage
                        defaultMessage="not their card"
                        description="Badge on an invented read taken on a borrowed card"
                      />
                    </span>
                  ) : null}
                </div>
                <p className="truncate">
                  {read.competitorName ? (
                    [read.competitorName, read.categoryName].filter(Boolean).join(" · ")
                  ) : (
                    <span className="text-muted-foreground">
                      <FormattedMessage
                        defaultMessage="Nobody entered"
                        description="Invented history: a run by nobody on the entry list"
                      />
                    </span>
                  )}
                </p>
                {read.note ? <p className="text-xs text-muted-foreground">{read.note}</p> : null}
              </li>
            ))}
          </ul>
        )}
      </PopoverContent>
    </Popover>
  );
}

function outcomeLabel(intl: IntlShape, outcome: Outcome): string {
  switch (outcome) {
    case "clean":
      return intl.formatMessage({ defaultMessage: "Clean run", description: "Invented read outcome" });
    case "missing_control":
      return intl.formatMessage({ defaultMessage: "Missed a control", description: "Invented read outcome" });
    case "wrong_order":
      return intl.formatMessage({ defaultMessage: "Controls out of order", description: "Invented read outcome" });
    case "extra_control":
      return intl.formatMessage({ defaultMessage: "Punched a wrong control", description: "Invented read outcome" });
    case "empty_card":
      return intl.formatMessage({ defaultMessage: "Empty card", description: "Invented read outcome" });
    case "no_finish":
      return intl.formatMessage({ defaultMessage: "Retired: no finish punch", description: "Invented read outcome" });
    case "no_start_punch":
      return intl.formatMessage({ defaultMessage: "No start punch", description: "Invented read outcome" });
    case "unknown_card":
      return intl.formatMessage({ defaultMessage: "A card nobody entered", description: "Invented read outcome" });
  }
}
