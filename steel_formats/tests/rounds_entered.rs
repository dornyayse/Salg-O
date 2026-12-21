//! A two-day series where not everybody runs both days.
//!
//! The shape: day one and day two, the overall the two added together, and entries for day
//! one only, day two only, or both (`stage_ids` on the entry, empty for every round). Driven
//! through the format the way the server calls it — the draw, the cards, the finish's log, who
//! is still out, the standings and the public start list — with the cases a real weekend
//! produces:
//!
//! - one SI stick lent across the days, a child on each;
//! - a card read before anybody chose the day, from somebody in for day two alone;
//! - somebody in for day one only who ran day two anyway;
//! - spare maps made for one day, and one made before spare maps knew their day;
//! - a withdrawal recorded on the entry, for somebody who only ever ran day one.

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

const DAY_ONE: i64 = 10 * 3600;
const DAY_TWO: i64 = 10 * 3600;

struct Event {
    data: Collections,
    readouts: Vec<Value>,
}

fn config() -> serde_json::Map<String, Value> {
    json!({ "zero_time": "10:00", "punch_start": true, "utc_offset": "+02:00" }).as_object().unwrap().clone()
}

impl Event {
    fn request<'a>(&'a self, input: &'a Value, config: &'a serde_json::Map<String, Value>) -> Request<'a> {
        static REF: std::sync::LazyLock<EventRef> = std::sync::LazyLock::new(|| EventRef {
            id: "e".into(),
            name: "Weekend".into(),
            slug: "weekend".into(),
            schema: None,
        });
        Request { event: &REF, config, input, data: &self.data, readouts: &self.readouts }
    }

    fn call(&self, function: &str, input: Value) -> Value {
        let config = config();
        MULTIDAY.compute(function, &self.request(&input, &config)).unwrap_or_else(|e| panic!("{function}: {e}"))
    }

    fn rows(&self, function: &str, input: Value) -> Vec<Value> {
        let produced = self.call(function, input);
        if let Some(operations) = produced.get("operations").and_then(Value::as_array) {
            return operations.iter().filter(|op| op["op"] == "create").map(|op| op["doc"].clone()).collect();
        }
        produced.as_array().cloned().expect("an array")
    }

    fn log(&self) -> Vec<Value> {
        let config = config();
        let input = Value::Null;
        let mut rows = self.readouts.clone();
        MULTIDAY.annotate_readouts(&self.request(&input, &config), &mut rows).expect("annotate");
        rows
    }
}

fn field(doc: &Value, name: &str) -> String {
    doc.get(name).map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())).unwrap_or_default()
}

fn clean(start: i64, controls: &[&str], elapsed: i64) -> Vec<Value> {
    let mut punches = vec![json!({ "control": "START", "timestamp": start })];
    for (leg, control) in controls.iter().enumerate() {
        punches.push(json!({ "control": control, "timestamp": start + (leg as i64 + 1) * 90 }));
    }
    punches.push(json!({ "control": "FINISH", "timestamp": start + elapsed }));
    punches
}

fn read(id: &str, card: &str, stage: &str, punches: Vec<Value>) -> Value {
    json!({ "id": id, "card_number": card, "stage_id": stage, "punches": punches })
}

fn ids(rows: &[Value], key: &str) -> Vec<String> {
    let mut out: Vec<String> = rows.iter().map(|r| field(r, key)).collect();
    out.sort();
    out
}

