//! **The knock-out sprint** (IOF 12.24–12.25, 24.15–24.16): a qualification in parallel heats, then
//! rounds of mass starts of six, each making the next. `docs/COMPETITION_SETUP.md`.
//!
//! The rounds are stages of kind [`KNOCKOUT`], counted from the end: the last is the final, the one
//! before it three semi-finals, the one before that six quarter-finals. A category too small for all
//! of them joins later. Who runs which heat is [`allocate`]d from the round before and carried out by
//! [`make`], which the finals page runs like any other finals.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::Request;
use crate::helpers::{field, integer, shuffle, text, trimmed};

use super::splits::{self, QUALIFICATION, Qualified};
use super::stage;

pub const KNOCKOUT: &str = "knockout";

/// Runners in one heat.
const SIX: usize = 6;
/// How many go on from a heat: to the semi-finals, to the final.
const ON_TO_SEMI: usize = 3;
const ON_TO_FINAL: usize = 2;

/// The order the places of three qualification heats are ranked in: the winner of heat 3 first, then
/// of heat 1, then of heat 2; by place. Both of the rulebook's tables are this and a snake.
const HEATS_BY_PLACE: [[usize; 3]; 12] = [
    [3, 1, 2], [1, 3, 2], [3, 1, 2], [3, 2, 1], [2, 3, 1], [3, 2, 1],
    [2, 3, 1], [2, 1, 3], [1, 2, 3], [2, 1, 3], [1, 2, 3], [1, 3, 2],
];

/// The knock-out stages, first to last; none of them is no knock-out.
pub fn rounds<'a>(request: &'a Request<'a>) -> Vec<&'a Value> {
    stage::ordered_stages(request).into_iter().filter(|s| splits::kind_of(s) == KNOCKOUT).collect()
}

pub fn is_knockout(request: &Request<'_>) -> bool {
    request.data.get("stages").iter().any(|s| splits::kind_of(s) == KNOCKOUT)
}

/// How many heats a category's qualification is run in.
pub fn heats_for(request: &Request<'_>, entered: usize) -> usize {
    let most = request.setting_i64("ko_heats", 3).clamp(1, 3) as usize;
    // Parallel heats are for a field: under six in each, they are one.
    if entered >= most * SIX { most } else { 1 }
}

/// How many heats a round has, by how far it is from the last.
fn heats_at(from_end: usize) -> usize {
    match from_end {
        0 => 1,
        1 => 3,
        _ => 6,
    }
}

/// The rounds one category runs: its own answer (`ko_from`), else as many as its field fills.
fn path<'a>(request: &'a Request<'a>, base: &Value) -> Vec<&'a Value> {
    let all = rounds(request);
    let entered = request
        .data
        .get("competitors")
        .iter()
        .filter(|c| field(c, "category_id") == field(base, "id") && !super::is_vacant(c))
        .filter(|c| source(request).is_some_and(|q| super::enters(c, &field(q, "id"))))
        .count();
    let wanted = match trimmed(base, "ko_from").as_str() {
        "quarter" => 3,
        "semi" => 2,
        "final" => 1,
        _ if entered > 6 * SIX => 3,
        _ if entered > SIX => 2,
        _ => 1,
    };
    all[all.len().saturating_sub(wanted.min(3))..].to_vec()
}

/// The qualification the knock-out comes from.
fn source<'a>(request: &'a Request<'a>) -> Option<&'a Value> {
    let first = rounds(request).first().map(|s| field(s, "id"))?;
    stage::ordered_stages(request)
        .into_iter()
        .take_while(|s| field(s, "id") != first)
        .filter(|s| splits::kind_of(s) == QUALIFICATION)
        .last()
}

/// One category's round: who runs which heat.
#[derive(Debug, Default)]
pub struct Round {
    pub heats: Vec<Vec<Qualified>>,
    /// Where the runners choose their heats themselves: who has not yet, in the order they choose.
    pub choosing: Vec<Qualified>,
    pub out: Vec<Qualified>,
}

