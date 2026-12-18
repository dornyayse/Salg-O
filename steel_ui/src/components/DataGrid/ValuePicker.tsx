import * as React from "react";
import {
  CheckIcon,
  ChevronDownIcon,
  CircleAlertIcon,
  PlusIcon,
  SearchIcon,
} from "lucide-react";
import { useIntl } from "react-intl";

import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { cn } from "@/lib/utils";

export interface PickerOption {
  value: string;
  label: string;
  /** Shown to the right, greyed: how many records already have it. */
  hint?: string;
  /** Why choosing this one needs a second thought: a red mark, and the reason on hover. */
  warning?: string;
  /** Drawn before the label in a tick list: what the screen knows about this choice. */
  badge?: React.ReactNode;
}

/**
 * Choosing one of a list that is long, searchable, and may be added to.
 *
 * The one control two different columns needed and neither had. A `<select>` is wrong past
 * about a dozen entries — forty classes is a scroll with no way to type — and a plain text
 * box is wrong for anything that has to match what everyone else typed. This is both: a
 * search box over what exists, and, where the column allows it, the thing you typed as a
 * new entry.
 *
 * Built from the application's own popover, input and item styling rather than the
 * browser's `<datalist>`, which was the first attempt: a datalist is the platform's widget,
 * painted by the platform, and it looked like a form from another program dropped into the
 * middle of the grid — no theme, no dark mode, different on every browser, and no room for
 * the counts that make a list of forty classes readable.
 */
