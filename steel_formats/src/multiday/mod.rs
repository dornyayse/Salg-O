//! A competition run as one or more rounds.
//!
//! Each stage is its own race with its own result. What makes it a multi-day is that the
//! stage times add up: a competitor's overall time is the sum of the stages that count, and
//! the winner is whoever has the smallest sum.
//!
//! Two rules from how these are actually run:
//!
//! * **Miss a stage and you have no overall time.** Someone who enters only two days of a
//!   five-day event is not competing for the overall, so they are listed but unranked rather
//!   than scored as if the missing days took zero time.
//! * **The last stage can be a chase.** The overall leader starts first and everyone else
//!   starts at exactly the time they trail, so the first runner across the line on the final
//!   stage wins the competition outright. That is the O-Ringen format, and it is what makes
//!   a stage race watchable.
//!
//! Three more, which a race of several days needs:
//!
//! * **The standings exist every evening, not only at the end.** `compute_overall` takes
//!   `through_stage_id`, so "after day three" is a question with an answer while there are
//!   still days to come. That is the list a multi-day event actually posts.
//! * **Not taking part is not the same as missing.** Somebody entered for four days of five
//!   has a deliberate gap; somebody whose card has not been read has a problem. The `NTP`
//!   status says which, so the screen stops nagging about the first and keeps nagging about
//!   the second.
//! * **A class change mid-series is a decision, not an edit.** A competitor moved from M21 to
//!   M35 on day three has two days of results in another class. Their stage results record
//!   the class they ran in, and the overall says so rather than quietly adding times run in
//!   different classes together.

use std::sync::LazyLock;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::helpers::{field, trimmed};
use crate::spec::{
    Capability, CategoryFieldMap, CategoryImportSpec, CheckSeverity, CollectionSpec, ColumnKind, ColumnSpec,
    ConfigField, ConfigFieldKind, DefaultOrgGrant, SummaryLine, EventSchema, FunctionSpec, HostFeature,
    CourseFieldMap, ReadinessCheck, StageSpec,
};
use crate::{Format, OrgRole, Request, Role};

/// The classes that start whenever their runners are ready — see the `free_start` column.
/// A class's name as two names are compared: trimmed, and with case folded, so `f21 ` is the
/// same class as `F21`.
fn class_key(category: &Value) -> String {
    trimmed(category, "name").to_lowercase()
}

/// **One class by one name in an event.** A class is the series' — every stage runs it — so
/// two called F21 would be two result lists nobody can tell apart, and an entry list matched
/// by class name would land in whichever was found first.
fn unique_class_name(after: &Value, data: &crate::Collections) -> Result<(), String> {
    let key = class_key(after);
    if key.is_empty() {
        return Ok(());
    }
    let id = field(after, "id");
    if data.get("categories").iter().any(|c| field(c, "id") != id && class_key(c) == key) {
        return Err(format!("there is already a class called {}", trimmed(after, "name")));
    }
    Ok(())
}

/// A place held in a class for nobody yet. `validate` clears the flag once a name is typed.
pub(crate) fn is_vacant(competitor: &Value) -> bool {
    matches!(competitor.get("vacant"), Some(Value::Bool(true)))
        || matches!(competitor.get("vacant"), Some(Value::String(s)) if s == "true")
}

/// **Whether an entry runs in a round.** `stage_ids` lists the rounds it is entered for, and
/// empty — every entry made before the field existed, and the ordinary case — is all of them.
///
/// A spare place made by a draw (`spare-{round}-{class}-{n}`, `start_list::spare_places`) is
/// a map printed for *its* round, so one with no `stage_ids` of its own belongs to the round its
/// id names: before this, round one's spare places were drawn into round two as well.
///
/// The consequences are the point of the field: a round an entry is not in draws no minute for
/// it, does not count it as still out, lists it on no start list or result, and the overall
/// reads the gap as deliberate (`NOT_TAKING_PART`) rather than as a card nobody has read.
pub fn enters(competitor: &Value, stage_id: &str) -> bool {
    match competitor.get("stage_ids").and_then(Value::as_array) {
        Some(ids) if !ids.is_empty() => ids.iter().any(|id| crate::helpers::text(id) == stage_id),
        _ => {
            let id = field(competitor, "id");
            !id.starts_with("spare-") || id.starts_with(&format!("spare-{stage_id}-"))
        }
    }
}

/// **Whether an entry runs a round out of competition** ("versenyen kívül"): timed, listed
/// after the placed runners, never placed, and the standings follow (`overall`). The entry's
/// own status `OOC` is every round; `ooc_stage_ids` names some.
pub fn out_of_competition(competitor: &Value, stage_id: &str) -> bool {
    trimmed(competitor, "status") == "OOC"
        || competitor
            .get("ooc_stage_ids")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| crate::helpers::text(id) == stage_id))
}

/// The rounds an entry runs, of `all` and in its order — what "first run, second run" counts
/// along when a card read carries no round (`stage::readouts_for`).
pub fn rounds_of(competitor: &Value, all: &[String]) -> Vec<String> {
    all.iter().filter(|id| enters(competitor, id)).cloned().collect()
}

/// The classes in the order the organiser put them, for every list that shows them one after
/// another: the results, the start list, a printed sheet, an export. Their `position` first —
/// a class not yet given one goes after those that have — then the name, which is all there
/// was before a class had a place.
pub fn ordered_categories(categories: &[Value]) -> Vec<&Value> {
    let mut out: Vec<&Value> = categories.iter().collect();
    out.sort_by_cached_key(|c| {
        let position = c.get("position").and_then(crate::helpers::integer).unwrap_or(i64::MAX);
        (position, field(c, "name"))
    });
    out
}

pub fn free_start_classes(categories: &[Value]) -> std::collections::HashSet<String> {
    let free = categories
        .iter()
        .filter(|c| match c.get("free_start") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s == "true",
            _ => false,
        })
        .map(|c| field(c, "id"))
        .collect::<std::collections::HashSet<String>>();
    // A split starts as what it is a split of.
    let split: Vec<String> =
        categories.iter().filter(|c| free.contains(&trimmed(c, "base"))).map(|c| field(c, "id")).collect();
    free.into_iter().chain(split).collect()
}

pub mod chase;
pub mod course;
pub mod draw;
pub mod exchange;
pub mod forks;
pub mod invent;
pub mod knockout;
pub mod overall;
pub mod public;
pub mod reads;
pub mod rules;
pub mod stage;
pub mod start_list;
pub mod settings;
pub mod splits;
pub mod start_rows;
pub mod tasks;
pub mod teams;

/// The format itself.
pub struct Multiday;

/// The instance the registry hands out.
pub static MULTIDAY: Multiday = Multiday;

