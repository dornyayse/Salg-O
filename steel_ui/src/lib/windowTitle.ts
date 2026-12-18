import { useEffect } from "react";
import { insideTauri } from "@/lib/environment";
import { APP_NAME } from "@/lib/brand";

/**
 * The desktop window's title, following the page.
 *
 * Every window of this application used to be called "steel". With one window that is
 * fine — there is nothing to tell it apart from. With several open on several races it is
 * the whole problem: the taskbar shows a row of identical entries, alt-tab shows the same,
 * and the only way to find the race you meant is to bring each one forward and look at it.
 *
 * So the native title follows the page. It is not a second title to maintain: the page
 * already has one, in `<title>`, put there by the route (and, inside an event, by the
 * event shell, which is the only place that knows the race's name). This mirrors whatever
 * ends up there.
 *
 * # Why it watches rather than reads once
 *
 * The title is written by more than one thing — the router when the route changes, and
 * the event shell a moment later when the event's name arrives from the query. Reading it
 * on a schedule of our own would race with both, and the loser is a window still called
 * by the last page. Watching `<title>` means the last writer wins, whoever it is and
 * whenever it happens, which is exactly the rule that makes the window agree with the
 * screen.
 */
export function useNativeWindowTitle() {
  useEffect(() => {
    if (typeof document === "undefined") return;
    if (!insideTauri()) return;

    let cancelled = false;
    let last = "";

    const apply = (title: string) => {
      if (cancelled || !title || title === last) return;
      last = title;
      void (async () => {
        try {
          const { getCurrentWindow } = await import("@tauri-apps/api/window");
          if (!cancelled) await getCurrentWindow().setTitle(title);
        } catch {
          // A window that will not be renamed is still a usable window. This is a label,
          // and there is nothing for somebody running a race to do about it failing.
        }
      })();
    };

    apply(document.title);

    // `<title>` is replaced wholesale by the router rather than edited, so both the
    // element list and its text have to be watched.
    const observer = new MutationObserver(() => apply(document.title));
    observer.observe(document.head, { childList: true, subtree: true, characterData: true });

    return () => {
      cancelled = true;
      observer.disconnect();
    };
  }, []);
}

/** Which `usePageTitle` was set last, so only one of them ever re-asserts. */
let owner: symbol | null = null;

/**
 * Sets the page title from its parts, most specific first: `Mikro · Qualification · steel`.
 *
 * Empty parts are dropped, so a page that does not know its event yet says what it can
 * rather than showing a gap. The application's own name stays last, where a window
 * manager truncates it first and a person reads it least.
 *
 * **It holds the title, not only sets it.** A route's `head` is static English, and the
 * router writes it into `<title>` when it renders the head — which on a first load can be
 * after this effect ran, so a Hungarian page came up called "Events". So the title is
 * watched and put back whenever something else replaces it. Only the most recent caller
 * does that: two holding different titles would trade the element back and forth forever.
 */
export function usePageTitle(
  parts: Array<string | null | undefined | false>,
  /**
   * `"first"` for the front page, whose title *is* the application's — `steel – what it is`,
   * read as a name and a strapline rather than as a place inside it.
   */
  name: "first" | "last" = "last",
) {
  const kept = parts.filter((part): part is string => Boolean(part));
  const title = name === "first" ? [APP_NAME, kept.join(" · ")].filter(Boolean).join(" – ") : [...kept, APP_NAME].join(" · ");
  useEffect(() => {
    if (typeof document === "undefined") return;
    const me = Symbol("page title");
    owner = me;
    document.title = title;
    const observer = new MutationObserver(() => {
      if (owner === me && document.title !== title) document.title = title;
    });
    observer.observe(document.head, { childList: true, subtree: true, characterData: true });
    return () => {
      observer.disconnect();
      if (owner === me) owner = null;
    };
  }, [title]);
}
