import * as React from "react";
import { Tooltip as TooltipPrimitive } from "radix-ui";

import { cn } from "@/lib/utils";
import { usePortalTarget } from "@/components/ui/portalTarget";

/**
 * A short explanation on hover or focus — and on a tap, which a phone has instead of hover
 * and Radix's tooltip alone ignores.
 */
function Tooltip({
  content,
  children,
  className,
  onOpenChange,
}: {
  content: React.ReactNode;
  children: React.ReactNode;
  className?: string;
  /** Told whenever it opens or closes — for content worth fetching only once somebody looks. */
  onOpenChange?: (open: boolean) => void;
}) {
  const container = usePortalTarget();
  const [open, setOpenState] = React.useState(false);
  const setOpen = (next: boolean | ((was: boolean) => boolean)) =>
    setOpenState((was) => {
      const value = typeof next === "function" ? next(was) : next;
      if (value !== was) onOpenChange?.(value);
      return value;
    });
  return (
    <TooltipPrimitive.Provider delayDuration={150}>
      <TooltipPrimitive.Root open={open} onOpenChange={setOpen}>
        <TooltipPrimitive.Trigger
          asChild
          onClick={(e) => {
            e.preventDefault();
            setOpen((was) => !was);
          }}
        >
          {children}
        </TooltipPrimitive.Trigger>
        <TooltipPrimitive.Portal container={container}>
          <TooltipPrimitive.Content
            data-slot="tooltip-content"
            sideOffset={4}
            className={cn(
              "z-50 max-w-64 rounded-md bg-foreground px-2.5 py-1.5 text-xs text-background shadow-md data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=delayed-open]:animate-in data-[state=delayed-open]:fade-in-0 data-[state=instant-open]:animate-in data-[state=instant-open]:fade-in-0",
              className,
            )}
          >
            {content}
            <TooltipPrimitive.Arrow className="fill-foreground" />
          </TooltipPrimitive.Content>
        </TooltipPrimitive.Portal>
      </TooltipPrimitive.Root>
    </TooltipPrimitive.Provider>
  );
}

export { Tooltip };
