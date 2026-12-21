import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/**
 * **A device this screen talks to, and its one action** — a station, a Reader BT, a slip
 * printer — drawn the same wherever one is set up: its mark in a ring, green once connected;
 * its name and a line saying how it stands; and the buttons. Not connected, the action is
 * under the name and as wide as the dialog on a phone, where a thumb finds it; connected, the
 * small buttons stay beside the name.
 */
export function DeviceBlock({
  icon,
  name,
  status,
  connected,
  help,
  children,
}: {
  icon: ReactNode;
  name: ReactNode;
  /** One line under the name: connected, not yet, dropped — or what the device says of itself. */
  status: ReactNode;
  connected: boolean;
  /** How to connect one, in small type under the block. */
  help?: ReactNode;
  /** The buttons. */
  children?: ReactNode;
}) {
  return (
    <div className="grid min-w-0 gap-3 text-sm">
      <div className={cn("flex min-w-0 gap-3", connected ? "flex-wrap items-center" : "flex-col sm:flex-row sm:items-center")}>
        <div className="flex min-w-0 flex-1 items-center gap-3">
          <span
            className={cn(
              "grid size-9 shrink-0 place-items-center rounded-full border [&_svg]:size-4",
              connected ? "border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400" : "bg-muted text-muted-foreground",
            )}
          >
            {icon}
          </span>
          <div className="grid min-w-0">
            <span className="truncate font-medium">{name}</span>
            <span className={cn("text-xs", connected ? "text-emerald-700 dark:text-emerald-400" : "text-muted-foreground")}>{status}</span>
          </div>
        </div>
        {children ? (
          <div className={cn("flex gap-2", connected ? "shrink-0 flex-wrap" : "flex-col sm:flex-row [&>*]:w-full sm:[&>*]:w-auto")}>{children}</div>
        ) : null}
      </div>
      {help ? <p className="text-xs text-muted-foreground">{help}</p> : null}
    </div>
  );
}
