import { Link } from "@tanstack/react-router";
import { AlertTriangle, ChevronLeftIcon, ChevronRightIcon, CircleAlert, Info } from "lucide-react";
import { useState, type ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import type { EventSummary } from "@/api/events";
import { isChangingHands, useEventMaster } from "@/api/master";
import {
  type CheckSeverity,
  type ReadinessItem,
  useEventPlugins,
  useEventReadiness,
} from "@/api/plugins";
import { buttonVariants } from "@/components/ui/button";
import { useFormatTranslators } from "@/formats/catalog";
import { cn } from "@/lib/utils";

/**
 * How each severity is drawn.
 *
 * Colour *and* an icon, never colour alone: "blocking" and "warning" are the difference
 * between an event that cannot run and one that merely has work left, and a red-green
 * distinction is not something to bet that on.
 */
const STYLES: Record<CheckSeverity, { box: string; icon: typeof Info }> = {
  blocking: {
    // `text-destructive`, not `text-destructive-foreground`: the -foreground token is the
    // colour that goes *on* a destructive fill, which is near-white, and this box is a
    // tenth-opacity tint rather than a fill — so the message came out white on pale pink
    // and the action beside it was all but invisible.
    box: "border-destructive/40 bg-destructive/10 text-destructive",
    icon: CircleAlert,
  },
  warning: {
    box: "border-amber-500/40 bg-amber-500/10 text-amber-900 dark:text-amber-100",
    icon: AlertTriangle,
  },
  info: { box: "border-border bg-muted/50 text-foreground", icon: Info },
};

/**
 * What this event's plugins say still needs doing, on the page an organiser lands on.
 *
 * The conditions are declared by the plugins and evaluated server-side — the host has no
 * idea that an orienteering race needs classes before it can hold entries. Putting them
 * here rather than inside each plugin's own screens is the whole point: a warning shown
 * only on the classes page is a warning seen only by someone who already went looking.
 *
 * Renders nothing when everything passes, so a ready event has no empty banner sitting
 * on it saying so. **One at a time**: three boxes stacked pushed the page down before it had
 * said anything of its own, so the first is shown and a switcher in it steps to the others.
 */
export function ReadinessNotices({
  event,
  here,
}: {
  event: EventSummary;
  /** The stage on screen: a notice it fixes keeps its words and loses its button. */
  here?: string;
}) {
  const intl = useIntl();
  const readiness = useEventReadiness(event.id);
  const { data: plugins } = useEventPlugins(event.id);
  const items = readiness.data ?? [];
  // Each message is the declaring plugin's own English source text, so it is translated
  // against that plugin's catalogue rather than the app's.
  const t = useFormatTranslators();
  // While the race changes hands every screen is read-only, so a button leading to the fix
  // would lead to a page that cannot make it. The banner above says why, and for how long.
  const frozen = isChangingHands(useEventMaster(event.id).data?.master);
  const [active, setActive] = useState(0);

  if (items.length === 0) {
    return null;
  }
  const current = Math.min(active, items.length - 1);
  const item = items[current];

  return (
    <section
      className="space-y-2"
      aria-label={intl.formatMessage({
        defaultMessage: "Outstanding setup",
        description: "Accessible name of the list of setup notices on an event",
      })}
    >
      <Notice
        key={`${item.plugin_id}:${item.check_id}`}
        item={item}
        eventId={event.id}
        // Which stage fixes this, if any. A check names the collection it is unhappy
        // about, and a stage names the collection it shows, so the two meet here: "no
        // entries yet" leads to the entries. A plugin that declares no such stage —
        // or one that is not this event's format at all — keeps its own page.
        stageId={
          item.plugin_id === event.schema?.plugin_id
            ? (plugins
                .find((plugin) => plugin.id === item.plugin_id)
                ?.manifest.stages?.find((stage) => stage.collection === item.collection)?.id ??
              null)
            : null
        }
        t={t}
        frozen={frozen}
        here={here}
        switcher={
          items.length > 1 ? (
            <div className="flex shrink-0 items-center gap-0.5 rounded-md border bg-background text-xs text-foreground tabular-nums">
              <button
                type="button"
                className="cursor-pointer rounded-l-md p-1.5 hover:bg-muted"
                aria-label={intl.formatMessage({
                  defaultMessage: "Previous notice",
                  description: "Button stepping back through an event's setup notices",
                })}
                onClick={() => setActive((current - 1 + items.length) % items.length)}
              >
                <ChevronLeftIcon className="size-3.5" aria-hidden />
              </button>
              <span className="px-0.5">
                {current + 1} / {items.length}
              </span>
              <button
                type="button"
                className="cursor-pointer rounded-r-md p-1.5 hover:bg-muted"
                aria-label={intl.formatMessage({
                  defaultMessage: "Next notice",
                  description: "Button stepping forward through an event's setup notices",
                })}
                onClick={() => setActive((current + 1) % items.length)}
              >
                <ChevronRightIcon className="size-3.5" aria-hidden />
              </button>
            </div>
          ) : null
        }
      />
    </section>
  );
}

function Notice({
  item,
  eventId,
  stageId,
  t,
  frozen,
  here,
  switcher,
}: {
  item: ReadinessItem;
  eventId: string;
  /** The stage that fixes this, when the event's format declares one for it. */
  stageId: string | null;
  t: (pluginId: string, message: string) => string;
  frozen: boolean;
  here?: string;
  /** Stepping to the other notices, when there are any. */
  switcher?: ReactNode;
}) {
  const style = STYLES[item.severity] ?? STYLES.warning;
  const Icon = style.icon;

  return (
    // Narrow, the button goes under the words rather than beside them, where it squeezed a
    // sentence into a column four words wide.
    <div className={cn("flex flex-wrap items-start gap-x-3 gap-y-2 rounded-lg border px-4 py-3", style.box)}>
      <Icon className="mt-0.5 size-4 shrink-0" aria-hidden />
      <div className="min-w-0 flex-1 basis-48">
        <p className="text-sm">{t(item.plugin_id, item.message)}</p>
        <p className="mt-0.5 hidden text-xs opacity-70 sm:block">
          <FormattedMessage
            defaultMessage="From {plugin}"
            description="Attribution of a readiness warning to the plugin that declared it"
            values={{ plugin: t(item.plugin_id, item.plugin_name) }}
          />
        </p>
      </div>
      {/* Straight to the stage that fixes it. A warning that can only say "something is
          wrong somewhere in this plugin" is most of the way to being no warning at all. */}
      {/* Not on the page it would lead to: a button that reloads the screen it is on reads
          as broken. */}
      {frozen || (stageId !== null && stageId === here) ? null : (
        <Link
          to="/events/$eventId/stage/$stageId"
          params={{ eventId, stageId: stageId ?? item.plugin_id }}
          className={cn(buttonVariants({ variant: "outline", size: "sm" }), "shrink-0 bg-background")}
        >
          {item.action_label ? (
            t(item.plugin_id, item.action_label)
          ) : (
            <FormattedMessage
              defaultMessage="Open"
              description="Fallback label of the link fixing a readiness warning"
            />
          )}
        </Link>
      )}
      {/* Last, so it stays put while the button beside it changes width notice to notice. */}
      {switcher}
    </div>
  );
}
