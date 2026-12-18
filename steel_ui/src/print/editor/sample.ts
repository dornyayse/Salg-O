/**
 * A made-up card read, for the editor's preview.
 *
 * Deliberately awkward where a real one is awkward: a name with an ampersand in it, a
 * charged run, a punch that answered nothing owed, and legs that are not all the same
 * length. A preview against tidy data is a preview that agrees with any template.
 */

import { qrDataUri } from "@/lib/qr";

import type { SlipData } from "../render";

export const SAMPLE: SlipData = {
  event: { name: "Spring Cup", date: "2026-08-15", password: "b2bmqfh8" },
  competitor: { name: "Nagy & Tóth Anna", club: "Salgótarjáni DSE", team: "Dornyay A" },
  class: { name: "M21" },
  // Filled in, because the awkward case for a template author is the round being *there*:
  // an empty one takes no room and needs no thought, and a template that has never been
  // seen with a round in it is a template nobody has judged the spacing of.
  stage: { name: "Final" },
  result: {
    place: "3",
    time: "6:27",
    headline: "6:27",
    status: "OK",
    // A charged run, so an author sees both halves of it: what they did and what it cost.
    penalties: "1",
    penalty_time: "0:30",
    finished: "12",
  },
  card: "203456",
  started_at: "10:37:54",
  finished_at: "10:44:21",
  printed_at: "2026-08-15 10:44",
  // A real code, so the preview shows the square somebody will be holding rather than a gap
  // where it goes. It points at an event that does not exist — this is the editor, and the
  // only thing being judged here is where it sits on the paper.
  qr: [
    {
      image: qrDataUri("https://steel.example.org/r/sample/c1"),
      caption: "https://steel.example.org/r/sample/c1",
      link: "https://steel.example.org/r/sample/c1",
    },
  ],
  splits: [
    { order: "1", control: "31", split: "0:42", elapsed: "0:42" },
    { order: "2", control: "32", split: "1:03", elapsed: "1:45" },
    { order: "+", control: "108", split: "0:27", elapsed: "2:12" },
    { order: "3", control: "33", split: "1:44", elapsed: "3:56" },
  ],
};

/** The same read with nothing optional in it, for judging what disappears. */
export const SAMPLE_BARE: SlipData = {
  ...SAMPLE,
  stage: { name: "" },
  competitor: { ...SAMPLE.competitor, club: "", team: "" },
  event: { ...SAMPLE.event, password: "" },
  result: { ...SAMPLE.result, place: "", time: "", headline: "Hiba", status: "Hiba", penalties: "", penalty_time: "" },
  qr: [],
  splits: [],
};
