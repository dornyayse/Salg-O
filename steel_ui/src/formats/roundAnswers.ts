import type { ConfigField } from "@/api/events";
import { answerText } from "@/api/presets";

/** A round's document, as much of it as its settings need. */
export interface RoundDoc {
  id?: string;
  name?: string;
  date?: string;
  day?: number;
  zero_time?: string;
  [key: string]: unknown;
}

/** What a round answers for itself among `fields`, as form text; one it leaves to the competition is absent. */
export function roundAnswers(round: RoundDoc, fields: ConfigField[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const field of fields) {
    const value = answerText(round[field.key]);
    if (value.trim() !== "") out[field.key] = value;
  }
  return out;
}

/** Form answers as the round stores them; an empty one is `null`, the competition's answer again. */
export function roundPatch(answers: Record<string, string>, fields: ConfigField[]): Record<string, unknown> {
  return Object.fromEntries(
    Object.entries(answers).map(([key, value]) => {
      const kind = fields.find((f) => f.key === key)?.kind;
      if (value.trim() === "") return [key, null];
      return [key, kind === "boolean" ? value === "true" : kind === "number" ? Number(value) : value];
    }),
  );
}
