//! A two-day weekend simulated at size, checked against what was simulated.
//!
//! `rounds_entered.rs` pins each case by hand; this mixes all of them into one field, seeded,
//! and checks every answer the format gives against the ground truth the generator kept:
//! who runs which day, shared sticks, cards changed on day two, classes changed on day two,
//! out of competition, mispunches, retirements, non-starters, cards not yet read, reads the
//! finish never stamped. The function calls are timed, so a size that gets slow shows here.
//!
//! `cargo test -p steel_formats --test weekend_simulation -- --nocapture` prints the figures;
//! the 2,000-entry run is `--ignored`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

const DAYS: [&str; 2] = ["d1", "d2"];
const ZERO: i64 = 10 * 3600;

/// A small deterministic generator, so a failure is the same failure next time.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Ok(i64),
    Mispunch,
    Retired,
    /// Ticked absent at the start.
    NotStarted,
    /// Went out; card not read yet.
    Out,
}

#[derive(Clone, Debug)]
struct Truth {
    id: String,
    /// Class per day run (a class change on day two makes these differ).
    class: HashMap<&'static str, String>,
    rounds: Vec<&'static str>,
    outcome: HashMap<&'static str, Outcome>,
    ooc: HashSet<&'static str>,
}

struct Weekend {
    data: Collections,
    readouts: Vec<Value>,
    truth: Vec<Truth>,
    cases: BTreeMap<&'static str, usize>,
}

