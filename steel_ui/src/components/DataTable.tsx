/**
 * A list of things to open, drawn as a table: one compact row each, a header naming the
 * columns, and the whole row a way in.
 *
 * Shared by the events list and the organisation directory, so a list that leads somewhere
 * looks, hovers and pages the same everywhere.
 *
 * A real `<table>` rather than a grid of divs because the columns have to line up across
 * rows that know nothing of each other, and because a column hidden on a phone
 * (`hidden md:table-cell`) leaves no empty track behind — a table simply has one cell fewer.
 *
 * **The row's link is stretched, not wrapped round the row.** A `<tr>` cannot be an `<a>`,
 * and a row that has to hold its own buttons (a star, "Ask to join") cannot be one either:
 * a button inside a link is a click that does one of two things depending on a few pixels.
 * So one cell holds the link, its `after` covers the row, and anything else interactive
 * sits above it with {@link ROW_ACTION}. Middle-click, "open in new tab" and the right
 * button all still work, because it is still a link.
 */
import { Link, type LinkProps } from "@tanstack/react-router";
import type { ComponentProps, ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { cn } from "@/lib/utils";

export function DataTable({
  children,
  busy = false,
  className,
}: {
  children: ReactNode;
  /** A new page is on its way; the old one stays, dimmed, until it arrives. */
  busy?: boolean;
  className?: string;
}) {
  return (
    <div
      className={cn(
        // Framed, but not filled: the rows sit on the page's own background inside a
        // border, so the list is ruled like a table without becoming a box laid on top.
        "min-w-0 overflow-hidden rounded-md border transition-opacity",
        busy && "opacity-60",
        className,
      )}
    >
      <table className="w-full table-fixed border-collapse text-sm">{children}</table>
    </div>
  );
}

export function DataTableHead({ children }: { children: ReactNode }) {
  return (
    <thead className="text-xs text-muted-foreground">
      <tr className="border-b">{children}</tr>
    </thead>
  );
}

export function DataTableHeader({
  children,
  className,
  align,
}: {
  children?: ReactNode;
  /** Width and visibility: `w-28`, `hidden md:table-cell`. */
  className?: string;
  align?: "end";
}) {
  return (
    <th
      scope="col"
      className={cn(
        "px-3 py-2 text-left font-medium",
        // A fainter rule between columns than between rows: rows are what the eye follows
        // across, columns only need to be told apart.
        "border-l border-border/50 first:border-l-0",
        align === "end" && "text-right",
        className,
      )}
    >
      {children}
    </th>
  );
}

export function DataTableBody({ children }: { children: ReactNode }) {
  return <tbody>{children}</tbody>;
}

/**
 * One row. Spreads its props onto the `<tr>`, so a context menu's `asChild` trigger can
 * hand it the handler that opens the menu.
 */
export function DataTableRow({ className, ...props }: ComponentProps<"tr">) {
  return (
    <tr
      className={cn(
        // `relative` is what the stretched link is positioned against.
        // A tint just enough to say which row the pointer is on — not a highlight.
        "relative border-b transition-colors last:border-b-0 hover:bg-foreground/[0.03]",
        // The focus ring of the row's link belongs to the row: the link itself is one
        // cell wide, and a ring round one cell reads as that cell being selected.
        "has-[[data-row-link]:focus-visible]:outline-2 has-[[data-row-link]:focus-visible]:-outline-offset-2 has-[[data-row-link]:focus-visible]:outline-ring",
        className,
      )}
      {...props}
    />
  );
}

/**
 * A heading across the table between rows — "2026. szeptember" above that month's races.
 * Not a link and not hoverable: it says where the rows below it belong.
 *
 * **It spans the columns that are showing, not all of them.** A `colSpan` wider than the
 * visible columns makes a fixed-layout table invent the difference as extra columns and
 * share the width out to them, which on a phone squeezed every name to a few letters. So
 * the heading spans `span` columns and then repeats each column that hides at some width
 * as an empty cell hiding at the same width — `trailing` takes those columns' classes.
 */
export function DataTableGroupRow({
  children,
  span,
  trailing = [],
  anchor,
  className,
  labelClassName,
}: {
  children: ReactNode;
  span: number;
  trailing?: string[];
  /** A name to find this row by (`data-anchor`) — to keep it in place while rows land above it. */
  anchor?: string;
  className?: string;
  labelClassName?: string;
}) {
  return (
    <tr className={cn("border-b bg-muted/40", className)} data-anchor={anchor}>
      <td colSpan={span} className={cn("px-3 py-1.5 text-xs font-semibold tracking-wide text-foreground", labelClassName)}>
        {children}
      </td>
      {trailing.map((hidden, i) => (
        <td key={i} className={hidden} />
      ))}
    </tr>
  );
}

export function DataTableCell({
  children,
  className,
  align,
}: {
  children?: ReactNode;
  className?: string;
  align?: "end";
}) {
  return (
    <td
      className={cn(
        "px-3 py-2 align-middle",
        "border-l border-border/50 first:border-l-0",
        align === "end" && "text-right",
        className,
      )}
    >
      {children}
    </td>
  );
}

/**
 * What makes an element the row's way in: its `after` covers the whole row. For the rare
 * row whose way in is not a link — the app fetching a cloud race before opening it — put
 * this on that button instead of using {@link DataTableRowLink}.
 */
export const ROW_LINK =
  "font-medium outline-none after:absolute after:inset-0 after:content-['']";

/** Lifts a button or link above the row's stretched link, so it is clicked on its own. */
export const ROW_ACTION = "relative z-10";

/** The row's link. Takes whatever `<Link>` takes. */
export function DataTableRowLink({
  className,
  ...props
}: LinkProps & { className?: string; title?: string; children?: ReactNode }) {
  return <Link data-row-link="" className={cn(ROW_LINK, "block truncate", className)} {...props} />;
}

/** How many rows a page may hold. The largest is the server's own ceiling. */
export const PAGE_SIZES = [20, 50, 100, 200] as const;

/** A page size off a URL, if it is one of {@link PAGE_SIZES}. */
export function pageSizeFrom(value: unknown): number | undefined {
  const n = Number(value);
  return (PAGE_SIZES as readonly number[]).includes(n) ? n : undefined;
}

/**
 * "1–20 of 137", how many to a page, and the way to the next ones. Drawn above the table
 * and again below it, so a long page can be turned from either end. Said even on a single
 * page: "12 events" is an answer somebody often came for, and it costs a line.
 */
export function DataTablePager({
  page,
  pageSize,
  shown,
  total,
  onPage,
  onPageSize,
}: {
  /** One-based, already clamped to the pages there are. */
  page: number;
  pageSize: number;
  /** Rows on this page. */
  shown: number;
  total: number;
  onPage: (page: number) => void;
  /** Absent where the page size is not the reader's to choose. */
  onPageSize?: (size: number) => void;
}) {
  const intl = useIntl();
  const pages = Math.max(1, Math.ceil(total / pageSize));
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 text-sm text-muted-foreground">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <span className="tabular-nums">
          <FormattedMessage
            defaultMessage="{first}–{last} of {total}"
            description="Which rows of a paged list are being shown"
            values={{
              first: total === 0 ? 0 : (page - 1) * pageSize + 1,
              last: (page - 1) * pageSize + shown,
              total,
            }}
          />
        </span>
        {onPageSize ? (
          <label className="flex items-center gap-2">
            <FormattedMessage
              defaultMessage="Per page"
              description="Label of the page-size choice under and above a list"
            />
            <Select value={String(pageSize)} onValueChange={(next) => onPageSize(Number(next))}>
              <SelectTrigger
                size="sm"
                className="w-20"
                aria-label={intl.formatMessage({
                  defaultMessage: "Rows per page",
                  description: "Read-out name of the page-size choice of a list",
                })}
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {PAGE_SIZES.map((size) => (
                  <SelectItem key={size} value={String(size)}>
                    {size}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
        ) : null}
      </div>
      {pages > 1 ? (
        <div className="flex items-center gap-1">
          <Button size="sm" variant="outline" disabled={page <= 1} onClick={() => onPage(page - 1)}>
            <FormattedMessage defaultMessage="Previous" description="Goes back a page of a list" />
          </Button>
          <span className="px-1 tabular-nums">
            <FormattedMessage
              defaultMessage="Page {page} of {pages}"
              description="Which page of a list is showing"
              values={{ page, pages }}
            />
          </span>
          <Button
            size="sm"
            variant="outline"
            disabled={page >= pages}
            onClick={() => onPage(page + 1)}
          >
            <FormattedMessage defaultMessage="Next" description="Goes forward a page of a list" />
          </Button>
        </div>
      ) : null}
    </div>
  );
}
