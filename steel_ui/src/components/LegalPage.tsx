import type { ReactNode } from "react";

/**
 * The shell the privacy policy and the terms of service are drawn in.
 *
 * # Why these two pages are not translated the way every other page is
 *
 * Every other string in this application lives in a message catalogue and is looked up by
 * id. These two do not: both languages are written out here, Hungarian first and English
 * below, on one page under one URL.
 *
 * The reason is what the catalogues protect and what they do not. `check:translations`
 * proves a Hungarian string *exists* for every id; nothing proves it still *says the same
 * thing*. For a button that is a cosmetic risk. For the sentence that states a lawful basis
 * for processing a child's date of birth, a translation that has quietly drifted is two
 * different promises made to two different readers under one URL, and nobody would find out
 * until somebody complained.
 *
 * So the two texts sit side by side in one file, where a change to one is visibly a change
 * that did not happen to the other.
 *
 * # And why they are ordinary routes
 *
 * Google's OAuth consent screen wants a privacy policy URL and a terms URL that anybody can
 * open without signing in. Nothing here reads the session, so they render for a signed-out
 * visitor and for a reviewer.
 */
export function LegalPage({
  title,
  subtitle,
  updated,
  children,
}: {
  title: string;
  subtitle: string;
  updated: string;
  children: ReactNode;
}) {
  return (
    <div className="page-width py-10">
      <header className="border-b pb-6">
        <h1 className="text-2xl font-bold tracking-tight">{title}</h1>
        <p className="mt-1 text-sm text-muted-foreground">{subtitle}</p>
        <p className="mt-3 text-xs text-muted-foreground">{updated}</p>
      </header>
      {/* `max-w-prose` on the body rather than the page: a legal document is read, not
          scanned, and a line that runs the width of a desktop screen is one the eye loses
          its place in. */}
      <div className="mt-8 max-w-prose text-sm leading-relaxed">{children}</div>
    </div>
  );
}

/** One numbered section. */
export function Section({ heading, children }: { heading: string; children: ReactNode }) {
  return (
    <section className="mt-8 first:mt-0">
      <h2 className="text-base font-semibold">{heading}</h2>
      <div className="mt-2 grid gap-3 text-muted-foreground">{children}</div>
    </section>
  );
}

/** The rule between the Hungarian text and the English one. */
export function LanguageBreak({ label }: { label: string }) {
  return (
    <div className="mt-12 flex items-center gap-3 border-t pt-8">
      <span className="text-xs font-semibold tracking-wide text-muted-foreground uppercase">
        {label}
      </span>
    </div>
  );
}
