import { useState, type ReactNode } from "react";
import { LockIcon, LockOpenIcon } from "lucide-react";

import { Button } from "@/components/ui/button";

import { useCollection } from "../common";
import { useFormatHost } from "../context";

/**
 * **A latch on the courses, for the whole event and everybody looking at it.** They are settled
 * before a race, and their grid saves each cell as it is left: a stray click on the morning takes a
 * control or a class off a course, and every result on it is another one with nobody told. Nothing
 * else is locked. What is wrong elsewhere is seen, and the rest of the settings have a Save.
 *
 * Not per device and not per person: two people at one finish disagreeing about whether the
 * courses were settled is the opposite of what settling them is for. And a latch rather than
 * a permission — whoever may change them may lift it. It stops a slip, not a person.
 *
 * Held in the event's one `settings` document.
 */
export type LockKey = "courses_frozen";

type Settings = { id?: string } & Partial<Record<LockKey, boolean>>;

/** The one settings document. Fixed, so there is only ever one of them. */
const SETTINGS_ID = "settings";

export function useLock(key: LockKey) {
  const { api } = useFormatHost();
  const settings = useCollection<Settings>("settings");
  const [error, setError] = useState<unknown>(null);
  const held = settings.items[0]?.[key] === true;

  const setHeld = async (frozen: boolean) => {
    try {
      const existing = settings.items[0];
      if (existing?.id) {
        await api.update("settings", existing.id, { ...existing, [key]: frozen });
      } else {
        await api.update("settings", SETTINGS_ID, { [key]: frozen });
      }
      setError(null);
      await settings.reload();
    } catch (err) {
      setError(err);
    }
  };

  return { held, setHeld, error };
}

/** The button that throws the latch, for those who may change the list. */
export function LockButton({
  held,
  onChange,
  lockLabel,
  unlockLabel,
}: {
  held: boolean;
  onChange: (held: boolean) => void;
  lockLabel: string;
  unlockLabel: string;
}) {
  return (
    <Button type="button" size="sm" variant={held ? "secondary" : "outline"} onClick={() => onChange(!held)}>
      {held ? <LockOpenIcon className="size-4" aria-hidden /> : <LockIcon className="size-4" aria-hidden />}
      {held ? unlockLabel : lockLabel}
    </Button>
  );
}

/** What a locked list says above itself, so nobody wonders why nothing in it responds. */
export function LockedNotice({ children }: { children: ReactNode }) {
  return (
    <p className="flex items-center gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm text-amber-800 dark:text-amber-300">
      <LockIcon className="size-4 shrink-0" aria-hidden />
      {children}
    </p>
  );
}
