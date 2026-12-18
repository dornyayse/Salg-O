import * as React from "react";
import { TriangleAlertIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { cn } from "@/lib/utils";

/**
 * A toolbar button for the cards a station read that belong to nobody, and the list of them
 * behind it — the finish's unclaimed reads (`UnclaimedReads`) and the start's strays
 * (`multiday/StrayCards`). Two lists, because the two are answered differently: a read is
 * given to a runner, a card at the start becomes a runner's card. One look, so the desk and
 * the start box learn it once.
 *
 * Quiet at zero and amber with the count otherwise: it is always in the same place, so
 * somebody who has been told "there's a stray card" knows where to look.
 */
export function StrayAlert({
  count,
  label,
  title,
  description,
  round,
  children,
}: {
  count: number;
  /** What the button says to a screen reader and on hover. */
  label: string;
  title: string;
  description: string;
  /** `rounded-full` for the start's pill, the grid's own shape otherwise. */
  round?: boolean;
  /** The list, handed a way to close the dialog — answering one opens another. */
  children: (close: () => void) => React.ReactNode;
}) {
  const [open, setOpen] = React.useState(false);
  const close = React.useCallback(() => setOpen(false), []);
  return (
    <>
      <Button
        type="button"
        size="sm"
        variant={count > 0 ? "outline" : "ghost"}
        className={cn(
          "relative gap-1.5",
          round ? "h-8 rounded-full px-2" : "h-8",
          count > 0
            ? "border-amber-500/60 text-amber-700 hover:text-amber-800 dark:text-amber-400"
            : "text-muted-foreground",
        )}
        aria-label={`${label}: ${count}`}
        title={label}
        onClick={() => setOpen(true)}
      >
        <TriangleAlertIcon className="size-4" aria-hidden />
        <span className="tabular-nums">{count}</span>
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>{description}</DialogDescription>
          </DialogHeader>
          {open ? children(close) : null}
        </DialogContent>
      </Dialog>
    </>
  );
}
