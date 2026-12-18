import { CookieIcon } from "lucide-react";
import { FormattedMessage } from "react-intl";

import { Button } from "@/components/ui/button";
import { useConsent } from "@/consent/ConsentProvider";

/**
 * Asks once, at the foot of the page, until the visitor decides (`consent/`). Never in the
 * prerendered HTML and never flashing at somebody who already answered: the status starts
 * as "loading" and only storage turns it into "undecided".
 */
export function ConsentBanner() {
  const { status, asks, acceptAll, rejectAll, openManager } = useConsent();
  if (!asks || status !== "undecided") return null;
  return (
    // `aside`, not a dialog: nothing is blocked while it is up, and announcing a modal that
    // is not one misleads a screen reader.
    <aside
      aria-labelledby="consent-banner-title"
      className="safe-bottom fixed inset-x-0 bottom-0 z-40 border-t bg-card/95 backdrop-blur"
    >
      <div className="mx-auto flex max-w-3xl flex-col gap-4 px-6 py-5 sm:flex-row sm:items-center">
        <CookieIcon className="size-5 shrink-0 text-primary" aria-hidden />
        <div className="flex-1 space-y-1">
          <p id="consent-banner-title" className="font-semibold">
            <FormattedMessage defaultMessage="We use cookies" description="Title of the cookie consent banner" />
          </p>
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Beyond what the site needs to work, we would like to measure how it is used and show race venues on a map (Google Maps, OpenStreetMap). These load only with your consent."
              description="Body of the cookie consent banner"
            />
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          {/* Reject as prominent as accept: a choice where refusing is harder than agreeing is
              not freely given. */}
          <Button size="sm" onClick={acceptAll}>
            <FormattedMessage defaultMessage="Accept" description="Cookie banner: accept every optional category" />
          </Button>
          <Button size="sm" variant="outline" onClick={rejectAll}>
            <FormattedMessage defaultMessage="Reject" description="Cookie banner: refuse every optional category" />
          </Button>
          <Button size="sm" variant="ghost" onClick={openManager}>
            <FormattedMessage defaultMessage="Manage cookies" description="Opens the cookie settings" />
          </Button>
        </div>
      </div>
    </aside>
  );
}
