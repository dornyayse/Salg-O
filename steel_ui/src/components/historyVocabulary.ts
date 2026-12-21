import { useMemo } from "react";
import { defineMessages, useIntl } from "react-intl";

import type { Vocabulary } from "@/lib/historyDiff";

/**
 * **The names the history gives fields**, so a change reads "Kategória: Női 21 → Női 35"
 * rather than "category_id: …". The fields every format's entries, classes, courses, card reads
 * and an event's settings carry; a field not named here is shown by its key, which is still
 * true, only plainer.
 */
const FIELDS = defineMessages({
  name: { defaultMessage: "Name", description: "History field: a name" },
  first_name: { defaultMessage: "First name", description: "History field: a runner's first name" },
  last_name: { defaultMessage: "Last name", description: "History field: a runner's last name" },
  category_id: { defaultMessage: "Class", description: "History field: an entry's class" },
  categories: { defaultMessage: "Classes", description: "History field: the classes collection" },
  course_id: { defaultMessage: "Course", description: "History field: a class's or entry's course" },
  courses: { defaultMessage: "Courses", description: "History field: the courses collection" },
  competitor_id: { defaultMessage: "Runner", description: "History field: whose a card read is" },
  competitors: { defaultMessage: "Entries", description: "History field: the entries collection" },
  club: { defaultMessage: "Club", description: "History field: a runner's club" },
  si_card: { defaultMessage: "SI card", description: "History field: a runner's SI card number" },
  bib: { defaultMessage: "Bib", description: "History field: a runner's start number" },
  start_minute: { defaultMessage: "Start minute", description: "History field: a runner's start minute" },
  start_offset_seconds: { defaultMessage: "Start time", description: "History field: a runner's start time" },
  status: { defaultMessage: "Status", description: "History field: a runner's status" },
  vacant: { defaultMessage: "Vacant place", description: "History field: whether an entry is a vacant place" },
  birth_year: { defaultMessage: "Year of birth", description: "History field: a runner's year of birth" },
  register_id: { defaultMessage: "Register id", description: "History field: a runner's federation register id" },
  team_id: { defaultMessage: "Team", description: "History field: a runner's team" },
  stage_id: { defaultMessage: "Round", description: "History field: which round a card read is in" },
  in_results: { defaultMessage: "Counts in results", description: "History field: whether a card read is the run's result" },
  controls: { defaultMessage: "Controls", description: "History field: a course's controls" },
  length: { defaultMessage: "Length", description: "History field: a course's length" },
  climb: { defaultMessage: "Climb", description: "History field: a course's climb" },
  draw_seed: { defaultMessage: "Draw seed", description: "History field: the number the start draw is made from" },
  registers: { defaultMessage: "Registers", description: "History field: the federation registers an event uses" },
  several_days: { defaultMessage: "Several days", description: "History field: whether an event runs over several days" },
  start_date: { defaultMessage: "Date", description: "History field: an event's date" },
  public_password: { defaultMessage: "Results password", description: "History field: the password that opens public results" },
  public_passwords: { defaultMessage: "Results passwords", description: "History field: the passwords that open public results" },
  visibility: { defaultMessage: "Visibility", description: "History field: who can see an event" },
  preset: { defaultMessage: "Preset", description: "History field: an event's preset" },
  columns: { defaultMessage: "Columns", description: "History field: which columns a table shows" },
  "@order": { defaultMessage: "order", description: "History field: the order of a table's columns" },
  card_number: { defaultMessage: "Card number", description: "History field: a card read's card number" },
  punches: { defaultMessage: "Punches", description: "History field: the punches of a card read" },
  control: { defaultMessage: "Control", description: "History field: the control code of one punch" },
  timestamp: { defaultMessage: "Time", description: "History field: the time of one punch" },
  by_card: { defaultMessage: "Card", description: "History field: the card a start check was made by" },
  card: { defaultMessage: "Card", description: "History field: a card seen at the start that belongs to no runner" },
  at: { defaultMessage: "At", description: "History field: when a start check or an unknown card was recorded" },
  times: { defaultMessage: "Times seen", description: "History field: how many times an unknown card was seen at the start" },
  category_ids: { defaultMessage: "Classes", description: "History field: the classes a course is for" },
  length_m: { defaultMessage: "Length (m)", description: "History field: a course's length in metres" },
  climb_m: { defaultMessage: "Climb (m)", description: "History field: a course's climb in metres" },
  data_source: { defaultMessage: "Source", description: "History field: where an entry came from — an entry system, a register" },
  person_id: { defaultMessage: "Person id", description: "History field: a runner's identifier in an imported list" },
  migrated_version: { defaultMessage: "Event version", description: "History field: the version an event's data was last updated to" },
  migrations: { defaultMessage: "Updates applied", description: "History field: the updates applied to an event's data" },
  demo_keep: { defaultMessage: "Kept as a demo", description: "History field: a demo race seen in use, so not deleted after a week" },
  noticed_at: { defaultMessage: "Last seen in use", description: "History field: when a demo race was last seen being used" },
  links: { defaultMessage: "Links", description: "History field: the links on a race's page" },
  info: { defaultMessage: "Race information", description: "History field: a race's public information — venues, entry periods" },
  documents: { defaultMessage: "Documents", description: "History field: the documents on a race's page" },
  organisers: { defaultMessage: "Organisers", description: "History field: the clubs putting a race on" },
  members: { defaultMessage: "Members", description: "History field: who has a role in a race" },
  org_grants: { defaultMessage: "Club access", description: "History field: clubs given a role in a race" },
  days: { defaultMessage: "Days", description: "History field: the first and last day a race runs" },
  active_stage: { defaultMessage: "Current round", description: "History field: the round a race is on now" },
});

