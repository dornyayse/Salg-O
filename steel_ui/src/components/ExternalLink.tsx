import type { AnchorHTMLAttributes } from "react";

import { can } from "@/lib/environment";
import { openExternally } from "@/lib/openExternally";

/**
 * A link off steel — a driver's page, a support table — that opens beside the race rather than
 * over it: a new tab in a browser, and the system browser inside the app's window or the APK,
 * where `target="_blank"` alone does nothing (`lib/openExternally.ts`).
 */
export function ExternalLink({ href, onClick, ...rest }: AnchorHTMLAttributes<HTMLAnchorElement> & { href: string }) {
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer"
      onClick={(e) => {
        onClick?.(e);
        if (e.defaultPrevented || can.openLinksInNewTabs()) return;
        e.preventDefault();
        void openExternally(href);
      }}
      {...rest}
    />
  );
}