static COLLECTIONS: LazyLock<Vec<CollectionSpec>> = LazyLock::new(|| {
    vec![
        // **The days, and each one's own morning.** This was a collection with no columns at
        // all, read only by the format's own screen — which meant the one thing a stage has
        // to carry, the clock time its start minute 0 means, had nowhere to live. Day one at
        // ten and day two at two o'clock is the ordinary shape of a same-day two-round race,
        // and one zero time for the series timed the afternoon from the morning.
        CollectionSpec::new("stages")
            .order(["date", "zero_time", "id"])
            .write(Capability::Manage)
            .delete(Capability::Manage)
            .columns(
            vec![
                // **The day it is run, as a date.** It used to be a day number counted from the
                // race date, which made a round's day something to work out rather than to
                // read, and moving one meant renumbering the rest. A stage stored before then
                // has a `day` and no `date`, and is read as the race date plus that day less
                // one — see `stage::stage_date`.
                ColumnSpec::new("date", "Date")
                    .kind(ColumnKind::Date)
                    .edit(Capability::Manage)
                    .sortable()
                    .priority(0),
                ColumnSpec::new("name", "Name")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .priority(1),
                // Blank falls back to the event's, which is what a series run to one timetable
                // wants and is why this is not required.
                ColumnSpec::new("zero_time", "Zero time")
                    .edit(Capability::Manage)
                    .priority(2),
                // **Shown at first: the date, the name and the zero time**, which is what a
                // round is to somebody setting one up. Everything after is an answer most
                // rounds leave as it is, a column chooser away.
                ColumnSpec::new("counts", "Counts")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Manage)
                    .filterable()
                    .default_hidden()
                    .priority(3),
                // **The options a round carries, and why they are here rather than on the
                // event.** What a wrong control costs, and where the start times come from,
                // are properties of *a round* — a qualification disqualifies and its final
                // charges seconds, in one competition, on one afternoon. Held on the event
                // they could only ever describe every round at once, which is why the
                // formats that needed them per round hardcoded them by name instead.
                //
                // Blank falls back to the event's answer, so a series that runs every round
                // the same way says it once. See `stage::option`.
                ColumnSpec::new("penalty_seconds", "Penalty per wrong control (s)")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .priority(4),
                // The round's *versenyidő*. See
                // `stage::time_limit_seconds`.
                ColumnSpec::new("time_limit_minutes", "Time limit (minutes)")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(5),
                ColumnSpec::new("starts_from", "Starts from")
                    .edit(Capability::Manage)
                    .priority(5),
                // **Whether one card may hold more than one run of this round.** Off, in a
                // competition run once, and then a card read into the round a second time
                // with different punches is a question for a person rather than a result
                // that quietly changes. See `stage::several_runs`.
                ColumnSpec::new("several_runs", "A card may run this stage twice")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Manage)
                    .filterable()
                    .default_hidden()
                    .priority(7),
                // **A control that stopped working, taken out of the round** for everybody:
                // off every course of it, so nobody is owed it and the legs either side of it
                // are one. See `stage::void_controls`.
                ColumnSpec::new("void_controls", "Controls taken out")
                    .list()
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(7),
                // The round's corrections to what the cards say (`stage::PunchRules`): a station
                // clock that was wrong ("31:-12"), a control replaced during the race
                // ("31=131"), a leg whose time does not count ("45-46").
                ColumnSpec::new("clock_offsets", "Station clock corrections")
                    .list()
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(7),
                ColumnSpec::new("replacement_controls", "Replacement controls")
                    .list()
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(7),
                ColumnSpec::new("neutralised_legs", "Neutralised legs")
                    .list()
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(7),
                // Whether the public may see who ran which variation. Splits give it away, so a class
                // with variations shows none until then — the race's end by MTFSZ 8.4.
                ColumnSpec::new("variations_public", "Variations published")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(7),
                // **A relay's restart**: when the runners still waiting for their changeover were
                // sent off together. See `teams::legs_of`.
                ColumnSpec::new("restart_time", "Restart at")
                    .edit(Capability::Manage)
                    .for_setting("use_teams", "relay")
                    .priority(7),
                // Beside the zero time because it is the same fact from the other side: what
                // clock the round's times are written down against. A series that crosses a
                // daylight-saving change has two rounds with two offsets, which one answer on
                // the event could not say. Blank is the event's, and then Budapest's on the
                // round's date (`exchange::budapest_offset`).
                ColumnSpec::new("utc_offset", "UTC offset")
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(6),
                // **What a chase is made of, on the stage that chases.** Creating an event
                // stopped asking these when it stopped asking about days that had not
                // happened; this is where the answers live instead. A series that chases
                // twice can answer differently each time, and blank still falls back to the
                // event's config, so an event that answered them before keeps what it said.
                ColumnSpec::new("chase_start_time", "Chase zero time")
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(7),
                ColumnSpec::new("max_deficit_minutes", "Largest chase deficit (min)")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(8),
                ColumnSpec::new("chase_scale_percent", "Chase scaling (%)")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(9),

            ],
        ),
        // **What a screen remembers, for everybody.**
        //
        // One document, holding the answers that belong to the *event* rather than to any of
        // its rows — whether the courses are locked (`lock.tsx`). A per-device memory would be the wrong
        // shape: two people at one finish would disagree about whether the courses were held
        // still, which is the opposite of what holding them still is for.
        CollectionSpec::new("settings")
            .write(Capability::Manage)
            .delete(Capability::Manage),
        // **No course here.** A course is a set of controls in the terrain and several
        // classes run the same one, so the list belongs to the course and the classes are
        // ticked onto it — per round, because the round is what a course belongs to. Holding
        // it here duplicated every shared course once per class, and could say nothing about
        // the second round at all.
        // **In the organiser's order**, not the alphabet's: `position`, then the name for a
        // class not yet given one (`ordered_categories`). M21 before W21, the children last,
        // whatever the names happen to sort as.
        CollectionSpec::new("categories").order(["position", "name"]).delete(Capability::Manage).columns(vec![
            // Not typed into: moved with the arrows beside it, which number every class
            // again, so no two share a place and none is skipped.
            ColumnSpec::new("position", "Order")
                .kind(ColumnKind::Number)
                .sortable()
                .priority(0),
            ColumnSpec::new("name", "Name")
                .edit(Capability::Manage)
                .sortable()
                .searchable()
                .priority(0),
            // **What the class is called in a link** — `?class=F21` on a results board rather
            // than its id. Empty is made from the name (`public::class_slugs`), so clearing it
            // makes it again; typed, it is used as it is, made safe for an address.
            ColumnSpec::new("slug", "URL name")
                .about("In links to the results, as ?class=… — empty is made from the name.")
                .edit(Capability::Manage)
                .default_hidden()
                .priority(1),
            // `ShortName` on the IOF result list; empty goes out as the name.
            ColumnSpec::new("short_name", "Short name")
                .edit(Capability::Manage)
                .sortable()
                .priority(2),
            // Who the class is for — IOF's `Class/@sex`: men, women, or both. Empty says
            // nothing, which the standard reads as both.
            ColumnSpec::new("sex", "Gender")
                .options(&[("", "Not given"), ("M", "Men"), ("F", "Women"), ("B", "Mixed")])
                .edit(Capability::Manage)
                .sortable()
                .filterable()
                .groupable()
                .priority(3),
            // What the class was called in a course file where it went by another name — "F10D"
            // for "F10" — so importing the next file puts it here again without asking.
            // **A category divided for one stage** — a heat, a final (`splits`): what it is a split
            // of, the stages it is there for, how it came to be and which of them it is. Written by
            // the draw and the progression; nobody is entered in one.
            ColumnSpec::new("base", "Divided from")
                .reference("categories", "name")
                .filterable()
                .default_hidden()
                .priority(8),
            // Its finals' size, where it is not the competition's.
            ColumnSpec::new("final_size", "Size of a final")
                .kind(ColumnKind::Number)
                .edit(Capability::Manage)
                .default_hidden()
                .priority(8),
            // A knock-out: the round its qualification leads to, where the field does not say.
            ColumnSpec::new("ko_from", "Knock-out from")
                .about("The first knock-out round of the category. Empty: by how many are entered.")
                .options(&[("", "By the entries"), ("quarter", "Quarter-finals"), ("semi", "Semi-finals"), ("final", "The final")])
                .edit(Capability::Manage)
                .default_hidden()
                .priority(8),
            // Runs no qualification: its entries are in the final.
            ColumnSpec::new("final_only", "Straight to the final")
                .kind(ColumnKind::Boolean)
                .edit(Capability::Manage)
                .filterable()
                .default_hidden()
                .priority(8),
            // **What a team of the category is** (`teams`): how many, how old together, and who may
            // run each place.
            ColumnSpec::new("team_size", "Team size")
                .about("How many make up a team, where it is not the competition's number.")
                .kind(ColumnKind::Number)
                .edit(Capability::Manage)
                .for_setting("use_teams", "sum|collect|relay")
                .priority(5),
            ColumnSpec::new("min_age_sum", "Ages together, at least")
                .about("The least the members' ages may add up to: 105, 135, 165. Empty: no limit.")
                .kind(ColumnKind::Number)
                .edit(Capability::Manage)
                .for_setting("use_teams", "sum|collect|relay")
                .priority(6),
            ColumnSpec::new("min_women", "Women in a team, at least")
                .about("The fewest women a mixed team has to have. Empty: no limit.")
                .kind(ColumnKind::Number)
                .edit(Capability::Manage)
                .for_setting("use_teams", "sum|collect|relay")
                .default_hidden()
                .priority(6),
            ColumnSpec::new("place_rules", "Who runs each place")
                .about("One answer a place, in order: 14 or 16-18 is the oldest a youth may be, 35 the youngest a senior may be, N a woman, F a man, 21 anybody.")
                .list()
                .edit(Capability::Manage)
                .for_setting("use_teams", "sum|collect|relay")
                .priority(6),
            // **What entering costs, in two prices**, whole forints: which of them somebody pays is
            // decided at the desk, on their entry (`discounted`, and what is left in `fee_due`).
            ColumnSpec::new("fee_full", "Full fee (HUF)")
                .kind(ColumnKind::Number)
                .edit(Capability::Manage)
                .sortable()
                .default_hidden()
                .priority(8),
            ColumnSpec::new("fee_discounted", "Discounted fee (HUF)")
                .kind(ColumnKind::Number)
                .edit(Capability::Manage)
                .sortable()
                .default_hidden()
                .priority(8),
            ColumnSpec::new("file_names", "Names in course files")
                .list()
                .edit(Capability::Manage)
                .default_hidden()
                .priority(8),
            // **Free start**: the class leaves through a start control whenever each runner
            // is ready, timed by the card's START punch. Nobody in it is drawn a minute, and
            // the class takes no place in the start rows (`free_start_classes`).
            ColumnSpec::new("free_start", "Free start")
                .kind(ColumnKind::Boolean)
                .edit(Capability::Manage)
                .sortable()
                .filterable()
                .priority(1),
            // **What a category is to the race** (`rules::SIDE`, `UNRANKED`): one of a championship's
            // own, one run beside it that the federation ranks as a race of its own (V, annex 1), or
            // one in no ranking at all — the open ones and the D grade (V 2.5.5). A heat or a final
            // is what the category it was divided from is.
            ColumnSpec::new("standing", "Counts as")
                .options(&[("", "The race's own category"), (rules::SIDE, "Side race, ranked"), (rules::UNRANKED, "Not ranked")])
                .edit(Capability::Manage)
                .filterable()
                .for_setting("level", "regional|national|championship")
                .priority(4),
            // The entry system's id for the class (`Class/Id` in its entry list), which the
            // IOF exports carry so that system can match them. Editable, for a class made by
            // hand that the entry system knows by a number.
            ColumnSpec::new("iof_id", "IOF id")
                .edit(Capability::Manage)
                .default_hidden()
                .priority(9),
        ]),
        // **Teams**, where the competition has them (`use_teams`): a name, and the starters
        // who point at it with their `team_id` — so a starter is in one team at most, and the
        // team's members are a question about competitors, not a list kept twice. What a team's
        // result is made of is the form (`teams`).
        CollectionSpec::new("teams")
            .write(Capability::Manage)
            .delete(Capability::Manage)
            .order(["name"])
            .columns(vec![
                ColumnSpec::new("name", "Name")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .priority(0),
                ColumnSpec::new("category_id", "Class")
                    .reference("categories", "name")
                    .not_with("base")
                    .gone("deleted category")
                    .empty_label("its first runner's")
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .groupable()
                    .for_setting("use_teams", "sum|collect|relay")
                    .priority(1),
                ColumnSpec::new("club", "Club")
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .searchable()
                    .suggest()
                    .for_setting("use_teams", "sum|collect|relay")
                    .priority(2),
                ColumnSpec::new("bib", "Bib")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .for_setting("use_teams", "sum|collect|relay")
                    .priority(3),
                // What the organiser decided, over anything the cards say.
                ColumnSpec::new("status", "Status")
                    .options(&[("", "By its runners"), ("OOC", "Not competing"), ("DSQ", "Disqualified"), ("DNS", "Did not start")])
                    .edit(Capability::Manage)
                    .filterable()
                    .for_setting("use_teams", "sum|collect|relay")
                    .priority(3),
                ColumnSpec::new("members", "Members")
                    .count_of("competitors", "team_id")
                    .sortable()
                    .priority(1),
            ]),
        CollectionSpec::new("competitors")
            .write(Capability::Record)
            .delete(Capability::Manage)
            // What happens to an entry at the start and on the result sheet is stored beside
            // it, and is a change to it all the same: a late start, a redraw, a result typed
            // in by hand.
            .touched_by("start_checks", "competitor_id")
            .touched_by("start_list", "competitor_id")
            .touched_by("stage_results", "competitor_id")
            .touched_by("control_credits", "competitor_id")
            .touched_by("finish_orders", "competitor_id")
            .touched_by("stage_decisions", "competitor_id")
            .columns(vec![
                // **A person's name is one column**: made from the two below whenever either
                // changes, stored, and what searches and exports read. The two it is made of
                // are typed in the record's form, and are columns for whoever asks for them:
                // shown beside it, they were the same name twice on every row.
                ColumnSpec::new("name", "Name")
                    .about("Made from the last and first name whenever either changes; not typed in.")
                    .sortable()
                    .searchable()
                    .priority(0),
                ColumnSpec::new("last_name", "Last name")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .default_hidden()
                    .priority(1),
                ColumnSpec::new("first_name", "First name")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .default_hidden()
                    .priority(2),
                // **A spare map, entered as an entry.** A vacancy is a place in the draw that
                // nobody holds yet: it takes a start minute like anybody else and becomes a
                // real runner by having a name typed into it, so nothing downstream needs a
                // second idea of what a start list row can be. The flag rather than the empty
                // name is what makes it one — a half-finished entry has no name either, and
                // reading that as a spare map is how a mistyped person becomes a vacancy.
                ColumnSpec::new("vacant", "Vacant")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Record)
                    .filterable()
                    .priority(3),
                ColumnSpec::new("category_id", "Class")
                    .reference("categories", "name")
                    .not_with("base")
                    .gone("deleted category")
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .groupable()
                    .sticky()
                    .priority(3),
                ColumnSpec::new("club", "Club")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .groupable()
                    .filterable()
                    .suggest()
                    .priority(4),
                // Set from the Teams page, which is where teams are made up.
                ColumnSpec::new("team_id", "Team")
                    .reference("teams", "name")
                    .gone("deleted team")
                    .edit(Capability::Manage)
                    .filterable()
                    .groupable()
                    .for_setting("use_teams", "true|sum|collect|relay")
                    .priority(4),
                // First, second, third runner; a relay's leg.
                ColumnSpec::new("team_place", "Place in the team")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .for_setting("use_teams", "sum|collect|relay")
                    .priority(4),
                ColumnSpec::new("si_card", "SI card")
                    .edit(Capability::Record)
                    .sortable()
                    .filterable()
                    .searchable()
                    .priority(5),
                // **Money, at the desk**: whoever takes an entry takes the fee, so both ticks are
                // `Record`. What is still owed is read off the class on every page and never stored,
                // so a corrected price is everybody's at once; paid, it is blank, so the column adds
                // up to what there is left to collect.
                ColumnSpec::new("paid", "Paid")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Record)
                    .sortable()
                    .filterable()
                    .groupable()
                    .default_hidden()
                    .priority(9),
                ColumnSpec::new("discounted", "Discounted")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Record)
                    .sortable()
                    .filterable()
                    .groupable()
                    .default_hidden()
                    .priority(9),
                ColumnSpec::new("fee_due", "Fee due (HUF)")
                    .kind(ColumnKind::Number)
                    .looked_up("category_id", "categories", "fee_full")
                    .or_when("discounted", "fee_discounted")
                    .blank_when("paid")
                    .sortable()
                    .filterable()
                    .default_hidden()
                    .priority(9),
                // **Which rounds the entry runs**, for a series somebody may join for one day
                // of two. Empty is every round: what every entry was before, and what most
                // still are. See `enters`.
                ColumnSpec::new("stage_ids", "Rounds")
                    .references("stages", "name")
                    .about("The rounds this entry runs. Empty: every round.")
                    .empty_label("Every round")
                    .only_with_several("stages")
                    // The finish's to change, like the card: somebody in for Saturday alone is
                    // at the desk on Sunday with their card in their hand.
                    .edit(Capability::Record)
                    .filterable()
                    .priority(5),
                // **Out of competition in some rounds** — a runner whose day does not count:
                // timed, listed after the placed runners, never placed. The entry's own status
                // says every round; this says which. Hidden at first, since it is empty for
                // nearly everybody; the entry's dialog shows it.
                // The IOF's number for them (`IOF-XML Id type="IOF"`), which a world ranking event's
                // results are sent in by: from the register, or typed.
                ColumnSpec::new("iof_id", "IOF id")
                    .edit(Capability::Record)
                    .sortable()
                    .searchable()
                    .default_hidden()
                    .priority(9),
                ColumnSpec::new("ooc_stage_ids", "Out of competition in")
                    .references("stages", "name")
                    .about("The rounds this entry runs out of competition: timed and listed after the placed runners, without a place. Empty: none.")
                    .only_with_several("stages")
                    .edit(Capability::Record)
                    .filterable()
                    .default_hidden()
                    .priority(7),
                ColumnSpec::new("bib", "Bib")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .default_hidden()
                    .priority(6),
                // When they start in the event's active round, after its zero time: the card's
                // START, then their own or drawn minute, then zero (`stage::fill_start_seconds`).
                ColumnSpec::new("start_offset_seconds", "Start")
                    .kind(ColumnKind::Duration)
                    .computed()
                    .about(
                        "When the entry starts in the round being run, after its zero time: the \
                         start punch on the card where there is one, else their own start minute, \
                         else the drawn one.",
                    )
                    .sortable()
                    .priority(6),
                // Their run in the same round, as the results have it (`annotate_rows`): the
                // verdict and the time, with the read behind them a press away.
                ColumnSpec::new("run_status", "Result")
                    .options(&[
                        ("OK", "OK"),
                        ("MP", "Mispunch"),
                        ("OT", "Over the time limit"),
                        ("DNF", "Retired"),
                        ("DSQ", "Disqualified"),
                        ("DNS", "Did not start"),
                        ("OOC", "Not competing"),
                        ("NOTIME", "No time"),
                        ("RUNNING", "Running"),
                    ])
                    .computed()
                    .sortable()
                    .filterable()
                    .groupable()
                    .priority(6),
                ColumnSpec::new("run_seconds", "Time")
                    .kind(ColumnKind::Duration)
                    .computed()
                    .sortable()
                    .priority(6),
                // An individual start, in minutes after the round's zero time, for the runner
                // who turned up late or was sent off out of order. Beats the drawn minute.
                // Hidden at first: empty for nearly everybody, and the start beside it says
                // what it comes to.
                ColumnSpec::new("start_minute", "Own start minute")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .default_hidden()
                    .priority(6),
                // A decision made at the desk that beats the card — withdrawn, retired,
                // disqualified, not competing. Empty for nearly everybody, so hidden until wanted.
                ColumnSpec::new("status", "Organiser's decision")
                    .options(&[
                        ("", "Running"),
                        ("DNS", "Did not start"),
                        ("DNF", "Retired"),
                        ("DSQ", "Disqualified"),
                        ("OOC", "Not competing"),
                        ("NOTIME", "No time"),
                    ])
                    .edit(Capability::Record)
                    .sortable()
                    .filterable()
                    .groupable()
                    .default_hidden()
                    .priority(7),
                ColumnSpec::new("hire_card", "Hired card")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Record)
                    .filterable()
                    .priority(8),
                // Ticked at the finish, when the desk takes the hired card back — the read of
                // a hired card asks for it (`HiredCardDialog`). Filter on it after the race for
                // the cards still out.
                ColumnSpec::new("hire_returned", "Hired card returned")
                    .kind(ColumnKind::Boolean)
                    .edit(Capability::Record)
                    .filterable()
                    .default_hidden()
                    .priority(8),
                // A year, not a date — the reason is mikrosprint's `birth_year`, which this
                // shares its check with.
                // Their place on the year's ranking and on the world's, for the draw (`draw::red_group`,
                // the heats). Read from a file the organiser gives (`read_ranking`).
                ColumnSpec::new("ranking", "Ranking place")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .default_hidden()
                    .priority(8),
                ColumnSpec::new("world_ranking", "World ranking place")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .default_hidden()
                    .priority(8),
                ColumnSpec::new("birth_year", "Birth year")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .priority(8),
                // Where the entry's details came from — an entry list's system, the register
                // (`MTFSZ`), or both, `+`-joined — written by the import and the register fill.
                // Empty for an entry typed in by hand. Provenance, so not editable.
                ColumnSpec::new("data_source", "Source")
                    .sortable()
                    .filterable()
                    .groupable()
                    .priority(8),
                // The four ids below come from a source — the register, an entry list — and
                // a manager may correct one: a wrong match, a club that changed its number.
                // The first correction keeps the source's value beside it (`keeps_original`),
                // and a re-import matches and updates on that rather than undoing the edit
                // (`exchange::plan_import`).
                //
                // The register's id for the person (MTFSZ's HOF id), once matched.
                ColumnSpec::new("register_id", "Register id")
                    .edit(Capability::Manage)
                    .keeps_original()
                    .searchable()
                    .default_hidden()
                    .priority(9),
                // `Person/Id` from an imported entry list: what lets a re-import recognise
                // somebody whose card or name changed since.
                ColumnSpec::new("person_id", "Entry id")
                    .edit(Capability::Manage)
                    .keeps_original()
                    .sortable()
                    .searchable()
                    .default_hidden()
                    .priority(9),
                // `PersonEntry/Id`: the entry system's number for this *entry*, written back as
                // `EntryId` on the exported start list.
                ColumnSpec::new("entry_id", "IOF entry id")
                    .edit(Capability::Manage)
                    .keeps_original()
                    .searchable()
                    .default_hidden()
                    .priority(9),
                // `Organisation/Id`: the entry system's number for the club, written back on
                // the exported lists.
                ColumnSpec::new("club_id", "IOF club id")
                    .edit(Capability::Manage)
                    .keeps_original()
                    .default_hidden()
                    .priority(9),
                // IOF's three letters for the club's country, on the exported lists; empty is
                // `HUN`.
                ColumnSpec::new("country", "Country")
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .groupable()
                    .default_hidden()
                    .priority(9),
                // `Person/Contact` on an entry list, and written back on the exported lists
                // as OE writes it. Read by the event's own people only: no public view
                // carries it.
                ColumnSpec::new("email", "Email")
                    .edit(Capability::Manage)
                    .searchable()
                    .default_hidden()
                    .priority(9),
                // `M` / `F`, as IOF's `Person/@sex` and the register write it.
                ColumnSpec::new("sex", "Gender")
                    .options(&[("", "Not given"), ("M", "Male"), ("F", "Female")])
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .groupable()
                    .priority(8),
                // Seconds added to the elapsed time: a penalty, or credit for a control that
                // was missing through no fault of the runner.
                ColumnSpec::new("time_adjust_seconds", "Time adjustment")
                    .kind(ColumnKind::Duration)
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(9),
            ]),
        // **A course: the controls, where they start from, and who runs them.**
        //
        // One row per course per round, and a course names the classes rather than each class
        // naming a course. That is the way round the sport works — a course is a set of
        // controls in the terrain and several classes run it — and it is the only way round
        // that can say anything about a *second* round, since a field per round cannot exist
        // on a format whose rounds are documents somebody added this morning.
        CollectionSpec::new("courses")
            .write(Capability::Manage)
            .delete(Capability::Manage)
            .columns(vec![
                ColumnSpec::new("stage_id", "Stage")
                    .reference("stages", "name")
                    .gone("deleted stage")
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .groupable()
                    .sticky()
                    .priority(0),
                // What the course is called on the day: 1, 2, 3 within its stage, handed out
                // by the host as a course is added and changeable afterwards.
                ColumnSpec::new("number", "Course")
                    .numbered_within("stage_id")
                    .edit(Capability::Manage)
                    .sortable()
                    .priority(0),
                // Every code here is a control to punch, including the first — and **there
                // is no start among them, nor a field for one**. A SPORTident card records
                // its start as a mark of its own kind (`PunchKind::Start`, reported as the
                // literal `"START"`), never as a control with a code, so a course cannot name
                // one. The clock begins at that punch or at the minute the runner was drawn;
                // a third option could only ever be filled in wrongly, and the first code of
                // a control list being read as a start box is what cost the mikrosprint a
                // whole class of clean runs.
                ColumnSpec::new("category_ids", "Classes")
                    .references("categories", "name")
                    .gone("deleted category")
                    .edit(Capability::Manage)
                    .filterable()
                    .priority(1),
                ColumnSpec::new("controls", "Controls")
                    .list()
                    .edit(Capability::Manage)
                    .priority(2),
                // The course with its blocks — variations, free order, collecting — where it has any;
                // `controls` is then its first variation written out. See `course::settle`.
                ColumnSpec::new("notation", "Course with blocks")
                    .edit(Capability::Manage)
                    .default_hidden()
                    .priority(6),
                ColumnSpec::new("length_m", "Length")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .priority(3),
                ColumnSpec::new("climb_m", "Climb")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .priority(4),
                // What the course is called in the planner's file, so importing it again
                // after a re-plan updates this course rather than adding another.
                ColumnSpec::new("course_name", "Name in the course file")
                    .edit(Capability::Manage)
                    .sortable()
                    .default_hidden()
                    .priority(6),
                // `Course/Id` on the IOF result list: the course file's where it has one,
                // typed in where it does not. Empty goes out as the course's number.
                ColumnSpec::new("iof_id", "IOF id")
                    .edit(Capability::Manage)
                    .sortable()
                    .default_hidden()
                    .priority(6),
                ColumnSpec::new("maps_printed", "Maps printed")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .priority(5),
            ]),
        // **A start row: who leaves from one start line, in what order, how often.**
        //
        // The same shape as a course, and for the same reason: a start line is a physical
        // place several classes leave from, so the row names them rather than each class
        // naming a row. The single race keyed a row on the class's *first control* — which
        // was the start box that no longer exists, a code SPORTident never puts on a card.
        // With that gone there is nothing to derive a row from, and a row somebody arranges
        // is the honest replacement.
        //
        // Optional throughout. A race with no rows is drawn per class on one interval, which
        // is what a club Sunday is and what this format did before it had rows at all.
        CollectionSpec::new("start_rows")
            .write(Capability::Manage)
            .delete(Capability::Manage)
            .columns(vec![
                ColumnSpec::new("stage_id", "Stage")
                    .reference("stages", "name")
                    .gone("deleted stage")
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .groupable()
                    .sticky()
                    .priority(0),
                // Numbered within its stage like a course, and for the same reason: a row is
                // a place on the ground, and "row 2" is what the start crew calls it.
                ColumnSpec::new("number", "Start row")
                    .numbered_within("stage_id")
                    .edit(Capability::Manage)
                    .sortable()
                    .priority(1),
                ColumnSpec::new("offset_minutes", "First start (minutes)")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .groupable()
                    .priority(2),
                ColumnSpec::new("interval_minutes", "Interval (minutes)")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .groupable()
                    .priority(3),
                // **A row that follows another** on the same stage: its first start is that
                // row's last start plus that row's interval, plus `gap_minutes` — worked out
                // at the draw, so a row that grew pushes the next one along. Its own
                // `offset_minutes` is then not used.
                ColumnSpec::new("after_row_id", "After start row")
                    .reference("start_rows", "number")
                    .gone("deleted start row")
                    .edit(Capability::Manage)
                    .priority(6),
                ColumnSpec::new("gap_minutes", "Gap (minutes)")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .priority(7),
                ColumnSpec::new("category_ids", "Classes")
                    .references("categories", "name")
                    .gone("deleted category")
                    // They leave in this order.
                    .ordered()
                    .edit(Capability::Manage)
                    .filterable()
                    .priority(4),
                // Not stored: the first control of each course on the row, drawn by the
                // screen from the courses, so it is never out of step with them.
                ColumnSpec::new("first_controls", "First controls").priority(5),
            ]),
        // What the unit at the start recorded, which is the only thing that actually says
        // somebody set off. Without it "still out" can only mean "was drawn a time and has
        // not been read", which counts the people who went home as missing in the forest.
        CollectionSpec::new("start_punches")
            .write(Capability::Record)
            .delete(Capability::Manage),
        CollectionSpec::new("stage_results").write(Capability::Record).delete(Capability::Manage),
        // **What the start saw**: one document per runner per stage — started, did not start,
        // or a late start after being marked absent — written at the start box as people are
        // called up. A DNS here is that stage's result while no card says otherwise, and takes
        // the runner off the finish's still-out list. Id `{stage}-{competitor}`, so two
        // phones at one start write the same document rather than two.
        CollectionSpec::new("start_checks")
            .write(Capability::Record)
            .delete(Capability::Record),
        // **Cards at the start that no entry held**, one per card per stage (`{stage}-{card}`),
        // kept until somebody says whose it is — or that it is nobody's — so a card waved off
        // with "not now" is still on the start's list of strays, on every device, afterwards.
        CollectionSpec::new("start_strangers")
            .write(Capability::Record)
            .delete(Capability::Record),
        // **Who stands where at the start**: a round's classes shared out among the people
        // ticking runners off — the women's line, the men's, the free starters — one document
        // per lane (`stage_id`, `name`, `order`, `category_ids`). Each device remembers which
        // lane it serves and shows that lane's runners; the race keeps the lanes, so every
        // phone at the start is offered the same ones. Nothing to do with a start row, which is
        // how minutes are drawn. Written by whoever may record: it is arranged at the start.
        CollectionSpec::new("start_lanes")
            .write(Capability::Record)
            .delete(Capability::Record),
        // **A control accepted for one runner**, where the station did not record them and the
        // map or a pin punch shows they were there. One per runner, round and control
        // (`{stage}-{competitor}-{control}`), written from the finish's log by whoever may
        // record, because it is decided at the desk with the runner standing there.
        CollectionSpec::new("control_credits")
            .write(Capability::Record)
            .delete(Capability::Record),
        // **What was decided of one runner in one round**, one per runner per stage
        // (`{stage}-{competitor}`): `status` out of it, `adjust_seconds` on their time.
        // `stage::decided`.
        CollectionSpec::new("stage_decisions")
            .write(Capability::Record)
            .delete(Capability::Record),
        // Why it was, under the same id and apart from it: whoever may see the race reads its
        // decisions, and what is said of somebody in one is for the crew.
        CollectionSpec::new("decision_reasons")
            .read(Capability::Record)
            .write(Capability::Record)
            .delete(Capability::Record),
        // **The judge's order across the line** for runners on the same second, one per runner per
        // stage (`{stage}-{competitor}`). Only parts equal times (`helpers::rank_rows`).
        CollectionSpec::new("finish_orders")
            .write(Capability::Record)
            .delete(Capability::Record),
        // **Clubs that count as one in a draw** (`clubs`: their names), linked by the organiser — a
        // club and its youth club. Managers alone read it: it is a judgement about other people's
        // clubs, and no list or export mentions it.
        CollectionSpec::new("club_links")
            .read(Capability::Manage)
            .write(Capability::Manage)
            .delete(Capability::Manage),
        // **Where a stage's controls are**, off its course file, for measuring courses against each
        // other (`course_variations`). Managers alone: it is the map before the race.
        CollectionSpec::new("control_positions")
            .read(Capability::Manage)
            .write(Capability::Manage)
            .delete(Capability::Manage),
        CollectionSpec::new("chase_starts").delete(Capability::Manage),
        // **The drawn list, as a grid.** It was a screen of its own making — a list of minutes
        // and names — which could show one arrangement and only one. A start list is read two
        // ways on the morning: down the minutes, which is the order people leave in and what
        // the start box wants, and by class, which is what a competitor looking for their own
        // time wants. Both are groupings of one table, so it is a table.
        CollectionSpec::new("start_list")
            .write(Capability::Manage)
            .delete(Capability::Manage)
            .order(["start_minute"])
            .columns(vec![
                ColumnSpec::new("stage_id", "Stage")
                    .reference("stages", "name")
                    .gone("deleted stage")
                    .edit(Capability::Manage)
                    .sortable()
                    .groupable()
                    .filterable()
                    .priority(0),
                ColumnSpec::new("start_minute", "Start minute")
                    .kind(ColumnKind::Number)
                    .edit(Capability::Manage)
                    .sortable()
                    .groupable()
                    .filterable()
                    .priority(1),
                ColumnSpec::new("competitor_id", "Competitor")
                    .reference("competitors", "name")
                    .gone("deleted entry")
                    .unnamed("vacant place")
                    .edit(Capability::Manage)
                    .sortable()
                    .searchable()
                    .priority(2),
                ColumnSpec::new("category_id", "Class")
                    .reference("categories", "name")
                    .gone("deleted category")
                    .edit(Capability::Manage)
                    .sortable()
                    .groupable()
                    .filterable()
                    .priority(3),
                // Which variation of their course they are to run, where it has any. Dealt with the
                // draw (`course::deal`); kept off every public page until the stage says otherwise.
                ColumnSpec::new("variation", "Variation")
                    .edit(Capability::Manage)
                    .sortable()
                    .filterable()
                    .default_hidden()
                    .priority(5),
                ColumnSpec::new("method", "Drawn by")
                    .options(&[
                        ("drawn", "Drawn"),
                        ("mass", "Mass start"),
                        ("changeover", "At the changeover"),
                        ("seeded", "Seeded"),
                        ("pursuit", "Pursuit"),
                        ("red_group", "Red group"),
                        ("qualified", "By the qualification"),
                        // Put after their class by hand, having been entered for the round
                        // after it was drawn (`StartListGaps`).
                        ("late", "Late entry"),
                    ])
                    .filterable()
                    .priority(4),
            ]),
    ]
});

