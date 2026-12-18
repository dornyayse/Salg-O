import { useEffect } from "react";

import type { PublicEvent } from "@/api/publicEvents";

/**
 * A public race's (or organisation's) description and preview tags on its own page — the same
 * words steel_online writes into the shell it serves for them (`race_head` in
 * `steel_online/src/seo.rs`), so the page a crawler renders says what the page it fetched
 * said. Hungarian, as the site's head is.
 *
 * Set on the document rather than through the route's `head`: the first load hydrates from
 * the served shell without running route loaders, so a `head` fed by one never sees the race.
 * The tags it changed are put back when the page goes. The title is `usePageTitle`'s.
 */
export function useRaceHead(event: PublicEvent | null | undefined, page: "info" | "results") {
  const words = event && event.visibility === "public" ? raceWords(event, page) : null;
  useDocumentHead(words ? { ...words, noindex: Boolean(event?.demo) } : null);
}

/**
 * An organisation's description and preview tags, as steel_online writes them (`org_head` in
 * `steel_online/src/seo.rs`).
 */
export function useOrgHead(org: { name: string; description?: string | null } | null | undefined) {
  const own = org?.description?.trim() ?? "";
  useDocumentHead(
    org
      ? {
          title: `${org.name} · Salg-O`,
          description: own
            ? `${[...own].slice(0, 240).join("")} — versenyek, eredmények és rajtlisták a Salg-O-n.`
            : `${org.name} versenyei, eredményei és rajtlistái a Salg-O-n.`,
        }
      : null,
  );
}

/** A switched-on profile's words, as steel_online writes them (`person_head`). */
export function usePersonHead(person: { name: string; bio: string; enabled: boolean } | null | undefined) {
  const own = person?.bio.trim() ?? "";
  useDocumentHead(
    person?.enabled
      ? {
          title: `${person.name} · Salg-O`,
          description: own
            ? [...own].slice(0, 240).join("")
            : `${person.name} profilja a Salg-O-n: az általa szervezett versenyek és egyesületei.`,
        }
      : null,
  );
}

/** Sets a page's description and preview tags on the document, and puts them back after. */
function useDocumentHead(head: { title: string; description: string; noindex?: boolean } | null) {
  const title = head?.title;
  const description = head?.description;
  const noindex = Boolean(head?.noindex);
  useEffect(() => {
    if (!description || !title) return;
    const restore: (() => void)[] = [];
    const set = (attribute: "name" | "property", key: string, content: string) => {
      let tag = document.head.querySelector<HTMLMetaElement>(`meta[${attribute}="${key}"]`);
      if (tag) {
        const before = tag.content;
        const kept = tag;
        restore.push(() => (kept.content = before));
      } else {
        tag = document.createElement("meta");
        tag.setAttribute(attribute, key);
        document.head.appendChild(tag);
        const added = tag;
        restore.push(() => added.remove());
      }
      tag.content = content;
    };
    set("name", "description", description);
    set("property", "og:title", title);
    set("property", "og:description", description);
    set("name", "twitter:title", title);
    set("name", "twitter:description", description);
    if (noindex) set("name", "robots", "noindex");
    return () => restore.reverse().forEach((undo) => undo());
  }, [description, title, noindex]);
}

const MONTHS = [
  "január", "február", "március", "április", "május", "június",
  "július", "augusztus", "szeptember", "október", "november", "december",
];

function hungarianDay(iso: string): string {
  const [y, m, d] = iso.split("-");
  const month = MONTHS[Number(m) - 1];
  return month && d ? `${y}. ${month} ${Number(d)}.` : iso;
}

function raceWords(event: PublicEvent, page: "info" | "results") {
  const first = event.days?.first ?? event.date ?? null;
  const last = event.days?.last ?? first;
  const when = first ? (last && last !== first ? `${hungarianDay(first)} – ${hungarianDay(last)}` : hungarianDay(first)) : null;
  const organisers = (event.organisers ?? []).map((o) => o.name).join(", ");
  const title =
    page === "results"
      ? `${event.name} – eredmények · Salg-O`
      : when
        ? `${event.name} · ${when} · Salg-O`
        : `${event.name} · Salg-O`;
  let description = page === "results" ? `${event.name} eredményei, rajtlistái és részidői` : `${event.name}: tájfutóverseny`;
  if (when) description += `, ${when}`;
  // A Hungarian date ends in its own full stop.
  if (!description.endsWith(".")) description += ".";
  if (organisers) description += ` Rendező: ${organisers}.`;
  if (page === "info") description += " Eredmények, rajtlisták és részidők a Salg-O-n.";
  return { title, description };
}
