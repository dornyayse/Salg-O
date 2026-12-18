import { useCallback } from "react";

import { useNavigate, useSearch } from "@tanstack/react-router";

/** Every day of the series, rather than one of them. */
export const ALL_STAGES = "";

/**
 * Which day of a series is being looked at.
 *
 * In the URL rather than in a screen's own state, for two reasons. A stage race is operated
 * one day at a time — the times being entered, the standings being checked and the chase
 * being drawn all belong to *a* day — and those are three separate pages here: state held in
 * one of them would be lost walking to the next, and three pickers that could disagree is
 * three chances to enter Tuesday's times into Monday. It also means "the standings after day
 * three" is a link somebody can send.
 *
 * Empty is every day, which is what the entry list and the class programme are about.
 */
export function useDay(): [string, (day: string) => void] {
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { day?: string };
  const day = typeof search.day === "string" ? search.day : ALL_STAGES;

  const setDay = useCallback(
    (wanted: string) => {
      void navigate({
        to: ".",
        // `replace`, so stepping through the days does not fill the history with them.
        replace: true,
        search: ((prev: Record<string, unknown>) => ({
          ...prev,
          day: wanted || undefined,
        })) as never,
      });
    },
    [navigate],
  );

  return [day, setDay];
}
