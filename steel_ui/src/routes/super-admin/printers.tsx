import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { usePrinterProfiles, useSavePrinterProfiles } from "@/api/printerProfiles";
import { PrinterListEditor } from "@/components/PrinterListEditor";
import { Card, CardContent } from "@/components/ui/card";

export const Route = createFileRoute("/super-admin/printers")({
  head: () => ({ meta: [{ title: "Printers · steel" }] }),
  component: PrintersPage,
});

/**
 * The deployment's printer list (`steel_event::printer_profiles`): which encoding a thermal
 * printer gets by default, matched by its name. A device's own choice still wins.
 */
function PrintersPage() {
  const profiles = usePrinterProfiles();
  const save = useSavePrinterProfiles();
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Printers" description="Heading of the printer list page" />
        </h2>
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="What a slip printer needs, for every race on this server: by a part of its name (letters and digits, case aside — PT-210 matches PT210L_318B) or by its Bluetooth address. An organisation's and a user's own printer lists come first; a device that chose otherwise in its printer settings keeps its choice."
            description="Explains the deployment's printer list on the super-admin page"
          />
        </p>
      </div>
      <Card>
        <CardContent className="pt-6">
          <PrinterListEditor value={profiles.data} saving={save.isPending} error={save.error ?? profiles.error} onSave={(list) => save.mutate(list)} />
        </CardContent>
      </Card>
    </section>
  );
}
