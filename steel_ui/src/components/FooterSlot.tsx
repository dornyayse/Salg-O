import { createContext, useContext, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

/**
 * **Where the site's footer is drawn.** At the foot of the page, except on a race's pages: there
 * the content column scrolls by itself from `lg` up (`routes/events.$eventId.tsx`), and a
 * footer below the frame would make the window scroll as well, carrying the bar's neighbours
 * with it. So the race's layout marks a place at the end of its content column and the root's
 * footer is drawn there. The footer stays the root's — it holds the locale the root owns.
 */
const SlotContext = createContext<{ slot: HTMLElement | null; setSlot: (el: HTMLElement | null) => void }>({
  slot: null,
  setSlot: () => {},
});

export function FooterSlotProvider({ children }: { children: ReactNode }) {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  return <SlotContext.Provider value={{ slot, setSlot }}>{children}</SlotContext.Provider>;
}

/** The footer, drawn in a layout's slot when one is on the page and in place otherwise. */
export function PlacedFooter({ children }: { children: ReactNode }) {
  const { slot } = useContext(SlotContext);
  return slot ? createPortal(children, slot) : <>{children}</>;
}

/** The place, at the end of a layout's own scrolling column. */
export function FooterSlot() {
  const { setSlot } = useContext(SlotContext);
  return <div ref={setSlot} />;
}
