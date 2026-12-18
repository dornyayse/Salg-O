# Setting a competition up: forms, splits, rule sets, draws, courses

The plan for how a competition is created and configured, checked against the MTFSZ
Versenyszabályzat 2026, the MTFSZ Bajnoki rendszer 2026 and the IOF Foot-O rules 2026, and what
of it is built. Section numbers below are those rulebooks' (`V` the Versenyszabályzat, `B` the
Bajnoki rendszer, `IOF`).

## Shape

- **Four forms in one format** (`multiday`): individual, summed team, relay, and the collecting
  team (*pontbegyűjtő*). The formats that were a relay, a qualification with finals and a mikrosprint
  are gone; an event still on one is moved when it is opened (`docs/EVENT_VERSIONS.md`).
- **A setting has a scope**: the competition's, or a stage's with the competition's answer as its
  default (`stage::option`), or a stage's own. One declaration in Rust (`ConfigField`) feeds the
  create screen, the optional steps, the table and the stage's page.
- **Where a value comes from**: the format's default, the template (preset), the rule set
  (`EventSchema::rule_sets`), the competition, the stage; the nearest wins. Choosing another rule
  set moves every answer nobody set by hand. Departing from a rule is marked and never blocked.
- **Rule sets carry a year** (`rules.rs`): a race keeps the edition it was run under.

**IOF 2027** (in force from 1 January 2027) is what a new race is run by, and one of 2026 can be moved to it. Of
what steel does it changes three things, each in `rules.rs` or `knockout.rs`: the masters' lower
long finals may start a minute apart (12.23), the classes from 85 up are placed in an only final
without a qualifying result (12.21), and in a knock-out sprint who has no place in a heat comes after
everybody who has one (24.15).

## Decisions about a runner

Out of one stage — a heat's referee, a jumped start's seconds — is `stage_decisions`
(`stage::decided`), made from a card read or from whoever is still out; the runner's other stages
stand. Why is `decision_reasons`, which the crew alone reads. The entry's own `status` is the whole
competition's. **A round that has been run is not dealt again**: what is decided afterwards of the one
before changes neither its heats nor its finals (`run` in the plan), unless asked (`again`).

## Two result files

`export_results` is the IOF XML **MTFSZ's system takes**, with its entry ids and race numbers; it was
accepted as it is and is not to change. `export_world_ranking` is for **IOF Eventor**, after the IOF's
*Import to IOF Eventor via IOF XML 3.0*: the classes of a world ranking event under the names they
have there, people by IOF id (`competitors.iof_id`, from the register), no race numbers, times with
their zone. Who has no IOF id is not in it (World Ranking Scheme Rules 9.1).

## The time limit

A stage's *versenyidő* is soft unless `time_limit_rule` is `hard`: a run over it keeps its result,
though the rulebooks take it away (`V 21.2.4`, `IOF 24.9`). What it is for is the crew: the readout
page says when each control can be collected (`stage::collect_controls`) — when everybody whose
course visits it is home or over the limit. A limit passed with a runner still out is not a control
to fetch but somebody to look for, and is shown apart.

## Rulebooks

**An organiser is asked the level of the race, never its rulebook** (`level`, `LevelPicker`): in
Hungary not ranked — where a new race opens (`OPENS_AT`) — regional, national or championship; internationally a WRE, a continental
championship, a world championship or cup, the masters; or other than either, asked last and behind a line. What follows from it is worked out in one place
(`rulebooks.ts`, `follow`): the rule set (`rules`, still a setting, under *Testreszabás*), the time
limit by distance (`V 11.8`; 120 minutes at a regional race), whether intervals are checked, and
whether there is a file for the world ranking. Only what was as it followed before is moved by a
change; what somebody set stays. **Only templates that can be run at the level are offered**
(`fitsLevel`): everything general where there is no ranking; in one, nothing made for none (a training,
a mikrosprint), nor the collecting team, nor a knock-out sprint in a Hungarian ranking. One that stops fitting gives way to the plain race. A
template says the level itself only when the page is opened on it.