static FUNCTIONS: LazyLock<Vec<FunctionSpec>> = LazyLock::new(|| {
    vec![
        FunctionSpec::new(
            "import_entries",
            "Reads an IOF XML entry list and returns the classes to create, and which entries to \
             create and which to update.",
        ),
        FunctionSpec::new(
            "compute_stage",
            "Times one stage from the cards read, ranked within each class.",
        ),
        FunctionSpec::new(
            "unknown_cards",
            "Cards that were read but match no entry, with enough of the punches to work out \
             whose they are.",
        )
        .capability(Capability::Read),
        FunctionSpec::new(
            "read_check_punches",
            "Reads a punch export from a check or start unit, so the finish knows who \
             actually set off.",
        )
        .capability(Capability::Record),
        FunctionSpec::new(
            "read_start_list",
            "Reads an IOF XML start list and returns the rows it would put in a round, the \
             people in it this event has never heard of, and what it could not place.",
        ),
        FunctionSpec::new(
            "read_class_ids",
            "Reads the classes of any IOF XML list with the ids the file gives them, matched \
             by name onto this event's, for writing those ids onto the classes.",
        ),
        FunctionSpec::new(
            "assign_bibs",
            "Gives every entry on a round's start list that has no bib the number the exported \
             start list would give it: class by class from the next round ten, in start order.",
        ),
        FunctionSpec::new(
            "export_start_list",
            "One stage's start list as IOF XML, ready to publish or hand to another system.",
        )
        .capability(Capability::Read)
        .register_clubs()
        // The file says when it was made.
        .volatile(),
        FunctionSpec::new(
            "export_results",
            "One stage's results as IOF XML, with places and statuses in the standard's \
             spelling.",
        )
        .capability(Capability::Read)
        .register_clubs()
        // The file says when it was made.
        .volatile(),
        FunctionSpec::new(
            "export_world_ranking",
            "One stage's results as IOF XML for the IOF's own system, as a world ranking event sends \
             them: the categories of `classes` (`category_id`, and the `name` they have there), each \
             runner by their IOF id, and nobody without one.",
        )
        .capability(Capability::Read)
        .volatile(),
        FunctionSpec::new(
            "check_start_list",
            "What one stage's start list does not keep to: club-mates one after another on a \
             course, and intervals shorter than the race's rules allow.",
        )
        .capability(Capability::Read),
        FunctionSpec::new(
            "read_ranking",
            "Reads a ranking (CSV, or pasted from a spreadsheet) and matches it onto the entries. \
             `list` is `world` for the world ranking.",
        ),
        FunctionSpec::new(
            "course_variations",
            "Every variation of one course (`course_id`, or `notation` as typed) with its controls, \
             and what a `card` is missing against it.",
        )
        .capability(Capability::Read),
        FunctionSpec::new(
            "deal_variations",
            "Gives everybody on one stage's start list a variation of their course, evenly, \
             club-mates different ones. The start times stay.",
        ),
        FunctionSpec::new(
            "check_teams",
            "Every team's size, category, and what does not fit about its line-up: missing runners, \
             ages, who runs which place.",
        ),
        FunctionSpec::new(
            "team_categories",
            "The categories of a team championship (`championship`: ocsb, pcsb, ovb, oevb, orvb) with their \
             team sizes, age sums and places. Answers the operations that make them.",
        ),
        FunctionSpec::new(
            "make_teams",
            "Puts the entries in no team into teams of their club, as many full ones as there are runners for. \
             Answers the operations that do it.",
        ),
        FunctionSpec::new(
            "place_members",
            "Puts the members of teams into the categories of their places (F21-1, F21-2), where the \
             places have courses of their own. Answers the operations that do it.",
        ),
        FunctionSpec::new(
            "draw_heats",
            "Divides the entries of a qualification stage into heats. Answers the plan, and the \
             operations that carry it out.",
        ),
        FunctionSpec::new(
            "make_finals",
            "Puts the runners of a qualification into the finals of a stage, with what was moved by \
             hand (`moves`). Answers the plan, and the operations that carry it out.",
        ),
        FunctionSpec::new(
            "tasks",
            "What the organiser has to do next, in order, and what is done. Say what day it is \
             with `today`.",
        )
        .capability(Capability::Read),
        FunctionSpec::new(
            "still_out",
            "Competitors drawn into a stage who have not been read and whom nobody has \
             accounted for. With a `limit`, the first that many and the `total`.",
        )
        .capability(Capability::Read),
        FunctionSpec::new(
            "collect_controls",
            "When each control of a stage can be collected: the moment the last runner who may \
             still come to it is over the time limit, in seconds of the day, and `null` once \
             nobody may.",
        )
        .capability(Capability::Read),
        FunctionSpec::new(
            "compute_overall",
            "Adds each competitor's counting stage times into an overall time and ranks them.",
        ),
        FunctionSpec::new(
            "chasing_starts",
            "Start times for the final stage: the leader goes first and everyone else starts \
             at the time they trail.",
        ),
        FunctionSpec::new(
            "invent_entries",
            "Invents a programme of classes and a field to enter in them, for a demo event.",
        ),
        FunctionSpec::new(
            "invent_categories",
            "Invents a programme of classes for a demo event, without entering anybody in them.",
        ),
        FunctionSpec::new(
            "plan_start_rows",
            "A plan for one stage's start rows in which no two runners leave in the same minute \
             through the same first control. `rows` replans an edited table around its edits.",
        ),
        FunctionSpec::new(
            "invent_courses",
            "Invents a course per stage for the classes this event already has, putting every \
             class on one. `count` says how many courses a stage gets.",
        ),
        FunctionSpec::new(
            "invent_punches",
            "Invents the cards one stage's drawn competitors would hand in, including \
             mispunches and retirements.",
        ),
        FunctionSpec::new(
            "readout_outcomes",
            "Lists the things that can happen to a card, so the demo station offers exactly \
             what this understands.",
        )
        .capability(Capability::Read),
        FunctionSpec::new("invent_readout", "One card, as one stage's finish would have read it.")
            .capability(Capability::Record)
            .card_memory(),
        FunctionSpec::new(
            "generate_stage_start_list",
            "Draws one stage's start list: at random, seeded by the standings, or as a \
             pursuit on accumulated time.",
        ),
        FunctionSpec::new(
            "public_view",
            "One public stage of the series — a day's times or the standings — by class, each \
             row carrying its days.",
        )
        .published(&[
            "stage",
            // The rounds there are to choose between. Knowable nowhere else — a series'
            // rounds are documents and a signed-out visitor reads no collections — so a board
            // without them is a board stuck on whichever round the server picked.
            // (`stage_name`, which says which one it is showing, is already below.)
            "rounds",
            // The round's day, which the start times on a board are times of.
            "stage_date",
            "classes",
            "rows",
            "splits",
            "id",
            "name",
            "class_id",
            "place",
            "club",
            "status",
            "time_seconds",
            "diff_seconds",
            "penalty_seconds",
            "percent",
            "diff_percent",
            "heat",
            // A start list has no time and no place; what it has is the minute somebody goes
            // out, which is the whole of what a spectator came to that page for.
            "start_time",
            // A start list's two other things to say: a class that starts when ready, and a
            // place held for nobody yet. Missing here, a signed-out sheet printed neither.
            "free_start",
            "vacant",
            // The team table (`public_teams`): a team's place, total and members, each saying
            // whether their time is one of those added up.
            "teams",
            // A class's name in a link (`?class=A`), beside its id.
            "slug",
            "members",
            "counts",
            "counted",
            "finished",
            "complete",
            // A team's result in a race between teams (`teams::team_rows`).
            "bib",
            "size",
            "missing",
            "restarted",
            "place_in_team",
            "after_seconds",
            "after_place",
            // Which of the three the board is of.
            "team_form",
            "control",
            "seconds",
            "split_seconds",
            // A day's board now carries the legs off the card rather than an empty list, and
            // a leg is only readable with these. This list is what a **signed-out** visitor
            // may see, so a field can work on every screen an organiser looks at and be
            // absent in public — which is how the run-in went missing once already.
            "competitor_id",
            "order",
            // The run-in, last control to the line. Without it the legs stop short of the
            // finish and do not add up to the time above them.
            "finish",
            "missed",
            "excused",
            "stage_name",
            // Which class a large board's rows are of (`board::narrow`).
            "only_class",
            // Whether a day's legs come on request rather than with the board.
            "splits_on_request",
        ])
        .by_class(),
    ]
});

