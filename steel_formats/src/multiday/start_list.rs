//! One stage's start list.
//!
//! A stage race draws a start list per day, and how it is drawn changes with the day. The
//! first is a draw; the later ones are seeded by what has happened so far, because sending
//! the leader out first on day three is how you lose the race to the weather. There are
//! three shapes, and clubs use all of them:
//!
//! - `drawn`   — at random within each category, one every interval. Day one.
//! - `seeded`  — by the standings so far, **worst first**, so the leaders start last and
//!               finish together. The usual choice for a middle day.
//! - `pursuit` — everybody starts at their deficit behind the category leader, so the first
//!               across the line wins the series. The classic last day; the same arithmetic
//!               as [`chasing_starts`](super::chase::chasing_starts), which draws it for the
//!               final stage only.
//!
//! - `red_group` — the field, then the best ranked, then the world's, as a championship of middle
//!   or long distance has it ([`draw::red_group`]).
//!
//! **The order is one thing and the minutes another.** [`order_of`] says who goes before whom in
//! a class; start rows, or the class's own interval, say when. A drawn order keeps club-mates
//! apart over everybody on the same course; one earned by a result is left as it is.
//!
//! Vacant places are drawn in as empty slots, so a late entry gets a real start time without
//! renumbering everybody after them.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::helpers::{field, index_by, integer, shuffle, text};
use crate::Request;

use super::draw::{self, Clubs};
use super::{splits, teams};
use super::overall::{compute_overall_over, counting_stages};

/// Draws one stage's start list, and the spare places it had to make to do it.
///
/// Two lists because they go into one job in that order: the spare places are entries the
/// rows point at, and a row written before the competitor it names is a reference to nothing
/// for as long as the job takes.
pub fn draw_with_spare_places(request: &Request<'_>) -> Result<(Vec<Value>, Vec<Value>)> {
    let mut made = Vec::new();
    let mut rows = draw(request, &mut made)?;
    let stage_id = request.input_object().get("stage_id").map(text).unwrap_or_default();
    with_whole_teams(request, &stage_id, &mut rows);
    with_variations(request, &stage_id, &mut rows, &made);
    Ok((rows, made))
}

/// Draws one stage's start list, as the rows alone.
pub fn generate_stage_start_list(request: &Request<'_>) -> Result<Vec<Value>> {
    Ok(draw(request, &mut Vec::new())?)
}

