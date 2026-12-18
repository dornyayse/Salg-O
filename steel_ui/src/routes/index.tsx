import { ExternalLink } from "@/components/ExternalLink";
import { SOURCE_CODE_URL } from "@/lib/sourceCode";
import { ClientOnly, createFileRoute, Link } from "@tanstack/react-router";
import type * as React from "react";
import { FormattedMessage, useIntl } from "react-intl";
import { CheckIcon } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { type Preset, presetAbout, presetName } from "@/api/presets";
import { apis } from "@/api/client";
import { optionIcon } from "@/components/optionIcons";

import { onAMachine } from "@/lib/environment";
import { usePageTitle } from "@/lib/windowTitle";
import { isMachine, useLocalOperator } from "@/api/me";
import { Boundary } from "@/components/Boundary";
import { CreateEventButton } from "@/components/CreateEventButton";
import { DownloadApp } from "@/components/DownloadApp";
import { ChangeHistoryDiagram } from "@/components/ChangeHistoryDiagram";
import { FeatureCards } from "@/components/FeatureCards";
import { DataFlowCarousel } from "@/components/DataFlowCarousel";
import { LocalEvents } from "@/components/LocalEvents";
import { PublicEventBoard } from "@/components/PublicEventBoard";
import { APP_NAME } from "@/lib/brand";

export const Route = createFileRoute("/")({
  head: () => ({
    meta: [
      {
        name: "description",
        content:
          `A ${APP_NAME} ingyenes tájfutóverseny-rendező az első nevezéstől a kihirdetett eredményig: nevezések, kategóriák és pályák, rajtlisták, SPORTident-kiolvasás a célban, részidős cetli, eredmények — internet nélkül is.`,
      },
    ],
  }),
  component: Landing,
});

/**
 * The desktop app's front page: the races this machine is holding.
 *
 * Read from the **local** database rather than the cloud, which is the whole point — the
 * app keeps its own copy so a venue with no signal still has the race, and a front page
 * that could only answer when the internet did would be answering a different question.
 */
function AppHome() {
  return (
    <div className="page-width py-10">
      <div className="flex flex-wrap items-baseline justify-between gap-3">
        <h1 className="text-2xl font-bold tracking-tight">
          <FormattedMessage
            defaultMessage="On this machine"
            description="Heading of the desktop app's front page listing local events"
          />
        </h1>
        <div className="flex flex-wrap items-center gap-3">
          <CreateEventButton />
          <Link
            to="/events"
            className="text-sm text-muted-foreground underline underline-offset-4 hover:text-foreground"
          >
            <FormattedMessage
              defaultMessage="Events in the cloud"
              description="Link from the app's front page to the cloud's event list"
            />
          </Link>
        </div>
      </div>
      <p className="mt-1 text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Races this app is holding a copy of. These open and keep working with no signal."
          description="Subheading of the desktop app's local event list"
        />
      </p>
      <div className="mt-6">
        <Boundary>
          <LocalEvents />
        </Boundary>
      </div>
    </div>
  );
}

/**
 * One phase of a competition, as a numbered card listing what is done in it.
 *
 * The workflow is the argument this page makes — that steel is not a results calculator
 * bolted onto a spreadsheet but the whole of a race — so it reads as three phases in order,
 * in the words a club uses for the jobs, rather than as a bag of features in a grid.
 */
function Phase({
  number,
  title,
  summary,
  children,
}: {
  number: string;
  title: React.ReactNode;
  summary: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <li className="relative rounded-lg border bg-card p-5 pt-6">
      <span
        aria-hidden
        className="absolute -top-3 left-5 rounded-full border bg-background px-2 py-0.5 font-mono text-xs font-semibold text-primary"
      >
        {number}
      </span>
      <h3 className="font-semibold">{title}</h3>
      <p className="mt-1.5 text-sm text-muted-foreground">{summary}</p>
      <ul className="mt-4 grid gap-1.5 text-sm">{children}</ul>
    </li>
  );
}

/** One job within a phase. */
function Job({ children }: { children: React.ReactNode }) {
  return (
    <li className="flex items-center gap-2">
      <CheckIcon className="size-4 shrink-0 text-primary" aria-hidden />
      {children}
    </li>
  );
}

