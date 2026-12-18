import { ArrowRightLeft, CloudOff, Globe } from "lucide-react";
import { useSyncExternalStore } from "react";
import { FormattedMessage } from "react-intl";

import type { EventSummary } from "@/api/events";
import {
  isChangingHands,
  useEventMaster,
  transportOf,
  watchTransport,
  writesAreBlocked,
  machineLabel,
} from "@/api/master";

/**
 * Where the changes typed on this screen are going, when it is not the obvious place.
 *
 * Three situations, and the difference between them is the whole reason this exists:
 *
 * * **Read-only.** The race is being run on the venue's own network and this browser has
 *   no way on to it. Nothing typed here can reach the master, so the screens are
 *   read-only and this says why — otherwise the only explanation anyone gets is a
 *   refusal after they have typed a competitor in.
 * * **Through the cloud.** The master is reachable, but not directly: this machine is
 *   somewhere else, so changes travel up to steel_online and are collected from there.
 *   They arrive, in order, with a receipt — but seconds later rather than at once, and
 *   somebody entering a start list needs to know which of the two they are doing.
 * * **Nothing to say.** Directly on the master, or no master at all.
 *
 * Deliberately separate from the outbox banner, which counts what is *waiting*. This is
 * about the route, and it is true even when nothing is waiting at all.
 */
export function WriteRouteBanner({ event }: { event: EventSummary }) {
  const state = useEventMaster(event.id);
  const master = state.data?.master ?? null;
  const isMaster = state.data?.is_master ?? false;

  // The transport is not React state — it is set deep inside a write — so it is
  // subscribed to rather than polled. Without this the banner would appear only when
  // something else happened to re-render the page.
  const via = useSyncExternalStore(
    watchTransport,
    () => transportOf(event.id),
    () => null,
  );

  // The race changing hands: for a few seconds nobody writes, the borrower included, and
  // every screen says why rather than letting a form fail.
  if (master && isChangingHands(master)) {
    return (
      <div
        role="status"
        className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-amber-500/10 px-4 py-2 text-sm lg:px-6"
      >
        <ArrowRightLeft className="size-4 shrink-0" aria-hidden />
        <span>
          {master.phase === "lending" ? (
            <FormattedMessage
              defaultMessage="Moving the race to {machine}. Nothing can be changed until it has its copy, which takes a few seconds."
              description="Banner while a machine is copying the race down after taking it"
              values={{ machine: <span className="font-medium">{machineLabel(master)}</span> }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="{machine} is handing the race back to the cloud. Nothing can be changed until everything it holds has arrived."
              description="Banner while the machine running the race sends everything up before giving it back"
              values={{ machine: <span className="font-medium">{machineLabel(master)}</span> }}
            />
          )}
        </span>
      </div>
    );
  }

  // The app's own window writes to itself; there is no route to explain.
  if (!master || isMaster) return null;

  if (writesAreBlocked(master)) {
    return (
      <div
        role="status"
        className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-muted px-4 py-2 text-sm lg:px-6"
      >
        <CloudOff className="size-4 shrink-0" aria-hidden />
        <span>
          <FormattedMessage
            defaultMessage="{machine} is running this event on the venue's own network and is not taking changes over the internet. This is a read-only view."
            description="Banner shown when the master refuses cloud changes and this client has no LAN route"
            values={{ machine: <span className="font-medium">{machineLabel(master)}</span> }}
          />
        </span>
      </div>
    );
  }

  if (via !== "cloud") return null;

  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-sky-500/10 px-4 py-2 text-sm lg:px-6"
    >
      <Globe className="size-4 shrink-0" aria-hidden />
      <span>
        <FormattedMessage
          defaultMessage="This machine cannot reach {machine} directly, so changes are going through the cloud for it to collect. They arrive in order, a few seconds later."
          description="Banner shown when changes are relayed through the cloud rather than over the LAN"
          values={{ machine: <span className="font-medium">{machineLabel(master)}</span> }}
        />
      </span>
    </div>
  );
}
