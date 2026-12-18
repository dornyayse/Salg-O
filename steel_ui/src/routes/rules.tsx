import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { Badge } from "@/components/ui/badge";
import { BOOKS, booksOf, DOCUMENTS, type DocId, FORMS, type Provision, provisionsOf } from "@/lib/rulebooks";

export const Route = createFileRoute("/rules")({
  head: () => ({
    meta: [
      { title: "Szabályok · Rules · Salg-O" },
      { name: "description", content: "Which rules of the MTFSZ and the IOF Salg-O follows, by kind of race, with links to the rulebooks." },
    ],
  }),
  component: RulesPage,
});

/** What of the rulebooks Salg-O follows (`lib/rulebooks.ts`): public, and the same in every build. */
function RulesPage() {
  return (
    <div className="page-width grid gap-8 py-10">
      <header className="grid max-w-prose gap-3">
        <h1 className="text-2xl font-bold tracking-tight">
          <FormattedMessage defaultMessage="Rules" description="Title of the public page on the rulebooks" />
        </h1>
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="What Salg-O takes from the rulebooks for each kind of race, in our own words. The list covers what happens in Salg-O; maps, terrain, officials and juries are not on it. Where the two differ, the rulebook is right."
            description="Introduction of the rules page"
          />
        </p>
        <ul className="grid gap-1 text-sm">
          {(Object.keys(DOCUMENTS) as DocId[]).map((id) => (
            <li key={id}>
              <a href={DOCUMENTS[id].url} target="_blank" rel="noreferrer" className="underline underline-offset-4">
                {BOOKS[DOCUMENTS[id].book].label} · {DOCUMENTS[id].title} {BOOKS[DOCUMENTS[id].book].editions.map((edition) => edition.year).join(", ")}
              </a>
            </li>
          ))}
        </ul>
        <nav className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
          {FORMS.map((form) => (
            <a key={form.id} href={`#${form.id}`} className="text-muted-foreground underline-offset-4 hover:underline">
              <FormattedMessage {...form.name} />
            </a>
          ))}
        </nav>
      </header>
      {FORMS.map((form) => (
        <section key={form.id} id={form.id} className="grid scroll-mt-20 gap-4" aria-labelledby={`${form.id}-heading`}>
          <h2 id={`${form.id}-heading`} className="text-lg font-semibold">
            <FormattedMessage {...form.name} />
          </h2>
          <div className="grid items-start gap-4 lg:grid-cols-2">
            {booksOf(form.id).map((book) => (
              <div key={book} className="rounded-lg border p-3 sm:p-4">
                {BOOKS[book].editions.map((edition, nth, editions) => {
                  // The first edition in full; a later one by what is new in it.
                  const rules = provisionsOf(form.id, book, edition).filter((p) => nth === 0 || p.since === edition.year);
                  return (
                    <div key={edition.year} className={nth > 0 ? "mt-4 border-t-2 pt-3" : undefined}>
                      <h3 className="text-sm font-semibold">
                        {BOOKS[book].label} {edition.year}
                      </h3>
                      {nth > 0 ? (
                        <p className="mt-1 text-sm text-muted-foreground">
                          {rules.length > 0 ? (
                            <FormattedMessage
                              defaultMessage="As in {year}, except:"
                              description="Rules page: over what a later edition of a rulebook changes for a kind of race"
                              values={{ year: editions[nth - 1].year }}
                            />
                          ) : (
                            <FormattedMessage
                              defaultMessage="As in {year}."
                              description="Rules page: a later edition of a rulebook changes nothing for a kind of race"
                              values={{ year: editions[nth - 1].year }}
                            />
                          )}
                        </p>
                      ) : null}
                      <ul className="mt-2 divide-y">
                        {rules.map((p) => (
                          <Rule key={p.section + p.text.id + p.text.defaultMessage} rule={p} />
                        ))}
                      </ul>
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        </section>
      ))}
    </div>
  );
}

function Rule({ rule }: { rule: Provision }) {
  return (
    <li className="grid gap-1 py-2 text-sm">
      <span className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        {DOCUMENTS[rule.doc].title.replace(/ for IOF.*$/, "")} · {rule.section}
        {rule.of === "masters" ? " · WMOC" : null}
        <Badge variant={rule.how === "organiser" ? "outline" : "secondary"}>
          {rule.how === "set" ? (
            <FormattedMessage defaultMessage="Salg-O does it" description="A rule Salg-O works by" />
          ) : rule.how === "checked" ? (
            <FormattedMessage defaultMessage="Salg-O warns" description="A rule Salg-O compares the race with, saying where it differs" />
          ) : (
            <FormattedMessage defaultMessage="The organiser's job" description="A rule Salg-O does nothing about" />
          )}
        </Badge>
      </span>
      <FormattedMessage {...rule.text} />
    </li>
  );
}
