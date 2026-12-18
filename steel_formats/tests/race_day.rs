//! A race day as the start and the finish live it, one scenario per test.
//!
//! Each test is something that happens on a real morning — somebody late, somebody holding a
//! stick that is not theirs, a station that stopped working — told in the documents the start
//! check and the finish desk write, and asserted on what the results then say. The screens'
//! own rules (who is early, what a card at the start ticks) are pinned beside them in
//! `steel_ui/scripts/check-start-desk.mjs`.

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

/// The round's zero, 10:00.
const ZERO: i64 = 10 * 3600;
const MIN: i64 = 60;

/// One round at ten, one class on a four-control course, four runners drawn two minutes apart.
fn morning() -> Value {
    json!({
        "stages": [{ "id": "s1", "name": "Day 1", "date": "2026-11-21", "zero_time": "10:00" }],
        "categories": [{ "id": "f21", "name": "F21" }],
        "courses": [{ "id": "k1", "stage_id": "s1", "category_ids": ["f21"],
                      "controls": ["31", "32", "33", "34"] }],
        "competitors": [
            { "id": "anna", "name": "Anna", "category_id": "f21", "si_card": "1001" },
            { "id": "bela", "name": "Béla", "category_id": "f21", "si_card": "1002" },
            { "id": "cili", "name": "Cili", "category_id": "f21", "si_card": "1003" },
            { "id": "dani", "name": "Dani", "category_id": "f21", "si_card": "1004" }
        ],
        "start_list": [
            { "stage_id": "s1", "competitor_id": "anna", "category_id": "f21", "start_minute": 0 },
            { "stage_id": "s1", "competitor_id": "bela", "category_id": "f21", "start_minute": 2 },
            { "stage_id": "s1", "competitor_id": "cili", "category_id": "f21", "start_minute": 4 },
            { "stage_id": "s1", "competitor_id": "dani", "category_id": "f21", "start_minute": 6 }
        ],
        "start_checks": [],
        "stage_results": [],
        "control_credits": [],
        "finish_orders": []
    })
}

struct Day {
    data: Value,
    readouts: Vec<Value>,
}

impl Day {
    fn new() -> Self {
        Self { data: morning(), readouts: Vec::new() }
    }

    fn push(&mut self, collection: &str, doc: Value) -> &mut Self {
        self.data[collection].as_array_mut().expect("a collection").push(doc);
        self
    }

    fn set(&mut self, collection: &str, id: &str, field: &str, value: Value) -> &mut Self {
        let doc = self.data[collection]
            .as_array_mut()
            .expect("a collection")
            .iter_mut()
            .find(|d| d["id"] == id)
            .expect("the document");
        doc[field] = value;
        self
    }

    fn read(&mut self, id: &str, card: &str, punches: Vec<Value>) -> &mut Self {
        self.readouts.push(json!({
            "id": id, "card_number": card, "stage_id": "s1",
            "read_at": format!("2026-11-21T10:{:02}:00Z", self.readouts.len()),
            "punches": punches,
        }));
        self
    }

    fn call(&self, function: &str, input: Value) -> Value {
        let event = EventRef {
            id: "e".into(),
            name: "Race day".into(),
            slug: "race-day".into(),
            schema: Some("single_race".into()),
        };
        let config = serde_json::Map::new();
        let data: Collections = self
            .data
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap_or_default()))
            .collect();
        MULTIDAY
            .compute(function, &Request { event: &event, config: &config, input: &input, data: &data, readouts: &self.readouts })
            .unwrap_or_else(|e| panic!("{function} failed: {e}"))
    }

    fn results(&self) -> Vec<Value> {
        self.call("compute_stage", json!({ "stage_id": "s1" })).as_array().cloned().unwrap()
    }

    fn result(&self, who: &str) -> Value {
        self.results().into_iter().find(|r| r["competitor_id"] == who).expect("a result row")
    }

    fn still_out(&self) -> Vec<Value> {
        self.call("still_out", json!({ "stage_id": "s1" })).as_array().cloned().unwrap()
    }

    /// The finish screen's log: each read with whose it is and what it was worth.
    fn log(&self) -> Vec<Value> {
        let event = EventRef { id: "e".into(), name: "Race day".into(), slug: "race-day".into(), schema: Some("single_race".into()) };
        let config = serde_json::Map::new();
        let input = json!({});
        let data: Collections = self
            .data
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap_or_default()))
            .collect();
        let mut rows = self.readouts.clone();
        MULTIDAY
            .annotate_readouts(&Request { event: &event, config: &config, input: &input, data: &data, readouts: &self.readouts }, &mut rows)
            .expect("the finish screen");
        rows
    }
}

/// Punches as a station records them: an optional START, controls a minute and a half apart,
/// and the FINISH at `elapsed` after `start`.
fn card(start: i64, punched_start: bool, controls: &[&str], elapsed: i64) -> Vec<Value> {
    let mut punches = Vec::new();
    if punched_start {
        punches.push(json!({ "control": "START", "timestamp": start }));
    }
    for (leg, control) in controls.iter().enumerate() {
        punches.push(json!({ "control": control, "timestamp": start + (leg as i64 + 1) * 90 }));
    }
    punches.push(json!({ "control": "FINISH", "timestamp": start + elapsed }));
    punches
}

const COURSE: [&str; 4] = ["31", "32", "33", "34"];

fn started(competitor: &str) -> Value {
    json!({ "id": format!("s1-{competitor}"), "stage_id": "s1", "competitor_id": competitor, "status": "started" })
}

fn splits(row: &Value) -> Vec<Value> {
    row["splits"].as_array().cloned().unwrap_or_default()
}

// ---- the start ---------------------------------------------------------------------------

#[test]
fn on_time_a_runner_is_timed_from_their_start_punch() {
    let mut day = Day::new();
    day.push("start_checks", started("anna"));
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN));
    let anna = day.result("anna");
    assert_eq!(anna["status"], "OK");
    assert_eq!(anna["elapsed_seconds"], 30 * MIN);
    assert_eq!(anna["place"], 1);
}

