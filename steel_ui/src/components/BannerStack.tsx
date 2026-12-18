import { ChevronLeftIcon, ChevronRightIcon } from "lucide-react";
import { createContext, useContext, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useIntl } from "react-intl";

/**
 * **The warnings under the header, one at a time.** The program's own (a slowed network, an
 * update) and a race's (storage, the uplink, the outbox, where writes go) used to stack as
 * separate bars, four or five deep on a bad day at the finish. They share one place now: the
 * first is shown, and a switcher on its right steps through the rest.
 *
 * Every banner still decides for itself whether it has anything to say — most render nothing
 * most of the time — so the stack counts what actually drew something rather than what was
 * mounted, and a hidden one stays mounted, its polling and its state carrying on.
 *
 * A race's banners are rendered inside the race's layout, below the stack in the tree;
 * `StackedBanners` hands them over through a portal so the two sets read as one.
 */
const SlotContext = createContext<{ slot: HTMLElement | null; setSlot: (el: HTMLElement | null) => void }>({
  slot: null,
  setSlot: () => {},
});

/** Around the whole page, so a race's layout can reach the stack drawn above it. */
export function BannerSlotProvider({ children }: { children: ReactNode }) {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  return <SlotContext.Provider value={{ slot, setSlot }}>{children}</SlotContext.Provider>;
}

/** The stack itself, under the header. Its children are `Banner`s. */
export function BannerStack({ children }: { children: ReactNode }) {
  const intl = useIntl();
  const { setSlot } = useContext(SlotContext);
  const ref = useRef<HTMLDivElement>(null);
  const [count, setCount] = useState(0);
  const [active, setActive] = useState(0);

  // Which banners drew something, recounted whenever any of them changes.
  useLayoutEffect(() => {
    const root = ref.current;
    if (!root) return;
    const recount = () => {
      const shown = [...root.querySelectorAll<HTMLElement>("[data-banner]")].filter((el) => el.childElementCount > 0);
      setCount(shown.length);
    };
    recount();
    const observer = new MutationObserver(recount);
    observer.observe(root, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, []);

  const current = count ? Math.min(active, count - 1) : 0;
  // Only the current one shows; the others keep running, hidden.
  useLayoutEffect(() => {
    const root = ref.current;
    if (!root) return;
    const shown = [...root.querySelectorAll<HTMLElement>("[data-banner]")].filter((el) => el.childElementCount > 0);
    shown.forEach((el, i) => {
      el.hidden = i !== current;
    });
  });

  return (
    <div ref={ref} className={count > 1 ? "relative [&_[data-banner]>*]:pr-28" : "relative"}>
      {children}
      <div ref={setSlot} className="contents" />
      {count > 1 ? (
        <div className="absolute top-1.5 right-2 flex items-center gap-0.5 rounded-md border bg-background/80 text-xs tabular-nums shadow-sm backdrop-blur lg:right-4">
          <button
            type="button"
            className="cursor-pointer rounded-l-md p-1 hover:bg-muted"
            aria-label={intl.formatMessage({ defaultMessage: "Previous warning", description: "Button stepping back through the warnings under the header" })}
            onClick={() => setActive((current - 1 + count) % count)}
          >
            <ChevronLeftIcon className="size-3.5" aria-hidden />
          </button>
          <span className="px-0.5">
            {current + 1} / {count}
          </span>
          <button
            type="button"
            className="cursor-pointer rounded-r-md p-1 hover:bg-muted"
            aria-label={intl.formatMessage({ defaultMessage: "Next warning", description: "Button stepping forward through the warnings under the header" })}
            onClick={() => setActive((current + 1) % count)}
          >
            <ChevronRightIcon className="size-3.5" aria-hidden />
          </button>
        </div>
      ) : null}
    </div>
  );
}

/** One warning in the stack; renders as nothing when its content does. */
export function Banner({ children }: { children: ReactNode }) {
  return <div data-banner>{children}</div>;
}

/** A layout's own banners, drawn in the stack above it (or in place, with no stack on the page). */
export function StackedBanners({ children }: { children: ReactNode }) {
  const { slot } = useContext(SlotContext);
  return slot ? createPortal(children, slot) : <>{children}</>;
}
