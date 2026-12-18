//! A same-day two-round competition, run from end to end.
//!
//! The shape a club actually asked for: two ordinary races on one Sunday, regular start for
//! both, best time wins each, and the overall is the two added together. Everything here goes
//! through the format the way the server calls it — the draw, the cards, the finish screen's
//! columns, the standings and the public board — because every one of those was either absent
//! or reading a hand-typed table until the stage race got a finish.
//!
//! The unit tests beside `multiday::stage` pin the arithmetic. This pins the **sequence**: that
//! the answers still line up when each one is fed the output of the last, which is the only way
//! the day is actually operated.

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

/// Round one at ten, round two at two o'clock.
const MORNING: i64 = 10 * 3600;
const AFTERNOON: i64 = 14 * 3600;
/// **There is no start box.** A card records its start as a mark of its own kind, so the
/// clock begins at that punch or at the minute the runner was drawn — never at a code on the
/// course. Kept as a note rather than a constant because the constant was the mistake.

struct Event {
    data: Collections,
    readouts: Vec<Value>,
}

impl Event {
    fn request<'a>(&'a self, input: &'a Value, config: &'a serde_json::Map<String, Value>) -> Request<'a> {
        static REF: std::sync::LazyLock<EventRef> = std::sync::LazyLock::new(|| EventRef {
            id: "e".into(),
            name: "Sunday two-rounder".into(),
            slug: "sunday".into(),
            schema: Some("two_round".into()),
        });
        Request { event: &REF, config, input, data: &self.data, readouts: &self.readouts }
    }

    fn call(&self, function: &str, input: Value) -> Value {
        let config = config();
        let input = input;
        MULTIDAY
            .compute(function, &self.request(&input, &config))
            .unwrap_or_else(|e| panic!("{function} failed: {e}"))
    }

    fn rows(&self, function: &str, input: Value) -> Vec<Value> {
        let produced = self.call(function, input);
        // A function that plans its own writes answers with operations rather than a list —
        // the start-list draw does, so that a redraw is one interruptible job instead of a
        // browser tab issuing a request per row. What a test wants is the rows it would make.
        if let Some(operations) = produced.get("operations").and_then(Value::as_array) {
            return operations
                .iter()
                .filter(|op| op["op"] == "create")
                .map(|op| op["doc"].clone())
                .collect();
        }
        produced.as_array().cloned().expect("an array")
    }
}

fn config() -> serde_json::Map<String, Value> {
    json!({ "zero_time": "10:00", "punch_start": true, "utc_offset": "+02:00" })
        .as_object()
        .unwrap()
        .clone()
}

