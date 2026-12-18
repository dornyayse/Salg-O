import { cn } from "@/lib/utils";

/**
 * The application's mark: an orienteering control flag with a compass needle on it.
 *
 * Drawn once, in `public/logo.svg`, and referenced here rather than copied in as JSX.
 * The same file is the favicon, and a mark with two definitions is a mark that ends up
 * drawn two different ways — the tab showing one thing and the bar above it another.
 *
 * The path is absolute because every server that carries this frontend serves it from the
 * root: steel_online, the desktop app, and a venue machine on its LAN address.
 *
 * `alt=""` on purpose. Wherever this appears the word "steel" is beside it, so a screen
 * reader announcing the mark as well would say the name twice.
 */
export function Logo({ className }: { className?: string }) {
  return (
    <img
      src="/logo.svg"
      alt=""
      // Sized in CSS rather than by attribute so a caller can ask for a different size,
      // but with width and height set so the line does not reflow when it loads.
      width={28}
      height={28}
      className={cn("size-7 shrink-0", className)}
    />
  );
}