static STAGES: LazyLock<Vec<StageSpec>> = LazyLock::new(|| {
    vec![
        // **Where opening it lands**, first and under no heading: the race's home is where one
        // starts, not a section of anything.
        StageSpec::new("home", "Home"),
        // **Set up once**: the event's own answers, changeable after creation and saved as one
        // after saying what they would change, and its rounds. "Settings" is the group the host
        // joins with the race's public page, access and own settings (`EventNav`), so the
        // things set up once are in one place.
        // "Settings" (Beállítások) lives at `/settings`, and the stages with it (`stageRoutes` in
        // the frontend's definition).
        StageSpec::new("settings", "Settings").group("Settings"),
        StageSpec::new("stages", "Stages").collection("stages").group("Settings"),
        StageSpec::new("categories", "Categories").collection("categories").group("Setup").not_counting_when("base"),
        StageSpec::new("courses", "Courses").collection("courses").group("Setup"),
        // The start-time screens — start rows, the start list, the start check and the chase —
        // and the maps may be switched off in the settings: gone from the rail, data kept.
        // Heats and finals, where a stage is a qualification.
        StageSpec::new("finals", "Heats and finals").group("Setup").shown_when("stages", "kind", "qualification"),
        StageSpec::new("start_rows", "Start rows")
            .collection("start_rows")
            .group("Setup")
            .hidden_when_setting("use_start_times", "false"),
        // The printed maps per course, and the vacant places still holding one.
        StageSpec::new("maps", "Maps").group("Setup").hidden_when_setting("use_maps", "false"),
        // Only for a competition run in teams: an event without the answer has no such page.
        StageSpec::new("teams", "Teams")
            .collection("teams")
            .group("Entries")
            .shown_when_setting("use_teams", "true|sum|collect|relay"),
        StageSpec::new("competitors", "Starters")
            .collection("competitors")
            .not_counting_when("vacant")
            .group("Entries"),
        StageSpec::new("start_list", "Start list")
            .collection("start_list")
            .group("Entries")
            .hidden_when_setting("use_start_times", "false"),
        // **Calling people up at the start**: who is due, who came, who did not. The start
        // box's half of what the finish does with "Still out".
        // Counted in the rail as the runners sent off in the round being run: started or late,
        // not those marked absent and not those still to come.
        StageSpec::new("start_check", "Start check")
            .group("Entries")
            .collection("start_checks")
            .counting_only("status", &["started", "late"])
            .counting_in_round("stage_id")
            .hidden_when_setting("use_start_times", "false"),
        // **The card reads, every round of them at once.** A series' days do not overlap — day
        // one is over before day two starts — so there is a day the finish is *on*, and the
        // desk says which; but the screen somebody watches is "did that card land", and the
        // answer is the same whichever round it landed in. Narrowing to one round is a picker
        // on the page, not a page of its own. Its rounds are the rows of `stages` rather than
        // anything declarable here: they are documents somebody added this morning.
        StageSpec::new("readouts", "Readout")
            .group("Results")
            .receives_readouts_from("stages")
            .counting_readouts(),
        // **The one results screen.** A round of it or the standings, chosen on the page,
        // printable from there, and the same board a spectator reads.
        //
        // There were three: this, a "Stage times" page and an "Overall" page, the last two
        // being the same numbers again with boxes to type in. Two screens showing one thing
        // is two screens that can disagree about it, and the pair read as forms — which is
        // what a results table with an input in every row is, whatever it is called.
        //
        // `public` says this format publishes something, which is what the public results
        // page tests before it offers an event at all. It sat on the two screens that are
        // gone; the flag describes the board, so it moved with the board.
        StageSpec::new("results", "Results").group("Results").public(),
        // Only where a stage is actually run as a chase. Every other event got a page of
        // start times for something that is not happening, which has to be understood before
        // it can be ignored.
        StageSpec::new("chase_starts", "Chasing starts")
            .collection("chase_starts")
            .group("Results")
            .shown_when("stages", "starts_from", "chase")
            .hidden_when_setting("use_start_times", "false"),
        StageSpec::new("exchange", "Import and export")
            .group("Results")
            .hidden_when_setting("use_exchange", "false"),
    ]
});

