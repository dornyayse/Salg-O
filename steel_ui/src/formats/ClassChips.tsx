import * as React from "react";

import { useFormatHost } from "./context";

/**
 * One class, or every class, as a row of chips — the results board's class picker, and the
 * entry list's.
 *
 * `value` is the chosen class's id, and `""` is every class: that is what an absent
 * `?class=` means in an address, so a caller keeps it there as it is.
 *
 * **Wrapped in full from `sm` up.** It was capped at four rows and scrolled inside, which
 * cut the last row in half and hid classes in a box nobody could tell scrolled; a few rows
 * of chips above a long list cost less than a class you cannot see.
 *
 * **One row on a phone**, scrolled sideways, with the chosen chip brought into view. Wrapped
 * at that width eighty classes are most of the screen above the list.
 */
export function ClassChips({
  classes,
  value,
  onChange,
  all = true,
  before = [],
  allId = "",
}: {
  classes: { id?: string; name?: string }[];
  value: string;
  onChange: (id: string) => void;
  /** Whether "All classes" is on offer. */
  all?: boolean;
  /** Chips ahead of "All classes" — the teams' table, where there is one. */
  before?: { id: string; name: string }[];
  /** The value "All classes" stands for — `""` unless an empty value means something else. */
  allId?: string;
}) {
  const { t } = useFormatHost();
  const row = React.useRef<HTMLDivElement>(null);
  const chosen = React.useRef<HTMLButtonElement>(null);
  // The row's own scroll, never `scrollIntoView`: that would move the page too, and a results
  // board opened with its chips below the fold would jump to them.
  React.useEffect(() => {
    const box = row.current;
    const chip = chosen.current;
    if (!box || !chip || box.scrollWidth <= box.clientWidth) return;
    const left = chip.offsetLeft - box.offsetLeft;
    if (left < box.scrollLeft || left + chip.offsetWidth > box.scrollLeft + box.clientWidth) {
      box.scrollLeft = left - (box.clientWidth - chip.offsetWidth) / 2;
    }
  }, [value]);
  const options = before.concat(all ? [{ id: allId, name: t("All classes") }] : []).concat(
    classes.map((c) => ({ id: String(c.id), name: String(c.name ?? c.id) })),
  );
  return (
    <div
      ref={row}
      role="radiogroup"
      aria-label={t("Class")}
      className="-mx-4 flex gap-1 overflow-x-auto px-4 pb-1 [scrollbar-width:none] sm:mx-0 sm:flex-wrap sm:overflow-visible sm:px-0 sm:pb-0"
    >
      {options.map((option) => {
        const active = value === option.id;
        return (
          <button
            key={option.id || "all"}
            ref={active ? chosen : undefined}
            type="button"
            role="radio"
            aria-checked={active}
            onClick={() => onChange(option.id)}
            className={[
              // Made to look like something you press, which they did not.
              //
              // They were flat, borderless-looking and grey — the styling of a label — so
              // on a results board full of text they read as a legend of which classes
              // exist rather than as the control that chooses one. A cursor, a surface to
              // sit on and a shadow are what say "press me" on a laptop; the press moving
              // the chip down a pixel is what says it on a phone, where there is no hover
              // to discover anything with.
              "shrink-0 cursor-pointer whitespace-nowrap rounded-full border px-3 py-1.5 text-sm font-medium",
              "transition-all outline-none select-none",
              "focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50",
              "active:translate-y-px",
              active
                ? "border-primary bg-primary text-primary-foreground shadow-sm"
                : "border-border bg-card text-foreground shadow-xs hover:border-primary/50 hover:bg-accent hover:text-accent-foreground",
            ].join(" ")}
          >
            {option.name}
          </button>
        );
      })}
    </div>
  );
}
