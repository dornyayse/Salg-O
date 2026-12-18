/**
 * Which of the two things a stored template is.
 *
 * A slip is a document now (`docs/PRINT_TEMPLATES.md`), but a deployment may be holding a
 * template somebody wrote as HTML before there were documents, and those are **never
 * converted**: the conversion is lossy, and one that ran by itself would change the paper
 * handed out at every race on a server without anybody asking for it.
 *
 * So there are three answers and this module gives one of them, in one place, so the
 * printer, the preview and the editor cannot disagree about what they are looking at.
 */

import { defaultDoc, type DocWords, isSlipDoc, type SlipDoc } from "./doc.ts";

/** What the server holds for one event type. Mirrors `steel_event::PrintTemplate`. */
export interface StoredTemplate {
  html: string;
  doc?: unknown;
  /** False while this event type is still on the built-in default. */
  customised?: boolean;
}

export type Slip =
  | { kind: "doc"; doc: SlipDoc }
  | { kind: "html"; html: string };

/**
 * The built-in default is a **document**, and it lives here rather than on the server.
 *
 * The server's `DEFAULT_HTML` is what a client too old to read a document falls back to;
 * compiling a document is the frontend's job, so the frontend is where the default one is.
 * An uncustomised template is therefore recognised by `customised`, not by comparing its
 * HTML against a copy of the server's.
 */
export function slipOf(template: StoredTemplate, words?: DocWords): Slip {
  // The built-in one in the reader's language; a club's own says what the club wrote.
  if (template.customised === false) return { kind: "doc", doc: defaultDoc(words) };
  if (isSlipDoc(template.doc)) return { kind: "doc", doc: template.doc };
  return { kind: "html", html: template.html };
}
