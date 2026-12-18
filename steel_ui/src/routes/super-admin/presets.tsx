import { createFileRoute } from "@tanstack/react-router";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type EventSchemaOption, useEventSchemas } from "@/api/events";
import { EMPTY_PRESET, type Preset, presetBase, useDeletePreset, usePresets, useSavePreset } from "@/api/presets";
import { Boundary } from "@/components/Boundary";
import { useConfirm } from "@/components/Confirm";
import { isAsked } from "@/components/settings/form";
import { defaultText, SchemaField } from "@/components/settings/SchemaField";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { useFormatTranslators } from "@/formats/catalog";
import { usePrintTemplates } from "@/api/printTemplates";
import { SlipTemplateEditor } from "@/print/editor/SlipTemplateEditor";

export const Route = createFileRoute("/super-admin/presets")({
  head: () => ({ meta: [{ title: "Presets · steel" }] }),
  component: PresetsPage,
});

/**
 * The deployment's presets: named settings an organiser picks when creating an event
 * (`steel_event::presets`). Settings only — never the date, the draw seed or the rounds.
 */
function PresetsPage() {
  const presets = usePresets();
  const [adding, setAdding] = useState(false);
  return (
    <section className="grid gap-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 className="text-xl font-semibold">
            <FormattedMessage defaultMessage="Presets" description="Heading of the preset editor" />
          </h2>
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Named sets of competition settings. Picked when an event is created, or applied later on its settings page. They hold settings only — never dates or rounds."
              description="Explains presets on the super-admin page"
            />
          </p>
        </div>
        <Button size="sm" onClick={() => setAdding(true)} disabled={adding}>
          <FormattedMessage defaultMessage="New preset" description="Button adding a preset" />
        </Button>
      </div>
      <Boundary>
        {adding ? <PresetCard onDone={() => setAdding(false)} /> : null}
        {/* Not the empty one: it is only a name, and has nothing to edit. */}
        {(presets.data ?? []).filter((p) => p.id !== EMPTY_PRESET).map((preset) => (
          <PresetCard key={preset.id} preset={preset} />
        ))}
      </Boundary>
      {presets.isError ? <RequestError error={presets.error} /> : null}
    </section>
  );
}

const settable = (schema: EventSchemaOption | undefined) =>
  (schema?.config ?? []).filter((f) => !f.creation_only && !f.generated);

/** A preset id from its name: lowercase ASCII letters, digits and `_`. */
function idOf(name: string) {
  return (
    name
      .normalize("NFD")
      .replace(/[̀-ͯ]/g, "")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "_")
      .replace(/^_+|_+$/g, "") || "preset"
  );
}