fn draw(request: &Request<'_>, made: &mut Vec<Value>) -> Result<Vec<Value>> {
    let input = request.input_object();
    let stage_id = input.get("stage_id").map(text).unwrap_or_default();
    if stage_id.trim().is_empty() {
        bail!("say which stage to draw");
    }
    let stages = request.data.get("stages");
    if !stages.iter().any(|s| field(s, "id") == stage_id) {
        bail!("that stage is not part of this event");
    }

    let mut method = input.get("method").map(text).unwrap_or_else(|| "drawn".to_owned());
    // Not said, it is what each class's rules ask ([`usual_interval`]).
    let asked = input.get("interval_minutes").and_then(integer).map(|minutes| minutes.max(0));
    let interval = asked.unwrap_or(USUAL).max(1);
    let first = input.get("first_start_minute").and_then(integer).unwrap_or(0).max(0);
    // The event's seed, so drawing the same entries again draws the same list and anybody
    // holding the seed can check it. A `seed` in the call still wins, for a deliberate redraw.
    let seed = request.setting_i64("seed", request.setting_i64("draw_seed", crate::invent::SEED));

    let competitors = request.data.get("competitors");
    if competitors.is_empty() {
        bail!("nobody is entered yet, so there is nobody to draw");
    }

    // Which day this is, so a seeded or pursuit draw knows what "so far" means. The standings
    // are read up to the stage *before* this one — using this one's own results would seed a
    // day from its own outcome.
    // Every stage in day order, counting or not: which day comes before this one is a fact
    // about the calendar, and a training day sitting between two race days does not make the
    // day before it disappear.
    let ordered = super::stage::in_run_order(stages);
    // Each day draws from a seed of its own: one seed for the series would send a class off
    // in the same order every morning.
    let day = ordered.iter().position(|s| field(s, "id") == stage_id).unwrap_or(0) as i64;
    let seed = seed + day * 100_003;
    let previous = ordered
        .iter()
        .copied()
        .take_while(|s| field(s, "id") != stage_id)
        .last()
        .map(|s| field(s, "id"));

    // Standings through the previous day, when there is one and the method needs them.
    let mut standing_of: std::collections::HashMap<String, i64> = Default::default();
    if let Some(previous) = previous.as_deref()
        && (method == "seeded" || method == "pursuit")
    {
        let counting = counting_stages(stages);
        for row in compute_overall_over(request, &counting, Some(previous)) {
            let Some(total) = row.get("total_seconds").and_then(integer) else { continue };
            standing_of.insert(field(&row, "competitor_id"), total);
        }
    }
    // Seeded and pursuit are preferences, not demands. The first day has nothing to seed
    // from and neither does a series whose earlier days have no times yet, and refusing there
    // means somebody asking for "seeded" on the whole series has to remember which days are
    // eligible. So it falls back to a draw — and *says* it did, on every row, so a list that
    // is not what was asked for is not also a list nobody can tell apart.
    if previous.is_none() && (method == "seeded" || method == "pursuit") {
        method = "drawn".to_owned();
    }

    // **The spare places, made here rather than before the call.** A class that wants two
    // spare maps needs two entries with no name on them, drawn in like anybody else; they
    // used to be created by the browser in a loop before the draw was asked for, which meant
    // a redraw counted what was already there and topped it up, and a morning of redraws on a
    // slow connection could interleave the count with the creates. They are part of the draw
    // now: [`spare_places`] mints them with **stable ids**, so drawing five times makes the
    // same two rather than ten, and the caller applies the whole thing as one job.
    let vacancies = spare_places(request, &stage_id);
    // A free-start class is never drawn: its runners go when they are ready.
    let free = super::free_start_classes(request.data.get("categories"));
    // Only the entries running this round (`enters`): somebody in for day one alone has no
    // minute on day two, and neither has day one's spare place.
    let mut all: Vec<Value> = competitors
        .iter()
        .filter(|c| super::enters(c, &stage_id))
        // In the class they run this round: a heat, a final, else their own.
        .map(|c| splits::as_on(c, &stage_id))
        .filter(|c| !free.contains(&field(c, "category_id")))
        .collect();
    if teams::start_together(request) {
        // One runner stands for each team; somebody in none has nobody to start with.
        let standing: HashSet<String> = request
            .data
            .get("categories")
            .iter()
            .flat_map(|c| teams::units_of(request, &field(c, "id"), &stage_id))
            .filter_map(|(_, going)| going.first().map(|m| field(m, "id")))
            .collect();
        all.retain(|c| standing.contains(&field(c, "id")));
    }
    all.extend(vacancies.iter().map(|c| splits::as_on(c, &stage_id)));
    made.extend(vacancies);
    let entered = index_by(&all, "category_id");
    let mut entries = Vec::new();


    let clubs = Clubs::of(request);
    let stage = stages.iter().find(|s| field(s, "id") == stage_id).unwrap_or(&Value::Null);
    let parting = super::stage::option_str(request, stage, "separate_clubs", "apart") == "apart";
    // Which course each class runs: club-mates are kept apart on a course, not only in a class.
    let course_of: HashMap<String, String> = splits::docs_on(request, "courses", &stage_id)
        .iter()
        .flat_map(|c| {
            let classes = c.get("category_ids").and_then(Value::as_array).cloned().unwrap_or_default();
            classes.into_iter().map(|class| (text(&class), field(c, "id")))
        })
        .collect();

    // A knock-out round sends each of its heats off together, one heat after another.
    if splits::kind_of(stage) == super::knockout::KNOCKOUT {
        let people = crate::helpers::index_by_id(competitors);
        return Ok(super::knockout::starts(request, stage, first)
            .into_iter()
            .filter_map(|(class, who, at)| Some(minute(&stage_id, &class, people.get(&who)?, at, "mass")))
            .collect());
    }

    // **Start rows, where somebody has arranged them.** A row is one start line: the classes
    // on it go off in the row's order, one every so many minutes, in one continuous sequence
    // — which is what an interval start actually is, and what drawing each class on its own
    // interval cannot express, because two classes leaving from one line would be given the
    // same minutes.
    //
    // Not for a pursuit, whose minutes are the deficits themselves.
    let arranged = splits::docs_on(request, "start_rows", &stage_id);
    let rows: Vec<&Value> = arranged.iter().collect();
    // A final's order is its qualification's, by the race's own setting (`final_order`).
    let qualified = if method == "qualified" { splits::all_qualified(request, &stage_id) } else { HashMap::new() };
    let moved = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id).is_some_and(|round| splits::final_before(request, round).is_some());
    let final_order = if moved { "finals".to_owned() } else { request.setting_str("final_order", "time") };
    let order_in = |field_in: &[&Value], method: &str, seed: i64| -> (Vec<Value>, &'static str) {
        let (order, used) = match method {
            "qualified" => {
                let order = splits::by_qualification(shuffle(field_in.to_vec(), seed), &qualified, &final_order);
                (order, if final_order == "random" { "drawn" } else { "qualified" })
            }
            _ => order_of(field_in, method, &standing_of, seed),
        };
        (order.into_iter().cloned().collect(), used)
    };
    // Only a draw is rearranged to part club-mates; an order earned is left as it is.
    let drawn_order = |used: &str| matches!(used, "drawn" | "red_group");
    if !rows.is_empty() && method != "pursuit" {
        let rows = in_dependency_order(&rows)?;
        let classes_of = |row: &Value| -> Vec<String> {
            row.get("category_ids")
                .and_then(Value::as_array)
                .map(|ids| ids.iter().map(text).collect())
                .unwrap_or_default()
        };
        // **Zero is a mass start**, and that is the whole of how one is expressed. Whether a
        // class goes off together or at intervals is a property of that class in that round:
        // one round can send the elite off in a bunch and draw the rest.
        let interval_of = |row: &Value| {
            let widest = || classes_of(row).iter().filter_map(|c| entered.get(c).map(|people| usual_interval(request, &stage_id, c, people.len()))).max();
            row.get("interval_minutes").and_then(integer).or(asked).unwrap_or_else(|| widest().unwrap_or(USUAL)).max(0)
        };

        // **Clubs in time blocks** (V 8.1 g): every row gives its minutes to one block after
        // another, and a block begins when the one before it has left every row. The classes of
        // a row then take turns by block rather than one after another.
        let in_blocks = input.get("blocks").and_then(integer).unwrap_or(0).clamp(0, 12) as usize;
        if in_blocks > 1 {
            let everybody: Vec<&Value> = rows
                .iter()
                .flat_map(|row| classes_of(row))
                .flat_map(|class| entered.get(&class).cloned().unwrap_or_default())
                .collect();
            let of = draw::blocks(&everybody, &clubs, in_blocks, seed);
            // Rows that follow one another are one line.
            let mut lines: Vec<(Vec<&Value>, i64)> = Vec::new();
            let mut line_of: HashMap<String, usize> = HashMap::new();
            for row in &rows {
                let after = row.get("after_row_id").map(text).and_then(|id| line_of.get(&id).copied());
                let at = match after {
                    Some(line) => {
                        lines[line].0.push(*row);
                        line
                    }
                    None => {
                        lines.push((vec![*row], row.get("offset_minutes").and_then(integer).unwrap_or(first)));
                        lines.len() - 1
                    }
                };
                line_of.insert(field(row, "id"), at);
            }
            let mut begins = first;
            for block in 0..in_blocks {
                let mut ends = begins;
                for (line, offset) in &lines {
                    let mut at = begins + (offset - first).max(0);
                    let mut before: Option<(String, String)> = None;
                    for row in line {
                        for class in classes_of(row) {
                            let field_in: Vec<&Value> = entered
                                .get(&class)
                                .into_iter()
                                .flatten()
                                .copied()
                                .filter(|c| draw::block_of(c, &clubs, &of) == block)
                                .collect();
                            let mut order = shuffle(field_in, seed + at);
                            if parting {
                                order = draw::apart(order, &clubs, same_course(&before, &class, &course_of)).0;
                            }
                            for competitor in order {
                                entries.push(minute(&stage_id, &class, competitor, at, "drawn"));
                                at += interval_of(row).max(1);
                                before = Some((class.clone(), clubs.club(competitor)));
                            }
                        }
                    }
                    ends = ends.max(at);
                }
                begins = ends;
            }
            return Ok(entries);
        }

        // The minute after each drawn row's last start, for the rows that follow it.
        let mut next_free: HashMap<String, i64> = HashMap::new();
        for row in rows {
            let after = row.get("after_row_id").map(text).filter(|id| !id.is_empty());
            let offset = match after.as_ref().and_then(|id| next_free.get(id)) {
                Some(free) => free + row.get("gap_minutes").and_then(integer).unwrap_or(0).max(0),
                None => row.get("offset_minutes").and_then(integer).unwrap_or(first),
            };
            let row_interval = interval_of(row);
            let mut at = offset;
            let mut before: Option<(String, String)> = None;
            for together in side_by_side(&classes_of(row), request.data.get("categories")) {
                let mut lines: Vec<(String, Vec<Value>, &str)> = Vec::new();
                for category_id in together {
                    let field_in = entered.get(&category_id).map(Vec::as_slice).unwrap_or(&[]);
                    let (mut order, used) = order_in(field_in, &method, seed + at + lines.len() as i64);
                    if parting && drawn_order(used) && row_interval > 0 {
                        let previous = if lines.is_empty() { same_course(&before, &category_id, &course_of) } else { None };
                        order = draw::apart(order.iter().collect(), &clubs, previous).0.into_iter().cloned().collect();
                    }
                    lines.push((category_id, order, used));
                }
                // Parallel heats take turns, in the order of the heats (IOF 12.8); one class alone
                // is the ordinary case of it.
                if lines.len() > 1 && parting && row_interval > 0 && lines.iter().all(|(_, _, used)| drawn_order(used)) {
                    let course = course_of.get(&lines[0].0);
                    let one_course = course.is_some() && lines.iter().all(|(class, _, _)| course_of.get(class) == course);
                    let heats: Vec<Vec<&Value>> = lines.iter().map(|(_, order, _)| order.iter().collect()).collect();
                    let previous = same_course(&before, &lines[0].0, &course_of);
                    let parted = draw::taking_turns(&heats, &clubs, one_course, previous, seed + at);
                    let parted: Vec<Vec<Value>> = parted.into_iter().map(|heat| heat.into_iter().cloned().collect()).collect();
                    for (line, order) in lines.iter_mut().zip(parted) {
                        line.1 = order;
                    }
                }
                let longest = lines.iter().map(|(_, order, _)| order.len()).max().unwrap_or(0);
                for n in 0..longest {
                    for (category_id, order, used) in &lines {
                        let Some(competitor) = order.get(n) else { continue };
                        let how = if row_interval == 0 { "mass" } else { used };
                        entries.push(minute(&stage_id, category_id, competitor, at, how));
                        at += row_interval;
                        before = Some((category_id.clone(), clubs.club(competitor)));
                    }
                }
            }
            next_free.insert(field(row, "id"), at);
        }
        return Ok(entries);
    }

    for category in request.data.get("categories") {
        let category_id = field(category, "id");
        let field_in = entered.get(&category_id).map(Vec::as_slice).unwrap_or(&[]);
        if field_in.is_empty() {
            continue;
        }

        // What this category can actually be drawn by. A class where nobody has a time yet —
        // everybody entered late, or the whole class missed day one — has nothing to seed
        // with, whatever the rest of the series managed.
        let mut used = method.clone();
        if matches!(used.as_str(), "seeded" | "pursuit") && !field_in.iter().any(|c| standing_of.contains_key(&field(c, "id"))) {
            used = "drawn".to_owned();
        }

        if used == "pursuit" {
            // Everybody at their deficit behind this category's leader, so the first over the
            // line wins. Anyone with no time so far goes after the chase field.
            let scale = input.get("chase_scale_percent").and_then(integer).unwrap_or(100).clamp(1, 100);
            let max_gap_minutes =
                input.get("max_deficit_minutes").and_then(integer).unwrap_or(30);

            let best = field_in
                .iter()
                .filter_map(|c| standing_of.get(&field(c, "id")).copied())
                .min();

            let mut tail = first + max_gap_minutes + interval;
            for competitor in field_in {
                let mine = standing_of.get(&field(competitor, "id")).copied();
                let start = match (mine, best) {
                    (Some(mine), Some(best)) => {
                        let deficit = ((mine - best) * scale / 100) / 60;
                        first + deficit.min(max_gap_minutes)
                    }
                    // No time in the series so far: started after everybody who has one,
                    // rather than given a deficit that would be a guess.
                    _ => {
                        let at = tail;
                        tail += interval;
                        at
                    }
                };
                entries.push(json!({
                    "stage_id": stage_id,
                    "category_id": category.get("id").cloned().unwrap_or(Value::Null),
                    "competitor_id": competitor.get("id").cloned().unwrap_or(Value::Null),
                    "start_minute": start,
                    "method": "pursuit",
                }));
            }
            continue;
        }

        let (mut order, used) = order_in(field_in, &used, seed + category_id.chars().count() as i64);
        let interval = asked.unwrap_or_else(|| usual_interval(request, &stage_id, &category_id, field_in.len()));
        if parting && interval > 0 && drawn_order(used) {
            order = draw::apart(order.iter().collect(), &clubs, None).0.into_iter().cloned().collect();
        }
        let mut at = first;
        for competitor in &order {
            entries.push(minute(&stage_id, &category_id, competitor, at, if interval == 0 { "mass" } else { used }));
            at += interval;
        }
    }

    Ok(entries)
}

