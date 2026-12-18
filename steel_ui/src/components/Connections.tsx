import { FormattedMessage, useIntl } from "react-intl";

import {
  type Connection,
  type ConnectionRequest,
  useAcceptConnection,
  useConnectionRequests,
  useConnections,
  useForgetOutgoing,
  useOutgoingConnections,
  useRefuseConnection,
  useRemoveConnection,
} from "@/api/connections";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { SectionRefresh } from "@/components/SectionRefresh";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { can } from "@/lib/environment";
import { RelativeTime } from "@/components/RelativeTime";

/**
 * Who this machine lets talk to it, and who it has asked.
 *
 * Two machines on a venue's network can see each other — that is what the search finds — and
 * seeing is not being allowed to ask. This is the answer to the second question: a machine
 * asks, somebody standing here says yes or no, and only then do its requests get through.
 *
 * What is authorised is a **machine**, not a person: who may read a start list and who may
 * write a punch is still decided by the account making the request and its role on the event.
 * The connection is the outer door.
 *
 * Waiting requests come first and the accepted ones after, because the first is a thing to
 * do and the second is a thing to check. Nothing here is offered anywhere but on a machine —
 * a browser on the cloud has no network of its own to let anybody onto.
 */
export function Connections() {
  const onMachine = can.administerTheMachine();
  const requests = useConnectionRequests(onMachine);
  const connections = useConnections(onMachine);
  const outgoing = useOutgoingConnections(onMachine);

  if (!onMachine) return null;

  const waiting = requests.data ?? [];
  const admitted = connections.data ?? [];
  const asked = outgoing.data ?? [];

  return (
    <div className="grid gap-3">
      {waiting.length > 0 ? (
        <Card>
          <CardContent className="grid gap-3 py-4">
            <div className="flex flex-wrap items-center gap-2">
              <p className="font-medium">
                <FormattedMessage
                  defaultMessage="Waiting to be let in"
                  description="Heading of the list of machines asking to connect"
                />
              </p>
              <Badge variant="secondary">{waiting.length}</Badge>
            </div>
            <ul className="grid gap-2">
              {waiting.map((request) => (
                <WaitingRow key={request.instance_id} request={request} />
              ))}
            </ul>
          </CardContent>
        </Card>
      ) : null}

      <Card>
        <CardContent className="grid gap-3 py-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="font-medium">
              <FormattedMessage
                defaultMessage="Machines allowed to connect"
                description="Heading of the list of accepted machine connections"
              />
            </p>
            {/* This one asks about the **waiting requests** as well as the admitted
                machines, and that is not tidiness — it is the only thing on the page that
                discovers a request at all. The card above appears when there is one to
                answer, so its own refresh button would be invisible at exactly the moment
                it was needed. One question, asked here: who wants to connect, and who
                already may. Both answers are in this machine's own database and cost
                nothing to ask for. */}
            <SectionRefresh
              storageKey="connections-granted"
              busy={connections.isFetching || requests.isFetching}
              onRefresh={() => {
                void connections.refetch();
                void requests.refetch();
              }}
            />
          </div>
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="These machines may talk to this one. What each person may then read or change is still decided by their own account and their role on the race."
              description="Explains what a machine connection does and does not grant"
            />
          </p>
          {admitted.length > 0 ? (
            <ul className="grid gap-2">
              {admitted.map((connection) => (
                <AdmittedRow key={connection.instance_id} connection={connection} />
              ))}
            </ul>
          ) : (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="No machine has been let in yet."
                description="Shown when no machine connections have been accepted"
              />
            </p>
          )}
        </CardContent>
      </Card>

      {asked.length > 0 ? (
        <Card>
          <CardContent className="grid gap-3 py-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p className="font-medium">
                <FormattedMessage
                  defaultMessage="Machines this one has asked"
                  description="Heading of the list of outgoing connection requests"
                />
              </p>
              {/* Reading this list is also what collects a token that has been granted, so
                  the countdown here is when this machine next asks whether the other end
                  has said yes — and the button is for somebody watching for it. */}
              <SectionRefresh
                storageKey="connections-outgoing"
                busy={outgoing.isFetching}
                onRefresh={() => void outgoing.refetch()}
              />
            </div>
            <ul className="grid gap-2">
              {asked.map((peer) => (
                <AskedRow key={peer.instance_id} peer={peer} />
              ))}
            </ul>
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}

/** One machine asking, with the two answers. */
function WaitingRow({ request }: { request: ConnectionRequest }) {
  const accept = useAcceptConnection();
  const refuse = useRefuseConnection();

  return (
    <li className="grid gap-2 rounded-md border p-3">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <span className="font-medium">{request.name || request.instance_id}</span>
        <span className="font-mono text-xs text-muted-foreground">{request.address}</span>
        <span className="ml-auto text-xs text-muted-foreground"><RelativeTime at={request.asked_at} /></span>
      </div>
      {/* Who is asking, which is the part somebody can actually judge — an address is not a
          decision anybody can make, and a name they recognise is.

          The two cases are drawn differently on purpose. A verified account is evidence: the
          other machine presented a token this one checked. A typed name is a **claim** —
          anybody on the network can send any words — and rendering them identically would
          be the interface telling a small lie at the exact moment somebody is deciding
          whether to trust a machine. */}
      {request.asked_by_uid ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Asked by {who}, signed in"
            description="Says who was signed in on the machine that asked to connect"
            values={{ who: request.asked_by_name || request.asked_by_uid }}
          />
        </p>
      ) : (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Nobody is signed in there. It calls itself “{name}” — that is what somebody typed, not something this machine can check."
            description="Shown when a machine asked to connect with no signed-in account, only a typed name"
            values={{ name: request.called_itself || request.name }}
          />
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          type="button"
          size="sm"
          disabled={accept.isPending || refuse.isPending}
          onClick={() => accept.mutate(request.instance_id)}
        >
          <FormattedMessage
            defaultMessage="Let it in"
            description="Button accepting a machine connection request"
          />
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={accept.isPending || refuse.isPending}
          onClick={() => refuse.mutate(request.instance_id)}
        >
          <FormattedMessage
            defaultMessage="Refuse"
            description="Button refusing a machine connection request"
          />
        </Button>
      </div>
      <RequestError error={accept.error ?? refuse.error} />
    </li>
  );
}

/** One machine that is in, and the way back out. */
function AdmittedRow({ connection }: { connection: Connection }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const remove = useRemoveConnection();

  const takeItBack = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Stop letting {name} connect?",
          description: "Title of the remove-connection confirmation",
        },
        { name: connection.name || connection.instance_id },
      ),
      description: intl.formatMessage({
        defaultMessage:
          "Its next request is refused. It can ask again, and somebody here would have to say yes again.",
        description: "Body of the remove-connection confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Remove",
        description: "Button confirming removal of a machine connection",
      }),
    });
    if (ok) remove.mutate(connection.instance_id);
  };

  return (
    <li className="grid gap-1 rounded-md border p-3">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <span className="font-medium">{connection.name || connection.instance_id}</span>
        <span className="font-mono text-xs text-muted-foreground">{connection.address}</span>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="ml-auto"
          disabled={remove.isPending}
          loading={remove.isPending}
          onClick={() => void takeItBack()}
        >
          <FormattedMessage
            defaultMessage="Remove"
            description="Button removing an accepted machine connection"
          />
        </Button>
      </div>
      <p className="text-xs text-muted-foreground">
        {/* The same distinction the request carried, kept after it: a list that forgets
            which of its rows were vouched for is a list nobody can review later. */}
        {connection.verified ? (
          <FormattedMessage
            defaultMessage="Let in {when} · asked by {who}"
            description="When a machine connection was accepted and who asked for it"
            values={{
              when: <RelativeTime at={connection.accepted_at} />,
              who: connection.asked_by_name || connection.asked_by_uid,
            }}
          />
        ) : (
          <FormattedMessage
            defaultMessage="Let in {when} · called itself “{name}”, nobody signed in"
            description="When an unverified machine connection was accepted and what it claimed to be"
            values={{
              when: <RelativeTime at={connection.accepted_at} />,
              name: connection.called_itself || connection.name,
            }}
          />
        )}
        {/* Only when it has actually been used: "never" and "not since you looked" are
            different things, and the second is the one worth saying. */}
        {connection.last_seen_at ? (
          <>
            {" · "}
            <FormattedMessage
              defaultMessage="last used {when}"
              description="When a connected machine last made a request"
              values={{ when: <RelativeTime at={connection.last_seen_at} /> }}
            />
          </>
        ) : null}
      </p>
      <RequestError error={remove.error} />
    </li>
  );
}