/// Who goes on from a heat and who with them for being tied, by place and then by lot.
fn cut(heat: &[Qualified], through: usize, seed: i64) -> (Vec<Qualified>, Vec<Qualified>, Vec<Qualified>) {
    let mut placed: Vec<Qualified> = shuffle(heat.iter().filter(|r| r.place.is_some()).cloned().collect(), seed);
    placed.sort_by_key(|r| r.place);
    let last = placed.get(through.wrapping_sub(1)).and_then(|r| r.place);
    let mut on = placed;
    let mut rest = on.split_off(through.min(on.len()));
    let extra: Vec<Qualified> = rest.iter().take_while(|r| last.is_some() && r.place == last).cloned().collect();
    rest.drain(..extra.len());
    rest.extend(heat.iter().filter(|r| r.place.is_none()).cloned());
    (on, extra, rest)
}

/// Extra runners over the heats of the next round: at random, and as evenly as they go.
fn spread(heats: &mut [Vec<Qualified>], extra: Vec<Qualified>, seed: i64) {
    let mut order: Vec<usize> = shuffle((0..heats.len()).collect(), seed);
    for (nth, runner) in shuffle(extra, seed + 1).into_iter().enumerate() {
        if nth % order.len() == 0 {
            // Into the emptier heats first, where places were left vacant.
            order.sort_by_key(|h| heats[*h].len().max(SIX));
        }
        heats[order[nth % order.len()]].push(runner);
    }
}

/// From the qualification: so many of each heat, by the table.
fn from_qualification(runners: &[Qualified], from: usize, to: usize, seed: i64) -> Round {
    let per_heat = (to * SIX) / from.max(1);
    let mut round = Round { heats: vec![Vec::new(); to], ..Default::default() };
    let mut extras = Vec::new();
    for heat in 0..from {
        let mine: Vec<Qualified> = runners.iter().filter(|r| r.heat == heat).cloned().collect();
        let (on, extra, rest) = cut(&mine, per_heat, seed + heat as i64);
        for (i, runner) in on.into_iter().enumerate() {
            let within = match from {
                1 => 0,
                3 => HEATS_BY_PLACE[i % 12].iter().position(|h| *h == heat + 1).unwrap_or(0),
                _ => if i % 2 == 0 { heat } else { from - 1 - heat },
            };
            round.heats[snake(i * from + within, to)].push(runner);
        }
        extras.extend(extra);
        round.out.extend(rest);
    }
    for heat in &mut round.heats {
        heat.sort_by_key(|r| r.place);
    }
    spread(&mut round.heats, extras, seed);
    round
}

/// The heat a rank goes to, back and forth over them; six quarter-finals in the order that brings
/// the best of them together last.
fn snake(rank: usize, heats: usize) -> usize {
    let (row, at) = (rank / heats, rank % heats);
    let column = if row % 2 == 0 { at } else { heats - 1 - at };
    if heats == 6 { [0, 2, 4, 5, 3, 1][column] } else { column }
}

/// The order qualified runners choose their quarter-finals in: 7th to 12th, 6th to 1st, then the rest.
fn choosing_order(runners: &mut [Qualified]) {
    let rank = |r: &Qualified| (r.place.unwrap_or(99) - 1) * 3 + (2 - r.heat as i64) + 1;
    runners.sort_by_key(|r| match rank(r) {
        n @ 7..=12 => n - 7,
        n @ 1..=6 => 6 + (6 - n),
        n => n,
    });
}

