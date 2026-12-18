//! Start lists as a championship's rules ask for them, drawn through the format's own door.

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

fn call(function: &str, data: &Value, config: Value, input: Value) -> Value {
    let event = EventRef { id: "e".into(), name: "Draw".into(), slug: "draw".into(), schema: Some("individual".into()) };
    let config = config.as_object().cloned().unwrap();
    let data: Collections =
        data.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap())).collect();
    MULTIDAY
        .compute(function, &Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] })
        .unwrap()
}

/// F35 and F40 on one course and one start row; the clubs of the two classes overlap.
fn shared_course() -> Value {
    let class = |class: &str, clubs: &str| -> Vec<Value> {
        clubs
            .chars()
            .enumerate()
            .map(|(i, club)| json!({ "id": format!("{class}{i}"), "name": format!("{class}{i}"), "category_id": class, "club": club.to_string() }))
            .collect()
    };
    let mut people = class("f35", "aaabbcd");
    people.extend(class("f40", "aabbcc"));
    json!({
        "stages": [{ "id": "s1", "name": "Long", "date": "2027-05-01", "zero_time": "10:00" }],
        "categories": [{ "id": "f35", "name": "F35" }, { "id": "f40", "name": "F40" }],
        "courses": [{ "id": "k", "stage_id": "s1", "category_ids": ["f35", "f40"], "controls": ["31"] }],
        "start_rows": [{ "id": "r", "stage_id": "s1", "number": "1", "offset_minutes": 0, "interval_minutes": 2, "category_ids": ["f35", "f40"] }],
        "competitors": people, "start_list": [], "club_links": [], "stage_results": []
    })
}

fn drawn(data: &Value, config: Value, input: Value) -> Vec<Value> {
    let mut input = input;
    input["stage_id"] = json!("s1");
    let answer = call("generate_stage_start_list", data, config, input);
    let rows = answer.as_array().or_else(|| answer["operations"].as_array()).expect("a plan");
    let mut rows: Vec<Value> = rows
        .iter()
        .map(|row| row.get("doc").cloned().unwrap_or_else(|| row.clone()))
        .filter(|row| !row["start_minute"].is_null())
        .collect();
    rows.sort_by_key(|r| r["start_minute"].as_i64());
    rows
}

fn checked(data: &Value, config: Value, rows: &[Value]) -> Value {
    let mut data = data.clone();
    data["start_list"] = json!(rows);
    call("check_start_list", &data, config, json!({ "stage_id": "s1" }))
}

#[test]
fn club_mates_are_apart_over_the_classes_sharing_a_course() {
    let data = shared_course();
    for seed in 1..60 {
        let rows = drawn(&data, json!({ "draw_seed": seed }), json!({}));
        assert_eq!(rows.len(), 13);
        assert_eq!(checked(&data, json!({}), &rows)["together"], json!([]), "seed {seed}");
        let last_of_35 = rows.iter().rposition(|r| r["category_id"] == "f35").unwrap();
        assert_eq!(last_of_35, 6, "the classes still follow one another");
    }
    // As the draw has them, where the race says so.
    let left: usize = (1..60)
        .map(|seed| {
            let rows = drawn(&data, json!({ "draw_seed": seed, "separate_clubs": "none" }), json!({}));
            checked(&data, json!({}), &rows)["together"].as_array().unwrap().len()
        })
        .sum();
    assert!(left > 0);
}

#[test]
fn a_linked_club_counts_as_the_other() {
    let mut data = shared_course();
    data["club_links"] = json!([{ "id": "l", "clubs": ["C", "d"] }]);
    for seed in 1..30 {
        let rows = drawn(&data, json!({ "draw_seed": seed }), json!({}));
        assert_eq!(checked(&data, json!({}), &rows)["together"], json!([]));
    }
}

