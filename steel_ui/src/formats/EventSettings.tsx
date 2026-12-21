import { Link } from "@tanstack/react-router";
import { MoreHorizontalIcon, Settings2Icon } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  canAdminister,
  type ConfigField,
  useCheckEventSettings,
  useEvent,
  useEventSchemas,
  useSaveEventSettings,
  useSetEventDemo,
  useSetEventOrganisers,
  useSetEventPassword,
  useSetEventVisibility,
} from "@/api/events";
import { useEventPlugins } from "@/api/plugins";
import { answerText, baseValue, EMPTY_PRESET, presetName, presetsFor, usePresets } from "@/api/presets";
import { useConfirm } from "@/components/Confirm";
import { changedHighlight, SaveBar } from "@/components/DraftSave";
import { LevelPicker } from "@/components/LevelPicker";
import { PresetCards } from "@/components/PresetCards";
import { RequestError } from "@/components/RequestError";
import { ASKED_ABOVE, byHand, isAsked, isChanged, settingsOf, type SettingsForm, stepsOf, withRules } from "@/components/settings/form";
import { RaceSummary } from "@/components/settings/RaceSummary";
import { dayOn, RoundsEditor } from "@/components/settings/RoundsEditor";
import { type Blueprint, SaveAsTemplate } from "@/components/settings/SaveAsTemplate";
import { defaultText, SchemaField } from "@/components/settings/SchemaField";
import { CHANGED, READ, SAID, UNSAVED } from "@/components/settings/SettingSentences";
import { SettingSteps } from "@/components/settings/SettingSteps";
import { SettingTable } from "@/components/settings/SettingTable";
import { ViewSwitch } from "@/components/settings/ViewSwitch";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/menu";
import { useLeaveGuard } from "@/components/useLeaveGuard";
import { eventParams } from "@/lib/eventLinks";
import { type Asked, expected, follow, spread } from "@/lib/rulebooks";
import { orderedStages, stageDate } from "@/lib/stageOrder";
import { cn } from "@/lib/utils";

import { useCollection } from "./common";
import { useFormatHost } from "./context";
import { EventFacts, type Identity, type Shown } from "./EventFacts";
import { correctionsOf } from "./multiday/correctionFields";
import { SetToNowButton } from "./multiday/setToNow";
import { type RoundDoc, roundAnswers, roundPatch } from "./roundAnswers";
import { StagePanel } from "./StagePanel";

/** A stage on this page: what is saved, with what was changed and is not. */
interface Round {
  id: string;
  name: string;
  date: string;
  zero_time: string;
  own: Record<string, string>;
}

/** What was changed of a saved stage. Only that: what somebody else changes meanwhile stays theirs. */
type RoundDraft = Partial<Omit<Round, "id">>;

const WORDS = ["name", "date", "zero_time"] as const;

/**
 * **The race's settings, read as what it is**: the sentences the create page shows
 * (`RaceSummary`), then who puts it on and who sees it. What is not the template's is marked
 * where it is said and named at the top; every question there is opens under it.
 *
 * Edited as one draft, stages included: nothing applies until "Save". Saving asks the server first
 * what the change would do to what the event already holds (`Format::setting_consequences`) and
 * lists that for confirmation. No answer deletes anything: changing back shows it again.
 */
