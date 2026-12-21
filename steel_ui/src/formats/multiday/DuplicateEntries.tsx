import { useState } from "react";

import { useAssignReadout } from "@/api/readouts";
import { useConfirm } from "@/components/Confirm";
import { Button } from "@/components/ui/button";

import { useCollection, useReadouts } from "../common";
import { useFormatHost } from "../context";

interface Entry {
  id: string;
  name?: string;
  last_name?: string;
  first_name?: string;
  birth_year?: string | number;
  person_id?: string;
  register_id?: string;
  si_card?: string;
  vacant?: boolean;
  stage_ids?: string[];
  ooc_stage_ids?: string[];
  round_classes?: Record<string, string>;
  [field: string]: unknown;
}

/** The documents that point at an entry, besides the card reads (`touched_by` on `competitors`). */
const POINTING = ["start_list", "start_checks", "stage_results", "control_credits", "finish_orders", "stage_decisions", "decision_reasons"] as const;

/** Who an entry is, for finding the same person twice: an id a source gave, else name and year. */
function personKey(e: Entry): string | null {
  if (e.person_id) return `person:${e.person_id}`;
  if (e.register_id) return `register:${e.register_id}`;
  const name = String(e.name || `${e.last_name ?? ""} ${e.first_name ?? ""}`).trim().toLowerCase().replace(/\s+/g, " ");
  return name ? `name:${name}|${e.birth_year ?? ""}` : null;
}

function rounds(e: Entry): string[] {
  return Array.isArray(e.stage_ids) ? e.stage_ids.filter(Boolean) : [];
}

/**
 * **The same person entered twice, once per round** — two entry lists imported, one per day,
 * or a day-two entry typed in at the desk for somebody already entered for day one. Each half
 * is "not in every round" and nobody has an overall. Found by an id a source gave, else by
 * name and birth year, and only where the two run no round in common: two entries in one
 * round are two people (or a mistake nobody should merge by pressing a button).
 *
 * Merging keeps the first entry with both entries' rounds, moves everything that points at
 * the second — its start minutes, start checks, results typed in, credited controls and card
 * reads — and removes it. One operation, so one undo.
 */
export function DuplicateEntries() {
  const { api, t, can, event } = useFormatHost();
  const competitors = useCollection<Entry>("competitors");
  const stages = useCollection<{ id: string }>("stages");
  const reads = useReadouts<{ id: string; competitor_id?: string; card_number?: string }>();
  const assign = useAssignReadout();
  const confirm = useConfirm();
  const pointing = {
    start_list: useCollection<Record<string, unknown> & { id: string }>("start_list"),
    start_checks: useCollection<Record<string, unknown> & { id: string }>("start_checks"),
    stage_results: useCollection<Record<string, unknown> & { id: string }>("stage_results"),
    control_credits: useCollection<Record<string, unknown> & { id: string }>("control_credits"),
    finish_orders: useCollection<Record<string, unknown> & { id: string }>("finish_orders"),
    stage_decisions: useCollection<Record<string, unknown> & { id: string }>("stage_decisions"),
    decision_reasons: useCollection<Record<string, unknown> & { id: string }>("decision_reasons"),
  };
  const [busy, setBusy] = useState(false);
  if (!can.manage || stages.items.length < 2) return null;

  const groups = new Map<string, Entry[]>();
  for (const e of competitors.items) {
    if (e.vacant) continue;
    const key = personKey(e);
    if (key) groups.set(key, [...(groups.get(key) ?? []), e]);
  }
  const pairs: [Entry, Entry][] = [];
  for (const group of groups.values()) {
    if (group.length !== 2) continue;
    const [a, b] = group;
    const ra = rounds(a);
    const rb = rounds(b);
    if (ra.length === 0 || rb.length === 0 || ra.some((r) => rb.includes(r))) continue;
    pairs.push([a, b]);
  }
  if (pairs.length === 0) return null;

  const merge = async ([keep, gone]: [Entry, Entry]) => {
    const cards = [keep.si_card, gone.si_card].map((c) => String(c ?? "").trim());
    const ok = await confirm({
      title: t("Merge {name}'s two entries?", { name: keep.name ?? "" }),
      description:
        cards[0] && cards[1] && cards[0] !== cards[1]
          ? t(
              "One entry, running both entries' rounds; the second entry's start times, results and card reads move to it. Their cards differ ({first} and {second}): the entry keeps {first}, and reads already made with {second} stay theirs. A run still to come with {second} needs the card changed at the start.",
              { first: cards[0], second: cards[1] },
            )
          : t("One entry, running both entries' rounds; the second entry's start times, results and card reads move to it."),
      confirmLabel: t("Merge"),
    });
    if (!ok) return;
    setBusy(true);
    try {
      await api.operation(t("Merged two entries of one person"), async () => {
        // The card reads first, while the second entry still exists for them to be found by.
        for (const read of reads) {
          const byName = read.competitor_id === gone.id;
          const byCard = !read.competitor_id && gone.si_card && String(read.card_number ?? "") === String(gone.si_card) && String(gone.si_card) !== String(keep.si_card ?? "");
          if (byName || byCard) {
            await assign.mutateAsync({ eventId: event.id, readoutId: read.id, competitorId: keep.id });
          }
        }
        for (const name of POINTING) {
          for (const doc of pointing[name].items) {
            if (doc.competitor_id === gone.id) await api.update(name, doc.id, { ...doc, competitor_id: keep.id });
          }
        }
        const all = stages.items.map((s) => s.id);
        const union = all.filter((id) => rounds(keep).includes(id) || rounds(gone).includes(id));
        // Entered in another class for their round: that round stays in it.
        const classes = { ...(gone.round_classes ?? {}), ...(keep.round_classes ?? {}) };
        if (gone.category_id && gone.category_id !== keep.category_id) {
          for (const id of rounds(gone)) if (!rounds(keep).includes(id)) classes[id] ??= String(gone.category_id);
        }
        await api.update("competitors", keep.id, {
          ...keep,
          stage_ids: union.length === all.length ? [] : union,
          si_card: keep.si_card || gone.si_card || "",
          ooc_stage_ids: [...new Set([...(keep.ooc_stage_ids ?? []), ...(gone.ooc_stage_ids ?? [])])],
          round_classes: classes,
        });
        await api.remove("competitors", gone.id);
      });
      await competitors.reload();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid gap-1.5 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
      <span>{t("Entered twice, once per round — one person, two entries, and no overall for either:")}</span>
      {pairs.map((pair) => (
        <div key={`${pair[0].id}-${pair[1].id}`} className="flex flex-wrap items-center gap-2">
          <span className="font-medium">{pair[0].name}</span>
          <Button type="button" size="sm" variant="outline" className="ml-auto h-7" disabled={busy} onClick={() => void merge(pair)}>
            {t("Merge")}
          </Button>
        </div>
      ))}
    </div>
  );
}
