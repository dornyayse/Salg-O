//! Planning one stage's start rows so that **no two runners leave in the same minute through
//! the same first control.**
//!
//! A row is a start line: its classes go one after another, one runner every `interval`
//! minutes from the row's first start (see [`super::start_list`]). Two rows whose classes
//! share a first control may both run — that is how a busy control is kept busy — provided
//! their minutes never meet. Rows through different first controls never interact.
//!
//! **Each class on the interval its rules ask** (`rules::minimum_interval`, through the draw's
//! own `shortest_interval`): one minute on a sprint and two elsewhere, and longer for the
//! oldest classes with few starters — a row has one interval, so a course goes on a row of the
//! longest its classes need, and courses needing different ones go on different rows. An
//! interval typed in is the least any class gets; none typed, the rules' own are used, and the
//! race's default where they say nothing.
//!
//! **Which rules.** The race's own, or the set the dialog names (`rules`). A race on its
//! organiser's own rules has none to plan by, so the plan starts from the IOF's — the plain
//! one-minute sprint and two minutes elsewhere — and says so (`rules`, `race_rules` in the
//! answer); naming `club` plans by the default interval alone. A round that says no distance
//! is planned as a middle one, and the answer says that too (`distance_assumed`).
//!
//! The rows come from nothing: courses grouped by their first control and by that interval,
//! rows opened while the control still has minutes to give (a row every `k` minutes takes a
//! `k`-th of them, so two on a two-minute interval take the even and the odd), each course —
//! all its classes, never split — dealt longest first onto the row that ends soonest. Or they come
//! back from the planner's own table with somebody's edits on them — an interval changed, a
//! first start typed in — and are planned again around those.
//!
//! The first starts come from one packer: a typed first start stays where it was put, and the
//! rest go longest first, each at the earliest minute where none of its runners meets another
//! through the same first control. A few orders are tried and the one finishing first wins.
//! What it answers is a plan; the browser writes it as one act, replacing the stage's rows.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{field, integer, text};

use super::stage::{course_for, ordered_stages};

/// One start line as the packer sees it.
#[derive(Debug, Clone)]
struct Row {
    interval: i64,
    classes: Vec<String>,
    offset: i64,
    /// A first start somebody typed, which the packer leaves alone.
    pinned: bool,
}

/// What each class contributes: how many leave, and through which first control.
#[derive(Clone, Copy)]
struct Field<'a> {
    runners: &'a HashMap<String, i64>,
    first: &'a HashMap<String, String>,
}

impl Field<'_> {
    fn runners(&self, class: &str) -> i64 {
        self.runners.get(class).copied().unwrap_or(0)
    }

    fn first(&self, class: &str) -> &str {
        self.first.get(class).map(String::as_str).unwrap_or("")
    }

    /// Every runner of a row placed at `offset`: (first control, minute). A mass start's
    /// runners share their minute among themselves, so they count once.
    fn slots(&self, row: &Row, offset: i64) -> Vec<(String, i64)> {
        let mut at = offset;
        let mut out = Vec::new();
        for class in &row.classes {
            for _ in 0..self.runners(class) {
                out.push((self.first(class).to_owned(), at));
                at += row.interval;
            }
        }
        out.sort();
        out.dedup();
        out
    }

    fn total(&self, row: &Row) -> i64 {
        row.classes.iter().map(|c| self.runners(c)).sum()
    }

    /// The minute the row's last runner leaves, or `None` when nobody is on it.
    fn last_start(&self, row: &Row) -> Option<i64> {
        let n = self.total(row);
        (n > 0).then(|| row.offset + (n - 1) * row.interval)
    }

    /// How many of each row's minutes another row also sends through the same control.
    fn clashes(&self, rows: &[Row]) -> Vec<usize> {
        let mut used: HashMap<(String, i64), usize> = HashMap::new();
        let slots: Vec<_> = rows.iter().map(|r| self.slots(r, r.offset)).collect();
        for row in &slots {
            for slot in row {
                *used.entry(slot.clone()).or_default() += 1;
            }
        }
        slots.iter().map(|row| row.iter().filter(|s| used[*s] > 1).count()).collect()
    }

    /// Places every unpinned row at the earliest clash-free minute, in the order given,
    /// around the pinned ones.
    fn pack(&self, rows: &mut [Row], order: &[usize], first_start: i64) {
        let mut taken: HashSet<(String, i64)> = HashSet::new();
        for row in rows.iter().filter(|r| r.pinned) {
            taken.extend(self.slots(row, row.offset));
        }
        for &i in order {
            if rows[i].pinned {
                continue;
            }
            let mut offset = first_start;
            loop {
                let slots = self.slots(&rows[i], offset);
                if slots.iter().all(|s| !taken.contains(s)) {
                    taken.extend(slots);
                    break;
                }
                offset += 1;
            }
            rows[i].offset = offset;
        }
    }

    fn finish(&self, rows: &[Row]) -> i64 {
        rows.iter().filter_map(|r| self.last_start(r)).max().unwrap_or(0)
    }

    /// The packer over a few orders; the plan that finishes first.
    fn best_packing(&self, rows: &mut Vec<Row>, first_start: i64) {
        let duration = |r: &Row| self.total(r) * r.interval.max(1);
        let mut orders: Vec<Vec<usize>> = Vec::new();
        let mut by = |key: &dyn Fn(&Row) -> (i64, i64)| {
            let mut o: Vec<usize> = (0..rows.len()).collect();
            o.sort_by_key(|&i| key(&rows[i]));
            orders.push(o);
        };
        by(&|r| (-duration(r), -self.total(r)));
        by(&|r| (-self.total(r), -duration(r)));
        by(&|r| (-r.interval, -duration(r)));
        orders.push((0..rows.len()).collect());

        let mut best: Option<(i64, Vec<Row>)> = None;
        for order in orders {
            let mut trial = rows.clone();
            self.pack(&mut trial, &order, first_start);
            let end = self.finish(&trial);
            if best.as_ref().is_none_or(|(b, _)| end < *b) {
                best = Some((end, trial));
            }
        }
        if let Some((_, packed)) = best {
            *rows = packed;
        }
    }
}