/**
 * What stands in for the race board until the browser has asked for it.
 *
 * Sized rather than empty: the board is the tallest thing on the page for most visitors,
 * and a page that reflows under somebody's thumb as it arrives is worse than one that waits
 * a beat with the space already reserved.
 */
function BoardPlaceholder() {
  return (
    <div className="min-h-24 animate-pulse rounded-md bg-muted/40" aria-hidden />
  );
}

/** One of the shapes of race steel knows how to run. */
/**
 * **The presets there are**, from the deployment (`GET /api/presets/public`, no sign-in): what
 * kinds of competition an organiser starts from, so the list changes as the presets do.
 */
function PresetList() {
  const intl = useIntl();
  const presets = useQuery({
    queryKey: ["public-presets"],
    queryFn: async () =>
      (await apis.online.get<Pick<Preset, "id" | "name" | "description" | "updated_at">[]>("/api/presets/public")).data,
    staleTime: 10 * 60_000,
  });
  return (
    <ul className="mt-6 grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
      {(presets.data ?? []).map((preset) => (
        <li key={preset.id} className="rounded-lg border bg-card px-4 py-3">
          <p className="flex items-center gap-1.5 font-medium">
            {optionIcon("preset", preset.id)}
            {presetName(intl, preset)}
          </p>
          {preset.description ? <p className="mt-0.5 text-sm text-muted-foreground">{presetAbout(intl, preset)}</p> : null}
        </li>
      ))}
    </ul>
  );
}

/**
 * The front page of the deployment.
 *
 * # What it has to do, in this order
 *
 * **Answer "is there a race on today".** Almost everybody who arrives is a spectator or a
 * parent on a phone at a venue, looking for one link, and they do not know the event's name
 * well enough to search for it. That is why the board sits near the top rather than below a
 * scroll of features — a decision that predates this page's design and survives it.
 *
 * **Say what steel is.** Google's OAuth review refused the sign-in branding because the
 * page did not: the purpose lived in a `<meta>` tag and the first heading was "Races".
 * Somebody who has never heard of this should know within one sentence, and a reviewer
 * should find the Google sign-in disclosure without hunting for it.
 *
 * **Make the case, for the few who are making it.** A club secretary deciding whether to
 * run Saturday on this needs to know it covers the whole day rather than one part of it.
 * That is the workflow section, and it is below the board because they will scroll and the
 * spectator will not.
 *
 * # On the colour
 *
 * The hero's tint is the theme's own `primary` and `accent` at low alpha rather than a
 * chosen colour, so it follows the light and dark palettes instead of pinning the page to
 * one of them.
 */
/** Who makes steel, in the front page's title: a name, not translated. */
const CLUB = "Dornyay SE";