/// Minutes between two starts where nobody and no rule says.
const USUAL: i64 = 2;

/// The interval a class is drawn on when nobody says one: the shortest its rules allow, and a
/// relay's teams together (V 20.3).
fn usual_interval(request: &Request<'_>, stage_id: &str, class: &str, count: usize) -> i64 {
    if teams::form_of(request) == teams::RELAY {
        return 0;
    }
    shortest_interval(request, stage_id, class, count).unwrap_or(USUAL)
}

/// The shortest interval the race's rules allow a class of `count` starters on a stage.
fn shortest_interval(request: &Request<'_>, stage_id: &str, class: &str, count: usize) -> Option<i64> {
    let rules = request.setting_str("rules", super::rules::CLUB);
    shortest_interval_under(request, stage_id, class, count, &rules, "")
}

/// The same under a rule set named, for the planner of start rows, which may be asked to plan
/// by another than the race's own; `unsaid` is the distance a round that says none is taken as.
pub(super) fn shortest_interval_under(
    request: &Request<'_>,
    stage_id: &str,
    class: &str,
    count: usize,
    rules: &str,
    unsaid: &str,
) -> Option<i64> {
    let none = Value::Null;
    let stage = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id).unwrap_or(&none);
    let category = request.data.get("categories").iter().find(|c| field(c, "id") == class);
    let part = match splits::kind_of(stage).as_str() {
        splits::QUALIFICATION => super::rules::Part::Qualification,
        splits::FINAL => match category.and_then(|c| c.get("split")).and_then(integer) {
            None | Some(1) => super::rules::Part::TopFinal,
            Some(_) => super::rules::Part::LowerFinal,
        },
        _ => super::rules::Part::Whole,
    };
    let distance = match super::stage::option_str(request, stage, "distance", "").as_str() {
        "" | "none" => unsaid.to_owned(),
        said => said.to_owned(),
    };
    let name = category.map(|c| field(c, "name")).unwrap_or_default();
    teams::minimum_interval(request).or_else(|| super::rules::minimum_interval(rules, &distance, part, &name, count))
}

