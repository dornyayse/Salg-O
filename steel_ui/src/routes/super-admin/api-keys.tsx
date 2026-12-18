import { createFileRoute, Link } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { ApiKeyCabinet } from "@/components/ApiKeyCabinet";
import { Boundary } from "@/components/Boundary";

export const Route = createFileRoute("/super-admin/api-keys")({
  head: () => ({ meta: [{ title: "API keys · steel" }] }),
  component: ApiKeysPage,
});

/**
 * Every API key on the deployment, to withdraw one.
 *
 * Keys are made by the person they act as, on their profile — there is no deployment key, so
 * nothing to make here. What an administrator needs is to see what can call the deployment
 * and to stop any of it.
 */
function ApiKeysPage() {
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="API keys" description="Heading of the API keys page" />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Every key on this deployment. Each acts as the person who made it, never as more; people make their own on their {profile}."
            description="Subheading of the administrators' API keys page"
            values={{
              profile: (
                <Link to="/profile/api-keys" className="underline">
                  <FormattedMessage defaultMessage="profile" description="Link to the profile page from the API keys page" />
                </Link>
              ),
            }}
          />
        </p>
      </div>
      <Boundary>
        <ApiKeyCabinet scope="all" />
      </Boundary>
    </section>
  );
}
