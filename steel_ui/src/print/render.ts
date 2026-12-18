/**
 * The slip templates, rendered.
 *
 * A deliberately small language, because it is written by a club official in a text box on
 * a settings page and not by a programmer:
 *
 * * `{{a.b.c}}` — a value, looked up by path and **HTML-escaped**.
 * * `{{#each splits}} … {{/each}}` — a block repeated once per item, with the item's own
 *   fields available inside it as bare names.
 *
 * That is all of it. No conditionals, no expressions, no partials — a slip is a fixed
 * shape with somebody's numbers in it, and everything else is a feature that has to be
 * explained on the same page as "type your club's name here".
 *
 * # Escaping, and why it still matters
 *
 * Values are escaped even though the rendered HTML goes into an iframe with no
 * `allow-scripts`. Two reasons: a competitor called `Nagy & Tóth` should print as their
 * name rather than as a broken entity, and the sandbox should be the second line rather
 * than the only one. The **template** is not escaped — it is HTML on purpose, written by
 * an administrator.
 */

/** What a template is rendered against. Every field is already a string, ready to print. */
export interface SlipData {
  /** `password`: the password the results link opens with, for an event that has one. */
  event: { name: string; date: string; password?: string };
  /** `team`: the team they run for, where the competition has teams. */
  competitor: { name: string; club: string; team?: string };
  class: { name: string };
  /**
   * Which round of the event this run was — "Qualification", "Final" — or empty.
   *
   * Empty for a race that has one run each, where naming it would be a line saying the only
   * thing it could say. It is the format's own stage label, translated against the format's
   * catalogue, so a Hungarian slip says *Selejtező* rather than an English word among
   * Hungarian ones.
   *
   * A string rather than an id: a template places text, and "qualification" is not what
   * anybody should read off a till roll.
   */
  stage: { name: string };
  result: {
    place: string;
    time: string;
    status: string;
    /**
     * The one thing set large: the time, or on a run that has none the reason it has none.
     *
     * Decided here rather than in a template, because the template language has no
     * conditionals and this is the condition every slip needs. **A mispunch used to print a
     * blank line**: the largest thing on the paper was nothing at all, and the verdict was a
     * word in the small print below it — the wrong way round for the one runner who has to
     * be told something they did not expect.
     */
    headline: string;
    /** How many wrong controls were charged, or empty where nothing was. */
    penalties: string;
    /**
     * What they cost, as a duration — "1:00" for two at thirty seconds.
     *
     * Beside the count rather than instead of it, because they answer different questions:
     * the count is what the runner did, the time is what it did to their result. Empty
     * whenever `penalties` is, and worked out from the difference between the time the
     * clock gave and the time the results ranked — never from the punishment setting, which
     * the slip does not know and should not have to.
     */
    penalty_time: string;
    /**
     * How many in this class have a place so far, counting this runner if they have one —
     * "of how many" beside the place. Empty where the format says nothing.
     */
    finished: string;
  };
  /**
   * A warning about the card itself — a SIAC whose battery is low — or empty. A sentence
   * rather than a number: the runner reads it once, at the finish, and has to know what to do.
   */
  card_battery?: string;
  card: string;
  started_at: string;
  finished_at: string;
  printed_at: string;
  /**
   * One line per punch the card carried.
   *
   * `order` is the control's place in the course — "1", "2", "3" — or **"+"** for a punch
   * that answered nothing owed. A string rather than a number-or-null because the template
   * language has no conditionals on purpose: a slip is a fixed shape with somebody's
   * numbers in it, so the decision about what an extra punch looks like is made here, once,
   * and the template only ever places text.
   */
  splits: { order: string; control: string; split: string; elapsed: string }[];
  /**
   * The code that takes somebody to their own result, or nothing at all.
   *
   * `image` is the square already drawn, because the frame this prints in runs no scripts;
   * `caption` is the address without its scheme, for printing under the code; `link` is the
   * whole address, because a thermal printer is handed the **text** and draws the code
   * itself, and a code missing its `https://` is a code a phone offers to search for.
   *
   * A list of zero or one rather than an optional object, so a template can put it inside
   * `{{#each qr}}` and have the whole block — image, caption and the box around them —
   * disappear by itself when there is nothing to point at. A private race has no public
   * page, and an empty square on a till roll is worse than no square.
   */
  qr: { image: string; caption: string; link: string }[];
}

/** The five characters that would otherwise change the shape of the document. */
export function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/** `a.b.c` out of a nested object, as text. Missing is empty, never `undefined`. */
function lookup(scope: unknown, path: string): string {
  let at: unknown = scope;
  for (const part of path.split(".")) {
    if (at === null || typeof at !== "object") return "";
    at = (at as Record<string, unknown>)[part];
  }
  if (at === null || at === undefined) return "";
  if (typeof at === "object") return "";
  return String(at);
}

/** `{{#each name}} … {{/each}}`, non-greedy so two loops in one template stay two loops. */
const EACH = /\{\{#each\s+([\w.]+)\s*\}\}([\s\S]*?)\{\{\/each\}\}/g;
/** `{{ a.b }}` */
const VALUE = /\{\{\s*([\w.]+)\s*\}\}/g;

/** Fills the values in one stretch of template against one scope. */
function fill(template: string, scope: unknown, extra?: Record<string, unknown>): string {
  return template.replace(VALUE, (_match, path: string) => {
    // The item's own fields win inside a loop, so `{{control}}` means this row's control
    // rather than something of the same name higher up.
    if (extra) {
      const own = lookup(extra, path);
      if (own !== "") return escapeHtml(own);
    }
    return escapeHtml(lookup(scope, path));
  });
}

/**
 * Renders a template against one card read.
 *
 * Loops first, so a `{{control}}` inside `{{#each splits}}` is filled from its own row
 * rather than looked for — and never found — at the top level.
 */
export function renderTemplate(template: string, data: SlipData): string {
  const withLoops = template.replace(EACH, (_match, path: string, body: string) => {
    const list = path.split(".").reduce<unknown>(
      (at, part) =>
        at !== null && typeof at === "object"
          ? (at as Record<string, unknown>)[part]
          : undefined,
      data,
    );
    if (!Array.isArray(list)) return "";
    return list.map((item) => fill(body, data, item as Record<string, unknown>)).join("");
  });
  return fill(withLoops, data);
}