function Landing() {
  const intl = useIntl();
  usePageTitle(
    [
      intl.formatMessage({
        defaultMessage: "Orienteering event management and timing",
        description: "Browser tab title of the home page, after the application's name and before the club's",
      }),
      CLUB,
    ],
    "first",
  );
  // Decided by asking the machine rather than by the page marker. The marker is injected
  // by the app's own server, so it is missing precisely when the window is loaded from the
  // bundle instead — and that is the case where somebody with no account was shown a sales
  // page with no way to create anything.
  const machine = useLocalOperator();
  if (onAMachine() || isMachine(machine.data?.uid)) return <AppHome />;

  return (
    <div>
      <section className="border-b bg-gradient-to-b from-primary/8 via-accent/5 to-transparent">
        {/* Tighter on a phone than on a desktop, on purpose. Almost everybody arriving on a
            small screen is a spectator looking for one link, and every pixel of hero is a
            pixel of race list below the fold — so the headline steps down a size and the
            padding comes in, and "See the races" is a tap away regardless. */}
        <div className="page-width flex flex-col gap-6 py-9 sm:py-16 lg:flex-row lg:items-center lg:gap-10">
          <div className="max-w-3xl">
            <p className="text-xs font-semibold tracking-[0.12em] text-primary uppercase">
              <FormattedMessage
                defaultMessage="Orienteering event management and timing"
                description="Small label above the front page headline: what steel is"
              />
            </p>
            <h1 className="mt-3 text-2xl font-bold tracking-tight text-balance sm:text-4xl">
              <FormattedMessage
                defaultMessage="<app>Salg-O</app> from Salgótarjáni Dornyay SE"
                description="Front page headline"
              />
            </h1>
            {/* How to say it: the IPA everywhere, and an English spelling-out where the page is
                not in Hungarian — see docs/BRAND.md. */}
            <p className="mt-3 text-base text-muted-foreground sm:text-lg">
              <FormattedMessage
                defaultMessage="Salgó is said [ˈʃɒlɡoː] — roughly “shol-goh”: a short, deep o, then a long ó."
                description="Front page: how to pronounce Salgó, under the headline"
              />
            </p>
            <p className="mt-4 text-base text-muted-foreground sm:text-lg">
              <FormattedMessage
                defaultMessage="A free platform to make organising competitions simpler, switching freely between online, offline and hybrid modes."
                description="Front page standfirst explaining what the software does"
              />
            </p>
            <div className="mt-6 flex flex-wrap items-center gap-x-5 gap-y-2 text-sm">
              <Link to="/events" className="font-medium text-primary underline-offset-4 hover:underline">
                <FormattedMessage defaultMessage="See the races" description="Front page link to the events list" />
              </Link>
              <a
                href="#how"
                className="text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
              >
                <FormattedMessage
                  defaultMessage="How it works"
                  description="Front page link down to the workflow section"
                />
              </a>
            </div>
          </div>
          {/* The apps, in a card centred in the room beside the intro, or under it on a
              narrower screen. Nothing inside an app, which *is* the download
              (`can.offerTheApp`), and nothing until the browser has asked which builds exist. */}
          <div className="flex justify-center lg:flex-1">
            <ClientOnly fallback={null}>
              <DownloadApp
                centered
                className="w-full max-w-sm"
                heading={{
                  title: (
                    <FormattedMessage
                      defaultMessage="Download the app"
                      description="Heading of the front page's app download card"
                    />
                  ),
                  note: (
                    <FormattedMessage
                      defaultMessage="To run a race: on a laptop or a phone, with or without the internet."
                      description="Subheading of the front page's app download card"
                    />
                  ),
                }}
              />
            </ClientOnly>
          </div>
        </div>
      </section>

      {/* The races, before the case for the software. Almost everybody who arrives is
          looking for one link — the race on today, or the one they have just run. */}
      <section id="races" className="page-width scroll-mt-4 py-10">
        <div className="overflow-hidden rounded-xl border bg-card shadow-sm">
          <div className="flex flex-wrap items-baseline justify-between gap-3 border-b bg-muted/30 px-5 py-4">
            <div>
              <h2 className="text-lg font-semibold tracking-tight">
                <FormattedMessage
                  defaultMessage="Races"
                  description="Heading of the front page's public event board"
                />
              </h2>
              <p className="mt-0.5 text-sm text-muted-foreground">
                <FormattedMessage
                  defaultMessage="Everything published here, today first."
                  description="Subheading of the front page's public event board"
                />
              </p>
            </div>
            <Link
              to="/events"
              className="text-sm text-muted-foreground underline underline-offset-4 hover:text-foreground"
            >
              <FormattedMessage
                defaultMessage="All published races"
                description="Link from the front page board to the full public directory"
              />
            </Link>
          </div>
          {/* Its own boundary: the board is the page's own content and a slow or failed
              directory should not take the rest of the page down with it. */}
          {/* The board itself is data and cannot be prerendered: it asks the server which
              races are published, and at build time there is no server to ask. `ClientOnly`
              keeps it out of the prerendered HTML entirely rather than baking a snapshot of
              whatever was published the day the image was built — a stale race list served
              as fact is worse than one that arrives a moment late. Everything around it is
              static and is in the file. */}
          <div className="p-5">
            <ClientOnly fallback={<BoardPlaceholder />}>
              <Boundary>
                <PublicEventBoard />
              </Boundary>
            </ClientOnly>
          </div>
        </div>
      </section>

      {/* The workflow: the section that answers "multi-purpose". A competition is a week of
          work and a day of pressure, and the argument is that one system holds all of it
          rather than handing off between four. */}
      <section id="how" className="scroll-mt-4 border-t bg-muted/20">
        <div className="page-width py-12">
          <h2 className="text-2xl font-bold tracking-tight">
            <FormattedMessage
              defaultMessage="Every stage of a race, in one system"
              description="Heading of the front page workflow section"
            />
          </h2>
          <p className="mt-2 max-w-prose text-muted-foreground">
            <FormattedMessage
              defaultMessage="Most timing software does one part of a competition and leaves the rest to a spreadsheet. This does the week before, the day itself, and the afternoon afterwards."
              description="Standfirst of the front page workflow section"
            />
          </p>

          <ol className="mt-8 grid gap-5 md:grid-cols-3">
            <Phase
              number="01"
              title={<FormattedMessage defaultMessage="Preparation" description="Workflow phase: setting the event up" />}
              summary={
                <FormattedMessage
                  defaultMessage="The shape of the event: what kind of race it is, and its rounds, classes and courses."
                  description="Workflow phase: setting the event up, explanation"
                />
              }
            >
              <Job>
                <FormattedMessage defaultMessage="Race format" description="Workflow job: choosing the event's format" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Rounds" description="Workflow job: the event's rounds (stages, heats, days)" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Classes" description="Workflow job: the event's classes (categories)" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Courses" description="Workflow job: the courses and their controls" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Trial race" description="Workflow job: a practice event to rehearse on before the real one" />
              </Job>
            </Phase>
            <Phase
              number="02"
              title={<FormattedMessage defaultMessage="Before the race" description="Workflow phase: the weeks before the race day" />}
              summary={
                <FormattedMessage
                  defaultMessage="The field comes together and the start list is drawn."
                  description="Workflow phase: before the race, explanation"
                />
              }
            >
              <Job>
                <FormattedMessage defaultMessage="Entries" description="Workflow job: taking entries" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Vacant places" description="Workflow job: vacant start places kept for late entries" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Map counts" description="Workflow job: how many maps to print per course" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Start list" description="Workflow job: drawing the start list" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Import" description="Workflow job: importing entries and courses from files" />
              </Job>
            </Phase>
            <Phase
              number="03"
              title={<FormattedMessage defaultMessage="On race day" description="Workflow phase: the race day itself" />}
              summary={
                <FormattedMessage
                  defaultMessage="From the start to the published result, with or without the internet."
                  description="Workflow phase: race day, explanation"
                />
              }
            >
              <Job>
                <FormattedMessage defaultMessage="Starting" description="Workflow job: running the start (calling runners to the start)" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="On-the-day entries" description="Workflow job: entries taken at the venue" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Card readout" description="Workflow job: reading SPORTident cards at the finish" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Slip printing" description="Workflow job: printing each runner's result slip at readout" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Results" description="Workflow job: announcing and publishing results" />
              </Job>
              <Job>
                <FormattedMessage defaultMessage="Export" description="Workflow job: exporting results to files" />
              </Job>
            </Phase>
          </ol>
        </div>
      </section>

      {/* The two things that are genuinely unusual, rather than a list every timing program
          could print. */}
      <section className="border-t">
        {/* Side by side only from a laptop's width: on a tablet each half was too narrow for its
            drawing and the history's rows. */}
        <div className="page-width grid gap-6 py-12 lg:grid-cols-2">
          <div className="flex flex-col rounded-xl border bg-card p-4 sm:p-6">
            <h3 className="text-lg font-semibold">
              <FormattedMessage
                defaultMessage="It works where the race is"
                description="Heading of the offline feature block"
              />
            </h3>
            {/* The states of a race's data flow, drawn rather than told. */}
            <DataFlowCarousel />
          </div>
          <div className="rounded-xl border bg-card p-4 sm:p-6">
            <h3 className="text-lg font-semibold">
              <FormattedMessage
                defaultMessage="Every change can be traced and undone"
                description="Heading of the audit trail feature block"
              />
            </h3>
            <p className="mt-2 text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Somebody moved a start time, corrected a class, or read a card into the wrong round — and the protest arrives an hour later. Every change is recorded with who made it and when, a run of changes made for one reason reads as one line, and any of it can be undone."
                description="Explanation of the audit trail"
              />
            </p>
            <ChangeHistoryDiagram />
          </div>
        </div>
      </section>

      {/* The formats. Concrete, because "configurable" means nothing and these five names
          are exactly what a club will recognise. */}
      <section className="border-t bg-muted/20">
        <div className="page-width py-12">
          <h2 className="text-2xl font-bold tracking-tight">
            <FormattedMessage defaultMessage="Race presets" description="Heading of the front page's presets section" />
          </h2>
          <p className="mt-2 max-w-prose text-muted-foreground">
            <FormattedMessage
              defaultMessage="We work with several presets, and you can also make up your own kind of competition."
              description="Standfirst of the front page's presets section"
            />
          </p>
          <ClientOnly fallback={<ul className="mt-6 grid gap-3 sm:grid-cols-2 lg:grid-cols-3" />}>
            <PresetList />
          </ClientOnly>
        </div>
      </section>

      {/* What plugs in and what connects: the stations, the printer, the assistants. */}
      <section className="border-t">
        <div className="page-width py-12">
          <h2 className="text-2xl font-bold tracking-tight">
            <FormattedMessage defaultMessage="Devices and connections" description="Heading of the front page's devices and integrations section" />
          </h2>
          <FeatureCards />
        </div>
      </section>

      {/* What the application is for, and what signing in gives it.

          Written for the few who read down the page — a club deciding whether to run its
          race on this, and Google's OAuth reviewer, who requires a home page that explains
          the purpose of the application and says what it does with a Google account.

          Deliberately plain about the sign-in scope: "name, email and picture, nothing else"
          is the true statement, it is what the consent screen shows, and it is the sentence
          a reviewer is looking for. */}
      <section className="border-t bg-muted/20">
        <div className="page-width py-12">
          <div className="max-w-prose">
            <h2 className="text-lg font-semibold">
              <FormattedMessage
                defaultMessage="About <app>Salg-O</app>"
                description="Heading of the front page section explaining the application"
              />
            </h2>
            <div className="mt-3 grid gap-3 text-sm text-muted-foreground">
              <p>
                <FormattedMessage
                  defaultMessage="<app>Salg-O</app> is free software for running orienteering competitions, made and operated by Salgótarjáni Dornyay SE, a Hungarian sports association. A club uses it to take entries, draw start times, read SPORTident cards at the finish, compute results and publish them."
                  description="What the application is and who makes it"
                />
              </p>
              <p>
                <FormattedMessage
                  defaultMessage="Results are public and need no account. Everything else — entries, the people organising, the cards that were read — is visible only to the organisers of that race."
                  description="Who can see what"
                />
              </p>
              <p>
                <FormattedMessage
                  defaultMessage="<b>Signing in with Google</b> is offered to organisers so they do not need another password. <app>Salg-O</app> receives your name, your email address and your profile picture, and nothing else: no access to your mail, your contacts, your files or your calendar. It uses them to know who signed in and to show your name to the people you are running a race with."
                  description="What signing in with Google gives the application"
                  values={{
                    b: (chunks: React.ReactNode) => <strong className="text-foreground">{chunks}</strong>,
                  }}
                />
              </p>
              <p className="flex flex-wrap gap-x-4 gap-y-1 pt-1">
                <Link className="underline underline-offset-4 hover:text-foreground" to="/privacy">
                  <FormattedMessage
                    defaultMessage="Privacy policy"
                    description="Link from the front page to the privacy policy"
                  />
                </Link>
                <Link className="underline underline-offset-4 hover:text-foreground" to="/terms">
                  <FormattedMessage
                    defaultMessage="Terms of service"
                    description="Link from the front page to the terms of service"
                  />
                </Link>
                <ExternalLink className="underline underline-offset-4 hover:text-foreground" href={SOURCE_CODE_URL}>
                  <FormattedMessage
                    defaultMessage="Source code on GitHub"
                    description="Link from the front page to the public repository"
                  />
                </ExternalLink>
                <Link className="underline underline-offset-4 hover:text-foreground" to="/about">
                  <FormattedMessage defaultMessage="About" description="Link to the about page" />
                </Link>
                <Link className="underline underline-offset-4 hover:text-foreground" to="/support">
                  <FormattedMessage defaultMessage="Help and bug reports" description="Link to the support page" />
                </Link>
                <a
                  className="underline underline-offset-4 hover:text-foreground"
                  href="mailto:developer@dornyayse.hu"
                >
                  developer@dornyayse.hu
                </a>
              </p>
            </div>
          </div>
        </div>
      </section>
    </div>
  );
}
