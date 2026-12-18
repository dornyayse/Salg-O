import { createContext, type ReactNode, useCallback, useContext, useEffect, useRef, useState } from "react";
import { FormattedMessage } from "react-intl";

import { Button } from "@/components/ui/button";
import { useLeaveGuard } from "@/components/useLeaveGuard";
import { cn } from "@/lib/utils";

/**
 * **One Save for a page of drafts.** A page whose fields are edited and then saved together —
 * the competition settings, the race page — ends in one bar: whether anything is unsaved,
 * Discard, Save. It stays at the foot of the screen while the page scrolls, so the button is
 * where the eye goes after the last change rather than three cards away.
 *
 * A page with one form uses `SaveBar` directly. A page of several cards wraps them in
 * `DraftScope`, and each card reports its own draft with `useDraftSection`; Save saves every
 * card that changed, in order, and stops at the first refusal, which that card shows.
 * Leaving with anything unsaved asks first (`useLeaveGuard`).
 *
 * It is drawn on the page's own background, opaque, so it belongs **on the page** — after the
 * last card, never inside one, whose background is another colour.
 */

/**
 * **A changed field, marked** until it is saved or discarded: amber behind it and a ring around
 * it, the same on every page of drafts, so what Save is about to write can be seen before it is
 * pressed. Put on a field's own padded wrapper (`-mx-2 rounded-md p-2` keeps it in line).
 */
export function changedHighlight(changed: boolean): string | false {
  return changed && "bg-amber-50 ring-1 ring-amber-300 dark:bg-amber-950/40 dark:ring-amber-700";
}

export interface DraftSection {
  dirty: boolean;
  /** Writes the card's draft; rejects when refused. */
  save: () => Promise<unknown>;
  /** Puts the card back to what is saved. */
  discard: () => void;
}

const DraftContext = createContext<((key: string, section: DraftSection | null) => void) | null>(null);

export function SaveBar({
  dirty,
  saving,
  onSave,
  onDiscard,
  className,
}: {
  dirty: boolean;
  saving: boolean;
  onSave: () => void;
  onDiscard: () => void;
  className?: string;
}) {
  const publishHeight = useSaveBarOffset();
  return (
    <div
      ref={publishHeight}
      className={cn(
        "sticky bottom-0 z-10 flex flex-wrap items-center justify-end gap-2 border-t bg-background py-3",
        className,
      )}
    >
      {dirty ? (
        <span className="mr-auto text-sm text-amber-700 dark:text-amber-400">
          <FormattedMessage defaultMessage="Unsaved changes" description="Save bar: the page differs from what is saved" />
        </span>
      ) : null}
      <Button type="button" variant="outline" disabled={!dirty || saving} onClick={onDiscard}>
        <FormattedMessage defaultMessage="Discard changes" description="Save bar: drops the unsaved changes on the page" />
      </Button>
      <Button type="button" disabled={!dirty || saving} loading={saving} onClick={onSave}>
        <FormattedMessage defaultMessage="Save" description="Save bar: saves the page" />
      </Button>
    </div>
  );
}

/** Several cards, one Save — see the module comment. */
export function DraftScope({ children, enabled = true }: { children: ReactNode; enabled?: boolean }) {
  const sections = useRef(new Map<string, DraftSection>());
  const [dirtyKeys, setDirtyKeys] = useState<ReadonlySet<string>>(() => new Set());
  const [saving, setSaving] = useState(false);

  const report = useCallback((key: string, section: DraftSection | null) => {
    if (section) sections.current.set(key, section);
    else sections.current.delete(key);
    const dirty = Boolean(section?.dirty);
    setDirtyKeys((prev) => {
      if (prev.has(key) === dirty) return prev;
      const next = new Set(prev);
      if (dirty) next.add(key);
      else next.delete(key);
      return next;
    });
  }, []);

  const dirty = dirtyKeys.size > 0;
  useLeaveGuard(dirty);

  const save = async () => {
    setSaving(true);
    try {
      for (const section of [...sections.current.values()]) if (section.dirty) await section.save();
    } catch {
      // The card that was refused says why, beside what it holds.
    } finally {
      setSaving(false);
    }
  };

  return (
    <DraftContext.Provider value={report}>
      {children}
      {enabled ? (
        <SaveBar
          dirty={dirty}
          saving={saving}
          onSave={() => void save()}
          onDiscard={() => sections.current.forEach((section) => section.dirty && section.discard())}
        />
      ) : null}
    </DraftContext.Provider>
  );
}

/** A card's draft, reported to the `DraftScope` around it. Without one, nothing happens. */
export function useDraftSection(key: string, section: DraftSection) {
  const report = useContext(DraftContext);
  // Every render: the save and discard close over the card's current draft.
  useEffect(() => {
    report?.(key, section);
  });
  useEffect(() => () => report?.(key, null), [key, report]);
}

/**
 * The bar's height as `--save-bar-offset` on the document while it is on screen, for what floats
 * at the foot of the page — the demo's tools — to stand above it rather than over its buttons.
 * Unset when the bar goes, so they drop back.
 */
export function useSaveBarOffset() {
  const observer = useRef<ResizeObserver | null>(null);
  return useCallback((bar: HTMLElement | null) => {
    observer.current?.disconnect();
    observer.current = null;
    const root = document.documentElement;
    if (!bar) {
      root.style.removeProperty("--save-bar-offset");
      return;
    }
    const publish = () => root.style.setProperty("--save-bar-offset", `${bar.offsetHeight}px`);
    publish();
    observer.current = new ResizeObserver(publish);
    observer.current.observe(bar);
  }, []);
}
