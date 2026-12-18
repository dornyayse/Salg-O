import type { ReactNode } from "react";
import {
  DumbbellIcon,
  MountainIcon,
  MoveRightIcon,
  TargetIcon,
  MoonIcon,
  GraduationCapIcon,
  Users2Icon,
  FlagIcon,
  AwardIcon,
  BanIcon,
  BookmarkIcon,
  CircleOffIcon,
  ClockIcon,
  EyeOffIcon,
  FileInputIcon,
  FileXIcon,
  GlobeIcon,
  KeyRoundIcon,
  LinkIcon,
  LockIcon,
  MapIcon,
  MapPinOffIcon,
  Repeat1Icon,
  RepeatIcon,
  SchoolIcon,
  ShuffleIcon,
  SigmaIcon,
  SquareDashedIcon,
  TagIcon,
  TagsIcon,
  TimerOffIcon,
  TrophyIcon,
  CalendarRangeIcon,
  SwordsIcon,
  ZapIcon,
  ArrowRightIcon,
  Layers2Icon,
  ArrowRightLeftIcon,
  UserIcon,
  UsersIcon,
  WaypointsIcon,
} from "lucide-react";

import mtfszLogo from "@/assets/mtfsz.png";

/** The federation's own mark, where a choice is the federation's: its register. */
export function MtfszLogo() {
  return <img src={mtfszLogo} alt="" className="size-5 shrink-0 object-contain" aria-hidden />;
}

const lucide = (Icon: typeof LockIcon) => <Icon className="size-4 shrink-0" aria-hidden />;

/**
 * The icon on one option card, by the group it is in and its value — the event's own choices,
 * the presets, and the settings a format asks as cards. Nothing for an option not listed, so a
 * format adding a setting gets cards without icons rather than wrong ones.
 */
const ICONS: Record<string, Record<string, () => ReactNode>> = {
  visibility: {
    private: () => lucide(EyeOffIcon),
    public: () => lucide(GlobeIcon),
    protected: () => lucide(KeyRoundIcon),
  },
  demo: { real: () => lucide(TrophyIcon) },
  preset: {
    empty: () => lucide(SquareDashedIcon),
    individual_one_round: () => lucide(FlagIcon),
    individual_championship_uob: () => lucide(MountainIcon),
    individual_championship_hob: () => lucide(MoveRightIcon),
    individual_championship_kob: () => lucide(TargetIcon),
    individual_championship_eob: () => lucide(MoonIcon),
    individual_championship_rob: () => lucide(ZapIcon),
    individual_championship_od: () => lucide(GraduationCapIcon),
    individual_championship_county_od: () => lucide(GraduationCapIcon),
    team_championship_pcsb: () => lucide(WaypointsIcon),
    relay_championship_ovb: () => lucide(ArrowRightLeftIcon),
    relay_championship_oevb: () => lucide(Users2Icon),
    relay_championship_orvb: () => lucide(ZapIcon),
    individual_training: () => lucide(DumbbellIcon),
    individual_promotional: () => lucide(SchoolIcon),
    individual_multi_day: () => lucide(CalendarRangeIcon),
    individual_qualification_final: () => lucide(TrophyIcon),
    individual_knockout_sprint: () => lucide(SwordsIcon),
    individual_mikrosprint: () => lucide(ZapIcon),
    team_summed_times: () => lucide(UsersIcon),
    team_championship_ocsb: () => lucide(AwardIcon),
    relay_combinations: () => lucide(ArrowRightLeftIcon),
    team_collecting_controls: () => lucide(WaypointsIcon),
  },
  rounds_overlap: { false: () => lucide(ArrowRightIcon), true: () => lucide(Layers2Icon) },
  use_teams: {
    false: () => lucide(UserIcon),
    true: () => lucide(UsersIcon),
    sum: () => lucide(SigmaIcon),
    collect: () => lucide(WaypointsIcon),
    relay: () => lucide(ArrowRightLeftIcon),
  },
  registers: { "": () => lucide(BanIcon), mtfsz: () => <MtfszLogo /> },
  use_start_times: { true: () => lucide(ClockIcon), false: () => lucide(TimerOffIcon) },
  use_maps: { true: () => lucide(MapIcon), false: () => lucide(MapPinOffIcon) },
  cards_tied: { true: () => lucide(LinkIcon), false: () => lucide(ShuffleIcon) },
  use_exchange: { true: () => lucide(FileInputIcon), false: () => lucide(FileXIcon) },
  counts: { true: () => lucide(SigmaIcon), false: () => lucide(CircleOffIcon) },
  several_categories: { false: () => lucide(TagIcon), true: () => lucide(TagsIcon) },
  several_runs: { false: () => lucide(Repeat1Icon), true: () => lucide(RepeatIcon) },
};

const RACES: Record<string, () => ReactNode> = {
  sprint: () => lucide(ZapIcon),
  middle: () => lucide(TargetIcon),
  long: () => lucide(MoveRightIcon),
  forest: () => lucide(MountainIcon),
  knockout: () => lucide(SwordsIcon),
  relay: () => lucide(ArrowRightLeftIcon),
  sprint_relay: () => lucide(ArrowRightLeftIcon),
};

export function optionIcon(group: string, value: string): ReactNode {
  const icon = ICONS[group]?.[value] ?? ICONS[group]?.[value.toLowerCase()];
  if (icon) return icon();
  // An IOF championship's race, by which race it is.
  const race = group === "preset" ? RACES[/_championship_[a-z]+_([a-z_]+)$/.exec(value)?.[1] ?? ""] : undefined;
  if (race) return race();
  // A preset somebody made: still a preset.
  if (group === "preset") return lucide(BookmarkIcon);
  return undefined;
}
