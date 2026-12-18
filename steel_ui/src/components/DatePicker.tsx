import { useNow } from "@/lib/now";
import { CalendarIcon, ChevronLeftIcon, ChevronRightIcon, XIcon } from "lucide-react";
import { useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { cn } from "@/lib/utils";

/** `YYYY-MM-DD` of a local date. */
function isoOf(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

function dateOf(iso: string): Date {
  return new Date(`${iso}T00:00:00`);
}

/**
 * A day, chosen from a calendar — steel's own, in place of the browser's date field.
 *
 * The browser's was the operating system's look rather than steel's, and Chrome's set the
 * field's value as somebody merely paged to another month, so a list filtered by it moved
 * before a day had been picked. Here moving between months only changes what the calendar
 * shows; a day is chosen by pressing it, and nothing else changes the value.
 *
 * Weeks start on Monday, as they do wherever steel is used; month and day names come from
 * the reader's language (`Intl`).
 */
export function DatePicker({
  value,
  onChange,
  min,
  max,
  placeholder,
  id,
  className,
  compact = false,
  required = false,
  label,
  asText = false,
}: {
  /** `YYYY-MM-DD`, or empty for none. */
  value: string;
  onChange: (value: string | undefined) => void;
  /** Days before `min` or after `max` cannot be chosen. */
  min?: string;
  max?: string;
  placeholder?: string;
  id?: string;
  className?: string;
  /** On a phone, the day as numbers and no calendar icon, for a field half a toolbar wide. */
  compact?: boolean;
  /** There is always a day: nothing offers to take it away. */
  required?: boolean;
  /** What it is the day of, for a field with no label of its own beside it. */
  label?: string;
  /** The day as words in a sentence rather than a field; `className` dresses it. */
  asText?: boolean;
}) {
  const now = useNow();
  const intl = useIntl();
  const [open, setOpen] = useState(false);
  // The month on show: the chosen day's when opened, else this month.
  const [shown, setShown] = useState(() => monthOf(value || isoOf(new Date())));
  const today = isoOf(new Date(now));

  const weekdays = useMemo(
    () =>
      // 2026-01-05 is a Monday.
      Array.from({ length: 7 }, (_, i) => intl.formatDate(new Date(2026, 0, 5 + i), { weekday: "narrow" })),
    [intl],
  );
  const days = useMemo(() => {
    const first = new Date(shown.year, shown.month - 1, 1);
    // Back to the Monday on or before the first: getDay() is Sunday 0 … Saturday 6.
    const start = new Date(shown.year, shown.month - 1, 1 - ((first.getDay() + 6) % 7));
    return Array.from({ length: 42 }, (_, i) => new Date(start.getFullYear(), start.getMonth(), start.getDate() + i));
  }, [shown]);

  const step = (by: -1 | 1) => setShown(({ year, month }) => monthOf(isoOf(new Date(year, month - 1 + by, 1))));
  const choose = (iso: string | undefined) => {
    onChange(iso);
    setOpen(false);
  };
  const allowed = (iso: string) => (!min || iso >= min) && (!max || iso <= max);

  const named = label && `${label}${value ? `: ${intl.formatDate(dateOf(value), { dateStyle: "long" })}` : ""}`;
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (next) setShown(monthOf(value || today));
        setOpen(next);
      }}
    >
      <PopoverTrigger asChild>
        {asText ? (
          <button id={id} type="button" aria-label={named} className={className}>
            {value ? intl.formatDate(dateOf(value), { year: "numeric", month: "short", day: "numeric" }) : placeholder}
          </button>
        ) : (
        <Button
          id={id}
          type="button"
          aria-label={named}
          variant="outline"
          size="sm"
          className={cn("w-full justify-start gap-2 px-2 font-normal", !value && "text-muted-foreground", className)}
        >
          <CalendarIcon className={cn("size-4 text-muted-foreground", compact && "max-sm:hidden")} aria-hidden />
          {value && compact ? (
            <>
              <span className="truncate sm:hidden">
                {intl.formatDate(dateOf(value), { year: "numeric", month: "2-digit", day: "2-digit" })}
              </span>
              <span className="hidden truncate sm:inline">
                {intl.formatDate(dateOf(value), { year: "numeric", month: "short", day: "numeric" })}
              </span>
            </>
          ) : (
            <span className="truncate">
              {value ? intl.formatDate(dateOf(value), { year: "numeric", month: "short", day: "numeric" }) : placeholder}
            </span>
          )}
        </Button>
        )}
      </PopoverTrigger>
      <PopoverContent align="start" className="w-auto p-3">
        <div className="flex items-center justify-between gap-2 pb-2">
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-7"
            onClick={() => step(-1)}
            aria-label={intl.formatMessage({ defaultMessage: "Previous month", description: "Events: show the month before" })}
          >
            <ChevronLeftIcon aria-hidden />
          </Button>
          <span className="text-sm font-medium" aria-live="polite">
            {intl.formatDate(new Date(shown.year, shown.month - 1, 1), { year: "numeric", month: "long" })}
          </span>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-7"
            onClick={() => step(1)}
            aria-label={intl.formatMessage({ defaultMessage: "Next month", description: "Events: show the month after" })}
          >
            <ChevronRightIcon aria-hidden />
          </Button>
        </div>
        <div className="grid grid-cols-7 gap-0.5 text-center">
          {weekdays.map((name, i) => (
            <span key={i} className="pb-1 text-[11px] font-medium text-muted-foreground" aria-hidden>
              {name}
            </span>
          ))}
          {days.map((day) => {
            const iso = isoOf(day);
            const inMonth = day.getMonth() === shown.month - 1;
            const chosen = iso === value;
            const ok = allowed(iso);
            return (
              <button
                key={iso}
                type="button"
                disabled={!ok}
                aria-pressed={chosen}
                aria-label={intl.formatDate(day, { year: "numeric", month: "long", day: "numeric", weekday: "long" })}
                onClick={() => choose(iso)}
                className={cn(
                  "size-8 cursor-pointer rounded-md text-sm tabular-nums transition-colors hover:bg-muted disabled:cursor-not-allowed disabled:opacity-30 disabled:hover:bg-transparent",
                  !inMonth && "text-muted-foreground/60",
                  iso === today && !chosen && "font-semibold ring-1 ring-primary/50 ring-inset",
                  chosen && "bg-primary text-primary-foreground hover:bg-primary",
                )}
              >
                {day.getDate()}
              </button>
            );
          })}
        </div>
        <div className="flex items-center justify-between gap-2 pt-2">
          <Button type="button" variant="ghost" size="sm" disabled={!allowed(today)} onClick={() => choose(today)}>
            <FormattedMessage defaultMessage="Today" description="Date picker: choose today" />
          </Button>
          {value && !required ? (
            <Button type="button" variant="ghost" size="sm" onClick={() => choose(undefined)}>
              <XIcon aria-hidden />
              <FormattedMessage defaultMessage="Clear" description="Date picker: remove the chosen day" />
            </Button>
          ) : null}
        </div>
      </PopoverContent>
    </Popover>
  );
}

function monthOf(iso: string): { year: number; month: number } {
  const d = dateOf(iso);
  return { year: d.getFullYear(), month: d.getMonth() + 1 };
}