function PresetCard({ preset, onDone }: { preset?: Preset; onDone?: () => void }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const t = useFormatTranslators();
  const schemas = useEventSchemas().data.filter((s) => s.offer !== "hidden");
  const save = useSavePreset();
  const remove = useDeletePreset();

  const [name, setName] = useState(preset?.name ?? "");
  const [description, setDescription] = useState(preset?.description ?? "");
  const [schemaKey, setSchemaKey] = useState(
    preset ? `${preset.plugin_id}:${preset.schema_id}` : `${schemas[0]?.plugin_id}:${schemas[0]?.id}`,
  );
  const schema = schemas.find((s) => `${s.plugin_id}:${s.id}` === schemaKey);
  const [values, setValues] = useState<Record<string, string>>(() => (schema ? presetBase(preset, schema) : {}));

  const onSave = async () => {
    if (!schema) return;
    const config = Object.fromEntries(settable(schema).map((f) => [f.key, values[f.key] ?? defaultText(f)]));
    await save.mutateAsync({
      id: preset?.id ?? idOf(name),
      name,
      description,
      plugin_id: schema.plugin_id,
      schema_id: schema.id,
      config,
    });
    onDone?.();
  };
  const onDelete = async () => {
    if (!preset) return;
    const ok = await confirm({
      title: intl.formatMessage(
        { defaultMessage: "Delete the preset {name}?", description: "Confirmation before deleting a preset" },
        { name: preset.name },
      ),
      description: intl.formatMessage({
        defaultMessage: "Events created from it keep their settings and still name it.",
        description: "What deleting a preset leaves behind",
      }),
      destructive: true,
    });
    if (ok) remove.mutate(preset.id);
  };

  return (
    <Card>
      <CardContent className="grid gap-4 pt-6">
        <div className="grid gap-4 sm:grid-cols-2">
          <div className="grid gap-2">
            <Label htmlFor={`preset-name-${preset?.id ?? "new"}`}>
              <FormattedMessage defaultMessage="Name" description="Label of a preset's name" />
            </Label>
            <Input id={`preset-name-${preset?.id ?? "new"}`} value={name} onChange={(e) => setName(e.currentTarget.value)} />
          </div>
          <div className="grid gap-2">
            <Label>
              <FormattedMessage defaultMessage="Format" description="Label of the event schema field" />
            </Label>
            <Select value={schemaKey} onValueChange={setSchemaKey} disabled={Boolean(preset)}>
              <SelectTrigger className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {schemas.map((s) => (
                  <SelectItem key={`${s.plugin_id}:${s.id}`} value={`${s.plugin_id}:${s.id}`} disabled={s.offer === "work_in_progress"}>
                    {t(s.plugin_id, s.name)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="grid gap-2 sm:col-span-2">
            <Label htmlFor={`preset-description-${preset?.id ?? "new"}`}>
              <FormattedMessage defaultMessage="Description" description="Label of a preset's description" />
            </Label>
            <Input
              id={`preset-description-${preset?.id ?? "new"}`}
              value={description}
              onChange={(e) => setDescription(e.currentTarget.value)}
            />
          </div>
        </div>
        {schema ? (
          <div className="grid gap-4 rounded-md border p-3 sm:grid-cols-2">
            {settable(schema)
              .filter((f) => isAsked(f, { schema, values }))
              .map((field) => (
                <SchemaField
                  key={field.key}
                  field={field}
                  value={values[field.key] ?? defaultText(field)}
                  onChange={(value) => setValues((v) => ({ ...v, [field.key]: value }))}
                  t={(message) => t(schema.plugin_id, message)}
                />
              ))}
          </div>
        ) : null}
        {preset ? <PresetSlip preset={preset} /> : null}
        <RequestError error={save.error ?? remove.error} />
        <div className="flex flex-wrap justify-end gap-2">
          {preset ? (
            <Button variant="outline" onClick={() => void onDelete()} disabled={remove.isPending} loading={remove.isPending}>
              <FormattedMessage defaultMessage="Delete" description="Button deleting a preset" />
            </Button>
          ) : (
            <Button variant="outline" onClick={onDone}>
              <FormattedMessage defaultMessage="Cancel" description="Dismisses a confirmation dialog without acting" />
            </Button>
          )}
          <Button onClick={() => void onSave().catch(() => undefined)} disabled={!name.trim() || save.isPending} loading={save.isPending}>
            <FormattedMessage defaultMessage="Save" description="Button saving the event settings" />
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}

/**
 * The slip a competition made from this preset starts with. A preset with none starts its
 * competitions on the format's own template (Print templates); saving one here gives it its
 * own, and "back to the format's" takes it away again.
 */
function PresetSlip({ preset }: { preset: Preset }) {
  const templates = usePrintTemplates();
  const save = useSavePreset();
  const [open, setOpen] = useState(false);
  const formats = templates.data.find((t) => t.schema_id === preset.schema_id);
  const stored = preset.print_template ?? formats ?? { html: "" };
  const put = (print_template: Preset["print_template"]) =>
    save.mutate({ ...preset, print_template });

  return (
    <div className="grid gap-3 rounded-md border p-3">
      <div className="flex flex-wrap items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="text-sm font-medium">
            <FormattedMessage defaultMessage="Print template" description="Heading of a preset's slip section" />
          </p>
          <p className="text-xs text-muted-foreground">
            {preset.print_template ? (
              <FormattedMessage
                defaultMessage="Its own slip: competitions made from this preset start with it."
                description="A preset with a slip of its own"
              />
            ) : (
              <FormattedMessage
                defaultMessage="The format's slip, from Print templates."
                description="A preset with no slip of its own"
              />
            )}
          </p>
        </div>
        <Button size="sm" variant="outline" onClick={() => setOpen((was) => !was)}>
          {open ? (
            <FormattedMessage defaultMessage="Close" description="Button collapsing a print template editor" />
          ) : (
            <FormattedMessage defaultMessage="Edit" description="Button opening a print template editor" />
          )}
        </Button>
      </div>
      {open ? (
        <SlipTemplateEditor
          stored={stored}
          saving={save.isPending}
          error={save.error}
          onSave={(slip) => put(slip)}
          actions={
            preset.print_template ? (
              <Button size="sm" variant="ghost" className="text-destructive" onClick={() => put(null)}>
                <FormattedMessage
                  defaultMessage="Back to the format's slip"
                  description="Takes a preset's own slip away, back to the format's template"
                />
              </Button>
            ) : null
          }
        />
      ) : null}
    </div>
  );
}
