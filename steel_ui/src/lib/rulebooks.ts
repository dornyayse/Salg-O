import { defineMessage, type MessageDescriptor } from "react-intl";

import type { ConfigField, EventSchemaOption } from "@/api/events";
import { answerText, baseValue, EMPTY_PRESET, type Preset, presetBase } from "@/api/presets";
import { ASKED_ABOVE, type FormRound, isAsked, ruled, withOwnRules, withRules } from "@/components/settings/form";
import { defaultText } from "@/components/settings/SchemaField";

/**
 * **What of each rulebook Salg-O follows**, by the form a race is run in: the public rules page is
 * this list, and whether a competition's settings keep to a rulebook is worked out from it. The
 * values a rulebook asks for are the rule set's (`multiday/rules.rs`), named here by key. The
 * documents are linked and never hosted: they are their publishers'.
 * `docs/COMPETITION_SETUP.md`, *Rulebooks*.
 */

export type BookId = "mtfsz" | "iof";
export type DocId = "v" | "b" | "iof";
export type FormId = "individual" | "finals" | "knockout" | "team_sum" | "ocsb" | "collecting" | "relay";

/**
 * One year's rulebook. `from` is the day it came into force; `sets` names the rule set whose values
 * `asks` means, for each form the book covers.
 */
export interface Edition {
  year: string;
  from: string;
  sets: Partial<Record<FormId | "masters", string>>;
  /** The set of a championship, where it has one of its own whatever the form. */
  championship?: string;
}

/**
 * The editions of each rulebook, oldest first, and the one a new race starts on. A newer one can be
 * listed, chosen and moved to (`RuleEdition`, `steel_event::migrations`) before `current` names it.
 */
export const BOOKS: Record<BookId, { label: string; current: string; editions: Edition[] }> = {
  mtfsz: {
    label: "MTFSZ",
    current: "2026",
    editions: [
      {
        year: "2026",
        from: "2026-01-01",
        sets: {
          individual: "mtfsz_ranked_2026",
          finals: "mtfsz_championship_2026",
          team_sum: "mtfsz_ranked_2026",
          ocsb: "mtfsz_championship_2026",
          collecting: "mtfsz_ranked_2026",
          relay: "mtfsz_ranked_2026",
        },
        championship: "mtfsz_championship_2026",
      },
    ],
  },
  iof: {
    label: "IOF",
    current: "2027",
    editions: [
      {
        year: "2026",
        from: "2026-01-01",
        sets: { individual: "iof_2026", finals: "iof_2026", knockout: "iof_2026", relay: "iof_2026", masters: "iof_masters_2026" },
      },
      {
        year: "2027",
        from: "2027-01-01",
        sets: { individual: "iof_2027", finals: "iof_2027", knockout: "iof_2027", relay: "iof_2027", masters: "iof_masters_2027" },
      },
    ],
  },
};

/** The documents, by their own titles, in their own languages; each in every edition of its book. */
export const DOCUMENTS: Record<DocId, { book: BookId; title: string; url: string }> = {
  v: { book: "mtfsz", title: "Versenyszabályzat", url: "https://admin.mtfsz.hu/fajl/get/fajl_id/36217/tipus/download" },
  b: { book: "mtfsz", title: "Bajnoki rendszer", url: "https://admin.mtfsz.hu/fajl/get/fajl_id/36215/tipus/download" },
  // The page rather than a file: the IOF keeps the current edition there.
  iof: { book: "iof", title: "Competition Rules for IOF Foot Orienteering Events", url: "https://orienteering.sport/orienteering/competition-rules/" },
};

export const FORMS: { id: FormId; name: MessageDescriptor }[] = [
  { id: "individual", name: defineMessage({ defaultMessage: "Individual race", description: "A form a race is run in, as a heading on the rules page" }) },
  { id: "finals", name: defineMessage({ defaultMessage: "Qualification and finals", description: "A form a race is run in, as a heading on the rules page" }) },
  { id: "knockout", name: defineMessage({ defaultMessage: "Knock-out sprint", description: "A form a race is run in, as a heading on the rules page" }) },
  { id: "team_sum", name: defineMessage({ defaultMessage: "Team race, times added up", description: "A form a race is run in, as a heading on the rules page" }) },
  { id: "ocsb", name: defineMessage({ defaultMessage: "Team championship (OCSB)", description: "A form a race is run in, as a heading on the rules page" }) },
  { id: "collecting", name: defineMessage({ defaultMessage: "Collecting team race", description: "A form a race is run in, as a heading on the rules page" }) },
  { id: "relay", name: defineMessage({ defaultMessage: "Relay", description: "A form a race is run in, as a heading on the rules page" }) },
];