#[test]
fn late_through_their_own_fault_a_runner_keeps_the_drawn_minute() {
    // Béla was drawn 10:02 and came to the box at 10:09. Ticked off as started, nothing
    // moved: with no start punch the clock is the drawn minute, so the seven minutes are his.
    let mut day = Day::new();
    day.push("start_checks", started("bela"));
    day.read("r1", "1002", card(ZERO + 9 * MIN, false, &COURSE, 30 * MIN));
    assert_eq!(day.result("bela")["elapsed_seconds"], 37 * MIN, "from 10:02, not from 10:09");

    // A start punch is when he actually went, and wins over any plan.
    let mut day = Day::new();
    day.push("start_checks", started("bela"));
    day.read("r1", "1002", card(ZERO + 9 * MIN, true, &COURSE, 30 * MIN));
    assert_eq!(day.result("bela")["elapsed_seconds"], 30 * MIN);
}

#[test]
fn late_and_given_a_new_minute_a_runner_is_timed_and_looked_for_from_it() {
    // The start accepted it was not her fault and sent her at 10:09 (the Late start dialog).
    let mut day = Day::new();
    day.push("start_checks", json!({ "id": "s1-cili", "stage_id": "s1", "competitor_id": "cili",
                                     "status": "late", "start_minute": 9 }));
    let out = day.still_out();
    let cili = out.iter().find(|r| r["competitor_id"] == "cili").expect("still out");
    assert_eq!(cili["start_minute"], 9);
    assert_eq!(cili["start_seconds"], ZERO + 9 * MIN);

    day.read("r1", "1003", card(ZERO + 9 * MIN, false, &COURSE, 30 * MIN));
    assert_eq!(day.result("cili")["elapsed_seconds"], 30 * MIN);
}

#[test]
fn early_and_let_in_at_a_new_time_a_runner_is_timed_from_it() {
    // Dani, drawn 10:06, turned up at 10:01 and was let in at 10:02 (the Early dialog).
    let mut day = Day::new();
    day.push("start_checks", json!({ "id": "s1-dani", "stage_id": "s1", "competitor_id": "dani",
                                     "status": "started", "start_minute": 2 }));
    day.read("r1", "1004", card(ZERO + 2 * MIN, false, &COURSE, 25 * MIN));
    assert_eq!(day.result("dani")["elapsed_seconds"], 25 * MIN);

    // Let in at their own time: they wait in the box, and the drawn minute stands.
    let mut day = Day::new();
    day.push("start_checks", started("dani"));
    day.read("r1", "1004", card(ZERO + 6 * MIN, false, &COURSE, 25 * MIN));
    assert_eq!(day.result("dani")["elapsed_seconds"], 25 * MIN);
}

#[test]
fn a_different_start_time_accepted_on_the_day_is_the_runners_for_that_round_only() {
    // Anna, drawn 10:00, asked to go at 10:20 to look after a child, and the start agreed.
    let mut day = Day::new();
    day.push("start_checks", json!({ "id": "s1-anna", "stage_id": "s1", "competitor_id": "anna",
                                     "status": "late", "start_minute": 20,
                                     "comment": "asked to go later" }));
    let out = day.still_out();
    assert_eq!(out.iter().find(|r| r["competitor_id"] == "anna").unwrap()["start_minute"], 20);
    day.read("r1", "1001", card(ZERO + 20 * MIN, false, &COURSE, 30 * MIN));
    assert_eq!(day.result("anna")["elapsed_seconds"], 30 * MIN);
}

#[test]
fn a_runner_with_somebody_elses_card_runs_on_it_once_the_start_moves_the_card() {
    // Dani came to the box holding Anna's 1001. The start changed Dani's card to 1001
    // ("Change card"), which clears it from Anna's entry and keeps the old one on the check.
    let mut day = Day::new();
    day.set("competitors", "dani", "si_card", json!("1001"))
        .set("competitors", "anna", "si_card", json!(""))
        .push("start_checks", json!({ "id": "s1-dani", "stage_id": "s1", "competitor_id": "dani",
                                      "status": "started", "new_card": "1001", "old_card": "1004" }));
    day.read("r1", "1001", card(ZERO + 6 * MIN, true, &COURSE, 28 * MIN));
    assert_eq!(day.result("dani")["status"], "OK");
    assert_eq!(day.result("dani")["elapsed_seconds"], 28 * MIN);
    assert_eq!(day.result("anna")["status"], "RUNNING", "nobody's read is Anna's");
    let log = day.log();
    assert_eq!(log[0]["competitor"], "Dani");
}

#[test]
fn a_card_nobody_holds_at_the_start_entered_there_is_timed_and_looked_for() {
    // 2001 belonged to nobody; the start entered Emese with it and sent her at the next
    // minute, 10:07 — a start check's minute, with no row in the drawn list.
    let mut day = Day::new();
    day.push("competitors", json!({ "id": "emese", "name": "Emese", "category_id": "f21", "si_card": "2001" }))
        .push("start_checks", json!({ "id": "s1-emese", "stage_id": "s1", "competitor_id": "emese",
                                      "status": "started", "start_minute": 7 }));
    let out = day.still_out();
    let emese = out.iter().find(|r| r["competitor_id"] == "emese").expect("out there, so on the list");
    assert_eq!(emese["start_minute"], 7);

    day.read("r1", "2001", card(ZERO + 7 * MIN, false, &COURSE, 31 * MIN));
    assert_eq!(day.result("emese")["status"], "OK");
    assert_eq!(day.result("emese")["elapsed_seconds"], 31 * MIN);
}

#[test]
fn marked_absent_at_the_start_and_then_read_at_the_finish_started_after_all() {
    let mut day = Day::new();
    day.push("start_checks", json!({ "id": "s1-bela", "stage_id": "s1", "competitor_id": "bela", "status": "dns" }));
    assert_eq!(day.result("bela")["status"], "DNS");
    assert!(day.still_out().iter().all(|r| r["competitor_id"] != "bela"), "nobody goes looking");
    day.read("r1", "1002", card(ZERO + 2 * MIN, true, &COURSE, 30 * MIN));
    assert_eq!(day.result("bela")["status"], "OK");
}

// ---- the finish --------------------------------------------------------------------------

