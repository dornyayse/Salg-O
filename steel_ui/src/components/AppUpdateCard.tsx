import { DownloadIcon, RefreshCwIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  type UpdateChannel,
  useInstallUpdate,
  useRacesRunningHere,
  useSetUpdateChannel,
  useUpdateCheck,
} from "@/api/updates";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { can } from "@/lib/environment";

/**
 * Whether this installation is current, and the one press that makes it so.
 *
 * On the local-network page rather than in a menu, because it belongs with the other
 * things that are decided about a machine the morning before a race rather than during
 * one: which deployment it syncs with, what it can see on the network, whether its disk
 * is healthy. Somebody setting a venue up will pass this; somebody running a race will
 * not, which is the intent.
 *
 * **The install is never automatic, and it is refused outright while a race is live on
 * this machine.** Installing restarts the process. The lease survives that — it has a TTL
 * and this machine re-claims it coming back up — but the cable to the station, the queue
 * being applied and the window somebody is typing into do not, and none of those announce
 * themselves as lost. So `races` is asked first, and a non-zero answer replaces the button
 * with the reason, which names the race where it can. Waiting until the race is over
 * costs an afternoon; a restart at the download tent costs the punches nobody noticed
 * were missing.
 *
 * A build with no update endpoint — anything not made by the release workflow — draws
 * nothing rather than reporting a failed check every six hours. See `api/updates.ts`.
 */
export function AppUpdateCard() {
  const check = useUpdateCheck();
  const running = useRacesRunningHere();
  const install = useInstallUpdate();
  const setChannel = useSetUpdateChannel();
  const confirmInstall = useConfirmInstall();

  if (!can.updateItself()) return null;
  const result = check.data;
  if (!result || result.state === "unsupported" || result.state === "unconfigured") return null;

  const busy = running.data?.total ?? 0;
  const names = running.data?.races.map((race) => race.name) ?? [];
  const channel: UpdateChannel | null =
    result.state === "current" || result.state === "available" || result.state === "failed"
      ? (result.channel ?? null)
      : null;
  const onInstall = async () => {
    const found = result.state === "available" ? result.update : null;
    if (found && (await confirmInstall(found.version))) install.mutate();
  };

  return (
    <Card>
      <CardContent className="grid gap-3 py-4">
        <div className="flex flex-wrap items-center gap-2">
          <p className="font-medium">
            <FormattedMessage
              defaultMessage="This installation"
              description="Heading of the application update card"
            />
          </p>
          {result.state === "available" ? (
            <Badge>
              <FormattedMessage
                defaultMessage="Update available"
                description="Badge shown when a newer version of the application exists"
              />
            </Badge>
          ) : null}
        </div>

        {/* Which line this machine follows. Switching asks the line at once, so its newest
            build is offered straight away — older too, when the line is stable. */}
        {channel ? (
          <div className="grid gap-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm">
                <FormattedMessage
                  defaultMessage="Update channel"
                  description="Label of the choice between the stable and the testing release line of the application"
                />
              </span>
              {(["stable", "alpha"] as const).map((line) => (
                <Button
                  key={line}
                  type="button"
                  size="sm"
                  variant={channel === line ? "default" : "outline"}
                  disabled={setChannel.isPending || install.isPending}
                  onClick={() => channel !== line && setChannel.mutate(line)}
                >
                  {line === "stable" ? (
                    <FormattedMessage
                      defaultMessage="Stable — what production runs"
                      description="The stable update channel: the version the production server runs"
                    />
                  ) : (
                    <FormattedMessage
                      defaultMessage="Testing — the newest build"
                      description="The testing update channel: every new build as soon as it is made"
                    />
                  )}
                </Button>
              ))}
            </div>
            <p className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Stable gets a new version when production does. Testing gets every new build as soon as it is made. Switching offers the newest version of the line you choose."
                description="Hint under the update channel choice"
              />
            </p>
            {setChannel.error ? <RequestError error={setChannel.error} /> : null}
          </div>
        ) : null}

        {result.state === "current" ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="This machine is running the current version."
              description="Shown when no application update is available"
            />
          </p>
        ) : null}

        {result.state === "failed" ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Could not reach the update service: {error}. The application is unaffected; it will try again later."
              description="Shown when the update check could not be made"
              values={{ error: result.error }}
            />
          </p>
        ) : null}

        {result.state === "available" ? (
          <>
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Version {version} is available."
                description="Shown when a newer application version exists"
                values={{ version: result.update.version }}
              />
            </p>
            {result.update.older ? (
              <p className="text-sm text-muted-foreground">
                <FormattedMessage
                  defaultMessage="This is older than the version running now: it is the one production runs. A race made with the newer version may need this machine updated again to open."
                  description="Shown when the stable channel offers a version older than the testing build installed"
                />
              </p>
            ) : null}
            {result.update.notes ? (
              <p className="whitespace-pre-line text-sm text-muted-foreground">
                {result.update.notes}
              </p>
            ) : null}

            {busy > 0 ? (
              <p className="text-sm font-medium text-destructive">
                {names.length > 0 ? (
                  <FormattedMessage
                    defaultMessage="Not while this machine is running {names}. Installing restarts the application, which drops the timing station and the changes it is applying. Update once the race is over."
                    description="Why the update button is withheld while this machine masters a race"
                    values={{ names: names.join(", ") }}
                  />
                ) : (
                  <FormattedMessage
                    defaultMessage="Not while this machine is running a race. Installing restarts the application, which drops the timing station and the changes it is applying. Update once the race is over."
                    description="Why the update button is withheld while this machine masters a race the reader may not see"
                  />
                )}
              </p>
            ) : null}

            <div className="flex flex-wrap items-center gap-2">
              <Button
                onClick={onInstall}
                disabled={busy > 0 || install.isPending || running.isLoading}
                loading={busy > 0 || install.isPending}
              >
                <DownloadIcon className="size-4" aria-hidden />
                {install.isPending ? (
                  <FormattedMessage
                    defaultMessage="Installing…"
                    description="Update button while the installer is downloading and running"
                  />
                ) : (
                  <FormattedMessage
                    defaultMessage="Install and restart"
                    description="Button that installs an application update"
                  />
                )}
              </Button>
            </div>
          </>
        ) : null}

        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => check.refetch()}
            disabled={check.isFetching}
          >
            <RefreshCwIcon className="size-4" aria-hidden />
            <FormattedMessage
              defaultMessage="Check now"
              description="Button that re-runs the application update check"
            />
          </Button>
        </div>

        {install.error ? <RequestError error={install.error} /> : null}
      </CardContent>
    </Card>
  );
}

