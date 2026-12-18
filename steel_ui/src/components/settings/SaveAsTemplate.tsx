import { BookmarkPlusIcon, Trash2Icon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useOrgs } from "@/api/orgs";
import { type Preset, useDeleteTemplate, usePresets, useSaveTemplate } from "@/api/presets";
import { Boundary } from "@/components/Boundary";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/** What a template is made of, off the competition on screen: nobody in it, no day. */
export type Blueprint = Pick<Preset, "plugin_id" | "schema_id" | "config" | "stages" | "print_template">;

/**
 * **This competition as a template of an organisation**: its settings and its stages, what each
 * answers for itself and how many days apart they are, and its slip — never an entry, a course or a
 * date. Its members then find it among the templates when they create a competition; saving under a
 * name there already is corrects that one (`presets::save_for_org`).
 */
export function SaveAsTemplate({ blueprint, disabled }: { blueprint: () => Blueprint; disabled?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={() => setOpen(true)}>
        <BookmarkPlusIcon />
        <FormattedMessage defaultMessage="Save as a template…" description="Button on a competition's settings: keeps them for making others from" />
      </Button>
      {open ? (
        <Dialog open onOpenChange={setOpen}>
          <DialogContent className="sm:max-w-lg">
            <DialogHeader>
              <DialogTitle>
                <FormattedMessage defaultMessage="Save as a template" description="Title of the dialog keeping a competition's settings as a template" />
              </DialogTitle>
              <DialogDescription>
                <FormattedMessage
                  defaultMessage="The settings, the stages and the slip are kept, without dates, entries and courses. The organisation's members can create competitions from it."
                  description="Explains what saving a competition as a template keeps"
                />
              </DialogDescription>
            </DialogHeader>
            <Boundary>
              <TemplateForm blueprint={blueprint} close={() => setOpen(false)} />
            </Boundary>
          </DialogContent>
        </Dialog>
      ) : null}
    </>
  );
}

function TemplateForm({ blueprint, close }: { blueprint: () => Blueprint; close: () => void }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const { data: orgs } = useOrgs();
  const mine = orgs.filter((org) => org.role !== "member");
  const presets = usePresets();
  const save = useSaveTemplate();
  const remove = useDeleteTemplate();
  const [org, setOrg] = useState(mine[0]?.id ?? "");
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const kept = (presets.data ?? []).filter((p) => p.org === org);
  const replaces = kept.find((p) => p.name.trim().toLowerCase() === name.trim().toLowerCase());

  if (mine.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="A template belongs to an organisation, and is made by its staff. You are on the staff of none."
          description="Shown instead of the save-as-template form to somebody with no organisation to keep it in"
        />
      </p>
    );
  }
  const submit = async () => {
    await save.mutateAsync({ ...blueprint(), name: name.trim(), description: description.trim(), org });
    close();
  };
  const drop = async (preset: Preset) => {
    const yes = await confirm({
      title: intl.formatMessage({ defaultMessage: "Delete the template {name}?", description: "Confirms deleting an organisation's template" }, { name: preset.name }),
      description: intl.formatMessage({
        defaultMessage: "Competitions made from it stay as they are.",
        description: "Under the question about deleting an organisation's template",
      }),
      confirmLabel: intl.formatMessage({ defaultMessage: "Delete the template", description: "Button deleting an organisation's template" }),
      destructive: true,
    });
    if (yes) await remove.mutateAsync(preset.id);
  };
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        void submit().catch(() => {});
      }}
    >
      {mine.length > 1 ? (
        <div className="grid gap-2">
          <Label htmlFor="template-org">
            <FormattedMessage defaultMessage="Organisation" description="Label of whose template it is" />
          </Label>
          <select id="template-org" className="h-9 rounded-md border bg-card px-2 text-sm" value={org} onChange={(e) => setOrg(e.currentTarget.value)}>
            {mine.map((o) => (
              <option key={o.id} value={o.id}>
                {o.name}
              </option>
            ))}
          </select>
        </div>
      ) : null}
      <div className="grid gap-2">
        <Label htmlFor="template-name">
          <FormattedMessage defaultMessage="Name of the template" description="Label of a template's name" />
        </Label>
        <Input id="template-name" value={name} required autoFocus onChange={(e) => setName(e.currentTarget.value)} />
        {replaces ? (
          <p className="text-sm text-amber-700 dark:text-amber-400">
            <FormattedMessage defaultMessage="There is one by this name: it will be replaced." description="Under a template's name, when the organisation has one called so" />
          </p>
        ) : null}
      </div>
      <div className="grid gap-2">
        <Label htmlFor="template-description">
          <FormattedMessage defaultMessage="What it is for" description="Label of a template's description" />
        </Label>
        <Input id="template-description" value={description} onChange={(e) => setDescription(e.currentTarget.value)} />
      </div>
      {kept.length > 0 ? (
        <div className="grid gap-1">
          <p className="text-xs font-medium text-muted-foreground">
            <FormattedMessage defaultMessage="Its templates so far" description="Heading over an organisation's existing templates" />
          </p>
          {kept.map((preset) => (
            <div key={preset.id} className="flex items-center gap-2 text-sm">
              <button type="button" className="min-w-0 flex-1 cursor-pointer truncate text-left underline decoration-dotted underline-offset-4" onClick={() => { setName(preset.name); setDescription(preset.description); }}>
                {preset.name}
              </button>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                className="size-7"
                aria-label={intl.formatMessage({ defaultMessage: "Delete the template {name}", description: "Button deleting one of an organisation's templates" }, { name: preset.name })}
                onClick={() => void drop(preset)}
              >
                <Trash2Icon />
              </Button>
            </div>
          ))}
        </div>
      ) : null}
      <RequestError error={save.error ?? remove.error} />
      <DialogFooter>
        <Button type="button" variant="ghost" onClick={close}>
          <FormattedMessage defaultMessage="Cancel" description="Leaves the save-as-template dialog" />
        </Button>
        <Button type="submit" disabled={!name.trim() || !org} loading={save.isPending}>
          <FormattedMessage defaultMessage="Save" description="Saves a competition's settings as a template" />
        </Button>
      </DialogFooter>
    </form>
  );
}
