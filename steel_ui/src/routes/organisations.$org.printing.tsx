import { createFileRoute, Link } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { canManageMembers, useOrgProfile } from "@/api/orgs";
import { useOrgPrinting, useSaveOrgPrinting } from "@/api/printing";
import { Boundary } from "@/components/Boundary";
import { LevelSlipsEditor } from "@/components/LevelSlipsEditor";
import { PrinterListEditor } from "@/components/PrinterListEditor";
import { RequestError } from "@/components/RequestError";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import type { PrintingSettings } from "@/print/printerProfileMatch";

export const Route = createFileRoute("/organisations/$org/printing")({
  component: OrgPrintingPage,
});

/**
 * The organisation's printers and slips (`steel_event::printing`): they apply wherever a member
 * prints who has chosen this organisation in their profile, after a competition's own slip and
 * before the member's own and the server's. Members see them; administrators change them.
 */
function OrgPrintingPage() {
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle).data;
  const settings = useOrgPrinting(profile.id);
  const save = useSaveOrgPrinting(profile.id);
  const readOnly = !profile.role || !canManageMembers(profile.role);
  const current: PrintingSettings = settings.data ?? { printers: [], templates: {} };
  const saveWith = (patch: Partial<PrintingSettings>) => save.mutate({ ...current, ...patch });

  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Printers & slips" description="Heading of an organisation's printing page" />
        </h2>
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="These apply wherever a member prints who has chosen this organisation under {profile}: after a competition's own slip, before the member's own and the server's."
            description="Where an organisation's printing settings apply"
            values={{
              profile: (
                <Link to="/profile/printing" className="underline underline-offset-4">
                  <FormattedMessage defaultMessage="Profile → Printing" description="Link to the profile's printing page" />
                </Link>
              ),
            }}
          />
        </p>
      </div>
      {settings.isError ? <RequestError error={settings.error} /> : null}

      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="Printers" description="Card: an organisation's registered printers" />
          </CardTitle>
        </CardHeader>
        <CardContent>
          <PrinterListEditor
            value={settings.data?.printers}
            readOnly={readOnly}
            saving={save.isPending}
            error={save.error}
            onSave={(printers) => saveWith({ printers })}
          />
        </CardContent>
      </Card>

      <div className="grid gap-2">
        <h3 className="text-lg font-semibold">
          <FormattedMessage defaultMessage="Slips" description="Heading: an organisation's slip templates" />
        </h3>
        <Boundary>
          <LevelSlipsEditor
            templates={settings.data?.templates}
            readOnly={readOnly}
            saving={save.isPending}
            error={save.error}
            onSave={(templates) => saveWith({ templates })}
            below={
              <FormattedMessage
                defaultMessage="The organisation's slip for an event type prints where the competition has none of its own; without it, the member's own slip, then the server's."
                description="Where an organisation's slips sit among the levels"
              />
            }
          />
        </Boundary>
      </div>
    </section>
  );
}
