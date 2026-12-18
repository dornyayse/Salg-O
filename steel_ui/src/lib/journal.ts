/**
 * What this tab did on an event, for replaying a race day afterwards: which tab and device it
 * is, where it went, what was pressed and typed, and what a station handed it. The server
 * journals every request itself; this is what only the page knows. Sent every ten seconds,
 * and when the tab is hidden, to the event's journal (`steel_event::journal`). How the two
 * become a test is `docs/REPLAYING_AN_EVENT.md`.
 *
 * Nothing typed into a password field, or anything under `data-journal="off"`, is recorded.
 */
import { eventOf } from "@/lib/eventPath";
import { stationMode } from "@/api/stationMode";
import { environment } from "@/lib/environment";
import { hexId } from "@/lib/randomId";

/** The tab's id — the `X-Steel-Client` every request carries, so the two halves join. */
let client: string | null = null;
export function journalClient(): string {
  if (client) return client;
  try {
    client = sessionStorage.getItem("steel.journal.client");
  } catch {
    // No storage: a fresh id for this page's life is still one tab.
  }
  if (!client || !/^[A-Za-z0-9-]{8,40}$/.test(client)) {
    client = hexId().slice(0, 16);
    try {
      sessionStorage.setItem("steel.journal.client", client);
    } catch {
      // As above.
    }
  }
  return client;
}

type Entry = Record<string, unknown> & { kind: string };

const pending = new Map<string, Entry[]>();
/** Events this tab has described itself to, since it opened. */
const introduced = new Set<string>();
let started = false;
let seq = 0;
const MAX_PENDING = 600;

function here(): string {
  return location.pathname + location.search;
}

/** What device this is, once per event — the replay's browser context is made from it. */
function session(): Entry {
  return {
    kind: "session",
    environment: environment(),
    version: typeof __APP_VERSION__ === "string" ? __APP_VERSION__ : null,
    viewport: { width: innerWidth, height: innerHeight },
    dpr: devicePixelRatio,
    touch: navigator.maxTouchPoints > 0,
    user_agent: navigator.userAgent,
    language: navigator.language,
    time_zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    station_mode: stationMode(),
  };
}

/**
 * One line of the journal, about the event the page is showing unless `event` says otherwise.
 * A page about no event records nothing: the journal is an event's.
 */
export function journal(kind: string, data: Record<string, unknown> = {}, event?: string): void {
  if (!started) return;
  const key = event ?? eventOf(location.pathname);
  if (!key) return;
  let entries = pending.get(key);
  if (!entries) pending.set(key, (entries = []));
  if (!introduced.has(key)) {
    introduced.add(key);
    entries.push({ ...session(), t: Date.now(), seq: seq++, path: here() });
  }
  if (entries.length >= MAX_PENDING) return;
  entries.push({ ...data, kind, t: Date.now(), seq: seq++, path: here() });
}

/** One report. `leaving` means the page is going and the report must outlive it. */
type Send = (event: string, body: { client: string; entries: Entry[] }, leaving: boolean) => void;

function flush(send: Send, leaving = false) {
  for (const [event, entries] of pending) {
    if (entries.length === 0) continue;
    // The server takes 300 a report; a browser lets an unloading page send 64 KB in all, so
    // the last report goes in smaller pieces and the newest first.
    const size = leaving ? 60 : 300;
    const chunks: Entry[][] = [];
    for (let i = 0; i < entries.length; i += size) chunks.push(entries.slice(i, i + size));
    if (leaving) chunks.reverse();
    for (const chunk of chunks) send(event, { client: journalClient(), entries: chunk }, leaving);
  }
  pending.clear();
}

/**
 * Where an event's requests last went and with what credential, per handle in the request's
 * path — so the report sent as a page unloads, which cannot wait for a token or ask where the
 * event is, goes where the rest did and says who sent it.
 */
