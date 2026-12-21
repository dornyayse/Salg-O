import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { CloudIcon, CloudAlertIcon, CloudOffIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { apis } from "@/api/client";
import { useCloudChoice, useSetOffline } from "@/api/cloudChoice";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { can } from "@/lib/environment";
import { cn } from "@/lib/utils";

/**
 * **Online or offline, in the app's bar** — the mode this machine is in, and the switch
 * between the two, one press from anywhere outside a race (a race's bar is the race's, and
 * says where it is run from itself).
 *
 * Three things it can say, because two of them look alike from a chair: *online*; *online,
 * and the cloud is not answering* — the uplink, not a choice; and *offline*, which somebody
 * chose (`cloud_choice::set_offline`: the sync loop stands down and no screen asks the
 * cloud). The races on the machine work in all three.
 *
 * Only where there is a machine: in a browser on the cloud there is no mode to be in.
 */
export function ConnectionPill({ compact = false }: { compact?: boolean }) {
  const intl = useIntl();
  const onMachine = can.administerTheMachine();
  const cloud = useCloudChoice(onMachine);
  const setOffline = useSetOffline();
  const offline = cloud.data?.offline === true;
  const configured = cloud.data?.configured ?? null;
  // Whether the cloud answers, asked gently: it is the uplink at a venue being asked.
  const reach = useQuery({
    queryKey: ["cloud-reach", configured],
    enabled: onMachine && !offline && Boolean(configured),
    retry: false,
    refetchInterval: 30_000,
    queryFn: async () => {
      await apis.online.get("/api/version", { timeout: 6_000 });
      return true;
    },
  });
  if (!onMachine || !cloud.data) return null;

  const alone = !configured;
  const unreachable = !offline && !alone && reach.isError;
  const state = offline || alone ? "offline" : unreachable ? "unreachable" : "online";
  const label =
    state === "online"
      ? intl.formatMessage({ defaultMessage: "Online", description: "App bar: this machine talks to the cloud" })
      : state === "unreachable"
        ? intl.formatMessage({ defaultMessage: "No connection", description: "App bar: this machine is online by choice but the cloud does not answer" })
        : intl.formatMessage({ defaultMessage: "Offline", description: "App bar: this machine is switched off the cloud" });
  const Icon = state === "online" ? CloudIcon : state === "unreachable" ? CloudAlertIcon : CloudOffIcon;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="outline"
          className={cn(
            "h-8 gap-1.5",
            state === "online" && "border-emerald-600/40 text-emerald-700 dark:text-emerald-400",
            state === "unreachable" && "border-amber-500/60 text-amber-700 dark:text-amber-300",
            state === "offline" && "text-muted-foreground",
          )}
          aria-label={intl.formatMessage({ defaultMessage: "Connection: {state}", description: "App bar: accessible name of the online/offline control" }, { state: label })}
        >
          <Icon className="size-4" aria-hidden />
          {compact ? null : <span>{label}</span>}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="grid w-80 gap-3 text-sm">
        <p className="flex items-center gap-2 font-medium">
          <Icon className="size-4" aria-hidden />
          {label}
        </p>
        <p className="text-muted-foreground">
          {alone ? (
            <FormattedMessage defaultMessage="No cloud is chosen, so this machine keeps to itself. Choose one in the settings." description="Connection popover: no cloud configured" />
          ) : offline ? (
            <FormattedMessage
              defaultMessage="Nothing is sent to or fetched from the cloud. The races on this machine keep working; they are sent on when it is back online."
              description="Connection popover: what offline means"
            />
          ) : unreachable ? (
            <FormattedMessage
              defaultMessage="The cloud is not answering — the internet here, most likely. The races on this machine keep working, and are sent on when it answers again."
              description="Connection popover: online but the cloud cannot be reached"
            />
          ) : (
            <FormattedMessage defaultMessage="Syncing with {url}." description="What the machine is talking to" values={{ url: <span className="font-mono">{configured}</span> }} />
          )}
        </p>
        {alone ? null : (
          <Button type="button" size="sm" variant={offline ? "default" : "outline"} disabled={setOffline.isPending} loading={setOffline.isPending} onClick={() => setOffline.mutate(!offline)}>
            {offline ? (
              <FormattedMessage defaultMessage="Go back online" description="Button putting the machine back on the network" />
            ) : (
              <FormattedMessage defaultMessage="Work offline" description="Button taking the machine off the network" />
            )}
          </Button>
        )}
        <RequestError error={setOffline.error} />
        <Link to="/settings" className="text-xs text-muted-foreground underline underline-offset-4">
          <FormattedMessage defaultMessage="Settings" description="Link from the connection popover to the app's settings" />
        </Link>
      </PopoverContent>
    </Popover>
  );
}
