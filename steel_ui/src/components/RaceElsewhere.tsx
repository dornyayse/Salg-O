import { useQuery } from "@tanstack/react-query";
import { FormattedMessage } from "react-intl";

import { apis } from "@/api/client";
import type { MasterState } from "@/api/master";
import { Button } from "@/components/ui/button";
import { openExternally } from "@/lib/openExternally";
import { machineLabel } from "@/api/master";

/**
 * Where the race is running, for a machine that follows it and cannot load it.
 *
 * This machine's screens read a race it does not run from the cloud, so with the uplink
 * gone they fail — while the race goes on across the room, and this machine knows where
 * (`follows` on its own `GET master`). Shown under the error, so the way on is beside the
 * reason. That machine's page asks for the race's phrase: an account cannot be renewed with
 * no internet. `docs/RACE_DAY_SYNC.md`, *Follower agent*.
 */
export function RaceElsewhere({ eventId }: { eventId: string }) {
  const state = useQuery({
    queryKey: ["followed-machine", eventId],
    queryFn: async () =>
      (await apis.local.get<MasterState>(`/api/events/${encodeURIComponent(eventId)}/master`)).data,
    retry: false,
  });
  const follows = state.data?.follows;
  if (!follows?.lan_url) return null;
  const page = `${follows.lan_url.replace(/\/$/, "")}/events/${encodeURIComponent(eventId)}`;
  return (
    <div className="grid max-w-prose gap-2 rounded-md border bg-muted/40 px-3 py-2.5 text-sm">
      <p>
        <FormattedMessage
          defaultMessage="The race is running on {machine}, which this machine reaches over the venue's network. Open it there — it asks for the race's phrase."
          description="Under a failed event page on a machine that follows the race, naming the machine running it"
          values={{ machine: <span className="font-medium">{machineLabel(follows)}</span> }}
        />
      </p>
      <p className="font-mono text-xs select-all">{page}</p>
      <Button size="sm" variant="outline" className="justify-self-start" onClick={() => void openExternally(page)}>
        <FormattedMessage defaultMessage="Open it there" description="Opens the page of the machine running the race" />
      </Button>
    </div>
  );
}
