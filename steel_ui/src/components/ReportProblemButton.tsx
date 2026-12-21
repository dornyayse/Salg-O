import { Link, useLocation } from "@tanstack/react-router";
import { BugIcon, Maximize2Icon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { ReportForm } from "@/components/ReportForm";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { cn } from "@/lib/utils";

/**
 * **The report form, from every page** (`docs/FEEDBACK.md`): a button in the application's
 * bar and in a race's — an icon in a bar, a row with its name in a phone's menu — that opens
 * the form **over the page it is about**, so the screen with the problem on it is still there
 * to look at while it is described. The form is told which page that was.
 *
 * It expands to a page of its own (`/support/report`) for a long report or a small screen;
 * what has been written goes with it (`ReportForm`'s draft).
 */
export function ReportProblemButton({ className }: { className?: string }) {
  const intl = useIntl();
  const { pathname } = useLocation();
  const [open, setOpen] = useState(false);
  // On the form's own page it would open the form over the form.
  if (pathname.startsWith("/support/report")) return null;
  const label = intl.formatMessage({ defaultMessage: "Report a problem", description: "Bar button and menu item that opens the bug report form" });
  return (
    <>
      <button
        type="button"
        title={label}
        aria-label={label}
        onClick={() => setOpen(true)}
        className={cn("inline-flex shrink-0 cursor-pointer items-center rounded-md p-1.5 text-muted-foreground hover:bg-accent hover:text-foreground", className)}
      >
        <BugIcon className="size-4" aria-hidden />
      </button>
      <ReportDialog open={open} onOpenChange={setOpen} />
    </>
  );
}

/** The same, as a row of a phone's menu. The menu closes as it is pressed, so the dialog is
 * the menu's owner's to show ([`ReportDialog`]) — a row inside a closing drawer cannot. */
export function ReportProblemRow({ onPress }: { onPress: () => void }) {
  return (
    <Button variant="ghost" className="w-full justify-start text-muted-foreground" onClick={onPress}>
      <BugIcon className="size-4" aria-hidden />
      <FormattedMessage defaultMessage="Report a problem" description="Bar button and menu item that opens the bug report form" />
    </Button>
  );
}

/** The form over whatever page is open, with the way to a page of its own. */
export function ReportDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const intl = useIntl();
  const { pathname } = useLocation();
  const expand = intl.formatMessage({ defaultMessage: "Open as a page", description: "Report dialog: button that opens the form on a page of its own" });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 pr-8">
            <span className="min-w-0 flex-1">
              <FormattedMessage defaultMessage="Report a problem, or ask for something" description="Report form: page heading" />
            </span>
            <Link
              to="/support/report"
              search={{ from: pathname }}
              title={expand}
              aria-label={expand}
              onClick={() => onOpenChange(false)}
              className="inline-flex shrink-0 items-center rounded-md p-1.5 text-muted-foreground hover:bg-accent hover:text-foreground"
            >
              <Maximize2Icon className="size-4" aria-hidden />
            </Link>
          </DialogTitle>
          <DialogDescription className="sr-only">
            <FormattedMessage defaultMessage="A form that sends a bug report or a request to the people who make the application." description="Accessible description of the report dialog" />
          </DialogDescription>
        </DialogHeader>
        <ReportForm from={pathname} onDone={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  );
}
