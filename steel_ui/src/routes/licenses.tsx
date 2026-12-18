import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { ExternalLink } from "@/components/ExternalLink";
import { SOURCE_CODE_URL } from "@/lib/sourceCode";

export const Route = createFileRoute("/licenses")({
  head: () => ({
    meta: [
      { title: "Nyílt forráskódú licencek · Open-source licences · steel" },
      { name: "description", content: "The open-source software Salg-O is built from, and the licences it is used under." },
    ],
  }),
  component: LicensesPage,
});

/** Written by `scripts/third-party.mjs`, served beside the page by the cloud and by the apps. */
const LIST = "/third-party-licenses.txt";

/**
 * **The software Salg-O is built from**, with each package's licence: the notice MIT, Apache and
 * BSD ask to travel with what is distributed. Read by anybody, signed in or not, and fetched only
 * here — it is a megabyte nobody else needs.
 */
function LicensesPage() {
  const list = useQuery({
    queryKey: ["third-party-licenses"],
    queryFn: async () => {
      const answer = await fetch(LIST);
      if (!answer.ok) throw new Error(String(answer.status));
      return answer.text();
    },
    staleTime: Infinity,
    retry: false,
  });
  return (
    <div className="page-width grid gap-6 py-10">
      <header className="grid max-w-prose gap-3">
        <h1 className="text-2xl font-semibold tracking-tight">
          <FormattedMessage defaultMessage="Open-source licences" description="Title of the page listing the third-party software and its licences" />
        </h1>
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="Salg-O is open source under the MIT licence, and is built from the open-source packages below. Each is the work of its authors, used under the licence named beside it. Names and logos of other organisations belong to them."
            description="Introduction of the page listing the third-party software and its licences"
          />
        </p>
        <p>
          <ExternalLink className="underline underline-offset-4" href={SOURCE_CODE_URL}>
            <FormattedMessage defaultMessage="Source code on GitHub" description="Link from the front page to the public repository" />
          </ExternalLink>
        </p>
      </header>
      {list.isError ? (
        <p className="text-sm text-destructive">
          <FormattedMessage defaultMessage="The list could not be loaded." description="Shown when the list of third-party licences fails to load" />
        </p>
      ) : (
        <pre className="overflow-x-auto rounded-lg border bg-card p-4 text-xs leading-relaxed whitespace-pre-wrap" aria-busy={list.isPending}>
          {list.data ?? "…"}
        </pre>
      )}
    </div>
  );
}
