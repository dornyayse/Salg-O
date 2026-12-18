import * as React from "react";
import { FormattedMessage, useIntl } from "react-intl";
import { GaugeIcon, UnplugIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { can } from "@/lib/environment";
import {
  dropNow,
  engaged,
  installFetchThrottle,
  isOn,
  MAX_LOSS_PERCENT,
  OFF,
  PRESETS,
  presetOf,
  setThrottle,
  useThrottle,
  type Preset,
  type Throttle,
  type ThrottleState,
} from "@/lib/throttle";

type NumberField =
  | "latency_ms"
  | "jitter_ms"
  | "down_kbps"
  | "up_kbps"
  | "loss_percent"
  | "outage_every_s"
  | "outage_for_s";

/**
 * The debug throttle on this machine's link to the cloud (`lib/throttle`), on the Local network
 * page. Forgotten when the app closes.
 */
export function NetworkThrottleCard() {
  const intl = useIntl();
  const state = useThrottle();
  const throttle = state.throttle;
  const [error, setError] = React.useState<string | null>(null);
  const [dropSeconds, setDropSeconds] = React.useState("30");
  if (!can.throttleTheNetwork()) return null;
  const preset = presetOf(throttle);
  const run = (work: Promise<void>) => {
    setError(null);
    work.catch((e: unknown) => setError(String(e)));
  };
  const apply = (next: Throttle) => run(setThrottle(next));
  const choose = (value: string) => {
    const keep = {
      include_local: throttle.include_local,
      outage_cut: throttle.outage_cut,
    };
    if (value === "off") apply({ ...OFF, ...keep });
    else if (value === "offline") apply({ ...OFF, ...keep, offline: true });
    else if (value === "custom")
      apply({
        ...throttle,
        offline: false,
        latency_ms: throttle.latency_ms || 300,
      });
    else apply({ ...OFF, ...PRESETS[value as keyof typeof PRESETS], ...keep });
  };
  const number = (
    field: NumberField,
    label: string,
    step = 1,
    max?: number,
  ) => (
    <div className="grid gap-1">
      <Label htmlFor={`throttle-${field}`} className="text-xs">
        {label}
      </Label>
      <Input
        id={`throttle-${field}`}
        type="number"
        min={0}
        max={max}
        step={step}
        className="h-8 w-28"
        defaultValue={throttle[field]}
        key={`${field}-${throttle[field]}`}
        onBlur={(e) => {
          const raw = Math.max(0, Number(e.target.value) || 0);
          const value =
            step < 1
              ? Math.min(max ?? raw, Math.round(raw * 10) / 10)
              : Math.round(Math.min(max ?? raw, raw));
          if (value !== throttle[field])
            apply({ ...throttle, offline: false, [field]: value });
        }}
      />
    </div>
  );
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage
            defaultMessage="Slow the internet down (testing)"
            description="Title of the network throttle card"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Makes this machine's connection to the cloud behave like a poor mobile link, to see how a race copes. Machines on this network are not affected unless you say so. Turned off when the app closes."
            description="What the network throttle card does"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-4 text-sm">
        <Select value={preset} onValueChange={choose}>
          <SelectTrigger size="sm" className="w-64">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {(
              [
                "off",
                "fast4g",
                "slow4g",
                "3g",
                "unstable",
                "weak",
                "offline",
                "custom",
              ] as Preset[]
            ).map((p) => (
              <React.Fragment key={p}>
                {p === "unstable" || p === "offline" ? (
                  <SelectSeparator />
                ) : null}
                <SelectItem value={p}>
                  <PresetName preset={p} />
                </SelectItem>
              </React.Fragment>
            ))}
          </SelectContent>
        </Select>

        {isOn(throttle) && !throttle.offline ? (
          <>
            <div className="flex flex-wrap gap-3">
              {number(
                "latency_ms",
                intl.formatMessage({
                  defaultMessage: "Round trip (ms)",
                  description: "Network throttle: latency field",
                }),
              )}
              {number(
                "jitter_ms",
                intl.formatMessage({
                  defaultMessage: "Jitter (ms)",
                  description:
                    "Network throttle: random extra round trip field",
                }),
              )}
              {number(
                "down_kbps",
                intl.formatMessage({
                  defaultMessage: "Download (kbit/s)",
                  description: "Network throttle: download field",
                }),
              )}
              {number(
                "up_kbps",
                intl.formatMessage({
                  defaultMessage: "Upload (kbit/s)",
                  description: "Network throttle: upload field",
                }),
              )}
              {number(
                "loss_percent",
                intl.formatMessage({
                  defaultMessage: "Packet loss (%)",
                  description: "Network throttle: packet loss field",
                }),
                0.1,
                MAX_LOSS_PERCENT,
              )}
            </div>
            <div className="flex flex-wrap items-end gap-3">
              {number(
                "outage_every_s",
                intl.formatMessage({
                  defaultMessage: "Drop-out about every (s)",
                  description:
                    "Network throttle: how often an outage comes, 0 never",
                }),
              )}
              {number(
                "outage_for_s",
                intl.formatMessage({
                  defaultMessage: "Each lasting (s)",
                  description: "Network throttle: how long an outage lasts",
                }),
              )}
            </div>
          </>
        ) : null}

        <div className="grid gap-2">
          <div className="flex items-center gap-3">
            <Switch
              id="throttle-cut"
              checked={throttle.outage_cut}
              onCheckedChange={(on) => apply({ ...throttle, outage_cut: on })}
            />
            <Label htmlFor="throttle-cut">
              <FormattedMessage
                defaultMessage="A drop-out cuts connections (otherwise they hang until it passes)"
                description="Network throttle: whether an outage resets connections or stalls them"
              />
            </Label>
          </div>
          <div className="flex items-center gap-3">
            <Switch
              id="throttle-local"
              checked={throttle.include_local}
              onCheckedChange={(on) =>
                apply({ ...throttle, include_local: on })
              }
            />
            <Label htmlFor="throttle-local">
              <FormattedMessage
                defaultMessage="Slow down machines on this network too"
                description="Network throttle: switch that includes the local network"
              />
            </Label>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              run(
                dropNow(
                  Math.max(
                    1,
                    Math.min(600, Math.round(Number(dropSeconds) || 30)),
                  ),
                ),
              )
            }
          >
            <UnplugIcon className="size-4" aria-hidden />
            <FormattedMessage
              defaultMessage="Drop the connection now"
              description="Network throttle: button starting an outage now"
            />
          </Button>
          <FormattedMessage
            defaultMessage="for {input} seconds"
            description="Network throttle: after the drop-now button; input is a number field"
            values={{
              input: (
                <Input
                  aria-label={intl.formatMessage({
                    defaultMessage: "Seconds",
                    description:
                      "Network throttle: length of the outage started by hand",
                  })}
                  type="number"
                  min={1}
                  max={600}
                  className="inline-flex h-8 w-20"
                  value={dropSeconds}
                  onChange={(e) => setDropSeconds(e.target.value)}
                />
              ),
            }}
          />
        </div>
        <OutageLine state={state} />
        {error ? <p className="text-xs text-destructive">{error}</p> : null}
      </CardContent>
    </Card>
  );
}

