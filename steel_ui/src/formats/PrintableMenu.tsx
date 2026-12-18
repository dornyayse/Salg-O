import { Link } from "@tanstack/react-router";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/menu";

import { useFormatHost } from "./context";
import { sheetKey, type PrintableSheetLink } from "./sheets";

/**
 * The sheets this race can hand out, and where each one lives.
 *
 * # Why the format lists them and this menu does not
 *
 * Which stages exist, and which of them have legs worth printing, is one format's shape and
 * no other's: a mikrosprint has a qualification and a final with a course each, and an
 * overall that is two numbers added together with no legs of its own. A menu that worked
 * that out for itself would either be guessing or would be carrying the words
 * "qualification" and "final" — one format's vocabulary in something all of them share. So
 * the menu is generic and the list is not; it arrives through `FormatDefinition`.
 *
 * `params` is for what the *page* knows and the list cannot: on a series the sheets are the
 * same three whichever round is open, and which round that is has to travel with the link —
 * onto the sheets that say they are of one round, and no further.
 *
 * # Why it navigates rather than opening a tab
 *
 * A second tab is the obvious thing and is unavailable where half of this runs. The desktop
 * window refuses every `window.open` but the sign-in handoff (`on_new_window` in
 * `steel_app`), and an Android webview has no second window at all — so `target="_blank"`
 * is a link that does nothing on two of the four surfaces and works on the two nobody was
 * worried about. An ordinary navigation works on all four, and a browser can still
 * middle-click it into a tab.
 */
export function PrintableMenu({
  sheets,
  params,
}: {
  sheets: PrintableSheetLink[];
  /** Carried onto every link — a series' round, and nothing else so far. */
  params?: Record<string, string>;
}) {
  const { event, t } = useFormatHost();

  if (sheets.length === 0) return null;

  const item = (sheet: PrintableSheetLink) => (
    <DropdownMenuItem key={sheetKey(sheet)} asChild>
      <Link
        to="/events/$eventId/print"
        params={{ eventId: event.id }}
        search={{
          stage: sheet.stage,
          ...(sheet.splits ? { splits: true } : {}),
          // Only onto the sheets that are of one round. An overall carrying a round id is a
          // link that says something the paper does not.
          ...(sheet.perRound ? params : {}),
        }}
      >
        {t(sheet.label)}
      </Link>
    </DropdownMenuItem>
  );

  const results = sheets.filter((sheet) => !sheet.splits);
  const splits = sheets.filter((sheet) => sheet.splits);

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button type="button" size="sm" variant="outline">
          {t("Printable")}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {results.map(item)}
        {/* Only between the two kinds, so a format with no split sheets does not get a rule
            under the last item pointing at nothing. */}
        {results.length > 0 && splits.length > 0 ? <DropdownMenuSeparator /> : null}
        {splits.map(item)}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
