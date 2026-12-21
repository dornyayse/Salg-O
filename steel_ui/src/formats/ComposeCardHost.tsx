import * as React from "react";

import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";

import { AddReadout } from "./AddReadout";
import { onComposeCard } from "./composeCard";
import { useFormatHost } from "./context";

/**
 * The card composer, raised from outside the format's screens (`requestComposeCard` — the
 * invented station's floating controls). Draws nothing until asked, and only on a demo race.
 */
export function ComposeCardHost() {
  const { t, event, can } = useFormatHost();
  const [open, setOpen] = React.useState(false);
  const allowed = event.demo && can.record;
  React.useEffect(() => (allowed ? onComposeCard(() => setOpen(true)) : undefined), [allowed]);
  if (!open || !allowed) return null;
  return (
    <Dialog open onOpenChange={(next) => !next && setOpen(false)}>
      <DialogContent className="sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle>{t("Put a card together")}</DialogTitle>
          <DialogDescription>
            {t(
              "Start from a runner or a course and a kind of run, change any punch, and read it: it goes through the reader as a real card does, so the dialogs, the results and the slip all follow.",
            )}
          </DialogDescription>
        </DialogHeader>
        <AddReadout demo close={() => setOpen(false)} />
      </DialogContent>
    </Dialog>
  );
}