#[test]
fn a_club_starts_inside_one_time_block() {
    let data = shared_course();
    let rows = drawn(&data, json!({}), json!({ "blocks": 2 }));
    assert_eq!(rows.len(), 13);
    let club = |row: &Value| {
        data["competitors"].as_array().unwrap().iter().find(|c| c["id"] == row["competitor_id"]).unwrap()["club"].clone()
    };
    let mut spans: std::collections::BTreeMap<String, (i64, i64)> = Default::default();
    for row in &rows {
        let at = row["start_minute"].as_i64().unwrap();
        let span = spans.entry(club(row).to_string()).or_insert((at, at));
        *span = (span.0.min(at), span.1.max(at));
    }
    // Every club is wholly before or wholly after the moment one block becomes the other.
    let cut = (0..26).find(|m| spans.values().all(|(a, b)| b < m || a >= m) && spans.values().any(|(_, b)| b < m));
    assert!(cut.is_some_and(|m| m > 6), "{spans:?}");
}

#[test]
fn an_interval_shorter_than_the_rules_is_named() {
    let data = shared_course();
    let rows = drawn(&data, json!({}), json!({}));
    let championship = json!({ "rules": "mtfsz_championship_2026", "distance": "long" });
    let short = checked(&data, championship, &rows)["short"].clone();
    assert_eq!(short[0], json!({ "class": "F35", "interval": 2, "minimum": 4 }));
    assert_eq!(checked(&data, json!({ "rules": "mtfsz_ranked_2026", "distance": "long" }), &rows)["short"], json!([]));
    assert_eq!(checked(&data, json!({}), &rows)["short"], json!([]), "nothing said of the distance");
}

#[test]
fn a_race_by_its_own_rules_is_measured_by_none() {
    let data = shared_course();
    let mut rows = drawn(&data, json!({}), json!({}));
    for (i, row) in rows.iter_mut().enumerate() {
        row["start_minute"] = json!(i);
    }
    let found = |rules: &str| checked(&data, json!({ "rules": rules, "distance": "long" }), &rows);
    assert_eq!(found("club")["short"], json!([]));
    assert_eq!(found("mtfsz_ranked_2026")["rules"], "MTFSZ 2026");
    assert!(!found("mtfsz_ranked_2026")["short"].as_array().unwrap().is_empty());
}

#[test]
fn a_ranking_is_matched_by_id_then_by_name() {
    let data = json!({ "competitors": [
        { "id": "a", "name": "Kovács Ádám", "register_id": "X1" },
        { "id": "b", "name": "Nagy Béla", "birth_year": "1990" },
        { "id": "c", "name": "Nagy Béla", "birth_year": "2004" }
    ] });
    let read = |text: &str| call("read_ranking", &data, json!({}), json!({ "text": text }));
    let found = read("Hely;Név;Szül. év\n1.;Nagy Béla;2004\n2.;KOVACS ADAM;1988\n3.;Senki Sándor;1970\n");
    let ranked: Vec<(String, i64)> =
        found["ranked"].as_array().unwrap().iter().map(|r| (r["id"].as_str().unwrap().into(), r["rank"].as_i64().unwrap())).collect();
    assert_eq!(ranked, [("c".to_owned(), 1), ("a".to_owned(), 2)]);
    assert_eq!(found["unknown"], 1);
    assert_eq!(read("Rank\tName\tId\n7\tsomebody else\tX1\n")["ranked"][0], json!({ "id": "a", "name": "Kovács Ádám", "rank": 7 }));
}

#[test]
fn a_mass_start_deals_the_variations_evenly_and_club_mates_different_ones() {
    let mut data = shared_course();
    data["courses"][0]["notation"] = json!("31 [A: 32; B: 33; C: 34] 35");
    data["courses"][0]["controls"] = json!(["31", "32", "35"]);
    data["start_rows"][0]["interval_minutes"] = json!(0);
    let rows = drawn(&data, json!({}), json!({}));
    let club = |row: &Value| data["competitors"].as_array().unwrap().iter().find(|c| c["id"] == row["competitor_id"]).unwrap()["club"].clone();
    let mut by_club: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    let mut count: std::collections::BTreeMap<String, usize> = Default::default();
    for row in &rows {
        let variation = row["variation"].as_str().expect("a variation").to_owned();
        *count.entry(variation.clone()).or_default() += 1;
        by_club.entry(club(row).to_string()).or_default().push(variation);
    }
    assert_eq!(count.len(), 3);
    assert!(count.values().max().unwrap() - count.values().min().unwrap() <= 1, "{count:?}");
    for (club, mut held) in by_club {
        let n = held.len();
        held.sort();
        held.dedup();
        assert!(held.len() >= n.min(3), "{club}: {held:?} for {n}");
    }
}
