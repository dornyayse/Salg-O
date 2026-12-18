import { type ReactNode, useState } from "react";
import { useIntl } from "react-intl";

import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { TimeInput } from "@/formats/common";
import { cn } from "@/lib/utils";

const two = (n: number) => String(n).padStart(2, "0");
const HOURS = Array.from({ length: 24 }, (_, i) => two(i));
const MINUTES = Array.from({ length: 12 }, (_, i) => two(i * 5));

/** A time of day as words in a sentence, 24 hours: the hour and the minute pressed, or any typed. */
export function TimePicker({ value, onChange, label, placeholder, className }: {
  /** `HH:MM`, or empty for none. */
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder: string;
  className?: string;
}) {
  const intl = useIntl();
  const [open, setOpen] = useState(false);
  const [hour = "", minute = ""] = value.split(":");
  const choice = (of: string, chosen: boolean, name: string, press: () => void): ReactNode => (
    <button
      key={of}
      type="button"
      aria-label={name}
      aria-pressed={chosen}
      onClick={press}
      className={cn("h-8 cursor-pointer rounded text-sm tabular-nums hover:bg-accent", chosen && "bg-primary text-primary-foreground hover:bg-primary")}
    >
      {of}
    </button>
  );
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button type="button" aria-label={value ? `${label}: ${value}` : label} className={className}>
          {value || placeholder}
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" className="grid w-64 gap-3 p-3">
        <TimeInput value={value} onChange={onChange} aria-label={label} className="w-full text-center" />
        <div className="grid grid-cols-6 gap-0.5" role="group" aria-label={intl.formatMessage({ defaultMessage: "Hour", description: "The hours in the time picker" })}>
          {HOURS.map((h) =>
            choice(h, h === hour, intl.formatMessage({ defaultMessage: "{hour} o'clock", description: "One hour in the time picker, for a screen reader" }, { hour: h }), () => onChange(`${h}:${minute || "00"}`)),
          )}
        </div>
        <div className="grid grid-cols-6 gap-0.5 border-t pt-3" role="group" aria-label={intl.formatMessage({ defaultMessage: "Minute", description: "The minutes in the time picker" })}>
          {MINUTES.map((m) =>
            choice(`:${m}`, m === minute, intl.formatMessage({ defaultMessage: "{minute} minutes", description: "One minute in the time picker, for a screen reader" }, { minute: m }), () => {
              onChange(`${hour || "10"}:${m}`);
              setOpen(false);
            }),
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
