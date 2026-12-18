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

export const Route = createFileRoute("/local-network")({
  component: LocalNetwork,
});

/**
 * Everything about the network this machine is standing on.
 *
 * These were on the front page, under the races. That was right while there were two of
 * them and wrong once there were five: the front page answers "which races are on this
 * machine", which is what somebody opens the app for, and it had grown a column of
 * machine plumbing underneath that nobody was there to read. Setting a venue up is a
 * different job from running a race, done once, by one person, usually the morning before.
 *
 * So it is a page, in the order that job is done: what this machine's own network state is,
 * then who else is out there, then who is allowed to talk to whom.
 *
 * Only where there is a machine. In a browser on the cloud every one of these answers would
 * be about a machine that is not there.
 */
function LocalNetwork() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Local network",
      description: "Browser tab title of the machine's local network page",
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
    <div className="mx-auto max-w-4xl px-6 py-10">
      <h1 className="text-2xl font-bold tracking-tight">
        <FormattedMessage
          defaultMessage="Local network"
          description="Heading of the local network page"
        />
      </h1>
      <p className="mt-1 text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="This machine, the others it can see here, and which of them are allowed to talk to it."
          description="Subheading of the local network page"
        />
      </p>

      {/* No page-level countdown. The cards below answer three unrelated questions at three
          different costs — asking this machine who has asked to connect is free, sweeping
          the network for other machines is three seconds of multicast on the wifi a race is
          being run over — so each carries its own clock and its own choice
          (`SectionRefresh`). One clock over the lot would price them all at the most
          expensive of them. */}
      <div className="mt-6 grid gap-3">
        {/* First, because it is the one card here whose answer can be wrong in a way that
            makes every other answer wrong: a machine three releases behind is a machine
            whose format list, sync protocol and station support are all somebody else's.
            The window only — a browser on the venue network cannot install onto the
            laptop, and is told so by `UpdateBanner` instead. */}
        <Boundary fallback={null}>
          <AppUpdateCard />
        </Boundary>
        <Boundary fallback={null}>
          <LogUploadCard />
        </Boundary>
        <Boundary fallback={null}>
          <NetworkThrottleCard />
        </Boundary>
        <Boundary fallback={null}>
          <MachineNetworkCard />
        </Boundary>
        <Boundary fallback={null}>
          <CloudChoiceCard />
        </Boundary>
        <Boundary fallback={null}>
          <NetworkSearch />
        </Boundary>
        <Boundary fallback={null}>
          <Connections />
        </Boundary>
      </div>
    </div>
  );
}
