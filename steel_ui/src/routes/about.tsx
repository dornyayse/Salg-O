import { createFileRoute, Link } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { FormattedMessage } from "react-intl";

import { AppName } from "@/components/AppName";
import { ExternalLink } from "@/components/ExternalLink";
import { SOURCE_CODE_URL } from "@/lib/sourceCode";

export const Route = createFileRoute("/about")({
  head: () => ({
    meta: [
      { title: "Névjegy · About · Salg-O" },
      { name: "description", content: "What Salg-O is, who makes it, how its name is said, and where its source code is." },
    ],
  }),
  component: AboutPage,
});

const link = "underline underline-offset-4 hover:text-foreground";
const app = () => <AppName />;

/** What Salg-O is and whose it is (`docs/BRAND.md`): public, and the same in every build. */
function AboutPage() {
  return (
    <div className="page-width grid gap-8 py-10">
      <header className="grid max-w-prose gap-3">
        <h1 className="text-2xl font-bold tracking-tight">
          <FormattedMessage defaultMessage="About <app>Salg-O</app>" description="Title of the about page" values={{ app }} />
        </h1>
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="<app>Salg-O</app> is free software for running orienteering competitions: entries, start lists, the start, card readout with printed slips, and results, for one race or a series. It works on the web, and as an app at the finish that runs a race with or without internet."
            description="About page: what the application is"
            values={{ app }}
          />
        </p>
      </header>

      <Part title={<FormattedMessage defaultMessage="Who makes it" description="About page: heading over who makes the application" />}>
        <p>
          <FormattedMessage
            defaultMessage="<app>Salg-O</app> is made and operated by Salgótarjáni Dornyay SE, a Hungarian sports association, for its own races and for any club that wants to use it. It is free: no price, no paid tier, no advertising."
            description="About page: who makes the application and what it costs"
            values={{ app }}
          />
        </p>
      </Part>

      <Part title={<FormattedMessage defaultMessage="The name" description="About page: heading over how the name is said" />}>
        <p>
          <FormattedMessage
            defaultMessage="Salgó is a castle above Salgótarján, and the O is for orienteering. It is said <ipa>[ˈʃɒlɡoː]</ipa>, in English roughly <i>shol-goh</i>: the s is the English sh, and the stress is on the first syllable."
            description="About page: where the name comes from and how it is pronounced"
            values={{
              ipa: (chunks: ReactNode) => <span className="font-mono text-foreground">{chunks}</span>,
              i: (chunks: ReactNode) => <em>{chunks}</em>,
            }}
          />
        </p>
      </Part>

      <Part title={<FormattedMessage defaultMessage="Open source" description="About page: heading over the source code and licences" />}>
        <p>
          <FormattedMessage
            defaultMessage="The code is public under the MIT licence: anybody may read it, run it and build on it. Inside, the code calls itself steel, its first name."
            description="About page: the licence, and the code's own name"
          />
        </p>
        <p className="flex flex-wrap gap-x-4 gap-y-1">
          <ExternalLink className={link} href={SOURCE_CODE_URL}>
            <FormattedMessage defaultMessage="Source code on GitHub" description="Link from the front page to the public repository" />
          </ExternalLink>
          <Link className={link} to="/licenses">
            <FormattedMessage defaultMessage="Open-source licences" description="Title of the page listing the third-party software and its licences" />
          </Link>
          <Link className={link} to="/rules">
            <FormattedMessage defaultMessage="Rules" description="Title of the public page on the rulebooks" />
          </Link>
        </p>
      </Part>

      <Part title={<FormattedMessage defaultMessage="Your data, and getting help" description="About page: heading over privacy, terms and support" />}>
        <p className="flex flex-wrap gap-x-4 gap-y-1">
          <Link className={link} to="/privacy">
            <FormattedMessage defaultMessage="Privacy policy" description="Link from the front page to the privacy policy" />
          </Link>
          <Link className={link} to="/terms">
            <FormattedMessage defaultMessage="Terms of service" description="Link from the front page to the terms of service" />
          </Link>
          <Link className={link} to="/support">
            <FormattedMessage defaultMessage="Help and bug reports" description="Link to the support page" />
          </Link>
        </p>
      </Part>
    </div>
  );
}

function Part({ title, children }: { title: ReactNode; children: ReactNode }) {
  return (
    <section className="grid max-w-prose gap-2">
      <h2 className="text-lg font-semibold tracking-tight">{title}</h2>
      <div className="grid gap-3 text-sm text-muted-foreground">{children}</div>
    </section>
  );
}