/// Works out one category's heats on a stage; nothing where it does not run it.
pub fn allocate(request: &Request<'_>, base: &Value, stage_id: &str, moves: &Map<String, Value>) -> Option<Round> {
    let base_id = field(base, "id");
    let path = path(request, base);
    let at = path.iter().position(|s| field(s, "id") == stage_id)?;
    let to = heats_at(path.len() - 1 - at);
    let seed = request.setting_i64("draw_seed", crate::invent::SEED) + at as i64 * 1009 + base_id.bytes().map(i64::from).sum::<i64>();
    let before = if at == 0 { source(request)? } else { path[at - 1] };
    let (runners, _) = splits::qualified(request, before, &base_id);
    let from = runners.iter().map(|r| r.heat + 1).max().unwrap_or(1);
    let mut round = if at == 0 {
        from_qualification(&runners, from, to, seed)
    } else {
        // Two neighbouring quarter-finals make a semi-final, the semi-finals the final.
        let through = if to == 1 { ON_TO_FINAL } else { ON_TO_SEMI };
        let abc = to == 1 && request.setting_str("ko_finals", "a") == "abc";
        let mut round = Round { heats: vec![Vec::new(); if abc { 3 } else { to }], ..Default::default() };
        let mut extras = Vec::new();
        for heat in 0..from {
            let mine: Vec<Qualified> = runners.iter().filter(|r| r.heat == heat).cloned().collect();
            let (on, extra, rest) = cut(&mine, through, seed + heat as i64);
            round.heats[if to == 1 { 0 } else { heat / 2 }].extend(on);
            extras.extend(extra);
            if abc {
                let (second, tied, third) = cut(&rest, ON_TO_FINAL, seed + 7 + heat as i64);
                round.heats[1].extend(second.into_iter().chain(tied));
                let (ran, did_not): (Vec<_>, Vec<_>) = third.into_iter().partition(|r| !r.absent);
                round.heats[2].extend(ran);
                round.out.extend(did_not);
            } else {
                round.out.extend(rest);
            }
        }
        if abc {
            round.heats[0].extend(extras);
        } else {
            spread(&mut round.heats, extras, seed);
        }
        round
    };
    // Chosen by the runners: nobody is in a heat they did not name.
    if at == 0 && to > 1 && request.setting_str("ko_allocation", "table") == "choice" {
        let mut all: Vec<Qualified> = round.heats.iter_mut().flat_map(std::mem::take).collect();
        choosing_order(&mut all);
        round.choosing = all;
    }
    let letters = letters(round.heats.len(), to);
    for (id, wanted) in moves {
        let Some(runner) = runners.iter().find(|r| r.id == *id) else { continue };
        round.heats.iter_mut().chain([&mut round.choosing, &mut round.out]).for_each(|group| group.retain(|r| r.id != *id));
        match letters.iter().position(|l| *l == text(wanted)) {
            Some(heat) => round.heats[heat].push(runner.clone()),
            None => round.out.push(runner.clone()),
        }
    }
    Some(round)
}

/// What a round's heats are called in a choice: `1`… or the finals' `A`, `B`, `C`.
fn letters(count: usize, to: usize) -> Vec<String> {
    (0..count).map(|n| if to == 1 { ((b'A' + n as u8) as char).to_string() } else { (n + 1).to_string() }).collect()
}

