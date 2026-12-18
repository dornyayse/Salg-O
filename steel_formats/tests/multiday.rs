//! The multi-day format's logic.
//!
//! The same suite that pinned the Rhai bundle (`steel_event/tests/multiday_plugin.rs`),
//! with only the call site changed.

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

fn collections(data: Value) -> Collections {
    data.as_object()
        .expect("collections")
        .iter()
        .map(|(name, docs)| (name.clone(), docs.as_array().cloned().unwrap_or_default()))
        .collect()
}

fn try_call(function: &str, data: Value, input: Value) -> anyhow::Result<Value> {
    let event = EventRef {
        id: "e".into(),
        name: "Five Days".into(),
        slug: "five-days".into(),
        schema: Some("stage_race".into()),
    };
    let config = serde_json::Map::new();
    let data = collections(data);
    MULTIDAY.compute(
        function,
        &Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] },
    )
}

/// As [`try_call`], with cards read.
fn try_call_read(
    function: &str,
    data: Value,
    readouts: Vec<Value>,
    input: Value,
) -> anyhow::Result<Value> {
    let event = EventRef {
        id: "e".into(),
        name: "Five Days".into(),
        slug: "five-days".into(),
        schema: Some("stage_race".into()),
    };
    let config = serde_json::Map::new();
    let data = collections(data);
    MULTIDAY.compute(
        function,
        &Request { event: &event, config: &config, input: &input, data: &data, readouts: &readouts },
    )
}

fn call(function: &str, data: Value, input: Value) -> Vec<Value> {
    try_call(function, data, input)
        .unwrap_or_else(|e| panic!("{function} failed: {e}"))
        .as_array()
        .expect("array result")
        .clone()
}

/// The rows a start-list draw would create.
///
/// It answers with an operation plan — this stage's deletes, then the creates — so a redraw
/// is one interruptible job rather than a browser tab issuing eight hundred requests. What
/// these tests are about is the rows it would write.
fn drawn(data: Value, input: Value) -> Vec<Value> {
    try_call("generate_stage_start_list", data, input)
        .unwrap_or_else(|e| panic!("generate_stage_start_list failed: {e}"))["operations"]
        .as_array()
        .expect("an operation plan")
        .iter()
        .filter(|op| op["op"] == "create")
        .map(|op| op["doc"].clone())
        .collect()
}

/// Three stages, three runners in one class.
fn series(results: Vec<Value>) -> Value {
    json!({
        "stages": [
            { "id": "s1", "name": "Day 1", "day": 1 },
            { "id": "s2", "name": "Day 2", "day": 2 },
            { "id": "s3", "name": "Day 3", "day": 3 }
        ],
        "categories": [{ "id": "c1", "name": "M21" }],
        "competitors": [
            { "id": "a", "name": "Ann",  "category_id": "c1" },
            { "id": "b", "name": "Ben",  "category_id": "c1" },
            { "id": "c", "name": "Cara", "category_id": "c1" }
        ],
        "stage_results": results,
        "overall": [],
        "chase_starts": []
    })
}

fn stage(stage_id: &str, competitor: &str, seconds: i64) -> Value {
    json!({ "id": format!("{stage_id}-{competitor}"), "stage_id": stage_id,
            "competitor_id": competitor, "elapsed_seconds": seconds, "status": "OK" })
}

fn row<'a>(rows: &'a [Value], id: &str) -> &'a Value {
    rows.iter().find(|r| r["competitor_id"] == id).expect("competitor present")
}

#[test]
fn overall_time_is_the_sum_of_the_stages() {
    let rows = call("compute_overall", series(vec![
        stage("s1", "a", 1800), stage("s2", "a", 1900), stage("s3", "a", 1700), // 5400
        stage("s1", "b", 1700), stage("s2", "b", 2000), stage("s3", "b", 1800), // 5500
        stage("s1", "c", 2000), stage("s2", "c", 2100), stage("s3", "c", 2200), // 6300
    ]), json!({}));

    assert_eq!(row(&rows, "a")["total_seconds"], 5400);
    assert_eq!(row(&rows, "a")["place"], 1);
    assert_eq!(row(&rows, "b")["total_seconds"], 5500);
    assert_eq!(row(&rows, "b")["place"], 2);
    assert_eq!(row(&rows, "c")["place"], 3);
}

#[test]
fn missing_or_mispunched_stages_leave_no_overall_time() {
    let mut results = vec![
        stage("s1", "a", 1800), stage("s2", "a", 1900), stage("s3", "a", 1700),
        // Ben only ran two of the three days.
        stage("s1", "b", 1700), stage("s2", "b", 2000),
    ];
    // Cara ran all three but mispunched one.
    results.push(stage("s1", "c", 2000));
    results.push(json!({ "id": "x", "stage_id": "s2", "competitor_id": "c",
                         "elapsed_seconds": null, "status": "MP" }));
    results.push(stage("s3", "c", 2200));

    let rows = call("compute_overall", series(results), json!({}));

    assert_eq!(row(&rows, "a")["status"], "OK");
    // An incomplete series is listed but not scored — not treated as if the missing day
    // took no time at all.
    assert_eq!(row(&rows, "b")["status"], "INCOMPLETE");
    assert!(row(&rows, "b")["total_seconds"].is_null());
    assert!(row(&rows, "b")["place"].is_null());
    assert_eq!(row(&rows, "c")["status"], "INCOMPLETE");
}

#[test]
fn a_non_counting_stage_is_excluded_from_the_total() {
    let mut data = series(vec![
        stage("s1", "a", 1800), stage("s2", "a", 1900), stage("s3", "a", 1700),
        stage("s1", "b", 1700), stage("s2", "b", 2000), stage("s3", "b", 1800),
        stage("s1", "c", 2000), stage("s2", "c", 2100), stage("s3", "c", 2200),
    ]);
    data["stages"][1]["counts"] = json!(false);

    let rows = call("compute_overall", data, json!({}));
    // Day 2 dropped: 1800 + 1700.
    assert_eq!(row(&rows, "a")["total_seconds"], 3500);
    assert_eq!(row(&rows, "a")["stages_counted"], 2);
}

#[test]
fn dropping_the_worst_day_keeps_the_rest() {
    let rows = call("compute_overall", series(vec![
        stage("s1", "a", 1800), stage("s2", "a", 9000), stage("s3", "a", 1700),
        stage("s1", "b", 1700), stage("s2", "b", 2000), stage("s3", "b", 1800),
        stage("s1", "c", 2000), stage("s2", "c", 2100), stage("s3", "c", 2200),
    ]), json!({ "drop_worst": 1 }));

    // Ann's disaster day is discarded: 1800 + 1700 beats Ben's 1700 + 1800.
    assert_eq!(row(&rows, "a")["total_seconds"], 3500);
    assert_eq!(row(&rows, "a")["stages_counted"], 2);
    assert_eq!(row(&rows, "b")["total_seconds"], 3500);
    // Equal totals share a place.
    assert_eq!(row(&rows, "a")["place"], row(&rows, "b")["place"]);
}

#[test]
fn the_chase_puts_the_leader_first_and_everyone_else_at_their_deficit() {
    let data = series(vec![
        stage("s1", "a", 1800), stage("s2", "a", 1800), // 3600
        stage("s1", "b", 1900), stage("s2", "b", 1850), // 3750, 150 behind
        stage("s1", "c", 2000), stage("s2", "c", 2000), // 4000, 400 behind
    ]);

    let starts = call("chasing_starts", data, json!({ "final_stage_id": "s3" }));

    let start_of = |id: &str| -> i64 {
        starts.iter().find(|s| s["competitor_id"] == id).unwrap()["start_seconds"]
            .as_i64()
            .unwrap()
    };
    // The leader goes off the gun; the rest start exactly the time they trail, so the
    // first across the line on the final day wins outright.
    assert_eq!(start_of("a"), 0);
    assert_eq!(start_of("b"), 150);
    assert_eq!(start_of("c"), 400);
    assert!(starts.iter().all(|s| s["chased"] == true));
}

#[test]
fn competitors_too_far_back_or_incomplete_start_behind_the_chase() {
    let mut data = series(vec![
        stage("s1", "a", 1800), stage("s2", "a", 1800),
        stage("s1", "b", 1900), stage("s2", "b", 1850),
        // Cara is hours adrift.
        stage("s1", "c", 9000), stage("s2", "c", 9000),
    ]);
    // And a fourth runner who missed a day entirely.
    data["competitors"].as_array_mut().unwrap().push(json!({
        "id": "d", "name": "Dan", "category_id": "c1"
    }));
    data["stage_results"].as_array_mut().unwrap().push(stage("s1", "d", 1800));

    let starts = call("chasing_starts", data, json!({
        "final_stage_id": "s3", "max_gap_seconds": 600, "tail_interval_seconds": 60
    }));

    let entry = |id: &str| starts.iter().find(|s| s["competitor_id"] == id).unwrap();
    assert_eq!(entry("a")["start_seconds"], 0);
    assert_eq!(entry("b")["chased"], true);

    // Beyond the cap, a chase start stops being a race — those runners go off after it.
    assert_eq!(entry("c")["chased"], false);
    assert!(entry("c")["start_seconds"].as_i64().unwrap() >= 600);
    assert_eq!(entry("d")["chased"], false);
    // ...and they are spaced, not sent off together, and clear of the last runner the
    // chase itself sent off at the cap.
    assert_ne!(entry("c")["start_seconds"], entry("d")["start_seconds"]);
    assert!(entry("c")["start_seconds"].as_i64().unwrap() > 600);
}

#[test]
fn validation_rejects_what_the_domain_forbids() {
    let check = |collection: &str, doc: Value| -> Result<(), String> {
        let mut doc = doc;
        MULTIDAY.validate(collection, &mut doc).map_err(String::from)
    };

    assert!(check("stages", json!({ "name": "Long", "date": "2026-11-22", "zero_time": "10:00" })).is_ok());
    assert!(check("stages", json!({ "name": "" })).is_err());
    assert!(check("stages", json!({ "name": "Long", "date": "22/11/2026" })).is_err());
    assert!(check("stage_results", json!({ "stage_id": "s1" })).is_err());
    assert!(
        check(
            "stage_results",
            json!({ "stage_id": "s1", "competitor_id": "a", "elapsed_seconds": -5 })
        )
        .is_err()
    );
    for (maps, ok) in [(json!(0), true), (json!(99999), true), (json!(null), true),
        (json!(-1), false), (json!(100000), false), (json!(2.5), false), (json!("40"), false)]
    {
        let course = json!({ "stage_id": "s1", "maps_printed": maps });
        assert_eq!(check("courses", course).is_ok(), ok, "maps_printed {maps}");
    }
}

/// A vacant place is a nameless entry; giving it to somebody makes it an ordinary one, which
/// is what keeps a class's count of vacant places true without anybody unticking a box.
#[test]
fn a_vacancy_given_a_name_is_no_longer_vacant() {
    let validated = |doc: Value| {
        let mut doc = doc;
        MULTIDAY.validate("competitors", &mut doc).map(|()| doc)
    };
    let open = validated(json!({ "category_id": "c", "vacant": true })).unwrap();
    assert_eq!(open["vacant"], json!(true));
    let given = validated(json!({ "category_id": "c", "vacant": true, "name": "Kiss Anna" }))
        .unwrap();
    assert_eq!(given["vacant"], json!(false));
    let from_a_form = validated(json!({ "category_id": "c", "vacant": "true" })).unwrap();
    assert_eq!(from_a_form["vacant"], json!(true), "stored as a boolean, which is what is counted");
}

/// Only a birth year is kept: a typed year is stored as a number, a nonsense one refused, and
/// a full date left over from before is cut to its year.
#[test]
fn a_competitor_keeps_a_birth_year_not_a_date() {
    let validated = |doc: Value| {
        let mut doc = doc;
        MULTIDAY.validate("competitors", &mut doc).map(|()| doc)
    };
    let typed = validated(json!({ "name": "A", "category_id": "c", "birth_year": "1998" }));
    assert_eq!(typed.unwrap()["birth_year"], json!(1998));
    assert!(validated(json!({ "name": "A", "category_id": "c", "birth_year": "98" })).is_err());
    let old = validated(json!({ "name": "A", "category_id": "c", "birth_date": "2011-04-02" }))
        .unwrap();
    assert_eq!(old["birth_year"], json!(2011));
    assert!(old.get("birth_date").is_none());
    let blank = validated(json!({ "name": "A", "category_id": "c", "birth_year": "" }));
    assert!(blank.is_ok(), "no year is an ordinary entry");
}