/**
 * **One record of a collection, by its kind** — what a history title calls the thing that was
 * added, changed or removed: "Induló", "Kategória". A collection not named here is called by
 * its plural field name, or its key.
 */
const RECORDS = defineMessages({
  competitors: { defaultMessage: "Entry", description: "History: one record of the entries (a runner entered)" },
  entrants: { defaultMessage: "Entry", description: "History: one record of a format's entrants" },
  runners: { defaultMessage: "Runner", description: "History: one record of a relay's runners" },
  categories: { defaultMessage: "Class", description: "History: one class" },
  courses: { defaultMessage: "Course", description: "History: one course" },
  stages: { defaultMessage: "Round", description: "History: one round of a series" },
  teams: { defaultMessage: "Team", description: "History: one team" },
  start_rows: { defaultMessage: "Start row", description: "History: one start row" },
  start_list: { defaultMessage: "Start list entry", description: "History: one row of a start list" },
  finish_orders: { defaultMessage: "Finish order", description: "History: the order the judge gave runners on the same second" },
  start_checks: { defaultMessage: "Start check", description: "History: one runner ticked off at the start" },
  public_notes: { defaultMessage: "Public note", description: "History: one public note" },
  start_lanes: { defaultMessage: "Start lane", description: "History: one lane of the start, the classes one person ticks off" },
  start_strangers: { defaultMessage: "Unknown card at the start", description: "History: a card punched at the start that matched nobody" },
});

const WORDS = defineMessages({
  shown: { defaultMessage: "shown", description: "History value: a column is shown" },
  hidden: { defaultMessage: "hidden", description: "History value: a column is hidden" },
  true: { defaultMessage: "yes", description: "History value: a setting turned on" },
  false: { defaultMessage: "no", description: "History value: a setting turned off" },
  public: { defaultMessage: "public", description: "History value: an event visible to all" },
  private: { defaultMessage: "private", description: "History value: an event visible to members" },
  started: { defaultMessage: "started", description: "History value: a start check — the runner started" },
  dns: { defaultMessage: "did not start", description: "History value: a start check — the runner did not start" },
  late: { defaultMessage: "started late", description: "History value: a start check — the runner started late" },
});

