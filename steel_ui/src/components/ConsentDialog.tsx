import { useStateFrom } from "@/lib/useStateFrom";
import { useId } from "react";
import { FormattedMessage } from "react-intl";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { ANALYTICS_CONFIGURED } from "@/consent/analytics";
import { useConsent } from "@/consent/ConsentProvider";

/** The categories one by one, from the banner or the footer's "Manage cookies". */
export function ConsentDialog() {
  const { managerOpen, closeManager, analytics, maps, save, rejectAll, acceptAll, asks } = useConsent();
  // Reopened, it shows what is saved, not whatever was toggled and abandoned last time.
  const [draft, setDraft] = useStateFrom({ analytics, maps }, `${managerOpen}|${analytics}|${maps}`);
  const analyticsId = useId();
  const mapsId = useId();
  if (!asks) return null;

  return (
    <Dialog open={managerOpen} onOpenChange={(open) => !open && closeManager()}>
      {/* A little wider than a dialog usually is, so its three choices sit in one row. */}
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage defaultMessage="Manage cookies" description="Opens the cookie settings" />
          </DialogTitle>
          <DialogDescription>
            <FormattedMessage
              id="consent.manageBody"
              defaultMessage="Decide category by category. You can change it at any time with “Manage cookies” at the bottom of the page."
              description="Cookie settings: how they work"
            />
          </DialogDescription>
        </DialogHeader>
        <div className="space-y-3">
          {/* Always on, and shown rather than hidden: a category the visitor cannot refuse is
              honest only if it is visible. */}
          <Category
            title={<FormattedMessage defaultMessage="Strictly necessary" description="Cookie category: needed to work" />}
            body={
              <FormattedMessage
                defaultMessage="Needed for the site to work: signing in, your language, theme and time format, and this choice. They cannot be turned off."
                description="Cookie category: what is necessary"
              />
            }
          >
            <Switch checked disabled aria-label="" />
          </Category>
          <Category
            id={analyticsId}
            title={<FormattedMessage defaultMessage="Analytics" description="Cookie category: measuring use" />}
            body={
              <>
                <FormattedMessage
                  defaultMessage="Google Analytics and Microsoft Clarity. They measure how many people visit and how the site is used. Everything works without them."
                  description="Cookie category: what analytics is"
                />
                {!ANALYTICS_CONFIGURED ? (
                  <span className="mt-1 block text-xs">
                    <FormattedMessage
                      defaultMessage="No analytics tool is set up right now, so nothing loads."
                      description="Cookie category: analytics is not configured"
                    />
                  </span>
                ) : null}
              </>
            }
          >
            <Switch id={analyticsId} checked={draft.analytics} onCheckedChange={(on) => setDraft((d) => ({ ...d, analytics: on }))} />
          </Category>
          <Category
            id={mapsId}
            title={<FormattedMessage defaultMessage="Maps" description="Cookie category: embedded maps" />}
            body={
              <FormattedMessage
                id="consent.mapsBody"
                defaultMessage="A map on a race's page, showing where it is: Google Maps, or OpenStreetMap where a race has several venues. They load from Google, which may set cookies, and from the OpenStreetMap Foundation, which sets none. Without it, a link to the map is shown instead."
                description="Cookie category: what the maps category is"
              />
            }
          >
            <Switch id={mapsId} checked={draft.maps} onCheckedChange={(on) => setDraft((d) => ({ ...d, maps: on }))} />
          </Category>
        </div>
        <DialogFooter>
          <Button variant="ghost" size="sm" onClick={rejectAll}>
            <FormattedMessage defaultMessage="Reject all" description="Cookie settings: refuse every optional category" />
          </Button>
          <Button variant="outline" size="sm" onClick={acceptAll}>
            <FormattedMessage defaultMessage="Accept all" description="Cookie settings: accept every optional category" />
          </Button>
          <Button size="sm" onClick={() => save(draft)}>
            <FormattedMessage defaultMessage="Save settings" description="Cookie settings: save the choice" />
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function Category({
  id,
  title,
  body,
  children,
}: {
  id?: string;
  title: React.ReactNode;
  body: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-start justify-between gap-4 rounded-lg border px-4 py-3">
      <div className="space-y-1">
        {id ? (
          <label htmlFor={id} className="font-medium">
            {title}
          </label>
        ) : (
          <p className="font-medium">{title}</p>
        )}
        <p className="text-sm text-muted-foreground">{body}</p>
      </div>
      {children}
    </div>
  );
}

/** The footer's way back to the choice — as easy to withdraw as it was to give. */
export function ManageCookiesLink({ className }: { className?: string }) {
  const { status, asks, openManager } = useConsent();
  if (!asks || status !== "decided") return null;
  return (
    <button type="button" onClick={openManager} className={className}>
      <FormattedMessage defaultMessage="Manage cookies" description="Opens the cookie settings" />
    </button>
  );
}