/// `make_finals` on a knock-out stage: the plan, and the operations that carry it out.
pub fn make(request: &Request<'_>, round: &Value, moves: &Map<String, Value>, again: bool) -> Result<(Vec<Value>, Vec<Value>)> {
    let stage_id = field(round, "id");
    if source(request).is_none() {
        bail!("a knock-out round needs a qualification before it");
    }
    let people = crate::helpers::index_by_id(request.data.get("competitors"));
    let after: Vec<String> =
        rounds(request).iter().map(|s| field(s, "id")).skip_while(|id| *id != stage_id).skip(1).collect();
    let (mut plan, mut operations) = (Vec::new(), Vec::new());
    // Every heat with its runners, in the order they go.
    let mut going: Vec<(String, Vec<String>)> = Vec::new();
    for base in super::ordered_categories(request.data.get("categories")).into_iter().filter(|c| !splits::is_split(c)) {
        let base_id = field(base, "id");
        let mut heats_here = Vec::new();
        let entrants: Vec<&Value> = request
            .data
            .get("competitors")
            .iter()
            .filter(|c| field(c, "category_id") == base_id && !super::is_vacant(c))
            .collect();
        if entrants.is_empty() {
            continue;
        }
        // Run already: its heats are as they were run.
        let over = splits::made_and_run(request, round, &base_id);
        let before = operations.len();
        let Some(made) = allocate(request, base, &stage_id, moves) else {
            // A field too small for this round: nobody of it runs here.
            operations.extend(
                entrants.iter().filter_map(|c| splits::placed(request, c, &stage_id, None, false)).map(|d| splits::write("update", "competitors", &d)),
            );
            continue;
        };
        let to = if made.heats.len() > 3 { 6 } else { heats_at(after.len()) };
        let names = letters(made.heats.len(), to);
        let by = match to {
            6 => splits::BY_QUARTER,
            3 => splits::BY_SEMI,
            _ => splits::BY_FINAL,
        };
        let single = made.heats.len() == 1;
        let mut moved = 0;
        let mut shown = Vec::new();
        let mut running = HashSet::new();
        let show = |runner: &Qualified, person: &Value, moved: bool| {
            json!({ "id": runner.id, "name": field(person, "name"), "club": field(person, "club"), "heat": runner.heat + 1,
                    "place": runner.place, "time_seconds": runner.time, "by_hand": moves.contains_key(&runner.id), "moved": moved,
                    "absent": runner.absent })
        };
        for (n, heat) in made.heats.iter().enumerate() {
            let class = (!single).then(|| {
                let (doc, operation) = splits::split_doc(request, base, &stage_id, by, n);
                operations.extend(operation);
                doc
            });
            let class_id = class.as_ref().map(|c| field(c, "id"));
            heats_here.push((class_id.clone().unwrap_or_else(|| base_id.clone()), heat.iter().map(|r| r.id.clone()).collect::<Vec<_>>()));
            let mut runners = Vec::new();
            for runner in heat {
                let Some(person) = people.get(&runner.id) else { continue };
                running.insert(runner.id.clone());
                let doc = splits::placed(request, person, &stage_id, class_id.as_deref(), true);
                moved += usize::from(doc.is_some());
                runners.push(show(runner, person, doc.is_some()));
                operations.extend(doc.map(|d| splits::write("update", "competitors", &d)));
            }
            shown.push(json!({ "name": class.map(|c| field(&c, "name")).unwrap_or_else(|| field(base, "name")), "letter": names[n], "runners": runners }));
        }
        // The A final last, as everywhere.
        if by == splits::BY_FINAL {
            heats_here.reverse();
        }
        if over && !again {
            for (class, runners) in &mut heats_here {
                *runners = entrants
                    .iter()
                    .filter(|c| super::enters(c, &stage_id) && splits::class_in(c, &stage_id) == *class)
                    .map(|c| field(c, "id"))
                    .collect();
            }
        }
        going.extend(heats_here.into_iter().filter(|(_, runners)| !runners.is_empty()));
        // Whoever does not run it runs none after it either.
        for person in entrants.iter().filter(|c| !running.contains(&field(c, "id"))) {
            let mut doc = splits::placed(request, person, &stage_id, None, false);
            for later in &after {
                doc = splits::placed(request, doc.as_ref().unwrap_or(person), later, None, false).or(doc);
            }
            operations.extend(doc.map(|d| splits::write("update", "competitors", &d)));
        }
        let listed = |group: &[Qualified]| -> Vec<Value> {
            group.iter().filter_map(|r| Some(show(r, people.get(&r.id)?, false))).collect()
        };
        if over && !again {
            operations.truncate(before);
        }
        plan.push(json!({ "category_id": base_id, "name": field(base, "name"), "entrants": entrants.len(), "groups": shown, "run": over,
                          "choosing": listed(&made.choosing), "out": listed(&made.out), "moved": moved }));
    }
    operations.extend(start_list(request, round, &going));
    Ok((plan, operations))
}