#[test]
fn a_clean_read_is_a_ranked_time_with_its_legs_and_the_run_in() {
    let mut day = Day::new();
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN))
        .read("r2", "1002", card(ZERO + 2 * MIN, true, &COURSE, 28 * MIN));
    assert_eq!(day.result("bela")["place"], 1);
    assert_eq!(day.result("anna")["place"], 2);
    let legs = splits(&day.result("anna"));
    assert_eq!(legs.len(), 5, "four controls and the run-in");
    assert_eq!(legs[4]["finish"], true);
    assert!(day.still_out().iter().all(|r| r["competitor_id"] != "anna"));
    let log = day.log();
    assert_eq!(log[0]["result"], "OK");
    assert_eq!(log[0]["competitor"], "Anna");
    // Of how many: what a slip prints beside the place.
    assert_eq!(log[0]["class_finished"], 2);
}

#[test]
fn extra_controls_on_the_card_cost_nothing_and_are_shown_as_extra() {
    let mut day = Day::new();
    day.read("r1", "1001", card(ZERO, true, &["31", "45", "32", "33", "33", "34"], 30 * MIN));
    let anna = day.result("anna");
    assert_eq!(anna["status"], "OK");
    assert_eq!(anna["elapsed_seconds"], 30 * MIN);
    let extra: Vec<_> = splits(&anna).into_iter().filter(|l| l["order"].is_null()).collect();
    assert_eq!(extra.len(), 2, "the wrong one and the second visit");
    assert_eq!(extra[0]["control"], "45");
}

#[test]
fn a_missing_control_is_a_mispunch_that_names_the_control() {
    let mut day = Day::new();
    day.read("r1", "1001", card(ZERO, true, &["31", "32", "34"], 30 * MIN));
    let anna = day.result("anna");
    assert_eq!(anna["status"], "MP");
    assert!(anna["elapsed_seconds"].is_null());
    assert!(anna["place"].is_null());
    let missed: Vec<_> = splits(&anna).into_iter().filter(|l| l["missed"] == true).collect();
    assert_eq!(missed.len(), 1);
    assert_eq!(missed[0]["control"], "33");
    assert_eq!(day.log()[0]["result"], "MP");
}

#[test]
fn a_read_of_somebody_elses_card_is_given_to_who_ran_it_at_the_desk() {
    // Nobody noticed at the start: Dani ran on Anna's 1001, and the card names Anna.
    let mut day = Day::new();
    day.read("r1", "1001", card(ZERO + 6 * MIN, true, &COURSE, 28 * MIN));
    assert_eq!(day.result("anna")["status"], "OK", "until somebody says");

    // The desk: "Assign to another runner…" → Dani.
    day.readouts[0]["competitor_id"] = json!("dani");
    assert_eq!(day.result("dani")["status"], "OK");
    assert_eq!(day.result("dani")["elapsed_seconds"], 28 * MIN);
    assert_eq!(day.result("anna")["status"], "RUNNING", "and Anna is still out, as she is");
    assert!(day.still_out().iter().any(|r| r["competitor_id"] == "anna"));
    assert_eq!(day.log()[0]["competitor"], "Dani");
}

#[test]
fn a_read_typed_in_by_hand_is_an_ordinary_read() {
    // "Add a read by hand": the card would not read, the times came off the backup label.
    let mut day = Day::new();
    day.readouts.push(json!({
        "id": "manual-1", "card_number": "1002", "stage_id": "s1",
        "punches": card(ZERO + 2 * MIN, true, &COURSE, 33 * MIN),
    }));
    assert_eq!(day.result("bela")["status"], "OK");
    assert_eq!(day.result("bela")["elapsed_seconds"], 33 * MIN);

    // And a result with no card at all, typed into the results: it wins whole.
    let mut day = Day::new();
    day.push("stage_results", json!({ "id": "s1-cili", "stage_id": "s1", "competitor_id": "cili",
                                      "status": "OK", "elapsed_seconds": 2000 }));
    let cili = day.result("cili");
    assert_eq!(cili["elapsed_seconds"], 2000);
    assert_eq!(cili["entered_by_hand"], true);
}

#[test]
fn a_control_accepted_for_one_runner_on_proof_completes_their_run() {
    // Station 33 did not register Anna's card; the pin punch on her map shows she was there.
    let mut day = Day::new();
    day.read("r1", "1001", card(ZERO, true, &["31", "32", "34"], 30 * MIN))
        .read("r2", "1002", card(ZERO + 2 * MIN, true, &["31", "32", "34"], 31 * MIN));
    assert_eq!(day.result("anna")["status"], "MP");

    day.push("control_credits", json!({ "id": "s1-anna-33", "stage_id": "s1", "competitor_id": "anna",
                                        "control": "33", "comment": "pin punch on the map" }));
    let anna = day.result("anna");
    assert_eq!(anna["status"], "OK");
    assert_eq!(anna["elapsed_seconds"], 30 * MIN);
    assert_eq!(anna["place"], 1);
    let legs = splits(&anna);
    let excused: Vec<_> = legs.iter().filter(|l| l["excused"] == true).collect();
    assert_eq!(excused.len(), 1, "still on the paper, marked as accepted");
    assert_eq!(excused[0]["control"], "33");
    assert_eq!(day.result("bela")["status"], "MP", "for her alone");
    assert_eq!(day.log()[0]["result"], "OK");
}

#[test]
fn a_run_over_a_hard_time_limit_has_no_result() {
    let mut day = Day::new();
    day.set("stages", "s1", "time_limit_minutes", json!(30))
        .read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN))
        .read("r2", "1002", card(ZERO + 2 * MIN, true, &COURSE, 30 * MIN + 1))
        .read("r3", "1003", card(ZERO + 4 * MIN, true, &["31"], 50 * MIN));
    assert_eq!(day.result("bela")["status"], "OK", "a limit is the organisers' own unless it is said to be hard");
    day.set("stages", "s1", "time_limit_rule", json!("hard"));
    assert_eq!(day.result("anna")["status"], "OK", "on the limit is inside it");
    let bela = day.result("bela");
    assert_eq!(bela["status"], "OT");
    assert!(bela["elapsed_seconds"].is_null() && bela["place"].is_null());
    assert_eq!(bela["running_seconds"], 30 * MIN + 1, "the paper still says how long it took");
    assert_eq!(day.result("cili")["status"], "MP", "a missing control is said before the clock");

    // A wrong control's seconds are a charge, not running.
    day.set("stages", "s1", "penalty_seconds", json!(60))
        .read("r4", "1004", card(ZERO + 6 * MIN, true, &["31", "40", "32", "33", "34"], 30 * MIN));
    assert_eq!(day.result("dani")["status"], "OK");
    assert_eq!(day.result("dani")["elapsed_seconds"], 31 * MIN);
}

