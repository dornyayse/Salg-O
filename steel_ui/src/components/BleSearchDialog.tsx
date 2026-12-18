import { BluetoothSearchingIcon, PrinterIcon, RotateCwIcon } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { Label } from "@/components/ui/label";

/** Mirrors `tauri_plugin_bt_print::BleDevice`. */
export interface BleDevice {
  /** `ble:{id}`: what `print_bytes` takes. */
  address: string;
  /** Empty when the device advertises no name. */
  name: string;
  rssi?: number | null;
  /** It advertises a printer service or a printer's name. */
  printer: boolean;
  /** This app holds a connection to it now, which is why it is not advertising. */
  connected?: boolean;
}

/** `scan_ble_printers` on the app: a few seconds of searching, printers first. */
async function searchBle(): Promise<BleDevice[]> {
  const { invoke } = await import("@tauri-apps/api/core");
  return await invoke<BleDevice[]>("scan_ble_printers");
}

/**
 * Choosing a Bluetooth LE printer from **every** device nearby, through the app's own radio
 * (`can.findBluetoothLePrinters`): no pairing, and a printer that advertises neither a printer
 * service nor a printer's name can still be picked. Those that look like printers come first;
 * the rest are behind a switch, nameless ones by their address. `docs/PRINTING.md`.
 */
export function BleSearchDialog({
  open,
  onOpenChange,
  onChoose,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onChoose: (device: BleDevice) => void;
}) {
  const [everything, setEverything] = useState(false);
  const search = useQuery({
    queryKey: ["ble-search"],
    queryFn: searchBle,
    enabled: open,
    staleTime: 0,
    gcTime: 0,
    refetchOnWindowFocus: false,
    retry: false,
  });
  const devices = search.data ?? [];
  const shown = everything ? devices : devices.filter((d) => d.printer);
  const hidden = devices.length - shown.length;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage defaultMessage="Bluetooth LE printer" description="Heading of the BLE printer search dialog" />
          </DialogTitle>
          <DialogDescription>
            <FormattedMessage
              defaultMessage="Switch the printer on and keep it near. It needs no pairing, but a printer connected to another phone, computer or browser tab does not show up: disconnect it there, or switch it off and on."
              description="How to make a BLE printer appear in the search"
            />
          </DialogDescription>
        </DialogHeader>

        <div className="flex flex-wrap items-center gap-3">
          <Button size="sm" variant="outline" disabled={search.isFetching} onClick={() => void search.refetch()}>
            <RotateCwIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Search again" description="Button repeating the BLE printer search" />
          </Button>
          <div className="ml-auto flex items-center gap-2">
            <Switch id="ble-everything" checked={everything} onCheckedChange={setEverything} />
            <Label htmlFor="ble-everything" className="text-sm font-normal">
              <FormattedMessage defaultMessage="Every device" description="Switch in the BLE search: list devices that do not look like printers too" />
            </Label>
          </div>
        </div>

        {search.isFetching ? (
          <p className="flex items-center gap-2 text-sm text-muted-foreground">
            <BluetoothSearchingIcon className="size-4 animate-pulse" aria-hidden />
            <FormattedMessage defaultMessage="Searching for a few seconds…" description="While the BLE printer search runs" />
          </p>
        ) : null}
        {search.isError ? <RequestError error={search.error} /> : null}

        {!search.isFetching && search.isSuccess && shown.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {hidden > 0 ? (
              <FormattedMessage
                id="bleSearch.nothingLikeAPrinter"
                defaultMessage="Nothing that looks like a printer — {count, plural, one {# other device} other {# other devices}} behind 'Every device'."
                description="BLE search found devices, none like a printer"
                values={{ count: hidden }}
              />
            ) : (
              <FormattedMessage defaultMessage="No Bluetooth LE device answered." description="BLE search found nothing at all" />
            )}
          </p>
        ) : null}

        <ul className="grid gap-1">
          {shown.map((device) => (
            <li key={device.address}>
              <button
                type="button"
                className="flex w-full items-center gap-3 rounded-md border px-3 py-2 text-left hover:bg-accent"
                onClick={() => onChoose(device)}
              >
                <PrinterIcon className={device.printer ? "size-4" : "size-4 text-muted-foreground/40"} aria-hidden />
                <span className="grid min-w-0 flex-1">
                  <span className="truncate font-medium">
                    {device.name || (
                      <span className="text-muted-foreground">
                        <FormattedMessage defaultMessage="(no name)" description="A BLE device advertising no name" />
                      </span>
                    )}
                  </span>
                  <span className="truncate font-mono text-xs text-muted-foreground">{device.address.replace(/^ble:/, "")}</span>
                </span>
                {device.connected ? (
                  <Badge>
                    <FormattedMessage defaultMessage="connected" description="Badge on a BLE printer this app is connected to" />
                  </Badge>
                ) : device.printer ? (
                  <Badge variant="secondary">
                    <FormattedMessage defaultMessage="printer" description="Badge on a BLE device that looks like a printer" />
                  </Badge>
                ) : null}
                {device.rssi != null ? (
                  <span className="text-xs tabular-nums text-muted-foreground" title="dBm">
                    {device.rssi}
                  </span>
                ) : null}
              </button>
            </li>
          ))}
        </ul>
      </DialogContent>
    </Dialog>
  );
}