export function EventSettings() {
  const intl = useIntl();
  const { api, event, t, can } = useFormatHost();
  const { data: summary } = useEvent(event.id);
  const schemas = useEventSchemas();
  const confirm = useConfirm();
  const check = useCheckEventSettings();
  const save = useSaveEventSettings();
  const setOrganisers = useSetEventOrganisers();
  const setDemo = useSetEventDemo();
  const setVisibility = useSetEventVisibility();
  const setPassword = useSetEventPassword();
  const presets = usePresets();

  const binding = summary.schema;
  const schema = schemas.data.find((s) => s.plugin_id === binding?.plugin_id && s.id === binding?.schema_id);
  const stored = useMemo(() => {
    const config = (binding?.config ?? {}) as Record<string, unknown>;
    const out: Record<string, string> = {};
    for (const field of (schema?.config ?? []).filter((f) => !f.creation_only)) {
      const value = config[field.key];
      out[field.key] = value === null || value === undefined ? defaultText(field) : answerText(value);
    }
    return out;
  }, [binding, schema]);
  const raceDate = typeof summary.schema?.config?.start_date === "string" ? summary.schema.config.start_date : undefined;

  const [draft, setDraft] = useState<Record<string, string>>({});
  /** A new base chosen and not yet saved. */
  const [draftPreset, setDraftPreset] = useState<string | null>(null);
  const values = { ...stored, ...draft };

  // **The stages**, in the same draft: what each answers for itself and when it is.
  const plugins = useEventPlugins(event.id);
  const perStage = (schema?.config ?? []).filter((f) => f.per_stage);
  const declared = plugins.data?.find((p) => p.id === schema?.plugin_id)?.manifest.round_settings ?? perStage;
  const docs = orderedStages(useCollection<RoundDoc>("stages").items);
  const [roundDraft, setRoundDraft] = useState<Record<string, RoundDraft>>({});
  const [added, setAdded] = useState<Round[]>([]);
  const [removed, setRemoved] = useState<string[]>([]);
  const savedRound = (doc: RoundDoc): Round => ({
    id: String(doc.id),
    name: doc.name ?? "",
    date: stageDate(doc, raceDate) ?? "",
    zero_time: doc.zero_time ?? "",
    // No limit, stored as 0, where the race has none either: the same as saying nothing.
    own: Object.fromEntries(Object.entries(roundAnswers(doc, declared)).filter(([key, value]) => key !== "time_limit_minutes" || Number(value) || Number(stored[key]))),
  });
  const saved = docs.map(savedRound);
  // In their saved order: a day being changed does not move the line from under the hand.
  const rounds: Round[] = [
    ...saved
      .filter((round) => !removed.includes(round.id))
      .map((round) => {
        const changes = roundDraft[round.id];
        const own = Object.fromEntries(Object.entries({ ...round.own, ...changes?.own }).filter(([, value]) => value !== ""));
        return { ...round, ...changes, own };
      }),
    ...added,
  ];
  const ownChanged = (key: string, roundId: string) => {
    const of = (all: Round[]) => all.find((round) => round.id === roundId)?.own[key] ?? "";
    return of(rounds) !== of(saved);
  };
  const roundPatches = () =>
    Object.fromEntries(
      rounds.flatMap((round) => {
        const was = saved.find((one) => one.id === round.id);
        if (!was) return [];
        const keys = new Set([...Object.keys(was.own), ...Object.keys(round.own)]);
        const own = Object.fromEntries([...keys].filter((key) => ownChanged(key, round.id)).map((key) => [key, round.own[key] ?? ""]));
        const patch = { ...roundPatch(own, declared), ...Object.fromEntries(WORDS.filter((key) => round[key] !== was[key]).map((key) => [key, round[key].trim()])) };
        return Object.keys(patch).length > 0 ? [[round.id, patch] as const] : [];
      }),
    );
  const roundsDirty = added.length > 0 || removed.length > 0 || Object.keys(roundPatches()).length > 0;

  // The settings opened for changing: as steps, as a table, one stage's, or not at all.
  const [view, setView] = useState<"closed" | "steps" | "table" | "stage">("closed");
  const [step, setStep] = useState("");
  const [stageOpen, setStageOpen] = useState("");
  const [choosing, setChoosing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<unknown>(null);
  const changed = (field: ConfigField) => field.key in draft && draft[field.key] !== stored[field.key];
  const savedPreset = summary.preset?.id ?? EMPTY_PRESET;
  const presetId = draftPreset ?? savedPreset;
  const presetChanged = presetId !== savedPreset;
  const configDirty = presetChanged || (schema?.config ?? []).some((f) => !f.creation_only && changed(f));

  // **What the competition is**, in the same draft; each goes to its own route on save.
  const [identity, setIdentity] = useState<Partial<Identity>>({});
  const savedVisibility: Shown = summary.visibility === "public" && summary.password_protected ? "protected" : summary.visibility;
  const savedPasswords = summary.public_passwords ?? [];
  const savedOrganisers = summary.organisers ?? [];
  const now: Identity = { visibility: savedVisibility, demo: summary.demo, passwords: savedPasswords, organisers: savedOrganisers, ...identity };
  const { visibility, demo, organisers } = now;
  const cleaned = [...new Set(now.passwords.map((p) => p.trim()).filter(Boolean))];
  const passwordChanged = visibility === "protected" && cleaned.join("\n") !== savedPasswords.join("\n");
  const visibilityChanged = visibility !== savedVisibility || passwordChanged;
  const demoChanged = demo !== summary.demo;
  const organisersChanged = organisers.join(",") !== savedOrganisers.join(",");

  const dirty = configDirty || roundsDirty || visibilityChanged || demoChanged || organisersChanged;
  useLeaveGuard(dirty);
  const offered = presetsFor(presets.data, schema);
  const base = offered.find((p) => p.id === presetId);

  if (!binding || !schema) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="This event has no settings to change."
          description="Settings page of an event whose format declares none"
        />
      </p>
    );
  }

  const discard = () => {
    setDraft({});
    setRoundDraft({});
    setAdded([]);
    setRemoved([]);
    setDraftPreset(null);
    setIdentity({});
  };

  const onSave = async () => {
    setSaving(true);
    setFailed(null);
    await saveDraft().catch((error: unknown) => setFailed(error));
    setSaving(false);
  };
  const saveDraft = async () => {
    const patches = roundPatches();
    const consequences = configDirty || roundsDirty
      ? (await check.mutateAsync({ id: event.id, config: values, rounds: { ...patches, ...Object.fromEntries(removed.map((id) => [id, null])) } })).consequences
      : [];
    // Everything worth confirming, in one dialog: what the settings would change, and what
    // publishing or the demo mark mean — the words those switches have always been asked with.
    const items = consequences.map((c) =>
      // Their values may be the format's own words (a grid, a column), translated as well.
      t(c.message, Object.fromEntries(Object.entries(c.values ?? {}).map(([k, v]) => [k, typeof v === "string" ? t(v) : v]))),
    );
    if (visibilityChanged) {
      items.push(
        visibility === "protected"
          ? intl.formatMessage({
              defaultMessage:
                "Anybody with the password, or the link that holds it, will be able to read its results. People with a role on the event are never asked for it.",
              description: "Body of the make-event-password-protected confirmation",
            })
          : visibility === "public"
          ? demo
            ? intl.formatMessage({
                defaultMessage:
                  "This is a demo event: its competitors are invented. It will be listed in the public race directory, marked as a demo, and any signed-in user will be able to read its results.",
                description: "Body of the make-event-public confirmation for a demo event",
              })
            : intl.formatMessage({
                defaultMessage: "Any signed-in user will be able to read this event and its results.",
                description: "Body of the make-event-public confirmation",
              })
          : intl.formatMessage({
              defaultMessage: "Only people with a role on this event will be able to read it.",
              description: "Body of the make-event-private confirmation",
            }),
      );
    }
    if (demoChanged) {
      items.push(
        demo
          ? intl.formatMessage({
              defaultMessage:
                "It is marked as a demo everywhere, including on its public pages. Everybody with a role on it can invent entries and card reads, and it can be deleted straight from the events list. Its entries and results stay as they are.",
              description: "Body of the confirmation turning a race into a demo event",
            })
          : intl.formatMessage({
              defaultMessage:
                "The demo mark goes. Anything invented while it was a demo — entries, card reads, results — stays and becomes part of the real race, so remove it first if it should not be there.",
              description: "Body of the confirmation turning a demo event into a real race",
            }),
      );
    }
    if (items.length > 0) {
      const ok = await confirm({
        title: intl.formatMessage({
          defaultMessage: "Save these changes?",
          description: "Title of the confirmation before saving competition settings that need one",
        }),
        description:
          removed.length > 0
            ? intl.formatMessage({
                defaultMessage: "A stage that is removed does not come back by changing the settings. Saving will:",
                description: "Confirmation before saving event settings while a stage is being removed, above the list of consequences",
              })
            : intl.formatMessage({
                defaultMessage: "Nothing is deleted, and changing it back restores it. Saving will:",
                description: "Confirmation before saving event settings, above the list of consequences",
              }),
        items,
        confirmLabel: intl.formatMessage({
          defaultMessage: "Save anyway",
          description: "Confirms saving event settings despite their consequences",
        }),
        destructive: consequences.length > 0 || (demoChanged && !demo),
      });
      if (!ok) return;
    }
    if (configDirty) {
      await save.mutateAsync({
        id: event.id,
        config: values,
        confirmed: consequences.length > 0,
        presetId: presetChanged ? presetId : undefined,
        rounds: patches,
      });
    }
    if (roundsDirty) {
      await api.operation(t("Stage settings changed"), async () => {
        for (const doc of docs) {
          const patch = patches[String(doc.id)];
          if (!patch) continue;
          // The whole stage, changed: an update replaces the document. Its date with it, for a
          // stage stored with a day number.
          const { id: _id, day: _day, ...rest } = doc;
          await api.update("stages", String(doc.id), { ...rest, date: stageDate(doc, raceDate), ...patch });
        }
        for (const round of added) {
          await api.create("stages", { counts: true, ...roundPatch(round.own, declared), name: round.name.trim(), date: round.date, zero_time: round.zero_time });
        }
        for (const id of removed) await api.remove("stages", id);
      });
    }
    if (organisersChanged) await setOrganisers.mutateAsync({ id: event.id, organisers });
    if (demoChanged) await setDemo.mutateAsync({ id: event.id, demo });
    if (visibilityChanged) {
      const stored = visibility === "protected" ? "public" : visibility;
      if (stored !== summary.visibility) await setVisibility.mutateAsync({ id: event.id, visibility: stored });
      if (visibility === "protected") {
        if (cleaned.length === 0) throw new Error("a password is needed");
        if (passwordChanged || !summary.password_protected)
          await setPassword.mutateAsync({ id: event.id, passwords: cleaned });
      } else if (summary.password_protected) {
        await setPassword.mutateAsync({ id: event.id, passwords: [] });
      }
    }
    discard();
    setChoosing(false);
  };

  /** What a template made of this competition holds: what is saved, so nothing half-decided. */
  const blueprint = (): Blueprint => {
    const days = docs.map((r) => stageDate(r, raceDate) ?? "");
    const first = [...days].filter(Boolean).sort()[0];
    return {
      plugin_id: schema.plugin_id,
      schema_id: schema.id,
      config: (summary.schema?.config ?? {}) as Record<string, unknown>,
      print_template: summary.print_template ?? base?.print_template ?? null,
      stages: docs.map((r, i) => ({
        name: r.name ?? "",
        day: first && days[i] ? Math.max(0, Math.round((Date.parse(days[i]) - Date.parse(first)) / 86_400_000)) : 0,
        zero_time: r.zero_time ?? "",
        settings: Object.fromEntries(
          declared.map((f) => [f.key, r[f.key]] as const).filter(([key, value]) => key !== "restart_time" && value !== null && value !== undefined && value !== ""),
        ),
      })),
    };
  };

  /** The questions asked on the card of `f`'s answer `option` (`on_card`). */
  const onCard = (f: ConfigField, option: string) =>
    schema.config.filter(
      (x) => x.on_card && x.shown_when?.[0] === f.key && String(x.shown_when[1]) === option,
    );
  const cardFooter = (f: ConfigField) => (option: string) => {
    const inner = onCard(f, option);
    if (inner.length === 0) return null;
    const title = t(f.options.find((o) => o.value === option)?.label ?? option);
    return (
      <CardSettings
        title={title}
        unsaved={inner.some(changed)}
        readOnly={!can.manage}
        fields={inner.map((x) => (
          <div
            key={x.key}
            className={cn(
              "-mx-2 rounded-md p-2",
              changedHighlight(changed(x)),
            )}
          >
            <SchemaField
              field={x}
              value={values[x.key] ?? ""}
              onChange={(value) => setDraft((d) => ({ ...d, [x.key]: value }))}
              t={t}
              saved={stored[x.key] ?? ""}
            />
          </div>
        ))}
      />
    );
  };

  const template = (f: ConfigField) => (base ? baseValue(base, f) : defaultText(f));
  /** A change, with what follows from it (`follow`), kept as what it changed and no more. */
  const change = (next: (now: Asked<Round>) => Asked<Round>) => {
    const was = { values, rounds };
    const after = follow(schema, was, next(was), template);
    setDraft((d) => ({ ...d, ...Object.fromEntries(Object.entries(after.values).filter(([key, value]) => value !== values[key])) }));
    setAdded(after.rounds.filter((round) => !saved.some((one) => one.id === round.id)));
    setRemoved(saved.filter((one) => !after.rounds.some((round) => round.id === one.id)).map((one) => one.id));
    setRoundDraft((d) => {
      const out = { ...d };
      for (const round of after.rounds) {
        const before = rounds.find((one) => one.id === round.id);
        if (!before || !saved.some((one) => one.id === round.id)) continue;
        const own = [...new Set([...Object.keys(before.own), ...Object.keys(round.own)])].filter((key) => (before.own[key] ?? "") !== (round.own[key] ?? ""));
        out[round.id] = {
          ...out[round.id],
          ...Object.fromEntries(WORDS.filter((key) => round[key] !== before[key]).map((key) => [key, round[key]])),
          own: { ...out[round.id]?.own, ...Object.fromEntries(own.map((key) => [key, round.own[key] ?? ""])) },
        };
      }
      return out;
    });
  };
  const setRound = (id: string, patch: RoundDraft) =>
    change((was) => ({ ...was, rounds: was.rounds.map((round) => (round.id === id ? { ...round, ...patch } : round)) }));
  const addRound = (name: string) =>
    change((was) => {
      const last = was.rounds.at(-1);
      const taken = was.rounds.map((round) => Number(/^new-(\d+)$/.exec(round.id)?.[1] ?? 0));
      const date = last?.date ? dayOn(last.date, 1) : (raceDate ?? "");
      return { ...was, rounds: [...was.rounds, { id: `new-${Math.max(0, ...taken) + 1}`, name, date, zero_time: last?.zero_time || "10:00", own: {} }] };
    });
  const removeRound = (id: string) => {
    if (stageOpen === id && view === "stage") setView("closed");
    change((was) => ({ ...was, rounds: was.rounds.filter((round) => round.id !== id) }));
  };
  /** An answer for one stage: the competition's where all of them come to agree, else each its own. */
  const setAnswer = (id: string, key: string, value: string) => {
    const field = schema.config.find((f) => f.key === key);
    if (!field) return;
    change((was) => spread(was, key, was.rounds.map((round) => (round.id === id ? value : round.own[key] || was.values[key] || "")), template(field)));
  };

  const form: SettingsForm = {
    schema,
    t,
    values,
    set: (key, value) => change((was) => ({ ...was, values: key === schema.rule_sets?.key ? withRules(schema, was.values, value, template) : { ...was.values, [key]: value } })),
    base: expected({ schema, values, rounds }, base),
    rounds: rounds.map((round) => ({ ...round, name: round.name || round.date || "—" })),
    setOwn: (roundId, key, value) => {
      const round = rounds.find((one) => one.id === roundId);
      if (round) setRound(roundId, { own: { ...round.own, [key]: value ?? "" } });
    },
    unsaved: (key, roundId) => (roundId === undefined ? key in draft && draft[key] !== stored[key] : ownChanged(key, roundId)),
    disabled: !can.manage || save.isPending,
  };
  const steps = stepsOf(form, true);

  /** A stage's own answer that the race has none of: whether it counts, where its starts come from. */
  const alone = declared.filter((f) => !f.per_stage && f.options.some((o) => o.phrase));
  const aloneBase = (f: ConfigField, at: number) => {
    const own = base?.stages?.[at]?.settings?.[f.key];
    return own === undefined || own === null ? defaultText(f) : answerText(own);
  };
  // **What is not as the template has it**, by name. How many stages there are is the race's own to
  // say, but for a championship, which has as many as it has.
  const differing = [
    ...(base?.championship && base.stages && base.stages.length !== rounds.length ? [t("Stages")] : []),
    ...settingsOf(schema).filter((f) => isAsked(f, form) && isChanged(f, form)).map((f) => t(f.label)),
    ...rounds.flatMap((round, i) => alone.filter((f) => (round.own[f.key] ?? defaultText(f)) !== aloneBase(f, i)).map((f) => `${round.name} – ${t(f.label)}`)),
  ];

  // **A new base**: every setting that was as the old one had it follows to the new one's; one
  // changed from it stays. Saved, and confirmed, like any other change. The stages stay.
  const choosePreset = (id: string) => {
    const next = offered.find((p) => p.id === id);
    if (!next) return;
    const follows = settingsOf(schema).filter((f) => !f.generated && !ASKED_ABOVE.has(f.key) && !byHand(f, form));
    const after = expected({ schema, values: { ...values, ...Object.fromEntries(follows.map((f) => [f.key, baseValue(next, f)])) }, rounds }, next);
    setDraft((d) => ({ ...d, ...Object.fromEntries(follows.map((f) => [f.key, after(f)])) }));
    setDraftPreset(id);
  };

  const openAt = (id: string, stage?: string) => {
    if (stage) setStageOpen(stage);
    else setStep(id);
    setView(stage ? "stage" : view === "table" ? "table" : "steps");
    // After a stage's menu has closed and given the focus back, which would scroll there instead.
    setTimeout(() => document.getElementById("settings-customise")?.scrollIntoView({ block: "start", behavior: "smooth" }), 150);
  };
  const editing = rounds.find((round) => round.id === stageOpen);
  const level = schema.config.find((f) => f.key === "level")?.options.find((o) => o.value === values.level);
  const also = [
    values.world_ranking === "true" ? intl.formatMessage({ defaultMessage: "world ranking event", description: "After a race's level, at the head of its settings: what it is as well" }) : "",
    values.county_championship === "true" ? intl.formatMessage({ defaultMessage: "county championship", description: "After a race's level, at the head of its settings: what it is as well" }) : "",
  ];
  const still = Boolean(form.disabled);
  const docOf = (id: string) => docs.find((doc) => String(doc.id) === id);

  return (
    <>
      <Card>
        <CardContent className="grid min-w-0 gap-4">
          {/* What it is run as, and what of it is its own. */}
          <div className="grid gap-1">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
              <h2 className="text-lg font-semibold">{[[level ? t(level.label) : "", ...also].filter(Boolean).join(", "), presetName(intl, base ?? { id: presetId, name: summary.preset?.name ?? presetId })].filter(Boolean).join(" · ")}</h2>
              {can.manage ? (
                <Button type="button" variant="outline" size="sm" aria-expanded={choosing} onClick={() => setChoosing(!choosing)}>
                  {choosing ? (
                    <FormattedMessage defaultMessage="Close" description="Closes the settings opened while creating a competition, keeping what was changed" />
                  ) : (
                    <FormattedMessage defaultMessage="Change" description="Beside a race's level and template on its settings page: opens the choice of them" />
                  )}
                </Button>
              ) : null}
            </div>
            <p className="text-sm text-muted-foreground">
              {differing.length > 0 ? (
                <FormattedMessage
                  defaultMessage="Differs from the template in {count, plural, one {one thing} other {# things}}: {names}."
                  description="Competition settings: how many answers were changed from the template's, and which"
                  values={{ count: differing.length, names: <span className="font-medium text-amber-700 dark:text-amber-400">{differing.join(", ")}</span> }}
                />
              ) : (
                <FormattedMessage defaultMessage="Everything is as the template has it." description="Settings table with only differences shown, and none" />
              )}
            </p>
          </div>
          {choosing ? (
            <fieldset disabled={form.disabled} className="grid min-w-0 gap-4 rounded-lg border p-3 sm:p-4">
              <LevelPicker form={form} id="settings-level-label" />
              <div className="grid min-w-0 gap-2">
                <span id="settings-preset-label" className="text-sm font-medium">
                  <FormattedMessage defaultMessage="Preset" description="Label of the preset picker in the create-event form" />
                </span>
                <PresetCards presets={offered} schema={schema} level={values.level} value={presetId} onChange={choosePreset} labelledBy="settings-preset-label" disabled={form.disabled} />
                <p className="text-xs text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="Another template moves every setting still on this one's answer. What you changed yourself and the stages stay."
                    description="Explains the preset picker on the settings page"
                  />
                </p>
              </div>
            </fieldset>
          ) : null}

          <RaceSummary
            form={form}
            rounds={rounds}
            preset={base}
            dayOf={(round) => round.date}
            onDay={(id, date) => setRound(id, { date })}
            onTime={(id, zero_time) => setRound(id, { zero_time })}
            onDistance={(id, distance) => setAnswer(id, "distance", distance)}
            unsaved={(round, key) => {
              const was = saved.find((one) => one.id === round.id);
              return !was || (key === "distance" ? ownChanged(key, round.id) : round[key] !== was[key]);
            }}
            onAdd={can.manage && !still ? addRound : undefined}
            onMore={openAt}
            customising={view !== "closed"}
            more={(round) => {
              const at = rounds.indexOf(round);
              const corrections = correctionsOf(docOf(round.id));
              return (
                <>
                  {alone.map((f) => {
                    const value = round.own[f.key] ?? defaultText(f);
                    // As its template has it, a final say, it goes without saying.
                    if (value === aloneBase(f, at)) return null;
                    const option = f.options.find((o) => o.value === value);
                    const word = cn(still ? READ : cn(SAID, "cursor-pointer"), CHANGED, ownChanged(f.key, round.id) && UNSAVED);
                    return (
                      <span key={f.key}>
                        {", "}
                        <button type="button" disabled={still} className={word} onClick={() => openAt("", round.id)}>
                          {option?.phrase ? t(option.phrase) : `${t(f.label)}: ${t(option?.label ?? value)}`}
                        </button>
                      </span>
                    );
                  })}
                  {corrections > 0 ? (
                    <>
                      {", "}
                      <Link to="/events/$eventId/stage/$stageId/$itemId/settings" params={{ ...eventParams(event), stageId: "stages", itemId: round.id }} className={SAID}>
                        {t("{count} corrections on the day", { count: corrections })}
                      </Link>
                    </>
                  ) : null}
                </>
              );
            }}
            after={(round) =>
              can.manage ? (
                <span className="flex shrink-0 items-center gap-1">
                  {summary.demo && !still && docOf(round.id) ? <SetToNowButton stage={docOf(round.id)!} disabled={dirty} /> : null}
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button type="button" variant="ghost" size="icon" className="size-8" aria-label={`${round.name}: ${t("Settings")}`}>
                        <MoreHorizontalIcon aria-hidden />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuItem disabled={still} onSelect={() => openAt("", round.id)}>
                        {t("What is different in this stage")}
                      </DropdownMenuItem>
                      {docOf(round.id) ? (
                        <DropdownMenuItem asChild>
                          <Link to="/events/$eventId/stage/$stageId/$itemId/settings" params={{ ...eventParams(event), stageId: "stages", itemId: round.id }}>
                            {t("Corrections on the day")}
                          </Link>
                        </DropdownMenuItem>
                      ) : null}
                      <DropdownMenuItem destructive disabled={still || rounds.length === 1} onSelect={() => removeRound(round.id)}>
                        {t("Remove this stage")}
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </span>
              ) : null
            }
          />

          {view === "closed" ? null : (
            <section className="grid min-w-0 gap-3 border-t pt-4 sm:rounded-lg sm:border sm:p-4" aria-labelledby="settings-customise">
              <div className="flex flex-wrap items-center gap-2">
                <h3 id="settings-customise" className="mr-auto scroll-mt-28 text-sm font-semibold lg:scroll-mt-4">
                  {view === "stage" && editing ? (
                    <FormattedMessage defaultMessage="Customise: {stage}" description="Heading over one stage's own settings" values={{ stage: editing.name }} />
                  ) : (
                    <FormattedMessage defaultMessage="Customise" description="Opens the settings of the competition being created, step by step" />
                  )}
                </h3>
                <ViewSwitch view={view === "stage" ? undefined : view} onChange={setView} />
                <Button type="button" variant="ghost" size="sm" onClick={() => setView("closed")}>
                  <FormattedMessage defaultMessage="Close" description="Closes the settings opened while creating a competition, keeping what was changed" />
                </Button>
              </div>
              {view === "steps" ? (
                <SettingSteps
                  form={form}
                  steps={steps}
                  step={step}
                  onStep={setStep}
                  cardFooter={cardFooter}
                  rounds={
                    <RoundsEditor
                      form={form}
                      rounds={rounds}
                      onAnswer={setAnswer}
                      dayOf={(round) => round.date}
                      onDay={(id, date) => setRound(id, { date })}
                      onSet={setRound}
                      onAdd={addRound}
                      onRemove={removeRound}
                      disabled={still}
                    />
                  }
                />
              ) : view === "table" ? (
                <SettingTable form={form} steps={steps} />
              ) : editing ? (
                <StagePanel form={form} fields={declared} round={editing} onName={(name) => setRound(editing.id, { name })} />
              ) : null}
            </section>
          )}

          <EventFacts
            summary={summary}
            now={now}
            savedPasswords={savedPasswords}
            changed={{ visibility: visibilityChanged, demo: demoChanged, organisers: organisersChanged }}
            onChange={(patch) => setIdentity((d) => ({ ...d, ...patch }))}
            canManage={can.manage && !save.isPending}
            owner={canAdminister(summary.role) && !save.isPending}
          />
          {can.manage ? (
            <div className="border-t pt-4">
              <SaveAsTemplate blueprint={blueprint} disabled={dirty} />
            </div>
          ) : null}

          {failed ? <RequestError error={failed} /> : null}
        </CardContent>
      </Card>
      {can.manage ? <SaveBar dirty={dirty} saving={check.isPending || saving} onSave={() => void onSave()} onDiscard={discard} /> : null}
    </>
  );
}