#[test]
fn a_control_is_free_once_everybody_who_may_come_to_it_is_out_of_time() {
    let mut day = Day::new();
    let asked = |day: &Day| day.call("collect_controls", json!({ "stage_id": "s1" }));
    assert_eq!(asked(&day)["limit_seconds"], Value::Null, "nothing to say without a limit");
    // Dani runs a class of their own, over controls only they go to; 33 is shared.
    day.set("stages", "s1", "time_limit_minutes", json!(60))
        .push("categories", json!({ "id": "f70", "name": "F70" }))
        .push("courses", json!({ "id": "k2", "stage_id": "s1", "category_ids": ["f70"], "controls": ["41", "33"] }))
        .set("competitors", "dani", "category_id", json!("f70"));
    let until = |plan: &Value, code: &str| {
        let row = plan["controls"].as_array().unwrap().iter().find(|c| c["control"] == code).unwrap().clone();
        (row["until"].as_i64().map(|s| (s - ZERO) / MIN), row["out"].as_i64().unwrap())
    };
    let plan = asked(&day);
    assert_eq!((until(&plan, "31"), until(&plan, "41"), until(&plan, "33")), ((Some(64), 3), (Some(66), 1), (Some(66), 4)));
    assert_eq!(plan["last"]["name"], "Dani");

    // Home, however long it took, and nobody else goes there.
    day.read("r4", "1004", card(ZERO + 6 * MIN, true, &["41", "33"], 70 * MIN));
    let plan = asked(&day);
    assert_eq!((until(&plan, "41"), until(&plan, "33")), ((None, 0), (Some(64), 3)));
    // Marked absent at the start: nobody to wait for.
    day.push("start_checks", json!({ "id": "c", "stage_id": "s1", "competitor_id": "cili", "status": "dns" }));
    assert_eq!(until(&asked(&day), "31"), (Some(62), 2));
    // No start time, so nothing can be promised of them.
    day.push("competitors", json!({ "id": "edit", "name": "Edit", "category_id": "f21", "si_card": "1005" }));
    assert_eq!(asked(&day)["unknown"], 1);
}

#[test]
fn the_judge_parts_runners_on_the_same_second() {
    let mut day = Day::new();
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN))
        .read("r2", "1002", card(ZERO, true, &COURSE, 30 * MIN))
        .read("r3", "1003", card(ZERO, true, &COURSE, 29 * MIN));
    assert_eq!((day.result("anna")["place"].clone(), day.result("bela")["place"].clone()), (json!(2), json!(2)));

    for (who, order) in [("bela", 1), ("anna", 2), ("cili", 3)] {
        day.push("finish_orders", json!({ "id": format!("s1-{who}"), "stage_id": "s1",
                                          "competitor_id": who, "order": order }));
    }
    assert_eq!(day.result("bela")["place"], 2);
    assert_eq!(day.result("anna")["place"], 3);
    assert_eq!(day.result("cili")["place"], 1, "a better time is never passed");
}

#[test]
fn a_control_taken_out_of_the_round_is_owed_by_nobody_and_its_legs_become_one() {
    // 33 stopped working at half past ten: some cards have it and some do not.
    let mut day = Day::new();
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN))
        .read("r2", "1002", card(ZERO + 2 * MIN, true, &["31", "32", "34"], 29 * MIN));
    assert_eq!(day.result("bela")["status"], "MP");

    day.set("stages", "s1", "void_controls", json!(["33"]));
    let (anna, bela) = (day.result("anna"), day.result("bela"));
    assert_eq!(anna["status"], "OK");
    assert_eq!(bela["status"], "OK");
    assert_eq!(bela["place"], 1);
    assert!(splits(&bela).iter().all(|l| l["missed"] != true), "nothing missed");
    let at_33 = splits(&anna).into_iter().find(|l| l["control"] == "33").unwrap();
    assert!(at_33["order"].is_null(), "a punch there is an extra one");
    // Everybody's course is three controls now, so the leg numbers agree across the class.
    assert_eq!(splits(&anna).iter().filter(|l| l["order"].is_number() && l["finish"] != true).count(), 3);

    // In a round that charges for a wrong control, a punch at the dead one is not wrong.
    day.set("stages", "s1", "penalty_seconds", json!(60));
    assert_eq!(day.result("anna")["elapsed_seconds"], 30 * MIN);
    assert_eq!(day.result("anna")["penalties"], 0);
}

#[test]
fn a_read_of_a_card_nobody_holds_is_unclaimed_until_somebody_is_entered_with_it() {
    let mut day = Day::new();
    day.read("r1", "7777", card(ZERO + 3 * MIN, true, &COURSE, 33 * MIN));
    assert_eq!(day.log()[0]["result"], "UNCLAIMED");

    // Entered from the dialog that opened, with the number already filled in.
    day.push("competitors", json!({ "id": "feri", "name": "Feri", "category_id": "f21", "si_card": "7777" }));
    let log = day.log();
    assert_eq!(log[0]["competitor"], "Feri");
    assert_eq!(log[0]["result"], "OK");
    assert_eq!(day.result("feri")["elapsed_seconds"], 33 * MIN);

    // Or given to somebody entered, who borrowed it: the read is theirs, the card stays as is.
    let mut day = Day::new();
    day.read("r1", "7777", card(ZERO + 4 * MIN, true, &COURSE, 33 * MIN));
    day.readouts[0]["competitor_id"] = json!("cili");
    assert_eq!(day.result("cili")["status"], "OK");
}

#[test]
fn the_public_board_lists_who_has_not_run_yet_by_their_start_with_its_time_and_day() {
    let mut day = Day::new();
    // Dani's minute moved to 10:01 at the start; Cili is back.
    day.push("start_checks", json!({ "id": "s1-dani", "stage_id": "s1", "competitor_id": "dani",
                                     "status": "", "start_minute": 1 }));
    day.read("r1", "1003", card(ZERO + 4 * MIN, true, &COURSE, 30 * MIN));
    let view = day.call("public_view", json!({ "stage": "stage_results", "stage_id": "s1" }));
    assert_eq!(view["stage_date"], "2026-11-21");
    let rows = view["rows"].as_array().unwrap();
    let order: Vec<_> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(order, ["Cili", "Anna", "Dani", "Béla"], "the result, then by start");
    assert!(rows[0]["start_time"].is_null(), "somebody with a result has no start to wait for");
    assert_eq!(rows[1]["start_time"], ZERO);
    assert_eq!(rows[2]["start_time"], ZERO + MIN);
    assert_eq!(rows[3]["start_time"], ZERO + 2 * MIN);
    // Each row names its runner, which is what a slip's link finds them by.
    assert_eq!(rows[0]["competitor_id"], "cili");
}

