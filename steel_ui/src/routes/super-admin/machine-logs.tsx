import { createFileRoute } from "@tanstack/react-router";
import { DownloadIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type MachineLogSummary, useMachineLogDay, useMachineLogs } from "@/api/machineLogs";
import { Boundary } from "@/components/Boundary";
import { Button } from "@/components/ui/button";

export const Route = createFileRoute("/super-admin/machine-logs")({
  head: () => ({ meta: [{ title: "Machine logs · steel" }] }),
  component: MachineLogsPage,
});

/**
 * The logs the desktop apps and phones sent (`steel_event::machine_logs`): one row per machine,
 * its days, and a day's log to read or download. Kept thirty days.
 */
function MachineLogsPage() {
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Machine logs" description="Heading of the administrators' machine logs page" />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="What the desktop apps and phones sent of their own logs, every few minutes while signed in. Credentials are masked; kept for 30 days."
            description="Subheading of the administrators' machine logs page"
          />
        </p>
      </div>
      <Boundary>
        <MachineList />
      </Boundary>
    </section>
  );
}

function MachineList() {
  const { data: machines } = useMachineLogs();
  const [open, setOpen] = useState<{ machine: MachineLogSummary; day: string } | null>(null);
  const intl = useIntl();
  if (machines.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage defaultMessage="No machine has sent its log yet." description="Machine logs page: empty" />
      </p>
    );
  }
  return (
    <div className="grid gap-4">
      <ul className="divide-y rounded-lg border">
        {machines.map((m) => (
          <li key={m.instance_id} className="grid gap-2 px-4 py-3">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <span className="font-medium">{m.instance_name || m.instance_id}</span>
              <span className="text-xs text-muted-foreground">
                {m.platform} · {m.version} ·{" "}
                {intl.formatDate(new Date(m.last_upload), { dateStyle: "medium", timeStyle: "short" })}
              </span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {Object.entries(m.days)
                .sort(([a], [b]) => b.localeCompare(a))
                .map(([day, bytes]) => (
                  <Button
                    key={day}
                    size="sm"
                    variant={open?.machine.instance_id === m.instance_id && open.day === day ? "default" : "outline"}
                    className="h-7 px-2 text-xs tabular-nums"
                    onClick={() => setOpen({ machine: m, day })}
                  >
                    {day} · {Math.max(1, Math.round(bytes / 1024))} KB
                  </Button>
                ))}
            </div>
          </li>
        ))}
      </ul>
      {open ? <DayLog machine={open.machine} day={open.day} /> : null}
    </div>
  );
}

function DayLog({ machine, day }: { machine: MachineLogSummary; day: string }) {
  const log = useMachineLogDay(machine.instance_id, day);
  const download = () => {
    const url = URL.createObjectURL(new Blob([log.data ?? ""], { type: "text/plain" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = `${machine.instance_name || machine.instance_id}-${day}.log`;
    a.click();
    URL.revokeObjectURL(url);
  };
  return (
    <div className="grid gap-2">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-sm font-semibold">
          {machine.instance_name || machine.instance_id} · {day}
        </h3>
        <Button size="sm" variant="outline" disabled={!log.data} onClick={download}>
          <DownloadIcon aria-hidden />
          <FormattedMessage defaultMessage="Download" description="Machine logs page: download one day's log" />
        </Button>
      </div>
      <pre className="max-h-[70vh] overflow-auto rounded-lg border bg-muted/30 p-3 font-mono text-xs whitespace-pre-wrap">
        {log.isPending ? "…" : log.isError ? String(log.error) : log.data}
      </pre>
    </div>
  );
}
