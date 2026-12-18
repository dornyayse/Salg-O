import { useQuery } from "@tanstack/react-query";
import { Link, useCanGoBack, useNavigate, useRouter } from "@tanstack/react-router";
import { Maximize2Icon } from "lucide-react";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useAuthUser } from "@/auth/useAuth";
import { competitionQuery, EventInfoView } from "@/components/EventInfoView";
import { passwordProbe } from "@/components/EventPasswordGate";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";

/**
 * A race opened from the events list: its own page
 * (`EventInfoView`) in a dialog over the list, at its own address (the link masks the list's
 * `?open=` as `/events/{handle}/info`). Closing steps back — the same as the browser's back
 * button, which closes it too — or, arrived at some other way, drops `open` from the address.
 */
export function EventDialog({ open }: { open?: string }) {
  const navigate = useNavigate();
  const router = useRouter();
  const canGoBack = useCanGoBack();
  const intl = useIntl();
  const close = () => {
    if (canGoBack) router.history.back();
    else
      void navigate({
        to: ".",
        search: ((prev: Record<string, unknown>) => ({ ...prev, open: undefined })) as never,
        replace: true,
        resetScroll: false,
      });
  };
  // **Opened once its page is here**, not before: a dialog drawn while it loads is a small
  // empty box that then jumps to its full size. The same two questions the page asks — whether
  // it wants a password, and the competition itself — asked here first, so the page inside
  // renders from what is already loaded. Meanwhile the list stays as it was, with a spinner
  // over it if the wait is long enough to notice.
  const auth = useAuthUser();
  const id = open ?? "";
  const probe = useQuery({ ...passwordProbe(id), enabled: Boolean(id) });
  const locked = probe.data?.status === 401 && Boolean(probe.data.body?.password_required);
  const competition = useQuery({
    ...competitionQuery(id, auth.user?.uid ?? ""),
    // Alongside the password question rather than after it: two requests in the time of one.
    // Behind a password it answers 401, which is fine — the gate is what the dialog shows then.
    enabled: Boolean(id) && !auth.loading,
    retry: false,
  });
  const ready = Boolean(id) && !auth.loading && probe.isFetched && (locked || competition.isFetched);
  return (
    <>
    {id && !ready ? <OpeningSpinner /> : null}
    <Dialog open={ready} onOpenChange={(next) => (next ? undefined : close())}>
      <DialogContent className="max-w-[calc(100%-1rem)] p-0 sm:max-w-6xl xl:max-w-7xl">
        <DialogTitle className="sr-only">
          {intl.formatMessage({ defaultMessage: "Competition", description: "Title of the dialog showing a competition over the events list" })}
        </DialogTitle>
        <DialogDescription className="sr-only">
          {intl.formatMessage({
            defaultMessage: "What the competition is, when, and who runs it.",
            description: "Description of the dialog showing a competition over the events list",
          })}
        </DialogDescription>
        {/* Out of the dialog onto the race's own page — the address the bar already shows. Beside
            the ×, where the corner of a window offers the same. */}
        {open ? (
          <Link
            to="/events/$eventId/info"
            params={{ eventId: open }}
            className="absolute top-4 right-11 z-10 rounded-xs opacity-70 transition-opacity hover:opacity-100 focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-none"
            aria-label={intl.formatMessage({
              defaultMessage: "Open as a full page",
              description: "Button in the corner of a race's dialog: its page on its own",
            })}
            title={intl.formatMessage({
              defaultMessage: "Open as a full page",
              description: "Button in the corner of a race's dialog: its page on its own",
            })}
          >
            <Maximize2Icon className="size-4" aria-hidden />
          </Link>
        ) : null}
        {open ? (
          <div className="bg-gradient-to-b from-primary/8 via-accent/5 to-transparent bg-[length:100%_28rem] bg-no-repeat p-4 pt-10 sm:p-6 sm:pt-10">
            <EventInfoView eventId={open} />
          </div>
        ) : null}
      </DialogContent>
    </Dialog>
    </>
  );
}

/** Over the list while a race's page loads — only once the wait is long enough to notice. */
function OpeningSpinner() {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setShown(true), 500);
    return () => clearTimeout(timer);
  }, []);
  if (!shown) return null;
  return (
    <div className="pointer-events-none fixed inset-0 z-50 grid place-items-center bg-background/40">
      <span className="rounded-full border bg-card p-3 shadow-lg">
        <span
          role="status"
          aria-live="polite"
          className="block size-6 animate-spin rounded-full border-2 border-muted-foreground/30 border-t-primary motion-reduce:animate-none"
        >
          <span className="sr-only">
            <FormattedMessage defaultMessage="Loading…" description="Generic loading state" />
          </span>
        </span>
      </span>
    </div>
  );
}