**What is run beside a championship** is no part of it: a category says what it is to the race
(`standing`, `rules::SIDE`, `UNRANKED`) — its own, a side race the federation ranks as a race of its own
(`V`, annex 1), or in no ranking, the open ones and the D grade (`V 2.5.5`). A long, middle or sprint
championship is made with the eight usual ones (`rules::side_categories`) unless somebody unticks them,
and the federation's result list goes out whole or as the two races (`export_results`, `categories`).

**The IOF's championships are templates too** (`presets::starting`, `rules::iof_categories`): EOC and
EYOC at the continental level, WOC and JWOC at the world one, WMOC at the masters'. Each race is a
competition (`Appendix 7`: "each competition is a separate event"), with its classes, its start rows
where it is one race, and at a WOC or EOC its three heats. A level with several championships asks which
first (`Preset::series`); the World Cup, whose races the IOF chooses each year, and the other regions'
championships take the general templates beside them. Not followed: starting groups, quotas of a
federation, EYOC's team points, EOC's second result list.

**A draw nobody gave an interval** takes what the rules ask of each class (`start_list::usual_interval`),
2 minutes where they ask nothing, and sends a relay's teams off together. The continental, world and
masters' levels use no national register (`isAbroad`); a world ranking race does.

**Finals** beyond the MTFSZ's and the masters' (`splits.rs`): `heat_count`, so many heats whatever the
field (`3.6`); `finals_rule: places`, one final for the first `final_places` of each heat (`12.10`), then
the best of each `country` with nobody in it up to `final_countries`; and a stage with `finals_from:
final`, made from the final before it by moving runners up and down (`12.22`, `promote`), in that final's
order. Two stages share their finals' classes.

A starting template has its words in both languages (`presetText.ts`) until an administrator edits it;
its stages are named in the language of whoever makes the race. A script that names only a template gets
the answers of its rulebook.

**The summary of a race run by a rulebook says only what is left to decide** (`leftOpen`): nothing at
a championship, and below one the size of a team, its line-up's deadline, a relay's restart, the
overall result and the gap between knock-out heats. Every other sentence waits until its setting is
not as the rules and the template have it, and a changed setting no sentence speaks of is listed by
name. A race in no ranking is told in full, and so is one with no template (`Üres`) at any level.

**The time limit is not asked** (`quietIn`): in Hungary it follows each stage's distance by `V 11.8`,
a race in no ranking included, and elsewhere few races have one. Only a training says it, and any
race one that was changed. A night race has no default there: the championship starts at 180 minutes,
planned as it is like a long one, and a national race is asked. The stages' editor holds distance and
limit for each stage (`OF_A_STAGE`); an empty limit is the rules', which it shows. What a wrong control costs is
as quiet in the templates nobody changes it in.

**A county's championship** is a tick beside the level (`county_championship`): its form is the county's
to say (`B A.1`), so nothing follows from it, and most are run within a ranking race. The one the
rulebook describes, the county school championships (`A.8`), is a template in the regional ranking and
in none.

**A new race is run by the newest edition** (`BOOKS`, `current`): the IOF's of 2027, the MTFSZ's of 2026.

**Each national championship is a template** (`B A.2`, `Preset::championship`), offered at that level
alone and in place of the general ones: its distance, its stages, and **its categories**, which the
competition is made with (`rules::championship_documents`) — the rulebook's, by name, with who goes
straight to the final and how big a team is. The OCSB and the relays get a mass start row over all of
them. The senior sums go by `B A.5.2` (105, 125, 145, 165, 185, 205), as the races are entered; `A.5.1`
lists 135. A new edition of the Bajnoki rendszer is checked against those lists.

The public page `/rules` lists what is followed, by form: each rule in our own words with its
section, and whether steel does it, warns about it, or leaves it to the organiser. The list is
`steel_ui/src/lib/rulebooks.ts`, and what in a competition's settings differs from it is worked out
from the settings as they are, never stored.