// ---- the days in between ----------------------------------------------------

#[test]
fn the_standings_exist_after_every_stage_not_only_at_the_end() {
    // Ann is quicker on day one, Ben pulls it back on day two. The evening list of every
    // multi-day event is "how it stands now", and until this it could not be asked.
    let data = series(vec![
        stage("s1", "a", 1800),
        stage("s1", "b", 1900),
        stage("s2", "a", 2000),
        stage("s2", "b", 1700),
    ]);

    let after_one = call("compute_overall", data.clone(), json!({ "through_stage_id": "s1" }));
    assert_eq!(row(&after_one, "a")["place"], 1);
    assert_eq!(row(&after_one, "a")["total_seconds"], 1800);
    assert_eq!(row(&after_one, "b")["place"], 2);
    // Day three has not happened, and asking about day one does not make it missing.
    assert_eq!(row(&after_one, "a")["status"], "OK");

    let after_two = call("compute_overall", data.clone(), json!({ "through_stage_id": "s2" }));
    assert_eq!(row(&after_two, "b")["place"], 1, "Ben took the lead on day two");
    assert_eq!(row(&after_two, "b")["total_seconds"], 3600);
    assert_eq!(row(&after_two, "a")["total_seconds"], 3800);

    // Asked about the whole series, day three is missing and nobody is complete.
    let whole = call("compute_overall", data, json!({}));
    assert_eq!(row(&whole, "a")["status"], "INCOMPLETE");
}

#[test]
fn not_taking_part_is_told_apart_from_a_missing_result() {
    // Ann entered two of the three days and said so. Ben ran day one and his day-two card
    // has not been read: one of these is somebody's job to chase, the other is not.
    let data = series(vec![
        stage("s1", "a", 1800),
        json!({ "stage_id": "s2", "competitor_id": "a", "status": "NTP" }),
        stage("s3", "a", 1700),
        stage("s1", "b", 1900),
        stage("s3", "b", 1800),
    ]);

    let rows = call("compute_overall", data, json!({}));
    assert_eq!(row(&rows, "a")["status"], "NOT_TAKING_PART");
    assert_eq!(row(&rows, "a")["stages_absent"], 1);
    assert_eq!(row(&rows, "a")["stages_counted"], 2);
    assert_eq!(row(&rows, "b")["status"], "INCOMPLETE", "a gap nobody declared");
    assert_eq!(row(&rows, "b")["stages_absent"], 0);
}

#[test]
fn a_day_missed_on_purpose_still_counts_where_the_best_days_do() {
    // Two of three count, and Ann's absence is one of the ones she was allowed to drop.
    let data = series(vec![
        stage("s1", "a", 1800),
        json!({ "stage_id": "s2", "competitor_id": "a", "status": "NTP" }),
        stage("s3", "a", 1700),
    ]);
    let rows = call("compute_overall", data, json!({ "drop_worst": 1 }));
    assert_eq!(row(&rows, "a")["status"], "OK");
    assert_eq!(row(&rows, "a")["total_seconds"], 3500);
}

#[test]
fn days_run_in_two_classes_are_not_added_together() {
    // A competitor moved up a class part-way through. Adding times set in two classes
    // makes a number that means nothing and looks like it means something.
    let mut day_one = stage("s1", "a", 1800);
    day_one["category_id"] = json!("c1");
    let mut day_two = stage("s2", "a", 1700);
    day_two["category_id"] = json!("c2");
    let mut day_three = stage("s3", "a", 1750);
    day_three["category_id"] = json!("c2");

    let data = series(vec![day_one.clone(), day_two.clone(), day_three.clone()]);
    // No total, and a row in each class run in — the standings of each show the days run
    // there — with nothing said about the change.
    let rows = call("compute_overall", data.clone(), json!({}));
    let hers: Vec<&serde_json::Value> = rows.iter().filter(|r| r["competitor_id"] == "a").collect();
    assert_eq!(hers.len(), 2);
    assert!(hers.iter().all(|r| r["status"] == "INCOMPLETE" && r["total_seconds"].is_null()));
    let mut classes: Vec<&str> = hers.iter().map(|r| r["category_id"].as_str().unwrap()).collect();
    classes.sort();
    assert_eq!(classes, ["c1", "c2"]);

    // Unless the organiser says to, which is the other half of the same decision.
    let rows = call("compute_overall", data, json!({ "carry_across_classes": true }));
    assert_eq!(row(&rows, "a")["status"], "OK");
    assert_eq!(row(&rows, "a")["total_seconds"], 5250);
}