#[test]
fn a_free_starter_not_read_yet_is_marked_as_one_on_the_board() {
    let mut day = Day::new();
    day.data["categories"] = json!([{ "id": "f21", "name": "F21", "free_start": true }]);
    day.data["start_list"] = json!([]);
    day.read("r1", "1001", card(ZERO + 5 * MIN, true, &COURSE, 30 * MIN));
    let view = day.call("public_view", json!({ "stage": "stage_results", "stage_id": "s1" }));
    let row = |name: &str| view["rows"].as_array().unwrap().iter().find(|r| r["name"] == name).unwrap().clone();
    assert_eq!(row("Béla")["free_start"], true);
    assert!(row("Béla")["start_time"].is_null());
    assert_eq!(row("Anna")["free_start"], false, "read, so it is a result now");
}

#[test]
fn the_demo_reads_only_runners_who_have_gone_when_asked() {
    let mut day = Day::new();
    // Anna (10:00) and Béla (10:02) were ticked off; Cili (10:04) was not; Dani was moved to
    // 10:30 and ticked, but it is only 10:20.
    day.push("start_checks", started("anna"))
        .push("start_checks", started("bela"))
        .push("start_checks", json!({ "id": "s1-dani", "stage_id": "s1", "competitor_id": "dani",
                                      "status": "started", "start_minute": 30 }));
    let now = ZERO + 20 * MIN;
    let mut seen = std::collections::HashSet::new();
    for seed in 1..40 {
        let read = day.call(
            "invent_readout",
            json!({ "stage_id": "s1", "seed": seed, "started_only": true, "now_seconds": now }),
        );
        let who = read["competitor_id"].as_str().unwrap().to_owned();
        let punches = read["readout"]["punches"].as_array().unwrap();
        let last = punches.iter().filter_map(|p| p["timestamp"].as_i64()).max().unwrap();
        assert!(last <= now, "{who}'s card finished at {last}, after now");
        seen.insert(who);
    }
    assert_eq!(seen, ["anna", "bela"].iter().map(|s| s.to_string()).collect());

    // Read already — one of them never stamped with a round: nobody left who has gone.
    day.read("r1", "1001", card(ZERO, true, &COURSE, 10 * MIN))
        .read("r2", "1002", card(ZERO + 2 * MIN, true, &COURSE, 10 * MIN));
    day.readouts[1]["stage_id"] = json!("");
    let refused = std::panic::catch_unwind(|| {
        day.call("invent_readout", json!({ "stage_id": "s1", "started_only": true, "now_seconds": now }))
    });
    assert!(refused.is_err());
}

// ---- what the slip gets to print --------------------------------------------------------

/// The legs on the finish screen's row for `who`, as `(order, control, seconds)` — what the
/// slip's control area is printed from.
fn legs(day: &Day, who: &str) -> Vec<(Value, String, Value)> {
    let row = day.log().into_iter().find(|r| r["competitor_id"] == who).expect("a read of theirs");
    row["splits"]
        .as_array()
        .unwrap_or_else(|| panic!("no legs on {row}"))
        .iter()
        .map(|leg| (leg["order"].clone(), leg["control"].as_str().unwrap_or("").to_owned(), leg["seconds"].clone()))
        .collect()
}

/// **No start punch: the legs are timed from the start time drawn.** Béla goes at 10:02 and the
/// start box is not a punch; his slip still lists the course with times since 10:02.
#[test]
fn a_card_with_no_start_punch_is_timed_from_the_start_time_on_the_slip() {
    let mut day = Day::new();
    day.read("r1", "1002", card(ZERO + 2 * MIN, false, &["31", "32", "33", "34"], 400));
    assert_eq!(day.result("bela")["status"], "OK");
    let legs = legs(&day, "bela");
    assert_eq!(legs.len(), 5, "{legs:?}");
    assert_eq!(legs[0], (json!(1), "31".into(), json!(90)));
    assert_eq!(legs[3], (json!(4), "34".into(), json!(360)));
    // And the start the slip prints beside the finish: the start time drawn, 10:02.
    let row = day.log().into_iter().find(|r| r["competitor_id"] == "bela").unwrap();
    assert_eq!(row["start_seconds"], json!(ZERO + 2 * MIN), "{row}");
}

/// **A card that ran somebody else's race.** Cili's card comes back from another competition:
/// controls none of which are on her course. The slip lists each of hers as missed and each of
/// the card's as an extra, rather than an empty box.
#[test]
fn a_card_from_another_competition_lists_the_course_missed_and_the_punches_as_extras() {
    let mut day = Day::new();
    day.read("r1", "1003", card(ZERO + 4 * MIN, true, &["101", "102"], 300));
    assert_eq!(day.result("cili")["status"], "MP");
    let legs = legs(&day, "cili");
    let extras: Vec<&str> = legs.iter().filter(|l| l.0.is_null()).map(|l| l.1.as_str()).collect();
    assert_eq!(extras, ["101", "102"], "{legs:?}");
    let missed: Vec<&str> =
        legs.iter().filter(|l| l.0.is_number() && l.2.is_null()).map(|l| l.1.as_str()).collect();
    assert_eq!(missed, ["31", "32", "33", "34"], "{legs:?}");
}

/// **No finish punch, and no start punch either**: a retirement, and the slip still says where
/// they got to, timed from the start time drawn.
#[test]
fn a_retirement_still_lists_its_controls() {
    let mut day = Day::new();
    let mut punches = card(ZERO + 6 * MIN, false, &["31", "32"], 0);
    punches.retain(|p| p["control"] != "FINISH");
    day.read("r1", "1004", punches);
    assert_eq!(day.result("dani")["status"], "DNF");
    let legs = legs(&day, "dani");
    assert_eq!(legs[1], (json!(2), "32".into(), json!(180)), "{legs:?}");
    assert_eq!(legs.iter().filter(|l| l.2.is_null()).count(), 2, "33 and 34 missed: {legs:?}");
}