/// The round's start list as its heats are now, written where it differs: there is no time between
/// two rounds to draw one. A heat somebody gave another minute keeps it.
fn start_list(request: &Request<'_>, round: &Value, going: &[(String, Vec<String>)]) -> Vec<Value> {
    let stage_id = field(round, "id");
    let gap = stage::option_i64(request, round, "ko_gap_minutes", 10).max(0);
    let held: HashMap<String, &Value> = request
        .data
        .get("start_list")
        .iter()
        .filter(|r| field(r, "stage_id") == stage_id)
        .map(|r| (field(r, "competitor_id"), r))
        .collect();
    let mut operations = Vec::new();
    let mut listed = HashSet::new();
    for (nth, (class, runners)) in going.iter().enumerate() {
        let given = held.values().find(|r| field(r, "category_id") == *class).and_then(|r| r.get("start_minute")).and_then(integer);
        let at = given.unwrap_or(nth as i64 * gap);
        for who in runners {
            listed.insert(who.clone());
            let mut doc = held.get(who).map(|r| (*r).clone()).unwrap_or_else(|| json!({ "id": format!("{stage_id}-{who}") }));
            for (key, value) in [("stage_id", json!(stage_id)), ("category_id", json!(class)), ("competitor_id", json!(who)), ("start_minute", json!(at)), ("method", json!("mass"))] {
                doc[key] = value;
            }
            match held.get(who) {
                Some(stored) if **stored == doc => {}
                Some(_) => operations.push(splits::write("update", "start_list", &doc)),
                None => operations.push(splits::write("create", "start_list", &doc)),
            }
        }
    }
    operations.extend(held.iter().filter(|(who, _)| !listed.contains(*who)).map(|(_, row)| {
        json!({ "op": "delete", "plugin_id": "multiday", "collection": "start_list", "id": field(row, "id") })
    }));
    operations
}

/// The start of a knock-out round: each heat on one minute, one heat after another, the categories
/// in their order. `(category, competitor, minute)`.
pub fn starts(request: &Request<'_>, round: &Value, first: i64) -> Vec<(String, String, i64)> {
    let stage_id = field(round, "id");
    let gap = stage::option_i64(request, round, "ko_gap_minutes", 10).max(0);
    let categories = request.data.get("categories");
    let mut at = first;
    let mut out = Vec::new();
    for base in super::ordered_categories(categories).into_iter().filter(|c| !splits::is_split(c)) {
        let base_id = field(base, "id");
        let mut heats: Vec<String> = splits::splits_on(categories, &base_id, &stage_id).iter().map(|c| field(c, "id")).collect();
        // The A final last, as everywhere.
        if splits::splits_on(categories, &base_id, &stage_id).iter().any(|c| trimmed(c, "split_by") == splits::BY_FINAL) {
            heats.reverse();
        }
        heats.push(base_id.clone());
        for heat in heats {
            let runners: Vec<String> = request
                .data
                .get("competitors")
                .iter()
                .filter(|c| field(c, "category_id") == base_id && !super::is_vacant(c))
                .filter(|c| super::enters(c, &stage_id) && splits::class_in(c, &stage_id) == heat)
                .map(|c| field(c, "id"))
                .collect();
            if !runners.is_empty() {
                out.extend(runners.into_iter().map(|id| (heat.clone(), id, at)));
                at += gap;
            }
        }
    }
    out
}

/// How far somebody came and how they did there, for the final list: smaller is better. The second
/// half breaks ties inside the final and the semi-finals by the rounds before (24.15). A place is
/// with whether it was none, which comes after the last of those placed since the rules of 2027 and
/// is level with it before.
type Standing = (i64, Finish, Vec<Finish>);
type Finish = (i64, bool);