/**
 * The question before installing, shared by this card and the bar's banner (`UpdateBanner`):
 * installing restarts the machine's server and drops the station, so it is always asked.
 */
export function useConfirmInstall() {
  const intl = useIntl();
  const confirm = useConfirm();
  return (version: string) =>
    confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Install Salg-O {version} and restart?",
          description: "Title of the confirmation before installing an application update",
        },
        { version },
      ),
      description: intl.formatMessage({
        defaultMessage:
          "The application closes, installs and starts again. Anything plugged into this machine — the timing station above all — reconnects once it is back. Do not do this while a race is being run here.",
        description: "What installing an update does to the machine",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Install and restart",
        description: "Confirming button on the update dialog",
      }),
    });
}

/**
 * The testing line as one switch, for beside the deployment choice: on is `alpha`, off is
 * `stable`. The same check and command as the card's channel buttons, so the two cannot
 * disagree; the newest build of the line chosen is then offered by the card and the banner.
 */
export function UpdateChannelSwitch() {
  const check = useUpdateCheck();
  const setChannel = useSetUpdateChannel();
  if (!can.updateItself()) return null;
  const result = check.data;
  const channel =
    result && (result.state === "current" || result.state === "available" || result.state === "failed")
      ? (result.channel ?? null)
      : null;
  if (!channel) return null;
  return (
    <div className="grid gap-1">
      <div className="flex items-center gap-2">
        <Switch
          id="alpha-updates"
          checked={channel === "alpha"}
          disabled={setChannel.isPending}
          onCheckedChange={(on) => setChannel.mutate(on ? "alpha" : "stable")}
        />
        <Label htmlFor="alpha-updates" className="text-sm font-normal">
          <FormattedMessage
            defaultMessage="Alpha updates — every new build"
            description="Switch beside the deployment choice: follow the testing update channel"
          />
        </Label>
      </div>
      {setChannel.error ? <RequestError error={setChannel.error} /> : null}
    </div>
  );
}

