import { CreditCardIcon } from "lucide-react";
import { useEffect, useId, useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";
import { useSnackbar } from "notistack";

import {
  answeredStranger,
  type NewStarter,
  type StartEntry,
  type StrangerAtStart,
  useAnswerStranger,
  useStrangerAtStart,
} from "@/api/startTicks";
import { ValuePicker } from "@/components/DataGrid/ValuePicker";
import { clockText, rememberedLead } from "@/formats/multiday/startClock";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { enterable } from "@/formats/multiday/stageClasses";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

/**
 * A card at the start that no entry holds (`api/startTicks`) — the start's half of what the
 * finish asks in `AssignReads`.
 *
 * Two answers, and either ticks the runner off, because they are standing at the box: **an
 * entered runner** holding a stick that is not the one on their entry, whose card becomes this
 * one — or **somebody new**, entered here with it. "Not now" writes nothing; the card held
 * again asks again. Mounted on every screen of the event, like the early-arrival question,
 * because the reader at the start does not wait for the Start check page to be open.
 */
export function CardAtStartDialog({ eventId }: { eventId: string }) {
  const stranger = useStrangerAtStart(eventId);
  // Keyed, so the next card starts from a clean form rather than this one's.
  return stranger ? <Decide key={stranger.card} stranger={stranger} /> : null;
}

function Decide({ stranger }: { stranger: StrangerAtStart }) {
  const intl = useIntl();
  const { enqueueSnackbar } = useSnackbar();
  const { entries, answer } = useAnswerStranger(stranger.eventId);
  const [people, setPeople] = useState<StartEntry[] | null>(null);
  const [classes, setClasses] = useState<{ id: string; name?: string }[]>([]);
  const [starts, setStarts] = useState<{ at: Map<string, number>; dealtWith: Set<string>; now: number } | null>(null);
  const [runner, setRunner] = useState<string | null>(null);
  const [draft, setDraft] = useState<NewStarter | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { last: useId(), first: useId(), club: useId() };

  useEffect(() => {
    let cancelled = false;
    void entries(stranger.stageId)
      .then(({ people, classes, startsAt, dealtWith, now }) => {
        if (cancelled) return;
        setPeople(people);
        setClasses(classes);
        setStarts({ at: startsAt, dealtWith, now });
      })
      .catch((err: unknown) => !cancelled && setError(err));
    return () => {
      cancelled = true;
    };
  }, [entries, stranger.stageId]);

  const className = useMemo(() => new Map(classes.map((c) => [c.id, c.name ?? ""])), [classes]);
  // Vacant places are not people: a late entry takes one on the Maps page, not here. Those
  // the start has not dealt with come first, nearest their start first — the runner with a
  // stray card is nearly always the one being called — and then everybody else.
  const options = useMemo(() => {
    const away = (p: StartEntry) => {
      const at = starts?.at.get(p.id);
      if (starts?.dealtWith.has(p.id)) return Number.POSITIVE_INFINITY;
      return at === undefined ? Number.MAX_SAFE_INTEGER : Math.abs(at - (starts?.now ?? 0));
    };
    return (people ?? [])
      .filter((p) => p.vacant !== true)
      .sort((a, b) => away(a) - away(b))
      .map((p) => {
        const at = starts?.at.get(p.id);
        return {
          value: p.id,
          label: p.name || [p.last_name, p.first_name].filter(Boolean).join(" ") || p.id,
          // When they start, their class and the card on their entry — the one they were
          // meant to hold.
          hint: [at === undefined ? "" : clockText(at).slice(0, 5), className.get(p.category_id ?? ""), p.si_card]
            .filter(Boolean)
            .join(" · "),
        };
      });
  }, [people, className, starts]);

  /**
   * **Who is being called right now** and has not been ticked: the stick is nearly always one
   * of theirs, so they are one press away, above the search. The minute the box is calling —
   * the lead ahead of the clock, as the start screen counts it.
   */
  const called = useMemo(() => {
    if (!starts || !people) return { minute: null as number | null, due: [] as StartEntry[] };
    const minute = Math.floor((starts.now + rememberedLead() * 60) / 60);
    const due = people.filter((p) => {
      const at = starts.at.get(p.id);
      return at !== undefined && Math.floor(at / 60) === minute && !starts.dealtWith.has(p.id) && p.vacant !== true;
    });
    return { minute, due };
  }, [people, starts]);

  const ready = draft ? Boolean(draft.category_id && (draft.last_name.trim() || draft.first_name.trim())) : Boolean(runner);

  const notNow = () => {
    if (!busy) answeredStranger(stranger);
  };
  const confirm = async () => {
    if (!ready) return;
    setBusy(true);
    setError(null);
    try {
      const name = await answer(
        stranger,
        draft
          ? {
              entry: {
                last_name: draft.last_name.trim(),
                first_name: draft.first_name.trim(),
                club: draft.club.trim(),
                category_id: draft.category_id,
              },
            }
          : { competitorId: runner ?? "" },
      );
      enqueueSnackbar(
        intl.formatMessage(
          { defaultMessage: "Started: {name} ({card})", description: "Notice: a card at the start ticked its runner off" },
          { name, card: stranger.card },
        ),
        { variant: "success" },
      );
      answeredStranger(stranger);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && notNow()}>
      <DialogContent className="max-h-[85vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <CreditCardIcon className="size-5 text-amber-600" aria-hidden />
            <FormattedMessage
              defaultMessage="Whose card is {card}?"
              description="Title of the dialog about a card at the start that no entry holds"
              values={{ card: stranger.card }}
            />
          </DialogTitle>
          <DialogDescription>
            <FormattedMessage
              defaultMessage="No entry holds this card. Find the runner holding it — their card becomes this one — or enter them. Either way they are ticked off as started."
              description="Explanation in the dialog about an unknown card at the start"
            />
          </DialogDescription>
        </DialogHeader>

        {people === null && !error ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage defaultMessage="Loading…" description="Shown while the entries load in the unknown-card dialog" />
          </p>
        ) : draft ? (
          <div className="grid gap-3 rounded-md border border-dashed p-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-sm font-medium">
                <FormattedMessage defaultMessage="A runner who is not entered" description="Heading of the new-entry form at the start" />
              </span>
              <Button type="button" size="sm" variant="ghost" onClick={() => setDraft(null)}>
                <FormattedMessage defaultMessage="Back to the list" description="Leaves the new-entry form at the start" />
              </Button>
            </div>
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="grid gap-1.5">
                <Label htmlFor={ids.last}>
                  <FormattedMessage defaultMessage="Last name" description="Field of the new-entry form at the start" />
                </Label>
                <Input
                  id={ids.last}
                  autoFocus
                  value={draft.last_name}
                  onChange={(e) => setDraft({ ...draft, last_name: e.currentTarget.value })}
                />
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor={ids.first}>
                  <FormattedMessage defaultMessage="First name" description="Field of the new-entry form at the start" />
                </Label>
                <Input
                  id={ids.first}
                  value={draft.first_name}
                  onChange={(e) => setDraft({ ...draft, first_name: e.currentTarget.value })}
                />
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor={ids.club}>
                  <FormattedMessage defaultMessage="Club" description="Field of the new-entry form at the start" />
                </Label>
                <Input
                  id={ids.club}
                  value={draft.club}
                  onChange={(e) => setDraft({ ...draft, club: e.currentTarget.value })}
                />
              </div>
              <div className="grid gap-1.5">
                <Label>
                  <FormattedMessage defaultMessage="Category" description="Field of the new-entry form at the start" />
                </Label>
                <Select value={draft.category_id} onValueChange={(v) => setDraft({ ...draft, category_id: v })}>
                  <SelectTrigger className="w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {enterable(classes).map((c) => (
                      <SelectItem key={c.id} value={c.id}>
                        {c.name || c.id}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            </div>
            <p className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Entered with card {card}, and sent off at the next whole minute."
                description="What happens to a runner entered at the start"
                values={{ card: stranger.card }}
              />
            </p>
          </div>
        ) : (
          <div className="grid gap-2">
            {called.due.length > 0 && called.minute !== null ? (
              <div className="grid gap-1.5">
                <span className="text-xs text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="Called now, {time}"
                    description="Heading over the quick picks in the unknown-card dialog: the runners whose start minute is being called"
                    values={{ time: clockText(called.minute * 60).slice(0, 5) }}
                  />
                </span>
                <div className="flex flex-wrap gap-1.5">
                  {called.due.map((p) => (
                    <Button
                      key={p.id}
                      type="button"
                      size="sm"
                      variant={runner === p.id ? "default" : "outline"}
                      onClick={() => setRunner(p.id)}
                      className="h-auto py-1"
                    >
                      <span className="font-medium">
                        {p.name || [p.last_name, p.first_name].filter(Boolean).join(" ") || p.id}
                      </span>
                      <span className="text-xs opacity-70">{className.get(p.category_id ?? "")}</span>
                    </Button>
                  ))}
                </div>
              </div>
            ) : null}
            <ValuePicker
              value={runner}
              options={options}
              placeholder={intl.formatMessage({
                defaultMessage: "Choose a runner…",
                description: "Placeholder of the runner picker in the unknown-card dialog",
              })}
              autoFocus
              onSelect={setRunner}
            />
            <div>
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={() =>
                  setDraft({ last_name: "", first_name: "", club: "", category_id: classes[0]?.id ?? "" })
                }
              >
                <FormattedMessage
                  defaultMessage="Nobody here — enter a new runner"
                  description="Button opening the new-entry form in the unknown-card dialog"
                />
              </Button>
            </div>
          </div>
        )}

        {error ? <RequestError error={error} /> : null}

        <DialogFooter className="gap-2 sm:justify-between">
          <Button variant="outline" disabled={busy} onClick={notNow}>
            <FormattedMessage defaultMessage="Not now" description="Button closing the unknown-card dialog without writing" />
          </Button>
          <Button disabled={busy || !ready} loading={busy} onClick={() => void confirm()}>
            {draft ? (
              <FormattedMessage defaultMessage="Enter and start" description="Button entering a new runner at the start" />
            ) : (
              <FormattedMessage
                defaultMessage="Start with this card"
                description="Button giving an unknown card to an entered runner and ticking them off"
              />
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