/// A race whose teams go off as one is drawn by team, one runner standing for each: the others
/// join them here — on the same minute, or for a relay's later legs on none, since theirs is the
/// changeover.
fn with_whole_teams(request: &Request<'_>, stage_id: &str, rows: &mut Vec<Value>) {
    if !teams::start_together(request) {
        return;
    }
    let relay = teams::form_of(request) == teams::RELAY;
    let people = crate::helpers::index_by_id(request.data.get("competitors"));
    let mut whole = Vec::new();
    for row in rows.drain(..) {
        let team = people.get(&field(&row, "competitor_id")).map(|c| field(c, "team_id")).unwrap_or_default();
        let sent = field(&row, "competitor_id");
        let method = row["method"].clone();
        let at = row["start_minute"].clone();
        whole.push(row);
        let mut rest: Vec<&&Value> = people
            .values()
            .filter(|c| !team.is_empty() && field(c, "team_id") == team && field(c, "id") != sent)
            .filter(|c| super::enters(c, stage_id) && !super::is_vacant(c))
            .collect();
        rest.sort_by_key(|c| (teams::place_of(c), field(c, "id")));
        whole.extend(rest.into_iter().map(|c| {
            json!({
                "stage_id": stage_id,
                "category_id": splits::class_in(c, stage_id),
                "competitor_id": field(c, "id"),
                "start_minute": if relay { Value::Null } else { at.clone() },
                "method": if relay { json!("changeover") } else { method.clone() },
            })
        }));
    }
    *rows = whole;
}

