import { createFileRoute } from "@tanstack/react-router";
import { Trash2Icon, UploadIcon } from "lucide-react";
import { useCallback, useMemo, useRef, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";
import { useSnackbar } from "notistack";

import { REGISTRY_SOURCES, registryFileKind, useImportRegistry, useRegistrySources, useResetRegistry } from "@/api/registry";
import { useConfirm } from "@/components/Confirm";
import { DataGrid } from "@/components/DataGrid/DataGrid";
import { validateGridSearch } from "@/components/DataGrid/urlState";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useTimeFormat } from "@/lib/timeFormat";

export const Route = createFileRoute("/super-admin/registry")({
  validateSearch: validateGridSearch,
  head: () => ({ meta: [{ title: "Competitor register · steel" }] }),
  component: RegistryPage,
});

/**
 * The deployment's register of competitors, from the federations' databases.
 *
 * Kept by source, and an import **replaces that source whole** — the file is the federation
 * saying who is in it now. Every person carries steel's own id beside the source's, which is
 * shown but not trusted to be unique; see `steel_event::registry`.
 */
function RegistryPage() {
  const intl = useIntl();
  const confirm = useConfirm();
  const { enqueueSnackbar } = useSnackbar();
  const { dateTime } = useTimeFormat();
  const sources = useRegistrySources();
  const importing = useImportRegistry();
  const resetting = useResetRegistry();
  const [source, setSource] = useState<string>(REGISTRY_SOURCES[0]);
  const file = useRef<HTMLInputElement>(null);

  const held = sources.data?.find((s) => s.source === source);

  const chosen = async (picked: File | undefined) => {
    if (!picked) return;
    const kind = registryFileKind(picked.name);
    const yes = await confirm({
      title: intl.formatMessage(
        { defaultMessage: "Update {source}?", description: "Confirm title before importing a source's competitor list" },
        { source },
      ),
      description: intl.formatMessage(
        {
          id: "registry.import-confirm",
          defaultMessage:
            "{source}'s {kind, select, oe_csv {OE archive (CSV)} other {IOF XML list}} ({count} people) is replaced by {file}: whoever it no longer lists is removed unless the other file lists them, the rest are updated and newcomers added. Somebody in both files is one person with both ids. Other sources are not touched.",
          description: "Confirm text before importing a source's competitor list",
        },
        { source, kind, count: held?.files?.[kind]?.count ?? 0, file: picked.name },
      ),
      confirmLabel: intl.formatMessage({ defaultMessage: "Import", description: "Button importing a competitor list" }),
      destructive: true,
    });
    if (!yes) return;
    const meta = await importing.mutateAsync({ source, file: picked }).catch(() => null);
    if (meta) {
      enqueueSnackbar(
        intl.formatMessage(
          { defaultMessage: "{source}: {count} competitors imported", description: "Notice after a competitor list import" },
          { source: meta.source, count: meta.count },
        ),
        { variant: "success" },
      );
    }
  };

  const reset = async () => {
    const yes = await confirm({
      title: intl.formatMessage(
        { defaultMessage: "Empty {source}?", description: "Confirm title before resetting a register source" },
        { source },
      ),
      description: intl.formatMessage(
        {
          id: "registry.reset-confirm",
          defaultMessage:
            "All {count} people from {source} are removed, from both of its files, and it reads as never imported. Entries already filled from it keep what they were given. After importing again, open each event's \"Fill from the register\" to re-link entries whose register id the register no longer has.",
          description: "Confirm text before resetting a register source",
        },
        { source, count: held?.count ?? 0 },
      ),
      confirmLabel: intl.formatMessage({ defaultMessage: "Empty", description: "Button emptying a register source" }),
      destructive: true,
    });
    if (!yes) return;
    const done = await resetting.mutateAsync(source).then(() => true).catch(() => false);
    if (done) {
      enqueueSnackbar(
        intl.formatMessage({ defaultMessage: "{source} emptied", description: "Notice after resetting a register source" }, { source }),
        { variant: "success" },
      );
    }
  };

  // The columns are the server's, named in English; the page says them in the reader's.
  const labels = useMemo<Record<string, string>>(
    () => ({
      Name: intl.formatMessage({ defaultMessage: "Name", description: "Register column" }),
      Club: intl.formatMessage({ defaultMessage: "Club", description: "Register column" }),
      "Date of birth": intl.formatMessage({ defaultMessage: "Date of birth", description: "Register column" }),
      "SI card": intl.formatMessage({ defaultMessage: "SI card", description: "Register column" }),
      "Source ID": intl.formatMessage({ defaultMessage: "Source ID", description: "Register column: the federation's own id" }),
      "MTFSZ ID": intl.formatMessage({ defaultMessage: "MTFSZ ID", description: "Register column: MTFSZ's competitor code, like 7870417AB" }),
      "HOF ID": intl.formatMessage({ defaultMessage: "HOF ID", description: "Register column: MTFSZ's database number" }),
      "Steel ID": intl.formatMessage({ defaultMessage: "Salg-O ID", description: "Register column: steel's own id" }),
      Sex: intl.formatMessage({ defaultMessage: "Sex", description: "Register column" }),
      Nationality: intl.formatMessage({ defaultMessage: "Nationality", description: "Register column" }),
      "IOF ID": intl.formatMessage({ defaultMessage: "IOF ID", description: "Register column" }),
      "Club (short)": intl.formatMessage({ defaultMessage: "Club (short)", description: "Register column" }),
      "Club code": intl.formatMessage({
        id: "registry.column.club-code",
        defaultMessage: "Club code",
        description: "Register column",
      }),
      "Birth year": intl.formatMessage({ defaultMessage: "Birth year", description: "Register column" }),
      "Club ID": intl.formatMessage({ defaultMessage: "Club ID", description: "Register column: the federation's club number" }),
      "Club country": intl.formatMessage({ defaultMessage: "Club country", description: "Register column" }),
      "Club town": intl.formatMessage({ defaultMessage: "Club town", description: "Register column" }),
      "Club region": intl.formatMessage({ defaultMessage: "Club region", description: "Register column" }),
      Class: intl.formatMessage({ defaultMessage: "Class", description: "Register column: the person's default class in OE" }),
      "Class (long)": intl.formatMessage({ defaultMessage: "Class (long)", description: "Register column: the default class's long name" }),
      "Class ID": intl.formatMessage({ defaultMessage: "Class ID", description: "Register column: the default class's number in OE" }),
      "Ranking place": intl.formatMessage({ defaultMessage: "Ranking place", description: "Register column" }),
      "Ranking points": intl.formatMessage({ defaultMessage: "Ranking points", description: "Register column" }),
      Source: intl.formatMessage({ defaultMessage: "Source", description: "Register column: which database" }),
    }),
    [intl],
  );
  const translate = useCallback((message: string) => labels[message] ?? message, [labels]);

  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Competitor register" description="Heading of the competitor register page" />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="People from the federations' databases, kept by source. Importing a source replaces everything it held: an IOF XML competitor list, or OE's competitor archive (CSV)."
            description="Subheading of the competitor register page"
          />
        </p>
      </div>

      <div className="flex flex-wrap items-center gap-2 rounded-md border bg-card px-3 py-2.5 text-sm">
        <Select value={source} onValueChange={setSource}>
          <SelectTrigger size="sm" className="w-32">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {REGISTRY_SOURCES.map((s) => (
              <SelectItem key={s} value={s}>
                {s}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <span className="text-muted-foreground">
          {held ? (
            <>
              <FormattedMessage
                defaultMessage="{count} people, imported {when}"
                description="What one source of the register holds"
                values={{ count: held.count, when: dateTime(new Date(held.imported_at)) }}
              />
              {Object.entries(held.files ?? {}).map(([kind, file]) => (
                <span key={kind} className="ml-2">
                  ·{" "}
                  <FormattedMessage
                    id="registry.file-imported"
                    defaultMessage="{kind, select, oe_csv {OE archive} other {IOF XML}}: {count}, {when}"
                    description="One kind of file's last import into a register source"
                    values={{ kind, count: file.count, when: dateTime(new Date(file.imported_at)) }}
                  />
                </span>
              ))}
            </>
          ) : (
            <FormattedMessage defaultMessage="Nothing imported yet" description="A register source with no import" />
          )}
        </span>
        <input
          ref={file}
          type="file"
          accept=".xml,.csv,application/xml,text/xml,text/csv"
          className="hidden"
          onChange={(e) => {
            const picked = e.currentTarget.files?.[0];
            e.currentTarget.value = "";
            void chosen(picked);
          }}
        />
        <Button
          type="button"
          size="sm"
          variant="outline"
          className="ml-auto"
          disabled={!held || resetting.isPending || importing.isPending}
          onClick={() => void reset()}
        >
          <Trash2Icon className="size-4" aria-hidden />
          <FormattedMessage defaultMessage="Reset source" description="Button emptying a register source" />
        </Button>
        <Button
          type="button"
          size="sm"
          disabled={importing.isPending || resetting.isPending}
          onClick={() => file.current?.click()}
        >
          <UploadIcon className="size-4" aria-hidden />
          {importing.isPending ? (
            <FormattedMessage defaultMessage="Importing…" description="Button while a competitor list uploads" />
          ) : (
            <FormattedMessage defaultMessage="Import" description="Button importing a competitor list" />
          )}
        </Button>
      </div>
      {importing.error ? <RequestError error={importing.error} /> : null}
      {resetting.error ? <RequestError error={resetting.error} /> : null}

      <DataGrid
        source={{ kind: "registry", eventId: "" }}
        can={{ manage: false, record: false, administer: false }}
        translate={translate}
        defaultSort={{ field: "name", dir: "asc" }}
        selectable={false}
        canAdd={false}
        showRecent={false}
      />
    </section>
  );
}