/// **What creating an event asks, and nothing else.**
///
/// It used to ask thirteen questions, most of them about things that had not happened yet: a
/// zero time, what a wrong control costs, how far a chase may trail, how many rounds count.
/// Every one of those is a **round's** business — decided by somebody who by then has rounds
/// to decide it about — and asking at creation was asking an organiser to guess, once,
/// before the event existed, with no way to change their mind afterwards.
///
/// So this asks what the event *is*: what it is called, when it runs, and the seed its draws
/// are reproducible from. See `stage::option` for where the rest went.
fn shared_config() -> Vec<ConfigField> {
    vec![
        // **Only to make the first round.** When the event runs, and whether over several days,
        // is what its rounds say (`Format::event_days`): asked once here so a new event opens
        // on a round with a date, and not kept — a second answer to "when" would drift from it.
        ConfigField::new("start_date", "Date of the first round", ConfigFieldKind::Date)
            .required()
            .is_when()
            .creation_only(),
        // Which competitor registers the entry desk searches and fills from, and the IOF exports
        // name clubs by. Absent — every event before this — is every register the host has.
        ConfigField::new("registers", "Registers", ConfigFieldKind::Registers)
            .step("running"),
        // **Whose result the race is** (`teams`): a runner's, or a team's made in one of three ways.
        // `true` and `false` are from when it was a yes or no, and what such events hold.
        ConfigField::new("use_teams", "Whose result", ConfigFieldKind::Select)
            .step("team")
            .default(json!(teams::NONE))
            .cards(&[
                (teams::NONE, "Individual", "Every runner competes on their own."),
                (
                    teams::BEST,
                    "Individual, with teams beside",
                    "Runners compete on their own, and a team's best few times are added up in a table \
                     of teams. A runner is in one team at most.",
                ),
                (
                    teams::SUM,
                    "Team, times added up",
                    "Every member runs alone and the times are added up. A member without a valid run \
                     leaves the team without one.",
                ),
                (
                    teams::COLLECT,
                    "Team, collecting",
                    "The members start together, each visits the compulsory controls, and they share out \
                     the rest. The last one home is the team's result.",
                ),
                (
                    teams::RELAY,
                    "Relay",
                    "The members run one after another, each from where the one before finished.",
                ),
            ])
            .phrases(&[
                (teams::NONE, "Everybody runs for themselves"),
                (teams::BEST, "Everybody runs for themselves, and teams are ranked beside"),
                (teams::SUM, "Teams race, and their members' times are added up"),
                (teams::COLLECT, "Teams race, collecting the controls between them"),
                (teams::RELAY, "Teams run a relay"),
            ]),
        // **A team's score is its best few results**: six counting out of ten runners. Empty is
        // every result.
        ConfigField::new("team_results_count", "How many results count", ConfigFieldKind::Number)
            .step("team")
            .on_card_of("use_teams", json!(teams::BEST))
            .help("A team's best this many results count. Empty: every result counts."),
        ConfigField::new("team_size", "Runners in a team", ConfigFieldKind::Number)
            .step("team")
            .shown_when("use_teams", json!("sum|collect|relay"))
            .default(json!(3))
            .phrases(&[("2", "2 runners"), ("3", "3 runners"), ("4", "4 runners"), ("5", "5 runners")])
            .help("A category may have its own, on the Categories page."),
        ConfigField::new("team_courses", "Courses of a team", ConfigFieldKind::Select)
            .step("team")
            .shown_when("use_teams", json!("sum|relay"))
            .default(json!("same"))
            .options(&[
                ("same", "Everybody in a category runs its course"),
                ("own", "First, second and third runners have courses of their own (F21-1, F21-2…)"),
            ])
            .phrases(&[("same", "on one course"), ("own", "each place on a course of its own")]),
        ConfigField::new("team_individual", "Members' own places", ConfigFieldKind::Select)
            .step("team")
            .shown_when("use_teams", json!("sum"))
            .default(json!("no"))
            .options(&[("no", "Only teams are placed"), ("yes", "Runners are placed as well, in their own category")])
            .phrases(&[("no", "Only the teams are placed"), ("yes", "The runners are placed as well")]),
        ConfigField::new("line_up_minutes", "Line-ups close, minutes before the zero time", ConfigFieldKind::Number)
            .step("team")
            .shown_when("use_teams", json!("sum|collect|relay"))
            .per_stage()
            .phrases(&[("", "any time"), ("60", "until an hour before the start"), ("120", "until two hours before the start"), ("1440", "until the day before")])
            .help("Teams can still be changed after it; the Teams page says it has passed. Empty: no deadline."),
        ConfigField::new("restart", "Restart", ConfigFieldKind::Select)
            .step("team")
            .shown_when("use_teams", json!("relay"))
            .per_stage()
            .default(json!("no"))
            .options(&[
                ("no", "Everybody waits for their changeover"),
                ("yes", "Who is still waiting is sent off together, and placed after the teams that changed over"),
            ])
            .phrases(&[("no", "nobody is restarted"), ("yes", "who still waits is restarted together")])
            .help("When it was is on the stage's own page, as \"Restart at\"."),
        // Whether the competition has start times at all, and whether printed maps are counted.
        // Off hides their screens (`hidden_when_setting`); what they hold stays.
        ConfigField::new("use_start_times", "Start times", ConfigFieldKind::Boolean)
            .step("starts")
            .per_stage()
            .default(json!(true))
            .cards(&[
                (
                    "true",
                    "With start times",
                    "Entries get start times. Start rows plan the start, the start list is drawn \
                     or imported, the start check calls people up, and a round can be a chase.",
                ),
                (
                    "false",
                    "Without start times",
                    "No start list. The Start rows, Start list, Start check and chasing starts \
                     pages are not offered; what they hold is kept and comes back with them.",
                ),
            ])
            .phrases(&[("true", "Runners start at drawn times"), ("false", "There are no start times")]),
        ConfigField::new("use_maps", "Maps", ConfigFieldKind::Boolean)
            .step("running")
            .per_stage()
            .default(json!(true))
            .cards(&[
                (
                    "true",
                    "Count the maps",
                    "Printed maps per course: how many the entries take, and which minutes vacant \
                     places still hold.",
                ),
                (
                    "false",
                    "Do not count the maps",
                    "The Maps page is not offered; what it holds is kept and comes back with it.",
                ),
            ])
            .phrases(&[("true", "counted"), ("false", "not counted")]),
        // Whether the number on a card says whose run it is (`helpers::cards_tied`). Off, every
        // read waits for somebody at the desk to say whose it was.
        ConfigField::new("cards_tied", "SI cards", ConfigFieldKind::Boolean)
            .step("running")
            .per_stage()
            .default(json!(true))
            .cards(&[
                (
                    "true",
                    "Cards are tied to runners",
                    "Each entry's SI card number says whose a read is. Only a card no entry \
                     holds asks for its runner.",
                ),
                (
                    "false",
                    "Cards are not tied to runners",
                    "Cards change hands — hired or shared sticks. Every read asks whose run it \
                     was: choose the entry, or add one. Reads already assigned keep their runner.",
                ),
            ])
            .phrases(&[("true", "tied to the runners"), ("false", "anybody's, and the desk says whose run it was")]),
        // Whether one person may run several classes in one round — a second go on another
        // course at a promotional event. On, the finish's "whose run" dialog offers a class
        // beside the runner, and another class enters them again in it (`AssignReads`).
        ConfigField::new("several_categories", "Classes per round", ConfigFieldKind::Boolean)
            .step("results")
            .per_stage()
            .default(json!(false))
            .cards(&[
                (
                    "false",
                    "One class per round",
                    "Each entry runs the class it was entered in.",
                ),
                (
                    "true",
                    "Several classes in a round",
                    "Somebody may run again in another class the same round. Saying whose a read \
                     is offers a class too, and another class enters them again, in that class.",
                ),
            ]),
        ConfigField::new("penalty_seconds", "Penalty per wrong control (seconds)", ConfigFieldKind::Number)
            .step("results")
            .per_stage()
            .default(json!(0))
            .help(
                "0 is the ordinary race: a control punched that was not owed is a mispunch. More \
                 than 0: a wrong control costs that many seconds instead of the race.",
            )
            .phrases(&[("0", "counts as a mispunch"), ("30", "costs 30 seconds"), ("60", "costs 60 seconds")]),
        ConfigField::new("time_limit_minutes", "Time limit (minutes)", ConfigFieldKind::Number).step("results").per_stage().help(
            "How long somebody may be out: it says when the controls can be collected. Empty: no \
             limit. The federation's rules, where a race names none: 300 ultra long, 180 long, 90 middle, 60 sprint, 120 at a regional race.",
        )
        .phrases(&[
            ("", "is not limited"),
            ("15", "is 15 minutes"),
            ("30", "is 30 minutes"),
            ("50", "is 50 minutes"),
            ("60", "is 60 minutes"),
            ("90", "is 90 minutes"),
            ("120", "is 120 minutes"),
            ("180", "is 180 minutes"),
            ("240", "is 240 minutes"),
            ("300", "is 300 minutes"),
        ]),
        ConfigField::new("time_limit_rule", "Over the time limit", ConfigFieldKind::Select)
            .step("results")
            .shown_when("@time_limit", json!("true"))
            .per_stage()
            .default(json!("soft"))
            .options(&[("soft", "The run keeps its result"), ("hard", "The run has no result")])
            .phrases(&[("soft", "keeps the result"), ("hard", "has no result")])
            .help("The rulebooks of the MTFSZ and the IOF take the result away."),
        ConfigField::new("several_runs", "Runs per card", ConfigFieldKind::Boolean).step("results").per_stage().default(json!(false)).cards(&[
            (
                "false",
                "One run per card",
                "The ordinary race. If a card is read into this stage twice with different \
                 punches, the first read stays the result and the second waits for you to say \
                 whether to use it or ignore it — a result already on the wall does not change \
                 on its own.",
            ),
            (
                "true",
                "One card may run this stage more than once",
                "A second read of the same card replaces the first, and the better run is the \
                 one that counts. For a final somebody runs again, or a rerun after a protest.",
            ),
        ])
        .phrases(&[("false", "Everybody runs a stage once"), ("true", "Somebody may run a stage again, and the better run counts")])
        // Where cards are not tied to runners a card is nobody's, and the question is about
        // people: one person running the round twice.
        .worded_when(
            "cards_tied",
            "false",
            "Runs per person",
            &[
                (
                    "false",
                    "One run per person",
                    "The ordinary race. If somebody's run is read into this stage twice with \
                     different punches, the first stays the result and the second waits for you \
                     to say whether to use it or ignore it.",
                ),
                (
                    "true",
                    "One person may run the same round more than once",
                    "Each of their runs is scored and the better one counts; the other stays in \
                     the readout log.",
                ),
            ],
        ),
        // How a series adds up. Its rounds each have results whatever this says; a race of one
        // round has no standings to ask about.
        ConfigField::new("overall", "Overall result", ConfigFieldKind::Select)
            .step("results")
            .default(json!(overall::OVERALL_SUM))
            .options(&[
                (overall::OVERALL_SUM, "The times added up"),
                (overall::OVERALL_PERCENT, "The winner's time in each stage as 100 percent, added up"),
                (overall::OVERALL_LAST, "The last stage decides"),
                (overall::OVERALL_FINALS, "The finals: A, then B, then C"),
                (overall::OVERALL_NONE, "No overall result"),
            ])
            .phrases(&[
                (overall::OVERALL_SUM, "the times added up"),
                (overall::OVERALL_PERCENT, "percentages of each stage winner's time, added up"),
                (overall::OVERALL_LAST, "what the last stage decides"),
                (overall::OVERALL_FINALS, "the finals' result, the A final before the B"),
                (overall::OVERALL_NONE, "not kept"),
            ])
            .help("Where a series mixes sprint and long races, the federation advises against adding the times up."),
        ConfigField::new("counting_stages", "How many stages count", ConfigFieldKind::Number)
            .step("results")
            .help("Each runner's best this many stages count in the overall. Empty: every stage."),
        ConfigField::new("use_exchange", "Import and export", ConfigFieldKind::Boolean)
            .step("running")
            .default(json!(true))
            .cards(&[
                (
                    "true",
                    "With import and export",
                    "IOF XML files in and out — entry lists, start lists, results — for other \
                     programs and the federation.",
                ),
                (
                    "false",
                    "Without import and export",
                    "The Import and export page is not offered. Entries and courses can still be \
                     imported on their own pages.",
                ),
            ]),
        // Which columns the grids have, and which of them show. Off is gone from the grid, its
        // picker and its form, its data kept — see `ColumnState`.
        ConfigField::new("columns", "Grid columns", ConfigFieldKind::Columns)
            .step("running")
            .grids(&[
                ("competitors", "Starters"),
                ("categories", "Categories"),
                ("courses", "Courses"),
                ("stages", "Stages"),
            ])
            .help("Off: the column is not in the grid, its column list or its form; what it holds is kept."),
        // **Qualification and finals** (`splits`), asked only of a competition with a qualification.
        ConfigField::new("heat_size", "Runners in a heat, at most", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .default(json!(30))
            .phrases(&[("30", "30"), ("40", "40"), ("80", "80")])
            .help("A category with more entries is divided into as many heats as it takes. One with fewer runs whole."),
        ConfigField::new("heat_count", "Heats side by side", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .phrases(&[("2", "2 heats"), ("3", "3 heats"), ("4", "4 heats")])
            .help("So many for every category, whatever its field: three at a World Championships. Empty: as many as the size of a heat makes."),
        ConfigField::new("heat_split", "Into heats", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("@heats", json!("true"))
            .default(json!("clubs"))
            .options(&[
                ("clubs", "Drawn, every club over all the heats"),
                ("ranking", "The best ranked by the federation's table, then every club over all the heats"),
                ("random", "Drawn at random"),
            ])
            .phrases(&[
                ("clubs", "drawn, every club spread over them"),
                ("ranking", "seeded by the ranking, every club spread over them"),
                ("random", "drawn at random"),
            ]),
        ConfigField::new("final_size", "Runners in a final", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .default(json!(24))
            .phrases(&[("20", "20"), ("24", "24"), ("30", "30"), ("80", "80")])
            .help("A category may have its own, on the finals page."),
        ConfigField::new("finals_rule", "Who runs which final", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .default(json!("size"))
            .options(&[
                ("size", "Finals of that size, A, B, C…, as many as it takes"),
                ("half", "As the MTFSZ has it: under two finals' worth, half of each heat to the A final"),
                ("masters", "As the IOF masters have it: halves up to two finals' worth"),
                ("places", "One final, for the first so many of each heat"),
            ])
            .phrases(&[
                ("size", "and there are as many as it takes"),
                ("half", "and under two finals' worth half of each heat is in the A final"),
                ("masters", "and up to two finals' worth the field is halved"),
                ("places", "a single one"),
            ]),
        ConfigField::new("final_places", "Into the final from each heat", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("finals_rule", json!("places"))
            .default(json!(15))
            .phrases(&[("10", "the first 10"), ("15", "the first 15"), ("20", "the first 20")]),
        ConfigField::new("final_countries", "Places for countries with nobody in, up to", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("finals_rule", json!("places"))
            .phrases(&[("", "and nobody else"), ("60", "then the best of countries with nobody in it, up to 60")])
            .help("The best placed runner of each country without one in the final, until the final has so many (IOF 12.10). It goes by the country on the entries."),
        ConfigField::new("last_final_min", "Runners in the last final, at least", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .default(json!(20))
            .help("A smaller one joins the final above it."),
        ConfigField::new("final_order", "Starting order of a final", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .default(json!("time"))
            .options(&[
                ("time", "By qualification time, the fastest last"),
                ("place", "By place in the heat, the winners last"),
                ("time_first", "By qualification time, the fastest first"),
                ("random", "Drawn"),
            ])
            .phrases(&[
                ("time", "the fastest of the qualification starts last"),
                ("place", "the winners of the heats start last"),
                ("time_first", "the fastest of the qualification starts first"),
                ("random", "the order is drawn"),
            ]),
        ConfigField::new("unplaced", "Without a result in the qualification", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .default(json!("ranked"))
            .options(&[
                ("ranked", "First starters of the last final, for a place"),
                ("unranked", "First starters of the last final, timed without a place"),
                ("out", "No final"),
            ])
            .phrases(&[
                ("ranked", "starts first in the last final, for a place"),
                ("unranked", "starts first in the last final, timed without a place"),
                ("out", "runs no final"),
            ]),
        ConfigField::new("not_started", "Did not start the qualification", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("@qualification", json!("true"))
            .default(json!("auto"))
            .options(&[
                ("auto", "Like anybody without a result"),
                ("request", "Only who asks, put in by hand"),
            ]),
        // **A knock-out sprint** (`knockout`), asked only of a competition with such rounds.
        ConfigField::new("ko_heats", "Qualification heats", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("@knockout", json!("true"))
            .default(json!(3))
            .phrases(&[("1", "one heat"), ("2", "2 heats"), ("3", "3 heats")])
            .help("Run side by side. A category with fewer than six for each runs whole."),
        ConfigField::new("ko_allocation", "Into quarter-finals", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("@knockout", json!("true"))
            .default(json!("table"))
            .options(&[
                ("table", "By the IOF table"),
                ("choice", "The runners choose: the 7th to the 12th, the 6th to the 1st, then the rest"),
            ])
            .phrases(&[("table", "by the IOF table"), ("choice", "as the runners choose")]),
        ConfigField::new("ko_finals", "Finals", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("@knockout", json!("true"))
            .default(json!("a"))
            .options(&[("a", "One final"), ("abc", "A, B and C finals: the semi-finals' 1–2, 3–4 and 5–6")])
            .phrases(&[("a", "one final"), ("abc", "A, B and C finals")]),
        ConfigField::new("ko_gap_minutes", "Minutes between two heats", ConfigFieldKind::Number)
            .step("classes")
            .shown_when("@knockout", json!("true"))
            .per_stage()
            .default(json!(10))
            .phrases(&[("5", "5 minutes"), ("8", "8 minutes"), ("10", "10 minutes"), ("15", "15 minutes")]),
        ConfigField::new("rounds_overlap", "Stages", ConfigFieldKind::Boolean)
            .step("stages")
            .shown_when("@stages", json!("several"))
            .default(json!(false))
            .cards(&[
                (
                    "false",
                    "One after another",
                    "Somebody at the finish says which stage it is on, and every card read is filed there.",
                ),
                (
                    "true",
                    "Overlapping",
                    "Stages run side by side, as at a mikrosprint: a card's first run is the first stage and its \
                     second the next, by the card's own start. Nobody chooses a stage at the finish.",
                ),
            ]),
        // **What level of race it is**, which is how an organiser knows it: the rulebook, the time
        // limit and what is checked follow from it (`rulebooks.ts`, `follow`).
        ConfigField::new("level", "Level of the race", ConfigFieldKind::Select)
            .step("stages")
            .default(json!("club"))
            .cards(&[
                ("club", "Other", "A training, a club or a school race, by the organiser's own rules."),
                ("unranked", "Not ranked", "A Hungarian race that counts in no ranking, by the organiser's own rules."),
                ("regional", "Regional ranking", "A regional ranking race, by the MTFSZ's rules."),
                ("national", "National ranking", "A national ranking race, by the MTFSZ's rules."),
                ("championship", "National championship", "By the MTFSZ's championship system."),
                ("wre", "World ranking event", "A WRE that is in no Hungarian ranking, by the IOF's rules."),
                ("continental", "Continental or regional championship", "The European championships, SEEOC and the like, by the IOF's rules."),
                ("world", "World championship or World Cup", "By the IOF's rules."),
                ("masters", "World Masters", "By the IOF's rules for the World Masters Orienteering Championships."),
            ]),
        ConfigField::new("world_ranking", "World ranking event as well", ConfigFieldKind::Boolean)
            .step("stages")
            .shown_when("level", json!("national|championship"))
            .default(json!(false))
            .help("Its elite classes count in the IOF's world ranking: their results are exported for it as well."),
        // Beside a level and not one: its form is the county's to say (B A.1), and most are run
        // within another race.
        ConfigField::new("county_championship", "County championship as well", ConfigFieldKind::Boolean)
            .step("stages")
            .shown_when("level", json!("unranked|regional|national"))
            .default(json!(false)),
        // The rulebook the race is run under, which its other settings start from and are measured
        // against (`rules`).
        ConfigField::new("rules", "Rules", ConfigFieldKind::Select)
            .step("stages")
            .default(json!(rules::CLUB))
            .options(&[
                (rules::CLUB, "Club race"),
                (rules::MTFSZ_RANKED, "MTFSZ ranked race, 2026"),
                (rules::MTFSZ_CHAMPIONSHIP, "MTFSZ championship, 2026"),
                (rules::IOF, "IOF rules, 2026"),
                (rules::IOF_MASTERS, "IOF masters, 2026"),
                (rules::IOF_2027, "IOF rules, 2027"),
                (rules::IOF_MASTERS_2027, "IOF masters, 2027"),
            ])
            .phrases(&[
                (rules::CLUB, "the organiser's own rules"),
                (rules::MTFSZ_RANKED, "the 2026 MTFSZ rules"),
                (rules::MTFSZ_CHAMPIONSHIP, "the 2026 MTFSZ championship rules"),
                (rules::IOF, "the 2026 IOF rules"),
                (rules::IOF_MASTERS, "the 2026 IOF masters rules"),
                (rules::IOF_2027, "the 2027 IOF rules"),
                (rules::IOF_MASTERS_2027, "the 2027 IOF masters rules"),
            ])
            .help("It follows from the level of the race. A race may depart from its rules anywhere; the screens say where it does."),
        ConfigField::new("distance", "Distance", ConfigFieldKind::Select)
            .step("stages")
            .per_stage()
            .default(json!("none"))
            .options(&[
                ("none", "Not said"),
                ("sprint", "Sprint"),
                ("middle", "Middle"),
                // *Rövidített táv* (V 6.2.2), run by what is said of a long race.
                ("shortened", "Shortened long"),
                ("long", "Long"),
                ("ultra", "Ultra long"),
                ("night", "Night"),
            ])
            .help("The start intervals the rules ask for depend on it."),
        ConfigField::new("separate_clubs", "Club-mates on the start list", ConfigFieldKind::Select)
            .step("starts")
            .per_stage()
            .default(json!("apart"))
            .options(&[("apart", "Never one after another on a course"), ("none", "As the draw has them")])
            .phrases(&[("apart", "never start one after another"), ("none", "start as the draw has them")]),
        ConfigField::new("draw_seed", "Draw seed", ConfigFieldKind::Number)
            .step("starts")
            .generated()
            .advanced()
            .help(
                "Leave it empty for a random one. The draw is reproducible: the same seed \
                 always produces the same start list.",
            ),
    ]
}

/// The one schema an individual competition is created on.
///
/// **There were four** — a single race, a mass start, a stage race, two rounds — and they
/// existed so that an organiser was asked only the questions that applied to the shape they
/// had picked. What replaced them is rounds that carry their own options: a single race is a
/// competition with one round in it, two rounds is one with two, and whether the last one is
/// a chase is a property of that round rather than an answer given before the event existed.
///
/// So there are two kinds of competition in steel now, and this is one of them: an
/// **individual** competition, against a **team** one, which is the relay. Everything else a
/// shape used to decide is decided later, by somebody who by then knows what they are running.
///
/// The config that remains is what is genuinely event-wide, plus the **fallbacks** every
/// round leans on when it says nothing of its own — see `stage::option`.
static SCHEMAS: LazyLock<Vec<EventSchema>> = LazyLock::new(|| {
    vec![EventSchema::new(
        "individual",
        "Individual competition",
        "One or more stages, run by individuals. A single race is a competition with one \
         stage in it; a stage race, a two-stage day and a qualification with a final are the \
         same thing with more, each stage carrying how it starts and what a wrong control \
         costs.",
    )
    .config(shared_config())
    .rule_sets(
        "rules",
        &[
            (rules::MTFSZ_RANKED, json!({ "separate_clubs": "apart" })),
            (
                rules::MTFSZ_CHAMPIONSHIP,
                json!({ "separate_clubs": "apart", "heat_size": 40, "heat_split": "ranking", "final_size": 24,
                        "finals_rule": "half", "last_final_min": 5, "final_order": "place",
                        "unplaced": "unranked", "not_started": "request", "line_up_minutes": 120 }),
            ),
            (rules::IOF, json!({ "separate_clubs": "apart", "final_order": "place", "ko_heats": 3, "line_up_minutes": 120 })),
            (
                rules::IOF_MASTERS,
                json!({ "separate_clubs": "apart", "heat_size": 80, "heat_split": "clubs", "final_size": 80,
                        "finals_rule": "masters", "last_final_min": 20, "final_order": "place",
                        "unplaced": "ranked", "not_started": "auto" }),
            ),
            (rules::IOF_2027, json!({ "separate_clubs": "apart", "final_order": "place", "ko_heats": 3, "line_up_minutes": 120 })),
            (
                rules::IOF_MASTERS_2027,
                json!({ "separate_clubs": "apart", "heat_size": 80, "heat_split": "clubs", "final_size": 80,
                        "finals_rule": "masters", "last_final_min": 20, "final_order": "place",
                        "unplaced": "ranked", "not_started": "auto" }),
            ),
        ],
    )
    .steps(&[
        ("stages", "Stages", "How many stages are there, and when?"),
        ("team", "Teams", "Who makes up a team?"),
        ("classes", "Heats and finals", "How does somebody get from the qualification to a final?"),
        ("starts", "Start", "Who starts when?"),
        ("results", "Results", "What is a valid run, and how is the result made?"),
        ("running", "Organising", "What is kept track of at the race?"),
    ])
    .summary(vec![
        SummaryLine::new("{use_teams}.").when("use_teams", &[teams::NONE, teams::BEST]),
        SummaryLine::new(
            "{use_teams}. A team is {team_size}, {team_courses}. {team_individual}. The line-up may change {line_up_minutes}.",
        )
        .when("use_teams", &[teams::SUM]),
        SummaryLine::new("{use_teams}. A team is {team_size}. The line-up may change {line_up_minutes}.")
            .when("use_teams", &[teams::COLLECT]),
        SummaryLine::new(
            "{use_teams}. A team is {team_size}, {team_courses}, and {restart}. The line-up may change {line_up_minutes}.",
        )
        .when("use_teams", &[teams::RELAY]),
        SummaryLine::new("{use_start_times}, and club-mates {separate_clubs}.")
            .when("use_start_times", &["true"]),
        SummaryLine::new("{use_start_times}.").when("use_start_times", &["false"]),
        SummaryLine::new(
            "A category of more than {heat_size} is run in heats, {heat_split}.",
        )
        .when("@qualification", &["true"])
        .when("heat_count", &["", "0"]),
        SummaryLine::new("A category is run in {heat_count}, {heat_split}.")
            .when("@qualification", &["true"])
            .when("heat_count", &["1", "2", "3", "4", "5", "6", "7", "8", "9"]),
        SummaryLine::new(
            "A final is {final_size} runners, {finals_rule}; in it {final_order}. Who has no result in the qualification {unplaced}.",
        )
        .when("@qualification", &["true"])
        .when("finals_rule", &["size", "half", "masters"]),
        SummaryLine::new("The final is {finals_rule}: {final_places} of each heat, {final_countries}; in it {final_order}.")
            .when("@qualification", &["true"])
            .when("finals_rule", &["places"]),
        SummaryLine::new(
            "The qualification is {ko_heats}, {heat_split}. The best go on to heats of six, {ko_allocation}, and there is \
             {ko_finals}. Heats start {ko_gap_minutes} apart.",
        )
        .when("@knockout", &["true"]),
        SummaryLine::new("A wrong control {penalty_seconds}. A run {time_limit_minutes}."),
        SummaryLine::new("Who is out longer {time_limit_rule}.").when("@time_limit", &["true"]),
        SummaryLine::new("The overall result is {overall}.").when("@stages", &["several"]),
        SummaryLine::new("Cards are {cards_tied}. Maps are {use_maps}. {several_runs}."),
    ])]
});

/// **What one round can be set to**, on its own settings page and stored on the round: what is
/// only ever a round's, and every competition setting a round may answer for itself
/// (`ConfigField::per_stage`) — declared once, in [`shared_config`].
static ROUND_SETTINGS: LazyLock<Vec<ConfigField>> = LazyLock::new(|| {
    let mut own = vec![
        ConfigField::new("kind", "What kind of stage", ConfigFieldKind::Select)
            .step("stages")
            .default(json!(splits::NORMAL))
            .options(&[
                (splits::NORMAL, "Everybody runs, and it is a result"),
                (splits::QUALIFICATION, "Qualification: heats that decide who runs which final"),
                (splits::FINAL, "Final: made from the qualification before it"),
                (knockout::KNOCKOUT, "Knock-out round: heats of six, made from the round before"),
            ])
            .phrases(&[
                (splits::QUALIFICATION, "a qualification"),
                (splits::FINAL, "a final"),
                (knockout::KNOCKOUT, "a knock-out round"),
            ]),
        ConfigField::new("finals_from", "A final's runners come from", ConfigFieldKind::Select)
            .step("classes")
            .shown_when("kind", json!(splits::FINAL))
            .default(json!("qualification"))
            .options(&[
                ("qualification", "The qualification"),
                ("final", "The final before it: the best of each go up one, the last go down (IOF 12.22)"),
            ])
            .phrases(&[("final", "made from the final before it")]),
        ConfigField::new("counts", "Overall", ConfigFieldKind::Boolean).step("results").default(json!(true)).cards(&[
            ("true", "Counts in the overall", "This round's time adds up to the overall standings."),
            (
                "false",
                "Left out of the overall",
                "Recorded, with results of its own, but left out of the overall — a training day \
                 or a spectator race.",
            ),
        ])
        .phrases(&[("false", "left out of the overall")]),
        ConfigField::new("starts_from", "Where the start times come from", ConfigFieldKind::Select)
            .step("starts")
            .options(&[("own", "Its own draw"), ("chase", "Chasing start on accumulated deficit")])
            .phrases(&[("chase", "with a chasing start")])
            .default(json!("own")),
        // Who ran which variation, which splits give away: MTFSZ 8.4 keeps it to the race's end, the
        // IOF to the last start. A format has no clock, so somebody says when.
        ConfigField::new("variations_public", "Variations", ConfigFieldKind::Boolean)
            .step("results")
            .default(json!(false))
            .cards(&[
                (
                    "false",
                    "Kept secret",
                    "Where a course has variations, the public results show no split times: they would \
                     say who ran which. Publish them when the race is over.",
                ),
                ("true", "Published", "The public results show the split times of every course."),
            ])
            .phrases(&[("true", "variations published")]),
    ];
    own.push(
        ConfigField::new("restart_time", "Restart at", ConfigFieldKind::Time)
            .step("starts")
            .shown_when("use_teams", json!("relay"))
            .help("When the runners still waiting for their changeover were sent off together."),
    );
    own.extend(shared_config().into_iter().filter(|f| f.per_stage));
    own
});

static HOST_FEATURES: LazyLock<Vec<HostFeature>> = LazyLock::new(|| {
    // A course is a document of its own here, per stage, naming its classes — so an import
    // is for one stage, creates the classes it names and writes that stage's courses. Never
    // the start: a course here has none (see the `courses` collection).
    vec![HostFeature::CategoryImport(CategoryImportSpec {
        collection: "categories".to_owned(),
        capability: Capability::Manage,
        fields: CategoryFieldMap {
            start_leads_the_controls: false,
            file_names: Some("file_names".to_owned()),
            ..Default::default()
        },
        courses: Some(CourseFieldMap {
            collection: "courses".to_owned(),
            stage: "stage_id".to_owned(),
            classes: "category_ids".to_owned(),
            controls: "controls".to_owned(),
            name: "course_name".to_owned(),
            number: Some("number".to_owned()),
            length_metres: Some("length_m".to_owned()),
            climb_metres: Some("climb_m".to_owned()),
            iof_id: Some("iof_id".to_owned()),
            map_start: Some("map_start".to_owned()),
            map_finish: Some("map_finish".to_owned()),
            positions: Some("control_positions".to_owned()),
        }),
    })]
});

static CHECKS: LazyLock<Vec<ReadinessCheck>> = LazyLock::new(|| {
    vec![
        ReadinessCheck::new(
            "no_stages",
            "stages",
            "No stages yet. A multi-day competition needs at least one stage to run.",
        )
        .severity(CheckSeverity::Blocking)
        .action_label("Add a stage"),
        // A round with no zero time of its own runs to the event's, so this asks only while
        // the event has none either: then no start time in that round can be worked out, and
        // every result in it is wrong. Before the classes, because it is the round itself that
        // is not set up yet.
        ReadinessCheck::new(
            "stages_without_zero_time",
            "stages",
            "Some rounds have no zero time yet, so their start times cannot be worked out.",
        )
        .nothing_filled_in(&["zero_time"])
        .hidden_when_setting_filled("zero_time")
        .severity(CheckSeverity::Blocking)
        .action_label("Set the zero times"),
        ReadinessCheck::new(
            "no_categories",
            "categories",
            "No classes yet. Import the courses your planner exported, or add classes by hand.",
        )
        .severity(CheckSeverity::Blocking)
        .action_label("Import courses"),
        ReadinessCheck::new(
            "no_entries",
            "competitors",
            "No entries yet. Nobody can be drawn into a start list until there are.",
        )
        .action_label("Add entries")
        // About drawing a start list, which a competition without start times never does.
        .hidden_when_setting("use_start_times", "false"),
        // No course at all is the state importing an entry list leaves behind — an entry
        // list names classes and carries no courses — and the state in which every card read
        // is refused, one at a time, at the finish.
        //
        // Asked of `courses` rather than of the classes, which is where the answer now lives.
        // What it cannot ask is the sharper question, "*this* class has no course in *that*
        // stage": a readiness check inspects one collection and that question is a join.
        ReadinessCheck::new(
            "no_courses",
            "courses",
            "No courses yet, so no card can be read against anything.",
        )
        .severity(CheckSeverity::Blocking)
        .action_label("Set the courses"),
        ReadinessCheck::new(
            "courses_without_classes",
            "courses",
            "Some courses have no classes on them, so nobody is running them.",
        )
        .nothing_filled_in(&["category_ids"])
        .action_label("Assign the classes"),
    ]
});

impl Format for Multiday {
    fn id(&self) -> &'static str {
        "multiday"
    }

    /// One stage on the race date, named after it: most competitions are one round, and
    /// one that is several renames it and adds the rest.
    fn championship_documents(&self, championship: &str, rounds: &[Value], side: bool) -> Vec<(&'static str, Value)> {
        let mut documents = rules::championship_documents(championship, rounds);
        if side {
            let from = documents.iter().filter(|(to, _)| *to == "categories").count();
            documents.extend(rules::side_categories(championship, from).into_iter().map(|doc| ("categories", doc)));
        }
        documents
    }

    fn starting_documents(&self, config: &Map<String, Value>) -> Vec<(&'static str, Value)> {
        let Some(date) = config.get("start_date").and_then(Value::as_str) else {
            return Vec::new();
        };
        vec![("stages", json!({ "date": date, "name": date }))]
    }

    fn name(&self) -> &'static str {
        "Individual competition"
    }

    fn description(&self) -> Option<&'static str> {
        Some(
            "A competition run by individuals, over one stage or several. Each stage carries \
             its own zero time, what a wrong control costs there, and where its start times \
             come from — its own draw, a chase on accumulated deficit, or the finishing order \
             of an earlier stage.",
        )
    }

    fn collections(&self) -> &'static [CollectionSpec] {
        &COLLECTIONS
    }

    fn functions(&self) -> &'static [FunctionSpec] {
        &FUNCTIONS
    }

    fn stages(&self) -> &'static [StageSpec] {
        &STAGES
    }

    fn event_schemas(&self) -> &'static [EventSchema] {
        &SCHEMAS
    }

    fn host_features(&self) -> &'static [HostFeature] {
        &HOST_FEATURES
    }

    fn checks(&self) -> &'static [ReadinessCheck] {
        &CHECKS
    }

    fn default_access(&self) -> Option<DefaultOrgGrant> {
        Some(DefaultOrgGrant { min_org_role: OrgRole::Staff, event_role: Role::Manager })
    }

    fn readout_columns(&self) -> &'static [ColumnSpec] {
        &reads::COLUMNS
    }

    fn setting_consequences(
        &self,
        request: &Request<'_>,
        proposed: &Map<String, Value>,
        rounds: &serde_json::Map<String, Value>,
    ) -> Vec<crate::SettingConsequence> {
        settings::consequences(request, proposed, rounds)
    }

    fn round_settings(&self) -> &'static [ConfigField] {
        &ROUND_SETTINGS
    }

    fn event_days(&self) -> Option<crate::EventDaysFrom> {
        Some(crate::EventDaysFrom { collection: "stages", field: "date" })
    }

    /// Where the stages overlap (`rounds_overlap`): a mikrosprint, whose finish reads somebody's
    /// final while the next in the queue hands in their qualification.
    fn routes_readouts_by_run_order(&self, config: Option<&Value>) -> bool {
        crate::answers(config, "rounds_overlap", "true")
    }

    fn rounds_collection(&self) -> Option<&'static str> {
        Some("stages")
    }

    /// The stages in run order, each on its own date (or the race's plus its day number, for
    /// one from before stages had dates) and at its own zero time, else the event's.
    fn rounds(&self, docs: &[Value], config: &Map<String, Value>) -> Vec<crate::RoundInfo> {
        let setting = |key: &str| config.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        let race = setting("start_date").or_else(|| setting("race_date"));
        let ordered = stage::in_run_order(docs);
        let slugs = public::round_slugs(&ordered);
        ordered
            .into_iter()
            .zip(slugs)
            .enumerate()
            .map(|(i, (s, slug))| {
                let own = |key: &str| s.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
                let date = own("date").or_else(|| {
                    let first = chrono::NaiveDate::parse_from_str(race?, "%Y-%m-%d").ok()?;
                    let day = s.get("day").and_then(crate::helpers::integer).unwrap_or(1).max(1);
                    Some((first + chrono::Duration::days(day - 1)).format("%Y-%m-%d").to_string())
                });
                crate::RoundInfo {
                    id: own("id").unwrap_or_else(|| i.to_string()),
                    name: own("name").unwrap_or_else(|| format!("#{}", i + 1)),
                    slug,
                    date,
                    time: own("zero_time").or_else(|| setting("zero_time").map(str::to_owned)),
                }
            })
            .collect()
    }

    /// A competitor runs every day on one card, so which stage a read was filed under decides
    /// which of their results it is shown against — see [`reads`].
    fn annotate_readouts(&self, request: &Request<'_>, rows: &mut [Value]) -> Result<()> {
        reads::annotate(request, rows)
    }

    /// Keeps each round's results by class, and works out again only the classes a change
    /// touched ([`reads::ByClass`]).
    fn annotate_readouts_reusing(
        &self,
        request: &Request<'_>,
        rows: &mut [Value],
        previous: Option<(&Request<'_>, &crate::reuse::Memo)>,
    ) -> Result<Option<crate::reuse::Memo>> {
        let kept = reads::annotate_reusing(request, rows, previous)?;
        Ok(Some(std::sync::Arc::new(kept)))
    }

    /// The same, the rows kept being the very rows of last time ([`reads::annotate_shared`]).
    fn annotate_readouts_shared(
        &self,
        request: &Request<'_>,
        ids: &[String],
        row: &dyn Fn(usize) -> Value,
        previous: Option<(&Request<'_>, &crate::reuse::Memo)>,
        detail: &[&str],
    ) -> Result<(Vec<std::sync::Arc<Value>>, Option<crate::reuse::Memo>)> {
        let (rows, kept) = reads::annotate_shared(request, ids, row, previous, detail)?;
        Ok((rows, Some(std::sync::Arc::new(kept))))
    }

    /// From the classes' results as they were kept ([`reads::annotate_in_full`]).
    fn annotate_readouts_in_full(&self, request: &Request<'_>, rows: &mut [Value], kept: Option<&crate::reuse::Memo>) -> Result<()> {
        reads::annotate_in_full(request, rows, kept)
    }

    /// Nothing by which a class is ranked moved ([`reads::ByClass`]).
    fn results_unmoved(&self, previous: &Request<'_>, current: &Request<'_>) -> bool {
        matches!(crate::reuse::dirty(previous, current, &reads::ByClass), crate::reuse::Dirty::Groups(groups) if groups.is_empty())
    }

    /// An entry's start, in the round the event is on — or its first, before anybody chose.
    fn annotate_rows(&self, collection: &str, request: &Request<'_>, rows: &mut [Value]) -> Result<()> {
        if collection != "competitors" {
            return Ok(());
        }
        let legs = teams::told_apart(request);
        let request = &Request { readouts: legs.as_deref().unwrap_or(request.readouts), ..*request };
        let stages = stage::ordered_stages(request);
        let active = request.input.get("active_stage").map(crate::helpers::text).unwrap_or_default();
        let Some(round) =
            stages.iter().find(|s| field(s, "id") == active).or_else(|| stages.first())
        else {
            return Ok(());
        };
        stage::fill_start_seconds(request, round, rows);
        // How their run in that round went, from the round's own results — the same answer
        // the results screen gives — and the read behind it, for its punches and splits.
        // No legs: the grid shows a verdict and a time, and opens the read for the rest.
        let results = stage::compute_stage_rows_splitting(request, round, &|_| false);
        let by_runner: std::collections::HashMap<String, &Value> =
            results.iter().map(|r| (field(r, "competitor_id"), r)).collect();
        // The read's card too, which is how a read is found again (`fullReadoutRow`): on an
        // event whose cards go round it is not the card on the entry.
        let card_of: std::collections::HashMap<String, String> =
            request.readouts.iter().map(|r| (field(r, "id"), field(r, "card_number"))).collect();
        for row in rows.iter_mut() {
            let Some(result) = by_runner.get(&field(row, "id")) else { continue };
            let readout = field(result, "readout_id");
            if let Some(object) = row.as_object_mut() {
                object.insert("run_status".to_owned(), result.get("status").cloned().unwrap_or(Value::Null));
                object.insert("run_seconds".to_owned(), result.get("elapsed_seconds").cloned().unwrap_or(Value::Null));
                if let Some(card) = card_of.get(&readout) {
                    object.insert("run_readout_id".to_owned(), json!(readout));
                    object.insert("run_card".to_owned(), json!(card));
                }
            }
        }
        Ok(())
    }

    fn change_needs(
        &self,
        collection: &str,
        before: Option<&Value>,
        after: &Value,
    ) -> &'static [&'static str] {
        match (collection, before) {
            // Only a change of class can move somebody off their course.
            ("competitors", Some(before))
                if field(before, "category_id") != field(after, "category_id") =>
            {
                &["start_list", "courses", "stages", "categories"]
            }
            // A class's name is checked against the others when it is made or renamed, and
            // only then: a duplicate already stored does not stop its other fields changing.
            ("categories", None) => &["categories"],
            ("categories", Some(before)) if class_key(before) != class_key(after) => {
                &["categories"]
            }
            _ => &[],
        }
    }

    fn knock_on_needs(&self, collection: &str) -> &'static [&'static str] {
        match collection {
            "courses" => &["courses"],
            _ => &[],
        }
    }

    /// **A class runs one course in a stage.** Putting it on a course takes it off every
    /// other course of that stage, rather than leaving the draw and the finish to pick the
    /// first one that names it.
    fn knock_on(
        &self,
        collection: &str,
        after: &Value,
        data: &crate::Collections,
    ) -> Vec<(&'static str, Value)> {
        if collection != "courses" {
            return Vec::new();
        }
        let id = field(after, "id");
        let stage = field(after, "stage_id");
        let mine: std::collections::HashSet<String> = after
            .get("category_ids")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().map(crate::helpers::text).collect())
            .unwrap_or_default();
        if mine.is_empty() {
            return Vec::new();
        }
        data.get("courses")
            .iter()
            .filter(|course| field(course, "id") != id && field(course, "stage_id") == stage)
            .filter_map(|course| {
                let ids = course.get("category_ids").and_then(Value::as_array)?;
                let kept: Vec<Value> = ids
                    .iter()
                    .filter(|c| !mine.contains(&crate::helpers::text(c)))
                    .cloned()
                    .collect();
                if kept.len() == ids.len() {
                    return None;
                }
                let mut course = course.clone();
                course["category_ids"] = Value::Array(kept);
                Some(("courses", course))
            })
            .collect()
    }

    fn delete_needs(&self, collection: &str) -> &'static [&'static str] {
        match collection {
            "categories" => &["competitors", "start_list", "courses"],
            "stages" => &["competitors"],
            _ => &[],
        }
    }

    /// **A class goes empty, and before its draw.** Its entries are moved to another class
    /// first — which the screen offers — because an entry with no class can be neither drawn
    /// nor read. Once its start list is drawn it stays: the minutes and maps were handed out
    /// for it.
    fn check_delete(
        &self,
        collection: &str,
        before: &Value,
        data: &crate::Collections,
    ) -> Result<(), String> {
        if collection == "stages" {
            // **A round somebody runs alone.** Removed, they would run nothing — off every
            // list, every result and the standings, with no word said. Their rounds are
            // changed first, which is a decision about each of them.
            let id = field(before, "id");
            let alone: Vec<String> = data
                .get("competitors")
                .iter()
                .filter(|c| !is_vacant(c))
                .filter(|c| {
                    c.get("stage_ids")
                        .and_then(Value::as_array)
                        .is_some_and(|ids| !ids.is_empty() && ids.iter().all(|r| crate::helpers::text(r) == id))
                })
                .map(|c| field(c, "name"))
                .collect();
            if !alone.is_empty() {
                let shown: Vec<&str> = alone.iter().take(5).map(String::as_str).collect();
                return Err(format!(
                    "{} {} entered for this round alone ({}{}); change their rounds first",
                    alone.len(),
                    if alone.len() == 1 { "entry is" } else { "entries are" },
                    shown.join(", "),
                    if alone.len() > 5 { ", …" } else { "" },
                ));
            }
            return Ok(());
        }
        if collection != "categories" {
            return Ok(());
        }
        let id = field(before, "id");
        let name = trimmed(before, "name");
        if data.get("start_list").iter().any(|row| field(row, "category_id") == id) {
            return Err(format!("the start list of {name} is drawn, so it cannot be removed"));
        }
        let entries = data
            .get("competitors")
            .iter()
            .filter(|c| field(c, "category_id") == id && !is_vacant(c))
            .count();
        if entries > 0 {
            return Err(format!(
                "{name} still has {entries} entries; move them to another class first"
            ));
        }
        let in_rounds = data
            .get("competitors")
            .iter()
            .filter(|c| {
                c.get("round_classes")
                    .and_then(Value::as_object)
                    .is_some_and(|by| by.values().any(|class| crate::helpers::text(class) == id))
            })
            .count();
        if in_rounds > 0 && splits::is_split(before) {
            return Err(format!("{in_rounds} entries run in {name}; draw the heats or make the finals again first"));
        }
        if data.get("categories").iter().any(|c| trimmed(c, "base") == id) {
            return Err(format!("{name} is divided into heats or finals; remove those first"));
        }
        Ok(())
    }

    /// A removed class leaves no trace: off every course it was on, and its vacant places —
    /// held for nobody, in a class that is gone — with it, so their maps count as left over.
    fn delete_knock_on(
        &self,
        collection: &str,
        before: &Value,
        data: &crate::Collections,
    ) -> Vec<crate::KnockOn> {
        if collection == "stages" {
            // The round's id taken out of the entries that name it, so a list of rounds never
            // points at one that is gone; its spare places go with it.
            let id = field(before, "id");
            let mut out = Vec::new();
            for c in data.get("competitors") {
                if is_vacant(c) && !enters(c, &id) {
                    continue;
                }
                if is_vacant(c) && field(c, "id").starts_with(&format!("spare-{id}-")) {
                    out.push(crate::KnockOn::Delete("competitors", field(c, "id")));
                    continue;
                }
                let mut changed = c.clone();
                let mut touched = false;
                for key in ["stage_ids", "ooc_stage_ids"] {
                    if let Some(ids) = c.get(key).and_then(Value::as_array)
                        && ids.iter().any(|r| crate::helpers::text(r) == id)
                    {
                        changed[key] = Value::Array(ids.iter().filter(|r| crate::helpers::text(r) != id).cloned().collect());
                        touched = true;
                    }
                }
                if let Some(by) = changed.get_mut("round_classes").and_then(Value::as_object_mut)
                    && by.remove(&id).is_some()
                {
                    touched = true;
                }
                if touched {
                    out.push(crate::KnockOn::Write("competitors", changed));
                }
            }
            return out;
        }
        if collection != "categories" {
            return Vec::new();
        }
        let id = field(before, "id");
        let mut out: Vec<crate::KnockOn> = data
            .get("courses")
            .iter()
            .filter_map(|course| {
                let ids = course.get("category_ids").and_then(Value::as_array)?;
                let kept: Vec<Value> =
                    ids.iter().filter(|c| crate::helpers::text(c) != id).cloned().collect();
                if kept.len() == ids.len() {
                    return None;
                }
                let mut course = course.clone();
                course["category_ids"] = Value::Array(kept);
                Some(crate::KnockOn::Write("courses", course))
            })
            .collect();
        out.extend(
            data.get("competitors")
                .iter()
                .filter(|c| field(c, "category_id") == id && is_vacant(c))
                .map(|c| crate::KnockOn::Delete("competitors", field(c, "id"))),
        );
        out
    }

    /// **A drawn entry keeps its course.** Once somebody is on a start list, their minute
    /// and the map waiting for them belong to the course their class runs; moving them to a
    /// class on another course leaves them at a start with the wrong map. So a change of
    /// class is refused unless the new class runs the same controls in every stage they are
    /// drawn in.
    fn check_change(
        &self,
        collection: &str,
        before: Option<&Value>,
        after: &Value,
        data: &crate::Collections,
        confirmed: bool,
    ) -> Result<(), String> {
        if collection == "categories" {
            return unique_class_name(after, data);
        }
        // Warned that the new course may be short of maps, and going ahead.
        if collection != "competitors" || confirmed {
            return Ok(());
        }
        let Some(before) = before else { return Ok(()) };
        let (old, new) = (field(before, "category_id"), field(after, "category_id"));
        if old == new || old.is_empty() {
            return Ok(());
        }
        let id = field(after, "id");
        let courses = data.get("courses");
        let class_name = |cid: &str| {
            data.get("categories")
                .iter()
                .find(|c| field(c, "id") == cid)
                .map(|c| field(c, "name"))
                .unwrap_or_else(|| cid.to_owned())
        };
        let mut drawn: Vec<String> = data
            .get("start_list")
            .iter()
            .filter(|row| field(row, "competitor_id") == id)
            .map(|row| field(row, "stage_id"))
            .collect();
        drawn.sort();
        drawn.dedup();
        for stage_id in drawn {
            let from = stage::course_for(courses, &stage_id, &old);
            let to = stage::course_for(courses, &stage_id, &new);
            if from.is_none() || from != to {
                let stage_name = data
                    .get("stages")
                    .iter()
                    .find(|s| field(s, "id") == stage_id)
                    .map(|s| field(s, "name"))
                    .filter(|n| !n.is_empty())
                    .unwrap_or(stage_id);
                return Err(format!(
                    "already on the start list of {stage_name}: {} runs a different course there than {}, so the class changes only once that is confirmed",
                    class_name(&new),
                    class_name(&old),
                ));
            }
        }
        Ok(())
    }

    fn validate(&self, collection: &str, doc: &mut Value) -> Result<(), crate::Invalid> {
        match collection {
            "start_list" => {
                if trimmed(doc, "stage_id").is_empty() {
                    return Err(crate::Invalid::at("stage_id", "a start list entry must say which stage it is for"));
                }
                if let Some(minute) = doc.get("start_minute").filter(|v| !v.is_null()) {
                    let n = minute.as_i64().filter(|_| minute.is_i64());
                    if !matches!(n, Some(0..)) {
                        return Err(crate::Invalid::at("start_minute", "a start time must be a whole number of minutes after zero time"));
                    }
                }
                Ok(())
            }
            "stages" => {
                if trimmed(doc, "name").is_empty() {
                    return Err(crate::Invalid::at("name", "a stage needs a name"));
                }
                let date = trimmed(doc, "date");
                if !date.is_empty() && chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").is_err() {
                    return Err(crate::Invalid::at("date", "a stage's date is a day, like 2026-11-22"));
                }
                // Blank is a value and the commonest one: a stage that sets no zero time runs
                // to the event's. Only a time that is *there* and is not a time is refused,
                // while somebody is still looking at the box — a stage silently falling back
                // to ten o'clock because "2pm" is not `14:00` is an afternoon round timed from
                // the morning, and nothing on any screen would say so.
                let zero = trimmed(doc, "zero_time");
                if !zero.is_empty() && crate::helpers::clock_seconds(&json!(zero)).is_none() {
                    return Err(crate::Invalid::at("zero_time", "a zero time is a clock time, like 14:00"));
                }
                let again = trimmed(doc, "restart_time");
                if !again.is_empty() && crate::helpers::clock_seconds(&json!(again)).is_none() {
                    return Err(crate::Invalid::at("restart_time", "a restart is a clock time, like 12:30"));
                }
                let limit = trimmed(doc, "time_limit_minutes");
                if !limit.is_empty() && !limit.parse::<i64>().is_ok_and(|m| (0..=1440).contains(&m)) {
                    return Err(crate::Invalid::at("time_limit_minutes", "a time limit is a whole number of minutes"));
                }
                Ok(())
            }
            "courses" => {
                // **No name required.** A course is the classes that run it and the controls
                // they punch; the letter beside it was a label for a thing that already had
                // one. A course with no classes on it is the state worth noticing, and a
                // readiness check says so — a blank name never did.
                if trimmed(doc, "stage_id").is_empty() {
                    return Err(crate::Invalid::at("stage_id", "a course must say which stage it is for"));
                }
                if doc.get("controls").is_some_and(|c| !c.is_null() && !c.is_array()) {
                    return Err(crate::Invalid::at("controls", "controls must be a list of control codes, in order"));
                }
                if doc.get("category_ids").is_some_and(|c| !c.is_null() && !c.is_array()) {
                    return Err(crate::Invalid::at("category_ids", "the classes on a course are a list"));
                }
                if let Some(maps) = doc.get("maps_printed").filter(|m| !m.is_null())
                    && !maps.as_f64().is_some_and(|n| n.fract() == 0.0 && (0.0..=99999.0).contains(&n))
                {
                    return Err(crate::Invalid::at("maps_printed", "maps printed must be a whole number from 0 to 99999"));
                }
                course::settle(doc)
            }
            "control_credits" => {
                if ["stage_id", "competitor_id", "control"].iter().any(|f| trimmed(doc, f).is_empty()) {
                    return Err("an accepted control names its stage, its runner and its control".into());
                }
                Ok(())
            }
            "decision_reasons" => {
                if ["stage_id", "competitor_id", "reason"].iter().any(|f| trimmed(doc, f).is_empty()) {
                    return Err("a reason names the stage and the runner of its decision".into());
                }
                Ok(())
            }
            "stage_decisions" => {
                // Kept where the crew alone reads it (`decision_reasons`).
                if let Some(object) = doc.as_object_mut() {
                    object.remove("reason");
                }
                if ["stage_id", "competitor_id"].iter().any(|f| trimmed(doc, f).is_empty()) {
                    return Err("a decision names its stage and its runner".into());
                }
                let status = trimmed(doc, "status");
                if !["", "DSQ", "DNF", "DNS"].contains(&status.as_str()) {
                    return Err(crate::Invalid::at("status", "a runner is disqualified, retired or did not start"));
                }
                let seconds = trimmed(doc, "adjust_seconds");
                if !seconds.is_empty() && seconds.parse::<i64>().is_err() {
                    return Err(crate::Invalid::at("adjust_seconds", "a time adjustment is a whole number of seconds"));
                }
                if status.is_empty() && ["", "0"].contains(&seconds.as_str()) {
                    return Err("a decision takes the runner out of the stage, or changes their time".into());
                }
                Ok(())
            }
            "finish_orders" => {
                if ["stage_id", "competitor_id"].iter().any(|f| trimmed(doc, f).is_empty())
                    || !doc.get("order").and_then(crate::helpers::integer).is_some_and(|n| n > 0)
                {
                    return Err("a finish order names its stage, its runner and their number in it".into());
                }
                Ok(())
            }
            "start_lanes" => {
                if trimmed(doc, "stage_id").is_empty() || trimmed(doc, "name").is_empty() {
                    return Err(crate::Invalid::at("name", "a start lane names its stage and has a name"));
                }
                Ok(())
            }
            "start_strangers" => {
                if trimmed(doc, "stage_id").is_empty() || trimmed(doc, "card").is_empty() {
                    return Err("a stray card at the start names its stage and its card".into());
                }
                Ok(())
            }
            "categories" => {
                if trimmed(doc, "name").is_empty() {
                    return Err(crate::Invalid::at("name", "a category needs a name"));
                }
                for key in ["fee_full", "fee_discounted"] {
                    if let Some(amount) = crate::helpers::fee(doc, key) {
                        let Some(amount) = amount else {
                            return Err(crate::Invalid::at(key, "a fee is a whole number of forints, like 1500"));
                        };
                        // A number whichever way it was typed, so it sorts as one.
                        doc[key] = json!(amount);
                    }
                }
                Ok(())
            }
            "start_checks" => {
                if trimmed(doc, "stage_id").is_empty() || trimmed(doc, "competitor_id").is_empty() {
                    return Err("a start check names its stage and its runner".into());
                }
                if !["", "started", "dns", "late"].contains(&trimmed(doc, "status").as_str()) {
                    return Err(crate::Invalid::at("status", "a start check is started, dns or late"));
                }
                if let Some(minute) = doc.get("start_minute").filter(|v| !v.is_null()) {
                    let n = minute.as_i64().filter(|_| minute.is_i64());
                    if !matches!(n, Some(0..)) {
                        return Err(crate::Invalid::at("start_minute", "a start time must be a whole number of minutes after zero time"));
                    }
                }
                Ok(())
            }
            "competitors" => {
                // **A vacancy has no name, and that is what it is.** A spare map is a place in
                // the draw nobody holds yet; it takes a start minute like anybody else and
                // becomes a real runner when somebody types a name into it. The flag says so
                // rather than the empty name, so a half-finished entry is still refused.
                let vacant = matches!(doc.get("vacant"), Some(Value::Bool(true)))
                    || matches!(doc.get("vacant"), Some(Value::String(s)) if s == "true");
                // Either the two halves, or the single `name` an older entry carries.
                let whole = crate::helpers::compose_name(doc);
                if !vacant && whole.is_none() && trimmed(doc, "name").is_empty() {
                    return Err(crate::Invalid::at(crate::helpers::name_field(doc), "a competitor needs a name"));
                }
                let named = whole.is_some() || !trimmed(doc, "name").is_empty();
                if let (Some(whole), Some(object)) = (whole, doc.as_object_mut()) {
                    object.insert("name".to_owned(), Value::String(whole));
                }
                // A vacancy somebody has been given is an entry like any other, so the flag
                // goes with the name: it is what a class's vacant places count, and a place
                // that has been handed out is no longer vacant. Stored as a boolean either way.
                if let Some(object) = doc.as_object_mut()
                    && (vacant || object.contains_key("vacant"))
                {
                    object.insert("vacant".to_owned(), Value::Bool(vacant && !named));
                }
                if trimmed(doc, "category_id").is_empty() {
                    return Err(crate::Invalid::at("category_id", "a competitor must be entered in a category"));
                }
                // The rounds as a list of ids, once each; a lone id or `null` is tidied into
                // one, and an empty list is the same as none — every round.
                for key in ["stage_ids", "ooc_stage_ids"] {
                if let Some(object) = doc.as_object_mut()
                    && let Some(given) = object.get(key).cloned()
                {
                    let mut ids: Vec<String> = match given {
                        Value::Array(items) => items.iter().map(crate::helpers::text).collect(),
                        Value::Null => Vec::new(),
                        other => vec![crate::helpers::text(&other)],
                    };
                    ids.retain(|id| !id.trim().is_empty());
                    let mut seen = std::collections::HashSet::new();
                    ids.retain(|id| seen.insert(id.clone()));
                    object.insert(key.to_owned(), json!(ids));
                }
                }
                // Only the year is kept. A full date from before (invented entries carried
                // one for a day) is cut to its year the next time the entry is saved.
                if let Some(object) = doc.as_object_mut()
                    && let Some(date) = object.remove("birth_date")
                    && !object.contains_key("birth_year")
                {
                    let head: String = crate::helpers::text(&date).chars().take(4).collect();
                    object.insert("birth_year".to_owned(), Value::String(head));
                }
                if let Some(object) = doc.as_object_mut()
                    && let Some(given) = object.get("sex").map(crate::helpers::text)
                {
                    let Some(sex) = sex_of(&given) else {
                        return Err(crate::Invalid::at("sex", "gender is male (M) or female (F)"));
                    };
                    object.insert("sex".to_owned(), Value::String(sex.to_owned()));
                }
                if let Some(year) = crate::helpers::birth_year(doc) {
                    let Some(year) = year.filter(|y| crate::helpers::BIRTH_YEARS.contains(y))
                    else {
                        return Err(crate::Invalid::at("birth_year", "a birth year is four digits, like 1998"));
                    };
                    if let Some(object) = doc.as_object_mut() {
                        object.insert("birth_year".to_owned(), json!(year));
                    }
                }
                // Two ticks, stored as booleans. Anything that is neither a yes nor a no is refused:
                // a fee that quietly halved is worse than a rejected write.
                for key in ["paid", "discounted"] {
                    let Some(value) = doc.get(key) else { continue };
                    let ticked = match crate::helpers::text(value).trim().to_ascii_lowercase().as_str() {
                        "" | "false" | "no" | "0" => false,
                        "true" | "yes" | "1" => true,
                        _ => return Err(crate::Invalid::at(key, &format!("'{key}' is a yes or a no"))),
                    };
                    doc[key] = json!(ticked);
                }
                Ok(())
            }
            "stage_results" => {
                if trimmed(doc, "stage_id").is_empty() {
                    return Err(crate::Invalid::at("stage_id", "a stage result must say which stage it belongs to"));
                }
                if trimmed(doc, "competitor_id").is_empty() {
                    return Err(crate::Invalid::at("competitor_id", "a stage result must say whose it is"));
                }
                if let Some(elapsed) = doc.get("elapsed_seconds").filter(|v| !v.is_null()) {
                    let seconds = elapsed.as_i64().filter(|_| elapsed.is_i64());
                    if !matches!(seconds, Some(0..)) {
                        return Err(crate::Invalid::at("elapsed_seconds", "an elapsed time cannot be negative"));
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn compute_knowing(&self, function: &str, request: &Request<'_>, kept: Option<&crate::reuse::Memo>) -> Result<Value> {
        stage::knowing(kept.and_then(reads::known_rounds), || self.compute(function, request))
    }

    fn compute(&self, function: &str, request: &Request<'_>) -> Result<Value> {
        // One runner's several legs, each read against its own.
        let legs = teams::told_apart(request);
        let request = &Request { readouts: legs.as_deref().unwrap_or(request.readouts), ..*request };
        match function {
            "import_entries" => crate::exchange::plan_import(
                request,
                &crate::exchange::EntryShape {
                    new_class: |name| json!({ "name": name }),
                    sex: true,
                    email: true,
                    vacancies: true,
                    rounds: Some(stage::ordered_stage_ids),
                },
            ),
            "compute_stage" => Ok(Value::Array(stage::compute_stage(request)?)),
            "draw_heats" => splits::draw_heats(request),
            "make_finals" => splits::make_finals(request),
            "check_teams" => Ok(teams::check_teams(request)),
            "place_members" => Ok(teams::place_members(request)),
            "make_teams" => Ok(teams::make_teams(request)),
            "team_categories" => Ok(teams::team_categories(request)),
            "course_variations" => course::variations_of(request),
            "deal_variations" => start_list::deal_variations(request),
            "check_start_list" => start_list::check_start_list(request),
            "read_ranking" => draw::read_ranking(request),
            "tasks" => Ok(Value::Array(tasks::tasks(request))),
            "still_out" => stage::still_out_limited(request),
            "collect_controls" => stage::collect_controls(request),
            "unknown_cards" => Ok(Value::Array(exchange::unknown_cards(request))),
            "read_check_punches" => exchange::read_check_punches(request),
            "read_start_list" => exchange::read_start_list(request),
            "read_class_ids" => exchange::read_class_ids(request),
            "assign_bibs" => exchange::assign_bibs(request),
            "export_start_list" => exchange::export_start_list(request),
            "export_world_ranking" => exchange::export_world_ranking(request),
            "export_results" => exchange::export_results(request),
            "plan_start_rows" => start_rows::plan_start_rows(request),
            "compute_overall" => Ok(Value::Array(overall::compute_overall(request))),
            "chasing_starts" => Ok(Value::Array(chase::chasing_starts(request))),
            // **A drawn list as operations, not as documents.** A redraw is a replacement of
            // *this stage's* rows, and `ApplyMode::Replace` empties the whole collection —
            // which on a series would take the other stages' lists with it. Saying exactly
            // what to delete is the shape the runner already offers for a flow that does not
            // fit "write these documents into that collection".
            "generate_stage_start_list" => {
                let stage_id =
                    request.input_object().get("stage_id").map(crate::helpers::text).unwrap_or_default();
                let (rows, spare) = start_list::draw_with_spare_places(request)?;
                // **The spare places first.** They are entries the rows below point at, and a
                // job is applied in order — writing a start-list row before the competitor it
                // names would leave, for as long as the job takes, a list with a reference to
                // nothing in it. Their ids are made by the draw rather than by the store, so
                // this list can hold both halves at once; see `spare_places`.
                let mut operations: Vec<Value> = spare
                    .into_iter()
                    .map(|doc| {
                        json!({ "op": "create", "plugin_id": "multiday",
                                "collection": "competitors", "doc": doc })
                    })
                    .collect();
                operations.extend(
                    request
                        .data
                        .get("start_list")
                        .iter()
                        .filter(|row| crate::helpers::field(row, "stage_id") == stage_id)
                        .map(|row| {
                            json!({ "op": "delete", "plugin_id": "multiday",
                                    "collection": "start_list", "id": crate::helpers::field(row, "id") })
                        }),
                );
                operations.extend(rows.into_iter().map(|doc| {
                    json!({ "op": "create", "plugin_id": "multiday",
                            "collection": "start_list", "doc": doc })
                }));
                Ok(json!({ "operations": operations }))
            }
            "invent_categories" => Ok(invent::programme(request)),
            "invent_courses" => invent::invent_courses(request),
            "invent_entries" => {
                // The field, and the classes to enter it in where the event has none.
                //
                // **No courses.** It used to add those too, on the reasoning that an empty
                // event needs all three — but it did it whether or not the event already had
                // courses, so pressing it on an arranged event quietly added a second set of
                // them, and the classes were then on two courses each. `invent_courses` is
                // the one that makes courses, and it says so on the button.
                invent::entries(request)
            }
            "invent_punches" => invent::invent_punches(request),
            "readout_outcomes" => Ok(invent::readout_outcomes()),
            "invent_readout" => invent::invent_readout(request),
            "public_view" => public::public_view(request),
            other => bail!("multiday has no function '{other}'"),
        }
    }
}

/// A gender as an entry stores it — `M`, `F`, or empty for not given — from what a person,
/// a file or the register wrote: IOF's letters, the Hungarian ones (`N` for nő, `H`/`FFI` for
/// férfi) and the words. `None` for anything else.
pub(crate) fn sex_of(given: &str) -> Option<&'static str> {
    match given.trim().to_lowercase().as_str() {
        "" => Some(""),
        "m" | "male" | "man" | "men" | "h" | "férfi" | "ffi" | "fiú" => Some("M"),
        "f" | "w" | "n" | "d" | "female" | "woman" | "women" | "nő" | "női" | "lány" => Some("F"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ordered_categories;
    use crate::helpers::field;

    #[test]
    fn classes_follow_their_position_and_the_unplaced_go_last_by_name() {
        let categories = vec![
            json!({ "id": "a", "name": "F21" }),
            json!({ "id": "b", "name": "M21", "position": 1 }),
            json!({ "id": "c", "name": "F12", "position": 2 }),
            json!({ "id": "d", "name": "E10" }),
        ];
        let names: Vec<String> = ordered_categories(&categories).iter().map(|c| field(c, "name")).collect();
        assert_eq!(names, ["M21", "F12", "E10", "F21"]);
    }

    #[test]
    fn an_entry_keeps_its_gender_as_a_letter_and_refuses_anything_else() {
        use crate::Format;
        let format = super::Multiday;
        let mut doc = json!({ "name": "Anna", "category_id": "c", "sex": "Nő" });
        format.validate("competitors", &mut doc).unwrap();
        assert_eq!(doc["sex"], "F");
        let mut doc = json!({ "name": "Béla", "category_id": "c", "sex": "male" });
        format.validate("competitors", &mut doc).unwrap();
        assert_eq!(doc["sex"], "M");
        let mut doc = json!({ "name": "Cili", "category_id": "c", "sex": "" });
        format.validate("competitors", &mut doc).unwrap();
        assert_eq!(doc["sex"], "");
        let mut doc = json!({ "name": "Dani", "category_id": "c", "sex": "x" });
        assert!(format.validate("competitors", &mut doc).is_err());
    }

    #[test]
    fn a_class_says_whose_it_is_by_the_naming_it_belongs_to() {
        use crate::invent::{hungarian_classes, sex_for};
        let hungarian = hungarian_classes(["F21E", "N21E"].into_iter());
        assert!(hungarian);
        assert_eq!(sex_for("F21E", hungarian), Some("M"));
        assert_eq!(sex_for("N14", hungarian), Some("F"));
        assert!(!hungarian_classes(["M21", "W21", "F21"].into_iter()));
        assert_eq!(sex_for("F21", false), Some("F"));
        assert_eq!(sex_for("M21", false), Some("M"));
        assert_eq!(sex_for("Open", false), None);
        assert_eq!(sex_for("Direct", true), None);
    }
}
