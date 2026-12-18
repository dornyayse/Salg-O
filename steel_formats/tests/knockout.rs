//! A knock-out sprint run through: 45 entered, three heats, quarter-finals, semi-finals, the final.

use serde_json::{Map, Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

struct Race {
    data: Map<String, Value>,
    config: Map<String, Value>,
    readouts: Vec<Value>,
}

const ROUNDS: [(&str, i64); 4] = [("q", 10), ("nd", 12), ("ed", 13), ("d", 14)];

impl Race {
    fn new(entered: usize, config: Value) -> Self {
        let people: Vec<Value> = (0..entered)
            .map(|i| json!({ "id": format!("p{i:02}"), "name": format!("Runner {i:02}"), "category_id": "f21", "si_card": (1000 + i).to_string(), "club": format!("C{}", i % 7) }))
            .collect();
        let stage = |id: &str, hour: i64, kind: &str| json!({ "id": id, "name": id, "date": "2027-05-01", "zero_time": format!("{hour}:00"), "kind": kind, "counts": kind != "qualification" });
        let data = json!({
            "stages": [stage("q", 10, "qualification"), stage("nd", 12, "knockout"), stage("ed", 13, "knockout"), stage("d", 14, "knockout")],
            "categories": [{ "id": "f21", "name": "F21", "position": 1 }],
            "courses": ROUNDS.iter().enumerate().map(|(i, (id, _))| json!({ "id": format!("k{id}"), "stage_id": id, "number": i + 1, "category_ids": ["f21"], "controls": ["31"] })).collect::<Vec<_>>(),
            "start_rows": [{ "id": "r", "stage_id": "q", "number": 1, "offset_minutes": 0, "interval_minutes": 1, "category_ids": ["f21"] }],
            "competitors": people, "start_list": [], "stage_results": []
        });
        let mut config = config.as_object().unwrap().clone();
        config.insert("overall".into(), json!("finals"));
        Self { data: data.as_object().unwrap().clone(), config, readouts: Vec::new() }
    }

    fn call(&self, function: &str, input: Value) -> Value {
        let event = EventRef { id: "e".into(), name: "KO".into(), slug: "ko".into(), schema: Some("individual".into()) };
        let data: Collections = self.data.iter().map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap())).collect();
        MULTIDAY.compute(function, &Request { event: &event, config: &self.config, input: &input, data: &data, readouts: &self.readouts }).unwrap_or_else(|e| panic!("{function}: {e}"))
    }

    fn apply(&mut self, function: &str, input: Value) -> Value {
        let plan = self.call(function, input);
        for (n, op) in plan["operations"].as_array().unwrap().iter().enumerate() {
            let docs = self.data[op["collection"].as_str().unwrap()].as_array_mut().unwrap();
            let id = op.get("id").filter(|i| !i.is_null()).cloned().unwrap_or_else(|| op["doc"]["id"].clone());
            match op["op"].as_str().unwrap() {
                "create" => {
                    let mut doc = op["doc"].clone();
                    if doc["id"].is_null() {
                        doc["id"] = json!(format!("{function}{}-{n}", docs.len()));
                    }
                    docs.push(doc);
                }
                "update" => *docs.iter_mut().find(|d| d["id"] == id).unwrap() = op["doc"].clone(),
                _ => docs.retain(|d| d["id"] != id),
            }
        }
        plan
    }

    /// Everybody on the stage's start list runs it, the lower number the faster; **read into the
    /// qualification**, as when nobody switched the finish.
    fn run(&mut self, stage: &str, hour: i64) {
        self.apply("generate_stage_start_list", json!({ "stage_id": stage }));
        for row in self.data["start_list"].as_array().unwrap().iter().filter(|r| r["stage_id"] == stage) {
            let n: i64 = row["competitor_id"].as_str().unwrap()[1..].parse().unwrap();
            let start = hour * 3600 + row["start_minute"].as_i64().unwrap() * 60;
            self.readouts.push(json!({ "id": format!("{stage}-{n}"), "stage_id": "q", "card_number": (1000 + n).to_string(), "read_at": format!("2027-05-01T{hour}:30:00Z"),
                "punches": [{ "control": "START", "timestamp": start }, { "control": "31", "timestamp": start + 30 }, { "control": "FINISH", "timestamp": start + 300 + n }] }));
        }
    }
}