const routes = new Map<string, { base: string; authorization: string | null }>();
export function rememberRoute(url: string | undefined, base: string | undefined, authorization: string | null) {
  const match = /^\/api\/events\/([^/?#]+)/.exec(url ?? "");
  if (match) routes.set(decodeURIComponent(match[1]), { base: base ?? "", authorization });
}
export function journalRoute(event: string) {
  return routes.get(event) ?? null;
}

const PRESSABLE = [
  "button",
  "a[href]",
  "summary",
  "select",
  "input[type=checkbox]",
  "input[type=radio]",
  "input[type=submit]",
  ...["button", "link", "menuitem", "menuitemradio", "menuitemcheckbox", "tab", "radio", "checkbox", "switch", "option", "combobox", "row", "gridcell"].map(
    (role) => `[role=${role}]`,
  ),
].join(",");

function text(element: Element | null | undefined, max = 80): string {
  return (element?.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, max);
}

/** What a person would call it — what `getByRole(…, { name })` finds it by. */
function nameOf(element: Element): string {
  const label = element.getAttribute("aria-label");
  if (label) return label.trim().slice(0, 80);
  const by = element.getAttribute("aria-labelledby");
  if (by) {
    const named = by
      .split(/\s+/)
      .map((id) => text(document.getElementById(id)))
      .join(" ")
      .trim();
    if (named) return named.slice(0, 80);
  }
  // A form's `<label for>` — on a picker's trigger as much as on a field.
  const labelled = (element as HTMLInputElement).labels?.[0];
  if (labelled) return text(labelled);
  if (element instanceof HTMLInputElement || element instanceof HTMLSelectElement || element instanceof HTMLTextAreaElement) {
    if ("placeholder" in element && element.placeholder) return element.placeholder.slice(0, 80);
    return element.name || element.id;
  }
  return text(element) || element.getAttribute("title") || "";
}

function roleOf(element: Element): string {
  const role = element.getAttribute("role");
  if (role) return role;
  const tag = element.tagName.toLowerCase();
  if (tag === "a") return "link";
  if (tag === "input") return (element as HTMLInputElement).type;
  return tag;
}

/** Where it was: the dialog it is in and the row it belongs to, which tell two "Edit"s apart. */
function contextOf(element: Element): Record<string, string> {
  const out: Record<string, string> = {};
  const dialog = element.closest("[role=dialog],[role=alertdialog]");
  if (dialog) {
    const by = dialog.getAttribute("aria-labelledby");
    out.dialog = (by && text(document.getElementById(by))) || dialog.getAttribute("aria-label") || text(dialog.querySelector("h1,h2,h3"));
  }
  const row = element.closest("tr,li,[role=row],[data-row-id]");
  if (row && row !== element) {
    const id = row.getAttribute("data-row-id");
    if (id) out.row_id = id;
    out.row = text(row, 100);
  }
  return out;
}

const silenced = (element: Element) =>
  Boolean(element.closest("[data-journal=off]")) ||
  (element instanceof HTMLInputElement && (element.type === "password" || element.type === "hidden")) ||
  /password|one-time-code/.test(element.getAttribute("autocomplete") ?? "");

function watchClicks() {
  document.addEventListener(
    "click",
    (e) => {
      const target = e.target instanceof Element ? e.target.closest(PRESSABLE) : null;
      if (!target || silenced(target)) return;
      const checked = target.getAttribute("aria-checked") ?? target.getAttribute("aria-pressed");
      journal("click", {
        role: roleOf(target),
        name: nameOf(target),
        ...(checked ? { checked } : {}),
        ...(target instanceof HTMLAnchorElement ? { href: target.getAttribute("href") } : {}),
        ...contextOf(target),
      });
    },
    { capture: true },
  );
}

/** Typing, recorded once it pauses: a search filters as it is typed, with no `change` until it loses focus. */
function watchTyping() {
  const timers = new WeakMap<Element, ReturnType<typeof setTimeout>>();
  const last = new WeakMap<Element, string>();
  const record = (field: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement) => {
    const value =
      field instanceof HTMLInputElement && field.type === "file"
        ? Array.from(field.files ?? [])
            .map((f) => `${f.name} (${f.size} B)`)
            .join(", ")
        : field instanceof HTMLInputElement && (field.type === "checkbox" || field.type === "radio")
          ? String(field.checked)
          : field.value;
    if (last.get(field) === value) return;
    last.set(field, value);
    journal("input", {
      role: roleOf(field),
      name: nameOf(field),
      value: value.slice(0, 200),
      ...contextOf(field),
    });
  };
  const handle = (e: Event, wait: number) => {
    const field = e.target;
    if (
      !(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement || field instanceof HTMLSelectElement) ||
      silenced(field)
    )
      return;
    clearTimeout(timers.get(field));
    timers.set(
      field,
      setTimeout(() => record(field), wait),
    );
  };
  document.addEventListener("input", (e) => handle(e, 700), { capture: true });
  document.addEventListener("change", (e) => handle(e, 0), { capture: true });
}

function watchErrors() {
  addEventListener("error", (e) => journal("error", { message: String(e.message).slice(0, 300), source: e.filename }));
  addEventListener("unhandledrejection", (e) =>
    journal("error", { message: String((e.reason as Error)?.message ?? e.reason).slice(0, 300) }),
  );
}

interface Router {
  subscribe(event: "onResolved", fn: (e: { toLocation: { href: string } }) => void): () => void;
}

/** Starts the journal, once per page. `send` delivers one report. */
export function startJournal(router: Router, send: Send): void {
  if (started || typeof window === "undefined") return;
  started = true;
  journal("nav", { to: here() });
  router.subscribe("onResolved", ({ toLocation }) => journal("nav", { to: toLocation.href }));
  watchClicks();
  watchTyping();
  watchErrors();
  setInterval(() => flush(send), 10_000);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") flush(send, true);
  });
  // A reload or a typed address unloads without the tab ever being hidden.
  addEventListener("pagehide", () => flush(send, true));
}