/// Gives every row of a class whose course has variations one of them: in starting order, evenly,
/// and club-mates different ones (`course::deal`). On one minute — a mass start — club-mates are
/// dealt to one after another, which is what makes theirs differ.
fn with_variations(request: &Request<'_>, stage_id: &str, rows: &mut [Value], spare: &[Value]) {
    let clubs = Clubs::of(request);
    let mut people = crate::helpers::index_by_id(request.data.get("competitors"));
    people.extend(spare.iter().map(|c| (field(c, "id"), c)));
    let seed = request.setting_i64("draw_seed", crate::invent::SEED);
    let in_teams = teams::balanced(request, stage_id, seed);
    for doc in &splits::docs_on(request, "courses", stage_id) {
        let course = super::course::Course::of(doc);
        let classes: HashSet<String> =
            doc.get("category_ids").and_then(Value::as_array).into_iter().flatten().map(text).collect();
        let mut on_it: Vec<&mut Value> =
            rows.iter_mut().filter(|row| classes.contains(&field(row, "category_id"))).collect();
        if !course.has_variations() {
            on_it.iter_mut().filter(|row| row.get("variation").is_some()).for_each(|row| row["variation"] = Value::Null);
            continue;
        }
        let club_of = |row: &Value| people.get(&field(row, "competitor_id")).map(|c| clubs.club(c)).unwrap_or_default();
        on_it.sort_by_cached_key(|row| (row.get("start_minute").and_then(integer).unwrap_or(0), club_of(row), field(row, "competitor_id")));
        let in_order: Vec<String> = on_it.iter().map(|row| club_of(row)).collect();
        let dealt = super::course::deal(&course.variations(), &in_order, seed);
        for (row, code) in on_it.into_iter().zip(dealt) {
            // Inside a team they even out, whatever the field around it runs.
            let code = in_teams.get(&field(row, "competitor_id")).cloned().unwrap_or(code);
            row["variation"] = json!(code);
        }
    }
}