export function ValuePicker({
  value,
  options,
  placeholder,
  /** Text for the "add what I typed" row, or absent when the column takes only what exists. */
  createLabel,
  onSelect,
  onCreate,
  autoFocus,
  /**
   * How many matches to draw at once.
   *
   * A list of forty classes is drawn whole and that is the case this was built for. A list
   * of three and a half thousand entries is not: drawing it costs a visible pause every
   * time the box is opened or a character is typed, on the machine at the finish. Past this
   * many the list says how many more there are, which is also the honest instruction —
   * nobody finds a name by scrolling three thousand rows.
   */
  limit = 50,
  /** Offers "(not set)" as a row; off where choosing nothing means nothing. */
  clearable = true,
  className,
  id,
}: {
  value: string | null;
  options: PickerOption[];
  placeholder?: string;
  createLabel?: (typed: string) => string;
  onSelect: (value: string | null) => void;
  onCreate?: (typed: string) => void | Promise<void>;
  autoFocus?: boolean;
  limit?: number;
  clearable?: boolean;
  className?: string;
  /** For a `<label htmlFor>` to name the trigger by. */
  id?: string;
}) {
  const intl = useIntl();
  const [open, setOpen] = React.useState(Boolean(autoFocus));
  const [search, setSearch] = React.useState("");
  // A choice closes the list and starts the next search afresh, as closing it by hand does.
  const close = () => {
    setOpen(false);
    setSearch("");
  };
  const [creating, setCreating] = React.useState(false);
  const searchRef = React.useRef<HTMLInputElement>(null);

  const typed = search.trim();
  const shown = options.filter((option) =>
    option.label.toLowerCase().includes(typed.toLowerCase()),
  );
  // Offered only when what was typed is not already there — otherwise the list would
  // suggest adding a second club with a name it already has.
  const canCreate =
    Boolean(onCreate && createLabel) &&
    typed !== "" &&
    !options.some(
      (option) => option.label.toLowerCase() === typed.toLowerCase(),
    );

  const selected = options.find((option) => option.value === value);

  const create = async () => {
    if (!onCreate) return;
    setCreating(true);
    try {
      await onCreate(typed);
      setSearch("");
      setOpen(false);
    } finally {
      setCreating(false);
    }
  };

  return (
    // Modal, and portalled to the body. Inside a dialog it used to portal *into* the panel
    // so the dialog's scroll lock would let the wheel reach the list (`portalTarget`) — and
    // the panel, which scrolls and is transformed, then clipped the list at its own edge
    // whenever it opened upwards: half a list cut off at the top of the "whose run is this
    // card" dialog on a short screen. A modal popover brings its own scroll lock, the newest
    // one wins, so the wheel works out here and nothing clips it.
    <Popover
      modal
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) setSearch("");
      }}
    >
      <PopoverTrigger asChild>
        <button
          id={id}
          type="button"
          // Deliberately the same shape as `SelectTrigger`: this and a select sit in the
          // same row of the same grid, and two controls that do the same job should not
          // look like two different kinds of thing.
          className={cn(
            "flex h-8 w-full cursor-pointer items-center justify-between gap-2 rounded-md border border-input bg-transparent px-3 py-1 text-sm shadow-xs transition-[color,box-shadow] outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30 dark:hover:bg-input/50",
            className,
          )}
        >
          <span
            className={cn("truncate", !selected && "text-muted-foreground")}
          >
            {selected?.label ??
              (value || placeholder) ??
              intl.formatMessage({
                defaultMessage: "Choose…",
                description: "Placeholder of the searchable picker",
              })}
          </span>
          <ChevronDownIcon className="size-4 shrink-0 opacity-50" aria-hidden />
        </button>
      </PopoverTrigger>

      <PopoverContent
        toBody
        align="start"
        // Never taller than the room there is: on a short screen the list shrinks and
        // scrolls rather than pushing the search box off the top of it.
        collisionPadding={8}
        className="flex max-h-(--radix-popover-content-available-height) w-(--radix-popover-trigger-width) min-w-56 flex-col p-1"
        // The search box takes the focus, not the list: somebody opening this is about to
        // type, and on a phone that means the keyboard is already up.
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          searchRef.current?.focus();
        }}
      >
        <div className="relative shrink-0">
          <SearchIcon
            className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
            aria-hidden
          />
          <Input
            ref={searchRef}
            className="h-8 pl-7"
            value={search}
            onChange={(event) => setSearch(event.currentTarget.value)}
            placeholder={intl.formatMessage({
              defaultMessage: "Search or type a new one",
              description: "Placeholder of the picker's search box",
            })}
            onKeyDown={(event) => {
              // Enter takes the obvious thing: the only match if there is one, otherwise
              // the new entry. A registration desk types and presses Enter; reaching for
              // the mouse to confirm the single row on screen is the slow way.
              if (event.key !== "Enter") return;
              event.preventDefault();
              if (shown.length === 1) {
                onSelect(shown[0].value);
                close();
              } else if (canCreate) {
                void create();
              }
            }}
          />
        </div>

        <div className="mt-1 max-h-64 min-h-0 overflow-y-auto">
          {/* Clearing is a row of the list rather than a separate button: "nobody" is one
              of the answers to "which club", and it belongs where the answers are. */}
          {clearable ? (
            <button
              type="button"
              className="flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-sm text-muted-foreground hover:bg-accent hover:text-accent-foreground"
              onClick={() => {
                onSelect(null);
                close();
              }}
            >
              <span className="size-4 shrink-0" />
              {intl.formatMessage({
                defaultMessage: "(not set)",
                description: "Picker row that clears the value",
              })}
            </button>
          ) : null}

          {shown.slice(0, limit).map((option) => (
            <button
              key={option.value}
              type="button"
              title={option.warning}
              className="flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-sm hover:bg-accent hover:text-accent-foreground"
              onClick={() => {
                onSelect(option.value);
                close();
              }}
            >
              <CheckIcon
                className={cn(
                  "size-4 shrink-0",
                  option.value === value ? "opacity-100" : "opacity-0",
                )}
                aria-hidden
              />
              <span className="min-w-0 flex-1 truncate text-left">
                {option.label}
              </span>
              {option.warning ? (
                <CircleAlertIcon
                  className="size-4 shrink-0 text-destructive"
                  aria-label={option.warning}
                >
                  <title>{option.warning}</title>
                </CircleAlertIcon>
              ) : null}
              {option.hint ? (
                <span className="shrink-0 tabular-nums text-xs text-muted-foreground">
                  {option.hint}
                </span>
              ) : null}
            </button>
          ))}

          {canCreate ? (
            <button
              type="button"
              disabled={creating}
              className="flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-sm text-primary hover:bg-accent disabled:opacity-50"
              onClick={() => void create()}
            >
              <PlusIcon className="size-4 shrink-0" aria-hidden />
              <span className="min-w-0 flex-1 truncate text-left">
                {createLabel?.(typed)}
              </span>
            </button>
          ) : null}

          {shown.length > limit ? (
            <p className="px-2 py-2 text-center text-xs text-muted-foreground">
              {intl.formatMessage(
                {
                  defaultMessage: "{n} more. Keep typing to narrow it down.",
                  description:
                    "Shown when the picker has more matches than it drew",
                },
                { n: shown.length - limit },
              )}
            </p>
          ) : null}

          {shown.length === 0 && !canCreate ? (
            <p className="px-2 py-3 text-center text-xs text-muted-foreground">
              {intl.formatMessage({
                defaultMessage: "Nothing matches.",
                description: "Empty state of the picker's search",
              })}
            </p>
          ) : null}
        </div>
      </PopoverContent>
    </Popover>
  );
}
