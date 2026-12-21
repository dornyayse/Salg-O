import { createFileRoute, Link } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { FormattedMessage } from "react-intl";

import { AppName } from "@/components/AppName";
import { ExternalLink } from "@/components/ExternalLink";
import { CONTACT_EMAIL, ISSUE_TRACKER_URL, SOURCE_CODE_URL } from "@/lib/sourceCode";

export const Route = createFileRoute("/support")({
  head: () => ({
    meta: [
      { title: "Segítség · Support · Salg-O" },
      { name: "description", content: "Where to ask for help with Salg-O, how to report a bug, and how to report a security problem." },
    ],
  }),
  component: SupportPage,
});

const link = "underline underline-offset-4 hover:text-foreground";
const mail = (
  <a className={link} href={`mailto:${CONTACT_EMAIL}`}>
    {CONTACT_EMAIL}
  </a>
);

/**
 * **Where to turn**: a person to write to, the public board of what was reported, and a private
 * way for what should not be public before it is fixed. Public, and the same in every build.
 */
function SupportPage() {
  return (
    <div className="page-width grid gap-8 py-10">
      <header className="grid max-w-prose gap-3">
        <h1 className="text-2xl font-bold tracking-tight">
          <FormattedMessage defaultMessage="Help and bug reports" description="Link to the support page" />
        </h1>
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="<app>Salg-O</app> is made by a club, by people who run races with it themselves. Write to us; we read everything."
            description="Support page: introduction"
            values={{ app: () => <AppName /> }}
          />
        </p>
      </header>

      <Part title={<FormattedMessage defaultMessage="Ask a question" description="Support page: heading over how to ask for help" />}>
        <p>
          <FormattedMessage
            defaultMessage="For help with a race, an account or the apps, write to {mail}. Before a race day, write early: we are often at a race ourselves at the weekend."
            description="Support page: how to ask for help"
            values={{ mail }}
          />
        </p>
      </Part>

      <Part title={<FormattedMessage defaultMessage="Report a bug, or ask for something" description="Support page: heading over bug reports and requests" />}>
        <p>
          <FormattedMessage
            defaultMessage="What has been reported and what is being worked on is on a public board. A report sent through the form is read by us first; if we take it up, we write it up there ourselves, and what you wrote is not published."
            description="Support page: where bugs are tracked and how a report gets there"
          />
        </p>
        <p className="flex flex-wrap gap-x-4 gap-y-1">
          <Link className={link} to="/support/report">
            <FormattedMessage defaultMessage="Report a problem, or ask for something" description="Report form: page heading" />
          </Link>
        </p>
        <p>
          <ExternalLink className={link} href={ISSUE_TRACKER_URL}>
            <FormattedMessage defaultMessage="The public board" description="Support page: link to the public issue tracker" />
          </ExternalLink>
        </p>
        <p>
          <FormattedMessage defaultMessage="A report we can act on says:" description="Support page: introduces the list of what a bug report should contain" />
        </p>
        <ul className="grid list-disc gap-1 pl-5">
          <li>
            <FormattedMessage defaultMessage="where it happened: the website, the Windows app or the Android app, and the version at the bottom of the page;" description="Support page: what a bug report should contain" />
          </li>
          <li>
            <FormattedMessage defaultMessage="which race, and which screen;" description="Support page: what a bug report should contain" />
          </li>
          <li>
            <FormattedMessage defaultMessage="what you did, what you expected, and what happened instead, with a screenshot if there is one." description="Support page: what a bug report should contain" />
          </li>
        </ul>
      </Part>

      <Part title={<FormattedMessage defaultMessage="Report a security problem" description="Support page: heading over reporting a vulnerability" />}>
        <p>
          <FormattedMessage
            defaultMessage="If you have found a way to see or change something you should not be able to, please do not post it publicly. Write to {mail}, and give us time to fix it before it is talked about."
            description="Support page: how to report a vulnerability privately"
            values={{ mail }}
          />
        </p>
      </Part>

      <Part title={<FormattedMessage defaultMessage="The code" description="Support page: heading over the source code" />}>
        <p className="flex flex-wrap gap-x-4 gap-y-1">
          <ExternalLink className={link} href={SOURCE_CODE_URL}>
            <FormattedMessage defaultMessage="Source code on GitHub" description="Link from the front page to the public repository" />
          </ExternalLink>
          <Link className={link} to="/about">
            <FormattedMessage defaultMessage="About" description="Link to the about page" />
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