/// `deal_variations`: the stored list with variations dealt again, its minutes as they were.
pub fn deal_variations(request: &Request<'_>) -> Result<Value> {
    let stage_id = request.input_object().get("stage_id").map(text).unwrap_or_default();
    let before: Vec<Value> =
        request.data.get("start_list").iter().filter(|r| field(r, "stage_id") == stage_id).cloned().collect();
    let mut rows = before.clone();
    with_variations(request, &stage_id, &mut rows, &[]);
    let operations: Vec<Value> = rows
        .into_iter()
        .filter(|row| !before.contains(row))
        .map(|row| json!({ "op": "update", "plugin_id": "multiday", "collection": "start_list", "id": field(&row, "id"), "doc": row }))
        .collect();
    Ok(json!({ "count": operations.len(), "operations": operations }))
}

/// One row of the list.
fn minute(stage_id: &str, category_id: &str, competitor: &Value, at: i64, method: &str) -> Value {
    json!({
        "stage_id": stage_id,
        "category_id": category_id,
        "competitor_id": competitor.get("id").cloned().unwrap_or(Value::Null),
        "start_minute": at,
        "method": method,
    })
}

/// A row's classes, the parallel heats of one category together.
fn side_by_side(classes: &[String], categories: &[Value]) -> Vec<Vec<String>> {
    let heat_of = |id: &String| {
        categories
            .iter()
            .find(|c| field(c, "id") == *id)
            .filter(|c| text(c.get("split_by").unwrap_or(&Value::Null)) == "draw")
            .map(|c| field(c, "base"))
    };
    let mut out: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for class in classes {
        let base = heat_of(class);
        match out.last_mut() {
            Some((last, group)) if base.is_some() && *last == base => group.push(class.clone()),
            _ => out.push((base, vec![class.clone()])),
        }
    }
    out.into_iter().map(|(_, group)| group).collect()
}

