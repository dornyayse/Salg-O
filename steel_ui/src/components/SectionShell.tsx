import { Link, useRouterState } from "@tanstack/react-router";
import { ArrowLeftIcon, ChevronDownIcon } from "lucide-react";
import type { ReactNode } from "react";
import { useMemo } from "react";

import { cn } from "@/lib/utils";
import { isActive, openSectionDrawer, type Section, type SectionGroup, useRegisterSection } from "@/lib/sectionNav";

/**
 * The layout of a section of the application that is not a race: super-admin, the profile,
 * one organisation. One shape for all of them, so somebody who has found their way around one
 * knows the others.
 *
 * **From `md` up** the section's pages are a rail beside the content, grouped and with icons,
 * that stays in place while a long page — a table of every user — scrolls past it; the
 * section's name and badge head the rail.
 *
 * **On a phone** there is no rail and no sideways strip of tabs: the section's pages are in
 * the main bar's drawer, which opens on them with a way back to the main menu (`SiteHeader`).
 * The page starts with the section's name, a tap on which opens that drawer.
 *
 * The page below supplies its own heading and description: the shell names the section, the
 * page names itself.
 */
export function SectionShell({
  title,
  badge,
  description,
  back,
  groups,
  navLabel,
  children,
}: {
  title: ReactNode;
  badge?: ReactNode;
  /** A sentence about the section, under its name in the rail. */
  description?: ReactNode;
  /** Where the section was reached from, when that is a page of its own (a list). */
  back?: { to: string; label: ReactNode };
  groups: SectionGroup[];
  /** The accessible name of the section's navigation. */
  navLabel: string;
  children: ReactNode;
}) {
  const section = useMemo<Section>(() => ({ title, groups }), [title, groups]);
  useRegisterSection(section);

  return (
    <div className="page-width py-4 md:py-8">
      {back ? (
        <Link
          to={back.to}
          className="mb-3 inline-flex items-center gap-1.5 text-sm text-muted-foreground hover:text-foreground"
        >
          <ArrowLeftIcon className="size-4" aria-hidden />
          {back.label}
        </Link>
      ) : null}

      {/* On a phone: the section's name, which opens its pages in the drawer. */}
      <button
        type="button"
        onClick={openSectionDrawer}
        className="mb-4 flex w-full items-center gap-2 rounded-md border bg-card px-3 py-2 text-left md:hidden"
      >
        <span className="min-w-0 flex-1 truncate font-semibold">{title}</span>
        {badge}
        <ChevronDownIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      </button>

      <div className="md:grid md:grid-cols-[13rem_minmax(0,1fr)] md:gap-8 lg:grid-cols-[14rem_minmax(0,1fr)]">
        <aside className="hidden md:block">
          {/* Below the bar (h-14) and a little more, so it never slides under it. */}
          <div className="sticky top-[calc(var(--bar-offset)+1.5rem)] grid max-h-[calc(100dvh-5rem)] gap-3 overflow-y-auto pb-4">
            <div className="grid gap-1.5 px-3">
              <h1 className="text-lg font-bold leading-tight tracking-tight">{title}</h1>
              {badge ? <div>{badge}</div> : null}
              {description ? <p className="text-xs text-muted-foreground">{description}</p> : null}
            </div>
            <SectionNav groups={groups} layout="rail" label={navLabel} />
          </div>
        </aside>
        <div className="min-w-0">{children}</div>
      </div>
    </div>
  );
}

const itemClass =
  "flex items-center gap-2.5 rounded-md px-3 py-2 text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground";
const activeClass = "bg-accent font-medium text-accent-foreground";

/**
 * A section's pages, in its groups: the rail beside the page, or the list in the drawer.
 * Active is worked out here from the address rather than left to the router's own, so the
 * two shapes and the phone's title agree on which page this is.
 */
export function SectionNav({
  groups,
  layout,
  label,
  onNavigate,
}: {
  groups: SectionGroup[];
  layout: "rail" | "list";
  label?: string;
  onNavigate?: () => void;
}) {
  const pathname = useRouterState({ select: (s) => s.location.pathname });
  return (
    <nav aria-label={label} className={cn("grid gap-3", layout === "list" && "gap-4")}>
      {groups.map((group) => (
        <div key={group.key} className="grid gap-0.5">
          {group.label ? (
            <p className="px-3 pb-1 text-[0.6875rem] font-semibold tracking-wider text-muted-foreground uppercase">
              {group.label}
            </p>
          ) : null}
          {group.items.map((item) => {
            const active = isActive(item, pathname);
            const Icon = item.icon;
            return (
              <Link
                key={item.to}
                to={item.to}
                onClick={onNavigate}
                aria-current={active ? "page" : undefined}
                className={cn(itemClass, layout === "list" && "py-2.5", active && activeClass)}
              >
                <Icon className="size-4 shrink-0" aria-hidden />
                <span className="min-w-0 truncate">{item.label}</span>
              </Link>
            );
          })}
        </div>
      ))}
    </nav>
  );
}
