import * as React from "react";
import { XIcon } from "lucide-react";
import { Dialog as DialogPrimitive } from "radix-ui";

import { cn } from "@/lib/utils";
import { PortalTargetProvider } from "@/components/ui/portalTarget";

/**
 * A panel that comes in from an edge and holds the full height of the screen.
 *
 * The same Radix dialog underneath as `ui/dialog` — the focus trap, the scroll lock, the
 * escape and the overlay are exactly the ones the rest of the application already uses, and
 * so is the portal target that keeps a popper opened *inside* it from being swallowed by the
 * scroll lock. What differs is only where it sits and how it arrives.
 *
 * **Why an edge and not the middle.** A centred box is right for a question — one decision,
 * answered, gone. Navigation is not a question: it is a place, it is as tall as it needs to
 * be, and it is opened from the corner of the screen it should appear to come out of. A
 * centred list of fifteen sections on a phone is a modal that has to be scrolled and dismissed
 * to get anywhere.
 */
function Drawer({ ...props }: React.ComponentProps<typeof DialogPrimitive.Root>) {
  return <DialogPrimitive.Root data-slot="drawer" {...props} />;
}

function DrawerTrigger({ ...props }: React.ComponentProps<typeof DialogPrimitive.Trigger>) {
  return <DialogPrimitive.Trigger data-slot="drawer-trigger" {...props} />;
}

function DrawerClose({ ...props }: React.ComponentProps<typeof DialogPrimitive.Close>) {
  return <DialogPrimitive.Close data-slot="drawer-close" {...props} />;
}

/** Which edge it comes from. `left` is "up and out of the way", which is where a menu lives. */
type Side = "left" | "right";

function DrawerContent({
  className,
  children,
  side = "left",
  showCloseButton = true,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Content> & {
  side?: Side;
  showCloseButton?: boolean;
}) {
  const [panel, setPanel] = React.useState<HTMLElement | null>(null);

  return (
    <DialogPrimitive.Portal data-slot="drawer-portal">
      <DialogPrimitive.Overlay
        data-slot="drawer-overlay"
        className="fixed inset-0 z-50 bg-black/50 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:animate-in data-[state=open]:fade-in-0"
      />
      <DialogPrimitive.Content
        ref={setPanel}
        data-slot="drawer-content"
        className={cn(
          // `svh`, not `vh`: a phone's address bar collapses as the page scrolls, and a panel
          // measured against the tall viewport hides its own last row behind the browser's.
          "fixed inset-y-0 z-50 flex h-svh w-[85vw] max-w-sm flex-col gap-4 overflow-y-auto border bg-background p-5 pt-[calc(1.25rem+env(safe-area-inset-top))] pb-[calc(1.25rem+env(safe-area-inset-bottom))] shadow-lg duration-200 data-[state=closed]:animate-out data-[state=open]:animate-in",
          side === "left"
            ? "left-0 border-l-0 data-[state=closed]:slide-out-to-left data-[state=open]:slide-in-from-left"
            : "right-0 border-r-0 data-[state=closed]:slide-out-to-right data-[state=open]:slide-in-from-right",
          className,
        )}
        {...props}
      >
        <PortalTargetProvider value={panel}>{children}</PortalTargetProvider>
        {showCloseButton ? (
          <DialogPrimitive.Close
            data-slot="drawer-close"
            className="absolute top-[calc(1rem+env(safe-area-inset-top))] right-4 cursor-pointer rounded-xs opacity-70 transition-opacity hover:opacity-100 focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-none disabled:pointer-events-none [&_svg:not([class*='size-'])]:size-4"
          >
            <XIcon />
            <span className="sr-only">Close</span>
          </DialogPrimitive.Close>
        ) : null}
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  );
}

function DrawerHeader({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="drawer-header"
      className={cn("grid shrink-0 gap-1 pr-8 text-left", className)}
      {...props}
    />
  );
}

function DrawerTitle({ className, ...props }: React.ComponentProps<typeof DialogPrimitive.Title>) {
  return (
    <DialogPrimitive.Title
      data-slot="drawer-title"
      className={cn("truncate text-base font-semibold", className)}
      {...props}
    />
  );
}

function DrawerDescription({
  className,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Description>) {
  return (
    <DialogPrimitive.Description
      data-slot="drawer-description"
      className={cn("text-xs text-muted-foreground", className)}
      {...props}
    />
  );
}

export {
  Drawer,
  DrawerClose,
  DrawerContent,
  DrawerDescription,
  DrawerHeader,
  DrawerTitle,
  DrawerTrigger,
};
