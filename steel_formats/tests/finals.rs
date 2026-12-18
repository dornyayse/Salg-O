//! A championship sprint as it is run: entries, heats, results, finals, a protest, the standings.

use serde_json::{Map, Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

const Z: i64 = 10 * 3600;

struct Race {
    data: Map<String, Value>,
    config: Map<String, Value>,
    readouts: Vec<Value>,
}

impl Race {
    fn new(entrants: usize, config: Value) -> Self {
        let clubs = ["DSE", "PVS", "SPA", "TTE", "HSE"];
        let mut people: Vec<Value> = (0..entrants)
            .map(|i| json!({ "id": format!("p{i:03}"), "name": format!("Runner {i:03}"), "category_id": "f21e",
                             "club": clubs[i % 5], "si_card": (1000 + i).to_string(), "ranking": i + 1 }))
            .collect();
        people.extend((0..4).map(|i| json!({ "id": format!("v{i}"), "name": format!("Senior {i}"), "category_id": "f70", "si_card": (5000 + i).to_string() })));
        let data = json!({
            "stages": [
                { "id": "q", "name": "Selejtező", "date": "2027-05-01", "zero_time": "10:00", "kind": "qualification", "counts": false },
                { "id": "f", "name": "Döntő", "date": "2027-05-01", "zero_time": "15:00", "kind": "final" }
            ],
            "categories": [{ "id": "f21e", "name": "F21E", "position": 1 }, { "id": "f70", "name": "F70", "position": 2, "final_only": true }],
            "courses": [
                { "id": "kq", "stage_id": "q", "number": 1, "category_ids": ["f21e"], "controls": ["31", "32"] },
                { "id": "kf", "stage_id": "f", "number": 1, "category_ids": ["f21e", "f70"], "controls": ["41", "42"] }
            ],
            "start_rows": [
                { "id": "rq", "stage_id": "q", "number": 1, "offset_minutes": 0, "interval_minutes": 1, "category_ids": ["f21e"] },
                { "id": "rf", "stage_id": "f", "number": 1, "offset_minutes": 0, "interval_minutes": 1, "category_ids": ["f70", "f21e"] }
            ],
            "competitors": people, "start_list": [], "stage_results": []
        });
        Self { data: data.as_object().unwrap().clone(), config: config.as_object().unwrap().clone(), readouts: Vec::new() }
    }

    fn call(&self, function: &str, input: Value) -> Value {
        let event = EventRef { id: "e".into(), name: "OB".into(), slug: "ob".into(), schema: Some("individual".into()) };
        let data: Collections = self.data.iter().map(|(k, v)| (k.clone(), v.as_array().cloned().unwrap())).collect();
        MULTIDAY
            .compute(function, &Request { event: &event, config: &self.config, input: &input, data: &data, readouts: &self.readouts })
            .unwrap_or_else(|e| panic!("{function}: {e}"))
    }

    /// Carries out a plan's operations, as the job that applies them does.
    fn apply(&mut self, plan: &Value) -> usize {
        let operations = plan["operations"].as_array().expect("operations");
        for op in operations {
            let docs = self.data.entry(op["collection"].as_str().unwrap()).or_insert(json!([])).as_array_mut().unwrap();
            let id = op.get("id").cloned().unwrap_or_else(|| op["doc"]["id"].clone());
            match op["op"].as_str().unwrap() {
                "create" => docs.push(op["doc"].clone()),
                "update" => *docs.iter_mut().find(|d| d["id"] == id).expect("what is updated is there") = op["doc"].clone(),
                _ => docs.retain(|d| d["id"] != id),
            }
        }
        for (n, row) in self.data["start_list"].as_array_mut().unwrap().iter_mut().enumerate() {
            if row["id"].is_null() {
                row["id"] = json!(format!("s{n}"));
            }
        }
        operations.len()
    }

    fn docs(&self, collection: &str) -> &Vec<Value> {
        self.data[collection].as_array().unwrap()
    }

    fn class_of(&self, who: &str, stage: &str) -> String {
        let person = self.docs("competitors").iter().find(|c| c["id"] == who).unwrap();
        let class = person["round_classes"][stage].as_str().or(person["category_id"].as_str()).unwrap().to_owned();
        self.docs("categories").iter().find(|c| c["id"] == class.as_str()).unwrap()["name"].as_str().unwrap().to_owned()
    }

    fn run(&mut self, stage: &str, who: &str, seconds: i64, controls: &[&str]) {
        let zero = match stage {
            "q" => Z,
            "l" => Z + 2 * 86_400,
            _ => 15 * 3600,
        };
        let card = self.docs("competitors").iter().find(|c| c["id"] == who).unwrap()["si_card"].clone();
        let mut punches = vec![json!({ "control": "START", "timestamp": zero })];
        punches.extend(controls.iter().enumerate().map(|(i, c)| json!({ "control": c, "timestamp": zero + 60 * (i as i64 + 1) })));
        punches.push(json!({ "control": "FINISH", "timestamp": zero + seconds }));
        self.readouts.push(json!({ "id": format!("{stage}-{who}"), "stage_id": stage, "card_number": card, "punches": punches }));
    }

    fn starts(&self, stage: &str) -> Vec<(i64, String, String)> {
        let mut out: Vec<_> = self
            .docs("start_list")
            .iter()
            .filter(|r| r["stage_id"] == stage)
            .map(|r| {
                let who = r["competitor_id"].as_str().unwrap().to_owned();
                (r["start_minute"].as_i64().unwrap(), self.class_of(&who, stage), who)
            })
            .collect();
        out.sort();
        out
    }

    fn task(&self, id: &str) -> Option<(String, Value)> {
        self.call("tasks", json!({ "today": "2027-05-01" }))
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .map(|t| (t["state"].as_str().unwrap().to_owned(), t["values"].clone()))
    }
}

fn championship() -> Value {
    json!({ "rules": "mtfsz_championship_2026", "distance": "sprint", "heat_size": 40, "heat_split": "ranking", "final_size": 24,
            "finals_rule": "half", "last_final_min": 5, "final_order": "place", "unplaced": "unranked",
            "not_started": "request", "overall": "finals" })
}

#[test]
fn ninety_five_runners_through_a_championship() {
    let mut race = Race::new(95, championship());
    assert_eq!(race.task("heats-q").unwrap().0, "next");

    // Entries closed: three heats, seeded by the table.
    let plan = race.call("draw_heats", json!({ "stage_id": "q" }));
    let sizes: Vec<usize> = plan["plan"][0]["groups"].as_array().unwrap().iter().map(|g| g["runners"].as_array().unwrap().len()).collect();
    assert_eq!(sizes, [32, 32, 31]);
    race.apply(&plan);
    assert_eq!(race.class_of("p000", "q"), "F21E-3", "the best ranked is in the third heat of three");
    assert_eq!(race.class_of("p000", "f"), "F21E", "and in no final yet");
    assert_eq!(race.task("heats-q").unwrap().0, "done");
    assert_eq!(race.apply(&race.call("draw_heats", json!({ "stage_id": "q" }))), 0, "drawn again, nobody moves");
    let senior = race.docs("competitors").iter().find(|c| c["id"] == "v0").unwrap();
    assert_eq!(senior["stage_ids"], json!(["f"]), "straight to the final");

    // The start list: the heats take turns, one runner a minute.
    race.apply(&race.call("generate_stage_start_list", json!({ "stage_id": "q" })));
    let starts = race.starts("q");
    assert_eq!(starts.len(), 95);
    assert_eq!(starts[..6].iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["F21E-1", "F21E-2", "F21E-3", "F21E-1", "F21E-2", "F21E-3"]);
    assert_eq!(race.call("check_start_list", json!({ "stage_id": "q" }))["together"].as_array().map(Vec::len), Some(0));

    // 94 minutes of starts, 15 of running, three hours: ten to three is too early.
    assert_eq!(race.task("rest-f"), None, "15:00 is late enough");

    // Everybody runs; the last three of the ranking mispunch, the one before never starts.
    for i in 0..95 {
        let who = format!("p{i:03}");
        match i {
            94 | 93 | 92 => race.run("q", &who, 900, &["31"]),
            91 => {}
            _ => race.run("q", &who, 700 + i as i64, &["31", "32"]),
        }
    }
    let heats = race.call("public_view", json!({ "stage": "stage_results", "stage_id": "q" }));
    let names: Vec<&str> = heats["classes"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
    assert!(["F21E-1", "F21E-2", "F21E-3"].iter().all(|h| names.contains(h)), "{names:?}");

    let finals = race.call("make_finals", json!({ "stage_id": "f" }));
    let of = |plan: &Value| -> Vec<(String, usize)> {
        plan["plan"][0]["groups"].as_array().unwrap().iter().map(|g| (g["name"].as_str().unwrap().to_owned(), g["runners"].as_array().unwrap().len())).collect()
    };
    let named = |list: &[(&str, usize)]| list.iter().map(|(n, c)| ((*n).to_owned(), *c)).collect::<Vec<_>>();
    assert_eq!(of(&finals), named(&[("F21E-A", 24), ("F21E-B", 24), ("F21E-C", 24), ("F21E-D", 22)]));
    assert_eq!(finals["plan"][0]["out"][0]["id"], "p091", "never started, and did not ask");
    race.apply(&finals);
    assert_eq!(race.task("finals-f").unwrap().0, "done");
    assert_eq!(race.apply(&race.call("make_finals", json!({ "stage_id": "f" }))), 0);

    // He asks after all, and somebody is put a final lower by hand.
    let asked = race.call("make_finals", json!({ "stage_id": "f", "moves": { "p091": "D", "p000": "B" } }));
    assert_eq!(of(&asked), named(&[("F21E-A", 23), ("F21E-B", 25), ("F21E-C", 24), ("F21E-D", 23)]));
    race.apply(&race.call("make_finals", json!({ "stage_id": "f", "moves": { "p091": "D" } })));

    // The final's start: the senior class, then D up to A; those without a result first.
    race.apply(&race.call("generate_stage_start_list", json!({ "stage_id": "f", "method": "qualified" })));
    let starts = race.starts("f");
    assert_eq!(starts.len(), 4 + 95);
    let mut order: Vec<&str> = starts.iter().map(|s| s.1.as_str()).collect();
    order.dedup();
    assert_eq!(order, ["F70", "F21E-D", "F21E-C", "F21E-B", "F21E-A"]);
    let first_of_d: std::collections::BTreeSet<&str> = starts[4..8].iter().map(|s| s.2.as_str()).collect();
    assert_eq!(first_of_d, ["p091", "p092", "p093", "p094"].into());
    let last: Vec<String> = starts[starts.len() - 3..].iter().map(|s| race.class_of(&s.2, "q")).collect();
    assert_eq!(last, ["F21E-1", "F21E-2", "F21E-3"], "the winner of the highest heat last");

    // A protest: the winner of heat three is disqualified. Only those it touches move.
    race.data["stage_results"].as_array_mut().unwrap().push(json!({ "id": "q-p000", "stage_id": "q", "competitor_id": "p000", "status": "DSQ" }));
    let (state, values) = race.task("finals-f").unwrap();
    assert_eq!(state, "warn", "{values}");
    let again = race.call("make_finals", json!({ "stage_id": "f" }));
    let moved: usize = again["plan"][0]["moved"].as_u64().unwrap() as usize;
    assert!((2..=4).contains(&moved), "{moved} moved: him down, and one up at each cut");
    race.apply(&again);
    assert_eq!(race.class_of("p000", "f"), "F21E-D");

    // The finals run: the winner of B is faster than the whole of A, and is behind it all the same.
    for i in 0..95 {
        let who = format!("p{i:03}");
        let pace = match race.class_of(&who, "f").chars().last().unwrap() {
            'A' => 900,
            _ => 700,
        };
        race.run("f", &who, pace + i as i64, &["41", "42"]);
    }
    let board = race.call("public_view", json!({ "stage": "overall" }));
    let rows: Vec<&Value> = board["rows"].as_array().unwrap().iter().filter(|r| r["class_id"] == "f21e").collect();
    assert_eq!(rows.len(), 95);
    let a = rows.iter().filter(|r| r["heat"] == "F21E-A").count();
    assert!(rows[..a].iter().all(|r| r["heat"] == "F21E-A"), "the A final first");
    assert_eq!(rows[a]["heat"], "F21E-B");
    assert_eq!(rows[a]["place"], a + 1);
    assert!(rows[a]["time_seconds"].as_i64() < rows[0]["time_seconds"].as_i64());
    let without: Vec<&&Value> = rows.iter().filter(|r| r["status"] == "OOC").collect();
    assert_eq!(without.len(), 5, "no result in the qualification: timed, and no place");
    assert!(without.iter().all(|r| r["place"].is_null()));
}

#[test]
fn a_club_race_makes_finals_by_its_own_numbers() {
    let mut race = Race::new(28, json!({}));
    let plan = race.call("draw_heats", json!({ "stage_id": "q" }));
    assert_eq!(plan["plan"][0]["groups"][0]["name"], "F21E", "under thirty: one heat, no suffix");
    race.apply(&plan);
    for i in 0..28 {
        race.run("q", &format!("p{i:03}"), 700 + i as i64, &["31", "32"]);
    }
    let one = race.call("make_finals", json!({ "stage_id": "f" }));
    assert_eq!(one["plan"][0]["groups"].as_array().unwrap().len(), 1, "four left over are fewer than twenty: one final");
    race.config.insert("last_final_min".into(), json!(3));
    race.apply(&race.call("make_finals", json!({ "stage_id": "f" })));
    assert_eq!(race.class_of("p000", "f"), "F21E-A");
    assert_eq!(race.class_of("p027", "f"), "F21E-B");
    // By time, the fastest last.
    race.apply(&race.call("generate_stage_start_list", json!({ "stage_id": "f", "method": "qualified" })));
    assert_eq!(race.starts("f").last().unwrap().2, "p000");

    // A course naming one final leaves the rest to the one naming the category.
    race.data["courses"].as_array_mut().unwrap().push(
        json!({ "id": "kb", "stage_id": "f", "number": 2, "category_ids": ["f21e--f--progression-2"], "controls": ["51"] }));
    race.run("f", "p000", 800, &["41", "42"]);
    race.run("f", "p027", 800, &["51"]);
    let rows = race.call("compute_stage", json!({ "stage_id": "f" }));
    let status = |who: &str| rows.as_array().unwrap().iter().find(|r| r["competitor_id"] == who).unwrap()["status"].clone();
    assert_eq!((status("p000"), status("p027")), (json!("OK"), json!("OK")));
}

/// IOF 12.21: with one final, nobody without a qualifying result takes a place in it.
#[test]
fn a_masters_only_final_places_those_with_a_qualifying_result() {
    let marked = |rules: &str| {
        let mut race = Race::new(12, json!({ "rules": rules, "heat_size": 80, "final_size": 80, "finals_rule": "masters", "last_final_min": 20,
                                             "unplaced": "ranked", "not_started": "auto", "overall": "finals" }));
        for i in 0..11 {
            race.run("q", &format!("p{i:03}"), 700 + i, &["31", "32"]);
        }
        race.run("q", "p011", 900, &["31"]);
        let plan = race.call("make_finals", json!({ "stage_id": "f" }));
        assert_eq!(plan["plan"][0]["groups"].as_array().unwrap().len(), 1);
        race.apply(&plan);
        let last = race.docs("competitors").iter().find(|c| c["id"] == "p011").unwrap();
        last["ooc_stage_ids"] == json!(["f"])
    };
    assert!(marked("iof_masters_2026") && marked("iof_masters_2027"));
    assert!(!marked("club"));
}

/// How many of a plan's first category are in each final, by name.
fn sizes(plan: &Value) -> Vec<(String, usize)> {
    plan["plan"][0]["groups"].as_array().unwrap().iter().map(|g| (g["name"].as_str().unwrap().to_owned(), g["runners"].as_array().unwrap().len())).collect()
}

#[test]
fn a_world_championships_middle_takes_the_first_of_three_heats_and_the_countries_behind() {
    let mut race = Race::new(90, json!({ "rules": "iof_2026", "distance": "middle", "heat_count": 3, "heat_size": 80, "finals_rule": "places",
                                         "final_places": 15, "final_countries": 60, "unplaced": "out", "overall": "finals" }));
    // The first 45 are of five countries; of the rest, each is the only one of theirs.
    for (i, person) in race.data["competitors"].as_array_mut().unwrap().iter_mut().enumerate() {
        person["country"] = json!(if i < 60 { format!("T{}", i % 5) } else { format!("X{i}") });
    }
    let heats = race.call("draw_heats", json!({ "stage_id": "q" }));
    assert_eq!(sizes(&heats).iter().map(|(_, n)| *n).collect::<Vec<_>>(), [30, 30, 30], "three, though the field fits two of 80");
    race.apply(&heats);
    assert_eq!(race.task("heats-q").unwrap().0, "done");
    for i in 0..90 {
        race.run("q", &format!("p{i:03}"), 1500 + 5 * i as i64, if i == 89 { &["31"] } else { &["31", "32"] });
    }
    let plan = race.call("make_finals", json!({ "stage_id": "f" }));
    let (name, size) = sizes(&plan)[0].clone();
    assert_eq!((sizes(&plan).len(), name.as_str()), (1, "F21E"), "one final, and no B");
    assert!((55..=62).contains(&size), "the first 45, and a runner of each country without one: {size}");
    let out = plan["plan"][0]["out"].as_array().unwrap();
    assert_eq!(out.len(), 90 - size);
    assert!(out.iter().any(|r| r["id"] == "p089"), "without a result");
    race.apply(&plan);
    race.apply(&race.call("generate_stage_start_list", json!({ "stage_id": "f", "method": "qualified" })));
    assert_eq!(race.starts("f").len(), size + 4, "nobody else starts");
    // Somebody outside is put in by hand.
    let asked = race.call("make_finals", json!({ "stage_id": "f", "moves": { "p089": "A" } }));
    assert_eq!(sizes(&asked)[0].1, size + 1);
}

#[test]
fn a_masters_weekend_moves_runners_from_the_middle_final_to_the_long() {
    let mut race = Race::new(120, json!({ "rules": "iof_masters_2026", "heat_size": 80, "final_size": 80, "finals_rule": "masters", "last_final_min": 20,
                                          "final_order": "place", "unplaced": "ranked", "overall": "none" }));
    race.data["stages"].as_array_mut().unwrap().push(json!({ "id": "l", "name": "Long", "date": "2027-05-03", "zero_time": "10:00", "kind": "final", "finals_from": "final" }));
    race.data["courses"].as_array_mut().unwrap().push(json!({ "id": "kl", "stage_id": "l", "number": 1, "category_ids": ["f21e"], "controls": ["51"] }));
    race.data["start_rows"].as_array_mut().unwrap().push(json!({ "id": "rl", "stage_id": "l", "number": 1, "offset_minutes": 0, "interval_minutes": 2, "category_ids": ["f21e"] }));
    race.apply(&race.call("draw_heats", json!({ "stage_id": "q" })));
    for i in 0..120 {
        race.run("q", &format!("p{i:03}"), 1500 + 5 * i as i64, &["31", "32"]);
    }
    race.apply(&race.call("make_finals", json!({ "stage_id": "f" })));
    assert_eq!(race.task("finals-l").unwrap().0, "later", "the middle final has not been run");
    // The middle final: everybody the other way round, so that the best of the qualification are the
    // last of the A final, and the last the best of the B.
    for i in 0..120 {
        race.run("f", &format!("p{i:03}"), 2400 - 5 * i as i64, &["41", "42"]);
    }
    assert_eq!(race.task("finals-l").unwrap().0, "next");
    let before: Vec<String> = (0..120).map(|i| race.class_of(&format!("p{i:03}"), "f")).collect();
    let plan = race.call("make_finals", json!({ "stage_id": "l" }));
    race.apply(&plan);
    let after: Vec<String> = (0..120).map(|i| race.class_of(&format!("p{i:03}"), "l")).collect();
    let moved = |from: &str, to: &str| (0..120).filter(|i| before[*i].ends_with(from) && after[*i].ends_with(to)).collect::<Vec<_>>();
    // Six of sixty go up. The last six of the A final were in the first four of their heats: safe.
    assert_eq!(moved("-B", "-A"), (114..120).collect::<Vec<_>>());
    assert!(moved("-A", "-B").is_empty(), "{:?}", moved("-A", "-B"));
    assert_eq!(plan["plan"][0]["groups"][0]["runners"].as_array().unwrap().iter().filter(|r| r["from"] == "B").count(), 6);
    race.apply(&race.call("generate_stage_start_list", json!({ "stage_id": "l", "method": "qualified" })));
    let in_a: Vec<String> = race.starts("l").into_iter().filter(|s| s.1 == "F21E-A").map(|s| s.2).collect();
    assert_eq!(in_a[..6], ["p114", "p115", "p116", "p117", "p118", "p119"].map(String::from), "up from the B final first, its winner last of them");
    let a_winner = (0..120).filter(|i| before[*i].ends_with("-A")).max().unwrap();
    assert_eq!(in_a.last().unwrap(), &format!("p{a_winner:03}"), "the winner of the A final last");
    assert_eq!(race.apply(&race.call("make_finals", json!({ "stage_id": "l" }))), 0, "made again, nobody moves");
    let names: Vec<&str> = race.docs("categories").iter().filter_map(|c| c["name"].as_str()).collect();
    assert_eq!(names.iter().filter(|n| **n == "F21E-A").count(), 1, "one class on both days: a name is had once");
    let a = race.docs("categories").iter().find(|c| c["name"] == "F21E-A").unwrap();
    assert_eq!(a["stage_ids"], json!(["f", "l"]));
}

#[test]
fn a_draw_nobody_gave_an_interval_keeps_to_the_rules() {
    let drawn = |config: Value, input: Value| {
        let mut race = Race::new(40, config);
        race.data["start_rows"] = json!([]);
        let mut asked = input;
        asked["stage_id"] = json!("f");
        race.apply(&race.call("generate_stage_start_list", asked));
        let short = race.call("check_start_list", json!({ "stage_id": "f" }))["short"].as_array().unwrap().len();
        let mut at: Vec<i64> = race.starts("f").iter().filter(|s| s.1 == "F21E").map(|s| s.0).collect();
        at.dedup();
        (at.get(1).copied().unwrap_or(0), short)
    };
    let rules = |rules: &str, distance: &str| json!({ "rules": rules, "distance": distance });
    assert_eq!(drawn(rules("mtfsz_championship_2026", "long"), json!({})), (4, 0));
    assert_eq!(drawn(rules("mtfsz_championship_2026", "middle"), json!({})), (3, 0));
    assert_eq!(drawn(rules("iof_2026", "sprint"), json!({})), (1, 0));
    assert_eq!(drawn(rules("club", "long"), json!({})), (2, 0), "no rule");
    assert_eq!(drawn(rules("mtfsz_championship_2026", "long"), json!({ "interval_minutes": 2 })).0, 2, "somebody said");
    assert_eq!(drawn(rules("club", ""), json!({ "interval_minutes": 0 })).0, 0, "a mass start");
    assert_eq!(drawn(json!({ "use_teams": "relay", "team_size": 1 }), json!({})).0, 0, "teams together");
}

#[test]
fn the_results_go_out_whole_or_as_the_race_and_what_was_run_beside_it() {
    let mut race = Race::new(6, json!({ "rules": "mtfsz_championship_2026", "distance": "sprint", "heat_size": 3, "overall": "finals" }));
    race.data["categories"][1]["standing"] = json!("unranked");
    race.apply(&race.call("draw_heats", json!({ "stage_id": "q" })));
    for i in 0..6 {
        race.run("q", &format!("p{i:03}"), 700 + i as i64, &["31", "32"]);
    }
    let named = |race: &Race, input: Value| -> Vec<String> {
        let xml = race.call("export_results", input);
        let xml = xml.as_str().unwrap();
        xml.split("<ClassResult>").skip(1).filter_map(|c| Some(c.split_once("<Name>")?.1.split_once("</Name>")?.0.to_owned())).collect()
    };
    assert_eq!(named(&race, json!({ "stage_id": "q" })), ["F21E-1", "F21E-2", "F70"], "as it always did");
    assert_eq!(named(&race, json!({ "stage_id": "q", "categories": "main" })), ["F21E-1", "F21E-2"], "a heat is what its category is");
    assert_eq!(named(&race, json!({ "stage_id": "q", "categories": "side" })), ["F70"]);
}
