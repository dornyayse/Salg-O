import type { PublicRowData } from "./ResultsBoard";

/** One member of a team on a board — `steel_formats::multiday::teams::team_rows`. */
export interface PublicTeamMember {
  competitor_id?: string;
  name?: string;
  class_id?: string;
  place_in_team?: number;
  status?: string;
  time_seconds?: number | null;
  counts?: boolean;
  /** A relay: the team's time and place when this leg was over. */
  after_seconds?: number | null;
  after_place?: number | null;
  restarted?: boolean;
}

export interface PublicTeam {
  id?: string;
  name?: string;
  club?: string;
  bib?: string;
  class_id?: string;
  status?: string;
  /** Null for a team without a result. */
  place?: number | null;
  time_seconds?: number | null;
  diff_seconds?: number | null;
  counted?: number;
  finished?: number;
  size?: number;
  complete?: boolean;
  /** A collecting team's controls nobody has been to, of those everybody home could have. */
  missing?: string[];
  restarted?: boolean;
  members?: PublicTeamMember[];
}

/** Whether the board's result is the teams', rather than a table beside the runners'. */
export const isTeamRace = (form?: string) => form === "sum" || form === "collect" || form === "relay";

/**
 * Teams as rows of an ordinary board, their runners where a club stands — what the television and
 * the printed sheet draw, which know rows and not teams. Anything else is left as it is.
 */
export function teamsAsRows<V extends { classes?: { id?: string }[]; rows?: PublicRowData[]; teams?: PublicTeam[]; team_form?: string }>(view: V): V {
  if (!isTeamRace(view.team_form) || !view.teams?.length) return view;
  return {
    ...view,
    // The places' own categories hold runners, never a team.
    classes: view.classes?.filter((c) => view.teams?.some((team) => team.class_id === c.id)),
    rows: view.teams.map((team) => ({
      competitor_id: team.id,
      class_id: team.class_id,
      name: team.name,
      club: (team.members ?? []).map((m) => m.name).join(", "),
      place: team.place,
      status: team.status,
      time_seconds: team.time_seconds,
      diff_seconds: team.diff_seconds,
      splits: [],
    })) as PublicRowData[],
  };
}