fn generate(entries: usize, seed: u64) -> Weekend {
    let mut rng = Rng(seed);
    let classes: Vec<String> = (0..12).map(|i| format!("c{i}")).collect();
    let mut data = Collections::new();
    data.insert(
        "stages",
        vec![
            json!({ "id": "d1", "name": "1. nap", "date": "2026-12-19", "zero_time": "10:00" }),
            json!({ "id": "d2", "name": "2. nap", "date": "2026-12-20", "zero_time": "10:00" }),
        ],
    );
    data.insert("categories", classes.iter().map(|c| json!({ "id": c, "name": c.to_uppercase() })).collect());
    let course = |day: &str, class: &str| -> Vec<String> {
        let base = if day == "d1" { 31 } else { 61 };
        let n: usize = class[1..].parse().unwrap();
        (0..4).map(|k| format!("{}", base + (n + k) % 20)).collect()
    };
    let mut courses = Vec::new();
    for day in DAYS {
        for class in &classes {
            courses.push(json!({ "id": format!("k-{day}-{class}"), "stage_id": day, "controls": course(day, class), "category_ids": [class] }));
        }
    }
    data.insert("courses", courses);

    let mut cases: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut people = Vec::new();
    let mut truth = Vec::new();
    let mut reads = Vec::new();
    let mut start_list = Vec::new();
    let mut checks = Vec::new();
    let mut minute: HashMap<(&str, String), i64> = HashMap::new();
    let mut i = 0usize;
    while i < entries {
        let id = format!("p{i}");
        let class = classes[rng.below(classes.len() as u64) as usize].clone();
        let mut card = format!("{}", 100_000 + i);
        // Who runs which day.
        let roll = rng.below(100);
        let mut rounds: Vec<&'static str> = if roll < 10 {
            vec!["d1"]
        } else if roll < 20 {
            vec!["d2"]
        } else {
            vec!["d1", "d2"]
        };
        // A stick lent across the days: this one Saturday, the next Sunday.
        let mut sibling = false;
        if rng.chance(3) && i + 1 < entries {
            rounds = vec!["d1"];
            sibling = true;
            *cases.entry("stick lent across days").or_default() += 1;
        }
        let mut entry = json!({ "id": id, "name": format!("Runner {i}"), "category_id": class, "si_card": card });
        if rounds.len() == 1 {
            entry["stage_ids"] = json!(rounds);
            *cases.entry("one day only").or_default() += 1;
        }
        let mut t = Truth { id: id.clone(), class: HashMap::new(), rounds: rounds.clone(), outcome: HashMap::new(), ooc: HashSet::new() };
        // A class change before day two, recorded as the screens record it.
        let mut class_two = class.clone();
        if rounds.len() == 2 && rng.chance(2) {
            class_two = classes[(classes.iter().position(|c| *c == class).unwrap() + 1) % classes.len()].clone();
            entry["category_id"] = json!(class_two);
            entry["round_classes"] = json!({ "d1": class });
            *cases.entry("class changed on day two").or_default() += 1;
        }
        // A card changed on day two: day one's reads were tied to them by name when it happened.
        let changed_card = rounds.len() == 2 && rng.chance(3);
        if changed_card {
            *cases.entry("card changed on day two").or_default() += 1;
        }
        for day in &rounds {
            let cls = if *day == "d1" { class.clone() } else { class_two.clone() };
            t.class.insert(*day, cls.clone());
            if rng.chance(2) {
                t.ooc.insert(*day);
                *cases.entry("out of competition (a day)").or_default() += 1;
            }
            let m = minute.entry((*day, cls.clone())).or_insert(0);
            let at = *m;
            *m += 1;
            start_list.push(json!({ "id": format!("s-{day}-{id}"), "stage_id": day, "category_id": cls, "competitor_id": id, "start_minute": at }));
            let roll = rng.below(100);
            let outcome = match roll {
                0..=2 => Outcome::NotStarted,
                3..=5 => Outcome::Out,
                6..=9 => Outcome::Mispunch,
                10..=11 => Outcome::Retired,
                _ => Outcome::Ok(1200 + rng.below(3000) as i64),
            };
            *cases.entry(match outcome {
                Outcome::Ok(_) => "clean run",
                Outcome::Mispunch => "mispunch",
                Outcome::Retired => "retired",
                Outcome::NotStarted => "did not start",
                Outcome::Out => "not read yet",
            }).or_default() += 1;
            if outcome == Outcome::NotStarted {
                checks.push(json!({ "id": format!("c-{day}-{id}"), "stage_id": day, "competitor_id": id, "status": "dns" }));
            }
            let start = ZERO + at * 60;
            let controls = course(day, &cls);
            let read_card = if changed_card && *day == "d2" { format!("9{card}") } else { card.clone() };
            let punches = match &outcome {
                Outcome::Ok(_) | Outcome::Mispunch | Outcome::Retired => {
                    let el = if let Outcome::Ok(el) = &outcome { *el } else { 2000 };
                    let mut p = vec![json!({ "control": "START", "timestamp": start })];
                    for (k, c) in controls.iter().enumerate() {
                        if outcome == Outcome::Mispunch && k == 1 {
                            continue;
                        }
                        p.push(json!({ "control": c, "timestamp": start + (k as i64 + 1) * 120 }));
                    }
                    if outcome != Outcome::Retired {
                        p.push(json!({ "control": "FINISH", "timestamp": start + el }));
                    }
                    Some(p)
                }
                _ => None,
            };
            if let Some(punches) = punches {
                // One read in twenty arrives before the finish chose the day — never for a stick
                // two people share, where position on the card cannot tell them apart.
                let unstamped = !sibling && rounds.len() == 1 && rng.chance(5);
                if unstamped {
                    *cases.entry("read with no round picked").or_default() += 1;
                }
                let mut read = json!({ "id": format!("r-{day}-{id}"), "card_number": read_card, "stage_id": if unstamped { "" } else { *day }, "punches": punches });
                if changed_card && *day == "d1" {
                    read["competitor_id"] = json!(id);
                }
                reads.push(read);
            }
            t.outcome.insert(*day, outcome);
        }
        if changed_card {
            card = format!("9{card}");
            entry["si_card"] = json!(card);
        }
        if !t.ooc.is_empty() {
            entry["ooc_stage_ids"] = json!(t.ooc.iter().collect::<Vec<_>>());
        }
        people.push(entry);
        truth.push(t);
        i += 1;
        if sibling {
            // The sibling: same stick, Sunday alone, every outcome clean.
            let sid = format!("p{i}");
            let cls = classes[rng.below(classes.len() as u64) as usize].clone();
            people.push(json!({ "id": sid, "name": format!("Runner {i}"), "category_id": cls, "si_card": card, "stage_ids": ["d2"] }));
            let m = minute.entry(("d2", cls.clone())).or_insert(0);
            let at = *m;
            *m += 1;
            start_list.push(json!({ "id": format!("s-d2-{sid}"), "stage_id": "d2", "category_id": cls, "competitor_id": sid, "start_minute": at }));
            let el = 1500 + rng.below(2000) as i64;
            let start = ZERO + at * 60;
            let mut p = vec![json!({ "control": "START", "timestamp": start })];
            for (k, c) in course("d2", &cls).iter().enumerate() {
                p.push(json!({ "control": c, "timestamp": start + (k as i64 + 1) * 120 }));
            }
            p.push(json!({ "control": "FINISH", "timestamp": start + el }));
            reads.push(json!({ "id": format!("r-d2-{sid}"), "card_number": card, "stage_id": "d2", "punches": p }));
            truth.push(Truth {
                id: sid,
                class: [("d2", cls)].into_iter().collect(),
                rounds: vec!["d2"],
                outcome: [("d2", Outcome::Ok(el))].into_iter().collect(),
                ooc: HashSet::new(),
            });
            i += 1;
        }
    }
    data.insert("competitors", people);
    data.insert("start_list", start_list);
    data.insert("start_checks", checks);
    Weekend { data, readouts: reads, truth, cases }
}

