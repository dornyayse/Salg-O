import type { RoundDoc } from "../roundAnswers";

/** What happened to a stage on the day, put right for every card in it. Lists, one entry a word. */
export const CORRECTIONS = [
  { key: "void_controls", label: "Controls taken out", hint: "31 45" },
  { key: "replacement_controls", label: "Replacement controls", hint: "31=131" },
  { key: "clock_offsets", label: "Station clock corrections", hint: "31:-12" },
  { key: "neutralised_legs", label: "Neutralised legs", hint: "45-46" },
] as const;

/** How many of them a stage has. */
export const correctionsOf = (round: RoundDoc | undefined) =>
  CORRECTIONS.reduce((sum, { key }) => sum + (Array.isArray(round?.[key]) ? (round[key] as unknown[]).length : 0), 0);
