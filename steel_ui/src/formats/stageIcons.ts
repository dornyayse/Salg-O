import {
  ArrowLeftRightIcon,
  CalendarDaysIcon,
  CreditCardIcon,
  CrownIcon,
  FlagIcon,
  HouseIcon,
  ListOrderedIcon,
  type LucideIcon,
  MapIcon,
  MedalIcon,
  RouteIcon,
  Settings2Icon,
  Rows3Icon,
  TagsIcon,
  TimerIcon,
  TrophyIcon,
  UsersIcon,
  UsersRoundIcon,
} from "lucide-react";

/**
 * The rail's icons for the stages the formats have in common, by stage id — one vocabulary,
 * so "Classes" looks the same whichever format an event runs. A format hands this (or its
 * own) to the rail as `FormatDefinition.stageIcons`; the rail never decides what a stage is.
 */
export const STAGE_ICONS: Record<string, LucideIcon> = {
  home: HouseIcon,
  stages: CalendarDaysIcon,
  categories: TagsIcon,
  courses: RouteIcon,
  start_rows: Rows3Icon,
  maps: MapIcon,
  settings: Settings2Icon,
  competitors: UsersIcon,
  entrants: UsersIcon,
  teams: UsersRoundIcon,
  start_list: ListOrderedIcon,
  start_check: FlagIcon,
  chase_starts: TimerIcon,
  readouts: CreditCardIcon,
  results: TrophyIcon,
  standings: TrophyIcon,
  overall: MedalIcon,
  finals: CrownIcon,
  exchange: ArrowLeftRightIcon,
};
