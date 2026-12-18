//! The acceptance test for the whole exercise.
//!
//! `GET /metrics` on the demo race, before any of this started:
//!
//! ```text
//! steel_plugin_call_seconds_sum{plugin="mikrosprint",function="public_view"}    470.0
//! steel_plugin_call_seconds_count{plugin="mikrosprint",function="public_view"}    5
//! steel_plugin_call_documents_sum{plugin="mikrosprint",function="public_view"} 18965
//! ```
//!
//! **94 seconds a call, 3,793 documents handed over each time**, to draw fifty rows. That
//! was not a slow script; it was the shape of the contract — every call materialised the
//! whole event as Rhai values, the script walked all of it, and the answer was converted
//! back.
//!
//! This builds a race that size, two stages read, and times the same call. The bound is deliberately loose — this runs in a debug build on whatever machine
//! happens to be free, and a test that fails when a laptop is busy is a test people delete.
//! What it is guarding against is not a millisecond, it is a return to the old order of
//! magnitude.

use std::time::Instant;

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

/// About what the demo race held: 3,793 documents across the collections and the cards.
const ENTRIES: i64 = 1_900;

/// A ceiling three orders of magnitude under the ninety-four seconds this replaces.
const BUDGET_MS: u128 = 2_000;

fn call(function: &str, input: Value, data: &Collections, readouts: &[Value]) -> Value {
    let event = EventRef {
        id: "e".into(),
        name: "Demo".into(),
        slug: "demo".into(),
        schema: Some("individual".into()),
    };
    let config = serde_json::Map::new();
    let request =
        Request { event: &event, config: &config, input: &input, data, readouts };
    MULTIDAY
        .compute(function, &request)
        .unwrap_or_else(|e| panic!("{function} failed: {e}"))
}

/// Four classes, a field, two stages of one day, and both of them read for everybody.
fn demo_race() -> (Collections, Vec<Value>) {
    let controls: Vec<String> = (31..51).map(|c: i64| c.to_string()).collect();
    let mut data = Collections::new();
    data.insert("stages", ["q", "f"].iter().enumerate().map(|(i, id)| json!({ "id": id, "name": id, "date": "2026-08-19", "day": i + 1, "zero_time": "10:00", "counts": true })).collect());
    data.insert("categories", (0..4).map(|i| json!({ "id": format!("cat-{i}"), "name": format!("Class {i}"), "position": i })).collect());
    data.insert("courses", ["q", "f"].iter().enumerate().map(|(i, id)| json!({ "id": format!("k-{id}"), "stage_id": id, "number": i + 1, "category_ids": ["cat-0", "cat-1", "cat-2", "cat-3"], "controls": controls })).collect());
    data.insert(
        "competitors",
        (0..ENTRIES).map(|i| json!({ "id": format!("runner-{i}"), "name": format!("Runner {i}"), "category_id": format!("cat-{}", i % 4), "si_card": (8_000_000 + i).to_string() })).collect(),
    );
    let mut readouts = Vec::new();
    for (nth, stage) in ["q", "f"].iter().enumerate() {
        for i in 0..ENTRIES {
            let start = 36_000 + nth as i64 * 7_200 + i;
            let mut punches = vec![json!({ "control": "START", "timestamp": start })];
            punches.extend(controls.iter().enumerate().map(|(k, c)| json!({ "control": c, "timestamp": start + 15 * (k as i64 + 1) })));
            punches.push(json!({ "control": "FINISH", "timestamp": start + 320 + i % 97 }));
            readouts.push(json!({ "id": format!("{stage}-{i}"), "stage_id": stage, "card_number": (8_000_000 + i).to_string(), "punches": punches }));
        }
    }
    (data, readouts)
}

#[test]
fn the_public_view_of_a_full_race_comes_back_in_milliseconds() {
    let (data, readouts) = demo_race();
    let documents = data.get("categories").len() + data.get("competitors").len() + readouts.len();
    assert!(
        documents > 3_000,
        "the point is to measure a race the size of the one that took ninety-four seconds, \
         and this one is only {documents} documents",
    );

    // The overall is the worst of the three: it works both stages out and adds them up.
    for (stage, of) in [("stage_results", "q"), ("stage_results", "f"), ("overall", "")] {
        let started = Instant::now();
        let view = call("public_view", json!({ "stage": stage, "stage_id": of, "splits": true }), &data, &readouts);
        let elapsed = started.elapsed();
        let rows = view["rows"].as_array().map(Vec::len).unwrap_or(0);
        println!(
            "{stage}: {documents} documents, {rows} rows, {} ms",
            elapsed.as_millis()
        );
        assert_eq!(rows, data.get("competitors").len(), "{stage} lost rows");
        assert!(
            elapsed.as_millis() < BUDGET_MS,
            "{stage} took {} ms over {documents} documents; the budget is {BUDGET_MS} ms",
            elapsed.as_millis(),
        );
    }
}
