//! Planning one stage's start rows so that **no two runners leave in the same minute through
//! the same first control.**
//!
//! A row is a start line: its classes go one after another, one runner every `interval`
//! minutes from the row's first start (see [`super::start_list`]). Two rows whose classes
//! share a first control may both run — that is how a busy control is kept busy — provided
//! their minutes never meet. Rows through different first controls never interact.
//!
//! The rows come from nothing: courses grouped by their first control, a group given as many
//! rows as the interval has minutes (two rows on a two-minute interval take the even and the
//! odd minutes), each course — all its classes, never split — dealt largest first onto the
//! shortest row. Or they come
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
    let interval = input
        .get("interval_minutes")
        .and_then(integer)
        .unwrap_or_else(|| request.setting_i64("default_interval_minutes", 2))
        .max(1);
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
        None => rebuild(&world, categories, interval, |c| course_of.get(c).map(|(i, _)| *i)),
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

/// Rows from nothing: per first control, as many rows as the interval has minutes (no more
/// than there are courses), each course's classes dealt together, largest first, onto the
/// shortest.
fn rebuild(
    world: &Field<'_>,
    categories: &[Value],
    interval: i64,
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
    let mut rows = Vec::new();
    for (_, mut units) in groups {
        units.sort_by_key(|u| (-size(u), u[0].clone()));
        let lanes = (interval as usize).min(units.len()).max(1);
        let mut lane_rows: Vec<(i64, Vec<String>)> = vec![(0, Vec::new()); lanes];
        for unit in units {
            let shortest = lane_rows.iter_mut().min_by_key(|(n, _)| *n).expect("one lane at least");
            shortest.0 += size(&unit);
            shortest.1.extend(unit);
        }
        rows.extend(lane_rows.into_iter().filter(|(_, c)| !c.is_empty()).map(|(_, mut classes)| {
            // A course's classes side by side, so the row reads course by course.
            classes.sort_by_key(|c| (course(c).unwrap_or(usize::MAX), -world.runners(c), c.clone()));
            Row { interval, classes, offset: 0, pinned: false }
        }));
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
        let p = plan(&data, json!({ "interval_minutes": 1 }));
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