/** What one record of `collection` is called, for a history title. */
export function useRecordName(): (collection: string) => string {
  const intl = useIntl();
  return useMemo(
    () => (collection) =>
      collection in RECORDS
        ? intl.formatMessage(RECORDS[collection as keyof typeof RECORDS])
        : collection in FIELDS
          ? intl.formatMessage(FIELDS[collection as keyof typeof FIELDS])
          : collection,
    [intl],
  );
}

/** The history's vocabulary in the reader's language; `names` turns ids into what they name. */
export function useHistoryVocabulary(names: Map<string, string>): Vocabulary {
  const intl = useIntl();
  return useMemo(
    () => ({
      field: (key) => (key in FIELDS ? intl.formatMessage(FIELDS[key as keyof typeof FIELDS]) : null),
      word: (value) => (value in WORDS ? intl.formatMessage(WORDS[value as keyof typeof WORDS]) : null),
      id: (value) => names.get(value) ?? null,
      items: (count) =>
        intl.formatMessage(
          { id: "Q5sDy1", defaultMessage: "{count, plural, one {# item} other {# items}}", description: "History value: a list, by how many it holds" },
          { count },
        ),
      unset: intl.formatMessage({ defaultMessage: "default", description: "History value: a setting not set, so its default applies" }),
      reordered: intl.formatMessage({ defaultMessage: "reordered", description: "History graph detail: a list kept its items in another order" }),
      movedBefore: (item, before) =>
        intl.formatMessage(
          { defaultMessage: "{item} moved before {before}", description: "History graph detail: one item of a list moved" },
          { item, before },
        ),
      movedToEnd: (item) =>
        intl.formatMessage({ defaultMessage: "{item} moved to the end", description: "History graph detail: one item of a list moved last" }, { item }),
      moment: (iso) => {
        const at = new Date(iso);
        return Number.isNaN(at.getTime()) ? iso : intl.formatDate(at, { dateStyle: "medium", timeStyle: "short" });
      },
    }),
    [intl, names],
  );
}

const BROWSERS: Record<string, string> = {
  chrome: "Chrome",
  edge: "Edge",
  firefox: "Firefox",
  safari: "Safari",
  samsung: "Samsung Internet",
};
const SYSTEMS: Record<string, string> = {
  windows: "Windows",
  macos: "macOS",
  linux: "Linux",
  android: "Android",
  ios: "iOS",
};

/**
 * **A device code as words** — `app/windows` → "Windows-alkalmazás", `web/chrome/android` →
 * "Chrome · Android", `venue/safari/ios` → "Safari · iOS · a helyszíni gépen át". Product and
 * system names stay as they are in every language. `null` for no code, or one this build does
 * not know the shape of.
 */
export function useDeviceLabel(): (code: string | undefined) => string | null {
  const intl = useIntl();
  return useMemo(
    () => (code) => {
      if (!code) return null;
      const [kind, first, second] = code.split("/");
      if (kind === "app") {
        const system = SYSTEMS[first ?? ""] ?? first ?? "";
        return intl.formatMessage(
          { defaultMessage: "{system} app", description: "History: a change made in the Salg-O app on this system" },
          { system },
        );
      }
      if (kind !== "web" && kind !== "venue") return null;
      const parts = [BROWSERS[first ?? ""], SYSTEMS[second ?? ""]].filter(Boolean);
      if (kind === "venue")
        parts.push(intl.formatMessage({ defaultMessage: "through the venue machine", description: "History: a change made in a browser reaching a machine at the venue" }));
      return parts.length
        ? parts.join(" · ")
        : intl.formatMessage({ defaultMessage: "browser", description: "History: a change made in a browser nobody could name" });
    },
    [intl],
  );
}
