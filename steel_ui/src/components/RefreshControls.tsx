import { RefreshCw } from "lucide-react";
import { useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  SelectSeparator,
} from "@/components/ui/select";
import {
  REFRESH_INTERVALS,
  type RefreshInterval,
  useCountdown,
  useRefreshClock,
} from "@/lib/autoRefresh";
import { cn } from "@/lib/utils";
import { useAnyRaceLive, useLiveChoice } from "@/api/raceLive";

/** The picker item that switches live updates rather than choosing an interval. */
const LIVE_TOGGLE = "live";

/**
 * When this screen last looked, and how to make it look now.
 *
 * # Why the countdown is the point
 *
 * A page that quietly refreshes itself is indistinguishable from a page that has stopped
 * working. Both show a table that is not moving, and at a finish tent the difference
 * decides whether somebody reloads the browser, restarts the machine, or goes and finds
 * whoever set it up. The countdown answers it without anybody having to ask: a number
 * ticking down is a page that is still connected to the race, and a number that has
 * stopped is a page that is not.
 *
 * The button beside it exists because thirty seconds is a long time when a runner is
 * standing at the desk waiting to be told their time. It refreshes and restarts the
 * countdown, so pressing it never means the next automatic refresh lands a second later.
 *
 * Used by the host's own screens and, through `ui.RefreshControls` on the plugin host
 * object, by the bundles — so one page has one countdown wherever it is drawn.
 */
export function RefreshControls({
  className,
  /** Hides the interval picker, for a header with no room for it. */
  compact = false,
  /**
   * The button alone, for a page whose freshness is nobody's worry — the events list, where
   * a race appearing a minute late misleads no one. It still refreshes on the clock.
   */
  bare = false,
  /**
   * For a results page (`LiveKind` in `api/raceLive`): live is off unless chosen, and
   * `mayChoose` — the person organises the race — is who is offered the choice.
   */
  results,
}: {
  className?: string;
  compact?: boolean;
  bare?: boolean;
  results?: { mayChoose: boolean };
}) {
  const intl = useIntl();
  const { intervalSeconds, setIntervalSeconds, nextAt, refreshNow, paused } = useRefreshClock();
  const remaining = useCountdown(nextAt);
  // A race's changes pushed to this page (`api/raceLive`): nothing to count down to.
  const kind = results ? "results" : "work";
  const live = useAnyRaceLive(kind);
  // Live can be switched off: the page then refreshes on the clock alone, as it always did.
  const [liveOn, setLiveOn] = useLiveChoice(kind);
  const offersLive = !results || results.mayChoose;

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
    // `flex-wrap` and `min-w-0` are not decoration. At 390px the countdown, the button
    // and the interval picker come to about 440px, and without wrapping this row pushed
    // the whole event overview sideways — a page that scrolls horizontally on a phone,
    // caused by the one control that was supposed to be unobtrusive.
    <div
      className={cn(
        "flex min-w-0 flex-wrap items-center justify-end gap-1.5 text-xs text-muted-foreground",
        className,
      )}
    >
      {bare ? null : live && !paused ? (
        <span
          className="flex items-center gap-1.5 text-emerald-600 dark:text-emerald-400"
          title={intl.formatMessage({
            defaultMessage: "Changes arrive as they happen; the timer still runs behind them.",
            description: "Tooltip on the live mark beside the refresh button, while a race's changes are pushed to the page",
          })}
        >
          <span className="size-2 animate-pulse rounded-full bg-emerald-500" aria-hidden />
          {intl.formatMessage({ defaultMessage: "live", description: "Shown instead of the refresh countdown while a race's changes are pushed to the page" })}
        </span>
      ) : (
        <span className="tabular-nums" aria-live="off">
          {paused
            ? intl.formatMessage({
                defaultMessage: "Paused",
                description: "Shown instead of the countdown while the tab is in the background",
              })
            : remaining === null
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
      )}

      <Button
        type="button"
        variant="ghost"
        size="icon"
        className={bare ? "size-8" : "size-7"}
        onClick={refreshNow}
        aria-label={intl.formatMessage({
          defaultMessage: "Refresh now",
          description: "Button that reloads what this screen is showing immediately",
        })}
        title={intl.formatMessage({
          defaultMessage: "Refresh now",
          description: "Button that reloads what this screen is showing immediately",
        })}
      >
        <RefreshCw className={bare ? "size-4" : "size-3.5"} aria-hidden />
      </Button>

      {!compact && !bare && (
        <Select
          value={String(intervalSeconds)}
          onValueChange={(next) => {
            if (next === LIVE_TOGGLE) setLiveOn(!liveOn);
            else setIntervalSeconds(Number(next) as RefreshInterval);
          }}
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
              <SelectItem key={seconds} value={String(seconds)}>
                {label(seconds)}
              </SelectItem>
            ))}
            {offersLive ? (
              <>
                <SelectSeparator />
                {/* Not an interval: whether changes are also pushed. Chosen, it flips; the
                    interval stays what it was. */}
                <SelectItem value={LIVE_TOGGLE}>
                  {liveOn
                    ? intl.formatMessage({ defaultMessage: "Live updates: on", description: "Refresh picker: live updates are on; choosing it switches them off" })
                    : intl.formatMessage({ defaultMessage: "Live updates: off", description: "Refresh picker: live updates are off; choosing it switches them on" })}
                </SelectItem>
              </>
            ) : null}
          </SelectContent>
        </Select>
      )}
    </div>
  );
}
