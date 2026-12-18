import { CopyPlusIcon } from "lucide-react";
import { useState } from "react";
import { useIntl } from "react-intl";

import { useEventWindowOpener } from "@/lib/eventWindows";
import { Button } from "@/components/ui/button";

/**
 * "Open another window", on the desktop app only.
 *
 * A race wants two screens at once — the start list on one, the finish on the other — and
 * that is the thing a desktop application can do that a browser tab cannot. Every window
 * this button opens is another view of *this* event; another race is opened from the
 * events list, and what keeps two of them apart is that each window's title names the race
 * and the page it is showing. `lib/eventWindows.ts` says why that replaced a refusal.
 */
export function EventWindowButton({ eventId }: { eventId: string }) {
  const intl = useIntl();
  const { available, open: openWindow } = useEventWindowOpener();
  const [refused, setRefused] = useState<string | null>(null);

  if (!available) return null;

  const open = async () => {
    setRefused(await openWindow(eventId));
  };

  return (
    <>
      <Button
        variant="ghost"
        size="sm"
        onClick={open}
        aria-label={intl.formatMessage({
          defaultMessage: "Open another window",
          description: "Button opening a second window on this event",
        })}
      >
        <CopyPlusIcon className="size-4" aria-hidden />
      </Button>
      {refused ? (
        <span role="alert" className="hidden text-xs text-destructive lg:inline">
          {refused}
        </span>
      ) : null}
    </>
  );
}
