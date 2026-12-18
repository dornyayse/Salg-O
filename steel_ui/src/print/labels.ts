import type { IntlShape } from "react-intl";

import type { DocWords } from "./doc";
import type { SlipLabels } from "./escpos";

/**
 * The words printed on a thermal slip, in the reader's language.
 *
 * Its own module because two callers need the same five words — the slip a card produces
 * and the test slip on the printer card — and because `escpos.ts` must stay free of React
 * and of the message catalogue: it is imported by `scripts/check-escpos.mjs`, which runs in
 * a bare node with neither.
 *
 * These are short deliberately. A slip is 32 characters wide and the label shares its line
 * with the number, so a word that wraps costs a line of paper and takes the number with it.
 */
export function slipLabels(intl: IntlShape): SlipLabels {
  return {
    place: intl.formatMessage({
      defaultMessage: "Place",
      description: "Printed slip: the runner's position in their class",
    }),
    status: intl.formatMessage({
      defaultMessage: "Status",
      description: "Printed slip: the verdict on the run — OK, MP, DNF",
    }),
    penalties: intl.formatMessage({
      defaultMessage: "Penalties",
      description: "Printed slip: how many wrong controls were charged, and what they cost",
    }),
    start: intl.formatMessage({
      defaultMessage: "Start",
      description: "Printed slip: the time of day the run began",
    }),
    finish: intl.formatMessage({
      defaultMessage: "Finish",
      description: "Printed slip: the time of day the run ended",
    }),
  };
}

/** The built-in slip's words, in the reader's language — `defaultDoc`. */
export function slipDocWords(intl: IntlShape): DocWords {
  const labels = slipLabels(intl);
  return {
    place: labels.place,
    finished: intl.formatMessage({
      defaultMessage: "Finished",
      description: "Printed slip: how many in the runner's class have a place so far",
    }),
    status: labels.status,
    penalties: labels.penalties,
    start: labels.start,
    finish: labels.finish,
    penaltyTime: intl.formatMessage({
      defaultMessage: "Penalty time",
      description: "Printed slip: the time the wrong controls added to the result",
    }),
    control: intl.formatMessage({
      defaultMessage: "Control",
      description: "Printed slip: heading of the split table's control code column",
    }),
    leg: intl.formatMessage({
      defaultMessage: "Leg",
      description: "Printed slip: heading of the split table's time since the previous control",
    }),
    time: intl.formatMessage({
      defaultMessage: "Time",
      description: "Printed slip: heading of the split table's time since the start",
    }),
    password: intl.formatMessage({
      defaultMessage: "Password",
      description: "Printed slip: the password the results page opens with",
    }),
  };
}
