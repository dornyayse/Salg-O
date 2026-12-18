import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { ArrowLeftIcon, RotateCcwIcon, Trash2Icon } from "lucide-react";
import { FormattedDate, FormattedMessage, useIntl } from "react-intl";

import { useBin, usePurgeFromBin, useRestoreFromBin, type BinnedRace } from "@/api/events";
import { useConfirm } from "@/components/Confirm";
import { DelayedFallback } from "@/components/DelayedFallback";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * The bin: races deleted in the last ninety days, which their owners can restore — entries,
 * results and all — or delete for good sooner (`steel_event::bin`). Demos never come here.
 */
export const Route = createFileRoute("/events/bin")({
  component: BinPage,
});

function BinPage() {
  const intl = useIntl();
  usePageTitle([intl.formatMessage({ defaultMessage: "Bin", description: "Browser tab title of the deleted races" })]);
  const bin = useBin();
  return (
    <div className="page-width py-6">
      <div className="mx-auto grid max-w-3xl gap-4">
        <div>
          <Button asChild variant="ghost" size="sm" className="-ml-2">
            <Link to="/events">
              <ArrowLeftIcon className="size-4" aria-hidden />
              <FormattedMessage defaultMessage="Events" description="Events page heading" />
            </Link>
          </Button>
          <h1 className="mt-2 text-xl font-semibold">
            <FormattedMessage defaultMessage="Bin" description="Heading of the deleted races" />
          </h1>
          <p className="mt-1 text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Races deleted in the last 90 days. Their owners can restore them with everything they held; after 90 days they are deleted for good."
              description="What the bin is"
            />
          </p>
        </div>
        {bin.isPending ? (
          <DelayedFallback className="py-10" />
        ) : bin.isError ? (
          <RequestError error={bin.error} />
        ) : bin.data.length === 0 ? (
          <p className="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground">
            <FormattedMessage defaultMessage="The bin is empty." description="No deleted races" />
          </p>
        ) : (
          <ul className="grid gap-2">
            {bin.data.map((race) => (
              <BinnedRow key={race.id} race={race} />
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

function BinnedRow({ race }: { race: BinnedRace }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const navigate = useNavigate();
  const restore = useRestoreFromBin();
  const purge = usePurgeFromBin();
  const busy = restore.isPending || purge.isPending;

  const purgeNow = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        { defaultMessage: "Delete “{name}” for good?", description: "Title of deleting a race out of the bin" },
        { name: race.name },
      ),
      description: intl.formatMessage({
        defaultMessage: "Its entries, card reads, results and history are deleted and cannot be restored.",
        description: "Body of deleting a race out of the bin",
      }),
      confirmLabel: intl.formatMessage({ defaultMessage: "Delete for good", description: "Button deleting a race out of the bin" }),
      destructive: true,
    });
    if (ok) purge.mutate(race.id);
  };

  return (
    <li className="grid gap-2 rounded-lg border bg-card p-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="font-medium">{race.name}</div>
          <div className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Deleted {deleted}, kept until {until}"
              description="When a race in the bin was deleted, and when it goes for good"
              values={{
                deleted: <FormattedDate value={race.deleted_at} dateStyle="medium" />,
                until: <FormattedDate value={race.purge_at} dateStyle="medium" />,
              }}
            />
          </div>
        </div>
        <div className="flex gap-2">
          <Button
            size="sm"
            onClick={() =>
              restore.mutate(race.id, { onSuccess: () => navigate({ to: "/events/$eventId", params: { eventId: race.id } }) })
            }
            disabled={busy}
            loading={restore.isPending}
          >
            <RotateCcwIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Restore" description="Button taking a race out of the bin" />
          </Button>
          <Button size="sm" variant="ghost" onClick={purgeNow} disabled={busy}>
            <Trash2Icon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Delete for good" description="Button deleting a race out of the bin" />
          </Button>
        </div>
      </div>
      {restore.isError ? <RequestError error={restore.error} /> : null}
      {purge.isError ? <RequestError error={purge.error} /> : null}
    </li>
  );
}