#[test]
fn a_knock_out_runs_from_the_heats_to_the_result() {
    let mut race = Race::new(45, json!({}));
    let heats = race.apply("draw_heats", json!({ "stage_id": "q" }));
    assert_eq!(heats["plan"][0]["groups"].as_array().unwrap().len(), 3);
    race.run("q", 10);
    let sizes = |plan: &Value| plan["plan"][0]["groups"].as_array().unwrap().iter().map(|g| g["runners"].as_array().unwrap().len()).collect::<Vec<_>>();

    let quarters = race.apply("make_finals", json!({ "stage_id": "nd" }));
    assert_eq!(sizes(&quarters), [6; 6]);
    assert_eq!(quarters["plan"][0]["groups"][0]["name"], "F21-ND1");
    race.run("nd", 12);
    let minutes: std::collections::BTreeSet<i64> =
        race.data["start_list"].as_array().unwrap().iter().filter(|r| r["stage_id"] == "nd").map(|r| r["start_minute"].as_i64().unwrap()).collect();
    assert_eq!(minutes.into_iter().collect::<Vec<_>>(), [0, 10, 20, 30, 40, 50], "a mass start each, ten minutes apart");

    assert_eq!(sizes(&race.apply("make_finals", json!({ "stage_id": "ed" }))), [6; 3]);
    race.run("ed", 13);
    assert_eq!(sizes(&race.apply("make_finals", json!({ "stage_id": "d" }))), [6]);
    race.run("d", 14);

    let table = race.call("compute_overall", json!({}));
    let places: Vec<i64> = table.as_array().unwrap().iter().map(|r| r["place"].as_i64().unwrap()).collect();
    assert_eq!(places[..6], [1, 2, 3, 4, 5, 6]);
    assert_eq!(places[18..36], [19, 19, 19, 19, 19, 19, 25, 25, 25, 25, 25, 25, 31, 31, 31, 31, 31, 31]);
    assert_eq!(places[36..40], [37, 37, 37, 40]);
    assert_eq!(table[0]["competitor_id"], "p00", "the fastest all day");
    let tasks = race.call("tasks", json!({ "today": "2027-05-01" }));
    assert!(tasks.as_array().unwrap().iter().all(|t| !t["id"].as_str().unwrap().starts_with("finals") || t["state"] == "done"), "{tasks:#}");
}

#[test]
fn a_small_field_goes_straight_to_the_semi_finals_and_abc_finals_take_everybody() {
    let mut race = Race::new(20, json!({ "ko_finals": "abc" }));
    race.apply("draw_heats", json!({ "stage_id": "q" }));
    race.run("q", 10);
    let quarters = race.apply("make_finals", json!({ "stage_id": "nd" }));
    assert_eq!(quarters["plan"], json!([]), "no quarter-finals of twenty");
    let semis = race.apply("make_finals", json!({ "stage_id": "ed" }));
    assert_eq!(semis["plan"][0]["groups"].as_array().unwrap().len(), 3);
    race.run("ed", 13);
    let finals = race.apply("make_finals", json!({ "stage_id": "d" }));
    let names: Vec<(&str, usize)> =
        finals["plan"][0]["groups"].as_array().unwrap().iter().map(|g| (g["name"].as_str().unwrap(), g["runners"].as_array().unwrap().len())).collect();
    assert_eq!(names, [("F21-A", 6), ("F21-B", 6), ("F21-C", 6)]);
    race.run("d", 14);
    let table = race.call("compute_overall", json!({}));
    let last_in_a = table.as_array().unwrap().iter().find(|r| r["place"] == 7).unwrap();
    assert_eq!(last_in_a["final"], "F21-B", "the winner of the B final is seventh");
}

#[test]
fn chosen_quarter_finals_wait_for_the_runners() {
    let mut race = Race::new(45, json!({ "ko_allocation": "choice" }));
    race.apply("draw_heats", json!({ "stage_id": "q" }));
    race.run("q", 10);
    let plan = race.call("make_finals", json!({ "stage_id": "nd" }));
    let waiting = plan["plan"][0]["choosing"].as_array().unwrap();
    assert_eq!(waiting.len(), 36);
    assert_eq!((&waiting[0]["place"], &waiting[0]["heat"]), (&json!(3), &json!(3)), "the seventh first: third of heat 3");
    let first = waiting[0]["id"].as_str().unwrap().to_owned();
    let plan = race.call("make_finals", json!({ "stage_id": "nd", "moves": { first.clone(): "4" } }));
    assert_eq!(plan["plan"][0]["groups"][3]["runners"][0]["id"], first);
    assert_eq!(plan["plan"][0]["choosing"].as_array().unwrap().len(), 35);
}

