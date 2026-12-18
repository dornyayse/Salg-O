import { FormattedMessage } from "react-intl";

import { useCloudChoice, useSetOffline } from "@/api/cloudChoice";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { can, environment } from "@/lib/environment";

/**
 * Whether this machine talks to the cloud, and a switch to change it.
 *
 * ## Why it is not an administrator's control
 *
 * Choosing *which* deployment is; this is not. It grants nothing and reaches nothing new —
 * it only stops the machine reaching out — and the person who knows the uplink has gone is
 * the one standing at the finish, who is often signed in with the event's passphrase and
 * is never a global administrator. Gating it on the cloud's administrators would also be
 * circular: being offline is exactly the state in which the cloud cannot be asked who they
 * are, so the switch would be unusable in the situation it exists for.
 *
 * ## What "offline" means here
 *
 * The whole machine, not this page. The sync loop stands down — no lease heartbeat,
 * nothing pushed, nothing pulled — and every screen stops asking the cloud. The race
 * itself is untouched: it is held in this machine's own database, which is the point of
 * the app. Said on the card, because "offline" could otherwise be read as "the app will
 * stop working", which is the opposite of true.
 *
 * A lease this machine holds will expire while it is off, so it is worth knowing that
 * switching back on is what resumes mastership rather than a restart.
 */
export function MachineNetworkCard() {
  const onMachine = can.administerTheMachine();
  const cloud = useCloudChoice(onMachine);
  const setOffline = useSetOffline();

  if (!onMachine || !cloud.data) return null;
  const { offline, configured } = cloud.data;

  return (
    <Card>
      <CardContent className="grid gap-3 py-4">
        <div className="flex flex-wrap items-center gap-2">
          <p className="font-medium">
            <FormattedMessage
              defaultMessage="This machine's network"
              description="Heading of the app's offline switch"
            />
          </p>
          {offline ? (
            <Badge variant="destructive">
              <FormattedMessage
                defaultMessage="Offline"
                description="Badge when the machine is switched off the network"
              />
            </Badge>
          ) : (
            <Badge variant="secondary">
              <FormattedMessage
                defaultMessage="Online"
                description="Badge when the machine talks to the cloud"
              />
            </Badge>
          )}
          {/* Which of the two app surfaces this is. Not decoration: somebody reading a
              screenshot from a helper's phone needs to know it is not the window. */}
          <Badge variant="outline" className="font-mono text-[10px]">
            {environment()}
          </Badge>
        </div>

        <p className="text-sm text-muted-foreground">
          {offline ? (
            <FormattedMessage
              defaultMessage="Nothing is sent to or fetched from the cloud. The races on this machine keep working — they are held here — but nothing new arrives, nothing is published, and a race this machine is running will stop being reserved for it."
              description="What being offline means"
            />
          ) : configured ? (
            <FormattedMessage
              defaultMessage="Syncing with {url}."
              description="What the machine is talking to"
              values={{ url: <span className="font-mono">{configured}</span> }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="No cloud is configured, so this machine already keeps to itself."
              description="Shown when there is nothing to be offline from"
            />
          )}
        </p>

        <div className="flex flex-wrap gap-2">
          <Button
            type="button"
            size="sm"
            variant={offline ? "default" : "outline"}
            disabled={setOffline.isPending || (!offline && !configured)}
            loading={setOffline.isPending}
            onClick={() => setOffline.mutate(!offline)}
          >
            {offline ? (
              <FormattedMessage
                defaultMessage="Go back online"
                description="Button putting the machine back on the network"
              />
            ) : (
              <FormattedMessage
                defaultMessage="Work offline"
                description="Button taking the machine off the network"
              />
            )}
          </Button>
        </div>

        <RequestError error={setOffline.error} />
      </CardContent>
    </Card>
  );
}
