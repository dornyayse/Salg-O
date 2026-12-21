/**
 * How a verdict reads to somebody who does not run races for a living.
 *
 * The same words on every format, deliberately: "Out on the course" means the same at a relay
 * as at a sprint, and a spectator reading two of our results pages should not have to learn
 * two vocabularies. Its own module because the *paper* needs them too — a mispunched slip
 * prints "Hiba" where a finished one prints a time — and a second copy of this table would
 * be a second vocabulary of exactly the kind it exists to prevent.
 *
 * Translated against the **format's** catalogue rather than the application's, which is where
 * these strings have always lived; callers pass their own `t` because the two places that
 * need it get one differently (the board from its host, the printer from the catalogue by
 * format id).
 *
 * An unknown status comes back as it arrived. A format may invent one, and a code on the
 * paper is worse than a word only where a word exists.
 */
export function statusWord(status: string, t: (m: string) => string): string {
  const words: Record<string, string> = {
    MP: t("Mispunch"),
    OT: t("Over the time limit"),
    DNF: t("Retired"),
    DNS: t("Did not start"),
    DSQ: t("Disqualified"),
    OOC: t("Not competing"),
    NOTIME: t("No time"),
    RUNNING: t("Out on the course"),
    PENDING: t("Still to come"),
    NTP: t("Not taking part"),
    // The standings' word for somebody entered for some rounds and not all of them: listed,
    // not ranked, and not a problem anybody has to solve.
    NOT_TAKING_PART: t("Not in every round"),
    INCOMPLETE: t("Incomplete"),
    // Listed in each class they ran a round in, with no total: the reason, not a fault.
    CLASS_CHANGED: t("Ran in several classes"),
  };
  return words[status] ?? status;
}

/**
 * A card read's verdict in a word or two, for the mark on its row: the run's status where it
 * has one (`statusWord`), and a short name for the states only a read has — whose it is, and
 * which of two reads counts. The long form is the column's own label.
 */
export function readWord(status: string, t: (message: string) => string): string {
  const waiting: Record<string, string> = {
    UNCLAIMED: t("Nobody's card"),
    UNASSIGNED: t("Nobody's run"),
    UNCHOSEN: t("Whose?"),
    UNDECIDED: t("Which read?"),
    SUPERSEDED: t("Read again"),
    IGNORED: t("Ignored"),
    NO_ROUND: t("No round"),
    NOT_ENTERED: t("Not entered"),
  };
  return waiting[status] ?? statusWord(status, t);
}
