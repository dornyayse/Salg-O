import type * as React from "react";
import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";

import { AppUpdateCard } from "@/components/AppUpdateCard";
import { LogUploadCard } from "@/components/LogUploadCard";
import { NetworkThrottleCard } from "@/components/NetworkThrottle";
import { Boundary } from "@/components/Boundary";
import { CloudChoiceCard } from "@/components/CloudChoiceCard";
import { Connections } from "@/components/Connections";
import { MachineNetworkCard } from "@/components/MachineNetwork";
import { NetworkSearch } from "@/components/NetworkSearch";
import { can } from "@/lib/environment";
import { usePageTitle } from "@/lib/windowTitle";

export const Route = createFileRoute("/settings")({
  component: AppSettings,
});

/**
 * **The app's settings**: this machine's connection to the cloud, the network it stands on,
 * and the app itself. It was "Local network", a name for the middle third of it — the page
 * had grown the update, the logs and the offline switch, and somebody looking for any of
 * those did not look under a network.
 *
 * In the order they are reached for: whether this machine talks to the cloud and which one
 * (also in the bar, `ConnectionPill`), then who else is on the network and who may talk to
 * this machine — a venue's set-up, done once, usually the morning before — then the app's
 * own upkeep.
 *
 * Only where there is a machine. In a browser on the cloud every one of these answers would
 * be about a machine that is not there.
 */
function Section({ title, hint, children }: { title: React.ReactNode; hint?: React.ReactNode; children: React.ReactNode }) {
  return (
    // Nothing under the heading — the app's own cards on a phone at the venue, which cannot
    // install onto the laptop — is a heading not drawn.
    <section className="hidden gap-3 has-[>:nth-child(2)]:grid">
      <div>
        <h2 className="text-lg font-semibold">{title}</h2>
        {hint ? <p className="text-sm text-muted-foreground">{hint}</p> : null}
      </div>
      {children}
    </section>
  );
}

function AppSettings() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Settings",
      description: "Browser tab title of the app's settings page",
    }),
  ]);
  const onMachine = can.administerTheMachine();

  if (!onMachine) {
    return (
      <div className="mx-auto max-w-4xl px-6 py-10">
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="This page is about the machine running <app>Salg-O</app>, so it only has anything to say inside the app or on a browser pointed at one."
            description="Shown when the local network page is opened somewhere with no machine behind it"
          />
        </p>
      </div>
    );
  }

  return (
    <div className="mx-auto max-w-4xl px-4 py-8 sm:px-6 sm:py-10">
      <h1 className="text-2xl font-bold tracking-tight">
        <FormattedMessage defaultMessage="Settings" description="Heading of the app's settings page" />
      </h1>
      <p className="mt-1 text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="This machine: its connection to the cloud, the network around it, and the app itself."
          description="Subheading of the app's settings page"
        />
      </p>

      {/* No page-level countdown. The cards below answer unrelated questions at different
          costs — asking this machine who has asked to connect is free, sweeping the network
          for other machines is three seconds of multicast on the wifi a race is being run
          over — so each carries its own clock and its own choice (`SectionRefresh`). */}
      <div className="mt-6 grid gap-8">
        <Section
          title={<FormattedMessage defaultMessage="Connection" description="App settings: heading of the section about the cloud" />}
          hint={
            <FormattedMessage
              defaultMessage="Whether this machine talks to the cloud, and which one. Offline, the races here keep working."
              description="App settings: what the connection section is for"
            />
          }
        >
          <Boundary fallback={null}>
            <MachineNetworkCard />
          </Boundary>
          <Boundary fallback={null}>
            <CloudChoiceCard />
          </Boundary>
        </Section>

        <Section
          title={<FormattedMessage defaultMessage="Local network" description="App settings: heading of the section about the venue's network" />}
          hint={
            <FormattedMessage
              defaultMessage="The other machines this one can see here, and which of them may talk to it."
              description="App settings: what the local network section is for"
            />
          }
        >
          <Boundary fallback={null}>
            <NetworkSearch />
          </Boundary>
          <Boundary fallback={null}>
            <Connections />
          </Boundary>
        </Section>

        <Section title={<FormattedMessage defaultMessage="The app" description="App settings: heading of the section about the app's own upkeep" />}>
          {/* A machine three releases behind is a machine whose format list, sync protocol
              and station support are all somebody else's. The window only — a browser on the
              venue network cannot install onto the laptop, and is told so by `UpdateBanner`. */}
          <Boundary fallback={null}>
            <AppUpdateCard />
          </Boundary>
          <Boundary fallback={null}>
            <LogUploadCard />
          </Boundary>
          <Boundary fallback={null}>
            <NetworkThrottleCard />
          </Boundary>
        </Section>
      </div>
    </div>
  );
}