/// The club of whoever left just before `class`, where they ran the same course.
fn same_course<'a>(
    before: &'a Option<(String, String)>,
    class: &str,
    course_of: &HashMap<String, String>,
) -> Option<&'a str> {
    let (last_class, club) = before.as_ref()?;
    let shared = last_class == class
        || course_of.get(last_class).is_some_and(|course| course_of.get(class) == Some(course));
    shared.then_some(club.as_str())
}

/// The order one class leaves in, and what it was really drawn by: a class nobody has a time in
/// yet is drawn at random whatever was asked for.
fn order_of<'a>(
    field_in: &[&'a Value],
    method: &str,
    standing_of: &HashMap<String, i64>,
    seed: i64,
) -> (Vec<&'a Value>, &'static str) {
    let standing = |c: &&Value| standing_of.get(&field(c, "id")).copied();
    match method {
        "seeded" if field_in.iter().any(|c| standing(c).is_some()) => {
            // Worst first, so the leaders go last and finish together. Anybody with no time
            // so far leads the field out.
            let (mut timed, untimed): (Vec<&Value>, Vec<&Value>) =
                field_in.iter().copied().partition(|c| standing(c).is_some());
            timed.sort_by_key(|c| -standing(c).unwrap_or(0));
            (untimed.into_iter().chain(timed).collect(), "seeded")
        }
        "red_group" => (draw::red_group(field_in, seed), "red_group"),
        // The seed makes it reproducible, so redrawing does not reshuffle everybody who was
        // already told their time.
        _ => (shuffle(field_in.to_vec(), seed), "drawn"),
    }
}

/// **What a round's list does not keep to**: club-mates one after another on a course, and classes
/// leaving closer together than the race's rules allow. Read off the stored list, so a minute
/// moved by hand counts as much as the draw.
pub fn check_start_list(request: &Request<'_>) -> Result<Value> {
    let stage_id = request.input_object().get("stage_id").map(text).unwrap_or_default();
    let none = Value::Null;
    let stage = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id).unwrap_or(&none);
    let clubs = Clubs::of(request);
    let people = crate::helpers::index_by_id(request.data.get("competitors"));
    let classes = request.data.get("categories");
    let named = |id: &str| classes.iter().find(|c| field(c, "id") == id).map(|c| field(c, "name")).unwrap_or_default();
    let courses = splits::docs_on(request, "courses", &stage_id);
    let mut lines: std::collections::BTreeMap<String, Vec<(i64, String, &Value)>> = Default::default();
    let mut by_class: std::collections::BTreeMap<String, Vec<i64>> = Default::default();
    for row in request.data.get("start_list").iter().filter(|r| field(r, "stage_id") == stage_id) {
        let (Some(at), Some(person)) =
            (row.get("start_minute").and_then(integer), people.get(&field(row, "competitor_id")))
        else {
            continue;
        };
        let class = field(row, "category_id");
        by_class.entry(class.clone()).or_default().push(at);
        let course = courses
            .iter()
            .find(|c| {
                field(c, "stage_id") == stage_id
                    && c.get("category_ids").and_then(Value::as_array).is_some_and(|ids| ids.iter().any(|id| text(id) == class))
            })
            .map_or_else(|| format!("class {class}"), |c| field(c, "id"));
        lines.entry(course).or_default().push((at, class, *person));
    }

    let mut together = Vec::new();
    if super::stage::option_str(request, stage, "separate_clubs", "apart") == "apart" {
        for line in lines.values_mut() {
            line.sort_by_key(|(at, _, person)| (*at, field(person, "id")));
            for pair in line.windows(2) {
                let [(a, _, one), (b, class, other)] = pair else { continue };
                let club = clubs.club(one);
                // The same minute is a mass start, where nobody is after anybody.
                if a != b && !club.is_empty() && !teams::start_together(request) && club == clubs.club(other) {
                    together.push(json!({ "class": named(class), "first": field(one, "name"), "second": field(other, "name"), "minute": b }));
                }
            }
        }
    }

    let rules = request.setting_str("rules", super::rules::CLUB);
    let mut short = Vec::new();
    for (class, mut minutes) in by_class {
        minutes.sort_unstable();
        let gap = minutes.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 0).min();
        if let (Some(gap), Some(least)) =
            (gap, shortest_interval(request, &stage_id, &class, minutes.len()))
            && gap < least
        {
            short.push(json!({ "class": named(&class), "interval": gap, "minimum": least }));
        }
    }
    Ok(json!({ "together": together, "short": short, "rules": super::rules::book_of(&rules) }))
}