#[test]
fn scaling_the_chase_keeps_the_order_and_shortens_the_day() {
    let data = series(vec![
        stage("s1", "a", 1800), stage("s2", "a", 1800), // 3600
        stage("s1", "b", 1850), stage("s2", "b", 1850), // 3700, 100 behind
        stage("s1", "c", 1950), stage("s2", "c", 1950), // 3900, 300 behind
    ]);
    let starts = call(
        "chasing_starts",
        data.clone(),
        json!({ "final_stage_id": "s3", "chase_scale_percent": 50 }),
    );
    let start_of = |id: &str| -> i64 {
        starts
            .iter()
            .find(|s| s["competitor_id"] == id)
            .expect("a start")["start_seconds"]
            .as_i64()
            .unwrap()
    };
    // Ben is 100 seconds down and starts 50 behind; Cara is 300 down and starts 150.
    assert_eq!(start_of("a"), 0);
    assert_eq!(start_of("b"), 50);
    assert_eq!(start_of("c"), 150);

    // Unscaled, the same field starts at the times it actually trails.
    let starts = call("chasing_starts", data, json!({ "final_stage_id": "s3" }));
    let start_of = |id: &str| -> i64 {
        starts
            .iter()
            .find(|s| s["competitor_id"] == id)
            .expect("a start")["start_seconds"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(start_of("b"), 100);
    assert_eq!(start_of("c"), 300);
}

#[test]
fn no_deficit_at_all_is_a_start_list_seeded_by_the_standings() {
    // The other thing organisers want from this screen: not a chase, but the last day
    // drawn best-first on the standings. It needs no second function — a largest deficit
    // of zero says exactly that.
    let data = series(vec![
        stage("s1", "a", 1800), stage("s2", "a", 1800), // fastest
        stage("s1", "b", 1850), stage("s2", "b", 1850),
        stage("s1", "c", 1950), stage("s2", "c", 1950), // slowest
    ]);
    let starts = call(
        "chasing_starts",
        data,
        json!({ "final_stage_id": "s3", "max_gap_seconds": 0, "tail_interval_seconds": 120 }),
    );
    let order: Vec<&str> = starts.iter().map(|s| s["competitor_id"].as_str().unwrap()).collect();
    assert_eq!(order, vec!["a", "b", "c"], "best first");
    let times: Vec<i64> =
        starts.iter().map(|s| s["start_seconds"].as_i64().unwrap()).collect();
    assert_eq!(times, vec![0, 120, 240], "the leader goes off, then a steady interval");
}

/// The stage race invents a programme, the **courses** to run it on, and a field.
///
/// The classes come out the way the single race's do — same sport, same names — and the
/// controls do not come out on them. A course is its own document here: it belongs to a
/// round, it names the box its runners start at, and it names the classes running it.
#[test]
fn a_stage_race_invents_a_programme_and_a_field_but_no_courses() {
    // The shared `call` helper returns an array; this one answers with an object.
    let out = try_call(
        "invent_entries",
        json!({
            "stages": [
                { "id": "s1", "name": "Day 1", "day": 1 },
                { "id": "s2", "name": "Day 2", "day": 2 }
            ],
            "categories": [], "competitors": [],
            "stage_results": [], "overall": [], "chase_starts": []
        }),
        json!({ "count": 40, "category_count": 24, "year": 2026 }),
    )
    .expect("invent_entries");

    let categories = out["categories"].as_array().expect("classes were invented");
    assert_eq!(categories.len(), 24);

    // B before E before A, exactly as the single race fills up — and the two open classes,
    // which start whenever they are ready, taking the last two places.
    let names: Vec<&str> = categories.iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert!(names[..22].iter().all(|n| n.ends_with('B')), "then twenty-two B classes: {names:?}");
    assert_eq!(names[22..], ["Open Beginner", "Open Advanced"]);
    assert!(categories[22..].iter().all(|c| c["free_start"] == json!(true)));
    assert!(categories[..22].iter().all(|c| c.get("free_start").is_none()));

    // **No controls on a class.** A class is a class, and the course it runs is somewhere a
    // second round can also describe.
    assert!(
        categories.iter().all(|c| c.get("controls").is_none()),
        "a class carries no course: {categories:?}"
    );

    // **And no courses.** This used to invent those too, whether or not the event already
    // had any — so pressing it on an arranged event added a second set and put every class
    // on two courses. Making courses is `invent_courses`, which says so on the button.
    assert!(
        out.get("courses").is_none(),
        "inventing entries does not invent courses: {out}"
    );

    let competitors = out["competitors"].as_array().expect("a field was invented");
    assert_eq!(competitors.len(), 40);

    // A birth year on everybody, fitting the class they were entered in, and a few borrowed
    // cards — the two columns a demo otherwise leaves empty.
    for competitor in competitors {
        let born = competitor["birth_year"].as_i64().unwrap();
        let class = competitor["category_id"].as_str().unwrap();
        let age = 2026 - born;
        // An open class is any adult.
        let Ok(n) = class.trim_matches(|c: char| !c.is_ascii_digit()).parse::<i64>() else {
            assert!((18..61).contains(&age), "{class}: {age}");
            continue;
        };
        match n {
            ..=20 => assert!((n - 1..=n).contains(&age), "{class}: {age}"),
            21 => assert!((21..35).contains(&age), "{class}: {age}"),
            _ => assert!((n..n + 5).contains(&age), "{class}: {age}"),
        }
    }
    let hired = competitors.iter().filter(|c| c["hire_card"] == json!(true)).count();
    assert!((1..20).contains(&hired), "some borrowed cards, not most: {hired}");
}

// ---------------------------------------------------------------------------
// Per-stage start lists
// ---------------------------------------------------------------------------

fn draw(stage_id: &str, method: &str, results: Vec<Value>) -> Vec<Value> {
    drawn(
        series(results),
        json!({ "stage_id": stage_id, "method": method, "interval_minutes": 2, "first_start_minute": 10 }),
    )
}

/// Day one has nothing to seed from, so it is a draw: everybody in the class, one every
/// interval, from the first start.
#[test]
fn the_first_stage_is_drawn_at_random() {
    let rows = draw("s1", "drawn", vec![]);
    assert_eq!(rows.len(), 3);
    let mut minutes: Vec<i64> =
        rows.iter().map(|r| r["start_minute"].as_i64().unwrap()).collect();
    minutes.sort_unstable();
    assert_eq!(minutes, vec![10, 12, 14], "from the first start, one every interval");
    for row in &rows {
        assert_eq!(row["stage_id"], "s1", "every entry says which day it is for");
    }
}

/// A middle day is seeded by the standings so far, **worst first**, so the leaders start
/// last and finish together. Sending the leader out first is how a series is decided by
/// the weather rather than by the running.
#[test]
fn a_later_stage_is_seeded_worst_first() {
    // After day one: b fastest (1700), a (1800), c slowest (2000).
    let rows = draw("s2", "seeded", vec![
        stage("s1", "a", 1800), stage("s1", "b", 1700), stage("s1", "c", 2000),
    ]);
    let at = |who: &str| {
        rows.iter()
            .find(|r| r["competitor_id"] == who)
            .unwrap()["start_minute"]
            .as_i64()
            .unwrap()
    };
    assert!(at("c") < at("a"), "the slowest starts first");
    assert!(at("a") < at("b"), "the leader starts last");
}

/// The last day is a pursuit: everybody starts at their deficit behind the leader, so the
/// first across the line wins the series.
#[test]
fn a_pursuit_starts_everybody_at_their_deficit() {
    // Through day two: b 3700, a 3800 (+100s), c 4100 (+400s).
    let rows = drawn(
        series(vec![
            stage("s1", "a", 1800), stage("s2", "a", 2000),
            stage("s1", "b", 1700), stage("s2", "b", 2000),
            stage("s1", "c", 2000), stage("s2", "c", 2100),
        ]),
        json!({ "stage_id": "s3", "method": "pursuit", "first_start_minute": 10 }),
    );
    let at = |who: &str| {
        rows.iter()
            .find(|r| r["competitor_id"] == who)
            .unwrap()["start_minute"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(at("b"), 10, "the leader goes at the first start");
    assert_eq!(at("a"), 10 + 1, "100 seconds behind is a minute");
    assert_eq!(at("c"), 10 + 6, "400 seconds behind is six minutes");
}

/// The standings a day is seeded from are those of the day *before* it. Seeding a day from
/// its own results would order it by the outcome it has not had yet — and, on a day that
/// has already been run, would quietly reorder history.
#[test]
fn a_stage_is_seeded_from_the_day_before_not_from_itself() {
    // On day two, a is fastest — but day one is what seeds it, where b was fastest.
    let rows = draw("s2", "seeded", vec![
        stage("s1", "a", 1800), stage("s1", "b", 1700), stage("s1", "c", 2000),
        stage("s2", "a", 100), stage("s2", "b", 9999), stage("s2", "c", 5000),
    ]);
    let at = |who: &str| {
        rows.iter().find(|r| r["competitor_id"] == who).unwrap()["start_minute"].as_i64().unwrap()
    };
    assert!(at("b") > at("a"), "day one's leader still starts last");
}

/// Seeded and pursuit are preferences, not demands. Day one has nothing to seed from, so
/// it is drawn — asking for "seeded" once should not mean remembering which days are
/// eligible for it.
#[test]
fn seeding_the_first_stage_falls_back_to_a_draw() {
    let rows = draw("s1", "seeded", vec![]);
    assert_eq!(rows.len(), 3, "it drew rather than refusing");
    for row in &rows {
        assert_eq!(row["method"], "drawn", "and every row says how it was really drawn");
    }
}

/// A class where nobody has a time yet cannot be seeded even on a later day — everybody
/// entered late, or the whole class missed day one. It falls back on its own, so one such
/// class does not force the rest of the programme into a random draw.
#[test]
fn a_class_with_no_times_falls_back_while_the_rest_stay_seeded() {
    let mut data = series(vec![
        stage("s1", "a", 1800), stage("s1", "b", 1700), stage("s1", "c", 2000),
    ]);
    // A second class whose runners have never run a stage.
    data["categories"].as_array_mut().unwrap().push(json!({ "id": "c2", "name": "M35" }));
    for who in ["d", "e"] {
        data["competitors"].as_array_mut().unwrap().push(
            json!({ "id": who, "name": who, "category_id": "c2" }),
        );
    }

    let rows = drawn(
        data,
        json!({ "stage_id": "s2", "method": "seeded", "interval_minutes": 2, "first_start_minute": 10 }),
    );
    let method_for = |who: &str| {
        rows.iter().find(|r| r["competitor_id"] == who).unwrap()["method"].as_str().unwrap().to_owned()
    };
    assert_eq!(method_for("a"), "seeded", "the class with times keeps its seeding");
    assert_eq!(method_for("d"), "drawn", "the class without them is drawn");
}

/// And where it *can* seed, it still does — the fallback must not swallow the feature.
#[test]
fn a_seeded_stage_records_that_it_was_seeded() {
    let rows = draw("s2", "seeded", vec![
        stage("s1", "a", 1800), stage("s1", "b", 1700), stage("s1", "c", 2000),
    ]);
    for row in &rows {
        assert_eq!(row["method"], "seeded");
    }
}

// ---------------------------------------------------------------------------
// The public face
// ---------------------------------------------------------------------------

fn public(stage: &str, data: Value, input: Value) -> Value {
    let mut merged = json!({ "stage": stage });
    if let (Some(m), Some(extra)) = (merged.as_object_mut(), input.as_object()) {
        for (k, v) in extra {
            m.insert(k.clone(), v.clone());
        }
    }
    try_call("public_view", data, merged).expect("public_view succeeds")
}

fn public_row<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|r| r["name"] == name)
        .expect("competitor present")
}

#[test]
fn the_standings_carry_the_days_they_are_made_of() {
    let data = series(vec![
        stage("s1", "a", 1000),
        stage("s2", "a", 1100),
        stage("s3", "a", 1200),
    ]);
    let view = public("overall", data, json!({}));
    assert_eq!(view["stage"], "overall");

    let row = public_row(&view, "Ann");
    assert_eq!(row["status"], "OK");
    assert_eq!(row["time_seconds"], 3300);

    // One entry per counting day: the running total, and the day itself.
    let days = row["splits"].as_array().expect("days");
    assert_eq!(days.len(), 3);
    assert_eq!(days[0]["stage_name"], "Day 1");
    assert_eq!(days[1]["split_seconds"], 1100);
    assert_eq!(days[2]["seconds"], 3300);
}

#[test]
fn the_public_page_can_ask_how_many_rounds_there_are() {
    let view = public("rounds", series(vec![]), json!({}));
    let names: Vec<_> = view["rounds"].as_array().unwrap().iter().map(|r| r["name"].clone()).collect();
    assert_eq!(names, vec![json!("Day 1"), json!("Day 2"), json!("Day 3")]);
    assert!(view.get("rows").is_none(), "no board computed for it");
}

#[test]
fn a_vacant_place_is_on_no_results_board() {
    let mut data = series(vec![stage("s1", "a", 1000)]);
    data["competitors"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "spare-s1-c1-1", "category_id": "c1", "vacant": true }));
    for (board, input) in [("overall", json!({})), ("stage_results", json!({ "stage_id": "s1" }))] {
        let view = public(board, data.clone(), input);
        let rows = view["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 3, "{board}: Ann, Ben and Cara, and no spare map");
    }
}

#[test]
fn the_standings_say_which_kind_of_incomplete_somebody_is() {
    // A card nobody has read and a competitor who entered fewer days are different
    // answers, and a public page flattening them into one is what this format exists to
    // avoid.
    let data = series(vec![stage("s1", "a", 1000)]);
    let view = public("overall", data, json!({}));
    let row = public_row(&view, "Ann");
    assert_eq!(row["status"], "INCOMPLETE");
    assert!(row["time_seconds"].is_null());
}

#[test]
fn a_days_times_are_published_on_their_own() {
    let data = series(vec![
        stage("s2", "a", 1100),
        stage("s2", "b", 1000),
    ]);
    let view = public("stage_results", data, json!({ "stage_id": "s2" }));
    assert_eq!(view["stage"], "stage_results");

    let winner = public_row(&view, "Ben");
    assert_eq!(winner["place"], 1);
    assert_eq!(winner["diff_seconds"], 0);
    let second = public_row(&view, "Ann");
    assert_eq!(second["place"], 2);
    assert_eq!(second["diff_seconds"], 100);
}

/// A free-start class is never drawn, so its runners are on the start list marked as free
/// starters with no time — drawn rows untouched, a map handed out with no minute among them,
/// nobody twice, and no vacant place.
#[test]
fn a_free_start_class_is_on_the_start_list_as_free_starters() {
    let mut data = series(vec![]);
    data["stages"][0]["zero_time"] = json!("10:00");
    data["categories"] = json!([
        { "id": "c1", "name": "M21" },
        { "id": "open", "name": "Open", "free_start": true }
    ]);
    data["competitors"] = json!([
        { "id": "a", "name": "Ann", "category_id": "c1" },
        { "id": "d", "name": "Dan", "category_id": "open" },
        { "id": "e", "name": "Eve", "category_id": "open" },
        { "id": "v", "name": "", "category_id": "open", "vacant": true }
    ]);
    data["start_list"] = json!([
        { "stage_id": "s1", "competitor_id": "a", "category_id": "c1", "start_minute": 4 },
        { "stage_id": "s1", "competitor_id": "e", "category_id": "open" }
    ]);
    data["competitors"][0]["si_card"] = json!("8001");
    data["competitors"][0]["hire_card"] = json!(true);
    let view = public("start_list", data, json!({ "stage_id": "s1" }));
    let rows = view["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "{rows:?}");
    // What the organiser's sheet may add: the card, whether it is hired, the bib the IOF file
    // gives — the first start of the first class, so 100.
    assert_eq!(public_row(&view, "Ann")["si_card"], "8001");
    assert_eq!(public_row(&view, "Ann")["hire_card"], true);
    assert_eq!(public_row(&view, "Ann")["bib"], "100");
    // The class's vacant place is listed too, after its runners, and says what it is.
    let open: Vec<&Value> = rows.iter().filter(|r| r["class_id"] == "open").collect();
    assert_eq!(open.last().unwrap()["vacant"], true, "{rows:?}");
    assert_eq!(open.iter().filter(|r| r["vacant"] == true).count(), 1);
    assert_eq!(public_row(&view, "Ann")["start_time"], 36_000 + 240);
    assert_eq!(public_row(&view, "Ann")["free_start"], false);
    for free in ["Dan", "Eve"] {
        assert!(public_row(&view, free)["start_time"].is_null());
        assert_eq!(public_row(&view, free)["free_start"], true);
    }
    assert_eq!(public_row(&view, "Dan")["class_id"], "open");
}

#[test]
fn the_entry_list_is_not_a_public_stage() {
    let refused = try_call("public_view", series(vec![]), json!({ "stage": "competitors" }));
    assert!(refused.is_err());
}

// ---------------------------------------------------------------------------------------
// Reading a start list back in.
//
// The direction a club uses when the draw was done somewhere else. Everything here is about
// getting a person in the file onto an entry in this event, and getting an absolute instant
// onto the minute the format computes in.
// ---------------------------------------------------------------------------------------

/// One event with two entries, two classes and a round starting at ten.
fn importing_into() -> Value {
    json!({
        "stages": [{ "id": "s1", "day": 1, "zero_time": "10:00" }],
        "categories": [{ "id": "c1", "name": "F21" }, { "id": "c2", "name": "N21" }],
        "competitors": [
            { "id": "p1", "name": "Anna Kiss", "category_id": "c1", "si_card": "8001" },
            { "id": "p2", "name": "Béla Nagy", "category_id": "c1" },
        ],
        "start_list": [],
    })
}

fn start_list_xml(people: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<StartList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0">
  <ClassStart><Class><Name>N21</Name></Class>{people}</ClassStart>
</StartList>"#
    )
}

fn read_start_list(xml: &str) -> Value {
    try_call("read_start_list", importing_into(), json!({ "xml": xml, "stage_id": "s1" }))
        .expect("read_start_list")
}

/// The minute is counted from the round's zero time, not from midnight.
#[test]
fn an_imported_start_time_becomes_a_minute_after_the_rounds_zero() {
    let plan = read_start_list(&start_list_xml(
        r#"<PersonStart><Person><Name><Given>Anna</Given><Family>Kiss</Family></Name></Person>
             <Start><StartTime>2026-08-30T10:07:00+02:00</StartTime></Start></PersonStart>"#,
    ));
    assert_eq!(plan["rows"][0]["doc"]["start_minute"], json!(7));
    assert_eq!(plan["rows"][0]["doc"]["competitor_id"], json!("p1"));
    // The file's class wins over the entry's, so an import can move somebody.
    assert_eq!(plan["rows"][0]["doc"]["category_id"], json!("c2"));
}

/// **The card beats the name**, because two people share a name far more often than a stick.
#[test]
fn a_person_is_found_by_their_card_before_their_name() {
    let plan = read_start_list(&start_list_xml(
        r#"<PersonStart><Person><Name><Given>Someone</Given><Family>Else</Family></Name>
             </Person><Start><ControlCard>8001</ControlCard>
             <StartTime>2026-08-30T10:03:00+02:00</StartTime></Start></PersonStart>"#,
    ));
    assert_eq!(plan["rows"][0]["doc"]["competitor_id"], json!("p1"), "matched on the card");
    assert_eq!(plan["unknown"].as_array().expect("unknown").len(), 0);
}

/// A file that writes the family name first still finds people. Hungarian does; most of the
/// sport does not; a match on the string as written would report the whole field as unknown.
#[test]
fn a_name_matches_with_its_halves_either_way_round() {
    let plan = read_start_list(&start_list_xml(
        r#"<PersonStart><Person><Name><Given>Nagy</Given><Family>Béla</Family></Name></Person>
             <Start><StartTime>2026-08-30T10:05:00+02:00</StartTime></Start></PersonStart>"#,
    ));
    assert_eq!(plan["rows"][0]["doc"]["competitor_id"], json!("p2"));
}

/// Somebody the file names and the event does not is **reported, not created**. A start list
/// that let people into a race would be a second, quieter way in than the entry list.
#[test]
fn a_person_this_event_has_never_heard_of_is_reported_rather_than_entered() {
    let plan = read_start_list(&start_list_xml(
        r#"<PersonStart><Person><Name><Given>Nobody</Given><Family>Here</Family></Name></Person>
             <Start><StartTime>2026-08-30T10:09:00+02:00</StartTime></Start></PersonStart>"#,
    ));
    assert_eq!(plan["rows"].as_array().expect("rows").len(), 0);
    assert_eq!(plan["unknown"][0]["name"], json!("Nobody Here"));
    assert_eq!(plan["read"], json!(1));
}

/// A start time before the round's zero means the file is of a different round. Refused for
/// that row rather than stored as a negative minute, which would put a class in the wrong
/// morning with nothing to say so.
#[test]
fn a_start_before_the_rounds_zero_is_out_of_range_rather_than_negative() {
    let plan = read_start_list(&start_list_xml(
        r#"<PersonStart><Person><Name><Given>Anna</Given><Family>Kiss</Family></Name></Person>
             <Start><StartTime>2026-08-30T09:40:00+02:00</StartTime></Start></PersonStart>"#,
    ));
    assert_eq!(plan["rows"].as_array().expect("rows").len(), 0);
    assert_eq!(plan["out_of_range"], json!(1));
}

/// A person with no start time is in the class and not yet drawn — a place at the start with
/// no minute on it, which is a row worth having.
#[test]
fn a_person_with_no_start_time_is_a_row_with_no_minute() {
    let plan = read_start_list(&start_list_xml(
        r#"<PersonStart><Person><Name><Given>Anna</Given><Family>Kiss</Family></Name>
             </Person></PersonStart>"#,
    ));
    assert_eq!(plan["rows"][0]["doc"]["start_minute"], Value::Null);
}

// ---------------------------------------------------------------------------------------
// Spare places.
//
// A spare place is an ordinary entry with no name, drawn in like anybody else so a late
// entry gets a real minute instead of being put on the end where nobody is standing. The
// draw makes them itself; the ids are what stop a morning of redraws piling them up.
// ---------------------------------------------------------------------------------------

/// The whole plan a draw asks for, both collections.
fn draw_plan(data: Value, input: Value) -> Vec<Value> {
    try_call("generate_stage_start_list", data, input)
        .expect("generate_stage_start_list")["operations"]
        .as_array()
        .expect("an operation plan")
        .clone()
}

fn one_class() -> Value {
    json!({
        "stages": [{ "id": "s1", "day": 1, "zero_time": "10:00" }],
        "categories": [{ "id": "c1", "name": "F21" }],
        "competitors": [{ "id": "p1", "name": "Anna", "category_id": "c1" }],
        "start_list": [],
        "start_rows": [],
    })
}

/// The spare places are **made by the draw**, into the entries, and come first in the plan —
/// the start-list rows point at them, and a job is applied in order.
#[test]
fn a_draw_makes_the_spare_places_it_needs_before_the_rows_that_name_them() {
    let plan = draw_plan(one_class(), json!({ "stage_id": "s1", "spare": 2 }));
    let made: Vec<&Value> =
        plan.iter().filter(|op| op["collection"] == "competitors").collect();
    assert_eq!(made.len(), 2, "two spare places");
    assert!(made.iter().all(|op| op["doc"]["vacant"] == json!(true)));
    let first_row = plan.iter().position(|op| op["collection"] == "start_list").expect("rows");
    let last_made = plan.iter().rposition(|op| op["collection"] == "competitors").expect("made");
    assert!(last_made < first_row, "the entries are written before the rows that name them");

    // And they are drawn in: three minutes for one runner and two spare places.
    let rows: Vec<&Value> =
        plan.iter().filter(|op| op["collection"] == "start_list" && op["op"] == "create").collect();
    assert_eq!(rows.len(), 3);
}

/// **Redrawing does not pile them up.** The ids come from the class and the ordinal, so a
/// second draw writes the same two documents rather than two more — which is what the loop
/// this replaced had to count for, and got wrong on a morning of redraws.
#[test]
fn redrawing_writes_the_same_spare_places_rather_than_more() {
    let first = draw_plan(one_class(), json!({ "stage_id": "s1", "spare": 2 }));
    let ids: Vec<String> = first
        .iter()
        .filter(|op| op["collection"] == "competitors")
        .map(|op| op["doc"]["id"].as_str().expect("an id").to_owned())
        .collect();

    // The event as it stands after that draw: the spare places are entries now.
    let mut data = one_class();
    let held = data["competitors"].as_array_mut().expect("competitors");
    for id in &ids {
        held.push(json!({ "id": id, "category_id": "c1", "vacant": true }));
    }

    let again = draw_plan(data, json!({ "stage_id": "s1", "spare": 2 }));
    let made = again.iter().filter(|op| op["collection"] == "competitors").count();
    assert_eq!(made, 0, "they already exist, so the draw makes none");
    let rows = again
        .iter()
        .filter(|op| op["collection"] == "start_list" && op["op"] == "create")
        .count();
    assert_eq!(rows, 3, "and they are still drawn in");
}

/// Asking for fewer than last time leaves the extra ones alone. They may have been given to
/// somebody by now, and a draw quietly deleting an entry is not a thing a draw should do.
#[test]
fn asking_for_fewer_spare_places_removes_none() {
    let mut data = one_class();
    data["competitors"].as_array_mut().expect("competitors").push(
        json!({ "id": "spare-s1-c1-0", "category_id": "c1", "vacant": true }),
    );
    let plan = draw_plan(data, json!({ "stage_id": "s1", "spare": 0 }));
    assert!(
        !plan.iter().any(|op| op["op"] == "delete" && op["collection"] == "competitors"),
        "nothing in the entries is deleted"
    );
    let rows = plan
        .iter()
        .filter(|op| op["collection"] == "start_list" && op["op"] == "create")
        .count();
    assert_eq!(rows, 2, "the one already there is still drawn in");
}

/// Invented courses leave in runs of two to four sharing a first control, and all come in to
/// one last control, 100 or 200, per stage.
#[test]
fn invented_courses_share_first_controls_in_runs_and_one_last_control() {
    let classes: Vec<Value> = (0..30).map(|n| json!({ "id": format!("c{n}") })).collect();
    let stages = json!([{ "id": "s1", "name": "Day 1", "day": 1 },
                        { "id": "s2", "name": "Day 2", "day": 2 }]);
    for seed in 0..6 {
        let out = try_call(
            "invent_courses",
            json!({ "categories": classes, "stages": stages }),
            json!({ "count": 12, "seed": seed }),
        )
        .unwrap();
        for stage in ["s1", "s2"] {
            let courses: Vec<Vec<String>> = out["courses"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["stage_id"] == stage)
                .map(|c| serde_json::from_value(c["controls"].clone()).unwrap())
                .collect();
            assert_eq!(courses.len(), 12);
            let last = courses[0].last().unwrap();
            assert!(last == "100" || last == "200", "{last}");
            assert!(courses.iter().all(|c| c.last() == Some(last)), "one last control: {courses:?}");
            // Runs of consecutive courses on one first control, each two to four long, and
            // no first control used by two runs.
            let mut runs: Vec<(String, usize)> = Vec::new();
            for course in &courses {
                match runs.last_mut() {
                    Some((first, n)) if *first == course[0] => *n += 1,
                    _ => runs.push((course[0].clone(), 1)),
                }
            }
            let (last_run, earlier) = runs.split_last().unwrap();
            assert!(earlier.iter().all(|(_, n)| (2..=4).contains(n)), "{runs:?}");
            assert!((1..=4).contains(&last_run.1), "{runs:?}");
            let mut firsts: Vec<&String> = runs.iter().map(|(f, _)| f).collect();
            firsts.dedup();
            assert_eq!(firsts.len(), runs.len(), "a first control is one run's: {runs:?}");
        }
    }
}

/// A class may carry its own number of spare places; the rest take the one for everybody.
#[test]
fn spare_places_may_differ_by_class() {
    let mut data = one_class();
    data["categories"] = json!([{ "id": "c1", "name": "F21" }, { "id": "c2", "name": "M21" }]);
    let plan = draw_plan(
        data,
        json!({ "stage_id": "s1", "spare": 1, "spare_by_class": { "c2": 3 } }),
    );
    let made = |class: &str| {
        plan.iter()
            .filter(|op| op["collection"] == "competitors" && op["doc"]["category_id"] == class)
            .count()
    };
    assert_eq!((made("c1"), made("c2")), (1, 3));
}

/// A free-start class goes when it is ready: nobody in it is drawn, and it gets no spare places.
#[test]
fn a_free_start_class_is_left_out_of_the_draw() {
    let mut data = one_class();
    data["categories"] = json!([
        { "id": "c1", "name": "F21" },
        { "id": "c2", "name": "Open", "free_start": true },
    ]);
    data["competitors"] = json!([
        { "id": "p1", "name": "Anna", "category_id": "c1" },
        { "id": "p2", "name": "Béla", "category_id": "c2" },
    ]);
    let plan = draw_plan(data, json!({ "stage_id": "s1", "spare": 1 }));
    let classes = |collection: &str| {
        plan.iter()
            .filter(|op| op["collection"] == collection && op["op"] == "create")
            .map(|op| op["doc"]["category_id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(classes("competitors"), ["c1"], "a spare place for the drawn class only");
    assert!(classes("start_list").iter().all(|c| c == "c1"), "nobody from the free start");
}

/// Hungarian names for the two open classes, and none at all in a programme under six.
#[test]
fn the_open_classes_are_named_in_hungarian_and_need_six_classes() {
    let invent = |count: i64| {
        let out = try_call(
            "invent_categories",
            json!({ "stages": [{ "id": "s1", "name": "Day 1", "day": 1 }], "categories": [] }),
            json!({ "category_count": count, "naming": "hu" }),
        )
        .expect("invent_categories");
        out["categories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let six = invent(6);
    assert_eq!(six.len(), 6);
    assert_eq!(six[4..], ["Nyílt Kezdő", "Nyílt Technikás"]);
    let many = invent(80);
    assert_eq!(many.len(), 80);
    assert_eq!(many.iter().filter(|n| n.starts_with("Nyílt") || *n == "NYT" || *n == "NYK").count(), 2);
    assert!(!invent(5).iter().any(|n| n.starts_with("Nyílt")));
}

// ---------------------------------------------------------------------------------------
// A start row following another.
// ---------------------------------------------------------------------------------------

/// Two classes, three runners in the first: the row that follows starts after its last start
/// on *its* interval, plus the gap, and wherever it is declared among the rows.
fn following_rows(gap: Option<i64>) -> Value {
    let mut b = json!({ "id": "rb", "stage_id": "s1", "number": 2, "category_ids": ["c2"],
                        "interval_minutes": 1, "offset_minutes": 99, "after_row_id": "ra" });
    if let Some(gap) = gap {
        b["gap_minutes"] = json!(gap);
    }
    json!({
        "stages": [{ "id": "s1", "day": 1, "zero_time": "10:00" }],
        "categories": [{ "id": "c1", "name": "F21" }, { "id": "c2", "name": "N21" }],
        "competitors": [
            { "id": "p1", "category_id": "c1" }, { "id": "p2", "category_id": "c1" },
            { "id": "p3", "category_id": "c1" }, { "id": "p4", "category_id": "c2" },
            { "id": "p5", "category_id": "c2" },
        ],
        "start_list": [],
        // The follower first, so the order is the draw's own doing.
        "start_rows": [b, { "id": "ra", "stage_id": "s1", "number": 1, "category_ids": ["c1"],
                            "interval_minutes": 2, "offset_minutes": 5 }],
    })
}

fn minutes_of(plan: &[Value], class: &str) -> Vec<i64> {
    let mut out: Vec<i64> = plan
        .iter()
        .filter(|op| op["collection"] == "start_list" && op["doc"]["category_id"] == class)
        .map(|op| op["doc"]["start_minute"].as_i64().expect("a minute"))
        .collect();
    out.sort();
    out
}

#[test]
fn a_start_row_after_another_starts_after_its_last_start() {
    let plan = draw_plan(following_rows(None), json!({ "stage_id": "s1" }));
    assert_eq!(minutes_of(&plan, "c1"), vec![5, 7, 9]);
    // 9 + the first row's interval of 2; its own 99 is not used.
    assert_eq!(minutes_of(&plan, "c2"), vec![11, 12]);

    let plan = draw_plan(following_rows(Some(3)), json!({ "stage_id": "s1" }));
    assert_eq!(minutes_of(&plan, "c2"), vec![14, 15]);
}

#[test]
fn start_rows_waiting_for_each_other_are_refused() {
    let mut data = following_rows(None);
    data["start_rows"][1]["after_row_id"] = json!("rb");
    let err = try_call("generate_stage_start_list", data, json!({ "stage_id": "s1" }))
        .expect_err("a circle cannot be drawn");
    assert!(err.to_string().contains("wait for another"), "{err}");
}

/// **The published start list is the standard's, and names people as they were entered.**
///
/// Things another program refused or misread: a vacant place written as a person with no
/// name, a person with no `Given` (the schema requires one), and a Hungarian name split at its
/// last space — "Sziklai Bálint" filed as a family name of Bálint. A vacant place now goes out
/// the way OE writes one: "Üres", as the family name and the club.
#[test]
fn the_exported_start_list_names_the_halves_as_entered_and_writes_vacancies_as_oe_does() {
    let data = json!({
        "stages": [{ "id": "s1", "day": 1, "date": "2026-11-22", "zero_time": "10:00" }],
        "categories": [{ "id": "c1", "name": "F10D" }],
        "competitors": [
            { "id": "p1", "name": "Sziklai Bálint", "last_name": "Sziklai", "first_name": "Bálint",
              "category_id": "c1", "si_card": "8001" },
            { "id": "p2", "name": "Gábor", "category_id": "c1" },
            { "id": "v1", "name": "", "vacant": true, "category_id": "c1" },
        ],
        "start_list": [
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "p1", "start_minute": 1 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "p2", "start_minute": 2 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "v1", "start_minute": 3 },
        ],
    });
    let xml = try_call("export_start_list", data.clone(), json!({ "stage_id": "s1" })).unwrap();
    let xml = xml.as_str().unwrap();
    assert!(xml.contains("<Family>Sziklai</Family>"), "{xml}");
    assert!(xml.contains("<Given>Bálint</Given>"), "{xml}");
    assert_eq!(xml.matches("<PersonStart>").count(), 3, "{xml}");
    assert_eq!(xml.matches("<Given>").count(), 3, "every name has a Given: {xml}");
    assert_eq!(xml.matches("<Family>Üres</Family>").count(), 1, "{xml}");

    // And read back into the same round, the vacancy lands on the vacant entry it came from
    // rather than being reported as a person nobody entered.
    let plan = try_call("read_start_list", data, json!({ "xml": xml, "stage_id": "s1" })).unwrap();
    assert_eq!(plan["unknown"], json!([]), "{plan}");
    assert_eq!(plan["vacant"], 1);
    let docs: Vec<&Value> = plan["rows"].as_array().unwrap().iter().map(|r| &r["doc"]).collect();
    assert!(docs.iter().any(|d| d["competitor_id"] == "v1" && d["start_minute"] == 3), "{plan}");
}

/// An OE start list's vacant places, into a round with none held yet: each becomes a new
/// vacant entry of its class, made before the row that points at it.
#[test]
fn a_vacant_place_in_an_oe_file_makes_a_vacant_entry_of_its_class() {
    let plan = read_start_list(&start_list_xml(
        r#"<PersonStart><Person sex="M"><Name><Family>Üres</Family><Given></Given></Name></Person>
             <Organisation><Id>0</Id><Name>Üres</Name></Organisation>
             <Start><StartTime>2026-08-01T10:05:00+02:00</StartTime></Start></PersonStart>"#,
    ));
    assert_eq!(plan["unknown"], json!([]), "{plan}");
    assert_eq!(plan["vacant"], 1);
    let ops = plan["operations"].as_array().unwrap();
    assert_eq!(ops[0]["collection"], "competitors", "{plan}");
    assert_eq!(ops[0]["doc"]["vacant"], true);
    assert_eq!(ops[0]["doc"]["category_id"], "c2");
    assert_eq!(ops[1]["collection"], "start_list");
    assert_eq!(ops[1]["doc"]["competitor_id"], ops[0]["doc"]["id"]);
    assert_eq!(ops[1]["doc"]["start_minute"], 5);
}

/// **The entry system's ids go back out on the start list.** e-nevezes matches a start list
/// it is handed by its own class ids — F10D is 21214 there — and refused one carrying ours.
/// The entry list's class id is kept on the class (`iof_id`), the entry's on the entry, and
/// the export writes both, with the person's id beside them.
#[test]
fn the_entry_systems_ids_survive_an_import_and_go_out_on_the_start_list() {
    let entries = r#"<?xml version="1.0" encoding="UTF-8"?>
<EntryList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0" creator="https://www.e-nevezes.hu">
  <Event><Name>Salgó Kupa 2026</Name></Event>
  <PersonEntry>
    <Id>272419</Id>
    <Person sex="M"><Id>1140118SD</Id><Name><Family>Szilágyi</Family><Given>Dániel</Given></Name>
      <Contact type="PhoneNumber">+36 1 234 5678</Contact>
      <Contact type="EmailAddress">daniel@example.com</Contact></Person>
    <Organisation><Id>10289</Id><Name>Törekvés Sport Egyesület</Name><ShortName>Törekvés SE</ShortName></Organisation>
    <ControlCard>8070317</ControlCard>
    <Class><Id>21214</Id><Name>F10D</Name><ShortName>F10D</ShortName></Class>
    <AssignedFee><Fee><Name>Nevezési díj</Name></Fee><Id>21214</Id><Name>F10D</Name></AssignedFee>
  </PersonEntry>
  <PersonEntry>
    <Person><Name><Family>Kiss</Family><Given>Anna</Given></Name></Person>
    <Class><Id>21300</Id><Name>N21B</Name></Class>
  </PersonEntry>
</EntryList>"#;
    // F10D is already here, made by hand; N21B is not.
    let held = json!({
        "categories": [{ "id": "c1", "name": "F10D" }],
        "competitors": [],
    });
    let plan = try_call("import_entries", held, json!({ "xml": entries })).unwrap();
    assert_eq!(plan["category_updates"], json!([{ "id": "c1", "changes": { "iof_id": "21214" } }]));
    assert_eq!(plan["categories"], json!([{ "name": "N21B", "iof_id": "21300" }]));
    let created = &plan["create"][0];
    assert_eq!(created["entry_id"], "272419");
    assert_eq!(created["person_id"], "1140118SD");
    assert_eq!(created["club_id"], "10289");
    assert_eq!(created["club"], "Törekvés SE");
    // The email, not the phone number beside it.
    assert_eq!(created["email"], "daniel@example.com");

    let data = json!({
        "stages": [{ "id": "s1", "day": 1, "date": "2026-11-22", "zero_time": "10:00" }],
        "categories": [{ "id": "c1", "name": "F10D", "iof_id": "21214" }],
        "competitors": [{ "id": "p1", "name": "Szilágyi Dániel", "last_name": "Szilágyi",
            "first_name": "Dániel", "category_id": "c1", "entry_id": "272419",
            "person_id": "1140118SD", "club": "Törekvés SE", "club_id": "10289",
            "email": "daniel@example.com" }],
        "start_list": [
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "p1", "start_minute": 1 },
        ],
    });
    let xml = try_call("export_start_list", data, json!({ "stage_id": "s1" })).unwrap();
    let xml = xml.as_str().unwrap();
    assert!(xml.contains("<Id>21214</Id>"), "{xml}");
    assert!(!xml.contains("<Id>c1</Id>"), "{xml}");
    assert!(xml.contains("<EntryId>272419</EntryId>"), "{xml}");
    assert!(xml.contains("<Id>1140118SD</Id>"), "{xml}");
    assert!(
        xml.contains("<Contact type=\"EmailAddress\">daniel@example.com</Contact>"),
        "{xml}"
    );
    assert!(xml.contains("<Organisation>\n        <Id>10289</Id>"), "{xml}");
    // Which race of the event this is, as OE writes it.
    assert!(xml.contains("<RaceNumber>1</RaceNumber>"), "{xml}");
    assert!(xml.contains("<Start raceNumber=\"1\">"), "{xml}");
}

/// **A corrected id stands through a re-import.** Somebody fixed the ids by hand; the next
/// export still says the old ones. The entry is found by what the source gave — two entry ids
/// that differ would otherwise be two people — and the corrections are left alone. A club id
/// nobody corrected moves with the file, its original beside it so it does not read as edited.
#[test]
fn an_id_corrected_by_hand_survives_a_re_import() {
    let entries = r#"<?xml version="1.0" encoding="UTF-8"?>
<EntryList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0">
  <PersonEntry>
    <Id>272419</Id>
    <Person><Id>1140118SD</Id><Name><Family>Szilágyi</Family><Given>Dániel</Given></Name></Person>
    <Organisation><Id>10289</Id><Name>Törekvés SE</Name></Organisation>
    <ControlCard>8070317</ControlCard>
    <Class><Name>F10D</Name></Class>
  </PersonEntry>
</EntryList>"#;
    let held = |club_id: &str, originals: Value| {
        json!({
            "categories": [{ "id": "c1", "name": "F10D" }],
            "competitors": [{ "id": "p1", "last_name": "Szilágyi", "first_name": "Dániel",
                "category_id": "c1", "club": "Törekvés SE", "si_card": "999",
                "person_id": "FIXED", "club_id": club_id, "entry_id": "FIXED-TOO",
                "originals": originals }],
        })
    };
    let corrected = json!({ "person_id": "1140118SD", "entry_id": "272419", "club_id": "10289" });
    let plan = try_call("import_entries", held("10300", corrected), json!({ "xml": entries })).unwrap();
    assert_eq!(plan["create"], json!([]), "found by the ids the source gave: {plan}");
    assert_eq!(plan["update"][0]["changes"], json!({ "si_card": "8070317" }));

    let plan = try_call(
        "import_entries",
        held("10288", json!({ "person_id": "1140118SD", "entry_id": "272419" })),
        json!({ "xml": entries }),
    )
    .unwrap();
    let changes = &plan["update"][0]["changes"];
    assert_eq!(changes["club_id"], "10289", "{plan}");
    assert_eq!(changes["originals"]["club_id"], "10289");
    assert_eq!(changes["originals"]["person_id"], "1140118SD", "the others kept");
}

/// **Any IOF list hands over its class ids**, matched by name onto this event's classes —
/// folded, or by a name a class went by in a course file — for classes made without them.
#[test]
fn the_class_ids_of_a_file_are_matched_by_name_onto_the_events_classes() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<EntryList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0">
  <PersonEntry><Person><Name><Family>A</Family><Given>B</Given></Name></Person>
    <Class><Id>21214</Id><Name>F10D</Name></Class></PersonEntry>
  <PersonEntry><Person><Name><Family>C</Family><Given>D</Given></Name></Person>
    <Class><Id>21214</Id><Name>F10D</Name></Class></PersonEntry>
  <PersonEntry><Person><Name><Family>E</Family><Given>F</Given></Name></Person>
    <Class><Id>21300</Id><Name>N 21B</Name></Class></PersonEntry>
  <PersonEntry><Person><Name><Family>G</Family><Given>H</Given></Name></Person>
    <Class><Id>99</Id><Name>Nyílt</Name></Class></PersonEntry>
</EntryList>"#;
    let data = json!({
        "categories": [
            { "id": "c1", "name": "f10d" },
            { "id": "c2", "name": "N21", "file_names": ["N 21B"], "iof_id": "1" },
        ],
    });
    let plan = try_call("read_class_ids", data, json!({ "xml": xml })).unwrap();
    assert_eq!(
        plan["classes"],
        json!([
            { "name": "F10D", "iof_id": "21214", "category_id": "c1" },
            { "name": "N 21B", "iof_id": "21300", "category_id": "c2" },
            { "name": "Nyílt", "iof_id": "99", "category_id": null },
        ])
    );
    let n21 = plan["categories"].as_array().unwrap().iter().find(|c| c["id"] == "c2").unwrap();
    assert_eq!(n21["iof_id"], "1", "what the class holds now, to compare against");
}

/// **Every start carries a bib**, which the entry system requires though the standard does
/// not: the entry's own where it has one, otherwise numbered as OE numbers a start list —
/// each class from the next round ten, the first from 100, in start order, vacant places
/// included, skipping a number somebody already holds. `assign_bibs` stores the same numbers.
#[test]
fn every_start_carries_a_bib_numbered_by_class_from_the_next_round_ten() {
    let data = json!({
        "stages": [{ "id": "s1", "day": 1, "date": "2026-11-22", "zero_time": "10:00" }],
        "categories": [
            { "id": "c1", "name": "F10D", "position": 1 },
            { "id": "c2", "name": "F12C", "position": 2 },
        ],
        "competitors": [
            { "id": "a", "name": "A", "category_id": "c1" },
            { "id": "b", "name": "B", "category_id": "c1", "bib": "101" },
            { "id": "v", "name": "", "vacant": true, "category_id": "c1" },
            { "id": "c", "name": "C", "category_id": "c2" },
        ],
        "start_list": [
            { "id": "r1", "stage_id": "s1", "category_id": "c1", "competitor_id": "a", "start_minute": 0 },
            { "id": "r2", "stage_id": "s1", "category_id": "c1", "competitor_id": "b", "start_minute": 2 },
            { "id": "r3", "stage_id": "s1", "category_id": "c1", "competitor_id": "v", "start_minute": 4 },
            { "id": "r4", "stage_id": "s1", "category_id": "c2", "competitor_id": "c", "start_minute": 1 },
        ],
    });
    let xml = try_call("export_start_list", data.clone(), json!({ "stage_id": "s1" })).unwrap();
    let bibs: Vec<&str> = xml
        .as_str()
        .unwrap()
        .split("<BibNumber>")
        .skip(1)
        .map(|s| s.split('<').next().unwrap())
        .collect();
    // F10D: A 100, B keeps 101, the vacancy 102; F12C from 110.
    assert_eq!(bibs, ["100", "101", "102", "110"]);

    let plan = try_call("assign_bibs", data, json!({ "stage_id": "s1" })).unwrap();
    assert_eq!(plan["count"], 3, "B already has one: {plan}");
    let given: Vec<(&str, &str)> = plan["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| (op["id"].as_str().unwrap(), op["doc"]["bib"].as_str().unwrap()))
        .collect();
    assert_eq!(given, [("a", "100"), ("v", "102"), ("c", "110")]);
    assert_eq!(plan["operations"][0]["doc"]["name"], "A", "the whole entry, not just the bib");
}

/// **A free-start class goes into the exported start list whole**: every entry, vacant places
/// last, each at the round's zero time — the entry system reads a list without them as a class
/// nobody runs. They are numbered with the rest.
#[test]
fn a_free_start_class_is_in_the_exported_start_list_at_the_zero_time() {
    let data = json!({
        "stages": [{ "id": "s1", "day": 1, "date": "2026-11-22", "zero_time": "10:00" }],
        "categories": [
            { "id": "c1", "name": "F21B", "position": 1 },
            { "id": "open", "name": "Nyílt", "position": 2, "free_start": true },
        ],
        "competitors": [
            { "id": "a", "name": "Ann", "category_id": "c1" },
            { "id": "v", "name": "", "vacant": true, "category_id": "open" },
            { "id": "z", "name": "Zoe", "category_id": "open" },
            { "id": "d", "name": "Dan", "category_id": "open" },
        ],
        "start_list": [
            { "id": "r1", "stage_id": "s1", "category_id": "c1", "competitor_id": "a", "start_minute": 3 },
            // A map handed out: a row with no minute.
            { "id": "r2", "stage_id": "s1", "category_id": "open", "competitor_id": "z" },
        ],
    });
    let xml = try_call("export_start_list", data.clone(), json!({ "stage_id": "s1" })).unwrap();
    let xml = xml.as_str().unwrap();
    let open = xml.split("<Name>Nyílt</Name>").nth(1).expect("the free-start class is in the file");
    assert_eq!(open.matches("<PersonStart>").count(), 3, "{xml}");
    assert_eq!(open.matches("<StartTime>2026-11-22T10:00:00+01:00</StartTime>").count(), 3, "{xml}");
    // Runners by name, the vacant place last.
    let dan = open.find("<Given>Dan</Given>").or(open.find("<Family>Dan</Family>")).unwrap();
    let zoe = open.find("Zoe").unwrap();
    let vacant = open.find("<Family>Üres</Family>").unwrap();
    assert!(dan < zoe && zoe < vacant, "{open}");
    // Numbered after F21B's block: 100, then 110 onwards.
    assert!(open.contains("<BibNumber>110</BibNumber>") && open.contains("<BibNumber>112</BibNumber>"), "{open}");

    let plan = try_call("assign_bibs", data, json!({ "stage_id": "s1" })).unwrap();
    assert_eq!(plan["count"], 4, "{plan}");
}

/// **The result list carries what the start list does** — the entry system's class, entry,
/// person and club ids, the race number, the bibs — so the system that took the entries can
/// match it back, and what a result adds: the run's clock times, the time behind, the
/// course's controls met or missed. Vacant places and somebody never drawn into the round
/// are left out; somebody drawn and never read is still out.
#[test]
fn the_exported_results_carry_the_entry_systems_ids_the_times_and_the_splits() {
    let ten = 10 * 3600;
    let data = json!({
        "stages": [{ "id": "s1", "day": 1, "date": "2026-11-22", "zero_time": "10:00" }],
        "categories": [{ "id": "c1", "name": "F10D", "iof_id": "21214" }],
        "courses": [{ "id": "k1", "stage_id": "s1", "name": "A", "controls": ["61", "62"],
            "category_ids": ["c1"] }],
        "competitors": [
            { "id": "p1", "name": "Szilágyi Dániel", "last_name": "Szilágyi",
              "first_name": "Dániel", "category_id": "c1", "entry_id": "272419",
              "person_id": "1140118SD", "club": "Törekvés SE", "club_id": "10289",
              "si_card": "1001" },
            { "id": "p2", "name": "Kiss Béla", "category_id": "c1", "si_card": "1002" },
            { "id": "p3", "name": "Nagy Éva", "category_id": "c1", "si_card": "1003" },
            { "id": "p4", "name": "Tóth Ede", "category_id": "c1", "si_card": "1004" },
            { "id": "v", "name": "", "category_id": "c1", "vacant": true },
        ],
        "start_list": [
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "p1", "start_minute": 1 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "p2", "start_minute": 2 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "p3", "start_minute": 3 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "v", "start_minute": 4 },
        ],
    });
    let punch = |control: &str, at: i64| json!({ "control": control, "timestamp": at });
    let reads = vec![
        json!({ "id": "r1", "card_number": "1001", "stage_id": "s1", "punches": [
            punch("START", ten + 60), punch("61", ten + 160), punch("62", ten + 300),
            punch("FINISH", ten + 360),
        ]}),
        json!({ "id": "r2", "card_number": "1002", "stage_id": "s1", "punches": [
            punch("START", ten + 120), punch("61", ten + 200), punch("FINISH", ten + 400),
        ]}),
    ];
    let xml = try_call_read("export_results", data, reads, json!({ "stage_id": "s1" })).unwrap();
    let xml = xml.as_str().unwrap();
    for wanted in [
        "<Id>21214</Id>",
        "<EntryId>272419</EntryId>",
        "<Id>1140118SD</Id>",
        "<Organisation>\n        <Id>10289</Id>\n        <Name>Törekvés SE</Name>\n        <ShortName>Törekvés SE</ShortName>",
        "<RaceNumber>1</RaceNumber>",
        "<Result raceNumber=\"1\">\n        <BibNumber>100</BibNumber>",
        "<StartTime>2026-11-22T10:01:00",
        "<FinishTime>2026-11-22T10:06:00",
        "<Time>300</Time>\n        <TimeBehind>0</TimeBehind>\n        <Position>1</Position>",
        "<SplitTime>\n          <ControlCode>61</ControlCode>\n          <Time>100</Time>",
        "<SplitTime status=\"Missing\">\n          <ControlCode>62</ControlCode>\n        </SplitTime>",
        "<Status>MissingPunch</Status>",
        // Drawn and never read: still out, at the minute drawn.
        "<StartTime>2026-11-22T10:03:00",
        "<Status>Active</Status>",
    ] {
        assert!(xml.contains(wanted), "{wanted}\n{xml}");
    }
    // The run-in is not a control of the course.
    assert!(!xml.contains("<ControlCode>FINISH</ControlCode>"), "{xml}");
    // Nobody for the vacant place, nor for the runner never drawn into the round.
    assert!(!xml.contains("Üres") && !xml.contains("Tóth"), "{xml}");
    assert_eq!(xml.matches("<PersonResult>").count(), 3, "{xml}");
}

/// **Every class goes out, the empty ones too**, as OE writes them: the entry system reads a
/// class missing from the file as a class that was not held. A class's short name is its own
/// where it has one, a class for one sex says so, and every club carries its country, Hungary
/// where the entry names none — and MTFSZ's "Egyesületen kívüli" is no club.
#[test]
fn a_result_list_keeps_empty_classes_and_writes_short_names_and_countries() {
    let ten = 10 * 3600;
    let data = json!({
        "stages": [{ "id": "s1", "name": "Day 1", "day": 1, "date": "2026-11-22", "zero_time": "10:00" }],
        "categories": [
            { "id": "c1", "name": "F21", "short_name": "F21E", "sex": "M", "position": 1 },
            { "id": "c2", "name": "N10D", "position": 2 },
        ],
        "courses": [{ "id": "k1", "stage_id": "s1", "course_name": "A", "iof_id": "7", "controls": ["61"], "category_ids": ["c1", "c2"] }],
        "competitors": [
            { "id": "a", "name": "Kiss Anna", "category_id": "c1", "si_card": "1001", "club": "Dornyay SE",
              "club_id": "10254" },
            { "id": "b", "name": "Svensk Bo", "category_id": "c1", "si_card": "1002", "club": "Stora Tuna OK",
              "country": "swe" },
            { "id": "e", "name": "Antal Csanád", "category_id": "c1", "si_card": "1003",
              "club": "Egyesületen kívüli", "club_id": "10134" },
        ],
        "start_list": [
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "a", "start_minute": 0 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "b", "start_minute": 1 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "e", "start_minute": 2 },
        ],
    });
    let punch = |control: &str, at: i64| json!({ "control": control, "timestamp": at });
    let reads = vec![
        json!({ "id": "r1", "card_number": "1001", "stage_id": "s1",
            "punches": [punch("START", ten), punch("61", ten + 10), punch("FINISH", ten + 500)] }),
        // Bo misses 61, and still took 600 seconds — 100 behind Anna, as OE writes it.
        json!({ "id": "r2", "card_number": "1002", "stage_id": "s1",
            "punches": [punch("START", ten + 60), punch("FINISH", ten + 660)] }),
    ];
    // The register knows Dornyay by its id, with OE's code; Stora Tuna it does not know.
    let clubs = json!({ "10254": "SDS Salgótarjáni Dornyay SE" });
    let xml = try_call_read(
        "export_results",
        data,
        reads,
        json!({ "stage_id": "s1", "register_clubs": clubs }),
    )
    .unwrap();
    let xml = xml.as_str().unwrap();
    let flat: String = xml.split_whitespace().collect();
    assert_eq!(xml.matches("<ClassResult>").count(), 2, "{xml}");
    assert!(
        xml.contains("<Name>SDS Salgótarjáni Dornyay SE</Name>")
            && xml.contains("<ShortName>SDS Salgótarjáni Dornyay SE</ShortName>"),
        "{xml}"
    );
    assert!(xml.contains("<Name>Stora Tuna OK</Name>"), "{xml}");
    // Clock times with their milliseconds, as OE writes them.
    assert!(
        flat.contains("<StartTime><Date>2026-11-22</Date><Time>10:00:00.000</Time>"),
        "{xml}"
    );
    let creator = format!("creator=\"steel by Dornyay SE - {}\"", env!("CARGO_PKG_VERSION"));
    assert!(xml.contains(&creator), "{xml}");
    assert!(
        flat.contains("<Classsex=\"M\"resultListMode=\"Default\"><Id>c1</Id><Name>F21</Name><ShortName>F21E</ShortName>"),
        "{xml}"
    );
    assert!(
        flat.contains("<ClassresultListMode=\"Default\"><Id>c2</Id><Name>N10D</Name><ShortName>N10D</ShortName></Class><Course><Id>7</Id><Name>A</Name>"),
        "{xml}"
    );
    assert!(
        flat.contains(
            "<ShortName>SDSSalgótarjániDornyaySE</ShortName><Countrycode=\"HUN\">HUN</Country></Organisation>"
        ),
        "{xml}"
    );
    assert!(flat.contains("<Countrycode=\"SWE\">SWE</Country>"), "{xml}");
    assert!(
        flat.contains("<Time>600</Time><TimeBehind>100</TimeBehind><Status>MissingPunch</Status>"),
        "{xml}"
    );
    // MTFSZ's "no club" is no organisation at all.
    assert_eq!(xml.matches("<PersonResult>").count(), 3, "{xml}");
    assert_eq!(xml.matches("<Organisation>").count(), 2, "{xml}");
    assert!(!xml.contains("kívüli") && !xml.contains("<Id>10134</Id>"), "{xml}");
}

/// **One round of several, with `standings`, goes out as OE's multi-day list**: everybody entered in the class, a
/// `Result` for each round so far — the earlier ones without splits — and the standings after
/// this round as its `OverallResult`, the class in the order of those standings. Somebody
/// never drawn into the round is `Inactive` in it; somebody who did not start missed every
/// control of the course.
#[test]
fn a_result_list_of_a_later_round_carries_the_earlier_ones_and_the_standings() {
    let (ten, two) = (10 * 3600, 14 * 3600);
    let data = json!({
        "stages": [
            { "id": "s1", "name": "Day 1", "day": 1, "date": "2026-11-21", "zero_time": "10:00" },
            { "id": "s2", "name": "Day 2", "day": 2, "date": "2026-11-22", "zero_time": "14:00" },
        ],
        "categories": [{ "id": "c1", "name": "F21" }],
        "courses": [
            { "id": "k1", "stage_id": "s1", "name": "A", "controls": ["61"], "category_ids": ["c1"] },
            { "id": "k2", "stage_id": "s2", "course_name": "B", "controls": ["71", "72"], "category_ids": ["c1"],
              "length_m": 4200, "climb_m": 120 },
        ],
        "competitors": [
            { "id": "a", "name": "Kiss Anna", "category_id": "c1", "si_card": "1001", "birth_year": "1990" },
            { "id": "b", "name": "Nagy Bea", "category_id": "c1", "si_card": "1002" },
            { "id": "c", "name": "Tóth Cili", "category_id": "c1", "si_card": "1003" },
            { "id": "d", "name": "Szabó Dóra", "category_id": "c1", "si_card": "1004" },
        ],
        "start_list": [
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "a", "start_minute": 0 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "b", "start_minute": 1 },
            { "stage_id": "s1", "category_id": "c1", "competitor_id": "c", "start_minute": 2 },
            { "stage_id": "s2", "category_id": "c1", "competitor_id": "a", "start_minute": 0 },
            { "stage_id": "s2", "category_id": "c1", "competitor_id": "b", "start_minute": 1 },
            { "stage_id": "s2", "category_id": "c1", "competitor_id": "c", "start_minute": 2 },
        ],
        "start_checks": [{ "stage_id": "s2", "competitor_id": "c", "status": "dns" }],
    });
    let punch = |control: &str, at: i64| json!({ "control": control, "timestamp": at });
    let run = |id: &str, card: &str, stage: &str, start: i64, controls: &[&str], took: i64| {
        let mut punches = vec![punch("START", start)];
        for (i, control) in controls.iter().enumerate() {
            punches.push(punch(control, start + 10 * (i as i64 + 1)));
        }
        punches.push(punch("FINISH", start + took));
        json!({ "id": id, "card_number": card, "stage_id": stage, "punches": punches })
    };
    let reads = vec![
        // Day one: Anna 500, Bea 400, Cili 600. Day two: Anna 300, Bea 600.
        run("r1", "1001", "s1", ten, &["61"], 500),
        run("r2", "1002", "s1", ten + 60, &["61"], 400),
        run("r3", "1003", "s1", ten + 120, &["61"], 600),
        run("r4", "1001", "s2", two, &["71", "72"], 300),
        run("r5", "1002", "s2", two + 60, &["71", "72"], 600),
    ];
    // **By default, the round alone**, as OE's own export of one day of Nógrád Nagydíj:
    // nobody's earlier rounds, no standings, nobody who was not drawn into it.
    let alone = try_call_read("export_results", data.clone(), reads.clone(), json!({ "stage_id": "s2" }))
        .unwrap();
    let alone = alone.as_str().unwrap();
    let flat: String = alone.split_whitespace().collect();
    assert_eq!(alone.matches("<PersonResult>").count(), 3, "{alone}");
    assert_eq!(alone.matches("<Result raceNumber=\"2\">").count(), 3, "{alone}");
    assert!(!alone.contains("raceNumber=\"1\"") && !alone.contains("OverallResult"), "{alone}");
    assert!(!alone.contains("Inactive") && !alone.contains("Dóra"), "{alone}");
    // The class as OE heads it, and the course it ran.
    assert!(
        flat.contains("<ClassResult><ClassresultListMode=\"Default\"><Id>c1</Id><Name>F21</Name><ShortName>F21</ShortName></Class><Course><Name>B</Name><Length>4200</Length><Climb>120</Climb><NumberOfControls>2</NumberOfControls></Course>"),
        "{alone}"
    );
    // Clock times on the venue's clock, as OE writes them: no offset.
    assert!(alone.contains("<StartTime>2026-11-22T14:00:00.000</StartTime>"), "{alone}");
    assert!(alone.contains("<FinishTime>2026-11-22T14:05:00.000</FinishTime>"), "{alone}");

    let xml = try_call_read("export_results", data, reads, json!({ "stage_id": "s2", "standings": true }))
        .unwrap();
    let xml = xml.as_str().unwrap();
    let squeezed: String = xml.split_whitespace().collect();

    // Only the race of the round on the event: one race of several.
    assert!(squeezed.contains("<Event><Name>FiveDays</Name><Race><RaceNumber>2</RaceNumber>"), "{xml}");
    // Everybody entered, Dóra as never drawn into either round.
    assert_eq!(xml.matches("<PersonResult>").count(), 4, "{xml}");
    assert_eq!(xml.matches("<Result raceNumber=\"1\">").count(), 4, "{xml}");
    assert_eq!(xml.matches("<Result raceNumber=\"2\">").count(), 4, "{xml}");
    assert_eq!(xml.matches("<Status>Inactive</Status>").count(), 2, "{xml}");
    // In the standings' order: Anna 800, Bea 1000, then the incomplete.
    let at = |name: &str| xml.find(name).unwrap();
    assert!(at("Anna") < at("Bea") && at("Bea") < at("Cili"), "{xml}");
    assert!(
        squeezed.contains("<OverallResult><Time>800</Time><TimeBehind>0</TimeBehind><Position>1</Position><Status>OK</Status></OverallResult>"),
        "{xml}"
    );
    assert!(
        squeezed.contains("<OverallResult><Time>1000</Time><TimeBehind>200</TimeBehind><Position>2</Position><Status>OK</Status></OverallResult>"),
        "{xml}"
    );
    assert_eq!(xml.matches("<Status>DidNotFinish</Status>").count(), 2, "{xml}");
    // Day one as it stood, with its own place and time behind, and no splits.
    let anna = &xml[at("Anna")..at("Bea")];
    let day_one = &anna[anna.find("raceNumber=\"1\"").unwrap()..anna.find("raceNumber=\"2\"").unwrap()];
    let day_one: String = day_one.split_whitespace().collect();
    assert!(day_one.contains("<Time>500</Time><TimeBehind>100</TimeBehind><Position>2</Position>"), "{day_one}");
    assert!(!day_one.contains("SplitTime"), "{day_one}");
    // Cili did not start day two: every control of its course missed.
    let cili = &xml[at("Cili")..];
    let cili: String = cili.split_whitespace().collect();
    assert!(
        cili.contains("<Status>DidNotStart</Status><OverallResult><Status>DidNotFinish</Status></OverallResult><SplitTimestatus=\"Missing\"><ControlCode>71</ControlCode></SplitTime><SplitTimestatus=\"Missing\"><ControlCode>72</ControlCode></SplitTime>"),
        "{cili}"
    );
    // A birth year as the schema's date, the way OE writes one.
    assert!(xml.contains("<BirthDate>1990-01-01</BirthDate>"), "{xml}");
}

/// An e-nevezes entry list of the people given, `(entry id, family, given, card, class)`.
fn entry_list(people: &[(&str, &str, &str, &str, &str)]) -> String {
    let entries: String = people
        .iter()
        .map(|(id, family, given, card, class)| {
            let card = if card.is_empty() { String::new() } else { format!("<ControlCard>{card}</ControlCard>") };
            format!(
                "<PersonEntry><Id>{id}</Id><Person><Name><Family>{family}</Family><Given>{given}</Given></Name></Person>\
                 <Organisation><Name>Dornyay SE</Name></Organisation>{card}<Class><Name>{class}</Name></Class></PersonEntry>"
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><EntryList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0" creator="https://www.e-nevezes.hu"><Event><Name>Salgó Kupa</Name></Event>{entries}</EntryList>"#
    )
}

/// A drawn event: Anna and Bea in F21B and two vacant places there, minute 9 before minute 5
/// in the store; one vacant place in F35B; Cili in the free-start N, with a spare map.
fn drawn_with_vacancies() -> Value {
    let person = |id: &str, entry: &str, family: &str, given: &str, card: &str, class: &str, bib: &str| {
        json!({ "id": id, "entry_id": entry, "last_name": family, "first_name": given,
                "name": format!("{family} {given}"), "si_card": card, "club": "Dornyay SE",
                "category_id": class, "bib": bib })
    };
    let place = |id: &str, class: &str, bib: &str| json!({ "id": id, "category_id": class, "vacant": true, "bib": bib });
    let start = |who: &str, class: &str, minute: i64| {
        json!({ "id": format!("st-{who}"), "stage_id": "s1", "category_id": class, "competitor_id": who, "start_minute": minute })
    };
    json!({
        "stages": [{ "id": "s1", "day": 1, "date": "2026-11-22", "zero_time": "11:00" }],
        "categories": [
            { "id": "f21", "name": "F21B" }, { "id": "f35", "name": "F35B" },
            { "id": "n", "name": "N", "free_start": true },
        ],
        "competitors": [
            person("anna", "1", "Kiss", "Anna", "1001", "f21", "100"),
            person("bea", "2", "Nagy", "Bea", "1002", "f21", "101"),
            person("cili", "3", "Tóth", "Cili", "1003", "n", ""),
            place("late", "f21", "103"),
            place("early", "f21", "102"),
            place("f35-place", "f35", "110"),
            place("map", "n", ""),
        ],
        "start_list": [
            start("anna", "f21", 1), start("bea", "f21", 3),
            start("late", "f21", 9), start("early", "f21", 5), start("f35-place", "f35", 2),
        ],
    })
}

/// **After the draw, somebody the portal entered late takes a vacant place of their class** —
/// the earliest one, with its start minute and bib — rather than arriving with neither; a
/// changed card is updated as before.
#[test]
fn a_late_entry_takes_the_first_vacant_place_of_its_class() {
    let xml = entry_list(&[
        ("1", "Kiss", "Anna", "2001", "F21B"),
        ("2", "Nagy", "Bea", "1002", "F21B"),
        ("3", "Tóth", "Cili", "1003", "N"),
        ("4", "Szabó", "Dóra", "1004", "F21B"),
        ("5", "Varga", "Ede", "", "N"),
    ]);
    let plan = try_call("import_entries", drawn_with_vacancies(), json!({ "xml": xml })).unwrap();
    assert_eq!(plan["create"], json!([]), "{plan}");
    assert_eq!(plan["filled"], 2, "{plan}");
    let update = plan["update"].as_array().unwrap();
    let to = |id: &str| update.iter().find(|u| u["id"] == id).unwrap_or_else(|| panic!("{id}: {plan}"));
    assert_eq!(to("anna")["changes"], json!({ "si_card": "2001" }));
    // Minute 5 before minute 9, whichever the store held first.
    assert_eq!(to("early")["changes"]["last_name"], "Szabó");
    assert_eq!(to("early")["changes"]["si_card"], "1004");
    assert_eq!(to("early")["changes"]["vacant"], false);
    // A free-start class's spare map is a vacant place too.
    assert_eq!(to("map")["changes"]["last_name"], "Varga");
    assert!(update.iter().all(|u| u["id"] != "late"), "{plan}");
}

/// **Somebody the portal moved to another class takes a vacant place there, and leaves theirs
/// vacant** — the start minute and bib that go with the class they now run.
#[test]
fn a_class_change_after_the_draw_moves_into_a_vacant_place_and_leaves_one() {
    let xml = entry_list(&[
        ("1", "Kiss", "Anna", "1001", "F35B"),
        ("2", "Nagy", "Bea", "1002", "F21B"),
        ("3", "Tóth", "Cili", "1003", "N"),
    ]);
    let plan = try_call("import_entries", drawn_with_vacancies(), json!({ "xml": xml })).unwrap();
    assert_eq!(plan["moved"], 1, "{plan}");
    assert_eq!(
        plan["replace"],
        json!([{ "id": "anna", "category_id": "f21", "bib": "100", "vacant": true }]),
        "{plan}"
    );
    let update = plan["update"].as_array().unwrap();
    assert_eq!(update.len(), 1, "{plan}");
    assert_eq!(update[0]["id"], "f35-place");
    let person = &update[0]["changes"];
    assert_eq!((&person["last_name"], &person["si_card"], &person["entry_id"]), (&json!("Kiss"), &json!("1001"), &json!("1")));
    assert_eq!(person["vacant"], false);
    assert!(person.get("bib").is_none() && person.get("category_id").is_none(), "the place's own: {person}");
}

/// **Nobody fits, nothing is imported.** A late entry with no start is a problem at the start,
/// so a file with somebody no vacant place is left for is refused whole, naming them.
#[test]
fn an_entry_with_no_vacant_place_left_refuses_the_whole_import() {
    let xml = entry_list(&[
        ("4", "Szabó", "Dóra", "1004", "F35B"),
        ("5", "Varga", "Ede", "1005", "F35B"),
        ("6", "Fekete", "Feri", "1006", "M99"),
    ]);
    let error = try_call("import_entries", drawn_with_vacancies(), json!({ "xml": xml })).unwrap_err().to_string();
    assert!(error.contains("Varga Ede (F35B)") && error.contains("Fekete Feri (M99)"), "{error}");
    assert!(!error.contains("Szabó"), "{error}");
}

/// **A card passed on is not its old holder coming back.** A newcomer carrying a card somebody
/// else entered with, under an entry id of their own, is a newcomer; and a card the file
/// leaves out stays what the desk made it.
#[test]
fn a_card_passed_on_does_not_rename_its_old_holder_and_an_empty_field_clears_nothing() {
    let xml = entry_list(&[
        ("1", "Kiss", "Anna", "", "F21B"),
        ("2", "Nagy", "Bea", "1002", "F21B"),
        ("3", "Tóth", "Cili", "1003", "N"),
        ("9", "Új", "Gergő", "1002", "F21B"),
    ]);
    let plan = try_call("import_entries", drawn_with_vacancies(), json!({ "xml": xml })).unwrap();
    let update = plan["update"].as_array().unwrap();
    assert!(update.iter().all(|u| u["id"] != "anna" && u["id"] != "bea"), "{plan}");
    assert_eq!(update.len(), 1, "{plan}");
    assert_eq!(update[0]["id"], "early");
    assert_eq!(update[0]["changes"]["last_name"], "Új");
}

/// Before any vacant place exists, an entry list adds people as it always did.
#[test]
fn without_vacant_places_a_late_entry_is_simply_added() {
    let mut data = drawn_with_vacancies();
    data["competitors"] = json!(data["competitors"].as_array().unwrap().iter().filter(|c| c["vacant"] != true).cloned().collect::<Vec<_>>());
    let xml = entry_list(&[("4", "Szabó", "Dóra", "1004", "F21B")]);
    let plan = try_call("import_entries", data, json!({ "xml": xml })).unwrap();
    assert_eq!(plan["create"][0]["last_name"], "Szabó", "{plan}");
    assert_eq!(plan["filled"], 0);
}

/// **A one-round race takes the better run.** With second runs allowed and nobody stamping a
/// round on the reads (the desk only stamps one it was asked to choose, and with one round
/// there is no choice), the second, faster run is that round's — not "day two's", which does
/// not exist. It used to be dropped, so going out again for a better time changed nothing.
#[test]
fn a_one_round_race_takes_the_better_of_two_unstamped_runs() {
    let data = json!({
        "stages": [{ "id": "only", "name": "Day", "day": 1, "several_runs": true }],
        "categories": [{ "id": "c", "name": "C", "free_start": true }],
        "courses": [{ "id": "k", "stage_id": "only", "controls": ["31", "32"], "category_ids": ["c"] }],
        "competitors": [{ "id": "p", "name": "Illés Ádám", "category_id": "c" }],
    });
    let run = |id: &str, start: i64, seconds: i64| {
        json!({ "id": id, "card_number": "2090003", "competitor_id": "p", "punches": [
            { "control": "START", "timestamp": start },
            { "control": "31", "timestamp": start + 60 },
            { "control": "32", "timestamp": start + 120 },
            { "control": "FINISH", "timestamp": start + seconds },
        ] })
    };
    let reads = vec![run("first", 36_000, 719), run("again", 37_200, 610)];
    let rows = try_call_read("compute_stage", data, reads, json!({ "stage_id": "only" })).unwrap();
    let row = &rows.as_array().unwrap()[0];
    assert_eq!(row["status"], "OK");
    assert_eq!(row["elapsed_seconds"], 610, "{row}");
    assert_eq!(row["readout_id"], "again");
}

/// A refusal about one box says which, so a form can put the sentence beside it; one about the
/// document as a whole says none.
#[test]
fn a_refusal_names_the_field_it_is_about() {
    let field = |collection: &str, doc: Value| {
        let mut doc = doc;
        MULTIDAY.validate(collection, &mut doc).unwrap_err().field
    };
    assert_eq!(field("stages", json!({ "name": "" })).as_deref(), Some("name"));
    assert_eq!(field("stages", json!({ "name": "Long", "zero_time": "2pm" })).as_deref(), Some("zero_time"));
    assert_eq!(
        field("competitors", json!({ "last_name": "", "first_name": "", "category_id": "c" })).as_deref(),
        Some("last_name"),
    );
    assert_eq!(field("competitors", json!({ "name": "A" })).as_deref(), Some("category_id"));
    assert_eq!(field("start_checks", json!({ "stage_id": "s" })), None);
}

/// A world ranking event's results: by IOF id, nobody without one, and nothing MTFSZ's list needs
/// and the IOF's refuses.
#[test]
fn a_world_ranking_list_is_by_iof_id_alone() {
    let ten = 10 * 3600;
    let starts: Vec<Value> = [("a", "c1"), ("b", "c1"), ("c", "c1"), ("d", "c2")]
        .iter()
        .enumerate()
        .map(|(i, (who, class))| json!({ "stage_id": "s1", "category_id": class, "competitor_id": who, "start_minute": i }))
        .collect();
    let data = json!({
        "stages": [{ "id": "s1", "name": "Nap 1", "date": "2027-05-01", "zero_time": "10:00" },
                   { "id": "s2", "name": "Nap 2", "date": "2027-05-02", "zero_time": "10:00" }],
        "categories": [{ "id": "c1", "name": "N21E", "sex": "F" }, { "id": "c2", "name": "N35A" }],
        "courses": [{ "id": "k", "stage_id": "s1", "category_ids": ["c1", "c2"], "controls": ["61"] }],
        "competitors": [
            { "id": "a", "last_name": "Kiss", "first_name": "Anna", "category_id": "c1", "si_card": "1001", "club": "Dornyay SE",
              "person_id": "7870417AB", "iof_id": "6770", "email": "anna@example.com", "birth_date": "1999-02-03" },
            { "id": "b", "last_name": "Nagy", "first_name": "Bea", "category_id": "c1", "si_card": "1002", "club": "X", "person_id": "1" },
            { "id": "c", "last_name": "Svensk", "first_name": "Eva", "category_id": "c1", "si_card": "1003", "club": "Stora Tuna OK", "country": "swe", "iof_id": "99" },
            { "id": "d", "last_name": "Szűcs", "first_name": "Dóra", "category_id": "c2", "si_card": "1004", "iof_id": "5" },
        ],
        "start_list": starts,
    });
    let reads: Vec<Value> = [("1001", 0, 700), ("1002", 1, 600), ("1003", 2, 800), ("1004", 3, 900)]
        .iter()
        .map(|(card, minute, took)| {
            let start = ten + minute * 60;
            json!({ "id": format!("r{card}"), "card_number": card, "stage_id": "s1", "punches": [
                { "control": "START", "timestamp": start }, { "control": "61", "timestamp": start + 60 }, { "control": "FINISH", "timestamp": start + took }] })
        })
        .collect();
    let xml = try_call_read("export_world_ranking", data, reads, json!({ "stage_id": "s1", "classes": [{ "category_id": "c1", "name": "W21E" }] })).unwrap();
    let xml = xml.as_str().unwrap();
    assert_eq!(xml.matches("<PersonResult>").count(), 2, "Bea has no IOF id and N35A is not asked for: {xml}");
    assert!(xml.contains(r#"<Id type="IOF">6770</Id>"#) && xml.contains(r#"<Id type="IOF">99</Id>"#), "{xml}");
    assert!(xml.contains("<Name>W21E</Name>") && xml.contains(r#"status="Complete""#), "{xml}");
    assert!(xml.contains("<Position>2</Position>") && !xml.contains("<Position>1</Position>"), "the places of the race: {xml}");
    for kept_back in ["7870417AB", "example.com", "1999", "raceNumber", "RaceNumber", "resultListMode"] {
        assert!(!xml.contains(kept_back), "{kept_back}: {xml}");
    }
    assert!(xml.contains("<StartTime>2027-05-01T10:00:00.000+02:00</StartTime>"), "{xml}");
}