/** One machine this one has asked, and whether they have answered. */
function AskedRow({
  peer,
}: {
  peer: { instance_id: string; name: string; address: string; accepted: boolean; asked_at: string };
}) {
  const forget = useForgetOutgoing();

  return (
    <li className="flex flex-wrap items-baseline gap-x-3 gap-y-1 rounded-md border p-3">
      <span className="font-medium">{peer.name || peer.instance_id}</span>
      <span className="font-mono text-xs text-muted-foreground">{peer.address}</span>
      {peer.accepted ? (
        <Badge variant="secondary">
          <FormattedMessage
            defaultMessage="Let in"
            description="Badge on an outgoing connection that was accepted"
          />
        </Badge>
      ) : (
        <Badge variant="outline">
          <FormattedMessage
            defaultMessage="Waiting"
            description="Badge on an outgoing connection nobody has answered yet"
          />
        </Badge>
      )}
      <span className="text-xs text-muted-foreground">
        <RelativeTime at={peer.asked_at} />
      </span>
      <Button
        type="button"
        size="sm"
        variant="ghost"
        className="ml-auto"
        disabled={forget.isPending}
        loading={forget.isPending}
        onClick={() => forget.mutate(peer.instance_id)}
      >
        <FormattedMessage
          defaultMessage="Forget"
          description="Button dropping an outgoing connection request"
        />
      </Button>
    </li>
  );
}
