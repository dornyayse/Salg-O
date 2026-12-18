import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";

import { ApiKeyCabinet } from "@/components/ApiKeyCabinet";
import { Boundary } from "@/components/Boundary";
import { usePageTitle } from "@/lib/windowTitle";

export const Route = createFileRoute("/profile/api-keys")({
  component: ApiKeys,
});

/** The keys that act as this account — making one, and taking one back. docs/AI_ACCESS.md. */
function ApiKeys() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({ defaultMessage: "API keys", description: "Browser tab title of the profile's API keys page" }),
    intl.formatMessage({ defaultMessage: "Profile", description: "Browser tab title of the profile page" }),
  ]);
  return (
    <section className="grid gap-3">
      <div>
        <h2 className="text-lg font-semibold">
          <FormattedMessage defaultMessage="API keys" description="Heading of the API keys section of the profile" />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="For an AI assistant, a script or a website. A key acts as you, and never does more than the limit you give it."
            description="Explanation of the API keys section of the profile"
          />
        </p>
      </div>
      <Boundary>
        <ApiKeyCabinet scope="mine" />
      </Boundary>
    </section>
  );
}
