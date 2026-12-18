import type * as React from "react";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

/** What a chip's light says: listening or chosen, the demo's, coming back, or gone wrong. */
export type Light = "ok" | "demo" | "waiting" | "failed";

// The border carries the colour; inside, `.light-sweep` (index.css) moves tilted bands of it
// across the chip — there at a glance, never a block of colour in the bar. A background *image*,
// so it sits over the button's own background, light or dark, and its hover alike. The `dark:`
// border is not decoration: the outline button sets its own dark border, which wins over an
// unprefixed one, so without it the chip is plain in dark mode.
const TINTS: Record<Light, string> = {
  ok: "border-emerald-500/50 dark:border-emerald-500/50 light-sweep [--tint:var(--color-emerald-500)]",
  demo: "border-demo/50 dark:border-demo/50 light-sweep [--tint:var(--demo)]",
  waiting: "border-amber-500/50 dark:border-amber-500/50 light-sweep [--tint:var(--color-amber-500)]",
  failed: "border-destructive/50 dark:border-destructive/50 light-sweep [--tint:var(--destructive)]",
};

/**
 * **A chip in the bar that carries a light** — the station's and the printer's. An outline
 * button, small; with a `light` it takes that colour as its border and a slow tilted sweep
 * inside, and with none it is the plain chip. Anything else is a button's: a ref, `asChild`
 * triggers, `className`.
 */
export function LightChip({
  light,
  className,
  ...props
}: React.ComponentProps<typeof Button> & { light: Light | null }) {
  return <Button variant="outline" size="sm" className={cn(light && TINTS[light], className)} {...props} />;
}
