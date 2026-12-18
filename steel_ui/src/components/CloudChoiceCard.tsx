import { FormattedMessage, useIntl } from "react-intl";

import { useCloudChoice, useChooseCloud } from "@/api/cloudChoice";
import { can } from "@/lib/environment";
import { RequestError } from "@/components/RequestError";
import { CloudKindBadge } from "@/components/CloudKindBadge";
import { UpdateChannelSwitch } from "@/components/AppUpdateCard";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";

/**
 * Which steel_online this machine syncs with, and whether that one is real or a place to
 * practise — on the app's own front page.
 *
 * It exists for one situation: the machine steel is *developed* on has to point at the
 * test deployment on a Tuesday and at production on a Saturday, and the only way to say
 * so was `STEEL_CLOUD_URL` — which means quitting the app, and on Windows means the
 * system settings dialog. So in practice it stayed on whatever it was installed with.
 *
 * Three things are deliberate about how it is shown.
 *
 * **Nothing is drawn unless there is a machine to administer.** The route is the machine's
 * own, so on a page served by the cloud there is nothing to ask and the card would be an
 * empty 404.
 *
 * **It is no longer administrators only.** It was until 0.3.15, and the check was circular:
 * a machine learns who its administrators are by asking its cloud, so a machine with no
 * cloud had none and this — the one control that could give it one — refused everybody. A
 * phone met that on first launch, having no command line to escape through. What bounds the
 * control is the offered list rather than the caller: nothing outside it is accepted, and
 * pointing a machine somewhere grants nobody anything there.
 *
 * **It says where the current answer comes from.** "Production" and "Production, from
 * this machine's environment" are the same address and different situations: the second
 * is what every venue laptop shows, and somebody who cannot tell them apart will try to
 * clear a choice that was never made.
 *
 * **Real or test is on every row.** See `CloudKindBadge` for why the label alone is not
 * enough.
 *
 * **Switching is one press with no confirmation, and that is on purpose.** It changes
 * where races are pushed, which sounds like it deserves a dialog — but it is reversible
 * by pressing the other button, it is visible on the card afterwards, and the machine is
 * in front of whoever is pressing it. A confirmation here would be ceremony on the one
 * action this card exists to make quick.
 */
export function CloudChoiceCard() {
  const intl = useIntl();
  // Only where there is a machine to administer. The route is the machine's own, and the
  // card would be an empty 404 on a page served by the cloud.
  const inApp = can.administerTheMachine();
  const cloud = useCloudChoice(inApp);
  const choose = useChooseCloud();

  if (!inApp || !cloud.data) return null;

  const { current, current_kind, source, environment, choices } = cloud.data;

  // A deployment that is in force but not on the list — someone's `STEEL_CLOUD_URL`
  // pointing somewhere else — is shown as a row of its own rather than left looking as
  // though nothing is selected.
  const listed = choices.some((c) => c.url === current);

  return (
    <Card>
      <CardContent className="grid gap-3 py-4">
        <div className="flex flex-wrap items-center gap-2">
          <p className="font-medium">
            <FormattedMessage
              defaultMessage="Cloud this machine syncs with"
              description="Heading of the app's deployment switch"
            />
          </p>
          <CloudKindBadge kind={current_kind} />
        </div>

        <p className="text-sm text-muted-foreground">
          {source === "none" ? (
            <FormattedMessage
              defaultMessage="This machine syncs with nothing: its races stay on it."
              description="Shown when no cloud is configured at all"
            />
          ) : source === "environment" ? (
            <FormattedMessage
              defaultMessage="Currently {url}, from this machine's environment."
              description="Shown when the cloud comes from STEEL_CLOUD_URL rather than a choice"
              values={{ url: <span className="font-mono">{current}</span> }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="Currently {url}, chosen here."
              description="Shown when the cloud was chosen on this machine"
              values={{ url: <span className="font-mono">{current}</span> }}
            />
          )}
        </p>

        <div className="flex flex-wrap gap-2">
          {choices.map((choice) => {
            const selected = choice.url === current;
            return (
              <Button
                key={choice.url}
                type="button"
                size="sm"
                variant={selected ? "default" : "outline"}
                disabled={choose.isPending || selected}
                title={choice.url}
                onClick={() => choose.mutate(choice.url)}
              >
                {choice.label}
                <CloudKindBadge kind={choice.kind} className="ml-1.5 border-current/40" />
              </Button>
            );
          })}
          {/* Only where it would do something: with no choice stored there is nothing to
              clear, and a button that is always there and usually inert reads as broken. */}
          {source === "stored" ? (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={choose.isPending}
              onClick={() => choose.mutate(null)}
            >
              {environment
                ? intl.formatMessage(
                    {
                      defaultMessage: "Back to {url}",
                      description: "Clears the chosen deployment, naming what it falls back to",
                    },
                    { url: environment },
                  )
                : intl.formatMessage({
                    defaultMessage: "Clear the choice",
                    description: "Clears the chosen deployment when there is no fallback",
                  })}
            </Button>
          ) : null}
        </div>

        {/* Which builds this machine installs, beside which deployment it syncs with: the two
            choices somebody testing makes together. */}
        <UpdateChannelSwitch />

        {!listed && current ? (
          <p className="font-mono text-xs text-muted-foreground">{current}</p>
        ) : null}

        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Takes effect within about ten seconds. The races already on this machine stay where they are — only where it syncs them changes, so a race pushed to one deployment is not moved to the other."
            description="What changing the deployment does and does not do"
          />
        </p>

        <RequestError error={choose.error} />
      </CardContent>
    </Card>
  );
}