/// **A hired card read at the finish says so**, so the desk is stopped to take it back; once
/// taken back it says that instead.
#[test]
fn a_hired_card_read_at_the_finish_is_marked_until_it_is_returned() {
    let mut day = Day::new();
    day.set("competitors", "anna", "hire_card", json!(true));
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN));
    day.read("r2", "1002", card(ZERO + 2 * MIN, true, &COURSE, 30 * MIN));
    let row = |day: &Day, who: &str| day.log().into_iter().find(|r| r["competitor_id"] == who).unwrap();
    assert_eq!(row(&day, "anna")["hired_card"], true);
    assert_eq!(row(&day, "anna")["hired_card_returned"], false);
    assert_eq!(row(&day, "bela")["hired_card"], false, "his own card");

    day.set("competitors", "anna", "hire_returned", json!(true));
    assert_eq!(row(&day, "anna")["hired_card_returned"], true);
}

/// **A round run yesterday**: the device's clock says nine in the morning, which is before
/// yesterday's ten o'clock start only if the date is left out. With the date, everybody ticked
/// off yesterday has gone.
#[test]
fn the_demo_reads_yesterdays_starters_this_morning() {
    let mut day = Day::new();
    day.push("start_checks", started("anna")).push("start_checks", started("bela"));
    let morning = 9 * 3600;
    let read = day.call(
        "invent_readout",
        json!({ "stage_id": "s1", "seed": 3, "started_only": true, "now_seconds": morning, "today": "2026-11-22" }),
    );
    assert!(["anna", "bela"].contains(&read["competitor_id"].as_str().unwrap()), "{read}");
    // And a run of yesterday's is not squeezed into the minutes before nine.
    let start = read["readout"]["punches"][0]["timestamp"].as_i64().unwrap();
    assert!(start >= ZERO, "{read}");
}

/// **A free starter ticked off at the start** has no minute; the tick's own time is their start.
#[test]
fn the_demo_reads_a_free_starter_from_when_they_were_ticked() {
    let mut day = Day::new();
    day.data["categories"] = json!([{ "id": "f21", "name": "F21", "free_start": true }]);
    day.data["start_list"] = json!([]);
    // 09:05 UTC is 10:05 in Budapest in November.
    day.push("start_checks", json!({ "id": "s1-bela", "stage_id": "s1", "competitor_id": "bela",
                                     "status": "started", "at": "2026-11-21T09:05:00Z" }));
    let read = day.call(
        "invent_readout",
        json!({ "stage_id": "s1", "seed": 1, "started_only": true, "now_seconds": ZERO + 40 * MIN, "today": "2026-11-21" }),
    );
    assert_eq!(read["competitor_id"], "bela", "{read}");
    assert_eq!(read["readout"]["punches"][0]["timestamp"], ZERO + 5 * MIN, "{read}");
}