function secondsUntil(at: number | null): number | null {
  return at === null ? null : Math.max(0, Math.ceil((at - Date.now()) / 1000));
}

function OutageLine({ state }: { state: ThrottleState }) {
  const ends = secondsUntil(state.outageEndsAt);
  const next = secondsUntil(state.nextOutageAt);
  if (ends !== null && ends > 0) {
    return (
      <p className="text-xs font-medium text-destructive">
        <FormattedMessage
          defaultMessage="Connection dropped — back in {seconds} s."
          description="Network throttle: an outage is under way"
          values={{ seconds: ends }}
        />
      </p>
    );
  }
  if (next !== null) {
    return (
      <p className="text-xs text-muted-foreground">
        <FormattedMessage
          defaultMessage="Next drop-out in about {seconds} s."
          description="Network throttle: when the next scheduled outage is due"
          values={{ seconds: next }}
        />
      </p>
    );
  }
  return null;
}

function PresetName({ preset }: { preset: Preset }) {
  switch (preset) {
    case "off":
      return (
        <FormattedMessage
          defaultMessage="No throttling"
          description="Network throttle preset: off"
        />
      );
    case "fast4g":
      return (
        <FormattedMessage
          defaultMessage="Fast 4G"
          description="Network throttle preset, as Chrome names it"
        />
      );
    case "slow4g":
      return (
        <FormattedMessage
          defaultMessage="Slow 4G"
          description="Network throttle preset, as Chrome names it"
        />
      );
    case "3g":
      return (
        <FormattedMessage
          defaultMessage="3G"
          description="Network throttle preset, as Chrome names it"
        />
      );
    case "unstable":
      return (
        <FormattedMessage
          defaultMessage="Unstable mobile (loss, drop-outs)"
          description="Network throttle preset: slow 4G with jitter, 2% loss and a 30 s drop-out every two minutes"
        />
      );
    case "weak":
      return (
        <FormattedMessage
          defaultMessage="Weak signal at the edge of the woods"
          description="Network throttle preset: very slow, 5% loss and a 30 s drop-out every minute"
        />
      );
    case "offline":
      return (
        <FormattedMessage
          defaultMessage="Offline"
          description="Network throttle preset: nothing gets through"
        />
      );
    case "custom":
      return (
        <FormattedMessage
          defaultMessage="Custom"
          description="Network throttle preset: own figures"
        />
      );
  }
}

/**
 * On every page while the throttle is on — a machine left slowed down after a test would look
 * like a bad uplink on race day. Also where the window's own `fetch` is put behind it.
 */
export function NetworkThrottleBanner() {
  React.useEffect(() => installFetchThrottle(), []);
  const state = useThrottle();
  if (!can.throttleTheNetwork() || !engaged(state)) return null;
  const ends = secondsUntil(state.outageEndsAt);
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-amber-500/15 px-4 py-1.5 text-sm lg:px-6">
      <GaugeIcon className="size-4 shrink-0" aria-hidden />
      <span>
        {isOn(state.throttle) ? (
          <FormattedMessage
            defaultMessage="The internet is slowed down for testing: {preset}."
            description="Banner while the network throttle is on"
            values={{
              preset: <PresetName preset={presetOf(state.throttle)} />,
            }}
          />
        ) : null}
        {ends !== null && ends > 0 ? (
          <strong className="ml-1 text-destructive">
            <FormattedMessage
              defaultMessage="Connection dropped — back in {seconds} s."
              description="Network throttle: an outage is under way"
              values={{ seconds: ends }}
            />
          </strong>
        ) : null}
      </span>
      <Button
        size="sm"
        variant="outline"
        className="h-7"
        onClick={() => void setThrottle({ ...OFF })}
      >
        <FormattedMessage
          defaultMessage="Turn off"
          description="Banner button that turns the network throttle off"
        />
      </Button>
    </div>
  );
}