/// `plan_start_rows`: a plan for one stage's rows.
///
/// Input: `stage_id`, `interval_minutes`, `first_start_minute`, `spare`, and optionally
/// `rows` — `[{ category_ids, interval_minutes, offset_minutes? }]`, the table edited, where
/// an `offset_minutes` is a first start to keep.
pub fn plan_start_rows(request: &Request<'_>) -> Result<Value> {
    let input = request.input_object();
    let stages = ordered_stages(request);
    let wanted = input.get("stage_id").map(text).unwrap_or_default();
    let stage = match (wanted.trim().is_empty(), stages.len()) {
        (_, 0) => bail!("this event has no stages yet"),
        (true, 1) => stages[0],
        (true, _) => bail!("say which stage to arrange"),
        (false, _) => stages
            .iter()
            .copied()
            .find(|s| field(s, "id") == wanted)
            .ok_or_else(|| anyhow::anyhow!("that stage is not part of this event"))?,
    };
    let stage_id = field(stage, "id");
    // An interval typed in is the least any class gets; with none typed each class is on its
    // rules' own, and the race's default where the rules say nothing.
    let typed = input.get("interval_minutes").and_then(integer).filter(|n| *n > 0);
    let default_interval = request.setting_i64("default_interval_minutes", 2).max(1);
    let interval = typed.unwrap_or(default_interval);
    let first_start = input
        .get("first_start_minute")
        .and_then(integer)
        .unwrap_or_else(|| request.setting_i64("default_start_offset_minutes", 0))
        .max(0);
    let spare = input.get("spare").and_then(integer).unwrap_or(0).max(0);

    // A free-start class leaves from a start control, not a line: it has no row.
    let free = super::free_start_classes(request.data.get("categories"));
    let all_categories = request.data.get("categories");
    let kept: Vec<Value> =
        all_categories
            .iter()
            .filter(|c| !free.contains(&field(c, "id")))
            // The heats or finals of this stage in place of what they divide, and no other's.
            .filter(|c| match super::splits::is_split(c) {
                true => c.get("stage_ids").and_then(Value::as_array).is_some_and(|ids| ids.iter().any(|s| text(s) == stage_id)),
                false => super::splits::splits_on(all_categories, &field(c, "id"), &stage_id).is_empty(),
            })
            .cloned()
            .collect();
    let categories = kept.as_slice();
    let on_stage = super::splits::docs_on(request, "courses", &stage_id);
    let courses = on_stage.as_slice();
    let mut runners: HashMap<String, i64> = HashMap::new();
    for competitor in request.data.get("competitors") {
        *runners.entry(super::splits::class_in(competitor, &stage_id)).or_default() += 1;
    }
    // Whose rules: the set asked for, else the race's — and the IOF's where the race has none.
    // The race's own is read from what is stored: `setting` would hand back the set asked for.
    let race_rules = request
        .config
        .get("rules")
        .map(text)
        .filter(|r| !r.trim().is_empty())
        .unwrap_or_else(|| super::rules::CLUB.to_owned());
    let rules = match input.get("rules").map(text).filter(|r| !r.trim().is_empty()) {
        Some(named) => named,
        // The edition of the round's own year; a round with no date is planned by the earlier.
        None if race_rules == super::rules::CLUB => match field(stage, "date").as_str() < "2027" {
            true => super::rules::IOF.to_owned(),
            false => super::rules::IOF_2027.to_owned(),
        },
        None => race_rules.clone(),
    };
    let distance_assumed = rules != super::rules::CLUB
        && matches!(super::stage::option_str(request, stage, "distance", "").as_str(), "" | "none");
    // What its rules ask of each class, by who is entered: spare places are not starters.
    let mut asked: HashMap<String, i64> = HashMap::new();
    let mut need: HashMap<String, i64> = HashMap::new();
    for category in categories {
        let id = field(category, "id");
        let entered = runners.get(&id).copied().unwrap_or(0).max(0) as usize;
        let rule = super::start_list::shortest_interval_under(request, &stage_id, &id, entered, &rules, "middle");
        if let Some(rule) = rule {
            asked.insert(id.clone(), rule);
        }
        need.insert(id.clone(), match typed {
            Some(typed) => typed.max(rule.unwrap_or(0)),
            None => rule.unwrap_or(default_interval),
        }.max(1));
    }
    let mut first: HashMap<String, String> = HashMap::new();
    for category in categories {
        let id = field(category, "id");
        *runners.entry(id.clone()).or_default() += spare;
        // A class with no course here shares a control with nobody: a line of its own.
        let code = course_for(courses, &stage_id, &id)
            .and_then(|c| c.into_iter().next())
            .unwrap_or_else(|| format!("?{id}"));
        first.insert(id, code);
    }
    let world = Field { runners: &runners, first: &first };

    // Which course each class runs here — its number, and its place among the stage's
    // courses, which the table colours by — so a row can show its classes course by course.
    let mut stage_courses: Vec<&Value> =
        courses.iter().filter(|c| field(c, "stage_id") == stage_id).collect();
    stage_courses.sort_by_key(|c| (c.get("number").and_then(integer).unwrap_or(i64::MAX), field(c, "id")));
    let mut course_of: HashMap<String, (usize, Value)> = HashMap::new();
    for (index, course) in stage_courses.iter().enumerate() {
        for id in course.get("category_ids").and_then(Value::as_array).into_iter().flatten() {
            course_of.entry(text(id)).or_insert((index, course.get("number").cloned().unwrap_or(Value::Null)));
        }
    }

    let mut rows = match input.get("rows").and_then(Value::as_array) {
        Some(edited) => edited
            .iter()
            .map(|r| {
                let offset = r.get("offset_minutes").and_then(integer);
                Row {
                    interval: r.get("interval_minutes").and_then(integer).unwrap_or(interval).max(0),
                    classes: r
                        .get("category_ids")
                        .and_then(Value::as_array)
                        .map(|ids| ids.iter().map(text).filter(|c| !free.contains(c)).collect())
                        .unwrap_or_default(),
                    offset: offset.unwrap_or(first_start).max(0),
                    pinned: offset.is_some(),
                }
            })
            .collect(),
        None => rebuild(&world, categories, |c| need.get(c).copied().unwrap_or(interval), |c| course_of.get(c).map(|(i, _)| *i)),
    };
    rows.retain(|r| !r.classes.is_empty());
    world.best_packing(&mut rows, first_start);

    // Numbered in the order they leave, through the first control they serve.
    let first_of = |r: &Row| r.classes.first().map(|c| world.first(c).to_owned()).unwrap_or_default();
    rows.sort_by(|a, b| sort_code(&first_of(a)).cmp(&sort_code(&first_of(b))).then(a.offset.cmp(&b.offset)));
    let clashes = world.clashes(&rows);
    let name_of: HashMap<String, String> =
        all_categories.iter().map(|c| (field(c, "id"), field(c, "name"))).collect();
    let planned: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(n, row)| {
            let mut firsts: Vec<String> = Vec::new();
            for class in &row.classes {
                let code = world.first(class);
                if !code.starts_with('?') && !firsts.iter().any(|f| f == code) {
                    firsts.push(code.to_owned());
                }
            }
            json!({
                "doc": {
                    "stage_id": stage_id,
                    "number": n + 1,
                    "offset_minutes": row.offset,
                    "interval_minutes": row.interval,
                    "category_ids": row.classes,
                },
                "pinned": row.pinned,
                "classes": row.classes.iter().map(|c| name_of.get(c).cloned().unwrap_or_default()).collect::<Vec<_>>(),
                "courses": by_course(row, &course_of, &name_of),
                "first_controls": firsts,
                "runners": world.total(row),
                "last_start": world.last_start(row),
                "clashes": clashes[n],
                // The classes whose rules ask a longer interval than this row has (a mass
                // start is no interval at all): `[{ class, minimum }]`.
                "too_short": row
                    .classes
                    .iter()
                    .filter_map(|c| asked.get(c).filter(|least| row.interval > 0 && **least > row.interval).map(|least| {
                        json!({ "class": name_of.get(c).cloned().unwrap_or_default(), "minimum": least })
                    }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();

    // No plan can beat one runner a minute through the busiest control, nor a class's own
    // interval times its size.
    let mut through: HashMap<&str, i64> = HashMap::new();
    for (class, n) in &runners {
        if first.contains_key(class) {
            *through.entry(world.first(class)).or_default() += n;
        }
    }
    let longest_class = rows
        .iter()
        .flat_map(|r| r.classes.iter().map(move |c| (world.runners(c) - 1).max(0) * r.interval))
        .max()
        .unwrap_or(0);
    let busiest = through.values().map(|n| (n - 1).max(0)).max().unwrap_or(0);

    let remove: Vec<Value> = request
        .data
        .get("start_rows")
        .iter()
        .filter(|r| field(r, "stage_id") == stage_id)
        .map(|r| r["id"].clone())
        .collect();
    Ok(json!({
        "stage_id": stage_id,
        "rules": rules,
        "race_rules": race_rules,
        "distance_assumed": distance_assumed,
        "rows": planned,
        "remove": remove,
        "clashes": clashes.iter().sum::<usize>(),
        "last_start": world.finish(&rows),
        "best_possible": first_start + busiest.max(longest_class),
    }))
}

/// A row's classes in runs that share a course: `[{ number, index, classes }]`, where `index`
/// is the course's place in the stage (what the table colours by) and is null with no course.
fn by_course(
    row: &Row,
    course_of: &HashMap<String, (usize, Value)>,
    name_of: &HashMap<String, String>,
) -> Vec<Value> {
    let mut out: Vec<(Option<usize>, Value, Vec<String>)> = Vec::new();
    for class in &row.classes {
        let (index, number) = match course_of.get(class) {
            Some((i, n)) => (Some(*i), n.clone()),
            None => (None, Value::Null),
        };
        let name = name_of.get(class).cloned().unwrap_or_default();
        match out.last_mut() {
            Some((i, _, names)) if *i == index && index.is_some() => names.push(name),
            _ => out.push((index, number, vec![name])),
        }
    }
    out.into_iter()
        .map(|(index, number, classes)| json!({ "number": number, "index": index, "classes": classes }))
        .collect()
}

/// Rows from nothing, per first control: each course on the longest interval its classes need,
/// the courses of one interval sharing its rows — opened while the control has minutes left to
/// give — each dealt, longest first, onto the row that ends soonest.
fn rebuild(
    world: &Field<'_>,
    categories: &[Value],
    need: impl Fn(&str) -> i64,
    course: impl Fn(&str) -> Option<usize>,
) -> Vec<Row> {
    // **A course is never split across rows**: its classes are dealt as one unit, so they
    // leave from one line. A class with no course here is a unit of its own.
    let mut groups: Vec<(String, Vec<Vec<String>>)> = Vec::new();
    for category in categories {
        let id = field(category, "id");
        let code = world.first(&id).to_owned();
        let unit_of = course(&id);
        let units = match groups.iter_mut().find(|(f, _)| *f == code) {
            Some((_, units)) => units,
            None => {
                groups.push((code, Vec::new()));
                &mut groups.last_mut().expect("just pushed").1
            }
        };
        match units.iter_mut().find(|u| unit_of.is_some() && course(&u[0]) == unit_of) {
            Some(unit) => unit.push(id),
            None => units.push(vec![id]),
        }
    }
    let size = |unit: &Vec<String>| unit.iter().map(|c| world.runners(c)).sum::<i64>();
    // One row has one interval: the longest any class of the course is owed.
    let interval_of = |unit: &Vec<String>| unit.iter().map(|c| need(c)).max().unwrap_or(1).max(1);
    let mut rows = Vec::new();
    for (_, units) in groups {
        let mut by_interval: Vec<(i64, Vec<Vec<String>>)> = Vec::new();
        for unit in units {
            let k = interval_of(&unit);
            match by_interval.iter_mut().find(|(i, _)| *i == k) {
                Some((_, held)) => held.push(unit),
                None => by_interval.push((k, vec![unit])),
            }
        }
        by_interval.sort_by_key(|(k, _)| *k);
        // **How many rows each interval gets.** A control takes one runner a minute, and a row
        // every `k` minutes uses a `k`-th of that: one row for each interval to begin with,
        // then one more wherever the wait is longest, for as long as the minutes last and
        // there is a course to put on it. Past that the rows would only queue behind each other.
        let mut lanes: Vec<usize> = by_interval.iter().map(|_| 1).collect();
        let minutes = |lanes: &[usize]| lanes.iter().zip(&by_interval).map(|(n, (k, _))| *n as f64 / *k as f64).sum::<f64>();
        let wait = |at: usize, lanes: &[usize]| {
            let (k, units) = &by_interval[at];
            units.iter().map(|u| size(u)).sum::<i64>() as f64 * *k as f64 / lanes[at] as f64
        };
        loop {
            let next = (0..by_interval.len())
                .filter(|&at| lanes[at] < by_interval[at].1.len())
                .filter(|&at| minutes(&lanes) + 1.0 / by_interval[at].0 as f64 <= 1.0 + 1e-9)
                .max_by(|&a, &b| wait(a, &lanes).total_cmp(&wait(b, &lanes)));
            match next {
                Some(at) => lanes[at] += 1,
                None => break,
            }
        }
        for ((k, mut units), lanes) in by_interval.into_iter().zip(lanes) {
            units.sort_by_key(|u| (-size(u), u[0].clone()));
            let mut lane_rows: Vec<(i64, Vec<String>)> = vec![(0, Vec::new()); lanes];
            for unit in units {
                let shortest = lane_rows.iter_mut().min_by_key(|(n, _)| *n).expect("one lane at least");
                shortest.0 += size(&unit);
                shortest.1.extend(unit);
            }
            rows.extend(lane_rows.into_iter().filter(|(_, c)| !c.is_empty()).map(|(_, mut classes)| {
                // A course's classes side by side, so the row reads course by course.
                classes.sort_by_key(|c| (course(c).unwrap_or(usize::MAX), -world.runners(c), c.clone()));
                Row { interval: k, classes, offset: 0, pinned: false }
            }));
        }
    }
    rows
}

/// Control codes in numeric order where they are numbers; a class with no course last.
fn sort_code(code: &str) -> (bool, i64, String) {
    (code.starts_with('?'), code.parse().unwrap_or(i64::MAX), code.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Collections, EventRef};

    fn plan(data: &Collections, input: Value) -> Value {
        let event = EventRef { id: "e".into(), name: "E".into(), slug: "e".into(), schema: None };
        let config = serde_json::Map::new();
        plan_start_rows(&Request { event: &event, config: &config, input: &input, data, readouts: &[] })
            .unwrap()
    }

    /// Classes `c0..` with the given sizes, each on a course whose first control is given.
    fn event(classes: &[(i64, &str)]) -> Collections {
        let mut data = Collections::new();
        data.insert("stages", vec![json!({ "id": "s1", "name": "Day 1", "day": 1 })]);
        data.insert(
            "categories",
            (0..classes.len()).map(|i| json!({ "id": format!("c{i}"), "name": format!("K{i}") })).collect(),
        );
        data.insert(
            "courses",
            classes
                .iter()
                .enumerate()
                .map(|(i, (_, first))| {
                    json!({ "id": format!("k{i}"), "stage_id": "s1",
                            "category_ids": [format!("c{i}")], "controls": [first, "60", "100"] })
                })
                .collect(),
        );
        let mut people = Vec::new();
        for (i, (n, _)) in classes.iter().enumerate() {
            for p in 0..*n {
                people.push(json!({ "id": format!("p{i}-{p}"), "category_id": format!("c{i}") }));
            }
        }
        data.insert("competitors", people);
        data
    }

    /// The plan's rows as the table hands them back, with `edit` applied to row `n`.
    fn edited(plan: &Value, n: usize, edit: Value) -> Value {
        let rows: Vec<Value> = plan["rows"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut row = json!({
                    "category_ids": r["doc"]["category_ids"],
                    "interval_minutes": r["doc"]["interval_minutes"],
                });
                if r["pinned"] == json!(true) {
                    row["offset_minutes"] = r["doc"]["offset_minutes"].clone();
                }
                if i == n {
                    for (k, v) in edit.as_object().unwrap() {
                        row[k] = v.clone();
                    }
                }
                row
            })
            .collect();
        json!(rows)
    }

    /// A ranked race's plan, on a stage of the distance given, with classes named as given.
    fn ranked(distance: &str, classes: &[(&str, i64, &str)], input: Value) -> Value {
        let mut data = event(&classes.iter().map(|(_, n, first)| (*n, *first)).collect::<Vec<_>>());
        data.insert("stages", vec![json!({ "id": "s1", "name": "Day 1", "day": 1, "distance": distance })]);
        data.insert(
            "categories",
            classes.iter().enumerate().map(|(i, (name, ..))| json!({ "id": format!("c{i}"), "name": name })).collect(),
        );
        let event = EventRef { id: "e".into(), name: "E".into(), slug: "e".into(), schema: None };
        let mut config = serde_json::Map::new();
        config.insert("rules".into(), json!(crate::multiday::rules::MTFSZ_RANKED));
        plan_start_rows(&Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] }).unwrap()
    }

    /// The interval of the row a class is on.
    fn interval_of(plan: &Value, class: &str) -> i64 {
        plan["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["classes"].as_array().unwrap().iter().any(|c| c == class))
            .unwrap_or_else(|| panic!("{class} is on no row: {plan}"))["doc"]["interval_minutes"]
            .as_i64()
            .unwrap()
    }

    /// **Each class on the interval its rules ask** (MTFSZ 8.1 d): two minutes on a long race
    /// and one on a sprint; the oldest classes with few starters on four and six (three and
    /// four on a sprint) — on a row of their own, since a row has one interval.
    #[test]
    fn with_no_interval_typed_each_class_is_on_its_rules_own() {
        let field = [("F21", 30, "31"), ("F70", 4, "31"), ("N70", 8, "32"), ("F75", 20, "33")];
        let long = ranked("long", &field, json!({}));
        assert_eq!(interval_of(&long, "F21"), 2);
        assert_eq!(interval_of(&long, "F70"), 6, "five or fewer of the oldest: six minutes");
        assert_eq!(interval_of(&long, "N70"), 4, "six to ten: four");
        assert_eq!(interval_of(&long, "F75"), 2, "a full class of them is on the ordinary interval");
        assert_eq!(long["clashes"], json!(0));
        assert!(long["rows"].as_array().unwrap().iter().all(|r| r["too_short"].as_array().unwrap().is_empty()));

        let sprint = ranked("sprint", &field, json!({}));
        assert_eq!(interval_of(&sprint, "F21"), 1, "a sprint goes a minute apart");
        assert_eq!(interval_of(&sprint, "F70"), 4);
        assert_eq!(interval_of(&sprint, "N70"), 3);

        // An interval typed in is the least anybody gets, and the oldest still get theirs.
        let typed = ranked("long", &field, json!({ "interval_minutes": 3 }));
        assert_eq!(interval_of(&typed, "F21"), 3);
        assert_eq!(interval_of(&typed, "F70"), 6);
        assert_eq!(interval_of(&typed, "N70"), 4);
    }

    /// **A race with no rule set is planned by the IOF's**, and the dialog may name another or
    /// none; a round that says no distance is planned as a middle one.
    #[test]
    fn a_race_on_its_own_rules_is_planned_by_the_iofs_unless_told() {
        let mut data = event(&[(30, "31"), (4, "32")]);
        data.insert("categories", vec![json!({ "id": "c0", "name": "F21" }), json!({ "id": "c1", "name": "F70" })]);
        let unsaid = plan(&data, json!({}));
        assert_eq!((&unsaid["rules"], &unsaid["race_rules"], &unsaid["distance_assumed"]), (&json!("iof_2026"), &json!("club"), &json!(true)));
        assert_eq!((interval_of(&unsaid, "F21"), interval_of(&unsaid, "F70")), (2, 2));

        data.insert("stages", vec![json!({ "id": "s1", "name": "Day 1", "day": 1, "distance": "sprint" })]);
        let sprint = plan(&data, json!({}));
        assert_eq!((interval_of(&sprint, "F21"), &sprint["distance_assumed"]), (1, &json!(false)), "the IOF's sprint minute");

        let ranked = plan(&data, json!({ "rules": "mtfsz_ranked_2026" }));
        assert_eq!((interval_of(&ranked, "F21"), interval_of(&ranked, "F70")), (1, 4), "the set the dialog named");
        assert_eq!(ranked["race_rules"], json!("club"), "and the race's own is still said");

        data.insert("stages", vec![json!({ "id": "s1", "name": "Day 1", "day": 1, "date": "2027-05-01" })]);
        assert_eq!(plan(&data, json!({}))["rules"], json!("iof_2027"), "the edition of the round's year");

        let none = plan(&data, json!({ "rules": "club" }));
        assert_eq!((interval_of(&none, "F21"), &none["rules"]), (2, &json!("club")), "no rules: the race's default interval");
    }

    /// A row edited onto a shorter interval than a class of its is owed says which, and by
    /// how much: the table is the organiser's to change, and the rule is theirs to know.
    #[test]
    fn a_row_shorter_than_a_class_is_owed_says_so() {
        let field = [("F21", 10, "31"), ("F70", 4, "32")];
        let first = ranked("long", &field, json!({}));
        let rows = first["rows"].as_array().unwrap();
        let old = rows.iter().position(|r| r["classes"][0] == "F70").unwrap();
        let again = ranked("long", &field, json!({ "rows": edited(&first, old, json!({ "interval_minutes": 2 })) }));
        let row = again["rows"].as_array().unwrap().iter().find(|r| r["classes"][0] == "F70").unwrap();
        assert_eq!(row["too_short"], json!([{ "class": "F70", "minimum": 6 }]));
    }

    /// **Rows are opened while the control has minutes to give**: three courses through one
    /// control on a two-minute interval are two rows, the even minutes and the odd — a third
    /// would only wait behind them — and the two end about together.
    #[test]
    fn a_control_gets_as_many_rows_as_it_has_minutes_for() {
        let data = event(&[(20, "31"), (12, "31"), (9, "31")]);
        let planned = plan(&data, json!({ "interval_minutes": 2 }));
        let rows = planned["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{planned}");
        let sizes: Vec<i64> = rows.iter().map(|r| r["runners"].as_i64().unwrap()).collect();
        assert!((sizes[0] - sizes[1]).abs() <= 1, "the largest alone, the other two together: {sizes:?}");
        assert_eq!(planned["clashes"], json!(0));
    }

    #[test]
    fn a_plan_never_sends_two_through_one_first_control_in_a_minute() {
        let data = event(&[(9, "31"), (7, "31"), (4, "31"), (12, "32"), (3, "32"), (8, "33")]);
        let p = plan(&data, json!({ "interval_minutes": 2 }));
        assert_eq!(p["clashes"], json!(0), "{p}");
        // Two bounds: the busiest control carries twenty runners, one a minute at best (0..=19),
        // and the twelve-runner class needs 11 × 2 minutes on its own. The plan reaches the
        // larger of the two.
        assert_eq!(p["best_possible"], json!(22));
        assert_eq!(p["last_start"], json!(22), "{p}");
    }

    #[test]
    fn rows_sharing_a_control_take_the_minutes_between_each_other() {
        let data = event(&[(5, "31"), (5, "31")]);
        let p = plan(&data, json!({ "interval_minutes": 2 }));
        let mut offsets: Vec<i64> =
            p["rows"].as_array().unwrap().iter().map(|r| r["doc"]["offset_minutes"].as_i64().unwrap()).collect();
        offsets.sort();
        assert_eq!(offsets, vec![0, 1], "the even minutes and the odd ones: {p}");
    }

    #[test]
    fn a_changed_interval_is_kept_and_the_rest_packed_around_it() {
        let data = event(&[(6, "31"), (4, "31"), (5, "32")]);
        let first = plan(&data, json!({ "interval_minutes": 2 }));
        let p = plan(&data, json!({ "rows": edited(&first, 0, json!({ "interval_minutes": 3 })) }));
        assert_eq!(p["clashes"], json!(0), "{p}");
        let intervals: Vec<i64> = p["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["doc"]["interval_minutes"].as_i64().unwrap())
            .collect();
        assert_eq!(intervals.iter().filter(|&&i| i == 3).count(), 1, "{p}");
    }

    #[test]
    fn a_typed_first_start_stays_and_a_clash_it_causes_is_reported() {
        let data = event(&[(5, "31"), (5, "31")]);
        let first = plan(&data, json!({ "interval_minutes": 2 }));
        // Both rows pinned onto minute 0: they meet on every even minute.
        let mut rows = edited(&first, 0, json!({ "offset_minutes": 0 }));
        rows[1]["offset_minutes"] = json!(0);
        let p = plan(&data, json!({ "rows": rows }));
        assert!(p["rows"].as_array().unwrap().iter().all(|r| r["pinned"] == json!(true)));
        assert!(p["clashes"].as_i64().unwrap() > 0);
        assert!(p["rows"][0]["clashes"].as_i64().unwrap() > 0);

        // One pinned at 5: the other is packed around it.
        let p = plan(&data, json!({ "rows": edited(&first, 0, json!({ "offset_minutes": 5 })) }));
        assert_eq!(p["clashes"], json!(0), "{p}");
        let pinned = p["rows"].as_array().unwrap().iter().find(|r| r["pinned"] == json!(true)).unwrap();
        assert_eq!(pinned["doc"]["offset_minutes"], json!(5));
    }

    #[test]
    fn a_free_start_class_has_no_row() {
        let mut data = event(&[(10, "31"), (8, "32")]);
        let mut categories = data.get("categories").to_vec();
        categories[1]["free_start"] = json!(true);
        data.insert("categories", categories);
        let planned = plan(&data, json!({ "stage_id": "s1", "interval_minutes": 2 }));
        let classes: Vec<&Value> =
            planned["rows"].as_array().unwrap().iter().flat_map(|r| r["doc"]["category_ids"].as_array().unwrap()).collect();
        assert_eq!(classes, [&json!("c0")]);
        // And a row handed back with it in drops it.
        let edited = plan(&data, json!({ "stage_id": "s1", "rows": [{ "category_ids": ["c0", "c1"], "interval_minutes": 2 }] }));
        assert_eq!(edited["rows"][0]["doc"]["category_ids"], json!(["c0"]));
    }

    #[test]
    fn a_class_with_no_course_gets_a_row_of_its_own() {
        let mut data = event(&[(3, "31")]);
        let mut categories = data.get("categories").to_vec();
        categories.push(json!({ "id": "lost", "name": "Open" }));
        data.insert("categories", categories);
        let p = plan(&data, json!({}));
        assert_eq!(p["rows"].as_array().unwrap().len(), 2);
        assert_eq!(p["rows"][1]["first_controls"], json!([]));
    }

    #[test]
    fn a_rows_classes_are_shown_course_by_course() {
        // Two courses through one first control, two classes each, in one row.
        let mut data = event(&[(3, "31"), (2, "31"), (4, "31"), (1, "31")]);
        data.insert(
            "courses",
            vec![
                json!({ "id": "a", "stage_id": "s1", "number": 2, "category_ids": ["c0", "c3"], "controls": ["31"] }),
                json!({ "id": "b", "stage_id": "s1", "number": 1, "category_ids": ["c1", "c2"], "controls": ["31"] }),
            ],
        );
        let p = plan(&data, json!({ "interval_minutes": 1, "rules": "club" }));
        assert_eq!(
            p["rows"][0]["courses"],
            json!([
                { "number": 1, "index": 0, "classes": ["K2", "K1"] },
                { "number": 2, "index": 1, "classes": ["K0", "K3"] },
            ]),
            "{p}"
        );
    }

    #[test]
    fn a_course_is_never_split_across_rows() {
        // Three courses through one control on a three-minute interval: three rows, and each
        // course's classes all on one of them.
        let mut data = event(&[(5, "31"), (5, "31"), (5, "31"), (5, "31"), (2, "31"), (2, "31")]);
        data.insert(
            "courses",
            vec![
                json!({ "id": "a", "stage_id": "s1", "number": 1, "category_ids": ["c0", "c1", "c2"], "controls": ["31"] }),
                json!({ "id": "b", "stage_id": "s1", "number": 2, "category_ids": ["c3"], "controls": ["31"] }),
                json!({ "id": "c", "stage_id": "s1", "number": 3, "category_ids": ["c4", "c5"], "controls": ["31"] }),
            ],
        );
        let p = plan(&data, json!({ "interval_minutes": 3 }));
        let rows: Vec<Vec<String>> = p["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| serde_json::from_value(r["doc"]["category_ids"].clone()).unwrap())
            .collect();
        for course in [vec!["c0", "c1", "c2"], vec!["c3"], vec!["c4", "c5"]] {
            let holding: Vec<_> = rows.iter().filter(|r| course.iter().any(|c| r.contains(&c.to_string()))).collect();
            assert_eq!(holding.len(), 1, "course {course:?} split: {rows:?}");
        }
        assert_eq!(p["clashes"], json!(0));
    }

    #[test]
    fn spare_places_count_as_runners() {
        let data = event(&[(3, "31")]);
        let p = plan(&data, json!({ "interval_minutes": 2, "spare": 2 }));
        assert_eq!(p["rows"][0]["runners"], json!(5));
        assert_eq!(p["last_start"], json!(8));
    }

    #[test]
    fn the_plan_replaces_the_stages_rows() {
        let mut data = event(&[(3, "31")]);
        data.insert(
            "start_rows",
            vec![json!({ "id": "r1", "stage_id": "s1" }), json!({ "id": "x", "stage_id": "s2" })],
        );
        let p = plan(&data, json!({}));
        assert_eq!(p["remove"], json!(["r1"]));
        assert_eq!(p["rows"][0]["doc"]["number"], json!(1));
    }
}