/// The spare places this draw needs, as competitor documents.
///
/// A spare place is an ordinary entry with no name: it holds a minute, a map is printed for
/// it, and a late entry is given it rather than being added to the end of the field where
/// nobody is standing. That is why it is a competitor and not a special kind of start-list
/// row — everything downstream, from the start list to the entries grid, then needs to know
/// nothing about it.
///
/// **The ids are made from the class and the ordinal**, not at random, and that is the whole
/// mechanism: drawing twice with two spare places writes the same two documents twice rather
/// than four documents. It is what lets the draw own them at all — a random id would mean
/// counting what exists and making up the difference, which is the loop this replaced.
///
/// Nothing is deleted. Asking for fewer spare places than last time leaves the extra ones
/// where they are: they may have been given to somebody by now, and a draw quietly removing
/// an entry is not a thing a draw should do.
///
/// `spare` is the number for every class; `spare_by_class` (`{ category_id: n }`) overrides it
/// for the classes it names.
fn spare_places(request: &Request<'_>, stage_id: &str) -> Vec<Value> {
    let input = request.input_object();
    let every = input.get("spare").and_then(integer).unwrap_or(0).max(0);
    let by_class = input.get("spare_by_class").and_then(Value::as_object);
    let held: std::collections::HashSet<String> =
        request.data.get("competitors").iter().map(|c| field(c, "id")).collect();
    let categories = request.data.get("categories");
    let free = super::free_start_classes(categories);
    let mut out = Vec::new();
    for category in categories {
        let category_id = field(category, "id");
        // A category run in heats or finals holds its places in those, and no other stage's.
        if !splits::splits_on(categories, &category_id, stage_id).is_empty()
            || (splits::is_split(category)
                && !splits::splits_on(categories, &field(category, "base"), stage_id).iter().any(|s| field(s, "id") == category_id))
        {
            continue;
        }
        // No drawn minute to hold for a late entry in a class that starts when it likes.
        if free.contains(&category_id) {
            continue;
        }
        let wanted = by_class
            .and_then(|m| m.get(&category_id))
            .and_then(integer)
            .unwrap_or(every)
            .max(0);
        for n in 0..wanted {
            // The stage is in the id: a spare place is a map printed for *this* round, and a
            // five-day event asking for two a day wants ten rather than two shared.
            let id = format!("spare-{stage_id}-{category_id}-{n}");
            if held.contains(&id) {
                continue;
            }
            // Entered for its own round only: given to a late entry, it is their run on that
            // day, and the other days are a question for whoever fills it in.
            let mut place = json!({ "id": id, "category_id": splits::base_of(categories, &category_id), "vacant": true, "stage_ids": [stage_id] });
            if splits::is_split(category) {
                place["round_classes"] = json!({ stage_id: category_id });
            }
            out.push(place);
        }
    }
    out
}

/// A stage's start rows, each after the row it follows (`after_row_id`).
///
/// A row naming one that is not on this stage, or no longer exists, keeps its own first
/// start. Rows that wait for each other round in a circle cannot be drawn, and say so.
fn in_dependency_order<'a>(rows: &[&'a Value]) -> Result<Vec<&'a Value>> {
    let ids: HashSet<String> = rows.iter().map(|r| field(r, "id")).collect();
    let waits_for = |row: &Value| {
        row.get("after_row_id")
            .map(text)
            .filter(|id| !id.is_empty() && *id != field(row, "id") && ids.contains(id))
    };
    let mut done: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(rows.len());
    let mut pending: Vec<&Value> = rows.to_vec();
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|row| {
            let ready = waits_for(row).is_none_or(|id| done.contains(&id));
            if ready {
                done.insert(field(row, "id"));
                out.push(*row);
            }
            !ready
        });
        if pending.len() == before {
            let mut numbers: Vec<String> = pending.iter().map(|r| field(r, "number")).collect();
            numbers.sort();
            bail!("start rows {} each wait for another of them, so none can start", numbers.join(", "));
        }
    }
    Ok(out)
}