/**
 * **One answer's own settings**, on its card: a button opening them in a dialog, and a mark
 * while any of them is changed and not saved. The dialog edits the page's draft, so the page's
 * Save saves them with everything else; closing it keeps what was typed.
 */
function CardSettings({
  title,
  unsaved,
  readOnly,
  fields,
}: {
  title: string;
  unsaved: boolean;
  readOnly: boolean;
  fields: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button type="button" variant="outline" size="sm" onClick={() => setOpen(true)}>
        <Settings2Icon />
        <FormattedMessage defaultMessage="Settings" description="Button on a settings card opening that choice's own settings" />
      </Button>
      {unsaved ? (
        <span className="text-xs text-amber-700 dark:text-amber-400">
          <FormattedMessage defaultMessage="Unsaved" description="On a settings card whose own settings are changed and not saved" />
        </span>
      ) : null}
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>
              <FormattedMessage
                defaultMessage="Saved with the other settings, by the Save button on the page."
                description="Under the title of a settings card's own settings dialog"
              />
            </DialogDescription>
          </DialogHeader>
          <fieldset disabled={readOnly} className="grid gap-2">
            {fields}
          </fieldset>
          <DialogFooter>
            <Button type="button" onClick={() => setOpen(false)}>
              <FormattedMessage defaultMessage="Done" description="Closes a settings card's own settings dialog, keeping what was typed" />
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
