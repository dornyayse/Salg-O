//! Whose result a race is, where it is a team's: added up, collected together, or run in legs.

use serde_json::{Map, Value, json};
use steel_formats::{Collections, EventRef, Request, multiday::{stage, teams}};

const Z: i64 = 10 * 3600;

/// Two teams of two, `a1 a2` and `b1 b2`, on `notation`. A read is (runner, start, finish, controls).
fn race(form: &str, notation: &str, round: Value, reads: &[(&str, i64, i64, &[&str])]) -> Vec<Value> {
    let mut day = json!({ "id": "d", "name": "Nap", "date": "2027-05-01", "zero_time": "10:00" });
    for (key, value) in round.as_object().unwrap() {
        day[key] = value.clone();
    }
    let people: Vec<Value> = ["a1", "a2", "b1", "b2"]
        .iter()
        .enumerate()
        .map(|(i, id)| json!({ "id": id, "name": id, "category_id": "f21", "team_id": &id[..1], "team_place": i % 2 + 1, "si_card": (100 + i).to_string() }))
        .collect();
    let data = json!({
        "stages": [day],
        "categories": [{ "id": "f21", "name": "F21" }],
        "teams": [{ "id": "a", "name": "A", "category_id": "f21" }, { "id": "b", "name": "B", "category_id": "f21" }],
        "courses": [{ "id": "k", "stage_id": "d", "number": 1, "category_ids": ["f21"], "notation": notation, "controls": ["31", "32"] }],
        "competitors": people, "start_list": [], "start_rows": [], "stage_results": []
    });
    let readouts: Vec<Value> = reads
        .iter()
        .map(|(who, start, finish, controls)| {
            let card = 100 + ["a1", "a2", "b1", "b2"].iter().position(|p| p == who).unwrap();
            let mut punches = vec![json!({ "control": "START", "timestamp": Z + start })];
            punches.extend(controls.iter().enumerate().map(|(i, c)| json!({ "control": c, "timestamp": Z + start + 10 * (i as i64 + 1) })));
            punches.push(json!({ "control": "FINISH", "timestamp": Z + finish }));
            json!({ "id": format!("r{who}"), "stage_id": "d", "card_number": card.to_string(), "read_at": "2027-05-01T11:00:00Z", "punches": punches })
        })
        .collect();
    let config: Map<String, Value> = json!({ "use_teams": form, "team_size": 2 }).as_object().unwrap().clone();
    let event = EventRef { id: "e".into(), name: "E".into(), slug: "e".into(), schema: Some("individual".into()) };
    let data: Collections = data.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap())).collect();
    let input = json!({});
    let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &readouts };
    let round = &request.data.get("stages")[0];
    teams::team_rows(&request, round, &stage::compute_stage_rows(&request, round))
}

fn team<'a>(rows: &'a [Value], id: &str) -> &'a Value {
    rows.iter().find(|t| t["id"] == id).unwrap()
}

const ALL: &[&str] = &["31", "32"];

#[test]
fn times_are_added_up_and_one_bad_run_is_the_teams() {
    let reads = [("a1", 0, 600, ALL), ("a2", 60, 760, ALL), ("b1", 0, 500, ALL), ("b2", 60, 560, &["31"][..])];
    let rows = race("sum", "31 32", json!({}), &reads);
    assert_eq!((&team(&rows, "a")["time_seconds"], &team(&rows, "a")["place"]), (&json!(1300), &json!(1)));
    assert_eq!((&team(&rows, "b")["status"], &team(&rows, "b")["place"]), (&json!("MP"), &Value::Null));
}

#[test]
fn a_collecting_team_is_its_last_one_home_and_owes_every_control() {
    let reads = [
        ("a1", 0, 600, &["31", "40"][..]), ("a2", 0, 700, &["31", "41"][..]),
        ("b1", 0, 500, &["31", "40"][..]), ("b2", 0, 510, &["31", "40"][..]),
    ];
    let rows = race("collect", "[(31) 40 41]", json!({}), &reads);
    assert_eq!((&team(&rows, "a")["time_seconds"], &team(&rows, "a")["status"]), (&json!(700), &json!("OK")), "{rows:#?}");
    assert_eq!((&team(&rows, "b")["status"], &team(&rows, "b")["missing"]), (&json!("MP"), &json!(["41"])));
}

#[test]
fn a_leg_begins_where_the_one_before_finished() {
    let reads = [("a1", 0, 600, ALL), ("a2", 900, 1500, ALL), ("b1", 0, 700, ALL), ("b2", 700, 1400, ALL)];
    let rows = race("relay", "31 32", json!({}), &reads);
    // a2's own card says 900, and the clock ran from 600.
    let a = team(&rows, "a");
    assert_eq!((&a["time_seconds"], &a["members"][1]["time_seconds"]), (&json!(1500), &json!(900)));
    assert_eq!((&team(&rows, "b")["place"], &team(&rows, "b")["members"][0]["after_place"]), (&json!(1), &json!(2)));
}

