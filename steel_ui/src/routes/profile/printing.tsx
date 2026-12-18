import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { useMyPrinting, usePrintingLevels, useSaveMyPrinting } from "@/api/printing";
import { Boundary } from "@/components/Boundary";
import { LevelSlipsEditor } from "@/components/LevelSlipsEditor";
import { PrinterListEditor } from "@/components/PrinterListEditor";
import { RequestError } from "@/components/RequestError";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import type { PrintingSettings } from "@/print/printerProfileMatch";

export const Route = createFileRoute("/profile/printing")({
  head: () => ({ meta: [{ title: "Printing · steel" }] }),
  component: PrintingPage,
});

/**
 * A user's printing: which organisation they print for — whose printers and slips then apply
 * wherever they print — and their own printers and slips, which come after the organisation's
 * and before the server's (`steel_event::printing`, `docs/PRINTING.md`).
 */
function PrintingPage() {
  const mine = useMyPrinting();
  const save = useSaveMyPrinting();
  // What is chosen here applies on this device at once, not at the next printer card.
  usePrintingLevels();
  const settings: PrintingSettings = mine.data ?? { printers: [], templates: {} };
  const saveWith = (patch: Partial<PrintingSettings>) => save.mutate({ ...settings, ...patch });

  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Printing" description="Heading of the profile's printing page" />
        </h2>
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Slips print with the competition's own slip first, then the printers and slips of the organisation you act as, then your own, then the server's."
            description="The order printing settings apply in, on the profile's printing page"
          />
        </p>
      </div>
      {mine.isError ? <RequestError error={mine.error} /> : null}

      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="My printers" description="Card: the user's own registered printers" />
          </CardTitle>
        </CardHeader>
        <CardContent>
          <PrinterListEditor value={mine.data?.printers} saving={save.isPending} error={save.error} onSave={(printers) => saveWith({ printers })} />
        </CardContent>
      </Card>

      <div className="grid gap-2">
        <h3 className="text-lg font-semibold">
          <FormattedMessage defaultMessage="My slips" description="Heading: the user's own slip templates" />
        </h3>
        <Boundary>
          <LevelSlipsEditor
            templates={mine.data?.templates}
            saving={save.isPending}
            error={save.error}
            onSave={(templates) => saveWith({ templates })}
            below={
              <FormattedMessage
                defaultMessage="Your own slip for an event type prints where neither the competition nor your organisation has one; without it, the server's prints."
                description="Where a user's own slips sit among the levels"
              />
            }
          />
        </Boundary>
      </div>
    </section>
  );
}
