/** Segments where an event's handle goes that name a page or a list instead. */
const NOT_EVENTS = new Set(["public", "bin", "new"]);

/** The event a path is about — an id or a slug, the server takes either; `""` for none. */
export function eventOf(path: string): string {
  const match = /\/events\/([^/?#]+)/.exec(path);
  return match && !NOT_EVENTS.has(match[1]) ? decodeURIComponent(match[1]) : "";
}
