import { Suspense, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { canManage, useEvent } from "@/api/events";
import { useEventMaster } from "@/api/master";
import { SyncHistory } from "@/components/EventHistoryGraph";
import { CloudMark } from "@/components/DataFlowCard";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogTrigger } from "@/components/ui/dialog";

/**
 * **Where this race is kept in step**, in the event bar beside the station and the printer:
 * who runs it, drawn as the data-flow drawing draws it, and what that means one tap away.
 *
 * One state so far — **the cloud runs the race**: the drawing's green cloud. A machine holding
 * the race, a race changing hands and a cloud that cannot be reached are to come; until they
 * do, the pill stands aside rather than showing a cloud that is not in charge.
 */
export function SyncPill({ eventId }: { eventId: string }) {
  const intl = useIntl();
  const [open, setOpen] = useState(false);
  const state = useEventMaster(eventId);
  const { data: event } = useEvent(eventId);
  if (!state.data || state.data.master) return null;

  const title = intl.formatMessage({
    defaultMessage: "Synchronization: the cloud runs this race, and everyone writes straight to it",
    description: "Tooltip of the synchronization button in the event bar while the cloud runs the race",
  });
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button variant="outline" size="sm" className="shrink-0 px-2" title={title} aria-label={title}>
          <CloudMark className="h-4 w-auto" />
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage
              defaultMessage="Synchronization"
              description="Heading of the synchronization dialog opened from the event bar"
            />
          </DialogTitle>
        </DialogHeader>
        <div className="grid justify-items-center gap-4 py-4 text-center">
          <CloudMark className="h-20 w-auto" />
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Everything is written to the cloud and read from there."
              description="Synchronization dialog while the cloud runs the race, under the green cloud"
            />
          </p>
        </div>
        {/* What has been written, as the front page draws it — for those who may read the
            history. Loaded when the dialog opens, not with the bar. */}
        {open && canManage(event.role) ? (
          <Suspense fallback={null}>
            <SyncHistory eventId={eventId} />
          </Suspense>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}
