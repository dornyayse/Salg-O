import { createFileRoute, Link } from "@tanstack/react-router";
import { ArrowLeftIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { Boundary } from "@/components/Boundary";
import { CreateEventForm } from "@/components/CreateEventForm";
import { DelayedFallback } from "@/components/DelayedFallback";
import { Button } from "@/components/ui/button";
import { usePageTitle } from "@/lib/windowTitle";

/** Making a competition. `?template=` opens it on one, so a link can be sent to a club. */
export const Route = createFileRoute("/events/new")({
  validateSearch: (search: Record<string, unknown>): { template?: string } =>
    typeof search.template === "string" && search.template.length <= 100 ? { template: search.template } : {},
  component: NewEventPage,
});

function NewEventPage() {
  const intl = useIntl();
  const { template } = Route.useSearch();
  const navigate = Route.useNavigate();
  usePageTitle([intl.formatMessage({ defaultMessage: "Create an event", description: "Heading of the create-event form" })]);
  return (
    <div className="page-width py-6">
      <div className="mx-auto grid max-w-7xl gap-4">
        <div>
          <Button asChild variant="ghost" size="sm" className="-ml-2">
            <Link to="/events">
              <ArrowLeftIcon className="size-4" aria-hidden />
              <FormattedMessage defaultMessage="Events" description="Events page heading" />
            </Link>
          </Button>
          <h1 className="mt-2 text-xl font-semibold">
            <FormattedMessage defaultMessage="Create an event" description="Heading of the create-event form" />
          </h1>
        </div>
        <Boundary fallback={<DelayedFallback className="py-8" />}>
          <CreateEventForm
            template={template}
            onTemplate={(id) => void navigate({ search: id ? { template: id } : {}, replace: true, resetScroll: false })}
          />
        </Boundary>
      </div>
    </div>
  );
}