/// The result of the whole race, by category.
pub fn standings(request: &Request<'_>) -> Vec<Value> {
    let categories = request.data.get("categories");
    let Some(source) = source(request) else { return Vec::new() };
    let after_the_placed = super::rules::iof_from_2027(&request.setting_str("rules", super::rules::CLUB));
    let mut out = Vec::new();
    for base in splits::bases(request) {
        let base_id = field(base, "id");
        let path = path(request, base);
        let (qualifying, _) = splits::qualified(request, source, &base_id);
        let mut by_round: Vec<HashMap<String, Qualified>> = Vec::new();
        for round in &path {
            by_round.push(splits::qualified(request, round, &base_id).0.into_iter().map(|q| (q.id.clone(), q)).collect());
        }
        let mut rows: Vec<(Standing, Value)> = Vec::new();
        for runner in &qualifying {
            let person = request.data.get("competitors").iter().find(|c| field(c, "id") == runner.id);
            // Out of the whole race, not of one heat of it: no place in it.
            let disqualified = person.is_some_and(|p| trimmed(p, "status") == "DSQ");
            // The last round they were put into, if any was made.
            let reached = path.iter().enumerate().rev().find(|(n, round)| {
                round.get("finals_made") == Some(&Value::Bool(true)) && by_round[*n].contains_key(&runner.id)
            });
            let standing: Option<Standing> = match reached {
                _ if disqualified => None,
                None => runner.place.map(|place| (1000, (place, false), Vec::new())),
                Some((n, round)) => {
                    let from_end = path.len() - 1 - n;
                    let here = &by_round[n][&runner.id];
                    let out_there = here.place.is_none() && here.absent && here.time.is_none();
                    // Not placed is last there, and so is anybody behind the sixth.
                    let capped = |q: &Qualified| -> Finish { (q.place.unwrap_or(SIX as i64).min(SIX as i64), after_the_placed && q.place.is_none()) };
                    let class = person.map(|p| splits::class_in(p, &field(round, "id"))).unwrap_or_default();
                    let letter = categories
                        .iter()
                        .find(|c| field(c, "id") == class && trimmed(c, "split_by") == splits::BY_FINAL)
                        .and_then(|c| c.get("split"))
                        .and_then(integer)
                        .unwrap_or(1);
                    let earlier = |back: usize| -> Vec<Finish> {
                        (0..n).rev().take(back).filter_map(|m| by_round[m].get(&runner.id)).map(capped).collect()
                    };
                    let countback = match from_end {
                        0 => earlier(n),
                        1 => earlier(1),
                        _ => Vec::new(),
                    };
                    // Still to run it: in nobody's place yet.
                    if out_there && !ran(request, round, &base_id) { None } else { Some((from_end as i64 * 10 + letter, capped(here), countback)) }
                }
            };
            let label = reached
                .and_then(|(_, round)| {
                    let class = splits::class_in(person?, &field(round, "id"));
                    let name = categories.iter().find(|c| field(c, "id") == class && splits::is_split(c)).map(|c| field(c, "name"));
                    Some(name.unwrap_or_else(|| field(round, "name")))
                })
                .unwrap_or_default();
            let last = reached.map(|(n, _)| &by_round[n][&runner.id]).unwrap_or(runner);
            rows.push((
                standing.clone().unwrap_or((i64::MAX, (i64::MAX, true), Vec::new())),
                json!({
                    "competitor_id": runner.id,
                    "category_id": base_id,
                    "total_seconds": Value::Null,
                    "stages_counted": 1 + reached.map_or(0, |(n, _)| n as i64 + 1),
                    "stages_absent": 0,
                    "status": match (&standing, last.absent) {
                        _ if disqualified => "DSQ",
                        (Some(_), _) => "OK",
                        (None, true) => "RUNNING",
                        (None, false) => "MP",
                    },
                    "place": Value::Null,
                    "final": label,
                }),
            ));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let mut place = 0;
        let mut previous: Option<Standing> = None;
        for (nth, (standing, mut row)) in rows.into_iter().enumerate() {
            if standing.0 != i64::MAX {
                if previous.as_ref() != Some(&standing) {
                    place = nth as i64 + 1;
                }
                row["place"] = json!(place);
                previous = Some(standing);
            }
            out.push(row);
        }
    }
    out
}

/// Whether anybody of the category has a card read in a round.
pub(super) fn ran(request: &Request<'_>, round: &Value, base_id: &str) -> bool {
    splits::qualified(request, round, base_id).0.iter().any(|q| !q.absent)
}

/// **Which round a read is of**, when the rounds are run one after another and nobody at the finish
/// has to switch: the last of the runner's own starts that day before the read's finish. Only where
/// the stage it was read into cannot be right — the finish is before that start, or after a later one
/// of theirs — so a read somebody moved on purpose stays. By read; empty for any other race.
pub fn rounds_of_reads(request: &Request<'_>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if !is_knockout(request) {
        return out;
    }
    let mut starts: HashMap<String, Vec<(String, i64, String)>> = HashMap::new();
    let days: BTreeMap<String, (String, i64)> = stage::ordered_stages(request)
        .into_iter()
        .map(|s| (field(s, "id"), (stage::stage_date(request, s), stage::zero_time(request, s))))
        .collect();
    let people = crate::helpers::index_by_id(request.data.get("competitors"));
    for row in request.data.get("start_list") {
        let stage_id = field(row, "stage_id");
        let (Some((day, zero)), Some(minute)) = (days.get(&stage_id), row.get("start_minute").and_then(integer)) else { continue };
        let who = field(row, "competitor_id");
        if people.get(&who).is_some_and(|c| super::enters(c, &stage_id)) {
            starts.entry(who).or_default().push((day.clone(), zero + minute * 60, stage_id));
        }
    }
    let by_card: HashMap<String, String> =
        people.values().map(|c| (trimmed(c, "si_card"), field(c, "id"))).filter(|(card, _)| !card.is_empty()).collect();
    for read in request.readouts {
        let who = match crate::helpers::whose(read) {
            crate::helpers::Whose::Stated(id) => id.to_owned(),
            crate::helpers::Whose::Nobody => continue,
            crate::helpers::Whose::ByCard => match by_card.get(&trimmed(read, "card_number")) {
                Some(id) => id.clone(),
                None => continue,
            },
        };
        let Some(finish) = read.get("punches").and_then(Value::as_array).and_then(|p| crate::helpers::punch_time(p, "FINISH")) else { continue };
        let stamped = field(read, "stage_id");
        let Some(mine) = starts.get(&who) else { continue };
        let day = days.get(&stamped).map(|(day, _)| day.clone()).unwrap_or_default();
        let round = mine.iter().filter(|(d, at, _)| *d == day && *at < finish).max_by_key(|(_, at, _)| *at);
        if let Some((_, _, round)) = round
            && *round != stamped
        {
            out.insert(field(read, "id"), round.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heats_of(heats: usize, each: usize) -> Vec<Qualified> {
        (0..heats)
            .flat_map(|heat| {
                (1..=each).map(move |place| Qualified { id: format!("{place}H{}", heat + 1), heat, place: Some(place as i64), time: Some(600 + place as i64), absent: false })
            })
            .collect()
    }

    fn named(round: &Round) -> Vec<String> {
        round.heats.iter().map(|h| h.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn the_quarter_finals_are_the_rulebooks_table() {
        assert_eq!(
            named(&from_qualification(&heats_of(3, 20), 3, 6, 1)),
            [
                "1H3 4H1 5H2 8H3 9H1 12H2",
                "2H2 3H3 6H1 7H2 10H3 11H1",
                "1H1 4H2 5H3 8H1 9H2 12H3",
                "2H3 3H1 6H2 7H3 10H1 11H2",
                "1H2 4H3 5H1 8H2 9H3 12H1",
                "2H1 3H2 6H3 7H1 10H2 11H3",
            ]
        );
    }

    #[test]
    fn the_semi_finals_of_a_small_field_are_their_own_table() {
        assert_eq!(
            named(&from_qualification(&heats_of(3, 8), 3, 3, 1)),
            ["1H3 2H2 3H3 4H1 5H2 6H1", "1H1 2H3 3H1 4H2 5H3 6H2", "1H2 2H1 3H2 4H3 5H1 6H3"]
        );
        // One qualification heat, by the ranks in brackets.
        assert_eq!(named(&from_qualification(&heats_of(1, 20), 1, 3, 1))[0], "1H1 6H1 7H1 12H1 13H1 18H1");
    }

    #[test]
    fn everybody_tied_at_the_cut_goes_through() {
        let mut runners = heats_of(3, 20);
        for runner in runners.iter_mut().filter(|r| r.heat == 1 && r.place == Some(13)) {
            runner.place = Some(12);
        }
        let round = from_qualification(&runners, 3, 6, 1);
        assert_eq!(round.heats.iter().map(Vec::len).sum::<usize>(), 37);
        assert_eq!(round.heats.iter().map(Vec::len).max(), Some(7));
    }

    #[test]
    fn heats_are_chosen_from_the_seventh_down_then_the_first_six_backwards() {
        let mut runners = heats_of(3, 5);
        choosing_order(&mut runners);
        let order: Vec<&str> = runners.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(order[..12], ["3H3", "3H2", "3H1", "4H3", "4H2", "4H1", "2H1", "2H2", "2H3", "1H1", "1H2", "1H3"]);
        assert_eq!(order[12], "5H3");
    }
}