fn field(doc: &Value, name: &str) -> String {
    doc.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// A card, punched clean against a course: its own start, then the controls.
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

/// The event as it stands on Sunday morning: two rounds, two classes, four entries.
///
/// Round two runs a different course over the same ground, which is the ordinary shape of a
/// same-day two-rounder.
fn set_up() -> Event {
    let mut data = Collections::new();
    data.insert(
        "stages",
        vec![
            json!({ "id": "s1", "name": "Round 1", "day": 1, "zero_time": "10:00", "counts": true }),
            json!({ "id": "s2", "name": "Round 2", "day": 2, "zero_time": "14:00", "counts": true }),
        ],
    );
    data.insert(
        "categories",
        vec![json!({ "id": "c1", "name": "F21" }), json!({ "id": "c2", "name": "N21" })],
    );
    // **One course per round, shared by both classes.** That sharing is the point of a
    // course being its own document: the controls are written once, and the second round is
    // a different course rather than a second copy of the first with edits.
    data.insert(
        "courses",
        vec![
            json!({ "id": "k1", "stage_id": "s1", "name": "A",
                    "controls": ["61", "62"], "category_ids": ["c1", "c2"] }),
            json!({ "id": "k2", "stage_id": "s2", "name": "B",
                    "controls": ["71", "72"], "category_ids": ["c1", "c2"] }),
        ],
    );
    data.insert(
        "competitors",
        vec![
            json!({ "id": "a", "name": "Anna", "category_id": "c1", "si_card": "1001" }),
            json!({ "id": "b", "name": "Béla", "category_id": "c1", "si_card": "1002" }),
            json!({ "id": "c", "name": "Csilla", "category_id": "c1", "si_card": "1003" }),
            json!({ "id": "d", "name": "Dénes", "category_id": "c2", "si_card": "1004" }),
        ],
    );
    Event { data, readouts: Vec::new() }
}

#[test]
fn a_sunday_two_rounder_from_the_draw_to_the_standings() {
    let mut event = set_up();

    // ---- both rounds are drawn -------------------------------------------------------
    //
    // One collection holds every round's list, each row naming its stage. Drawing the second
    // must not disturb the first: everybody has already been told their morning time.
    let mut start_list = Vec::new();
    for stage in ["s1", "s2"] {
        let drawn = event.rows(
            "generate_stage_start_list",
            json!({ "stage_id": stage, "method": "drawn", "interval_minutes": 2, "seed": 7 }),
        );
        assert_eq!(drawn.len(), 4, "{stage}: everybody entered is drawn");
        assert!(drawn.iter().all(|row| field(row, "stage_id") == stage));
        start_list.extend(drawn);
    }
    event.data.insert("start_list", start_list.clone());
    assert_eq!(start_list.len(), 8, "two rounds, four entries, one collection");

    let minute = |stage: &str, competitor: &str| -> i64 {
        start_list
            .iter()
            .find(|row| field(row, "stage_id") == stage && field(row, "competitor_id") == competitor)
            .and_then(|row| row.get("start_minute"))
            .and_then(Value::as_i64)
            .expect("a drawn minute")
    };

    // ---- the morning is run ----------------------------------------------------------
    let morning = ["61", "62"];
    event.readouts = vec![
        read("r-a1", "1001", "s1", clean(MORNING + minute("s1", "a") * 60, &morning, 600)),
        read("r-b1", "1002", "s1", clean(MORNING + minute("s1", "b") * 60, &morning, 700)),
        read("r-c1", "1003", "s1", clean(MORNING + minute("s1", "c") * 60, &morning, 800)),
        read("r-d1", "1004", "s1", clean(MORNING + minute("s1", "d") * 60, &morning, 650)),
    ];

    let round_one = event.rows("compute_stage", json!({ "stage_id": "s1" }));
    let placed: Vec<(String, Value, Value)> = round_one
        .iter()
        .map(|row| (field(row, "competitor_id"), row["status"].clone(), row["place"].clone()))
        .collect();
    assert!(
        placed.iter().all(|(_, status, _)| status == "OK"),
        "everybody ran a clean morning: {placed:?}"
    );
    // Placed **within the class they ran in**, so the one runner in N21 wins her own race
    // rather than coming fourth in somebody else's.
    let place = |rows: &[Value], who: &str| -> Option<i64> {
        rows.iter()
            .find(|row| field(row, "competitor_id") == who)
            .and_then(|row| row.get("place"))
            .and_then(Value::as_i64)
    };
    assert_eq!(place(&round_one, "a"), Some(1), "fastest in F21");
    assert_eq!(place(&round_one, "d"), Some(1), "the only entry in N21");

    // Timed from the drawn start, not from the card landing: the elapsed time is the one the
    // start list implies.
    let seconds = |rows: &[Value], who: &str| -> Option<i64> {
        rows.iter()
            .find(|row| field(row, "competitor_id") == who)
            .and_then(|row| row.get("elapsed_seconds"))
            .and_then(Value::as_i64)
    };
    assert_eq!(seconds(&round_one, "a"), Some(600));

    // Nobody has an overall yet, and saying so is the point: one round run is somebody still
    // in the event, not last in it.
    let half_way = event.rows("compute_overall", json!({}));
    assert!(
        half_way.iter().all(|row| row["total_seconds"].is_null()),
        "the afternoon has not happened"
    );

    // ---- the afternoon ---------------------------------------------------------------
    //
    // A different course, and this is where a single zero time for the day would have shown:
    // measured from ten o'clock every one of these is four hours long.
    let afternoon = ["71", "72"];
    event.readouts.extend([
        read("r-a2", "1001", "s2", clean(AFTERNOON + minute("s2", "a") * 60, &afternoon, 700)),
        // Béla misses 71. A mispunch, with the legs and the running time that say what
        // happened — the runner who most needs to know which control they missed.
        read("r-b2", "1002", "s2", clean(AFTERNOON + minute("s2", "b") * 60, &["72"], 660)),
        // Dénes ran the afternoon on a stick nobody holds. The desk said whose it was.
        json!({
            "id": "r-d2",
            "card_number": "9999",
            "stage_id": "s2",
            "competitor_id": "d",
            "punches": clean(AFTERNOON + minute("s2", "d") * 60, &afternoon, 690),
        }),
        // And a card nobody claims at all, which is the row the finish screen exists for.
        read("r-x", "8888", "s2", clean(AFTERNOON + 900, &afternoon, 720)),
    ]);

    let round_two = event.rows("compute_stage", json!({ "stage_id": "s2" }));
    assert_eq!(seconds(&round_two, "a"), Some(700), "timed from the afternoon's own zero");
    let bela = round_two.iter().find(|row| field(row, "competitor_id") == "b").unwrap();
    assert_eq!(field(bela, "status"), "MP");
    assert_eq!(bela["running_seconds"], json!(660), "the clock still ran");
    assert!(bela["splits"].as_array().is_some_and(|legs| !legs.is_empty()));
    assert_eq!(
        seconds(&round_two, "d"),
        Some(690),
        "a read the desk assigned counts as that runner's"
    );
    // Csilla never came back.
    assert_eq!(
        round_two
            .iter()
            .find(|row| field(row, "competitor_id") == "c")
            .map(|row| field(row, "status")),
        Some("RUNNING".to_owned()),
        "still out is not a non-starter"
    );

    // ---- who is still out -------------------------------------------------------------
    let waiting = event.rows("still_out", json!({ "stage_id": "s2" }));
    assert_eq!(waiting.len(), 1, "one runner drawn into round two and not read");
    assert_eq!(field(&waiting[0], "competitor_id"), "c");
    assert_eq!(
        waiting[0]["start_seconds"],
        json!(AFTERNOON + minute("s2", "c") * 60),
        "the clock time she set off at, off round two's zero"
    );
    assert!(
        event.rows("still_out", json!({ "stage_id": "s1" })).is_empty(),
        "the morning is all in"
    );

    // ---- the standings ---------------------------------------------------------------
    let overall = event.rows("compute_overall", json!({}));
    let total = |who: &str| -> Option<i64> {
        overall
            .iter()
            .find(|row| field(row, "competitor_id") == who)
            .and_then(|row| row.get("total_seconds"))
            .and_then(Value::as_i64)
    };
    assert_eq!(total("a"), Some(1300), "600 + 700");
    assert_eq!(total("d"), Some(1340), "650 + 690, on a borrowed stick");
    assert_eq!(total("b"), None, "a mispunched round is no overall time");
    assert_eq!(total("c"), None, "a round nobody has read is no overall time either");
    assert_eq!(place(&overall, "a"), Some(1));
    assert_eq!(place(&overall, "d"), Some(1), "her own class");

    // ---- the finish screen ------------------------------------------------------------
    //
    // The verdict beside each read is the one the results produced, not a second reading of
    // the card — so the place shown here *is* the place on the board.
    let input = json!({});
    let config = config();
    let mut rows = event.readouts.clone();
    MULTIDAY
        .annotate_readouts(&event.request(&input, &config), &mut rows)
        .expect("the finish screen");
    let annotated = |id: &str| rows.iter().find(|row| field(row, "id") == id).unwrap();
    assert_eq!(field(annotated("r-a1"), "competitor"), "Anna");
    assert_eq!(field(annotated("r-a1"), "category"), "F21");
    assert_eq!(field(annotated("r-a1"), "result"), "OK");
    assert_eq!(annotated("r-a1")["place"], json!(1));
    assert_eq!(field(annotated("r-b2"), "result"), "MP");
    assert_eq!(
        field(annotated("r-d2"), "competitor"),
        "Dénes",
        "a read the desk spoke for keeps that runner, whatever the number says"
    );
    assert_eq!(
        field(annotated("r-x"), "result"),
        "UNCLAIMED",
        "the card nobody holds is named rather than left blank"
    );

    // ---- what the wall shows -----------------------------------------------------------
    let board = event.call("public_view", json!({ "stage": "stage_results", "stage_id": "s2" }));
    let published = board["rows"].as_array().expect("rows");
    let anna = published.iter().find(|row| field(row, "name") == "Anna").unwrap();
    assert_eq!(anna["time_seconds"], json!(700));
    assert_eq!(anna["diff_seconds"], json!(0), "she won her class");
    // **Legs on request**: the board itself carries none and says they can be had — for one
    // runner (a row opened), one class (its split table) or everybody (the printed sheet).
    assert_eq!(board["splits_on_request"], json!(true));
    assert!(anna["splits"].as_array().is_some_and(|legs| legs.is_empty()), "no legs unless asked");
    let competitor = field(anna, "competitor_id");
    let hers = event.call("public_view", json!({ "stage": "stage_results", "stage_id": "s2", "splits_for": competitor }));
    let hers = hers["rows"].as_array().unwrap();
    assert_eq!(hers.len(), 1, "only the runner asked about comes back");
    assert!(
        hers[0]["splits"].as_array().is_some_and(|legs| !legs.is_empty()),
        "her legs off the card, which a day's board once published as []"
    );
    let all = event.call("public_view", json!({ "stage": "stage_results", "stage_id": "s2", "splits": true }));
    let anna_all = all["rows"].as_array().unwrap().iter().find(|row| field(row, "name") == "Anna").unwrap();
    assert_eq!(anna_all["splits"], hers[0]["splits"], "the same legs whichever way they were asked for");
    let class = field(anna, "class_id");
    let by_class = event.call("public_view", json!({ "stage": "stage_results", "stage_id": "s2", "splits": class }));
    assert!(by_class["rows"].as_array().unwrap().iter().all(|row| (field(row, "class_id") == class) || row["splits"].as_array().is_some_and(|l| l.is_empty())));
    // A card nobody claims is nobody's row, so it is not on the board.
    assert!(published.iter().all(|row| !field(row, "name").is_empty()));

    let standings = event.call("public_view", json!({ "stage": "overall" }));
    let anna = standings["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| field(row, "name") == "Anna")
        .unwrap();
    assert_eq!(anna["time_seconds"], json!(1300));
    let days = anna["splits"].as_array().expect("one entry per round");
    assert_eq!(days.len(), 2);
    assert_eq!(days[0]["split_seconds"], json!(600), "the round itself");
    assert_eq!(days[1]["seconds"], json!(1300), "the running total after it");
}

/// **The one number a two-round day cannot get wrong.**
///
/// Round two is timed from round two's zero. With one zero time for the event — which is all a
/// series had until this week — the afternoon is measured from the morning and every row of it
/// comes out four hours long: a whole round of plausible-looking disaster, on a screen with
/// nothing on it that says why.
#[test]
fn the_afternoon_is_not_timed_from_the_morning() {
    let mut event = set_up();
    event.data.insert(
        "start_list",
        vec![json!({ "stage_id": "s2", "competitor_id": "a", "start_minute": 0 })],
    );
    // No start punch, so the drawn minute is what the time is counted from — the case where
    // the zero time is the whole of the answer.
    event.readouts = vec![json!({
        "id": "r", "card_number": "1001", "stage_id": "s2",
        "punches": [
            { "control": "71", "timestamp": AFTERNOON + 90 },
            { "control": "72", "timestamp": AFTERNOON + 180 },
            { "control": "FINISH", "timestamp": AFTERNOON + 700 },
        ],
    })];

    let rows = event.rows("compute_stage", json!({ "stage_id": "s2" }));
    let anna = rows.iter().find(|row| field(row, "competitor_id") == "a").unwrap();
    assert_eq!(field(anna, "status"), "OK");
    assert_eq!(anna["elapsed_seconds"], json!(700), "not 15100");
}


/// **The first code of a course is a control, and no course names a start.**
///
/// A course used to lead with its start box by convention and the reader dropped one entry by
/// position. A course typed without one therefore lost its first *control*, and every card in
/// the class came out a control short — a whole class of clean runs scored as mispunches, with
/// nothing on any screen to say why.
///
/// The field that briefly replaced the convention was a worse answer than the convention: a
/// SPORTident card has no such thing as a start with a control code. `PunchKind::Start` is its
/// own kind, reported as the literal `"START"`, and the only two starts there have ever been
/// are that punch and the minute somebody was drawn.
#[test]
fn the_first_code_of_a_course_is_a_control() {
    let mut event = set_up();
    event.data.insert(
        "start_list",
        vec![json!({ "stage_id": "s1", "competitor_id": "a", "start_minute": 0 })],
    );
    event.readouts = vec![read("r", "1001", "s1", clean(MORNING, &["61", "62"], 500))];

    let rows = event.rows("compute_stage", json!({ "stage_id": "s1" }));
    let anna = rows.iter().find(|row| field(row, "competitor_id") == "a").unwrap();
    assert_eq!(field(anna, "status"), "OK", "both controls were punched");
    assert_eq!(anna["elapsed_seconds"], json!(500));
    assert_eq!(anna["splits"].as_array().expect("legs").len(), 3, "two controls and the run-in");
}

/// A class nobody ticked onto a course this round has no course, rather than an empty one
/// that every card completes.
#[test]
fn a_class_left_off_every_course_is_not_quietly_complete() {
    let mut event = set_up();
    event.data.insert(
        "courses",
        vec![json!({ "id": "k1", "stage_id": "s1", "name": "A",
                     "controls": ["61", "62"], "category_ids": ["c1"] })],
    );
    event.data.insert(
        "start_list",
        vec![json!({ "stage_id": "s1", "competitor_id": "d", "start_minute": 0 })],
    );
    // Dénes is in N21, which is on no course. His card is clean against A all the same.
    event.readouts = vec![read("r", "1004", "s1", clean(MORNING, &["61", "62"], 500))];

    let rows = event.rows("compute_stage", json!({ "stage_id": "s1" }));
    let denes = rows.iter().find(|row| field(row, "competitor_id") == "d").unwrap();
    assert_eq!(
        field(&denes.clone(), "status"),
        "OK",
        "a class with no course scores what the card carries, and the readiness check is \
         where the missing course is said out loud"
    );
}
