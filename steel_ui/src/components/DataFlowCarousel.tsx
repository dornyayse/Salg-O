import { useEffect, useState, type ReactNode } from "react";
import { ChevronLeftIcon, ChevronRightIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { DataFlowDrawing, type Holder } from "@/components/DataFlowCard";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

/** How long each state stays before the next. */
const EVERY_MS = 6000;

/**
 * **Where a race's data goes, in its two states**, one under the other: the same drawing an
 * event's home page shows (`DataFlowCard`), for the front page, where a picture says "it works
 * with no internet" better than a paragraph. In the cloud first; then a machine at the finish,
 * which is either a laptop or a phone — those two take turns, by themselves, waiting while
 * pointed at, and can be stepped through by hand.
 */
export function DataFlowCarousel() {
  const intl = useIntl();
  const states: {
    title: ReactNode;
    caption: ReactNode;
    machine: Holder | null;
  }[] = [
    {
      title: (
        <FormattedMessage
          defaultMessage="In the cloud"
          description="Front page data-flow carousel: no machine holds the race"
        />
      ),
      caption: (
        <FormattedMessage
          defaultMessage="Before race day: every device writes straight to the server on the internet. Nothing to set up."
          description="Front page data-flow carousel: the cloud state"
        />
      ),
      machine: null,
    },
    {
      title: (
        <FormattedMessage
          defaultMessage="A laptop at the finish"
          description="Front page data-flow carousel: a Windows machine holds the race"
        />
      ),
      caption: (
        <FormattedMessage
          defaultMessage="The laptop takes the race and every change is made on it. Phones at the venue reach it over the local network, with no internet; the cloud catches up when there is one."
          description="Front page data-flow carousel: the laptop state"
        />
      ),
      machine: {
        name: intl.formatMessage({
          defaultMessage: "The laptop at the finish",
          description: "Front page data-flow carousel: the laptop",
        }),
        host: "windows",
      },
    },
    {
      title: (
        <FormattedMessage
          defaultMessage="A phone at the finish"
          description="Front page data-flow carousel: an Android phone holds the race"
        />
      ),
      caption: (
        <FormattedMessage
          defaultMessage="A phone can run the race just the same, with the SPORTident station on a cable — and hand it back to the cloud afterwards."
          description="Front page data-flow carousel: the phone state"
        />
      ),
      machine: {
        name: intl.formatMessage({
          defaultMessage: "The phone at the finish",
          description: "Front page data-flow carousel: the phone",
        }),
        host: "android",
      },
    },
  ];
  const [cloud, ...venue] = states;
  const [index, setIndex] = useState(0);
  const [paused, setPaused] = useState(false);
  // Restarted whenever the slide changes — by itself or by a click — so a slide stepped to
  // by hand gets its full time too.
  useEffect(() => {
    if (paused) return;
    const timer = window.setTimeout(() => setIndex((i) => (i + 1) % venue.length), EVERY_MS);
    return () => window.clearTimeout(timer);
  }, [paused, index, venue.length]);
  const go = (by: number) => setIndex((i) => (i + by + venue.length) % venue.length);

  // Two rows sharing the card's height, each centred in its own.
  return (
    <div className="mt-3 grid flex-1 grid-rows-[1fr_auto_1fr] gap-4">
      <div className="grid content-center justify-items-center gap-2 text-center">
        <p className="text-sm font-medium">{cloud.title}</p>
        <DataFlowDrawing machine={cloud.machine} you={null} scale={1.5} />
        <p className="max-w-prose text-sm text-muted-foreground">{cloud.caption}</p>
      </div>
      <div className="h-px bg-border" />
      <div
        className="grid content-center gap-3"
        // Waits only while pointed at. Not on focus: a clicked arrow keeps it, and the carousel
        // stood still after every click until somebody clicked elsewhere.
        onMouseEnter={() => setPaused(true)}
        onMouseLeave={() => setPaused(false)}
        aria-roledescription="carousel"
      >
        {/* Every slide in one cell, so the next fades in as the last fades out and the card
            keeps the height of the tallest. */}
        <div className="grid">
          {venue.map((slide, i) => (
            <div
              key={i}
              aria-hidden={i !== index}
              className={cn(
                "col-start-1 row-start-1 grid justify-items-center gap-2 text-center transition-opacity duration-700 ease-in-out",
                i === index ? "opacity-100" : "pointer-events-none opacity-0",
              )}
            >
              <p className="text-sm font-medium">{slide.title}</p>
              <DataFlowDrawing machine={slide.machine} you={null} scale={1.5} />
              <p className="max-w-prose text-sm text-muted-foreground">{slide.caption}</p>
            </div>
          ))}
        </div>
        <div className="flex items-center justify-center gap-2">
          <Button
            type="button"
            size="icon"
            variant="ghost"
            className="size-8"
            onClick={() => go(-1)}
            aria-label={intl.formatMessage({ defaultMessage: "Previous", description: "Carousel: previous state" })}
          >
            <ChevronLeftIcon />
          </Button>
          {venue.map((_, i) => (
            <button
              key={i}
              type="button"
              onClick={() => setIndex(i)}
              aria-label={intl.formatMessage({ defaultMessage: "State {n}", description: "Carousel: jump to one state" }, { n: i + 1 })}
              aria-current={i === index}
              className={cn(
                "size-2.5 cursor-pointer rounded-full transition-colors",
                i === index ? "bg-primary" : "bg-muted-foreground/30 hover:bg-muted-foreground/60",
              )}
            />
          ))}
          <Button
            type="button"
            size="icon"
            variant="ghost"
            className="size-8"
            onClick={() => go(1)}
            aria-label={intl.formatMessage({ defaultMessage: "Next", description: "Carousel: next state" })}
          >
            <ChevronRightIcon />
          </Button>
        </div>
      </div>
    </div>
  );
}