- **A new edition** is, in this order: a rule set of its own in `rules.rs` and `multiday/mod.rs` (the
  old one stays); its entry in `BOOKS` with its provisions (`since`, `until`) and document; one
  `RuleEdition` in `steel_event/src/migrations.rs`. From then on it can be chosen and moved to. New
  races start on it only once `BOOKS[…].current` names it.
- **No race changes edition by itself.** `RuleEdition` is offered on the competition's data page,
  shows its plan first, leaves what was set by hand, and is undone as one act. A race already run is
  not offered it. One that chose no rule set is measured by the edition in force on its day.
- The documents are **linked, not hosted**: they are their publishers'. The IOF's link is the page
  where the current edition is.
- "Set up by", never "complies with": maps, terrain and officials are not in steel.

## Creating one

One page, `/events/new`: name, level, template, each stage's day, zero time and distance, **Létrehozás**; `?template=` opens it on one. A
template's id begins with whose result the race is (`individual_…`, `team_…`, `relay_…`,
`presets::starting`); what they were called before is in `presets::RENAMED`, for the events made then,
as is the one of two stages in a day, which the race of several stages took in. How many stages
that one has is asked in the summary itself (`CreateEventForm`, as it is of the empty one): a stage is
added under the list and removed from its line, and names that only count are counted again.
 **Testreszabás** opens the same
settings as optional steps (only those that apply) or as one table. There is no "save as template"
step; a competition is saved as a template from its settings.

## Its settings afterwards

`/settings` is the same text (`RaceSummary`, one component for both pages), the stages included: there
is no Stages page, and its address lands here. Level and template are behind **Módosítás**, every
question behind **Testreszabás**, one stage's own answers behind its ⋯. Who puts the race on, who sees
it, demo and slip are sentences under it (`EventFacts`).

**What differs from the template** is named at the top and marked where it is said, with what it was and
the way back. `expected` (`rulebooks.ts`) is the one measure, for both pages: what the level and the
distances bring is no difference, nor is a distance the template left open, nor how many stages there
are — but for a championship. Amber is a difference, red something missing, the wash something unsaved.

One draft, kept as the fields that were touched, so somebody else's change to another field survives the
Save. Moving a stage with cards read in it, or removing one, is confirmed (`settings::consequences`).

## Splits

A category divided for one stage: qualification heats (drawn after entries close), finals (by
progression), parallel categories (`V 6.2.3`), and a team championship's runner groups (chosen by
the team). Each split **is a category** with a `base`, so courses, start rows, results, printing
and the IOF export work unchanged. Which split an entry runs on a stage is its `round_classes`,
the field a class change already writes.

- A course, start row or fee naming the base covers every split that has none of its own.
- `planned` heats and finals exist before entries close, so a course file can name them.
- Totals compare the base: two stages run in two splits of one category add up.
- `make_finals` works the finals out again from the results there are now; where that differs from
  what is stored, *Teendők* names the runners, and applying it writes only them. What was moved by
  hand is on the stage (`finals_by_hand`) and holds again.

## Qualification and finals

A final draws from **one** stage. Sizes are per category per stage.

| | Club race | MTFSZ 2026 (`B A.3`) | IOF Masters 2026 (`IOF 12.20–21`) |
|---|---|---|---|
| Heats | one per 30 | one per 40 | one per 80 |
| Into heats | clubs spread | top 20/21 by table, the rest clubs spread | drawn, federations spread |
| A final | 24 | 24 from 48 entrants; below, half of each heat; up to 9 everybody. FN14: 36 from 72 | 80 from 161; below, half; up to 19 everybody |
| Smallest last final | 20 | 5 | 20 |
| Final start order | time, reversed | heat place reversed, highest heat's winner last | the same |
| No result in qualification | last final, placed | start of the last final, time without a place | start of the last final, placed |

Ties at the cut all go through. Places that do not divide are given by time across the heats, or
by hand. Somebody who did not start the qualification is in the last final automatically, or only
on request, by setting. Categories may skip the qualification ("csak döntő"); a category under the
heat limit has one heat and no suffix.

## Draws

