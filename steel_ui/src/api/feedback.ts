import axios from "axios";

import { getFirebaseAuth } from "@/firebase";
import { environment } from "@/lib/environment";

import { accountToken, cloudBase } from "./client";

/**
 * Bug reports and feature requests — mirrors `steel_event::feedback`, `docs/FEEDBACK.md`.
 *
 * **Always to the cloud**, like pairing and for the same reason: the token that writes to
 * the tracker is on one server, and a machine's own `/api` has no such route. A bare axios
 * rather than `apis.online`, because nobody has to be signed in to send one.
 */
export const FEEDBACK_PATH = "/api/feedback";

export type ReportKind = "bug" | "feature";

export interface Screenshot {
  /** `image/png`, `image/jpeg` or `image/webp`. */
  type: string;
  /** Base64, no `data:` prefix. */
  data: string;
}

export interface Report {
  kind: ReportKind;
  title: string;
  description: string;
  email?: string;
  screenshots: Screenshot[];
  /** The trap: a box no person sees. */
  website: string;
}

export interface Sent {
  /** The ticket's number, `SALG-12`. Absent when the trap was sprung. */
  id: string | null;
  /** Where it is readable once it is approved. */
  url: string | null;
}

/** What the server checks too (`feedback.rs`); here so the form can say so before sending. */
export const TITLE_AT_MOST = 200;
export const DESCRIPTION_AT_MOST = 10_000;
export const SCREENSHOTS_AT_MOST = 3;
export const SCREENSHOT_BYTES_AT_MOST = 2 * 1024 * 1024;
export const SCREENSHOT_TYPES = ["image/png", "image/jpeg", "image/webp"];

/** Whether this deployment takes reports: it answers only where it has a tracker to file in. */
export async function reportsAreTaken(): Promise<boolean> {
  try {
    const base = await cloudBase();
    const { data } = await axios.get<{ open?: boolean }>(`${base}${FEEDBACK_PATH}`, { timeout: 8_000 });
    return data?.open === true;
  } catch {
    return false;
  }
}

/** What the page knows of where it is, for whoever reads the report. Never a secret. */
function context(from?: string): Record<string, string> {
  const out: Record<string, string> = { environment: environment() };
  if (typeof __APP_VERSION__ === "string") out.version = __APP_VERSION__;
  if (from) out.page = from.slice(0, 300);
  if (typeof navigator !== "undefined") {
    out.language = navigator.language;
    out.browser = navigator.userAgent.slice(0, 300);
  }
  if (typeof window !== "undefined") out.window = `${window.innerWidth}x${window.innerHeight}`;
  return out;
}

/**
 * Sends a report. Signed in, it says who sent it — the account's own token, never a venue
 * passphrase's, which the cloud would refuse as a broken one.
 */
export async function sendReport(report: Report, from?: string): Promise<Sent> {
  const base = await cloudBase();
  const user = getFirebaseAuth()?.currentUser;
  const token = user ? await accountToken(user).catch(() => null) : null;
  const { data } = await axios.post<Sent>(
    `${base}${FEEDBACK_PATH}`,
    { ...report, context: context(from) },
    { timeout: 60_000, headers: token ? { Authorization: `Bearer ${token}` } : {} },
  );
  return data;
}