/// A runner who did not finish their semi-final: level with the sixth of the other heats until the
/// rules of 2027, after all of them since (24.15).
#[test]
fn without_a_place_in_the_heat_is_after_those_who_have_one_since_2027() {
    let place = |rules: &str| {
        let mut race = Race::new(45, json!({ "rules": rules }));
        race.apply("draw_heats", json!({ "stage_id": "q" }));
        race.run("q", 10);
        race.apply("make_finals", json!({ "stage_id": "nd" }));
        race.run("nd", 12);
        race.apply("make_finals", json!({ "stage_id": "ed" }));
        race.run("ed", 13);
        let sixths = |race: &Race| -> Vec<String> {
            race.call("compute_overall", json!({})).as_array().unwrap()[15..18].iter().map(|r| r["competitor_id"].as_str().unwrap().to_owned()).collect()
        };
        // The best of the three sixths of the semi-finals loses the control.
        let best = sixths(&race)[0].clone();
        let n: i64 = best[1..].parse().unwrap();
        let read = race.readouts.iter_mut().find(|r| r["id"] == format!("ed-{n}")).unwrap();
        read["punches"].as_array_mut().unwrap().retain(|p| p["control"] != "31");
        let table = race.call("compute_overall", json!({}));
        table.as_array().unwrap().iter().find(|r| r["competitor_id"] == best.as_str()).unwrap()["place"].as_i64().unwrap()
    };
    assert_eq!((place("iof_2026"), place("iof_2027")), (16, 18));
}

/// The referee takes a quarter-final's winner out: the next one goes on, and nothing that has been
/// run is dealt again.
#[test]
fn a_disqualification_is_of_one_heat() {
    let mut race = Race::new(45, json!({ "rules": "iof_2027" }));
    race.data.insert("stage_decisions".into(), json!([]));
    race.apply("draw_heats", json!({ "stage_id": "q" }));
    race.run("q", 10);
    race.apply("make_finals", json!({ "stage_id": "nd" }));
    race.run("nd", 12);
    let on = |race: &Race, stage: &str| -> Vec<String> {
        race.call("make_finals", json!({ "stage_id": stage }))["plan"][0]["groups"].as_array().unwrap().iter()
            .flat_map(|g| g["runners"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_owned())).collect()
    };
    let quarters = on(&race, "nd");
    assert!(on(&race, "ed").contains(&"p00".to_owned()));
    race.data["stage_decisions"] = json!([{ "id": "nd-p00", "stage_id": "nd", "competitor_id": "p00", "status": "DSQ" }]);

    let semis = on(&race, "ed");
    assert!(semis.len() == 18 && !semis.contains(&"p00".to_owned()), "eighteen still, the fourth of that heat among them");
    assert_eq!(on(&race, "nd"), quarters, "the qualification stands");
    let tasks = race.call("tasks", json!({ "today": "2027-05-01" }));
    assert_ne!(tasks.as_array().unwrap().iter().find(|t| t["id"] == "finals-nd").unwrap()["state"], "warn");
    let place = |race: &Race| {
        let table = race.call("compute_overall", json!({}));
        let row = table.as_array().unwrap().iter().find(|r| r["competitor_id"] == "p00").unwrap().clone();
        (row["status"].as_str().unwrap().to_owned(), row["place"].as_i64())
    };
    assert_eq!(place(&race), ("OK".into(), Some(36)), "last of those who ran the quarter-finals");

    // A jumped start: five minutes, on this heat alone.
    race.data["stage_decisions"] = json!([{ "id": "nd-p00", "stage_id": "nd", "competitor_id": "p00", "adjust_seconds": 300 }]);
    assert!(!on(&race, "ed").contains(&"p00".to_owned()));
    assert_eq!(on(&race, "nd"), quarters);

    // Out of the whole race: no place, and the quarter-finals stay as they were run.
    race.data["stage_decisions"] = json!([]);
    race.data["competitors"].as_array_mut().unwrap().iter_mut().find(|c| c["id"] == "p00").unwrap()["status"] = json!("DSQ");
    assert_eq!(place(&race), ("DSQ".into(), None));
    let plan = race.call("make_finals", json!({ "stage_id": "nd" }));
    assert_eq!((&plan["plan"][0]["run"], &plan["operations"]), (&json!(true), &json!([])));
    assert!(!race.call("make_finals", json!({ "stage_id": "nd", "again": true }))["operations"].as_array().unwrap().is_empty(), "unless it is asked for");
    let tasks = race.call("tasks", json!({ "today": "2027-05-01" }));
    assert_ne!(tasks.as_array().unwrap().iter().find(|t| t["id"] == "finals-nd").unwrap()["state"], "warn");
}
