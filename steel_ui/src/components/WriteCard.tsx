import { AstroidIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useConfirm } from "@/components/Confirm";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { inThisWindowOnly, writeDemoPunches } from "@/lib/cardWriting";

/**
 * Putting a rehearsal run onto a real SI card.
 *
 * Invented readouts prove everything about a race except the two ends that actually break
 * at a venue: the card and the station. This writes a run onto a card, so touching it to
 * the station afterwards exercises the whole chain — the reader, the decode, the readout,
 * the results — with nothing invented anywhere in it.
 *
 * # Where this is, and is not
 *
 * **The desktop app's own window, on a demo event, and nowhere else.** Not on a phone at
 * the venue, not in a browser pointed at this machine, not on the cloud — even though all
 * of those are served the same bundle by the same machine. Two things enforce that and
 * they are independent: this component renders only inside Tauri, and the write itself is
 * an IPC command with no HTTP route behind it, so there is nothing for anything else to
 * call. See `write_demo_punches` in steel_app.
 *
 * A demo event because that is where the repository already puts invented data, and
 * because the reason to hold a card against a station and rehearse is that the race has
 * not happened yet.
 */
export function WriteCardSection({ demo }: { demo: boolean }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const [controls, setControls] = useState("31, 32, 33, 34");
  const [start, setStart] = useState("10:00");
  const [minutes, setMinutes] = useState("2");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  // Rendered nowhere but the app's own window. A browser on this machine's address is a
  // different surface with no business writing to somebody's card, and it has no way to
  // do it either — this is the half of that which is visible.
  if (!inThisWindowOnly() || !demo) return null;

  const write = async () => {
    const codes = controls
      .split(/[,\s]+/)
      .map((code) => Number.parseInt(code, 10))
      .filter((code) => Number.isInteger(code) && code > 0);
    const [hours, mins] = start.split(":").map((part) => Number.parseInt(part, 10));
    const gap = Math.max(1, Number.parseInt(minutes, 10) || 1) * 60;

    if (codes.length === 0 || !Number.isInteger(hours) || !Number.isInteger(mins)) {
      setFailed(true);
      setOutcome(
        intl.formatMessage({
          defaultMessage: "Give at least one control code and a start time like 10:00.",
          description: "The card-writing form was filled in wrongly",
        }),
      );
      return;
    }

    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Write this run onto the card on the station?",
        description: "Title of the card-writing confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "Whatever is on the card now is replaced, and there is no undo on the card itself — a run somebody has not downloaded yet is gone. Use a spare card, not one that has been round a course this weekend.",
        description: "Body of the card-writing confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Write the card",
        description: "Button writing punches to a card",
      }),
      destructive: true,
    });
    if (!ok) return;

    setBusy(true);
    setFailed(false);
    setOutcome(null);
    try {
      const first = hours * 3600 + mins * 60;
      const card = await writeDemoPunches(
        codes.map((code, index) => ({ code, seconds: (first + (index + 1) * gap) % 86_400 })),
      );
      setOutcome(
        intl.formatMessage(
          {
            // An explicit id, as every message with a plural in it needs: the extractor
            // and the bundler hash those two different ways and the message then renders
            // as its own id. See `scripts/check-message-ids.mjs`.
            id: "station.card-written",
            defaultMessage:
              "Card {number} now holds {count, plural, one {# control} other {# controls}}. Touch it to the station to read it back.",
            description: "A run was written onto a card",
          },
          { number: card.number, count: card.punches.length },
        ),
      );
    } catch (e) {
      setFailed(true);
      setOutcome(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card className="border-dashed border-demo">
      <CardHeader>
        <CardTitle className="flex items-center gap-2 text-demo">
          <AstroidIcon className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Write a run onto a card"
            description="Heading of the card-writing section"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Puts punches on the card sitting on this machine's station, so the whole chain — card, station, readout, results — can be rehearsed before the day. This machine only: it is the one with the cable."
            description="Explanation of the card-writing section"
          />
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-3">
        <div className="grid gap-3 sm:grid-cols-[1fr_auto_auto]">
          <div className="grid gap-1.5">
            <Label htmlFor="write-controls">
              <FormattedMessage
                defaultMessage="Controls, in order"
                description="Label of the control codes field"
              />
            </Label>
            <Input
              id="write-controls"
              value={controls}
              onChange={(e) => setControls(e.target.value)}
              placeholder="31, 32, 33"
            />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="write-start">
              <FormattedMessage
                defaultMessage="Start"
                description="Label of the start time field"
              />
            </Label>
            <Input
              id="write-start"
              value={start}
              onChange={(e) => setStart(e.target.value)}
              className="w-24"
              placeholder="10:00"
            />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="write-gap">
              <FormattedMessage
                defaultMessage="Minutes apart"
                description="Label of the interval between punches"
              />
            </Label>
            <Input
              id="write-gap"
              value={minutes}
              onChange={(e) => setMinutes(e.target.value)}
              className="w-24"
              placeholder="2"
            />
          </div>
        </div>

        <Button className="justify-self-start" onClick={write} disabled={busy} loading={busy}>
          <AstroidIcon className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Write to the card on the station"
            description="Button writing a run onto a card"
          />
        </Button>

        {outcome ? (
          <p
            role={failed ? "alert" : undefined}
            className={failed ? "text-sm text-destructive" : "text-sm text-muted-foreground"}
          >
            {outcome}
          </p>
        ) : null}
      </CardContent>
    </Card>
  );
}
