import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  type Peer,
  peerKey,
  peerName,
  peerUrl,
  useLastFoundPeers,
  useSearchForPeers,
} from "@/api/peers";
import { useAskToConnect, useOutgoingConnections } from "@/api/connections";
import { useAuthUser } from "@/auth/useAuth";
import { RequestError } from "@/components/RequestError";
import { Input } from "@/components/ui/input";
import { SectionRefresh } from "@/components/SectionRefresh";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { can } from "@/lib/environment";

/**
 * The other steel machines on this network, when somebody asks.
 *
 * # Why it is a button
 *
 * This used to be continuous: the machine browsed for `_steel._tcp` for the life of the
 * process and kept a list up to date, for a question nobody had asked. Two things were
 * wrong with that. It is multicast traffic on the network a race is being run over, all
 * day, for nothing; and a list maintained in the background is a list that is quietly
 * wrong — a machine that is switched off does not reliably say goodbye, so what is on
 * screen is a claim about the room that nobody has checked.
 *
 * A search is an act with a beginning and an end. What comes back is what answered in the
 * three seconds after the press, which is both cheaper and more honest: it is a list of
 * who was there when you asked, and it does not pretend to be anything else.
 *
 * # What it does not do yet
 *
 * Nothing but look. Reaching one of these machines needs the two of them to agree who is
 * asking and what they are allowed to see, and that is a design rather than a button — so
 * the address is shown and going there is left to a person, deliberately, until there is
 * something better to offer than an unauthenticated link.
 *
 * Only where there is a machine to search from: mDNS is the app's own server browsing its
 * own network. In a browser on the cloud there is no network worth asking about.
 */
export function NetworkSearch() {
  const onMachine = can.administerTheMachine();
  const found = useLastFoundPeers(onMachine);
  const search = useSearchForPeers();

  if (!onMachine) return null;

  const peers = search.data ?? found.data ?? [];
  // Told apart because they read identically on screen and mean opposite things: nobody
  // has looked, against nobody is there.
  const searched = search.isSuccess || (found.data?.length ?? 0) > 0;

  return (
    <Card>
      <CardContent className="grid gap-3 py-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="font-medium">
            <FormattedMessage
              defaultMessage="Other machines on this network"
              description="Heading of the card that searches the local network for other steel machines"
            />
          </p>
          <div className="flex flex-wrap items-center gap-2">
            {/* Off unless somebody turns it on, unlike the lists below. Every tick here is
                a three-second multicast sweep of the network a race is being run over, so
                it is a cost worth choosing rather than inheriting. */}
            <SectionRefresh
              storageKey="network-search"
              defaultInterval={0}
              busy={search.isPending}
              onRefresh={() => {
                if (!search.isPending) search.mutate();
              }}
            />
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={search.isPending}
              onClick={() => search.mutate()}
            >
              {search.isPending ? (
                <FormattedMessage
                  defaultMessage="Searching…"
                  description="Label of the network search button while it is running"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Search for events on the network"
                  description="Label of the button that looks for other steel machines on the local network"
                />
              )}
            </Button>
          </div>
        </div>

        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Looks for other machines running <app>Salg-O</app> here, and takes a few seconds. Nothing is searched for until you ask, and what comes back is who answered just now."
            description="Explains what the network search does"
          />
        </p>

        {peers.length > 0 ? (
          <ul className="grid gap-2">
            {/* Keyed by where it is, not what it is called: two machines are allowed to
                have the same name, and keying on that would collapse them into one row. */}
            {peers.map((peer) => (
              <PeerRow key={peerKey(peer)} peer={peer} />
            ))}
          </ul>
        ) : searched ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="No other machines answered. They have to be running <app>Salg-O</app> and be on this same network."
              description="Shown when a network search found nothing"
            />
          </p>
        ) : null}

        <RequestError error={search.error} />
      </CardContent>
    </Card>
  );
}

/** One machine that answered: what it is called, where it is, and how to ask it. */
function PeerRow({ peer }: { peer: Peer }) {
  const url = peerUrl(peer);
  const version = peer.properties.version;
  const role = peer.properties.role;
  const intl = useIntl();
  const ask = useAskToConnect();
  const outgoing = useOutgoingConnections(true);
  const { user } = useAuthUser();

  // Keyed on the advertised instance, which is what the other machine will store the grant
  // under — so a row knows whether this machine has already asked that one.
  const already = outgoing.data?.find((asked) => asked.instance_id === peer.instance);

  /**
   * The name to send when there is no account to send instead.
   *
   * Asked for inline rather than in a dialog or a `window.prompt`: WebView2 does not
   * reliably offer the latter, and a dialog for one short word on a row somebody is already
   * looking at is ceremony. Empty until the button is pressed, so the row stays a row.
   */
  const [naming, setNaming] = useState(false);
  const [called, setCalled] = useState("");

  /**
   * Ask, saying who is asking.
   *
   * With an account, that is the account — nothing to type, and the other end gets a name it
   * can check. With nobody signed in, which is a laptop in a wood and the case the whole
   * offline half of this application exists for, there is nothing to check and the honest
   * substitute is a name somebody types. It travels as a claim and is shown as one.
   */
  const request = (url: string) => {
    if (user) {
      ask.mutate({ instance_id: peer.instance, name: peerName(peer), address: url });
      return;
    }
    if (!naming) {
      setNaming(true);
      return;
    }
    const typed = called.trim();
    if (!typed) return;
    ask.mutate(
      { instance_id: peer.instance, name: peerName(peer), address: url, called_itself: typed },
      { onSuccess: () => setNaming(false) },
    );
  };

  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border p-3">
      <span className="font-medium">{peerName(peer)}</span>
      {role ? (
        <Badge variant="secondary" className="text-[10px]">
          {role}
        </Badge>
      ) : null}
      {/* The address, as text rather than a link: going there is what needs permission, and
          the button beside it is how that is asked for. */}
      <span className="font-mono text-xs text-muted-foreground">{url ?? peer.host}</span>
      {version ? (
        <span className="font-mono text-xs text-muted-foreground">{version}</span>
      ) : null}

      <div className="ml-auto flex items-center gap-2">
        {already?.accepted ? (
          <Badge variant="secondary">
            <FormattedMessage
              defaultMessage="Connected"
              description="Badge on a discovered machine that has let this one in"
            />
          </Badge>
        ) : already ? (
          <Badge variant="outline">
            <FormattedMessage
              defaultMessage="Waiting for them"
              description="Badge on a discovered machine that has been asked but has not answered"
            />
          </Badge>
        ) : url ? (
          <>
            {naming ? (
              <Input
                autoFocus
                value={called}
                maxLength={60}
                className="h-8 w-44 text-sm"
                placeholder={intl.formatMessage({
                  defaultMessage: "e.g. Finish tent",
                  description: "Placeholder for the name a machine sends when not signed in",
                })}
                aria-label={intl.formatMessage({
                  defaultMessage: "What to call this machine",
                  description: "Label of the field naming this machine in a connection request",
                })}
                onChange={(event) => setCalled(event.currentTarget.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") request(url);
                  if (event.key === "Escape") setNaming(false);
                }}
              />
            ) : null}
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={ask.isPending || (naming && !called.trim())}
              loading={ask.isPending}
              onClick={() => request(url)}
            >
              {naming ? (
                <FormattedMessage
                  defaultMessage="Send request"
                  description="Button sending a connection request with the typed name"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Ask to connect"
                  description="Button asking another machine for permission to connect to it"
                />
              )}
            </Button>
          </>
        ) : null}
      </div>
      <RequestError error={ask.error} />
    </li>
  );
}
