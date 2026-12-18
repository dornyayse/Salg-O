import { useHydrated } from "@/lib/useHydrated";
import { useStateFrom } from "@/lib/useStateFrom";
import { useNow } from "@/lib/now";
import { useLatest } from "@/lib/useLatest";
import { RefreshCw } from "lucide-react";
import * as React from "react";
import { useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { REFRESH_INTERVALS, type RefreshInterval, useCountdown } from "@/lib/autoRefresh";
import { cn } from "@/lib/utils";

/**
 * One card's own countdown, button and interval.
 *
 * # Why this is not `RefreshControls`
 *
 * That one drives the **page**: a single clock, invalidating everything on it, which is
 * right for a race screen where the start list, the results and the readiness notices are
 * one picture of one moment. The local network page is not that. Three of its cards answer
 * three unrelated questions, at three costs somebody would sensibly choose differently:
 * asking this machine what it has been asked is free, and sweeping the network for other
 * machines is three seconds of multicast on the wifi a race is being run over.
 *
 * So each card owns its clock and remembers its own choice under its own key. The
 * appearance is deliberately identical to the page-level control — the same countdown, the
 * same button, the same intervals — because it is the same idea, and somebody who has
 * learned to read one should not have to learn to read the other.
 *
 * # The countdown is the point, again
 *
 * A list that quietly updates itself is indistinguishable from one that has stopped
 * working. The number ticking down is what says which of the two this is, and the button
 * beside it is for the thirty seconds somebody does not want to wait.
 */
export function SectionRefresh({
  /** Where this card's choice is remembered. One per card, or they share a clock. */
  storageKey,
  /** What a tick, and the button, actually do. */
  onRefresh,
  /**
   * The interval before anybody has chosen one.
   *
   * Not always 30 seconds: a card whose refresh costs something real starts at `0`, so
   * turning it on is a decision somebody made rather than one they inherited.
   */
  defaultInterval = 30,
  /** Held while a refresh is already running, so a slow one cannot be stacked. */
  busy = false,
  className,
}: {
  storageKey: string;
  onRefresh: () => void;
  defaultInterval?: RefreshInterval;
  busy?: boolean;
  className?: string;
}) {
  const intl = useIntl();
  // What this device chose, read once the page is live rather than during the first render:
  // the prerendered document is one file shared by every route and cannot depend on it
  // (`useHydrated`). A choice made here wins over the stored one.
  const hydrated = useHydrated();
  const [chosen, setChosen] = React.useState<RefreshInterval | null>(null);
  const intervalSeconds = chosen ?? (hydrated ? storedInterval(storageKey) : null) ?? defaultInterval;
  // The next refresh: a full interval from when this interval began, then moved on by the
  // timer below each time it fires.
  const clock = useNow(1000);
  const [nextAt, setNextAt] = useStateFrom<number | null>(
    intervalSeconds === 0 ? null : clock + intervalSeconds * 1000,
    intervalSeconds,
  );
  const remaining = useCountdown(nextAt);

  const choose = (seconds: RefreshInterval) => {
    setChosen(seconds);
    if (typeof window !== "undefined") {
      window.localStorage.setItem(`steel.refresh.${storageKey}`, String(seconds));
    }
  };

  // Kept in a ref so changing what refresh *does* — which happens on every render, since
  // callers pass a closure — does not restart the timer and reset the countdown to full.
  const refresh = useLatest(onRefresh);

  React.useEffect(() => {
    if (intervalSeconds === 0) return;
    const timer = window.setInterval(() => {
      refresh.current();
      setNextAt(Date.now() + intervalSeconds * 1000);
    }, intervalSeconds * 1000);
    return () => window.clearInterval(timer);
  }, [intervalSeconds, refresh, setNextAt]);

  const now = () => {
    refresh.current();
    // Restarted, so pressing it never means the next automatic one lands a second later.
    if (intervalSeconds > 0) setNextAt(Date.now() + intervalSeconds * 1000);
  };

  const label = (seconds: RefreshInterval) =>
    seconds === 0
      ? intl.formatMessage({
          defaultMessage: "Off",
          description: "Auto-refresh interval option: no automatic refreshing",
        })
      : intl.formatMessage(
          {
            defaultMessage: "{seconds}s",
            description: "Auto-refresh interval option, in seconds",
          },
          { seconds },
        );

  return (
    // `flex-wrap` and `min-w-0` for the same reason the page-level one has them: at 390px
    // this row is wider than the screen, and without wrapping it pushes the card sideways.
    <div
      className={cn(
        "flex min-w-0 flex-wrap items-center gap-1.5 text-xs text-muted-foreground",
        className,
      )}
    >
      <span className="tabular-nums" aria-live="off">
        {remaining === null
          ? intl.formatMessage({
              defaultMessage: "Not refreshing",
              description: "Shown instead of the countdown when auto-refresh is switched off",
            })
          : intl.formatMessage(
              {
                defaultMessage: "in {remaining}s",
                description: "Countdown to the next automatic refresh",
              },
              { remaining },
            )}
      </span>

      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-7"
        disabled={busy}
        onClick={now}
        aria-label={intl.formatMessage({
          defaultMessage: "Refresh now",
          description: "Button that reloads what this screen is showing immediately",
        })}
        title={intl.formatMessage({
          defaultMessage: "Refresh now",
          description: "Button that reloads what this screen is showing immediately",
        })}
      >
        <RefreshCw className={cn("size-3.5", busy && "animate-spin")} aria-hidden />
      </Button>

      <Select
        value={String(intervalSeconds)}
        onValueChange={(next) => choose(Number(next) as RefreshInterval)}
      >
        <SelectTrigger
          size="sm"
          className="h-7 w-auto gap-1 border-none bg-transparent px-1.5 text-xs shadow-none hover:bg-accent"
          aria-label={intl.formatMessage({
            defaultMessage: "How often to refresh",
            description: "Accessible label of the auto-refresh interval picker",
          })}
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent align="end">
          {REFRESH_INTERVALS.map((seconds) => (
            <SelectItem key={seconds} value={String(seconds)} className="text-xs">
              {label(seconds)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}

/**
 * The interval this device chose for a list, if it chose one. `null` is checked before
 * converting, because `Number(null)` is `0` and `0` is a real interval here — it means *off*.
 * Without that, a card nobody had ever chosen for read its own default as a deliberate "off",
 * and every list on the page sat still.
 */
function storedInterval(storageKey: string): RefreshInterval | null {
  if (typeof window === "undefined") return null;
  const stored = window.localStorage.getItem(`steel.refresh.${storageKey}`);
  if (stored === null) return null;
  const seconds = Number(stored);
  return REFRESH_INTERVALS.includes(seconds as RefreshInterval) ? (seconds as RefreshInterval) : null;
}
