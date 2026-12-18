import { BluetoothSearchingIcon } from "lucide-react";
import { FormattedMessage } from "react-intl";

import { useConnectStation, useScanReaderBt } from "@/api/station";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";

/**
 * A SPORTident Reader BT found and connected **by this machine** over Bluetooth, held as its
 * station like a cable one — for the apps, whose webviews have no Web Bluetooth. A search
 * listens for eight seconds: the reader advertises for twenty after its Service/OFF card, or
 * after any card while nothing is connected to it.
 */
export function MachineReaderBt() {
  const scan = useScanReaderBt();
  const connect = useConnectStation();
  return (
    <div className="grid gap-2 border-t pt-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="Or a SPORTident Reader BT over Bluetooth: put the Service/OFF card (or any card) on it, then search."
            description="How to find a Reader BT from the app"
          />
        </span>
        <Button
          size="sm"
          variant="outline"
          className="ml-auto"
          disabled={scan.isPending}
          loading={scan.isPending}
          onClick={() => scan.mutate()}
        >
          <BluetoothSearchingIcon className="size-4" aria-hidden />
          <FormattedMessage defaultMessage="Search for a Reader BT" description="Button scanning for Reader BTs from the app" />
        </Button>
      </div>
      {scan.data && scan.data.length === 0 ? (
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="None found. Put the Service/OFF card on the reader and search again within twenty seconds."
            description="A Reader BT search found nothing"
          />
        </p>
      ) : null}
      {scan.data?.map((found) => (
        <div key={found.id} className="flex items-center gap-2">
          <span className="font-medium">{found.label}</span>
          <Button
            size="sm"
            className="ml-auto"
            disabled={connect.isPending}
            loading={connect.isPending}
            onClick={() => connect.mutate({ device: found.id })}
          >
            <FormattedMessage defaultMessage="Connect" description="Button opening the station" />
          </Button>
        </div>
      ))}
      {scan.isError ? <RequestError error={scan.error} /> : null}
      {connect.isError ? <RequestError error={connect.error} /> : null}
    </div>
  );
}