/// Where cards are not tied to entries the demo reads the card it is told, never an entry's
/// own, and the runner is somebody not already read — by who rather than by card.
#[test]
fn the_demo_reads_the_card_it_is_given_where_cards_are_not_tied() {
    let day = Day::new();
    for seed in 1..20 {
        let read = day.call("invent_readout", json!({ "stage_id": "s1", "seed": seed, "cards_tied": false, "card_number": "8999001" }));
        assert_eq!(read["readout"]["card_number"], "8999001");
        assert!(read["competitor_id"].is_string(), "whose run it was is still said: {read}");
    }
    let ids: Vec<String> = day.data["competitors"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect();
    let (last, rest) = ids.split_last().unwrap();
    let read = day.call("invent_readout", json!({ "stage_id": "s1", "seed": 3, "cards_tied": false, "card_number": "8999001", "exclude_competitors": rest }));
    assert_eq!(read["competitor_id"], json!(last));
    let refused = std::panic::catch_unwind(|| day.call("invent_readout", json!({ "stage_id": "s1", "seed": 3, "cards_tied": false })));
    assert!(refused.is_err(), "no card named, none to take");
}

/// Cards not tied and nobody entered left to read: a run on one of the round's courses, by
/// nobody in particular, on the card given. Tied, the same call still says nobody is left.
#[test]
fn with_untied_cards_and_nobody_left_the_demo_runs_a_course_by_nobody() {
    let day = Day::new();
    let everybody: Vec<String> = day.data["competitors"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect();
    let read = day.call(
        "invent_readout",
        json!({ "stage_id": "s1", "seed": 7, "cards_tied": false, "card_number": "8999001", "exclude_competitors": everybody }),
    );
    assert!(read["competitor_id"].is_null(), "nobody's: {read}");
    let punches = read["readout"]["punches"].as_array().unwrap();
    assert_eq!(punches.first().unwrap()["control"], "START");
    assert_eq!(punches.last().unwrap()["control"], "FINISH");
    assert!(punches.len() > 2, "a course's controls between: {read}");

    // Tied, with everybody already read, there is still nobody to read.
    let mut tied = Day::new();
    for c in tied.data["competitors"].as_array().unwrap().clone() {
        tied.read(&format!("r-{}", c["id"].as_str().unwrap()), c["si_card"].as_str().unwrap_or(""), vec![]);
    }
    let refused = std::panic::catch_unwind(|| tied.call("invent_readout", json!({ "stage_id": "s1", "seed": 7 })));
    assert!(refused.is_err(), "tied cards keep the old rule");
}

/// **Several classes in a round**: the demo runs somebody again once everybody has been read —
/// tied or not — and a run is on their own class's course or another's, saying which.
#[test]
fn with_several_classes_a_round_the_demo_reruns_people_in_their_class_or_another() {
    let mut day = Day::new();
    day.push("categories", json!({ "id": "m21", "name": "M21" }));
    day.push("courses", json!({ "id": "k2", "stage_id": "s1", "category_ids": ["m21"], "controls": ["41", "42", "43"] }));
    for c in day.data["competitors"].as_array().unwrap().clone() {
        let id = c["id"].as_str().unwrap();
        day.read(&format!("r-{id}"), c["si_card"].as_str().unwrap(), vec![]);
    }
    // Off, everybody read is nobody left.
    let refused = std::panic::catch_unwind(|| day.call("invent_readout", json!({ "stage_id": "s1", "seed": 7 })));
    assert!(refused.is_err(), "without the setting, the old rule");

    let mut classes = std::collections::HashSet::new();
    for seed in 1..40 {
        let read = day.call("invent_readout", json!({ "stage_id": "s1", "seed": seed, "several_categories": true }));
        assert!(read["competitor_id"].is_string(), "somebody runs again: {read}");
        let class = read["category_id"].as_str().unwrap().to_owned();
        let controls: Vec<String> = read["readout"]["punches"].as_array().unwrap().iter()
            .map(|p| p["control"].as_str().unwrap().to_owned())
            .filter(|c| c != "START" && c != "FINISH")
            .collect();
        let course = if class == "m21" { vec!["41", "42", "43"] } else { vec!["31", "32", "33", "34"] };
        assert_eq!(controls, course, "the course of the class it says: {read}");
        classes.insert(class);
    }
    assert_eq!(classes.len(), 2, "their own class and another: {classes:?}");

    // Evenly: four classes with a course, everybody entered in one of them — each about a
    // quarter of the runs, not half in their own.
    for (id, name, control) in [("h21", "H21", "51"), ("n21", "N21", "61")] {
        day.push("categories", json!({ "id": id, "name": name }));
        day.push("courses", json!({ "id": format!("k-{id}"), "stage_id": "s1", "category_ids": [id], "controls": [control] }));
    }
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for seed in 0..400 {
        let read = day.call("invent_readout", json!({ "stage_id": "s1", "seed": seed, "several_categories": true }));
        *counts.entry(read["category_id"].as_str().unwrap().to_owned()).or_default() += 1;
    }
    assert_eq!(counts.len(), 4, "{counts:?}");
    for (class, n) in &counts {
        assert!((70..=130).contains(n), "{class} ran {n} of 400, not about a quarter: {counts:?}");
    }

    // Cards not tied: the same, by runner.
    let everybody: Vec<String> = day.data["competitors"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect();
    let read = day.call(
        "invent_readout",
        json!({ "stage_id": "s1", "seed": 4, "cards_tied": false, "several_categories": true, "card_number": "8999001", "exclude_competitors": everybody }),
    );
    assert!(read["competitor_id"].is_string(), "somebody runs again rather than nobody: {read}");
}

/// **No start time of their own** — a free start, or no start times at all: the demo starts
/// them some second in the hour after zero time, not all at zero.
#[test]
fn the_demo_starts_a_runner_with_no_start_time_within_the_hour_after_zero() {
    let mut day = Day::new();
    day.data["start_list"] = json!([]);
    let mut starts = std::collections::HashSet::new();
    for seed in 1..40 {
        let read = day.call("invent_readout", json!({ "stage_id": "s1", "seed": seed, "cards_tied": false, "card_number": "8999001" }));
        let start = read["readout"]["punches"][0]["timestamp"].as_i64().unwrap();
        assert!((ZERO..=ZERO + 3600).contains(&start), "{start} is not in the hour after zero: {read}");
        starts.insert(start);
    }
    assert!(starts.len() > 30, "different seconds, not one time: {starts:?}");
    assert!(starts.iter().any(|s| s % 60 != 0), "on the second, not the minute");
}

/// **Teams on the results board**: each team's N best times added up and ranked on that; a
/// team with fewer than N finished has no place and goes after; without the setting, no table.
#[test]
fn the_board_ranks_teams_on_their_best_times_added_up() {
    let mut day = Day::new();
    day.data["teams"] = json!([{ "id": "t1", "name": "Egy" }, { "id": "t2", "name": "Kettő" }]);
    for (who, team) in [("anna", "t1"), ("bela", "t1"), ("cili", "t2"), ("dani", "t2")] {
        day.set("competitors", who, "team_id", json!(team));
    }
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN));
    day.read("r2", "1002", card(ZERO + 2 * MIN, true, &COURSE, 40 * MIN));
    day.read("r3", "1003", card(ZERO + 4 * MIN, true, &COURSE, 25 * MIN));
    let board = |n: Value| day.call("public_view", json!({ "stage": "stage_results", "use_teams": true, "team_results_count": n }));

    let two = board(json!(2));
    let teams = two["teams"].as_array().unwrap();
    assert_eq!(teams[0]["name"], "Egy", "{two}");
    assert_eq!(teams[0]["place"], 1);
    assert_eq!(teams[0]["time_seconds"], 70 * MIN, "30 + 40");
    assert_eq!(teams[1]["name"], "Kettő");
    assert!(teams[1]["place"].is_null(), "one of two finished: no place: {two}");
    assert_eq!(teams[1]["complete"], false);
    let counts: Vec<bool> = teams[1]["members"].as_array().unwrap().iter().map(|m| m["counts"].as_bool().unwrap()).collect();
    assert_eq!(counts, [true, false], "Cili's time counts, Dani has none");

    // One counting: Cili's 25 beats Anna's 30.
    let one = board(json!("1"));
    let teams = one["teams"].as_array().unwrap();
    assert_eq!((teams[0]["name"].as_str(), teams[0]["time_seconds"].as_i64()), (Some("Kettő"), Some(25 * MIN)));
    assert_eq!(teams[1]["diff_seconds"], 5 * MIN);
    let anna = teams[1]["members"].as_array().unwrap().iter().find(|m| m["competitor_id"] == "anna").unwrap();
    assert_eq!(anna["counts"], true);

    // Not run in teams: no table.
    let off = day.call("public_view", json!({ "stage": "stage_results" }));
    assert_eq!(off["teams"], json!([]));
}

/// **Two runs, the better counts**: on a round where somebody may run again, the run that does
/// not count is "OK, but there is a better result" on the log, with its own time and no place;
/// a run that was not fine says what it was.
#[test]
fn a_run_beaten_by_a_better_one_shows_its_own_time_and_no_place() {
    let mut day = Day::new();
    day.data["stages"][0]["several_runs"] = json!(true);
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN));
    day.read("r2", "1001", card(ZERO + 40 * MIN, true, &COURSE, 25 * MIN));
    day.read("r3", "1001", card(ZERO + 80 * MIN, true, &["31", "34"], 20 * MIN));
    let log = day.log();
    let row = |id: &str| log.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(row("r2")["result"], "OK", "the better run counts: {:?}", row("r2"));
    assert_eq!(row("r2")["result_seconds"], 25 * MIN);
    assert_eq!(row("r1")["result"], "SUPERSEDED", "{:?}", row("r1"));
    assert_eq!(row("r1")["result_seconds"], 30 * MIN, "its own time");
    assert!(row("r1")["place"].is_null(), "no place: {:?}", row("r1"));
    assert_eq!(row("r3")["result"], "MP", "not fine, so not OK: {:?}", row("r3"));
}

