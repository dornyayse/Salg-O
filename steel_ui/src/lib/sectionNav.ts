import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { useEffect, useSyncExternalStore } from "react";

/**
 * Which section of the application the page is in — super-admin, the profile, one
 * organisation — and its pages, for the two places that draw them: the section's own rail
 * beside the page (`SectionShell`) and the main bar's drawer on a phone (`SiteHeader`), which
 * opens on the section's pages with a way back to the main menu.
 *
 * A store rather than context because the bar is not inside the section: it is the root
 * layout's, drawn above every page, and the section is a route somewhere below it.
 */

/** One page of a section. `end` keeps an index page from matching every page under it. */
export interface SectionItem {
  to: string;
  end?: true;
  label: ReactNode;
  icon: LucideIcon;
}

/** A run of pages under a heading; the heading is optional for a section of few pages. */
export interface SectionGroup {
  key: string;
  label?: ReactNode;
  items: SectionItem[];
}

export interface Section {
  title: ReactNode;
  groups: SectionGroup[];
}

let current: Section | null = null;
const listeners = new Set<() => void>();
/** Set by the bar: opens its drawer on the section's pages. */
let opener: (() => void) | null = null;

function emit() {
  listeners.forEach((listener) => listener());
}

/** The section the page is in, or null. */
export function useCurrentSection(): Section | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => current,
    () => null,
  );
}

/** Declares the page's section for as long as the calling component is mounted. */
export function useRegisterSection(section: Section) {
  useEffect(() => {
    current = section;
    emit();
    return () => {
      if (current === section) {
        current = null;
        emit();
      }
    };
  }, [section]);
}

/** The bar says how to open its drawer; a section's title on a phone asks it to. */
export function setSectionDrawerOpener(open: (() => void) | null) {
  opener = open;
}

export function openSectionDrawer() {
  opener?.();
}

/** Whether `pathname` is `item`'s page. */
export function isActive(item: SectionItem, pathname: string): boolean {
  const path = pathname.replace(/\/+$/, "") || "/";
  return item.end ? path === item.to : path === item.to || path.startsWith(`${item.to}/`);
}
