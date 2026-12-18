//! **What a rulebook says**, as numbers a race can be set up by and measured against. Each set
//! carries its year, so a race keeps the edition it was run under. Nothing here refuses
//! anything: a race departs from a rule knowingly, and the screens mark where.
//! `docs/COMPETITION_SETUP.md` has the sources.

use serde_json::{Value, json};

/// No rulebook: the organiser's own race.
pub const CLUB: &str = "club";
/// MTFSZ Versenyszabályzat 2026, what every ranked race keeps to.
pub const MTFSZ_RANKED: &str = "mtfsz_ranked_2026";
/// MTFSZ Bajnoki rendszer 2026, over the Versenyszabályzat.
pub const MTFSZ_CHAMPIONSHIP: &str = "mtfsz_championship_2026";
/// IOF Foot-O rules 2026, what they ask of any event: relays and the knock-out sprint above all.
pub const IOF: &str = "iof_2026";
/// IOF Foot-O rules 2026 for masters.
pub const IOF_MASTERS: &str = "iof_masters_2026";
/// The same two in the edition of 2027. What it changes of what a race is run by: the long finals'
/// intervals (12.23), who is placed in a single final (12.21), and the order of a knock-out sprint's
/// runners without a place in their heat (24.15).
pub const IOF_2027: &str = "iof_2027";
pub const IOF_MASTERS_2027: &str = "iof_masters_2027";

/// Whether a set is the IOF's edition of 2027 or later.
pub fn iof_from_2027(rules: &str) -> bool {
    matches!(rules, IOF_2027 | IOF_MASTERS_2027)
}

/// Whether somebody without a result in the qualification runs a class's **only** final without a
/// place, whatever they would do in the last of several (IOF 12.21). Since 2027 the oldest are
/// placed all the same.
pub fn single_final_unplaced(rules: &str, class: &str) -> bool {
    match rules {
        IOF_MASTERS => true,
        IOF_MASTERS_2027 => age_of(class).is_none_or(|age| age < 85),
        _ => false,
    }
}

/// What part of a race a start list is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Whole,
    Qualification,
    /// A class's A final, or its only one.
    TopFinal,
    LowerFinal,
}

/// A class's age, off its name: 21 in `F21E`, 70 in `N70A`, `None` in `Nyílt`.
pub fn age_of(class: &str) -> Option<i64> {
    let digits: String =
        class.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|age| (8..=99).contains(age))
}

/// Whether a class is a women's, off its name: `N21`, `W35`, `D21`.
fn is_womens(class: &str) -> bool {
    class.trim_start().starts_with(['N', 'n', 'W', 'w', 'D', 'd'])
}

/// A category of a team championship: its name, how many run in a team, the least their ages add
/// up to, and who runs which place, as a category's `place_rules` has them.
pub struct TeamCategory {
    pub name: String,
    pub size: i64,
    pub min_age_sum: Option<i64>,
    /// The fewest women in a mixed team.
    pub min_women: Option<i64>,
    pub places: Vec<&'static str>,
}

/// The team championships whose categories the Bajnoki rendszer lists (B A.5.1, A.5.3), by the
/// form they are run in: `(id, form)`.
pub const TEAM_CHAMPIONSHIPS: [(&str, &str); 5] =
    [("ocsb", "sum"), ("pcsb", "collect"), ("ovb", "relay"), ("oevb", "relay"), ("orvb", "relay")];