export interface Provision {
  form: FormId;
  doc: DocId;
  section: string;
  /** `set`: Salg-O works so; `checked`: it says where the race does not; `organiser`: theirs to do. */
  how: "set" | "checked" | "organiser";
  /** Of the World Masters alone, or of every race but theirs. */
  of?: "masters" | "others";
  /** Asked of championships only: said on the page, no condition of keeping to the rulebook. */
  championship?: true;
  /** Settings that have to be as the form's rule set has them. */
  asks?: string[];
  /** Settings that have to be exactly this. */
  wants?: Record<string, string>;
  /** Settings without an answer of which the rule cannot be checked. */
  needs?: string[];
  /** The first and the last edition it is in; absent, all of them. */
  since?: string;
  until?: string;
  text: MessageDescriptor;
}

export const PROVISIONS: Provision[] = [
  {
    form: "individual",
    doc: "v",
    section: "7.1",
    how: "set",
    text: defineMessage({ defaultMessage: "An entry carries the number of the runner's SI card.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "8.1 a",
    how: "set",
    wants: { use_start_times: "true" },
    text: defineMessage({ defaultMessage: "The draw is made category by category, at random.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "8.1 b",
    how: "set",
    asks: ["separate_clubs"],
    text: defineMessage({ defaultMessage: "Club-mates do not start one after another on a course.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "8.1 c",
    how: "organiser",
    text: defineMessage({ defaultMessage: "Categories sharing a course, which is better avoided, are apart in time: give them start times that do not overlap.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "8.1 d",
    how: "checked",
    needs: ["distance"],
    text: defineMessage({ defaultMessage: "The start interval is even and not shorter than the distance and the category ask. It is compared once the distance is given.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "8.5",
    how: "organiser",
    text: defineMessage({ defaultMessage: "The start list is on the federation's portal 4 days before the race.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "11.8",
    how: "organiser",
    text: defineMessage({ defaultMessage: "The time allowed is announced. Without one, a national ranked race has the rules' own by distance, a regional one 120 minutes; the settings offer both. A run over it keeps its result unless the limit is set to be hard; the rules take it away.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "21.2.1",
    how: "set",
    text: defineMessage({ defaultMessage: "The result is the time from start to finish; over several stages, the times or percentages added up.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "21.2.3",
    how: "set",
    text: defineMessage({ defaultMessage: "Equal times share a place, and the next place stays empty.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "v",
    section: "21.2.4",
    how: "set",
    wants: { penalty_seconds: "0" },
    text: defineMessage({ defaultMessage: "A missing control, or one out of order, means no result; so does a card not read.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "12.1",
    how: "set",
    wants: { use_start_times: "true" },
    text: defineMessage({ defaultMessage: "Interval, mass and chasing starts: the stage says which one it has.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "12.7",
    how: "set",
    asks: ["separate_clubs"],
    text: defineMessage({ defaultMessage: "Team-mates do not start one after another. The IOF asks it at championships and the World Cup.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "12.17",
    how: "checked",
    needs: ["distance"],
    text: defineMessage({ defaultMessage: "Start intervals: 1 minute in a sprint, 2 in a middle distance race, 2 or 3 in a long one.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "12.3",
    how: "organiser",
    text: defineMessage({ defaultMessage: "The start list is published the day before the race at the latest.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "23.10",
    how: "organiser",
    text: defineMessage({ defaultMessage: "A longest running time may be set for each class, with the event adviser's approval.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "24.1",
    how: "set",
    wants: { penalty_seconds: "0" },
    text: defineMessage({ defaultMessage: "Only somebody who completed the course correctly is placed.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "24.6",
    how: "set",
    text: defineMessage({ defaultMessage: "Equal times share a place, and the next place stays empty.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "individual",
    doc: "iof",
    section: "24.3",
    how: "organiser",
    text: defineMessage({ defaultMessage: "The official results are on the internet within 4 hours of the last time anybody could finish.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "b",
    section: "A.3.2.1",
    how: "set",
    asks: ["final_size", "finals_rule"],
    text: defineMessage({ defaultMessage: "From 48 entrants the A final has 24 places; from 10 to 47 half of each heat goes to it; up to 9 everybody does. In FN14 it has 36.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "b",
    section: "A.3.2.1",
    how: "set",
    asks: ["last_final_min"],
    text: defineMessage({ defaultMessage: "A final with fewer than 5 runners joins the one above it.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "b",
    section: "A.3.2.2",
    how: "set",
    asks: ["heat_size", "heat_split"],
    text: defineMessage({ defaultMessage: "One heat for every 40 entrants; the best of the ranking are spread by the table, the rest drawn with the clubs spread out.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "b",
    section: "A.3.3.1",
    how: "set",
    asks: ["final_order"],
    text: defineMessage({ defaultMessage: "A sprint final starts in reverse order of the heats' places, the winners last.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "b",
    section: "A.3.3.1",
    how: "set",
    asks: ["unplaced", "not_started"],
    text: defineMessage({ defaultMessage: "Without a result in the qualification: first starters of the last final, without a place. Who did not start runs only on request.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "b",
    section: "A.3.4",
    how: "checked",
    needs: ["distance"],
    text: defineMessage({ defaultMessage: "The shortest start intervals by distance, age group and field.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "b",
    section: "A.4",
    how: "organiser",
    text: defineMessage({ defaultMessage: "On one day, the final starts at least 3 hours after the qualification's last start and winning time.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "3.6, 12.8",
    how: "set",
    text: defineMessage({ defaultMessage: "Parallel heats, three at a World Championships, each federation spread over them.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "12.9",
    how: "set",
    text: defineMessage({ defaultMessage: "Everybody tied for the last place of a final runs it.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "12.10",
    how: "set",
    text: defineMessage({ defaultMessage: "At a World Championships the first 15 of each heat run the final, then the best of each country with nobody in it, up to 60.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "Appendix 7",
    how: "set",
    text: defineMessage({ defaultMessage: "At a European Championships the first 20 of each heat run the middle distance final, and the first 15 the sprint final.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "12.11",
    how: "set",
    asks: ["final_order"],
    text: defineMessage({ defaultMessage: "A final starts in the reverse of the places in the heats: the winners last, the winner of the highest heat last of all.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "12.17",
    how: "checked",
    needs: ["distance"],
    text: defineMessage({ defaultMessage: "Start intervals: 1 minute in a sprint, 2 in a middle distance race, 2 or 3 in a long one.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "12.18",
    how: "organiser",
    text: defineMessage({ defaultMessage: "At a World Championships the long distance and the middle distance qualification start 3 minutes apart.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "others",
    section: "22.2",
    how: "organiser",
    text: defineMessage({ defaultMessage: "The final starts at least 2.5 hours after the last start of the qualification.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.20",
    how: "set",
    asks: ["heat_size", "heat_split"],
    text: defineMessage({ defaultMessage: "As few heats as possible, none over 80, with the federations spread.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.20",
    how: "organiser",
    text: defineMessage({ defaultMessage: "Earlier medal winners are spread over the heats as well.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.21",
    how: "set",
    asks: ["final_size", "finals_rule", "last_final_min"],
    text: defineMessage({ defaultMessage: "From 161 entrants the A final has 80 places; from 20 to 160 the field is halved; a last final under 20 joins the one above it.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.21",
    how: "set",
    asks: ["unplaced", "not_started"],
    text: defineMessage({ defaultMessage: "Without a result in the qualification, or without a start in it: first starters of the last final. Where a class has one final only, they are not placed in it.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.21",
    how: "set",
    since: "2027",
    text: defineMessage({ defaultMessage: "In the classes from 85 up they are placed in an only final as well.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.22",
    how: "set",
    text: defineMessage({ defaultMessage: "A long final is made from the middle final: the best of each final go up and the last go down, the first four of a qualification heat stay in the A final, and who comes from a lower final starts earlier.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.23",
    how: "checked",
    needs: ["distance"], until: "2026",
    text: defineMessage({ defaultMessage: "Start intervals: 2 minutes in the middle distance A finals and in every long final, 1 minute elsewhere.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "finals",
    doc: "iof",
    of: "masters",
    section: "12.23",
    how: "checked",
    needs: ["distance"], since: "2027",
    text: defineMessage({ defaultMessage: "Start intervals: 2 minutes in the middle and long distance A finals, 1 minute elsewhere, the other long finals included.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "knockout",
    doc: "iof",
    section: "12.24",
    how: "set",
    asks: ["ko_heats"],
    text: defineMessage({ defaultMessage: "Three qualification heats side by side, the best 12 of each going on.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "knockout",
    doc: "iof",
    section: "12.24",
    how: "set",
    text: defineMessage({ defaultMessage: "Six quarter-finals, three semi-finals and a final of six, all mass starts; places by the table or by the runners' choice.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "knockout",
    doc: "iof",
    section: "12.24",
    how: "set",
    text: defineMessage({ defaultMessage: "Everybody tied for a qualifying place goes on.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "knockout",
    doc: "iof",
    section: "24.15, 24.16",
    how: "set",
    text: defineMessage({ defaultMessage: "The final result, with one final or with A, B and C finals.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "knockout",
    doc: "iof",
    section: "24.15",
    how: "set",
    until: "2026",
    text: defineMessage({ defaultMessage: "Who has no place in a heat counts as last in it, level with the sixth of the other heats.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "knockout",
    doc: "iof",
    section: "24.15",
    how: "set",
    since: "2027",
    text: defineMessage({ defaultMessage: "Who has no place in a heat comes after everybody with a place in that round. Ties are parted by the knock-out round before, never by the qualification.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "knockout",
    doc: "iof",
    section: "23.12",
    how: "organiser",
    text: defineMessage({ defaultMessage: "At a world championship: 30 minutes for the qualification, 15 for a mass-start heat.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "team_sum",
    doc: "v",
    section: "2.4.3",
    how: "set",
    wants: { team_individual: "yes" },
    text: defineMessage({ defaultMessage: "Runners compete one by one and are placed on their own as well as by team.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "team_sum",
    doc: "v",
    section: "7",
    how: "organiser",
    text: defineMessage({ defaultMessage: "Line-ups are in by 20:00 the day before, or by a later time the race names.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "team_sum",
    doc: "v",
    section: "8.2",
    how: "set",
    wants: { use_start_times: "true" }, asks: ["separate_clubs"], needs: ["distance"],
    text: defineMessage({ defaultMessage: "Starts are drawn as in an individual race.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "team_sum",
    doc: "v",
    section: "21.2.1",
    how: "set",
    text: defineMessage({ defaultMessage: "The team's result is its members' times added up.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "team_sum",
    doc: "v",
    section: "21.2.5",
    how: "set",
    wants: { penalty_seconds: "0" },
    text: defineMessage({ defaultMessage: "One member without a result leaves the team without one.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "ocsb",
    doc: "b",
    section: "A.5.1",
    how: "set",
    text: defineMessage({ defaultMessage: "The championship's categories, with their age limits and sums.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "ocsb",
    doc: "b",
    section: "A.5.3",
    how: "checked",
    asks: ["line_up_minutes"],
    text: defineMessage({ defaultMessage: "Line-ups are in 2 hours before the zero time.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "ocsb",
    doc: "b",
    section: "A.5.3.1.1",
    how: "set",
    wants: { team_individual: "no", penalty_seconds: "0" },
    text: defineMessage({ defaultMessage: "The times are added up, none left out, and runners are not placed on their own.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "ocsb",
    doc: "b",
    section: "A.5.3.1.1",
    how: "set",
    wants: { team_courses: "own" },
    text: defineMessage({ defaultMessage: "The teams' first, second and third runners have courses of their own.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "ocsb",
    doc: "b",
    section: "A.5.3.1.1",
    how: "organiser",
    text: defineMessage({ defaultMessage: "In the junior and open categories a mass start, with variations that even out inside the team.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "collecting",
    doc: "v",
    section: "2.4.4",
    how: "set",
    wants: { penalty_seconds: "0" },
    text: defineMessage({ defaultMessage: "The team starts together, and its time is its last finisher's.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "collecting",
    doc: "v",
    section: "2.4.4",
    how: "set",
    text: defineMessage({ defaultMessage: "Everybody takes the compulsory controls in order; any one member takes each of the others.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "collecting",
    doc: "v",
    section: "2.4.4",
    how: "organiser",
    text: defineMessage({ defaultMessage: "5 to 12 compulsory controls, lettered on the map, and the same map for every member.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "collecting",
    doc: "b",
    section: "A.5.3",
    how: "checked",
    championship: true,
    text: defineMessage({ defaultMessage: "At the championship, line-ups are in 2 hours before the zero time.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "v",
    section: "2.4.2",
    how: "set",
    text: defineMessage({ defaultMessage: "The members run one after another, and every team runs every leg.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "v",
    section: "7",
    how: "organiser",
    text: defineMessage({ defaultMessage: "Line-ups are in by 20:00 the day before, or by a later time the race names.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "v",
    section: "8.4",
    how: "set",
    text: defineMessage({ defaultMessage: "The combinations are shared out by a draw and kept off the public pages until the race is over.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "v",
    section: "21.2.3",
    how: "set",
    text: defineMessage({ defaultMessage: "Teams level on time are placed in the order their last runners finished; a finish judge decides where it is close.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "v",
    section: "21.2.5",
    how: "set",
    wants: { penalty_seconds: "0" },
    text: defineMessage({ defaultMessage: "One member without a result leaves the team without one.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "b",
    section: "A.5.1",
    how: "set",
    championship: true,
    text: defineMessage({ defaultMessage: "The championships' categories, with their age limits and sums.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "b",
    section: "A.5.3",
    how: "checked",
    championship: true,
    text: defineMessage({ defaultMessage: "At the championships, line-ups are in 2 hours before the zero time.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "b",
    section: "A.5.3.2",
    how: "organiser",
    championship: true,
    text: defineMessage({ defaultMessage: "A championship relay has to be run with combinations.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "6.10, 12.15",
    how: "checked",
    text: defineMessage({ defaultMessage: "A sprint relay team is four, at least two of them women, and a woman runs the first leg and the last.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "9.12",
    how: "checked",
    asks: ["line_up_minutes"],
    text: defineMessage({ defaultMessage: "Teams and running orders do not change in the last two hours before the start. The IOF asks it at championships and the World Cup.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "16.6",
    how: "set",
    text: defineMessage({ defaultMessage: "Controls are combined differently for the teams, and every team runs the same course in total.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "22.11",
    how: "organiser",
    text: defineMessage({ defaultMessage: "The changeover is by touch, in the changeover area.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "24.5",
    how: "set",
    text: defineMessage({ defaultMessage: "The results name the runners in running order, with their leg times.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "24.7",
    how: "set",
    text: defineMessage({ defaultMessage: "Teams are placed in the order their last runners finish.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "24.8",
    how: "set",
    text: defineMessage({ defaultMessage: "Where later legs are restarted together, those teams are placed by their summed times, after the teams that changed over.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
  {
    form: "relay",
    doc: "iof",
    section: "24.11, 24.12",
    how: "organiser",
    text: defineMessage({ defaultMessage: "Mixed teams, and a federation's second team, have no place at championships and the World Cup.", description: "A rule of a rulebook, in our own words, on the rules page" }),
  },
];

/** A competition's settings, whoever holds them: a form being filled in, or a template. */
export interface Answers {
  schema: EventSchemaOption;
  values: Record<string, string>;
  rounds: Pick<FormRound, "own">[];
  /** Its first day, which says what edition a race that chose none was run under. */
  day?: string;
}

/** What a setting is, for the competition and for every round that answers for itself. */
function saidOf({ schema, values, rounds }: Answers, key: string): string[] {
  const field = schema.config.find((f) => f.key === key);
  const whole = values[key] || (field ? defaultText(field) : "");
  return [whole, ...rounds.map((round) => round.own[key] ?? "").filter((own) => own !== "")];
}

/** A setting of each round, its own or the competition's; of the competition where there are none. */
function ofRounds(answers: Answers, key: string): string[] {
  const [whole] = saidOf(answers, key);
  return answers.rounds.length > 0 ? answers.rounds.map((round) => round.own[key] || whole) : [whole];
}

/** The form a competition is run in; `null` for one no rulebook describes. */
export function raceForm(answers: Answers): FormId | null {
  const is = (key: string, value: string) => saidOf(answers, key).includes(value);
  // Stages side by side: a mikrosprint.
  if (is("rounds_overlap", "true")) return null;
  const [teams] = saidOf(answers, "use_teams");
  if (teams === "relay") return "relay";
  if (teams === "collect") return "collecting";
  if (teams === "sum") return is("team_courses", "own") && is("team_individual", "no") ? "ocsb" : "team_sum";
  const kinds = answers.rounds.map((round) => round.own.kind);
  if (kinds.includes("knockout")) return "knockout";
  return kinds.includes("qualification") ? "finals" : "individual";
}

/** The rulebooks covering a form. */
export const booksOf = (form: FormId) =>
  (Object.keys(BOOKS) as BookId[]).filter((book) => BOOKS[book].editions.some((edition) => edition.sets[form]));

/**
 * The edition a race is measured by: the one whose rule set it chose; else the newest in force on
 * its day, up to the current one, so a race long over is not held to a book written after it.
 */
export function editionOf(answers: Answers, book: BookId): Edition {
  const { editions, current } = BOOKS[book];
  const rules = answers.values[answers.schema.rule_sets?.key ?? ""];
  const chosen = editions.find((edition) => Object.values(edition.sets).includes(rules));
  if (chosen) return chosen;
  const upTo = editions.slice(0, editions.findIndex((edition) => edition.year === current) + 1);
  return upTo.filter((edition) => !answers.day || edition.from <= answers.day).at(-1) ?? upTo[0];
}

/** What a rulebook's edition says of a form. */
export const provisionsOf = (form: FormId, book: BookId, { year }: Edition) =>
  PROVISIONS.filter(
    (p) => p.form === form && DOCUMENTS[p.doc].book === book && (p.since ?? year) <= year && year <= (p.until ?? year),
  );

/** The same, less what is asked of championships only. */
const asked = (answers: Answers, form: FormId, book: BookId) =>
  provisionsOf(form, book, editionOf(answers, book)).filter(
    (p) => !p.championship && (p.of ?? ofWhom(answers)) === ofWhom(answers),
  );

const ofWhom = (answers: Answers) => (answers.values.level === "masters" ? "masters" : "others");

/** The rule set whose values a race is compared with. */
const setOf = (answers: Answers, form: FormId, { sets }: Edition) => (ofWhom(answers) === "masters" ? sets.masters : undefined) ?? sets[form] ?? "";

/** The settings, by key, that are not as a rulebook has them for this form. */
export function departures(answers: Answers, form: FormId, book: BookId): string[] {
  const set = answers.schema.rule_sets?.sets[setOf(answers, form, editionOf(answers, book))];
  const out = new Set<string>();
  for (const p of asked(answers, form, book)) {
    for (const key of p.asks ?? []) if (saidOf(answers, key).some((said) => said !== String(set?.[key]))) out.add(key);
    for (const [key, wanted] of Object.entries(p.wants ?? {})) if (saidOf(answers, key).some((said) => said !== wanted)) out.add(key);
  }
  return [...out];
}

/** Whether a form's rules need to know the distance, by `books`. */
export const needsDistance = (answers: Answers, form: FormId, books: BookId[]) =>
  books.some((book) => asked(answers, form, book).some((p) => p.needs?.includes("distance")));

/** Whether some round does not say its distance, which the rules of `books` need. */
export const distanceMissing = (answers: Answers, form: FormId, books: BookId[]) =>
  needsDistance(answers, form, books) && ofRounds(answers, "distance").some((said) => said === "" || said === "none");

/** Minutes a national ranked race allows where it announces nothing, and a regional one (V 11.8). */
const LIMITS: Record<string, string> = { ultra: "300", long: "180", shortened: "180", middle: "90", sprint: "60" };
const REGIONAL_LIMIT = "120";
/** A night race has none of its own there, being of any length; its championship is planned as a long one (`B A.3.6`). */
const NIGHT_CHAMPIONSHIP_LIMIT = "180";

/** Where a level of race belongs, and whose rules it is run by; none, the organiser's own. */
export const LEVELS: Record<string, { region: "other" | "hungary" | "international"; book?: BookId }> = {
  club: { region: "other" },
  unranked: { region: "hungary" },
  regional: { region: "hungary", book: "mtfsz" },
  national: { region: "hungary", book: "mtfsz" },
  championship: { region: "hungary", book: "mtfsz" },
  wre: { region: "international", book: "iof" },
  continental: { region: "international", book: "iof" },
  world: { region: "international", book: "iof" },
  masters: { region: "international", book: "iof" },
};

/** Whether a level's runners come from everywhere, so that no country's register is of use. A world
 * ranking race is somebody's national one as well. */
const isAbroad = (level: string | undefined) => ["continental", "world", "masters"].includes(level ?? "");

/** Whether a race's elite classes go to the IOF's world ranking. */
export const inWorldRanking = (config: Record<string, unknown> | undefined) =>
  ["wre", "continental", "world"].includes(String(config?.level)) || config?.world_ranking === true;

/** Whether the rulebook a level is run by says anything of the race's form. */
export function formKnown(answers: Answers): boolean {
  const { level } = answers.values;
  const book = LEVELS[level]?.book;
  const form = raceForm(answers);
  if (!book) return true;
  return form !== null && Boolean(editionOf(answers, book).sets[form]);
}

/**
 * Whether a template can be run at a level. A championship's is for its own level and nothing else.
 * The national championships are the ones the Bajnoki rendszer names, so nothing general goes beside
 * them, but an organisation's own saved for one; the World Cup and the other regions' championships
 * have none, and take the general ones. A race in no ranking takes any other; one in
 * a ranking, nothing made for none (a training, a mikrosprint), nor the collecting team (V 2.4.4),
 * and in a Hungarian one no knock-out sprint, which the world ranking has.
 */
export function fitsLevel(schema: EventSchemaOption, preset: Preset, level: string): boolean {
  if (preset.id === EMPTY_PRESET) return true;
  const own = preset.config?.level === undefined ? undefined : String(preset.config.level);
  // A county's schools may run in a regional ranking or in none (V 2.5.4).
  if (preset.championship === "county_od") return level === "unranked" || level === "regional";
  if (preset.championship) return level === own;
  if (level === "championship") return Boolean(preset.org) && own === "championship";
  const book = LEVELS[level]?.book;
  if (!book) return true;
  if (own !== undefined && LEVELS[own]?.book !== book) return false;
  const answers = templateAnswers(schema, preset);
  // Cards that go round, runs that count twice: a training, a promotional race.
  if (saidOf(answers, "cards_tied").includes("false") || saidOf(answers, "several_runs").includes("true")) return false;
  const form = raceForm(answers);
  if (form === null || form === "ocsb" || form === "collecting") return false;
  if (form === "team_sum") return book === "mtfsz";
  // Named once by the MTFSZ, for its map's scale (V 10.1): how one is run only the IOF says.
  if (form === "knockout" && book === "mtfsz") return false;
  // The World Masters have neither (IOF 3.7).
  return level !== "masters" || (form !== "knockout" && form !== "relay");
}

/** The rule set a level's race is run by. */
function rulesOf(answers: Answers): string {
  const { level } = answers.values;
  const book = LEVELS[level]?.book;
  if (!book) return OWN_RULES;
  const edition = editionOf(answers, book);
  const form = raceForm(answers) ?? "individual";
  if (level === "championship" && edition.championship) return edition.championship;
  if (level === "masters") return edition.sets.masters ?? OWN_RULES;
  return edition.sets[form] ?? edition.sets.individual ?? OWN_RULES;
}

/** The organiser's own rules, which is no rulebook's (`multiday/rules.rs`). */
export const OWN_RULES = "club";

/** Each round's time limit by the race's level and the round's distance, by round; empty, none. */
function limitsOf(answers: Answers): string[] {
  const { level } = answers.values;
  const form = raceForm(answers);
  return ofRounds(answers, "distance").map((distance) => {
    if (level === "regional") return REGIONAL_LIMIT;
    // One in no ranking is run by the same table, so that nobody has to think of it.
    if (!form || !["unranked", "national", "championship"].includes(level)) return "";
    if (form === "relay") return "90";
    if (distance === "night" && level === "championship") return NIGHT_CHAMPIONSHIP_LIMIT;
    return form === "team_sum" || form === "ocsb" || form === "collecting" ? "180" : (LIMITS[distance] ?? "");
  });
}

/** The time limit that follows for the whole race, where its rounds agree on one. */
export function limitOf(answers: Answers): string | undefined {
  const limits = new Set(limitsOf(answers));
  return limits.size === 1 ? [...limits][0] || undefined : undefined;
}

/** Whether a night stage of a national race has no time limit, which only its organiser can say. */
export function limitMissing(answers: Answers): boolean {
  if (answers.values.level !== "national") return false;
  const limits = ofRounds(answers, "time_limit_minutes");
  return ofRounds(answers, "distance").some((distance, i) => distance === "night" && !Number(limits[i]));
}

/**
 * **The time limit is not asked.** It follows from the distance in Hungary (V 11.8), and
 * elsewhere few have one, so only a training asks; any race says one that was changed.
 */
const LIMIT = ["time_limit_minutes", "time_limit_rule"];

/** The templates nobody makes a wrong control cost seconds in. */
const PLAIN = new Set([
  "individual_one_round", "individual_multi_day", "individual_qualification_final",
  "individual_knockout_sprint", "team_summed_times", "relay_combinations", "team_collecting_controls",
]);

/** The settings a race made from a template does not speak of until one is changed. */
export function quietIn(preset: Preset | undefined): Set<string> {
  if (preset?.id === EMPTY_PRESET || preset?.id === "individual_training") return new Set();
  return new Set([...LIMIT, ...(PLAIN.has(preset?.id ?? "") ? ["penalty_seconds"] : [])]);
}

/** What a rulebook leaves to whoever runs the race; a championship, nothing. */
const LEFT_OPEN_BELOW = ["team_size", "line_up_minutes", "restart", "ko_gap_minutes"];

/**
 * The settings a race run by a rulebook still has to decide, so that nothing else need be said
 * while it is as the rules and the template have it; nothing, where no rulebook settles any.
 */
export function leftOpen(answers: Answers, championship: boolean): Set<string> | undefined {
  const book = LEVELS[answers.values.level]?.book;
  if (!book || !formKnown(answers)) return undefined;
  if (championship) return new Set();
  // Finals are what a qualification is for; any other stages may add up or not.
  const form = raceForm(answers);
  // The IOF leaves how a final is filled to each event, but for the World Masters.
  const finals = form === "finals" && book === "iof" && answers.values.level !== "masters" ? ["heat_size", "heat_count", "finals_rule", "final_size", "final_places", "unplaced"] : [];
  return new Set([...LEFT_OPEN_BELOW, ...finals, ...(form === "individual" ? ["overall"] : [])]);
}

/**
 * **What a setting would be had nobody changed it**: what follows from the race's level and
 * distances, else the template's — for the race, or for one round, whose place in the template is
 * its place in the race. The one measure of what differs, for a race being made and one made.
 */
export function expected(answers: Asked<Pick<FormRound, "own"> & { id: string }> & Answers, preset: Preset | undefined) {
  const { schema, values, rounds } = answers;
  const key = schema.rule_sets?.key;
  const limits = limitsOf(answers);
  return (field: ConfigField, roundId?: string): string => {
    if (field.key === key) return rulesOf(answers);
    if (field.key === "registers" && isAbroad(values.level)) return "";
    const limit = field.key === "time_limit_minutes";
    const at = roundId === undefined ? -1 : rounds.findIndex((round) => round.id === roundId);
    if (limit && limits[at]) return limits[at];
    const own = preset?.stages?.[at]?.settings?.[field.key];
    if (own !== undefined && own !== null) return answerText(own);
    return ruled(field, schema, values) ?? (limit ? limitOf(answers) : undefined) ?? baseValue(preset, field);
  };
}

/** A race's settings as a form holds them, with the rounds they are asked of. */
export interface Asked<R extends Pick<FormRound, "own"> & { id: string }> {
  values: Record<string, string>;
  rounds: R[];
}

/**
 * A setting given to every round: the competition's where they agree, else each round's own. A
 * round with none, beside a competition that has one, says so: blank would follow it.
 */
export function spread<R extends Pick<FormRound, "own"> & { id: string }>(asked: Asked<R>, key: string, said: string[], otherwise: string): Asked<R> {
  const same = new Set(said).size === 1;
  return {
    values: { ...asked.values, [key]: same ? said[0] : otherwise },
    rounds: asked.rounds.map((round, i) => {
      const { [key]: _was, ...own } = round.own;
      return { ...round, own: same || (said[i] === "" && !Number(otherwise)) ? own : { ...own, [key]: said[i] || "0" } };
    }),
  };
}

/**
 * **What follows from a change**: the rule set from the race's level and form, the time limits from
 * its level and distances. Only what was as it followed before; what somebody set for themselves
 * stays. `template`: what a setting is where no rule speaks of it.
 */
export function follow<R extends Pick<FormRound, "own"> & { id: string }>(
  schema: EventSchemaOption,
  before: Asked<R>,
  after: Asked<R>,
  template: (field: ConfigField) => string,
): Asked<R> {
  const was: Answers = { schema, ...before };
  let next = after;
  const key = schema.rule_sets?.key;
  if (key && (after.values[key] ?? OWN_RULES) === rulesOf(was)) {
    next = { ...next, values: withRules(schema, after.values, rulesOf({ schema, ...after }), template) };
  }
  // What a race is as well goes with a level that cannot be it.
  for (const also of schema.config.filter((f) => f.key !== "level" && ASKED_ABOVE.has(f.key))) {
    if (next.values[also.key] === "true" && !isAsked(also, { schema, values: next.values })) {
      next = { ...next, values: { ...next.values, [also.key]: "false" } };
    }
  }
  // A national register knows nobody at a championship of nations.
  const registers = schema.config.find((f) => f.key === "registers");
  if (registers && isAbroad(before.values.level) !== isAbroad(next.values.level)) {
    const usual = (level: string) => (isAbroad(level) ? "" : template(registers));
    if ((next.values.registers ?? usual(before.values.level)) === usual(before.values.level)) {
      next = { ...next, values: { ...next.values, registers: usual(next.values.level) } };
    }
  }
  const limits = limitsOf({ schema, ...next });
  const wasLimits = limitsOf(was);
  const held = ofRounds({ schema, ...next }, "time_limit_minutes");
  const said = held.map((limit, i) => {
    const at = next.rounds.length > 0 ? before.rounds.findIndex((round) => round.id === next.rounds[i].id) : 0;
    // A stage stores no limit as 0.
    return at < 0 || (Number(limit) ? limit : "") === (wasLimits[at] ?? "") ? limits[i] : limit;
  });
  const field = schema.config.find((f) => f.key === "time_limit_minutes");
  return field && said.some((limit, i) => limit !== held[i]) ? spread(next, field.key, said, template(field)) : next;
}

/** A template as the competition made from it would start. */
export function templateAnswers(schema: EventSchemaOption, preset: Preset): Answers {
  return {
    schema,
    values: withOwnRules(schema, presetBase(preset, schema), (key) => preset.config?.[key] !== undefined),
    rounds: (preset.stages ?? []).map((stage) => ({
      own: Object.fromEntries(Object.entries(stage.settings ?? {}).map(([key, value]) => [key, String(value)])),
    })),
  };
}