fn set_up() -> Event {
    let mut data = Collections::new();
    data.insert(
        "stages",
        vec![
            json!({ "id": "d1", "name": "Day 1", "date": "2026-12-19", "zero_time": "10:00" }),
            json!({ "id": "d2", "name": "Day 2", "date": "2026-12-20", "zero_time": "10:00" }),
        ],
    );
    data.insert("categories", vec![json!({ "id": "c1", "name": "F21" })]);
    data.insert(
        "courses",
        vec![
            json!({ "id": "k1", "stage_id": "d1", "name": "A", "controls": ["61", "62"], "category_ids": ["c1"] }),
            json!({ "id": "k2", "stage_id": "d2", "name": "B", "controls": ["71", "72"], "category_ids": ["c1"] }),
        ],
    );
    data.insert(
        "competitors",
        vec![
            // Both days, written the way every entry before the field was: nothing said.
            json!({ "id": "anna", "name": "Anna", "category_id": "c1", "si_card": "1001" }),
            // Both days, said in so many words.
            json!({ "id": "bea", "name": "Bea", "category_id": "c1", "si_card": "1002", "stage_ids": ["d1", "d2"] }),
            // One stick, two children: Csaba runs Saturday, Dóra Sunday.
            json!({ "id": "csaba", "name": "Csaba", "category_id": "c1", "si_card": "2000", "stage_ids": ["d1"] }),
            json!({ "id": "dora", "name": "Dóra", "category_id": "c1", "si_card": "2000", "stage_ids": ["d2"] }),
            // Day two only; her card is read before the finish has chosen the day.
            json!({ "id": "eva", "name": "Éva", "category_id": "c1", "si_card": "1005", "stage_ids": ["d2"] }),
            // Day one only — and then runs day two anyway.
            json!({ "id": "feri", "name": "Feri", "category_id": "c1", "si_card": "1006", "stage_ids": ["d1"] }),
            // Day one only, withdrawn on the entry.
            json!({ "id": "gabi", "name": "Gabi", "category_id": "c1", "si_card": "1007", "stage_ids": ["d1"], "status": "DNS" }),
            // A spare map from before spare maps knew their day: its id says day one.
            json!({ "id": "spare-d1-c1-9", "category_id": "c1", "vacant": true }),
        ],
    );
    Event { data, readouts: Vec::new() }
}