#[test]
fn a_restarted_team_is_placed_after_those_that_changed_over() {
    let reads = [("a1", 0, 600, ALL), ("a2", 600, 1900, ALL), ("b1", 0, 1300, ALL), ("b2", 1200, 1400, ALL)];
    let rows = race("relay", "31 32", json!({ "restart": "yes", "restart_time": "10:20" }), &reads);
    let b = team(&rows, "b");
    // 1300 and 200: the legs added up, quicker than A, and still behind it.
    assert_eq!((&b["time_seconds"], &b["place"], &b["restarted"]), (&json!(1500), &json!(2), &json!(true)));
    assert_eq!(team(&rows, "a")["place"], 1);
}

/// Calls a function over `data`, with teams of three.
fn call(function: &str, data: Value, config: Value, input: Value) -> Value {
    use steel_formats::Format;
    let event = EventRef { id: "e".into(), name: "E".into(), slug: "e".into(), schema: Some("individual".into()) };
    let data: Collections = data.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap())).collect();
    let config = config.as_object().unwrap().clone();
    steel_formats::multiday::MULTIDAY
        .compute(function, &Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] })
        .unwrap()
}

fn club_entries(clubs: &[(&str, usize)]) -> Vec<Value> {
    let mut out = Vec::new();
    for (club, count) in clubs {
        for i in 0..*count {
            out.push(json!({ "id": format!("{club}{i}"), "name": format!("{club} {i}"), "club": club, "category_id": "f21", "birth_year": "1990" }));
        }
    }
    out
}

