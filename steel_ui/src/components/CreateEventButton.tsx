import { Link } from "@tanstack/react-router";
import { ChevronDownIcon } from "lucide-react";
import type { ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from "@/components/ui/menu";
import { cn } from "@/lib/utils";

/** The way to `/events/new`. */
export function CreateEventButton({
  menu,
}: {
  /**
   * More ways to get an event — importing a backup — behind an arrow beside the button, which
   * then becomes a split button: the main part creates, the arrow opens these menu items.
   */
  menu?: ReactNode;
}) {
  const intl = useIntl();
  const create = (
    <Button asChild size="sm" className={cn(menu && "rounded-r-none")}>
      <Link to="/events/new">
        <FormattedMessage defaultMessage="Create event" description="Button opening the page that creates an event" />
      </Link>
    </Button>
  );
  if (!menu) return create;
  return (
    <div className="inline-flex">
      {create}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            size="sm"
            className="rounded-l-none border-l border-primary-foreground/30 px-2"
            aria-label={intl.formatMessage({
              defaultMessage: "More ways to add an event",
              description: "The arrow of the create-event split button, opening its menu",
            })}
          >
            <ChevronDownIcon aria-hidden />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">{menu}</DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}
