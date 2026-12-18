import { defineMessage, type IntlShape, type MessageDescriptor } from "react-intl";

/**
 * **The starting templates in the reader's language.** The server holds each under one name
 * (`steel_event::presets::starting`), which is what is shown of one an administrator has edited
 * (`updated_at`), and of one this build does not know.
 */
export const PRESET_TEXT: Record<string, { name: MessageDescriptor; about: MessageDescriptor }> = {
  individual_one_round: {
    name: defineMessage({ defaultMessage: "Single race", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "One stage, one result.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_multi_day: {
    name: defineMessage({ defaultMessage: "Multi-stage race", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Two stages or more, in a day or over several, with results by the stage and overall.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_qualification_final: {
    name: defineMessage({ defaultMessage: "Qualification and final", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Categories are divided into heats after the entries close; the finals (A, B, C…) are made from the results.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_knockout_sprint: {
    name: defineMessage({ defaultMessage: "Knock-out sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Qualification in three heats, then quarter-finals of six, semi-finals and the final, in one day.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_mikrosprint: {
    name: defineMessage({ defaultMessage: "Mikrosprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Qualification and final side by side, with no start list: the clock starts in the start box, and a wrong control in the final costs 30 seconds.", description: "What a template for creating a race makes, on its card" }),
  },
  team_summed_times: {
    name: defineMessage({ defaultMessage: "Team race, times added up", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Everybody has a start time and the team's times are added up. There is an individual result as well.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_combinations: {
    name: defineMessage({ defaultMessage: "Relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "The team runs one after another, on combined courses. The championships' categories are at hand.", description: "What a template for creating a race makes, on its card" }),
  },
  team_collecting_controls: {
    name: defineMessage({ defaultMessage: "Collecting team race", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "The team starts together and shares out the free controls; the last one home is its time.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_training: {
    name: defineMessage({ defaultMessage: "Training race", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "A training or a club race, with the register of runners and no start list: everybody runs with their own SI card.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_promotional: {
    name: defineMessage({ defaultMessage: "Promotional race", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "At schools or in World Orienteering Week: a few SI cards go round the runners, and whose run it was is said at card reading.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_uob: {
    name: defineMessage({ defaultMessage: "Hungarian Championships, masters ultra long (UOB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Ultra long distance for the masters classes.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_hob: {
    name: defineMessage({ defaultMessage: "Hungarian Championships, long distance (HOB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "One stage, long distance.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_kob: {
    name: defineMessage({ defaultMessage: "Hungarian Championships, middle distance (KOB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "One stage, middle distance.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_eob: {
    name: defineMessage({ defaultMessage: "Hungarian Championships, night (ÉOB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "One stage in the dark. Set the start by the sunset.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_rob: {
    name: defineMessage({ defaultMessage: "Hungarian Championships, sprint (ROB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Qualification in the morning, final in the afternoon. Men from 70 and women from 55 go straight to the final.", description: "What a template for creating a race makes, on its card" }),
  },
  team_championship_ocsb: {
    name: defineMessage({ defaultMessage: "Hungarian Team Championships (OCSB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "A mass start, a course each for the first, second and third runners, times added up, and team results alone.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_ovb: {
    name: defineMessage({ defaultMessage: "Hungarian Relay Championships (OVB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Relays of three, on combined courses.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_oevb: {
    name: defineMessage({ defaultMessage: "Hungarian Club Relay Championships (OEVB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Relays of five, four and three, each age group on its own leg.", description: "What a template for creating a race makes, on its card" }),
  },
  team_championship_pcsb: {
    name: defineMessage({ defaultMessage: "Hungarian Collecting Team Championships (PCSB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "The team starts together and shares out the free controls.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_orvb: {
    name: defineMessage({ defaultMessage: "Hungarian Sprint Relay Championships (ORVB)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Sprint relay: woman, man, man, woman; teams of three in the masters classes.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_od: {
    name: defineMessage({ defaultMessage: "Hungarian School Championships (OD)", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "A sprint on the first day, a shortened race on the second. The school relay is a race of its own.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_county_od: {
    name: defineMessage({ defaultMessage: "Hungarian county school championships", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "One stage, a shortened race, in the age groups of the school championships. It can be run over another distance.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_eyoc_sprint: {
    name: defineMessage({ defaultMessage: "EYOC sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Youth Championships: one race, a minute apart.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_eyoc_long: {
    name: defineMessage({ defaultMessage: "EYOC long distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Youth Championships: one race, two minutes apart.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_eyoc_relay: {
    name: defineMessage({ defaultMessage: "EYOC relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Youth Championships: national teams of three.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_jwoc_sprint: {
    name: defineMessage({ defaultMessage: "JWOC sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Junior World Championships: one race, a minute apart.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_jwoc_middle: {
    name: defineMessage({ defaultMessage: "JWOC middle distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Junior World Championships: one race, two minutes apart.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_jwoc_long: {
    name: defineMessage({ defaultMessage: "JWOC long distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Junior World Championships: one race, two minutes apart.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_jwoc_relay: {
    name: defineMessage({ defaultMessage: "JWOC relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Junior World Championships: teams of three.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_jwoc_sprint_relay: {
    name: defineMessage({ defaultMessage: "JWOC sprint relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "Junior World Championships: teams of four, a woman first and last.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_eoc_sprint: {
    name: defineMessage({ defaultMessage: "EOC sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Championships: three heats, the first 15 of each in the final.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_eoc_knockout: {
    name: defineMessage({ defaultMessage: "EOC knock-out sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Championships: three heats, then heats of six.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_eoc_middle: {
    name: defineMessage({ defaultMessage: "EOC middle distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Championships: three heats, the first 20 of each in the final.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_eoc_long: {
    name: defineMessage({ defaultMessage: "EOC long distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Championships: one race, three minutes apart.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_eoc_relay: {
    name: defineMessage({ defaultMessage: "EOC relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Championships: teams of three.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_eoc_sprint_relay: {
    name: defineMessage({ defaultMessage: "EOC sprint relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "European Championships: teams of four, a woman first and last.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_woc_sprint: {
    name: defineMessage({ defaultMessage: "WOC sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Championships: three heats, the first 15 of each in the final.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_woc_knockout: {
    name: defineMessage({ defaultMessage: "WOC knock-out sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Championships: three heats, then heats of six.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_woc_middle: {
    name: defineMessage({ defaultMessage: "WOC middle distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Championships: three heats, the first 15 of each in the final.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_woc_long: {
    name: defineMessage({ defaultMessage: "WOC long distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Championships: one race, three minutes apart.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_woc_relay: {
    name: defineMessage({ defaultMessage: "WOC relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Championships: teams of three.", description: "What a template for creating a race makes, on its card" }),
  },
  relay_championship_woc_sprint_relay: {
    name: defineMessage({ defaultMessage: "WOC sprint relay", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Championships: teams of four, a woman first and last.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_wmoc_sprint: {
    name: defineMessage({ defaultMessage: "WMOC sprint", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Masters Championships: heats of 80 at most, and finals from A down.", description: "What a template for creating a race makes, on its card" }),
  },
  individual_championship_wmoc_forest: {
    name: defineMessage({ defaultMessage: "WMOC middle and long distance", description: "Name of a template for creating a race" }),
    about: defineMessage({ defaultMessage: "World Masters Championships: one qualification for both, and runners move between the finals from the middle to the long.", description: "What a template for creating a race makes, on its card" }),
  },
};

/** What the templates call their stages, by the name the server has, in either language. */
const STAGES: Record<string, MessageDescriptor> = {
  "Verseny": defineMessage({ defaultMessage: "Race", description: "Name a stage is given when a race is made from a template" }),
  "Race": defineMessage({ defaultMessage: "Race", description: "Name a stage is given when a race is made from a template" }),
  "Váltó": defineMessage({ defaultMessage: "Relay", description: "Name a stage is given when a race is made from a template" }),
  "Relay": defineMessage({ defaultMessage: "Relay", description: "Name a stage is given when a race is made from a template" }),
  "Selejtező": defineMessage({ defaultMessage: "Qualification", description: "Name a stage is given when a race is made from a template" }),
  "Qualification": defineMessage({ defaultMessage: "Qualification", description: "Name a stage is given when a race is made from a template" }),
  "Döntő": defineMessage({ defaultMessage: "Final", description: "Name a stage is given when a race is made from a template" }),
  "Final": defineMessage({ defaultMessage: "Final", description: "Name a stage is given when a race is made from a template" }),
  "Negyeddöntő": defineMessage({ defaultMessage: "Quarter-finals", description: "Name a stage is given when a race is made from a template" }),
  "Quarter-finals": defineMessage({ defaultMessage: "Quarter-finals", description: "Name a stage is given when a race is made from a template" }),
  "Elődöntő": defineMessage({ defaultMessage: "Semi-finals", description: "Name a stage is given when a race is made from a template" }),
  "Semi-finals": defineMessage({ defaultMessage: "Semi-finals", description: "Name a stage is given when a race is made from a template" }),
  "Középtávú döntő": defineMessage({ defaultMessage: "Middle final", description: "Name a stage is given when a race is made from a template" }),
  "Middle final": defineMessage({ defaultMessage: "Middle final", description: "Name a stage is given when a race is made from a template" }),
  "Hosszútávú döntő": defineMessage({ defaultMessage: "Long final", description: "Name a stage is given when a race is made from a template" }),
  "Long final": defineMessage({ defaultMessage: "Long final", description: "Name a stage is given when a race is made from a template" }),
};

/** A template's stage as the race made from it calls it: `1. nap` and `1. forduló` by their number. */
export function stageName(intl: IntlShape, name: string): string {
  const known = STAGES[name];
  if (known) return intl.formatMessage(known);
  const numbered = /^(\d+)\. (nap|forduló)$/.exec(name);
  if (!numbered) return name;
  return numbered[2] === "nap"
    ? intl.formatMessage({ defaultMessage: "Day {n}", description: "Name a stage is given when a race of several days is made from a template" }, { n: numbered[1] })
    : intl.formatMessage({ defaultMessage: "Stage {n}", description: "Suggested name of a stage added while creating a competition" }, { n: numbered[1] });
}