fn request<'a>(w: &'a Weekend, input: &'a Value, cfg: &'a serde_json::Map<String, Value>) -> Request<'a> {
    static REF: std::sync::LazyLock<EventRef> =
        std::sync::LazyLock::new(|| EventRef { id: "e".into(), name: "sim".into(), slug: "sim".into(), schema: None });
    Request { event: &REF, config: cfg, input, data: &w.data, readouts: &w.readouts }
}

fn field(v: &Value, k: &str) -> String {
    v.get(k).map(|x| x.as_str().map(str::to_owned).unwrap_or_else(|| x.to_string())).unwrap_or_default()
}

/// Runs everything, checks it, and returns the timings in milliseconds.
fn check(entries: usize, seed: u64) -> BTreeMap<String, f64> {
    let w = generate(entries, seed);
    let cfg = json!({ "zero_time": "10:00", "punch_start": true }).as_object().unwrap().clone();
    let mut ms: BTreeMap<String, f64> = BTreeMap::new();
    let mut timed = |name: &str, f: &mut dyn FnMut() -> Value| -> Value {
        let at = Instant::now();
        let out = f();
        ms.insert(name.to_owned(), at.elapsed().as_secs_f64() * 1000.0);
        out
    };
    let call = |f: &str, input: Value| -> Value {
        MULTIDAY.compute(f, &request(&w, &input, &cfg)).unwrap_or_else(|e| panic!("{f}: {e}"))
    };
    let truth: HashMap<&str, &Truth> = w.truth.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut problems: Vec<String> = Vec::new();

    for day in DAYS {
        let rows = timed(&format!("compute_stage {day}"), &mut || call("compute_stage", json!({ "stage_id": day })));
        let rows = rows.as_array().unwrap();
        let mut seen = HashSet::new();
        for row in rows {
            let id = field(row, "competitor_id");
            let Some(t) = truth.get(id.as_str()) else { continue };
            seen.insert(id.clone());
            if !t.rounds.contains(&day) {
                problems.push(format!("{day}: {id} has a row and does not run it"));
                continue;
            }
            if field(row, "category_id") != t.class[day] {
                problems.push(format!("{day}: {id} ranked in {} not {}", field(row, "category_id"), t.class[day]));
            }
            let status = field(row, "status");
            let expected = match &t.outcome[day] {
                Outcome::Ok(_) if t.ooc.contains(day) => "OOC",
                Outcome::Ok(_) => "OK",
                Outcome::Mispunch => "MP",
                Outcome::Retired => "DNF",
                Outcome::NotStarted => "DNS",
                Outcome::Out => "RUNNING",
            };
            if status != expected {
                problems.push(format!("{day}: {id} is {status}, ran {:?} (ooc {})", t.outcome[day], t.ooc.contains(day)));
            }
            if let Outcome::Ok(el) = t.outcome[day]
                && row["elapsed_seconds"] != json!(el)
            {
                problems.push(format!("{day}: {id} timed {} not {el}", row["elapsed_seconds"]));
            }
            let placed = !row["place"].is_null();
            if placed != (expected == "OK") {
                problems.push(format!("{day}: {id} placed={placed} as {status}"));
            }
        }
        for t in &w.truth {
            if t.rounds.contains(&day) && !seen.contains(&t.id) {
                problems.push(format!("{day}: {} runs it and has no row", t.id));
            }
        }
        // Places: 1.. by time within a class, ties shared.
        let mut by_class: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
        for row in rows.iter().filter(|r| !r["place"].is_null()) {
            by_class.entry(field(row, "category_id")).or_default().push((row["elapsed_seconds"].as_i64().unwrap(), row["place"].as_i64().unwrap()));
        }
        for (class, mut placed) in by_class {
            placed.sort();
            for (n, (time, place)) in placed.iter().enumerate() {
                let first_equal = placed.iter().position(|(t, _)| t == time).unwrap() as i64 + 1;
                if *place != first_equal {
                    problems.push(format!("{day} {class}: {n}th fastest placed {place}, not {first_equal}"));
                }
            }
        }
        // Still out: runs the day, drawn, not read, not marked absent.
        let out = timed(&format!("still_out {day}"), &mut || call("still_out", json!({ "stage_id": day })));
        let out: HashSet<String> = out.as_array().unwrap().iter().map(|r| field(r, "competitor_id")).collect();
        let expected: HashSet<String> = w.truth.iter().filter(|t| t.outcome.get(day) == Some(&Outcome::Out)).map(|t| t.id.clone()).collect();
        if out != expected {
            problems.push(format!("{day}: still out {} vs {} expected", out.len(), expected.len()));
        }
        timed(&format!("public_view stage {day}"), &mut || call("public_view", json!({ "stage": "stage_results", "stage_id": day })));
        timed(&format!("public_view start {day}"), &mut || call("public_view", json!({ "stage": "start_list", "stage_id": day })));
    }

    // The standings.
    let overall = timed("compute_overall", &mut || call("compute_overall", json!({})));
    let mut rows_of: HashMap<String, Vec<&Value>> = HashMap::new();
    for row in overall.as_array().unwrap() {
        rows_of.entry(field(row, "competitor_id")).or_default().push(row);
    }
    for t in &w.truth {
        let rows = rows_of.get(&t.id).cloned().unwrap_or_default();
        let clean = |d: &str| matches!(t.outcome.get(d), Some(Outcome::Ok(_)));
        let changed = t.rounds.len() == 2 && t.class["d1"] != t.class["d2"];
        let all_clean = t.rounds.iter().all(|d| clean(d));
        let expected = if changed && all_clean {
            "CLASS_CHANGED"
        } else if t.rounds.len() < 2 && all_clean {
            "NOT_TAKING_PART"
        } else if t.rounds.len() == 2 && all_clean {
            if t.ooc.is_empty() { "OK" } else { "OOC" }
        } else {
            "INCOMPLETE"
        };
        let want_rows = if changed && all_clean { 2 } else { 1 };
        if rows.len() != want_rows || rows.iter().any(|r| field(r, "status") != expected) {
            problems.push(format!("overall: {} has {:?}, expected {want_rows}× {expected}", t.id, rows.iter().map(|r| field(r, "status")).collect::<Vec<_>>()));
            continue;
        }
        if expected == "OK" || expected == "OOC" {
            let sum: i64 = t.rounds.iter().map(|d| if let Outcome::Ok(e) = t.outcome[d] { e } else { 0 }).sum();
            if rows[0]["total_seconds"] != json!(sum) {
                problems.push(format!("overall: {} total {} not {sum}", t.id, rows[0]["total_seconds"]));
            }
            if (expected == "OK") == rows[0]["place"].is_null() {
                problems.push(format!("overall: {} {expected} place {}", t.id, rows[0]["place"]));
            }
        }
    }
    timed("public_view overall", &mut || call("public_view", json!({ "stage": "overall" })));

    // The finish's log: every read finds its runner, filed under the day it was run.
    let mut log = w.readouts.clone();
    let input = Value::Null;
    let at = Instant::now();
    MULTIDAY.annotate_readouts(&request(&w, &input, &cfg), &mut log).unwrap();
    ms.insert("annotate_readouts".into(), at.elapsed().as_secs_f64() * 1000.0);
    for row in &log {
        let id = field(row, "id");
        let (day, who) = id.trim_start_matches("r-").split_once('-').unwrap();
        if field(row, "competitor_id") != who {
            problems.push(format!("log: {id} is {}'s", field(row, "competitor_id")));
        }
        if field(row, "stage_id") != day {
            problems.push(format!("log: {id} filed under {}", field(row, "stage_id")));
        }
    }

    // Draws: each day's draw holds exactly who runs it.
    let mut drawn_data = generate(entries, seed);
    drawn_data.data.insert("start_list", Vec::new());
    drawn_data.data.insert("start_checks", Vec::new());
    for day in DAYS {
        let input = json!({ "stage_id": day, "interval_minutes": 1 });
        let at = Instant::now();
        let produced = MULTIDAY.compute("generate_stage_start_list", &request(&drawn_data, &input, &cfg)).unwrap();
        ms.insert(format!("draw {day}"), at.elapsed().as_secs_f64() * 1000.0);
        let drawn: HashSet<String> = produced["operations"].as_array().unwrap().iter().map(|op| field(&op["doc"], "competitor_id")).collect();
        let runs: HashSet<String> = drawn_data.truth.iter().filter(|t| t.rounds.contains(&day)).map(|t| t.id.clone()).collect();
        if drawn != runs {
            problems.push(format!("draw {day}: {} drawn, {} run it", drawn.len(), runs.len()));
        }
    }

    println!("\n== {entries} entries (seed {seed}), {} reads ==", w.readouts.len());
    for (case, n) in &w.cases {
        println!("  {case:<30} {n}");
    }
    for (name, t) in &ms {
        println!("  {name:<28} {t:>9.1} ms");
    }
    if !problems.is_empty() {
        for p in problems.iter().take(25) {
            println!("  PROBLEM {p}");
        }
        panic!("{} problems in a {entries}-entry weekend", problems.len());
    }
    ms
}

#[test]
fn a_simulated_weekend_of_200_answers_as_simulated() {
    for seed in [1, 2, 3, 4, 5] {
        check(200, seed);
    }
}

#[test]
fn a_simulated_weekend_of_600_answers_as_simulated() {
    check(600, 42);
}

#[test]
#[ignore = "the size of a national weekend; slow in a debug build"]
fn a_simulated_weekend_of_2000_answers_as_simulated() {
    check(2000, 7);
}