#[test]
fn clubs_make_as_many_full_teams_as_they_have_runners_for() {
    let data = json!({ "stages": [{ "id": "d", "date": "2027-05-01" }], "categories": [{ "id": "f21", "name": "F21" }], "teams": [],
                       "competitors": club_entries(&[("DSE", 7), ("PVS", 3), ("SPA", 2)]) });
    let plan = call("make_teams", data, json!({ "use_teams": "sum", "team_size": 3 }), json!({}));
    let names: Vec<&str> = plan["operations"].as_array().unwrap().iter().filter(|o| o["op"] == "create").map(|o| o["doc"]["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["DSE 1", "DSE 2", "PVS"]);
    assert_eq!(plan["left"], 3, "one of DSE, and SPA's two");
}

#[test]
fn places_with_courses_of_their_own_are_categories_of_their_own() {
    let people: Vec<Value> = ["a", "b", "c"]
        .iter()
        .enumerate()
        .map(|(i, id)| json!({ "id": id, "name": id, "category_id": "f21", "team_id": "t", "team_place": i + 1, "birth_year": (1990 + i).to_string() }))
        .collect();
    let data = json!({ "stages": [{ "id": "d", "date": "2027-05-01" }], "teams": [{ "id": "t", "name": "T", "category_id": "f21" }],
                       "categories": [{ "id": "f21", "name": "F21", "min_age_sum": 120, "place_rules": ["21", "40", "N"] }], "competitors": people });
    let config = json!({ "use_teams": "sum", "team_size": 3, "team_courses": "own" });
    let plan = call("place_members", data.clone(), config.clone(), json!({}));
    let made: Vec<&str> = plan["operations"].as_array().unwrap().iter().filter(|o| o["op"] == "create").map(|o| o["doc"]["name"].as_str().unwrap()).collect();
    assert_eq!(made, ["F21-1", "F21-2", "F21-3"]);
    let checked = call("check_teams", data, config, json!({}));
    let said: Vec<&str> = checked["teams"][0]["notes"].as_array().unwrap().iter().map(|n| n["message"].as_str().unwrap()).collect();
    assert_eq!(said, ["the ages add up to {sum}, and at least {least} is needed", "{name} is too young for the place: {age}, at least {least}"]);
    assert_eq!(checked["to_place"], 6, "three categories and three runners");
}

#[test]
fn a_mixed_team_has_a_woman_and_a_womens_team_no_man() {
    let notes = |category: &str, sexes: [&str; 3]| -> Vec<String> {
        let docs: Vec<Value> = steel_formats::multiday::rules::championship_documents(if category.starts_with('V') { "orvb" } else { "ocsb" }, &[])
            .into_iter().filter(|(to, _)| *to == "categories").map(|(_, d)| d).collect();
        let class = docs.iter().find(|c| c["name"] == category).unwrap()["id"].clone();
        let people: Vec<Value> = sexes.iter().enumerate()
            .map(|(i, sex)| json!({ "id": i.to_string(), "name": format!("R{i}"), "category_id": class, "team_id": "t", "team_place": i + 1, "birth_year": "1975", "sex": sex })).collect();
        let data = json!({ "stages": [{ "id": "d", "date": "2027-05-01" }], "teams": [{ "id": "t", "name": "T", "category_id": class }], "categories": docs, "competitors": people });
        let checked = call("check_teams", data, json!({ "use_teams": "relay", "team_size": 3 }), json!({}));
        checked["teams"][0]["notes"].as_array().unwrap().iter().map(|n| n["message"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(notes("V135A", ["M", "M", "M"]), ["at least {least} of the team has to be a woman"]);
    assert!(notes("V135A", ["M", "F", "M"]).is_empty() && notes("V135A", ["F", "F", "F"]).is_empty());
    assert!(notes("F125A", ["M", "F", "M"]).is_empty(), "a woman may run among the men");
    assert_eq!(notes("N125A", ["F", "M", "F"]), ["{name} is a man in a women's category"]);
}

#[test]
fn a_relay_is_drawn_by_team_and_its_legs_even_out() {
    let mut people = Vec::new();
    for team in ["a", "b", "c", "d"] {
        for place in 1..=3 {
            people.push(json!({ "id": format!("{team}{place}"), "name": format!("{team}{place}"), "category_id": "f21", "club": team,
                                "team_id": team, "team_place": place }));
        }
    }
    let teams: Vec<Value> = ["a", "b", "c", "d"].iter().map(|t| json!({ "id": t, "name": t, "category_id": "f21" })).collect();
    let data = json!({
        "stages": [{ "id": "d", "date": "2027-05-01", "zero_time": "10:00" }], "categories": [{ "id": "f21", "name": "F21" }],
        "teams": teams,
        "courses": [{ "id": "k", "stage_id": "d", "number": 1, "category_ids": ["f21"], "notation": "31 [A: 32; B: 33; C: 34] 35", "controls": ["31", "35"] }],
        "start_rows": [{ "id": "r", "stage_id": "d", "number": 1, "offset_minutes": 0, "interval_minutes": 0, "category_ids": ["f21"] }],
        "start_list": [], "competitors": people
    });
    let rows = call("generate_stage_start_list", data, json!({ "use_teams": "relay", "team_size": 3 }), json!({ "stage_id": "d" }));
    let rows = rows["operations"].as_array().unwrap().iter().filter(|o| o["op"] == "create").map(|o| o["doc"].clone()).collect::<Vec<_>>();
    assert_eq!(rows.len(), 12);
    assert_eq!(rows.iter().filter(|r| r["start_minute"] == 0).count(), 4, "the first legs, together");
    for team in ["a", "b", "c", "d"] {
        let mut ran: Vec<&str> = rows.iter().filter(|r| r["competitor_id"].as_str().unwrap().starts_with(team)).map(|r| r["variation"].as_str().unwrap()).collect();
        ran.sort_unstable();
        assert_eq!(ran, ["A", "B", "C"], "{team}");
    }
}

#[test]
fn places_on_courses_of_their_own_share_the_loops_they_have_in_common() {
    let mut people = Vec::new();
    for team in ["a", "b"] {
        for place in 1..=2 {
            people.push(json!({ "id": format!("{team}{place}"), "name": format!("{team}{place}"), "category_id": "f21", "team_id": team,
                                "team_place": place, "round_classes": { "d": format!("f21-{place}") } }));
        }
    }
    let course = |place: usize| json!({ "id": format!("k{place}"), "stage_id": "d", "number": place, "category_ids": [format!("f21-{place}")],
                                        "notation": format!("3{place} [A: 41; B: 42] 5{place}"), "controls": [format!("3{place}"), format!("5{place}")] });
    let split = |place: usize| json!({ "id": format!("f21-{place}"), "name": format!("F21-{place}"), "base": "f21", "split_by": "place", "split": place, "stage_ids": ["d"] });
    let data = json!({
        "stages": [{ "id": "d", "date": "2027-05-01", "zero_time": "10:00" }], "categories": [{ "id": "f21", "name": "F21" }, split(1), split(2)],
        "teams": [{ "id": "a", "name": "a", "category_id": "f21" }, { "id": "b", "name": "b", "category_id": "f21" }], "courses": [course(1), course(2)],
        "start_rows": [{ "id": "r", "stage_id": "d", "number": 1, "offset_minutes": 0, "interval_minutes": 0, "category_ids": ["f21"] }],
        "start_list": [], "competitors": people
    });
    let plan = call("generate_stage_start_list", data, json!({ "use_teams": "sum", "team_size": 2, "team_courses": "own" }), json!({ "stage_id": "d" }));
    let of = |who: &str| plan["operations"].as_array().unwrap().iter().find(|o| o["doc"]["competitor_id"] == who).unwrap()["doc"]["variation"].as_str().unwrap().to_owned();
    assert_ne!(of("a1"), of("a2"));
    assert_ne!(of("b1"), of("b2"));
    assert_ne!(of("a1"), of("b1"), "and the first runners do not all run one");
    let minutes: Vec<i64> = plan["operations"].as_array().unwrap().iter().filter(|o| o["collection"] == "start_list").map(|o| o["doc"]["start_minute"].as_i64().unwrap()).collect();
    assert_eq!(minutes, [0; 4], "the category's every place at once, off the category's own start row (B A.5.3.1.1)");
}

#[test]
fn one_runner_of_two_legs_has_a_read_for_each() {
    let runner = |id: &str, team: &str, place: i64, card: &str| json!({ "id": id, "name": card, "category_id": "f21", "team_id": team, "team_place": place, "si_card": card });
    let read = |id: &str, card: &str, start: i64, finish: i64| json!({ "id": id, "stage_id": "d", "card_number": card, "read_at": format!("2027-05-01T1{}:00:00Z", id.len()),
        "punches": [{ "control": "START", "timestamp": Z + start }, { "control": "31", "timestamp": Z + start + 10 }, { "control": "FINISH", "timestamp": Z + finish }] });
    let data = json!({
        "stages": [{ "id": "d", "name": "Váltó", "date": "2027-05-01", "zero_time": "10:00" }], "categories": [{ "id": "f21", "name": "F21" }],
        "teams": [{ "id": "a", "name": "A", "club": "DSE", "category_id": "f21" }],
        "courses": [{ "id": "k", "stage_id": "d", "number": 1, "category_ids": ["f21"], "controls": ["31"] }],
        "competitors": [runner("a1", "a", 1, "900"), runner("a2", "a", 2, "901"), runner("a3", "a", 3, "900"), runner("a4", "a", 4, "901")],
        "start_list": [], "start_rows": [], "stage_results": []
    });
    // The third leg's read came in first: the finish on it says which it is.
    let readouts = vec![read("r3", "900", 700, 1000), read("r1", "900", 0, 300), read("r2", "901", 300, 700)];
    let data: Collections = data.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap())).collect();
    let config = json!({ "use_teams": "relay", "team_size": 4 }).as_object().unwrap().clone();
    let event = EventRef { id: "e".into(), name: "E".into(), slug: "e".into(), schema: Some("individual".into()) };
    use steel_formats::Format;
    let input = json!({ "stage": "stage_results", "stage_id": "d" });
    let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &readouts };
    let board = steel_formats::multiday::MULTIDAY.compute("public_view", &request).unwrap();
    let times: Vec<i64> = board["teams"][0]["members"].as_array().unwrap().iter().filter_map(|m| m["time_seconds"].as_i64()).collect();
    assert_eq!(times, [300, 400, 300], "{board:#}");
    assert_eq!(board["teams"][0]["status"], "RUNNING");
    let mut rows = readouts.clone();
    steel_formats::multiday::MULTIDAY.annotate_readouts(&request, &mut rows).unwrap();
    assert_eq!(rows[0]["competitor_id"], "a3");
    let input = json!({ "stage_id": "d" });
    let xml = steel_formats::multiday::MULTIDAY.compute("export_results", &Request { input: &input, ..request }).unwrap();
    let xml = xml.as_str().unwrap();
    assert!(xml.contains("<TeamResult>") && xml.contains("<Leg>3</Leg>") && xml.contains("<Position type=\"Leg\">1</Position>"), "{xml}");
    // Who is out there now: the fourth leg, since the third came in.
    let out = steel_formats::multiday::MULTIDAY.compute("still_out", &Request { input: &input, ..request }).unwrap();
    let out = out.as_array().cloned().unwrap_or_else(|| out["rows"].as_array().cloned().unwrap_or_default());
    assert_eq!(out.iter().map(|r| r["competitor_id"].as_str().unwrap()).collect::<Vec<_>>(), ["a4"]);
}

#[test]
fn variations_are_measured_from_where_the_controls_are() {
    let at = |code: &str, kind: &str, x: i64, y: i64| json!({ "code": code, "kind": kind, "x": x, "y": y });
    let data = json!({ "control_positions": [{ "id": "d", "stage_id": "d", "controls": [
        at("S1", "Start", 0, 0), at("31", "Control", 100, 0), at("41", "Control", 200, 0), at("42", "Control", 200, 100), at("51", "Control", 300, 0), at("F", "Finish", 400, 0)
    ] }] });
    let read = call("course_variations", data, json!({}), json!({ "notation": "31 [A: 41; B: 42] 51", "stage_id": "d" }));
    assert_eq!((&read["variations"][0]["length_m"], &read["variations"][1]["length_m"]), (&json!(400), &json!(483)));
    assert_eq!(read["blocks"][0]["lengths"], json!({ "A": 200, "B": 283 }));
}
