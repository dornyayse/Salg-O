import { usePinned } from "@/lib/useStateFrom";
import { useQueryClient } from "@tanstack/react-query";
import * as React from "react";
import { useIntl } from "react-intl";

import { cloudBase } from "@/api/pairing";
import { announcePrintFailed, announcePrinted } from "./lastPrint";
import { useEventPlugins } from "@/api/plugins";
import { type PrintTemplate, fetchPrintTemplate, heldPrintTemplate, printTemplateKey } from "@/api/printTemplates";
import { levelSlipFor } from "@/print/printerProfileMatch";
import { useFormatTranslators } from "@/formats/catalog";
import { statusWord } from "@/formats/statusWord";
import { qrDataUri, resultUrl } from "@/lib/qr";
import { onAMachine } from "@/lib/environment";
import { useTimeFormat } from "@/lib/timeFormat";

import { slipDocWords, slipLabels } from "./labels";
import { printSlip } from "./printSlip";
import { slipOf } from "./template";
import type { SlipData } from "./render";

/**
 * Printing the slip for one card read.
 *
 * The template is fetched on first use rather than with the screen — a round's page is open
 * all afternoon and most of it is spent not printing — and then cached, because it changes
 * about once a season.
 *
 * # Where the numbers come from
 *
 * The row the finish screen is already showing. That row has been through the format's own
 * reading of the card (`annotate_readouts`), so the name, the class, the verdict, the place
 * and the legs on the paper are the same ones on the screen and in the results, worked out
 * once. A printer that computed its own would be a third opinion about the same run.
 *
 * Everything is turned into a string here, so a template is only ever placing text and
 * never has to know that a time is seconds or that a missing place is null.
 *
 * # Every attempt says how it went
 *
 * Success and failure both go to `print/lastPrint`, which is what the printer pill in the
 * event bar draws. This is the one path where nothing coming out is a plausible outcome —
 * no layout for this event type, a printer that has wandered out of Bluetooth range, a
 * browser that refused the frame — and every one of those used to be silent. Two of them
 * were `return` statements with nothing after them.
 */