#[test]
fn a_weekend_where_not_everybody_runs_both_days() {
    let mut event = set_up();

    // ---- the draw: each day draws the people running it ------------------------------
    let mut start_list = Vec::new();
    let mut spares = Vec::new();
    for day in ["d1", "d2"] {
        let produced = event.call(
            "generate_stage_start_list",
            json!({ "stage_id": day, "method": "drawn", "interval_minutes": 2, "seed": 7, "spare": 1 }),
        );
        let made: Vec<Value> = produced["operations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| op["op"] == "create")
            .map(|op| op["doc"].clone())
            .collect();
        let (rows, new_spares): (Vec<Value>, Vec<Value>) =
            made.into_iter().partition(|doc| doc.get("stage_id").is_some_and(|s| s == day));
        // Each day's spare place is that day's, and says so.
        assert_eq!(new_spares.len(), 1, "{day}: one spare map asked for");
        assert_eq!(new_spares[0]["stage_ids"], json!([day]), "a spare map is its own day's");
        spares.extend(new_spares);
        start_list.extend(rows);
    }
    let drawn = |day: &str| -> Vec<String> {
        let mut out: Vec<String> = start_list
            .iter()
            .filter(|r| field(r, "stage_id") == day)
            .map(|r| field(r, "competitor_id"))
            .collect();
        out.sort();
        out
    };
    assert_eq!(
        drawn("d1"),
        ["anna", "bea", "csaba", "feri", "gabi", "spare-d1-c1-0", "spare-d1-c1-9"],
        "day one: both-days entries, day-one entries, day one's spare maps — the old one too"
    );
    assert_eq!(
        drawn("d2"),
        ["anna", "bea", "dora", "eva", "spare-d2-c1-0"],
        "day two: nobody in for day one alone, and none of day one's spare maps"
    );
    let mut people = event.data.get("competitors").to_vec();
    people.extend(spares);
    event.data.insert("competitors", people);
    event.data.insert("start_list", start_list.clone());
    let minute = |day: &str, who: &str| -> i64 {
        start_list
            .iter()
            .find(|r| field(r, "stage_id") == day && field(r, "competitor_id") == who)
            .and_then(|r| r["start_minute"].as_i64())
            .unwrap_or_else(|| panic!("{who} drawn on {day}"))
    };

    // ---- the public start list says the same -----------------------------------------
    let sheet = event.call("public_view", json!({ "stage": "start_list", "stage_id": "d2" }));
    let named: Vec<String> = sheet["rows"].as_array().unwrap().iter().map(|r| field(r, "name")).filter(|n| !n.is_empty()).collect();
    for absent in ["Csaba", "Feri", "Gabi"] {
        assert!(!named.contains(&absent.to_owned()), "{absent} is not on day two's start list: {named:?}");
    }
    for present in ["Anna", "Bea", "Dóra", "Éva"] {
        assert!(named.contains(&present.to_owned()), "{present} is on day two's start list: {named:?}");
    }

    // ---- day one -------------------------------------------------------------------
    let a = ["61", "62"];
    event.readouts = vec![
        read("r-anna1", "1001", "d1", clean(DAY_ONE + minute("d1", "anna") * 60, &a, 600)),
        read("r-bea1", "1002", "d1", clean(DAY_ONE + minute("d1", "bea") * 60, &a, 640)),
        read("r-csaba1", "2000", "d1", clean(DAY_ONE + minute("d1", "csaba") * 60, &a, 900)),
        read("r-feri1", "1006", "d1", clean(DAY_ONE + minute("d1", "feri") * 60, &a, 700)),
    ];
    let day_one = event.rows("compute_stage", json!({ "stage_id": "d1" }));
    let who_one = ids(&day_one, "competitor_id");
    assert!(!who_one.contains(&"dora".to_owned()) && !who_one.contains(&"eva".to_owned()), "day-two entries have no day-one row: {who_one:?}");
    let csaba = day_one.iter().find(|r| field(r, "competitor_id") == "csaba").unwrap();
    assert_eq!(csaba["elapsed_seconds"], json!(900), "the lent stick's Saturday run is Csaba's");
    let gabi = day_one.iter().find(|r| field(r, "competitor_id") == "gabi").unwrap();
    assert_eq!(field(gabi, "status"), "DNS", "a withdrawal holds in the round she was entered for");

    // ---- day two -------------------------------------------------------------------
    let b = ["71", "72"];
    event.readouts.extend([
        read("r-anna2", "1001", "d2", clean(DAY_TWO + 86_400 + minute("d2", "anna") * 60, &b, 610)),
        read("r-bea2", "1002", "d2", clean(DAY_TWO + 86_400 + minute("d2", "bea") * 60, &b, 590)),
        // The same stick on Sunday: Dóra's run, not Csaba's second.
        read("r-dora2", "2000", "d2", clean(DAY_TWO + 86_400 + minute("d2", "dora") * 60, &b, 800)),
        // Read before anybody chose the day: Éva's only run is day two's, the only day she runs.
        read("r-eva2", "1005", "", clean(DAY_TWO + 86_400 + minute("d2", "eva") * 60, &b, 720)),
        // Feri, in for Saturday alone, ran on Sunday after all.
        read("r-feri2", "1006", "d2", clean(DAY_TWO + 86_400 + 30 * 60, &b, 650)),
    ]);
    let day_two = event.rows("compute_stage", json!({ "stage_id": "d2" }));
    let who_two = ids(&day_two, "competitor_id");
    for absent in ["csaba", "feri", "gabi"] {
        assert!(!who_two.contains(&absent.to_owned()), "{absent} has no day-two row: {who_two:?}");
    }
    let seconds = |rows: &[Value], who: &str| rows.iter().find(|r| field(r, "competitor_id") == who).and_then(|r| r["elapsed_seconds"].as_i64());
    assert_eq!(seconds(&day_two, "dora"), Some(800), "the lent stick's Sunday run is Dóra's");
    assert_eq!(seconds(&day_two, "eva"), Some(720), "an unstamped read counts along the days she runs");
    assert_eq!(seconds(&day_one, "csaba"), Some(900));

    // ---- nobody is still out who is not supposed to be out -----------------------------
    assert!(event.rows("still_out", json!({ "stage_id": "d2" })).is_empty(), "everybody running day two is in");
    assert!(event.rows("still_out", json!({ "stage_id": "d1" })).is_empty(), "everybody running day one is in");

    // ---- the finish's log ---------------------------------------------------------------
    let log = event.log();
    let line = |id: &str| log.iter().find(|r| field(r, "id") == id).unwrap().clone();
    assert_eq!(field(&line("r-dora2"), "competitor_id"), "dora", "the lent stick on Sunday is Dóra");
    assert_eq!(field(&line("r-csaba1"), "competitor_id"), "csaba", "and on Saturday Csaba");
    assert_eq!(field(&line("r-eva2"), "stage_id"), "d2", "the unstamped read is filed under her day");
    assert_eq!(field(&line("r-eva2"), "result"), "OK");
    let feri = line("r-feri2");
    assert_eq!(field(&feri, "competitor_id"), "feri");
    assert_eq!(field(&feri, "result"), "NOT_ENTERED", "a read from somebody not running that day says so");

    // ---- the standings ------------------------------------------------------------------
    let overall = event.rows("compute_overall", json!({}));
    let status = |who: &str| overall.iter().find(|r| field(r, "competitor_id") == who).map(|r| field(r, "status")).unwrap_or_default();
    assert_eq!(status("anna"), "OK");
    assert_eq!(status("bea"), "OK");
    let anna = overall.iter().find(|r| field(r, "competitor_id") == "anna").unwrap();
    assert_eq!(anna["total_seconds"], json!(1210), "the two days added");
    for one_day in ["csaba", "dora", "eva", "feri"] {
        assert_eq!(status(one_day), "NOT_TAKING_PART", "{one_day}: one day of two is a deliberate gap, not a missing card");
    }

    // ---- Feri is entered for Sunday after all --------------------------------------------
    let mut people = event.data.get("competitors").to_vec();
    for p in &mut people {
        if field(p, "id") == "feri" {
            p["stage_ids"] = json!(["d1", "d2"]);
        }
    }
    event.data.insert("competitors", people);
    let day_two = event.rows("compute_stage", json!({ "stage_id": "d2" }));
    assert_eq!(seconds(&day_two, "feri"), Some(650), "entered, his Sunday read counts");
    let overall = event.rows("compute_overall", json!({}));
    let feri = overall.iter().find(|r| field(r, "competitor_id") == "feri").unwrap();
    assert_eq!(field(feri, "status"), "OK");
    assert_eq!(feri["total_seconds"], json!(1350));
}

/// Changing nothing for an event that never said who runs what: every entry runs every round.
#[test]
fn an_entry_saying_nothing_runs_every_round() {
    let event = set_up();
    let mut plain = event.data.get("competitors").to_vec();
    plain.retain(|c| field(c, "id") == "anna");
    let mut only = Event { data: Collections::new(), readouts: Vec::new() };
    for name in ["stages", "categories", "courses"] {
        only.data.insert(name, event.data.get(name).to_vec());
    }
    only.data.insert("competitors", plain);
    for day in ["d1", "d2"] {
        let rows = only.rows("generate_stage_start_list", json!({ "stage_id": day }));
        assert_eq!(ids(&rows, "competitor_id"), ["anna"], "{day}");
    }
}

/// An IOF entry list's `RaceNumber`: an entry naming race 2 alone runs round 2 alone, one
/// naming both runs both (stored as every round), one naming none runs every round — and a
/// later export that moves somebody to one day changes their rounds. After a draw a newcomer
/// fills a spare place, and **only one of a round they run**: day one's spare minute is no use
/// to somebody in for Sunday alone.
#[test]
fn an_entry_list_says_which_races_somebody_runs() {
    let mut event = set_up();
    let mut people = event.data.get("competitors").to_vec();
    people.push(json!({ "id": "spare-d2-c1-0", "category_id": "c1", "vacant": true, "stage_ids": ["d2"] }));
    people.push(json!({ "id": "spare-d2-c1-1", "category_id": "c1", "vacant": true, "stage_ids": ["d2"] }));
    event.data.insert("competitors", people);
    let entry = |family: &str, card: &str, races: &[u32]| {
        let numbers: String = races.iter().map(|n| format!("<RaceNumber>{n}</RaceNumber>")).collect();
        format!(
            "<PersonEntry><Person><Name><Family>{family}</Family><Given>X</Given></Name></Person>\
             <Class><Name>F21</Name></Class><ControlCard>{card}</ControlCard>{numbers}</PersonEntry>"
        )
    };
    let xml = format!(
        "<EntryList xmlns=\"http://www.orienteering.org/datastandard/3.0\">{}{}{}{}</EntryList>",
        entry("Second", "5001", &[2]),
        entry("Both", "5002", &[1, 2]),
        entry("Unsaid", "5003", &[]),
        // Bea, held already for both days, is now in for Sunday alone.
        entry("Bea", "1002", &[2]),
    );
    let plan = event.call("import_entries", json!({ "xml": xml }));
    let changed = plan["update"].as_array().unwrap();
    let filled = |family: &str| -> (String, Value) {
        let u = changed.iter().find(|u| field(&u["changes"], "last_name") == family).unwrap_or_else(|| panic!("{family} placed: {changed:?}"));
        (field(u, "id"), u["changes"]["stage_ids"].clone())
    };
    let (place, rounds) = filled("Second");
    assert!(place.starts_with("spare-d2-"), "a Sunday runner takes a Sunday place, not {place}");
    assert_eq!(rounds, json!(["d2"]));
    assert_eq!(filled("Both").1, json!([]), "every race named is every round");
    assert_eq!(filled("Unsaid").1, json!([]), "a file that does not say is every race, as the standard reads it");
    let bea = changed.iter().find(|u| field(u, "id") == "bea").expect("Bea updated");
    assert_eq!(bea["changes"]["stage_ids"], json!(["d2"]));
}

/// **Out of competition in one round** ("versenyen kívül"): timed, not placed, listed straight
/// after the placed runners; a mispunch stays a mispunch; the total is out of competition too
/// — shown, not placed.
#[test]
fn out_of_competition_in_one_round() {
    let mut event = set_up();
    let mut people = event.data.get("competitors").to_vec();
    people.retain(|c| ["anna", "bea"].contains(&field(c, "id").as_str()));
    people.push(json!({ "id": "cili", "name": "Cili", "category_id": "c1", "si_card": "1003" }));
    for p in &mut people {
        if ["anna", "bea"].contains(&field(p, "id").as_str()) {
            p["ooc_stage_ids"] = json!(["d2"]);
        }
    }
    event.data.insert("competitors", people);
    let (a, b) = (["61", "62"], ["71", "72"]);
    event.readouts = vec![
        read("a1", "1001", "d1", clean(DAY_ONE, &a, 600)),
        read("b1", "1002", "d1", clean(DAY_ONE + 60, &a, 700)),
        read("c1", "1003", "d1", clean(DAY_ONE + 120, &a, 800)),
        // Anna is fastest on Sunday, out of competition.
        read("a2", "1001", "d2", clean(DAY_TWO, &b, 500)),
        // Bea is out of competition on Sunday and misses 71: a mispunch is a mispunch.
        read("b2", "1002", "d2", clean(DAY_TWO + 60, &["72"], 550)),
        read("c2", "1003", "d2", clean(DAY_TWO + 120, &b, 900)),
    ];
    let day_two = event.rows("compute_stage", json!({ "stage_id": "d2" }));
    let order: Vec<(String, String, Value)> =
        day_two.iter().map(|r| (field(r, "competitor_id"), field(r, "status"), r["place"].clone())).collect();
    assert_eq!(
        order,
        vec![
            ("cili".to_owned(), "OK".to_owned(), json!(1)),
            ("anna".to_owned(), "OOC".to_owned(), Value::Null),
            ("bea".to_owned(), "MP".to_owned(), Value::Null),
        ],
        "the placed, then out of competition, then the rest"
    );
    let anna = &day_two[1];
    assert_eq!(anna["elapsed_seconds"], json!(500), "the time is kept");

    let day_one = event.rows("compute_stage", json!({ "stage_id": "d1" }));
    assert_eq!(day_one.iter().find(|r| field(r, "competitor_id") == "anna").unwrap()["place"], json!(1), "in competition on day one");

    let overall = event.rows("compute_overall", json!({}));
    let row = |who: &str| overall.iter().find(|r| field(r, "competitor_id") == who).unwrap().clone();
    assert_eq!(field(&row("anna"), "status"), "OOC");
    assert_eq!(row("anna")["total_seconds"], json!(1100));
    assert_eq!(row("anna")["place"], Value::Null);
    assert_eq!(row("cili")["place"], json!(1), "the only one placed overall");
    assert_eq!(field(&row("bea"), "status"), "INCOMPLETE");
}

/// **A list for one race alone** — Sunday's entries, exported on their own — speaks for Sunday
/// and not Saturday: somebody held for both days stays in both, and somebody held for Saturday
/// alone is added to Sunday.
#[test]
fn a_list_for_one_race_changes_only_that_race() {
    let event = set_up();
    let entry = |family: &str, card: &str| {
        format!(
            "<PersonEntry><Person><Name><Family>{family}</Family><Given>X</Given></Name></Person>\
             <Class><Name>F21</Name></Class><ControlCard>{card}</ControlCard><RaceNumber>2</RaceNumber></PersonEntry>"
        )
    };
    // Anna: held for both days. Feri: Saturday alone, now on Sunday's list.
    let xml = format!(
        "<EntryList xmlns=\"http://www.orienteering.org/datastandard/3.0\">{}{}</EntryList>",
        entry("Anna", "1001"),
        entry("Feri", "1006"),
    );
    let plan = event.call("import_entries", json!({ "xml": xml }));
    let changed = plan["update"].as_array().unwrap();
    let rounds = |id: &str| changed.iter().find(|u| field(u, "id") == id).map(|u| u["changes"]["stage_ids"].clone());
    assert_eq!(rounds("anna").unwrap_or(Value::Null), Value::Null, "Anna keeps both days: {changed:?}");
    assert_eq!(rounds("feri"), Some(json!([])), "Feri runs both days now");
}

/// **A class change on the second day** keeps the first day where it was run: the round's class
/// is recorded on the entry (`round_classes`) when it moves. Two day results, each in its own
/// class, and no overall: each class's standings show the day run in it and no total.
#[test]
fn a_class_change_keeps_the_day_already_run() {
    let mut event = set_up();
    let mut classes = event.data.get("categories").to_vec();
    classes.push(json!({ "id": "c2", "name": "F35" }));
    event.data.insert("categories", classes);
    let mut courses = event.data.get("courses").to_vec();
    for c in &mut courses {
        c["category_ids"] = json!(["c1", "c2"]);
    }
    event.data.insert("courses", courses);
    let mut people: Vec<Value> = event.data.get("competitors").iter().filter(|c| ["anna", "bea"].contains(&field(c, "id").as_str())).cloned().collect();
    // Anna moved to F35 on Sunday morning, her Saturday recorded as F21.
    people[0]["category_id"] = json!("c2");
    people[0]["round_classes"] = json!({ "d1": "c1" });
    event.data.insert("competitors", people);
    event.readouts = vec![
        read("a1", "1001", "d1", clean(DAY_ONE, &["61", "62"], 600)),
        read("b1", "1002", "d1", clean(DAY_ONE + 60, &["61", "62"], 700)),
        read("a2", "1001", "d2", clean(DAY_TWO, &["71", "72"], 650)),
    ];
    let day_one = event.rows("compute_stage", json!({ "stage_id": "d1" }));
    let anna = day_one.iter().find(|r| field(r, "competitor_id") == "anna").unwrap();
    assert_eq!(field(anna, "category_id"), "c1", "Saturday was run in F21");
    assert_eq!(anna["place"], json!(1), "and won there, against Bea");
    let day_two = event.rows("compute_stage", json!({ "stage_id": "d2" }));
    assert_eq!(field(day_two.iter().find(|r| field(r, "competitor_id") == "anna").unwrap(), "category_id"), "c2");
    // In the standings: listed in each class she ran in, with that class's day alone, no
    // total, the reason said, and the other day naming the class it was run in.
    let board = event.call("public_view", json!({ "stage": "overall" }));
    let hers: Vec<&Value> = board["rows"].as_array().unwrap().iter().filter(|r| field(r, "competitor_id") == "anna").collect();
    let days = |class: &str| -> Vec<Value> {
        let row = hers.iter().find(|r| field(r, "class_id") == class).unwrap_or_else(|| panic!("listed in {class}: {hers:?}"));
        assert_eq!(row["time_seconds"], Value::Null, "no total");
        assert_eq!(field(row, "status"), "CLASS_CHANGED", "the reason there is no total");
        row["splits"].as_array().unwrap().iter().map(|d| d["split_seconds"].clone()).collect()
    };
    let elsewhere = |class: &str| -> Vec<String> {
        let row = hers.iter().find(|r| field(r, "class_id") == class).unwrap();
        row["splits"].as_array().unwrap().iter().map(|d| field(d, "class_name")).collect()
    };
    let name = |id: &str| field(event.data.get("categories").iter().find(|c| field(c, "id") == id).unwrap(), "name");
    assert_eq!(elsewhere("c1"), vec![String::new(), name("c2")], "F21's row says Sunday was F35");
    assert_eq!(elsewhere("c2"), vec![name("c1"), String::new()], "F35's row says Saturday was F21");
    assert_eq!(days("c1"), vec![json!(600), Value::Null], "F21: Saturday alone");
    assert_eq!(days("c2"), vec![Value::Null, json!(650)], "F35: Sunday alone");
}

/// **Somebody who ran another class's course without telling anybody**: a mispunch on their
/// own, a clean run of the other — said on the read, with the class to count the round in,
/// and nothing changed until the desk does it.
#[test]
fn a_run_that_fits_another_classs_course_says_so() {
    let mut event = set_up();
    let mut classes = event.data.get("categories").to_vec();
    classes.push(json!({ "id": "c2", "name": "F35" }));
    event.data.insert("categories", classes);
    let mut courses = event.data.get("courses").to_vec();
    courses.push(json!({ "id": "k3", "stage_id": "d2", "name": "C", "controls": ["81", "82", "83"], "category_ids": ["c2"] }));
    event.data.insert("courses", courses);
    event.readouts = vec![
        // Anna, F21, runs F35's course on day two; Bea runs her own.
        read("a2", "1001", "d2", clean(DAY_TWO, &["81", "82", "83"], 900)),
        read("b2", "1002", "d2", clean(DAY_TWO + 60, &["71", "72"], 700)),
        // Éva misses a control of her own course: a mispunch, and no other course's run.
        read("e2", "1005", "d2", clean(DAY_TWO + 120, &["71"], 500)),
    ];
    let log = event.log();
    let of = |id: &str| log.iter().find(|r| field(r, "id") == id).unwrap().clone();
    assert_eq!(field(&of("a2"), "result"), "MP", "on her own course it is a mispunch");
    assert_eq!(field(&of("a2"), "likely_class"), "c2");
    assert_eq!(field(&of("a2"), "likely_class_name"), "F35");
    assert_eq!(field(&of("b2"), "likely_class"), "", "a clean run of her own course says nothing");
    assert_eq!(field(&of("e2"), "likely_class"), "", "nor does an ordinary mispunch");

    // The desk counts the round in F35: clean there, placed, and nothing more is said.
    let mut people = event.data.get("competitors").to_vec();
    people.iter_mut().find(|c| field(c, "id") == "anna").unwrap()["round_classes"] = json!({ "d2": "c2" });
    event.data.insert("competitors", people);
    let log = event.log();
    let hers = log.iter().find(|r| field(r, "id") == "a2").unwrap();
    assert_eq!(field(hers, "result"), "OK");
    assert_eq!(field(hers, "likely_class"), "");
    let day_two = event.rows("compute_stage", json!({ "stage_id": "d2" }));
    let anna = day_two.iter().find(|r| field(r, "competitor_id") == "anna").unwrap();
    assert_eq!(field(anna, "category_id"), "c2");
    assert_eq!(anna["place"], json!(1));
}

/// **A round somebody runs alone cannot be removed** until their rounds are changed; removing a
/// round others also run takes its id out of their lists and its spare places with it.
#[test]
fn removing_a_round_says_who_runs_it_alone() {
    let event = set_up();
    let day_two = json!({ "id": "d2", "name": "Day 2" });
    let refused = MULTIDAY.check_delete("stages", &day_two, &event.data).unwrap_err();
    assert!(refused.contains("Dóra") && refused.contains("Éva"), "{refused}");
    let mut people: Vec<Value> = event.data.get("competitors").to_vec();
    people.retain(|c| field(c, "stage_ids") != "[\"d2\"]");
    people.push(json!({ "id": "spare-d2-c1-0", "category_id": "c1", "vacant": true, "stage_ids": ["d2"] }));
    let mut data = Collections::new();
    data.insert("competitors", people);
    assert!(MULTIDAY.check_delete("stages", &day_two, &data).is_ok());
    let knock = MULTIDAY.delete_knock_on("stages", &day_two, &data);
    let text = format!("{knock:?}");
    assert!(text.contains("spare-d2-c1-0"), "day two's spare place goes: {text}");
    assert!(text.contains("\"bea\""), "Bea's rounds lose day two: {text}");
}

/// **Two rounds on one day, a morning card read in the afternoon**: filed under the afternoon,
/// the log says which round its start puts it in, so the desk can move it.
#[test]
fn a_morning_card_read_in_the_afternoon_says_so() {
    let mut event = set_up();
    event.data.insert(
        "stages",
        vec![
            json!({ "id": "d1", "name": "Délelőtt", "date": "2026-12-19", "zero_time": "10:00" }),
            json!({ "id": "d2", "name": "Délután", "date": "2026-12-19", "zero_time": "14:00" }),
        ],
    );
    event.readouts = vec![
        // Started 10:30, read at 14:10 with the finish already on the afternoon.
        read("late", "1001", "d2", clean(10 * 3600 + 1800, &["61", "62"], 1800)),
        // An afternoon run filed under the afternoon: nothing to say.
        read("fine", "1002", "d2", clean(14 * 3600 + 300, &["71", "72"], 900)),
    ];
    let log = event.log();
    let line = |id: &str| log.iter().find(|r| field(r, "id") == id).unwrap().clone();
    assert_eq!(field(&line("late"), "likely_stage"), "d1");
    assert_eq!(field(&line("late"), "likely_stage_name"), "Délelőtt");
    assert!(line("fine").get("likely_stage").is_none());
}
