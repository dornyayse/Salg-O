import { defineMessage, defineMessages, type IntlShape, type MessageDescriptor } from "react-intl";

/**
 * The migrations' own words, translated. The server writes them in English
 * (`steel_event::migrations`) and stores them with each run; this renders the ones it knows in
 * the reader's language and anything else as it came.
 */
const LABELS = defineMessages({
  rules_iof_masters_2026_to_2027: {
    defaultMessage: "IOF masters 2026 → IOF masters 2027",
    description: "Moving an event to the 2027 edition of the IOF rules for masters",
  },
  v0_8_6_every_event_has_a_preset: {
    defaultMessage: "A preset for every event",
    description: "Name of the 0.8.6 event update that gives every event a preset",
  },
  v0_8_3_dates_on_rounds: {
    defaultMessage: "Dates on the rounds",
    description: "Name of the 0.8.3 event update that writes dates onto rounds",
  },
});

const CHANGELOGS = defineMessages({
  v0_8_6_every_event_has_a_preset: {
    defaultMessage:
      "Every competition now has a preset its settings start from and are compared with. One created before presets gets the empty preset, which is only a name: none of its settings change.",
    description: "What the 0.8.6 event update changes",
  },
  v0_8_3_dates_on_rounds: {
    defaultMessage:
      "The competition's days now come from its rounds: the race date, “runs over several days” and the last day are no longer settings. Every round without a date of its own gets the one it was already run on — the race date, plus its day number less one.",
    description: "What the 0.8.3 event update changes",
  },
});

/** Every `RuleEdition` says the same of itself. */
const RULE_EDITION = defineMessage({
  defaultMessage:
    "Puts the settings that follow the rulebook onto its newer edition. What was set by hand stays. No start list is drawn again and no final made again, but results are worked out by the new edition.",
  description: "What moving an event to a newer edition of its rules does",
});

const LINES = defineMessages({
  emptyPreset: {
    defaultMessage: "The event's preset is the empty one.",
    description: "One change made by the 0.8.6 event update",
  },
  hadPreset: {
    defaultMessage: "The event already had the preset “{name}”.",
    description: "The 0.8.6 event update found the event already had a preset",
  },
  dated: {
    defaultMessage: "The round “{name}” is dated {date}.",
    description: "One change made by the 0.8.3 event update",
  },
  undatable: {
    defaultMessage:
      "The round “{name}” has no date and the event has no race date to give it one: set its date on the Settings page.",
    description: "Why the 0.8.3 event update could not run by itself",
  },
  noId: {
    defaultMessage: "A round ({name}) has no id and cannot be rewritten.",
    description: "Why the 0.8.3 event update could not run by itself",
  },
  ruleFollows: {
    defaultMessage: "“{setting}” goes from {from} to {to}.",
    description: "One change made by moving an event to a newer edition of its rules",
  },
  ruleStays: {
    defaultMessage: "“{setting}” was set by hand and stays {now}; the new edition asks for {to}.",
    description: "What moving an event to a newer edition of its rules leaves alone",
  },
  iof2415: {
    defaultMessage: "In a knock-out sprint, who has no place in their heat comes after everybody who has one (24.15).",
    description: "What the IOF rules of 2027 change, on moving an event to them",
  },
  iof1223: {
    defaultMessage: "The long finals other than the A final may start a minute apart (12.23).",
    description: "What the IOF rules of 2027 change, on moving an event to them",
  },
  iof1221: {
    defaultMessage: "In the classes from 85 up, who has no result in the qualification is placed in a class's only final (12.21).",
    description: "What the IOF rules of 2027 change, on moving an event to them",
  },
  ruleSame: {
    defaultMessage: "No setting differs between the two editions.",
    description: "Moving an event to a newer edition of its rules changes nothing but the edition",
  },
  nothing: {
    defaultMessage: "Every round already had its date; nothing was written.",
    description: "The 0.8.3 event update found nothing to change",
  },
});

const PATTERNS: [RegExp, keyof typeof LINES][] = [
  [/^The event's preset is the empty one\.$/, "emptyPreset"],
  [/^The event already had the preset "(?<name>.*)"\.$/, "hadPreset"],
  [/^The round "(?<name>.*)" is dated (?<date>\S+)\.$/, "dated"],
  [/^The round "(?<name>.*)" has no date and the event has no race date/, "undatable"],
  [/^A round \((?<name>.*)\) has no id/, "noId"],
  [/^Every round already had its date/, "nothing"],
  [/^"(?<setting>.*)" goes from "(?<from>.*)" to "(?<to>.*)"\.$/, "ruleFollows"],
  [/^"(?<setting>.*)" was set by hand and stays "(?<now>.*)"; the new edition asks for "(?<to>.*)"\.$/, "ruleStays"],
  [/^No setting differs between the two editions/, "ruleSame"],
  [/\(24\.15\)\.$/, "iof2415"],
  [/\(12\.23\)\.$/, "iof1223"],
  [/\(12\.21\)\.$/, "iof1221"],
];

export function migrationLabel(intl: IntlShape, id: string, fallback: string) {
  const m = LABELS[id as keyof typeof LABELS];
  return m ? intl.formatMessage(m) : fallback;
}

export function migrationChangelog(intl: IntlShape, id: string, fallback: string) {
  const m = id.startsWith("rules_") ? RULE_EDITION : CHANGELOGS[id as keyof typeof CHANGELOGS];
  return m ? intl.formatMessage(m) : fallback;
}

/** One note or reason a migration wrote; `t` puts the format's own words in it, where it has some. */
export function migrationLine(intl: IntlShape, line: string, t: (words: string) => string = (words) => words) {
  for (const [pattern, key] of PATTERNS) {
    const match = pattern.exec(line);
    // Untyped on purpose: the values are the pattern's named groups, which no message's own
    // type can know (react-intl 12 types each message's values).
    if (match) {
      const said = key.startsWith("rule") ? Object.fromEntries(Object.entries(match.groups ?? {}).map(([k, words]) => [k, t(words)])) : match.groups;
      return intl.formatMessage(LINES[key] as MessageDescriptor, said);
    }
  }
  return line;
}