- Club-mates never start one after another **on the same course** (`V 8.1 b`), so across
  categories sharing one. Linked clubs count as one; organisers see the link, clubs never do.
- Start groups: early, middle, late; or the championship order (`B A.3.3.2`): the field, the red
  group (15, at most a third), the world top 200. Random inside each.
- Club blocks (`V 8.1 g`): a club starts inside one time block.
- Intervals are suggested from distance, age group and field (`B A.3.4`).
- Separation never reorders a list ordered on merit.

## Courses

```
31 32 [A: 34; B: 35 36] 38        a variation: one of the options
31 [33 35 36] 38                  free order: all of them, any order
31 [(32 33) 40 41 42] 100         collecting: the bracketed ones in order by everybody,
                                  the rest by anybody of the team inside the window
```

Blocks do not nest or overlap. A card is valid when some reading of its punches satisfies the
course; extra punches are free. A collecting block's window runs from the control before it to the
control after it. A card that fails its drawn variation but completes another says which. The
variation is drawn, or read off the card (*a dugókából*). Combinations stay hidden from public
pages until the race ends (MTFSZ) or the last start (IOF). Controls and courses come from the
course file; steel never draws on a map.

The course file also says where the controls are: kept per stage in `control_positions`, in metres,
for managers alone. The planner (`CoursePlanner.tsx`) draws the course on them and edits it as
blocks, and every variation is measured, in straight lines (`course_variations`). What it writes is
the notation.

## Teams and relays

- **Summed team**: drawn starts and individual ranking (`V 2.4.3`), or the championship's mass
  start, variations that even out inside a team and no individual ranking (`B A.5.3.1.1`).
  Every member must be valid.
- **Collecting team** (`V 2.4.4`): together at a drawn time or in a mass start; a member is valid
  on the compulsory controls alone; a control nobody collected disqualifies the team; the result
  is the last finisher's.
- **Relay** (`V 20`): every team runs the same total, so over legs sharing a course each team gets
  the same variations in another order. Place is the order across the line. Restarted teams sum
  their legs and are placed after every team that changed over normally (`IOF 24.8`), off by
  default. One invalid or unread member makes the team invalid.
- **One runner on several legs** (2×2, 3×3): an entry per leg on one card; its reads are the legs' in
  the order they finished (`teams::legs_of_reads`).
- **Line-ups**: age sum, leg restrictions by age and gender, a deadline. They warn; the organiser
  decides. A championship's categories come with all three (`rules::team_categories`).
- **Where it lives**: `multiday/teams.rs`. The form is the `use_teams` answer; a member's place in
  the team is `team_place`, and places with courses of their own run in splits of the category
  (`F21-1`, `split_by: place`).

## Knock-out sprint

`IOF 12.24`: three heats, the best 12 of each to six quarter-finals by the table or by choice (7th
to 12th, 6th to 1st, 13th to 36th), three to each semi-final, two to the final; small fields go
straight to three semi-finals. Everybody tied goes through and extra places are spread at random.

The rounds are stages of kind `knockout`, counted from the last (`multiday/knockout.rs`). Making one
writes its heats **and its start list**, since there is no time between rounds to draw one. A read
finds its round by the runner's own starts (`rounds_of_reads`), so nobody switches the finish.

## Not in it

Jukola, 25manna and parallel legs (no rulebook yet), points tables across stages, MTFSZ
championship points, advancement between two competitions.

## Phases

| | Phase | State |
|---|---|---|
| 1 | Relay forking with equal totals, a time limit per stage, a judged finish order for ties | done |
| 2 | One settings registry; one stage page; percentages as an overall | done |
| 3 | Create screen, optional steps, *Teendők* | done |
| 4 | Draws | done |
| 5 | Course notation and check | done |
| 6 | Splits, finals, rule sets | done |
| 7 | Summed teams | done |
| 8 | Relays | done |
| 9 | Collecting teams | done |
| 10 | Knock-out sprint | done |
| 11 | Visual course planner | done |
| 12 | Templates as blueprints; the old formats convert | done (`docs/EVENT_VERSIONS.md`) |