/// **The team on the read**, for the slip to print under the name; nothing where there is none.
#[test]
fn a_read_names_the_runners_team() {
    let mut day = Day::new();
    day.data["teams"] = json!([{ "id": "t1", "name": "Dornyay A" }]);
    day.set("competitors", "anna", "team_id", json!("t1"));
    day.read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN));
    day.read("r2", "1002", card(ZERO + 2 * MIN, true, &COURSE, 31 * MIN));
    let log = day.log();
    let row = |id: &str| log.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(row("r1")["team"], "Dornyay A");
    assert_eq!(row("r2")["team"], "", "Béla is in no team");
}

#[test]
fn a_round_whose_cards_are_not_tied_asks_whose_run_it_was() {
    let mut day = Day::new();
    day.push("stages", json!({ "id": "s2", "name": "Day 2", "date": "2026-11-22", "zero_time": "10:00",
                               "cards_tied": false }))
        .push("courses", json!({ "id": "k2", "stage_id": "s2", "category_ids": ["f21"], "controls": COURSE }))
        .read("r1", "1001", card(ZERO, true, &COURSE, 30 * MIN))
        .read("r2", "1001", card(ZERO, true, &COURSE, 31 * MIN));
    day.readouts[0]["stage_id"] = json!("s1");
    day.readouts[1]["stage_id"] = json!("s2");
    assert_eq!(day.result("anna")["status"], "OK", "day one knows her by her card");
    let results: Vec<String> = day.log().iter().map(|r| r["result"].as_str().unwrap_or_default().to_owned()).collect();
    assert!(results.contains(&"OK".to_owned()) && results.contains(&"UNCHOSEN".to_owned()), "{results:?}");
}

#[test]
fn the_list_of_what_is_next_follows_the_preparations() {
    let mut day = Day::new();
    let states = |day: &Day| -> Vec<(String, String)> {
        day.call("tasks", json!({ "today": "2026-11-01" }))
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["id"].as_str().unwrap().to_owned(), t["state"].as_str().unwrap().to_owned()))
            .collect()
    };
    let state = |day: &Day, id: &str| states(day).into_iter().find(|(i, _)| i == id).map(|(_, s)| s);
    assert_eq!(state(&day, "courses-s1").as_deref(), Some("done"));
    assert_eq!(state(&day, "start-list-s1").as_deref(), Some("done"));
    assert_eq!(state(&day, "maps-s1").as_deref(), Some("later"));

    day.set("courses", "k1", "maps_printed", json!(3));
    assert_eq!(state(&day, "maps-s1").as_deref(), Some("warn"), "three maps for four runners");

    day.push("categories", json!({ "id": "n21", "name": "N21" }))
        .push("competitors", json!({ "id": "edit", "name": "Edit", "category_id": "n21" }));
    assert_eq!(state(&day, "courses-s1").as_deref(), Some("warn"), "a class with a runner and no course");
    assert_eq!(state(&day, "start-list-s1").as_deref(), Some("warn"), "and no start time");

    let after = day.call("tasks", json!({ "today": "2026-11-22" }));
    assert!(!after.as_array().unwrap().iter().any(|t| t["id"].as_str().unwrap().ends_with("-s1")), "the round is run");
}

#[test]
fn a_forked_race_reads_each_card_against_the_map_its_runner_was_given() {
    let mut day = Day::new();
    day.set("courses", "k1", "controls", json!(["31", "32", "34"]))
        .set("courses", "k1", "notation", json!("31 [A: 32; B: 33] 34"))
        .read("r1", "1001", card(ZERO, true, &["31", "32", "34"], 30 * MIN))
        .read("r2", "1002", card(ZERO, true, &["31", "32", "34"], 31 * MIN))
        .read("r3", "1003", card(ZERO, true, &["31", "33", "34"], 32 * MIN));
    for (row, variation) in day.data["start_list"].as_array_mut().unwrap().iter_mut().zip(["A", "B", ""]) {
        row["variation"] = json!(variation);
    }
    assert_eq!(day.result("anna")["status"], "OK");
    let bela = day.result("bela");
    assert_eq!((bela["status"].clone(), bela["variation"].clone(), bela["ran_variation"].clone()), (json!("MP"), json!("B"), json!("A")));
    assert_eq!(splits(&bela).iter().filter(|l| l["missed"] == true).map(|l| l["control"].clone()).collect::<Vec<_>>(), [json!("33")]);
    let cili = day.result("cili");
    assert_eq!((cili["status"].clone(), cili["variation"].clone()), (json!("OK"), json!("B")), "nobody dealt her one: her card says");
    assert_eq!(day.log()[1]["ran_variation"], "A", "the desk is told");

    let board = |day: &Day| day.call("public_view", json!({ "stage": "stage_results", "stage_id": "s1", "splits": true }));
    let legs = |day: &Day| board(day)["rows"][0]["splits"].as_array().unwrap().len();
    assert_eq!(legs(&day), 0, "who ran what stays secret");
    day.set("stages", "s1", "variations_public", json!(true));
    assert!(legs(&day) > 0);
}

#[test]
fn free_order_controls_are_legs_in_the_order_they_were_taken() {
    let mut day = Day::new();
    day.set("courses", "k1", "controls", json!(["31", "32", "33", "34"]))
        .set("courses", "k1", "notation", json!("31 [32 33] 34"))
        .read("r1", "1001", card(ZERO, true, &["31", "33", "32", "34"], 30 * MIN));
    let anna = day.result("anna");
    assert_eq!(anna["status"], "OK");
    let order: Vec<Value> = splits(&anna).iter().filter(|l| l["order"].is_number()).map(|l| l["control"].clone()).collect();
    assert_eq!(order[..4], [json!("31"), json!("33"), json!("32"), json!("34")]);
}
