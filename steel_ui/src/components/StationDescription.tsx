import { AlertTriangleIcon, BatteryIcon, BatteryLowIcon, InfoIcon, OctagonAlertIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import type { StationInfo, StationOperatingMode, StationProblem } from "@/api/station";
import { cn } from "@/lib/utils";

/**
 * What the station said about itself when it was opened — product, mode, code, firmware,
 * battery — and, under it, what is wrong with it as the station cards are read on. A station
 * left in clear mode erases every card held on it, which is why that line is red and first.
 */
export function StationDescription({
  station,
  problems,
  baud,
}: {
  station: StationInfo;
  problems: StationProblem[];
  baud?: number | null;
}) {
  const intl = useIntl();
  const battery = station.battery;
  const facts = [
    station.product,
    modeName(intl, station.mode),
    intl.formatMessage(
      { defaultMessage: "code {code}", description: "Station code number, in the station summary line" },
      { code: station.code },
    ),
    intl.formatMessage(
      { defaultMessage: "firmware {firmware}", description: "Station firmware version, in the station summary line" },
      { firmware: station.firmware },
    ),
    station.serial
      ? intl.formatMessage(
          { defaultMessage: "no. {serial}", description: "Station serial number, in the station summary line" },
          { serial: station.serial },
        )
      : null,
    baud === 4800 ? "4800 baud" : null,
  ].filter(Boolean);

  return (
    <div className="grid gap-1.5 text-sm">
      <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-muted-foreground">
        <span>{facts.join(" · ")}</span>
        {battery && (battery.voltage != null || battery.used_percent != null) ? (
          <span
            className={cn(
              "inline-flex items-center gap-1",
              battery.state === "critical" && "text-destructive",
              battery.state === "low" && "text-amber-600 dark:text-amber-400",
            )}
          >
            {battery.state === "ok" || battery.state === "unknown" ? (
              <BatteryIcon className="size-4" aria-hidden />
            ) : (
              <BatteryLowIcon className="size-4" aria-hidden />
            )}
            {[
              battery.voltage != null ? `${battery.voltage.toFixed(2)} V` : null,
              battery.used_percent != null
                ? intl.formatMessage(
                    { defaultMessage: "{percent}% used", description: "Share of a station battery's capacity used" },
                    { percent: battery.used_percent },
                  )
                : null,
            ]
              .filter(Boolean)
              .join(", ")}
          </span>
        ) : null}
      </p>
      {problems.length > 0 ? (
        <ul className="grid gap-1">
          {problems.map((problem) => (
            <li
              key={problem.kind}
              role={problem.severity === "severe" ? "alert" : undefined}
              className={cn(
                "flex items-start gap-2",
                problem.severity === "severe" && "font-medium text-destructive",
                problem.severity === "warning" && "text-amber-700 dark:text-amber-400",
                problem.severity === "info" && "text-muted-foreground",
              )}
            >
              {problem.severity === "severe" ? (
                <OctagonAlertIcon className="mt-0.5 size-4 shrink-0" aria-hidden />
              ) : problem.severity === "warning" ? (
                <AlertTriangleIcon className="mt-0.5 size-4 shrink-0" aria-hidden />
              ) : (
                <InfoIcon className="mt-0.5 size-4 shrink-0" aria-hidden />
              )}
              <span>
                <ProblemText problem={problem} />
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

function ProblemText({ problem }: { problem: StationProblem }) {
  const intl = useIntl();
  switch (problem.kind) {
    case "not_readout":
      return problem.mode === "clear" ? (
        <FormattedMessage
          defaultMessage="The station is in clear mode: every card held on it is erased, not read. Set it to readout with SPORTident Config+."
          description="Station problem: it is set to clear mode"
        />
      ) : (
        <FormattedMessage
          defaultMessage="The station is in {mode} mode, not readout: every card held on it gets a punch. Set it to readout with SPORTident Config+."
          description="Station problem: it is set to a punching mode rather than readout"
          values={{ mode: modeName(intl, problem.mode) }}
        />
      );
    case "legacy_protocol":
      return (
        <FormattedMessage
          defaultMessage="The station speaks the old protocol. Switch on the extended protocol with SPORTident Config+, or cards may not be read."
          description="Station problem: legacy protocol"
        />
      );
    case "autosend":
      return (
        <FormattedMessage
          defaultMessage="Autosend is on. A readout station should wait to be asked; switch autosend off with SPORTident Config+."
          description="Station problem: autosend switched on"
        />
      );
    case "no_handshake":
      return (
        <FormattedMessage
          defaultMessage="Handshake is off. Switch it on with SPORTident Config+ so cards are read when they are held on the station."
          description="Station problem: handshake switched off"
        />
      );
    case "battery_low":
      return (
        <FormattedMessage
          defaultMessage="The station's battery is low. Change it before the next race."
          description="Station problem: battery low"
        />
      );
    case "old_firmware":
      return (
        <FormattedMessage
          defaultMessage="Firmware {current} is older than the newest, {latest}. Update it with SPORTident Config+ when there is time."
          description="Station problem: firmware out of date"
          values={{ current: problem.current, latest: problem.latest }}
        />
      );
  }
}

function modeName(intl: ReturnType<typeof useIntl>, mode: StationOperatingMode): string {
  if (typeof mode === "object") {
    return "beacon" in mode
      ? intl.formatMessage({ defaultMessage: "beacon", description: "Station operating mode: one of the beacon modes" })
      : intl.formatMessage(
          { defaultMessage: "mode {number}", description: "Station operating mode we have no name for" },
          { number: mode.other },
        );
  }
  switch (mode) {
    case "readout":
      return intl.formatMessage({ defaultMessage: "readout", description: "Station operating mode" });
    case "clear":
      return intl.formatMessage({ defaultMessage: "clear", description: "Station operating mode" });
    case "check":
      return intl.formatMessage({ defaultMessage: "check", description: "Station operating mode" });
    case "start":
    case "start_with_time":
      return intl.formatMessage({ defaultMessage: "start", description: "Station operating mode" });
    case "finish":
    case "finish_with_time":
      return intl.formatMessage({ defaultMessage: "finish", description: "Station operating mode" });
    case "control":
    case "d_control":
      return intl.formatMessage({ defaultMessage: "control", description: "Station operating mode" });
    case "printout":
      return intl.formatMessage({ defaultMessage: "printout", description: "Station operating mode" });
  }
}
