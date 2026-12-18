import { AstroidIcon, CheckIcon } from "lucide-react";

import { cn } from "@/lib/utils";

export interface OptionCard {
  value: string;
  title: React.ReactNode;
  description?: React.ReactNode;
  /** Beside the title — see `optionIcons.tsx`. */
  icon?: React.ReactNode;
  /** Marked like everything else that belongs to a demo: dashed purple, the demo icon. */
  tone?: "demo";
  /**
   * Inside the card's frame, below what it says — a button of its own (its settings), which
   * cannot be inside the card's button, so it is laid over the room left for it.
   */
  footer?: React.ReactNode;
}

/**
 * Choices as cards to pick one of — one per row on a phone, three on a wide screen — each saying
 * what it does. A radio group: arrows move between them like any other.
 */
export function OptionCards({
  options,
  value,
  onChange,
  disabled = false,
  labelledBy,
  idPrefix,
}: {
  options: OptionCard[];
  value: string;
  onChange: (value: string) => void;
  disabled?: boolean;
  /** The id of the label naming the group. */
  labelledBy?: string;
  /** Makes the cards' ids unique on a page holding several groups. */
  idPrefix: string;
}) {
  const move = (from: number, by: number) => {
    const next = options[(from + by + options.length) % options.length];
    if (next) {
      onChange(next.value);
      document.getElementById(`${idPrefix}-${next.value}`)?.focus();
    }
  };
  return (
    <div role="radiogroup" aria-labelledby={labelledBy} className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
      {options.map((option, i) => {
        const selected = option.value === value;
        return (
          <div key={option.value} className="relative grid">
          <button
            id={`${idPrefix}-${option.value}`}
            type="button"
            role="radio"
            aria-checked={selected}
            tabIndex={selected || (!options.some((o) => o.value === value) && i === 0) ? 0 : -1}
            disabled={disabled}
            onClick={() => onChange(option.value)}
            onKeyDown={(event) => {
              if (event.key === "ArrowRight" || event.key === "ArrowDown") {
                event.preventDefault();
                move(i, 1);
              } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
                event.preventDefault();
                move(i, -1);
              }
            }}
            className={cn(
              "relative grid sm:min-h-20 cursor-pointer content-start gap-1 rounded-lg border bg-card p-3 text-left text-sm transition-colors",
              "hover:border-primary/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
              "disabled:cursor-not-allowed disabled:opacity-60",
              selected && "border-primary bg-primary/5 ring-1 ring-primary",
              option.tone === "demo" && "border-dashed border-demo hover:border-demo",
              option.tone === "demo" && selected && "bg-demo/5 ring-demo",
              option.footer && "pb-12",
            )}
          >
            <span className={cn("flex items-center gap-1.5 pr-6 font-medium", option.tone === "demo" && "text-demo")}>
              {option.tone === "demo" ? <AstroidIcon className="size-4 shrink-0" aria-hidden /> : option.icon}
              {option.title}
            </span>
            {option.description ? <span className="text-xs text-muted-foreground">{option.description}</span> : null}
            {selected ? (
              <CheckIcon
                className={cn("absolute right-3 top-3 size-4", option.tone === "demo" ? "text-demo" : "text-primary")}
                aria-hidden
              />
            ) : null}
          </button>
          {option.footer ? (
            <div className="absolute inset-x-3 bottom-2 flex items-center gap-2">{option.footer}</div>
          ) : null}
          </div>
        );
      })}
    </div>
  );
}