/// One championship's categories, in the rulebook's order.
pub fn team_categories(championship: &str) -> Vec<TeamCategory> {
    let of = |name: String, size: usize, min_age_sum: Option<i64>, places: &[&'static str]| TeamCategory {
        name,
        size: size as i64,
        min_age_sum,
        min_women: None,
        places: if places.len() == 1 { vec![places[0]; size] } else { places.to_vec() },
    };
    let mut out = Vec::new();
    match championship {
        "ocsb" | "pcsb" | "ovb" => {
            for sex in ["F", "N"] {
                for age in ["14", "16", "18", "20"] {
                    out.push(of(format!("{sex}{age}A"), 3, None, &[age]));
                }
                out.push(of(format!("{sex}21A"), 3, None, &[]));
            }
            // By the steps of A.5.2, which is how the races are entered; A.5.1 has 135 for 125 and 145.
            for sum in [105, 125, 145, 165, 185, 205] {
                for sex in ["F", "N"].iter().filter(|s| sum != 205 || **s == "F") {
                    out.push(of(format!("{sex}{sum}A"), 3, Some(sum), &["35"]));
                }
            }
        }
        "oevb" => {
            for name in ["Férfi A", "Női A"] {
                out.push(of(name.to_owned(), 5, None, &["14", "18", "18", "21", "21"]));
            }
            for sum in [170, 210, 250] {
                out.push(of(format!("F{sum}A"), 4, Some(sum), &["35"]));
            }
            for sum in [120, 150, 180] {
                out.push(of(format!("N{sum}A"), 3, Some(sum), &["35"]));
            }
        }
        "orvb" => {
            out.push(of("V14A".to_owned(), 4, None, &["N14", "F14", "F14", "N14"]));
            out.push(of("V18A".to_owned(), 4, None, &["N18", "F18", "F18", "N18"]));
            out.push(of("V21A".to_owned(), 4, None, &["N", "F", "F", "N"]));
            for sum in [105, 135, 165, 195] {
                // A woman at least, and two men at most (A.5.3.4).
                out.push(TeamCategory { min_women: Some(1), ..of(format!("V{sum}A"), 3, Some(sum), &["35"]) });
            }
        }
        // The IOF's relays: three of a kind (6.11, 6.14, Appendix 7 and 8), and four in a sprint relay,
        // a woman first and last (12.15) and two at least (6.10).
        _ => match championship.split_once('_') {
            Some(("eyoc", "relay")) => out.extend(["W16", "M16", "W18", "M18"].map(|name| of(name.to_owned(), 3, None, &[&name[1..]]))),
            Some(("jwoc", "relay")) => out.extend(["W20", "M20"].map(|name| of(name.to_owned(), 3, None, &["20"]))),
            Some(("eoc" | "woc", "relay")) => out.extend(["Women", "Men"].map(|name| of(name.to_owned(), 3, None, &[]))),
            Some((of_whom, "sprint_relay")) => {
                let legs: &[&'static str] = if of_whom == "jwoc" { &["W20", "20", "20", "W20"] } else { &["W", "21", "21", "W"] };
                out.push(TeamCategory { min_women: Some(2), ..of("Sprint Relay".to_owned(), 4, None, legs) });
            }
            _ => {}
        },
    }
    out
}

/// The classes of the IOF's individual championships: 5.7, 5.8, 5.9 and Appendix 8.
fn iof_categories(championship: &str) -> Option<Vec<(String, &'static str, bool)>> {
    let (event, race) = championship.split_once('_')?;
    if race.ends_with("relay") {
        return Some(Vec::new());
    }
    let pairs = |ages: &[i64]| ages.iter().flat_map(|age| [(format!("W{age}"), "F", false), (format!("M{age}"), "M", false)]).collect();
    Some(match event {
        "eyoc" => pairs(&[16, 18]),
        "jwoc" => pairs(&[20]),
        "eoc" | "woc" => vec![("Women".to_owned(), "F", false), ("Men".to_owned(), "M", false)],
        "wmoc" => pairs(&[35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90]),
        _ => return None,
    })
}

/// The minutes between two starts in an IOF championship run as one race (12.18, 12.19, Appendix 8);
/// nought, a mass start. One with a qualification has a start of its own for each heat and final.
fn iof_interval(championship: &str) -> Option<i64> {
    match championship.split_once('_')? {
        (_, "relay" | "sprint_relay") => Some(0),
        ("eyoc" | "jwoc", "sprint") => Some(1),
        ("eyoc" | "jwoc", _) => Some(2),
        ("eoc" | "woc", "long") => Some(3),
        _ => None,
    }
}

/// The categories of an individual championship (B A.3.1) and of the Diákolimpia (A.8.3.1): the
/// name, whose it is, and whether it goes straight to the final, where the others qualify.
fn individual_categories(championship: &str) -> Vec<(String, &'static str, bool)> {
    if let Some(classes) = iof_categories(championship) {
        return classes;
    }
    let mut out = Vec::new();
    for (letter, sex) in [("F", "M"), ("N", "F")] {
        let mut add = |ages: &[i64], grade: &str, straight: bool| {
            out.extend(ages.iter().map(|age| (format!("{letter}{age}{grade}"), sex, straight)));
        };
        match championship {
            "hob" | "kob" | "rob" => add(&[14, 16, 18, 20, 21], "E", false),
            "eob" => add(&[16, 18, 20, 21], "A", false),
            "uob" => {}
            "od" | "county_od" => {
                out.extend(["II", "III", "IV", "V", "VI"].map(|group| (format!("{letter} {group}"), sex, false)));
                continue;
            }
            _ => return Vec::new(),
        }
        // The second senior group has no qualification where the rest have one.
        let sprint = championship == "rob";
        if letter == "F" {
            add(&[35, 40, 45, 50, 55, 60, 65], "A", false);
            add(&[70, 75, 80, 85], "A", sprint);
        } else {
            add(&[35, 40, 45, 50], "A", false);
            add(&[55, 60, 65, 70, 75, 80], "A", sprint);
        }
    }
    out
}

/// **What a championship starts with**, by its short name in the Bajnoki rendszer (A.2), or by the
/// IOF's and the race (`woc_middle`): its categories, and its start rows where the rulebook says how
/// it starts. `stages` are the rounds as they were written.
pub fn championship_documents(championship: &str, stages: &[Value]) -> Vec<(&'static str, Value)> {
    let id = |name: &str| format!("{championship}-{}", super::public::slug_of(name.to_owned()).to_lowercase());
    let mut categories: Vec<Value> = individual_categories(championship)
        .into_iter()
        .map(|(name, sex, straight)| {
            let mut doc = json!({ "id": id(&name), "name": name, "sex": sex });
            if straight {
                doc["final_only"] = json!(true);
            }
            doc
        })
        .collect();
    categories.extend(team_categories(championship).into_iter().map(|c| {
        let sex = match c.name.chars().next() {
            Some('V' | 'S') => "B",
            Some('N' | 'W') => "F",
            _ => "M",
        };
        json!({ "id": id(&c.name), "name": c.name, "sex": sex, "team_size": c.size, "min_age_sum": c.min_age_sum, "min_women": c.min_women, "place_rules": c.places })
    }));
    for (at, doc) in categories.iter_mut().enumerate() {
        doc["position"] = json!(at + 1);
    }
    // Each class from a line of its own, for the classes of an IOF championship start apart.
    let apart: Vec<(&'static str, Value)> = iof_interval(championship)
        .into_iter()
        .flat_map(|minutes| stages.iter().flat_map(move |stage| [(stage, minutes)]))
        .flat_map(|(stage, minutes)| {
            categories.iter().enumerate().map(move |(at, category)| {
                ("start_rows", json!({ "stage_id": stage["id"], "number": at + 1, "offset_minutes": 0, "interval_minutes": minutes, "category_ids": [category["id"]] }))
            })
        })
        .collect();
    let everybody: Vec<Value> = categories.iter().map(|c| c["id"].clone()).collect();
    // Three heats always (3.6), there from the beginning for their courses.
    let heats: Vec<Value> = match championship.split_once('_') {
        Some(("eoc" | "woc", "sprint" | "middle" | "knockout")) => stages
            .iter()
            .filter(|stage| super::splits::kind_of(stage) == super::splits::QUALIFICATION)
            .flat_map(|stage| categories.iter().flat_map(move |base| (0..3).map(move |nth| super::splits::planned_heat(base, stage, nth))))
            .collect(),
        _ => Vec::new(),
    };
    // A minute more than the IOF asks of any middle distance race, the heats side by side (12.18).
    let heat_rows: Vec<(&'static str, Value)> = heats
        .iter()
        .filter(|_| championship.ends_with("_middle"))
        .enumerate()
        .map(|(at, heat)| {
            ("start_rows", json!({ "stage_id": heat["stage_ids"][0], "number": at + 1, "offset_minutes": 0, "interval_minutes": 3, "category_ids": [heat["id"]] }))
        })
        .collect();
    let mut out: Vec<(&'static str, Value)> = categories.into_iter().chain(heats).map(|doc| ("categories", doc)).collect();
    // B A.5.3.1.1 of the OCSB, V 18.6 of relays.
    if ["ocsb", "ovb", "oevb", "orvb"].contains(&championship) {
        out.extend(stages.iter().map(|stage| {
            ("start_rows", json!({ "stage_id": stage["id"], "number": 1, "offset_minutes": 0, "interval_minutes": 0, "category_ids": everybody }))
        }));
    }
    out.extend(apart);
    out.extend(heat_rows);
    out
}

/// A category run beside a championship, ranked as a race of its own (V, annex 1).
pub const SIDE: &str = "side";
/// A category in no ranking: an open one, the D grade (V 2.5.5).
pub const UNRANKED: &str = "unranked";

/// What a category is to its race, a heat or a final being what its category is: `""`, the race's
/// own.
pub fn standing_of(categories: &[Value], category: &Value) -> String {
    let base = super::splits::base_of(categories, &crate::helpers::field(category, "id"));
    categories.iter().find(|c| crate::helpers::field(c, "id") == base).map(|c| crate::helpers::trimmed(c, "standing")).unwrap_or_default()
}

/// **The categories usually run beside an individual championship** (V 6.4.6, 6.5): the children's,
/// and the four open ones the rulebook names, which start when they come. At a championship run as
/// a qualification and a final they run the final's stage alone. None at night (V 11.6), nor at the
/// masters' ultra long.
pub fn side_categories(championship: &str, from: usize) -> Vec<Value> {
    if !["hob", "kob", "rob"].contains(&championship) {
        return Vec::new();
    }
    let ranked = [("F12C", "M"), ("N12C", "F")].map(|(name, sex)| json!({ "name": name, "sex": sex, "standing": SIDE }));
    let taped = [("F10D", "M"), ("N10D", "F")].map(|(name, sex)| json!({ "name": name, "sex": sex, "standing": UNRANKED }));
    let open = ["NYTH", "NYTR", "NYK", "NYSZ"].map(|name| json!({ "name": name, "standing": UNRANKED, "free_start": true }));
    ranked
        .into_iter()
        .chain(taped)
        .chain(open)
        .enumerate()
        .map(|(at, mut doc)| {
            doc["id"] = json!(format!("{championship}-{}", doc["name"].as_str().unwrap_or_default().to_lowercase()));
            doc["position"] = json!(from + at + 1);
            if championship == "rob" {
                doc["final_only"] = json!(true);
            }
            doc
        })
        .collect()
}

/// A rule set's rulebook, as a screen names it.
pub fn book_of(rules: &str) -> &'static str {
    match rules {
        MTFSZ_RANKED | MTFSZ_CHAMPIONSHIP => "MTFSZ 2026",
        IOF | IOF_MASTERS => "IOF 2026",
        IOF_2027 | IOF_MASTERS_2027 => "IOF 2027",
        _ => "",
    }
}

/// The shortest start interval a rule set allows a class of `count` starters, in minutes.
/// `distance` is the round's (`sprint`, `middle`, `shortened`, `long`, `ultra`, `night`); one not said, or a
/// set with no rule on it, is `None`.
pub fn minimum_interval(rules: &str, distance: &str, part: Part, class: &str, count: usize) -> Option<i64> {
    let age = age_of(class).unwrap_or(21);
    let shortened = distance == "shortened";
    let distance = if shortened { "long" } else { distance };
    match rules {
        MTFSZ_RANKED => ranked(distance, age, count),
        // The championships' table has no shortened race, which is a ranked one (A.3.4, A.8.2.2).
        MTFSZ_CHAMPIONSHIP if shortened => ranked(distance, age, count),
        MTFSZ_CHAMPIONSHIP => {
            let oldest = if is_womens(class) { age >= 55 } else { age >= 70 };
            championship(distance, oldest, count).or_else(|| ranked(distance, age, count))
        }
        // 12.17, which asks 2 or 3 minutes of a long race.
        IOF | IOF_2027 => match distance {
            "sprint" => Some(1),
            "middle" | "long" => Some(2),
            _ => None,
        },
        // 12.23.
        IOF_MASTERS | IOF_MASTERS_2027 => match (distance, part) {
            ("sprint", _) | ("middle" | "long", Part::Qualification) | ("middle", Part::LowerFinal) => Some(1),
            ("long", Part::LowerFinal) => Some(if rules == IOF_MASTERS { 2 } else { 1 }),
            ("middle" | "long", _) => Some(2),
            _ => None,
        },
        _ => None,
    }
}

/// V 8.1 d.
fn ranked(distance: &str, age: i64, count: usize) -> Option<i64> {
    let sprint = match distance {
        "" | "none" => return None,
        "sprint" => true,
        _ => false,
    };
    Some(match (age >= 70, count) {
        (true, 0..=5) => if sprint { 4 } else { 6 },
        (true, 6..=10) => if sprint { 3 } else { 4 },
        _ => if sprint { 1 } else { 2 },
    })
}

/// B A.3.4. `oldest`: the second senior group, men from 70 and women from 55.
fn championship(distance: &str, oldest: bool, count: usize) -> Option<i64> {
    Some(match (distance, oldest) {
        ("ultra", true) => if count <= 25 { 6 } else { 4 },
        ("long", true) => match count { 0..=5 => 10, 6..=25 => 6, _ => 4 },
        ("ultra" | "long", false) => match count { 0..=45 => 4, 46..=60 => 3, _ => 2 },
        ("middle", true) => match count { 0..=5 => 6, 6..=10 => 4, _ => 3 },
        ("middle", false) => if count <= 50 { 3 } else { 2 },
        ("sprint", true) => if count <= 10 { 4 } else { 2 },
        ("sprint", false) => 1,
        ("night", true) => if count <= 25 { 6 } else { 4 },
        ("night", false) => 4,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_says_its_age_in_its_name() {
        assert_eq!(age_of("F21E"), Some(21));
        assert_eq!(age_of("N 70 A"), Some(70));
        assert_eq!(age_of("Nyílt"), None);
        assert_eq!(age_of("FN105"), None, "a sum of ages is not an age");
    }

    #[test]
    fn intervals_follow_distance_age_and_field() {
        let long = |class: &str, n| minimum_interval(MTFSZ_CHAMPIONSHIP, "long", Part::Whole, class, n);
        assert_eq!((long("F21E", 45), long("F21E", 46), long("F21E", 61)), (Some(4), Some(3), Some(2)));
        assert_eq!((long("F70A", 5), long("F70A", 25), long("N55A", 26)), (Some(10), Some(6), Some(4)));
        assert_eq!(long("F55A", 5), Some(4), "men of 55 are in the first senior group");
        assert_eq!(minimum_interval(MTFSZ_RANKED, "sprint", Part::Whole, "F70", 5), Some(4));
        assert_eq!(minimum_interval(MTFSZ_RANKED, "middle", Part::Whole, "F70", 11), Some(2));
        assert_eq!(minimum_interval(MTFSZ_RANKED, "", Part::Whole, "F21", 30), None, "nothing said of the distance");
        assert_eq!(minimum_interval(CLUB, "long", Part::Whole, "F21", 30), None);
    }

    #[test]
    fn the_masters_long_finals_below_the_first_start_closer_since_2027() {
        let least = |rules, distance, part| minimum_interval(rules, distance, part, "M50", 60).unwrap();
        for rules in [IOF_MASTERS, IOF_MASTERS_2027] {
            assert_eq!(least(rules, "long", Part::Qualification), 1);
            assert_eq!(least(rules, "long", Part::TopFinal), 2);
            assert_eq!(least(rules, "middle", Part::TopFinal), 2);
            assert_eq!(least(rules, "middle", Part::LowerFinal), 1);
        }
        assert_eq!((least(IOF_MASTERS, "long", Part::LowerFinal), least(IOF_MASTERS_2027, "long", Part::LowerFinal)), (2, 1));
    }

    #[test]
    fn a_shortened_race_keeps_to_the_long_ones_intervals() {
        let least = |rules, distance, class| minimum_interval(rules, distance, Part::Whole, class, 5);
        for class in ["F21E", "N70A"] {
            for rules in [MTFSZ_RANKED, IOF_MASTERS] {
                assert!(least(rules, "shortened", class).is_some());
                assert_eq!(least(rules, "shortened", class), least(rules, "long", class));
            }
            assert_eq!(least(MTFSZ_CHAMPIONSHIP, "shortened", class), least(MTFSZ_RANKED, "long", class), "no championship is shortened");
        }
    }

    #[test]
    fn a_championship_has_the_rulebooks_categories() {
        let stages = [json!({ "id": "s1" })];
        let names = |championship: &str| -> Vec<String> {
            championship_documents(championship, &stages).into_iter().filter(|(c, _)| *c == "categories").map(|(_, d)| d["name"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!(["uob", "hob", "kob", "eob", "rob", "ocsb", "pcsb", "ovb", "oevb", "orvb", "od"].map(|c| names(c).len()), [21, 31, 31, 29, 31, 21, 21, 21, 8, 7, 10]);
        assert_eq!(names("county_od"), names("od"), "a county's schools run in the same classes (A.8.3.1)");
        assert_eq!(names("uob")[..3], ["F35A", "F40A", "F45A"]);
        assert!(names("hob").contains(&"N14E".into()) && names("eob").contains(&"N16A".into()) && !names("eob").contains(&"N14A".into()));
        assert!(names("ocsb").contains(&"N125A".into()) && names("ocsb").contains(&"F205A".into()) && !names("ocsb").contains(&"N205A".into()));
        let straight: Vec<String> = championship_documents("rob", &stages).into_iter().filter(|(_, d)| d["final_only"] == true).map(|(_, d)| d["name"].as_str().unwrap().to_owned()).collect();
        assert_eq!(straight.len(), 10);
        assert!(straight.contains(&"F70A".into()) && straight.contains(&"N55A".into()) && !straight.contains(&"F65A".into()));
        let rows = |c: &str| championship_documents(c, &stages).into_iter().filter(|(to, _)| *to == "start_rows").count();
        assert_eq!((rows("ocsb"), rows("ovb"), rows("pcsb"), rows("hob")), (1, 1, 0, 0));
        let ids: std::collections::HashSet<String> = championship_documents("od", &stages).into_iter().map(|(_, d)| d["id"].as_str().unwrap().to_owned()).collect();
        assert_eq!(ids.len(), 10, "an id each");
    }

    #[test]
    fn the_usual_categories_beside_a_championship() {
        let beside = side_categories("rob", 31);
        let of = |standing: &str| beside.iter().filter(|c| c["standing"] == standing).map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>();
        assert_eq!((of(SIDE), of(UNRANKED)), (vec!["F12C", "N12C"], vec!["F10D", "N10D", "NYTH", "NYTR", "NYK", "NYSZ"]));
        assert_eq!((&beside[0]["position"], &beside[0]["id"], &beside[7]["free_start"]), (&json!(32), &json!("rob-f12c"), &json!(true)));
        assert!(beside.iter().all(|c| c["final_only"] == true) && side_categories("hob", 0).iter().all(|c| c["final_only"].is_null()));
        assert!(["eob", "uob", "ocsb", "od", "woc_long"].iter().all(|c| side_categories(c, 0).is_empty()));
        let all = vec![json!({ "id": "a", "standing": SIDE }), json!({ "id": "a-1", "base": "a" }), json!({ "id": "b" })];
        assert_eq!([0, 1, 2].map(|i| standing_of(&all, &all[i])), [SIDE.to_owned(), SIDE.to_owned(), String::new()]);
    }

    #[test]
    fn an_iof_championship_has_its_classes_and_its_start() {
        let stages = [json!({ "id": "s1" })];
        let docs = |championship: &str, of: &str| -> Vec<Value> {
            championship_documents(championship, &stages).into_iter().filter(|(c, _)| *c == of).map(|(_, d)| d).collect()
        };
        let names = |championship: &str| docs(championship, "categories").iter().map(|c| c["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(names("eyoc_sprint"), ["W16", "M16", "W18", "M18"]);
        assert_eq!((names("jwoc_long"), names("woc_middle")), (vec!["W20".to_owned(), "M20".into()], vec!["Women".to_owned(), "Men".into()]));
        assert_eq!((names("wmoc_forest").len(), names("wmoc_sprint")[23].as_str()), (24, "M90"));
        let relay = docs("eyoc_relay", "categories");
        assert_eq!((&relay[0]["sex"], &relay[0]["team_size"], &relay[0]["place_rules"]), (&json!("F"), &json!(3), &json!(["16", "16", "16"])));
        let sprint = docs("woc_sprint_relay", "categories");
        assert_eq!((sprint.len(), &sprint[0]["sex"], &sprint[0]["team_size"], &sprint[0]["min_women"]), (1, &json!("B"), &json!(4), &json!(2)));
        let starts = |championship: &str| docs(championship, "start_rows").iter().map(|r| r["interval_minutes"].as_i64().unwrap()).collect::<Vec<_>>();
        assert_eq!((starts("eyoc_sprint"), starts("jwoc_middle"), starts("woc_long")), (vec![1; 4], vec![2; 2], vec![3; 2]));
        let heats = championship_documents("woc_middle", &[json!({ "id": "q", "kind": "qualification" }), json!({ "id": "f", "kind": "final" })]);
        let (heats, rows): (Vec<_>, Vec<_>) = heats.into_iter().partition(|(to, _)| *to == "categories");
        assert_eq!((rows.len(), &rows[0].1["category_ids"], &rows[0].1["interval_minutes"]), (6, &json!([heats[2].1["id"]]), &json!(3)), "a line for each heat");
        assert_eq!(heats.iter().map(|(_, d)| d["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Women", "Men", "Women-1", "Women-2", "Women-3", "Men-1", "Men-2", "Men-3"]);
        assert_eq!((&heats[2].1["base"], &heats[2].1["stage_ids"], &heats[2].1["sex"]), (&json!("woc_middle-women"), &json!(["q"]), &json!("F")));
        assert_eq!((starts("woc_relay"), starts("woc_middle"), starts("wmoc_sprint")), (vec![0; 2], vec![], vec![]), "a heat and a final each start their own way");
    }

    #[test]
    fn the_iof_asks_a_minute_of_a_sprint_and_two_of_the_rest() {
        for rules in [IOF, IOF_2027] {
            assert_eq!(["sprint", "middle", "long", "", "ultra"].map(|d| minimum_interval(rules, d, Part::Whole, "Men", 40)), [Some(1), Some(2), Some(2), None, None]);
        }
    }

    #[test]
    fn in_an_only_final_the_oldest_are_placed_since_2027() {
        assert!(single_final_unplaced(IOF_MASTERS, "M85") && single_final_unplaced(IOF_MASTERS_2027, "M80"));
        assert!(!single_final_unplaced(IOF_MASTERS_2027, "W85") && !single_final_unplaced(IOF_MASTERS_2027, "M90"));
        assert!(!single_final_unplaced(MTFSZ_CHAMPIONSHIP, "F50"), "its own setting says it");
    }
}
