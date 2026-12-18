import { Settings2Icon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { usePreferences } from "@/api/preferences";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";

/**
 * The events list's settings, behind a cog beside its refresh button: kept with the account
 * when signed in (`api/preferences`), for this visit only when not. A change applies at once.
 */
export function EventListSettings() {
  const intl = useIntl();
  const { preferences, save, kept } = usePreferences();
  return (
    <Dialog>
      <DialogTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="size-8 text-muted-foreground"
          aria-label={intl.formatMessage({ defaultMessage: "List settings", description: "Events list: button opening its settings" })}
          title={intl.formatMessage({ defaultMessage: "List settings", description: "Events list: button opening its settings" })}
        >
          <Settings2Icon className="size-4" aria-hidden />
        </Button>
      </DialogTrigger>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage defaultMessage="List settings" description="Events list: button opening its settings" />
          </DialogTitle>
          <DialogDescription>
            {kept ? (
              <FormattedMessage
                defaultMessage="Kept with your account, so every device you sign in on shows the list the same way."
                description="Events list settings: where the choices are kept, signed in"
              />
            ) : (
              <FormattedMessage
                defaultMessage="You are not signed in, so these last until you leave or reload the page."
                description="Events list settings: where the choices are kept, signed out"
              />
            )}
          </DialogDescription>
        </DialogHeader>
        <label className="flex items-start justify-between gap-4 rounded-lg border px-4 py-3">
          <span className="grid gap-0.5">
            <span className="text-sm font-medium">
              <FormattedMessage defaultMessage="Show demo competitions" description="Events list setting: include practice events" />
            </span>
            <span className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Practice events, marked Demo, made to try the software out."
                description="Events list setting: what a demo competition is"
              />
            </span>
          </span>
          <Switch checked={preferences.events_show_demo} onCheckedChange={(on) => save({ events_show_demo: on })} />
        </label>
      </DialogContent>
    </Dialog>
  );
}