/** `m:ss`, the way a race time is written. Durations ignore the reader's clock setting. */
function asDuration(seconds: unknown): string {
  if (typeof seconds !== "number" || !Number.isFinite(seconds)) return "";
  const sign = seconds < 0 ? "-" : "";
  const total = Math.abs(Math.round(seconds));
  return `${sign}${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

function text(value: unknown): string {
  if (value === null || value === undefined) return "";
  return String(value);
}

/**
 * What stands in the times of a control the runner never punched.
 *
 * A dash rather than a blank, and never `0:00`: the runner is scanning two narrow columns of
 * numbers, and an empty pair reads as a fault in the printing while a zero reads as a time.
 */
const MISSING = "-";

/**
 * The seconds a wrong control cost this run, or nothing at all.
 *
 * **Empty unless it was actually charged**, which is two conditions and neither is the
 * format's name. A count of zero is not news — it printed as "Penalties 0" on every slip,
 * including the clean ones. And a count on a run that has no time is not a penalty at all:
 * it is the *reason* there is no time, already said by the verdict beside it. A mikrosprint
 * qualification is exactly that case — a wrong control there ends the run rather than
 * costing seconds, so the read comes back MP and the number belongs on the finish screen
 * rather than on the runner's paper.
 *
 * Asked as "did this cost time", not "is this the final". An organiser who turns
 * `punish_qualification` on has a qualification that charges, and the slip should say so;
 * a rule naming the round would have gone on hiding it.
 */
function charged(row: Record<string, unknown>): string {
  // Does this round charge at all? The format says so per row (`charges`), because only it
  // knows: a final charges and a qualification does not, and the same clean run is worth a
  // line on one and nonsense on the other.
  //
  // **Zero is news where charging is the rule.** "Penalties 0" on a punishment final tells
  // the runner they were not charged, which is the question they are holding the paper to
  // answer; on a qualification it would name a thing that does not exist there, because a
  // wrong control ends the run instead.
  if (row.charges !== true) return "";
  const count = Number(row.penalties);
  if (!Number.isFinite(count) || count < 0) return "";
  // A time on the paper means the reading got that far — `compute_stage` only ranks a run it
  // could time, and everything else is a verdict with no charge applied to it.
  return text(row.result) === "OK" ? String(count) : "";
}

export function useSlipPrinter(options: {
  schemaId: string | undefined;
  /** The format bundle, which is what names and translates the rounds. */
  pluginId?: string;
  /** `slip_password`: printed, and put in the results link, where the results need one. */
  event: { id: string; name: string; date?: string | null; visibility?: string; slip_password?: string };
  /** The competition's own slip (`EventSummary.print_template`), which beats the format's. */
  slip?: { html: string; doc?: unknown } | null;
}) {
  const intl = useIntl();
  const queryClient = useQueryClient();
  const { clockSeconds, dateTime } = useTimeFormat();
  const t = useFormatTranslators();
  const { schemaId, pluginId, event, slip } = options;

  /**
   * The rounds a card read can be filed under, if this format has more than one.
   *
   * `receives_readouts` rather than every declared stage: a format's stage list also holds
   * its entry screens and its results boards, and a slip saying "Categories" would be worse
   * than a slip saying nothing. More than one, because naming the round on a race that has
   * exactly one is a line that can only ever say the same thing.
   *
   * Already fetched by the event shell, so this suspends nothing in practice.
   */
  const plugins = useEventPlugins(event.id);
  const format = (plugins.data ?? []).find((plugin) => plugin.id === pluginId);
  const rounds = (format?.manifest.stages ?? []).filter((stage) => stage.receives_readouts);
  // Its own callback, and named in the printer's dependencies below, so a slip printed after
  // the manifest arrives is not resolved by a closure from before it did.
  const formatId = format?.id;
  // The manifest does not change while an event is open, and `rounds` is rebuilt from it on
  // every render — so the list is held by its content.
  const heldRounds = usePinned(rounds, rounds.map((round) => `${round.id}:${round.label}`).join(","));
  const roundLabels = React.useMemo(
    () =>
      heldRounds.length < 2 || !formatId
        ? {}
        : Object.fromEntries(heldRounds.map((round) => [round.id, t(formatId, round.label)])),
    [formatId, heldRounds, t],
  );
  const roundOf = React.useCallback(
    (row: Record<string, unknown>): string => roundLabels[text(row.stage_id)] ?? "",
    [roundLabels],
  );

  // A SIAC that said its battery is low when it was read: one sentence on the slip.
  const cardBatteryWarning = React.useCallback(
    (row: Record<string, unknown>): string => {
      const battery = row.card_battery as { millivolts?: number | null; low?: boolean } | undefined;
      if (!battery?.low) return "";
      return intl.formatMessage(
        {
          defaultMessage: "The card's battery is low ({volts} V). Have it replaced.",
          description: "Slip line: the SIAC card's battery is low",
        },
        { volts: battery.millivolts ? intl.formatNumber(battery.millivolts / 1000, { maximumFractionDigits: 2 }) : "?" },
      );
    },
    [intl],
  );

  // Built here rather than at the two call sites below, so the message is one string in one
  // place and the catalogue carries it once.
  const noLayout = intl.formatMessage({
    defaultMessage:
      "This event type has no slip layout, so there is nothing to print. A global administrator sets one up under Print templates.",
    description: "Why a slip did not print: the event's format has no template",
  });

  return React.useCallback(
    async (row: Record<string, unknown>) => {
      if (!schemaId && !slip) {
        announcePrintFailed(noLayout);
        return;
      }
      // The competition's own slip where it has one — it travels with the event, so the
      // machine running the race has it — else the active organisation's, else the user's
      // (both kept on this device, `printerProfileMatch.levelSlipFor`), else the format's.
      // Never a wait on the network once this device has a copy: what the background refresh
      // last fetched (`useSlipTemplateCache`), else the copy kept in storage, and only on a
      // device that has never seen this slip, a fetch.
      const template =
        slip ??
        levelSlipFor(schemaId) ??
        queryClient.getQueryData<PrintTemplate>(printTemplateKey(schemaId ?? "")) ??
        heldPrintTemplate(schemaId ?? "")?.template ??
        (await queryClient.fetchQuery({
          queryKey: printTemplateKey(schemaId ?? ""),
          queryFn: () => fetchPrintTemplate(schemaId ?? ""),
        }));
      if (!template?.html) {
        announcePrintFailed(noLayout);
        return;
      }

      // The code that takes this runner to their own result — on the **cloud**, never on
      // the machine that printed the slip. The person holding this paper is about to walk
      // away from the venue's network, and a link to `192.168.1.9` works for exactly as
      // long as they are standing next to the finish tent.
      //
      // Only for a published race and only for a read that found its runner. A private
      // race's public page does not exist, and a code that leads to a sign-in wall is worse
      // than none: it is a promise on a piece of paper that cannot be kept.
      const qr: SlipData["qr"] = [];
      const competitorId = text(row.competitor_id);
      if (event.visibility === "public" && competitorId) {
        // On the cloud's own page `cloudBase()` is "" — relative is right for a request — but a
        // link on paper has to be absolute, and the cloud is this page's own origin. Without
        // this a slip printed from the website carried no code and no link at all.
        const base = (await cloudBase()) || (onAMachine() ? "" : window.location.origin);
        if (base) {
          // A password-protected event's results open with the password in the link, so the
          // code on the paper opens them without a question (`lib/eventPassword`).
          const url = resultUrl(base, event.id, competitorId, event.slip_password);
          qr.push({
            image: qrDataUri(url),
            // The whole address, scheme and all: typed off the paper into a browser, or read by
            // a phone's text scanner, `https://` is what makes it a link rather than a search.
            caption: url,
            link: url,
          });
        }
      }

      const splits = Array.isArray(row.splits) ? (row.splits as Record<string, unknown>[]) : [];
      const missed = (split: Record<string, unknown>) => split.missed === true;
      // What the clock did, before anything was added to it. Absent on a format that
      // charges nothing, where it is the same number as the result.
      const clock = Number.isFinite(Number(row.running_seconds))
        ? Number(row.running_seconds)
        : Number(row.result_seconds);
      const charge = Number(row.result_seconds) - clock;
      // Somebody else's map: the paper says which was run, which ends the argument at the desk.
      const status = formatId
        ? row.ran_variation
          ? t(formatId, "Ran variation {ran} instead of {drawn}", { ran: text(row.ran_variation), drawn: text(row.variation) })
          : statusWord(text(row.result), (m) => t(formatId, m))
        : text(row.result);
      const time = asDuration(row.result_seconds);
      const data: SlipData = {
        event: { name: event.name, date: text(event.date), password: event.slip_password ?? "" },
        competitor: { name: text(row.competitor), club: text(row.club), team: text(row.team) },
        class: { name: text(row.category) },
        stage: { name: roundOf(row) },
        result: {
          place: text(row.place),
          time,
          // **A word, not a code.** "MP" is the format's vocabulary and the slip is the one
          // surface read by somebody who has never seen it — so the paper says *Hiba*, the
          // same word the results board gives them when they look their run up afterwards.
          // Against the format's catalogue, which is where those words live; an unknown
          // status comes back unchanged rather than becoming blank.
          status,
          // A run with no time puts its verdict on the big line instead. See `headline`.
          headline: time || status,
          penalties: charged(row),
          // Only where there is a count to put it beside, and only where it was positive:
          // the two are one statement — "two wrong controls, and they cost you a minute".
          penalty_time: charged(row) && charge > 0 ? asDuration(charge) : "",
          // Blank rather than "0": a slip for a read nobody's results counted yet should not
          // say that nobody has finished.
          finished: Number(row.class_finished) > 0 ? String(row.class_finished) : "",
        },
        card: text(row.card_number),
        card_battery: cardBatteryWarning(row),
        // The card's start punch, else the start the result was timed from — the minute drawn,
        // for a race whose start box is not a punch.
        started_at: clockSeconds(
          (row.started_at ?? row.start_seconds) as number | null | undefined,
        ),
        finished_at: clockSeconds(row.finished_at as number | null | undefined),
        printed_at: dateTime(new Date()),
        qr,
        splits: splits.map((split) => ({
          // The course's own numbering, or a "+" for a punch that answered nothing owed —
          // the neighbouring control taken by mistake, the second visit to one already
          // counted. `=== null` rather than a falsy check: the formats whose splits are
          // legs or days omit `order` entirely, and none of those is a wrong punch.
          order: split.order === null ? "+" : text(split.order),
          control: text(split.control),
          // **A control that was never punched prints a dash, not a blank.** The two columns
          // are what the runner scans down, and an empty pair reads as a printer that ran out
          // of ink on that line; a dash is somebody saying "nothing here". The format decides
          // which entries those are — see `course_walk` — so a slip never works out for
          // itself what was missed.
          split: missed(split) ? MISSING : asDuration(split.split_seconds),
          elapsed: missed(split) ? MISSING : asDuration(split.seconds),
        })),
      };

      // The run from the last control to the line, on the end of the same list.
      //
      // The format's splits stop at the last control — `FINISH` is not a place in the
      // forest, so `course_splits` skips it — and the slip was therefore missing the one
      // leg every runner asks about first. It is added here rather than in the format
      // because it is a thing about *paper*: on screen the finish time has a column of its
      // own, and putting it in the splits there would put it in the results tables too.
      //
      // No label in the order or control columns. There is one row it could be and it is
      // the last one, so a word there would be a word explaining the obvious in the two
      // narrowest columns on 58mm of paper.
      // The last control the runner actually **punched**, which on a mispunched card is not
      // the last row: a run that stopped short ends with the controls it never reached, and
      // measuring the leg to the line from one of those would subtract a null and print the
      // whole run as the final leg.
      //
      // A format whose splits already end at the line marks that row `finish` (the run-in,
      // `course_splits`). It is this same leg, so it loses its label — "FINISH" in the
      // control column — rather than gaining a second row after it that measured from the
      // finish to itself and printed 0:00.
      const finish = splits.findIndex((split) => split.finish === true);
      if (finish >= 0) {
        data.splits[finish] = { ...data.splits[finish], order: "", control: "" };
      }
      const legs = [...splits].reverse().find((split) => !missed(split));
      const last = data.splits.at(-1);
      if (finish < 0 && last && legs && Number.isFinite(clock)) {
        const toTheLine = clock - Number(legs.seconds);
        if (toTheLine >= 0) {
          data.splits.push({
            order: "",
            control: "",
            split: asDuration(toTheLine),
            // The clock's time, not the ranked one: the penalty is said in the block above
            // and adding it here would make the legs stop adding up to the total.
            elapsed: asDuration(clock),
          });
        }
      }

      // Awaited so a printer that is set up and fails reaches the caller, rather than
      // becoming an unhandled rejection — which is the silent failure this replaced. It is
      // also announced either way, because the caller that most needs to know is nobody:
      // an automatic print has no button to turn red.
      try {
        await printSlip(slipOf(template, slipDocWords(intl)), data, slipLabels(intl));
        announcePrinted();
      } catch (e) {
        announcePrintFailed(e instanceof Error ? e.message : String(e));
        throw e;
      }
    },
    [schemaId, slip, noLayout, roundOf, cardBatteryWarning, formatId, t, intl, event.id, event.name, event.date, event.visibility, event.slip_password, queryClient, clockSeconds, dateTime],
  );
}
