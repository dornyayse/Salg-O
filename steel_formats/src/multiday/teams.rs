//! **Teams**: whose result a race is, where it is not a runner's. `docs/COMPETITION_SETUP.md`,
//! *Teams and relays*.
//!
//! A team is the entries whose `team_id` names it, each in a **place** of it (`team_place`): first,
//! second, third runner, or the leg of a relay. What the team's result is made of is the form:
//!
//! - [`SUM`] — every member's time added up; all of them valid.
//! - [`COLLECT`] — together at the start, each over the compulsory controls, the others found by
//!   anybody of them; the last one home is the result.
//! - [`RELAY`] — one after another, each from where the one before finished.
//!
//! The grouping of an individual race ([`BEST`], a club's best few) has a table of its own in
//! [`super::public`].

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{elapsed_between, field, integer, punch_time, rank_rows, text, trimmed};

use super::{course::Course, rules, splits, stage};

pub const NONE: &str = "false";
pub const BEST: &str = "true";
pub const SUM: &str = "sum";
pub const COLLECT: &str = "collect";
pub const RELAY: &str = "relay";

/// The race's form: the `use_teams` answer, a yes or no from when that was the whole question.
pub fn form_of(request: &Request<'_>) -> String {
    request.setting("use_teams").map(text).filter(|f| !f.is_empty()).unwrap_or_else(|| NONE.to_owned())
}

/// Whether the result is a team's.
pub fn is_team_race(request: &Request<'_>) -> bool {
    [SUM, COLLECT, RELAY].contains(&form_of(request).as_str())
}

pub fn place_of(member: &Value) -> i64 {
    member.get("team_place").and_then(integer).unwrap_or(0)
}

/// A team's members in their places; one nobody gave a place comes last.
fn members_of<'a>(request: &'a Request<'a>, team_id: &str) -> Vec<&'a Value> {
    let mut out: Vec<&Value> = request
        .data
        .get("competitors")
        .iter()
        .filter(|c| field(c, "team_id") == team_id && !super::is_vacant(c))
        .collect();
    out.sort_by_key(|c| (if place_of(c) > 0 { place_of(c) } else { i64::MAX }, field(c, "name")));
    out
}

/// How many a team of this category is: the category's own number, else the race's.
pub fn size_of(request: &Request<'_>, category: Option<&Value>) -> i64 {
    category
        .and_then(|c| c.get("team_size"))
        .and_then(integer)
        .filter(|n| *n > 0)
        .unwrap_or_else(|| request.setting_i64("team_size", 3).max(1))
}

/// The category a team is in: its own, else its first member's.
fn category_of(team: &Value, members: &[&Value]) -> String {
    match trimmed(team, "category_id") {
        none if none.is_empty() => members.first().map(|m| field(m, "category_id")).unwrap_or_default(),
        own => own,
    }
}

// ------------------------------------------------------------------ relay: when a leg begins

/// When each runner of a relay began, as a clock time: the first at the team's minute, the others
/// when the one before finished — or at the restart, for a team not changed over by then.
/// A runner whose turn has not come is not in it.
#[derive(Default)]
pub struct Legs {
    pub began: HashMap<String, i64>,
    pub restarted: HashSet<String>,
}

pub fn legs_of(request: &Request<'_>, round: &Value) -> Legs {
    let mut out = Legs::default();
    if form_of(request) != RELAY {
        return out;
    }
    let stage_id = field(round, "id");
    let zero = stage::zero_time(request, round);
    let minutes: HashMap<String, i64> = request
        .data
        .get("start_list")
        .iter()
        .filter(|r| field(r, "stage_id") == stage_id)
        .filter_map(|r| Some((field(r, "competitor_id"), r.get("start_minute").and_then(integer)?)))
        .collect();
    let finishes = finishes_on(request, &stage_id);
    let restart = (stage::option_str(request, round, "restart", "no") == "yes")
        .then(|| round.get("restart_time").and_then(crate::helpers::clock_seconds))
        .flatten();
    for team in request.data.get("teams") {
        let mut before: Option<i64> = None;
        for (leg, member) in members_of(request, &field(team, "id")).into_iter().enumerate() {
            let id = field(member, "id");
            let began = if leg == 0 {
                Some(zero + minutes.get(&id).copied().unwrap_or(0) * 60)
            } else {
                // Changed over in time, or sent off with the restart. With neither, not yet.
                let late = |at: i64| before.is_none_or(|b| elapsed_between(at, b) > 0);
                match restart {
                    Some(at) if late(at) => {
                        out.restarted.insert(id.clone());
                        Some(at)
                    }
                    _ => before,
                }
            };
            if let Some(began) = began {
                out.began.insert(id.clone(), began);
            }
            before = finishes.get(&id).copied();
        }
    }
    out
}

/// Each runner's finish on a stage, off the read that counts: the one somebody chose, else the
/// first with a finish on it.
pub fn finishes_on(request: &Request<'_>, stage_id: &str) -> HashMap<String, i64> {
    let tied = crate::helpers::cards_tied_in(request, stage_id);
    let mut by_card: HashMap<String, String> = HashMap::new();
    for person in request.data.get("competitors").iter().filter(|c| tied && super::enters(c, stage_id)) {
        by_card.entry(trimmed(person, "si_card")).or_insert_with(|| field(person, "id"));
    }
    let mut out: HashMap<String, (bool, String, i64)> = HashMap::new();
    for read in request.readouts.iter().filter(|r| field(r, "stage_id") == stage_id) {
        if read.get("in_results") == Some(&Value::Bool(false)) {
            continue;
        }
        let who = match crate::helpers::whose(read) {
            crate::helpers::Whose::Stated(id) => id.to_owned(),
            crate::helpers::Whose::Nobody => continue,
            crate::helpers::Whose::ByCard => match by_card.get(&trimmed(read, "card_number")) {
                Some(id) => id.clone(),
                None => continue,
            },
        };
        let Some(finish) = read.get("punches").and_then(Value::as_array).and_then(|p| punch_time(p, "FINISH")) else { continue };
        let chosen = read.get("in_results") == Some(&Value::Bool(true));
        let mine = (!chosen, field(read, "read_at"), finish);
        match out.get(&who) {
            Some(held) if (held.0, &held.1) <= (mine.0, &mine.1) => {}
            _ => {
                out.insert(who, mine);
            }
        }
    }
    out.into_iter().map(|(id, (_, _, finish))| (id, finish)).collect()
}

/// **Whose leg a read is, where one runner has several** (V 2.4.2, the 2×2 and 3×3 relays): each
/// leg is an entry of its own in the team, on the same card, and the card's reads are theirs in the
/// order they finished. By read; empty for anything but a relay with such a runner.
pub fn legs_of_reads(request: &Request<'_>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if form_of(request) != RELAY {
        return out;
    }
    for stage_id in stage::ordered_stage_ids(request) {
        if !crate::helpers::cards_tied_in(request, &stage_id) {
            continue;
        }
        let mut legs: HashMap<(String, String), Vec<&Value>> = HashMap::new();
        for person in request.data.get("competitors").iter().filter(|c| super::enters(c, &stage_id)) {
            let (team, card) = (trimmed(person, "team_id"), trimmed(person, "si_card"));
            if !team.is_empty() && !card.is_empty() {
                legs.entry((team, card)).or_default().push(person);
            }
        }
        for ((_, card), mut legs) in legs.into_iter().filter(|(_, legs)| legs.len() > 1) {
            legs.sort_by_key(|c| place_of(c));
            // A run read twice is one run.
            let mut runs: BTreeMap<i64, Vec<String>> = BTreeMap::new();
            for read in request.readouts.iter().filter(|r| trimmed(r, "card_number") == card) {
                let stamped = field(read, "stage_id");
                let mine = stamped == stage_id || stamped.is_empty();
                let finish = read.get("punches").and_then(Value::as_array).and_then(|p| punch_time(p, "FINISH"));
                if let (true, crate::helpers::Whose::ByCard, Some(finish)) = (mine, crate::helpers::whose(read), finish) {
                    runs.entry(finish).or_default().push(field(read, "id"));
                }
            }
            for (person, (_, reads)) in legs.iter().zip(runs) {
                out.extend(reads.into_iter().map(|read| (read, field(person, "id"))));
            }
        }
    }
    out
}

/// The card reads with what can be worked out said on them — whose leg, which knock-out round;
/// `None` where there is nothing to say.
pub fn told_apart(request: &Request<'_>) -> Option<Vec<Value>> {
    let legs = legs_of_reads(request);
    let rounds = super::knockout::rounds_of_reads(request);
    (!legs.is_empty() || !rounds.is_empty()).then(|| {
        let mut reads = request.readouts.to_vec();
        say(&mut reads, "competitor_id", &legs);
        say(&mut reads, "stage_id", &rounds);
        reads
    })
}

pub fn say(reads: &mut [Value], key: &str, by_read: &HashMap<String, String>) {
    for read in reads {
        if let Some(value) = by_read.get(&field(read, "id")) {
            read[key] = json!(value);
        }
    }
}

// ------------------------------------------------------------------ results

/// The worst of the members' verdicts, which is the team's: nobody's mistake is made up for.
const VERDICTS: [&str; 7] = ["DSQ", "MP", "OT", "DNF", "DNS", "NOTIME", "RUNNING"];

/// One stage's teams, placed within their categories. `rows` are the stage's own rows
/// (`stage::compute_stage_rows`), so a team's result is made of the times everybody else sees.
pub fn team_rows(request: &Request<'_>, round: &Value, rows: &[Value]) -> Vec<Value> {
    let form = form_of(request);
    let stage_id = field(round, "id");
    let by_runner: HashMap<String, &Value> = rows.iter().map(|r| (field(r, "competitor_id"), r)).collect();
    let categories = request.data.get("categories");
    let courses = splits::docs_on(request, "courses", &stage_id);
    let legs = legs_of(request, round);
    let judged: HashMap<String, i64> = request
        .data
        .get("finish_orders")
        .iter()
        .filter(|o| field(o, "stage_id") == stage_id)
        .filter_map(|o| Some((field(o, "competitor_id"), o.get("order").and_then(integer)?)))
        .collect();

    let mut out = Vec::new();
    for team in request.data.get("teams") {
        let members = members_of(request, &field(team, "id"));
        let category_id = category_of(team, &members);
        let category = categories.iter().find(|c| field(c, "id") == category_id);
        let size = size_of(request, category) as usize;
        let mut shown = Vec::new();
        let mut verdicts: Vec<String> = Vec::new();
        let mut times: Vec<i64> = Vec::new();
        let mut collected: HashSet<String> = HashSet::new();
        let mut so_far = 0;
        let mut whole = true;
        for member in &members {
            let id = field(member, "id");
            let row = by_runner.get(&id);
            // A later leg whose runner is still waiting is not out on the course.
            let status = match row.map(|r| field(r, "status")).unwrap_or_default() {
                running if running == "RUNNING" && form == RELAY && !legs.began.contains_key(&id) => "PENDING".to_owned(),
                none if none.is_empty() => "RUNNING".to_owned(),
                own => own,
            };
            let time = row.and_then(|r| r.get("elapsed_seconds")).and_then(integer);
            let running = row.and_then(|r| r.get("running_seconds")).and_then(integer);
            times.extend(time);
            if !matches!(status.as_str(), "OK" | "OOC") {
                verdicts.push(if status == "PENDING" { "RUNNING".to_owned() } else { status.clone() });
            }
            collected.extend(
                row.and_then(|r| r.get("collected")).and_then(Value::as_array).into_iter().flatten().map(text),
            );
            // The team's clock goes on over a leg that will not count.
            match time.or(running) {
                Some(leg) => so_far += leg,
                None => whole = false,
            }
            shown.push(json!({
                "competitor_id": id,
                "name": field(member, "name"),
                "class_id": splits::class_in(member, &stage_id),
                "place_in_team": place_of(member),
                "status": status,
                "time_seconds": time,
                "counts": time.is_some(),
                "after_seconds": if form == RELAY && whole { json!(so_far) } else { Value::Null },
                "restarted": legs.restarted.contains(&id),
                "collected": row.and_then(|r| r.get("collected")).cloned().unwrap_or(Value::Null),
            }));
        }
        let missing: Vec<String> = if form == COLLECT {
            stage::course_doc(&courses, &stage_id, &category_id)
                .map(|doc| Course::of(doc).to_collect())
                .unwrap_or_default()
                .into_iter()
                .filter(|code| !collected.contains(code))
                .collect()
        } else {
            Vec::new()
        };
        let everybody_in = times.len() == members.len() && members.len() >= size;
        let decided = trimmed(team, "status");
        let status = if !decided.is_empty() {
            decided
        } else if members.len() < size {
            "INCOMPLETE".to_owned()
        } else if let Some(worst) = VERDICTS.iter().find(|v| verdicts.iter().any(|own| own == *v)) {
            (*worst).to_owned()
        } else if !missing.is_empty() && everybody_in {
            // All home, and a control nobody went to.
            "MP".to_owned()
        } else {
            "OK".to_owned()
        };
        let total = (everybody_in && matches!(status.as_str(), "OK" | "OOC")).then(|| match form.as_str() {
            COLLECT => times.iter().copied().max().unwrap_or(0),
            _ => times.iter().sum(),
        });
        let last = members.last().map(|m| field(m, "id"));
        out.push(json!({
            "id": field(team, "id"),
            "name": field(team, "name"),
            "club": field(team, "club"),
            "bib": field(team, "bib"),
            "class_id": category_id,
            "status": status,
            "time_seconds": total,
            "finished": shown.iter().filter(|m| !matches!(m["status"].as_str(), Some("RUNNING" | "PENDING" | "DNS"))).count(),
            "size": size,
            "counted": times.len(),
            "complete": status == "OK",
            "missing": missing,
            "restarted": members.iter().any(|m| legs.restarted.contains(&field(m, "id"))),
            "finish_order": last.and_then(|id| judged.get(&id).copied()),
            "members": shown,
        }));
    }

    if form == RELAY {
        places_after_legs(&mut out);
    }
    // A team sent off again runs for a place behind everybody who changed over (IOF 24.8).
    let (again, straight): (Vec<Value>, Vec<Value>) = out.into_iter().partition(|t| t["restarted"] == true);
    let mut ahead: HashMap<String, i64> = HashMap::new();
    let mut placed = rank_rows(straight, "class_id", "time_seconds");
    for team in placed.iter().filter(|t| !t["place"].is_null()) {
        *ahead.entry(field(team, "class_id")).or_default() += 1;
    }
    for mut team in rank_rows(again, "class_id", "time_seconds") {
        if let Some(place) = team["place"].as_i64() {
            team["place"] = json!(place + ahead.get(&field(&team, "class_id")).copied().unwrap_or(0));
        }
        placed.push(team);
    }
    let mut best: HashMap<String, i64> = HashMap::new();
    for team in placed.iter().filter(|t| t["place"] == 1) {
        if let Some(time) = team["time_seconds"].as_i64() {
            best.insert(field(team, "class_id"), time);
        }
    }
    for team in &mut placed {
        team["diff_seconds"] = match (team["place"].as_i64(), team["time_seconds"].as_i64(), best.get(&field(team, "class_id"))) {
            (Some(_), Some(time), Some(best)) => json!(time - best),
            _ => Value::Null,
        };
        if let Some(object) = team.as_object_mut() {
            object.remove("finish_order");
        }
    }
    // Category by category in the organiser's order, each with its placed first.
    let order: HashMap<String, usize> =
        super::ordered_categories(categories).iter().enumerate().map(|(i, c)| (field(c, "id"), i)).collect();
    placed.sort_by_key(|t| {
        (
            order.get(&field(t, "class_id")).copied().unwrap_or(usize::MAX),
            t["place"].as_i64().unwrap_or(i64::MAX),
            std::cmp::Reverse(t["finished"].as_i64().unwrap_or(0)),
        )
    });
    placed
}

/// Where each team stood after every leg, among the teams of its category that had run it.
fn places_after_legs(teams: &mut [Value]) {
    let mut stood: BTreeMap<(String, usize), Vec<i64>> = BTreeMap::new();
    for team in teams.iter() {
        for (leg, member) in team["members"].as_array().into_iter().flatten().enumerate() {
            if let Some(after) = member["after_seconds"].as_i64() {
                stood.entry((field(team, "class_id"), leg)).or_default().push(after);
            }
        }
    }
    for team in teams.iter_mut() {
        let class = field(team, "class_id");
        for (leg, member) in team["members"].as_array_mut().into_iter().flatten().enumerate() {
            let Some(after) = member["after_seconds"].as_i64() else { continue };
            let ahead = stood.get(&(class.clone(), leg)).map_or(0, |all| all.iter().filter(|t| **t < after).count());
            member["after_place"] = json!(ahead + 1);
        }
    }
}

/// The standings of a race of several stages: every counting stage's team times added up.
pub fn team_overall(request: &Request<'_>) -> Vec<Value> {
    let mut totals: BTreeMap<String, (Value, i64, usize, bool)> = BTreeMap::new();
    let counting = super::overall::counting_stages(request.data.get("stages"));
    for round in &counting {
        let rows = stage::compute_stage_rows(request, round);
        for team in team_rows(request, round, &rows) {
            let id = field(&team, "id");
            let time = team["time_seconds"].as_i64().filter(|_| team["status"] == "OK");
            let held = totals.entry(id).or_insert_with(|| (team.clone(), 0, 0, true));
            match time {
                Some(time) => {
                    held.1 += time;
                    held.2 += 1;
                }
                None => held.3 = false,
            }
        }
    }
    let rows = totals
        .into_values()
        .map(|(mut team, total, stages, whole)| {
            let whole = whole && stages == counting.len() && stages > 0;
            team["time_seconds"] = if whole { json!(total) } else { Value::Null };
            team["status"] = json!(if whole { "OK" } else { "INCOMPLETE" });
            team["complete"] = json!(whole);
            team["members"] = json!([]);
            team
        })
        .collect();
    let mut placed = rank_rows(rows, "class_id", "time_seconds");
    let best: HashMap<String, i64> = placed
        .iter()
        .filter(|t| t["place"] == 1)
        .filter_map(|t| Some((field(t, "class_id"), t["time_seconds"].as_i64()?)))
        .collect();
    for team in &mut placed {
        team["diff_seconds"] = match (team["time_seconds"].as_i64(), best.get(&field(team, "class_id"))) {
            (Some(time), Some(best)) => json!(time - best),
            _ => Value::Null,
        };
    }
    placed
}

// ------------------------------------------------------------------ line-ups

/// Who may run one place of a team, off what the category says: an age (`14`, `16-18`, `35`), a
/// gender (`N`, `F`), or both. A youth's age is the most they may be, a senior's the least; `21` is
/// anybody's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Place {
    at_most: Option<i64>,
    at_least: Option<i64>,
    sex: Option<char>,
}

impl Place {
    fn read(rule: &str) -> Self {
        let upper = rule.to_uppercase();
        let sex = match upper.chars().find(|c| c.is_alphabetic()) {
            // Hungarian and English letters: F is férfi here, as on every class.
            Some('N' | 'W') => Some('F'),
            Some('F' | 'M') => Some('M'),
            _ => None,
        };
        // `FN14`: either.
        let sex = if upper.contains("FN") || upper.contains("NF") { None } else { sex };
        let age = upper.split(|c: char| !c.is_ascii_digit()).filter_map(|d| d.parse::<i64>().ok()).max();
        Self { at_most: age.filter(|a| *a <= 20), at_least: age.filter(|a| *a >= 35), sex }
    }
}

/// What does not fit about one team's line-up: `(message, values)`, for the team's page to say.
/// Nothing here stops anybody: an organiser may let a team run for the running.
pub fn line_up(request: &Request<'_>, team: &Value, year: i64) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let members = members_of(request, &field(team, "id"));
    let category_id = category_of(team, &members);
    let category = request.data.get("categories").iter().find(|c| field(c, "id") == category_id);
    let size = size_of(request, category) as usize;
    if members.len() < size {
        out.push(("{count} runners are missing", json!({ "count": size - members.len() })));
    } else if members.len() > size {
        out.push(("{count} runners too many", json!({ "count": members.len() - size })));
    }
    let mut seen = HashSet::new();
    for member in &members {
        let place = place_of(member);
        if place > 0 && !seen.insert(place) {
            out.push(("two runners in place {place}", json!({ "place": place })));
        }
    }
    let age = |m: &Value| m.get("birth_year").and_then(integer).filter(|y| *y > 1900).map(|y| year - y);
    let Some(category) = category else { return out };
    if let Some(least) = category.get("min_age_sum").and_then(integer).filter(|n| *n > 0) {
        // Somebody running several legs is one person.
        let mut people: Vec<&Value> = Vec::new();
        for member in &members {
            let same = |other: &&Value| {
                ["si_card", "name"].iter().all(|f| !trimmed(member, f).is_empty() && trimmed(member, f) == trimmed(other, f))
            };
            if !people.iter().any(same) {
                people.push(member);
            }
        }
        let ages: Vec<i64> = people.iter().filter_map(|m| age(m)).collect();
        if ages.len() < people.len() {
            out.push(("a birth year is missing, so the sum of ages is not known", json!({})));
        } else if members.len() >= size && ages.iter().sum::<i64>() < least {
            out.push(("the ages add up to {sum}, and at least {least} is needed", json!({ "sum": ages.iter().sum::<i64>(), "least": least })));
        }
    }
    let is = |m: &&&Value, sex: char| trimmed(m, "sex").starts_with(sex);
    if let Some(least) = category.get("min_women").and_then(integer).filter(|n| *n > 0)
        && members.len() >= size
        && members.iter().all(|m| !trimmed(m, "sex").is_empty())
        && (members.iter().filter(|m| is(m, 'F')).count() as i64) < least
    {
        out.push(("at least {least} of the team has to be a woman", json!({ "least": least })));
    }
    // A woman may run among the men, a man not among the women (V 6.1.4).
    if trimmed(category, "sex") == "F" {
        for man in members.iter().filter(|m| is(m, 'M')) {
            out.push(("{name} is a man in a women's category", json!({ "name": field(man, "name") })));
        }
    }
    let places: Vec<Place> =
        category.get("place_rules").and_then(Value::as_array).into_iter().flatten().map(|r| Place::read(&text(r))).collect();
    for (member, rule) in members.iter().zip(&places) {
        let name = field(member, "name");
        let sex = trimmed(member, "sex");
        if let Some(wanted) = rule.sex
            && !sex.is_empty()
            && !sex.starts_with(wanted)
        {
            out.push((
                if wanted == 'F' { "{name} runs a woman's leg" } else { "{name} runs a man's leg" },
                json!({ "name": name }),
            ));
        }
        match age(member) {
            Some(age) if rule.at_most.is_some_and(|most| age > most) => {
                out.push(("{name} is too old for the place: {age}, at most {most}", json!({ "name": name, "age": age, "most": rule.at_most })));
            }
            Some(age) if rule.at_least.is_some_and(|least| age < least) => {
                out.push(("{name} is too young for the place: {age}, at least {least}", json!({ "name": name, "age": age, "least": rule.at_least })));
            }
            _ => {}
        }
    }
    out
}

/// When a stage's line-ups close, as a day and a clock time; nothing where it has no deadline, or
/// no day to count from.
pub fn line_ups_close(request: &Request<'_>, round: &Value) -> Option<(String, String)> {
    let before = crate::helpers::round_setting(request, Some(round), "line_up_minutes").and_then(integer)?;
    let date = chrono::NaiveDate::parse_from_str(&stage::stage_date(request, round), "%Y-%m-%d").ok()?;
    let at = stage::zero_time(request, round) - before * 60;
    let day = date + chrono::Duration::days(at.div_euclid(86_400));
    Some((day.to_string(), crate::helpers::clock_time(at.rem_euclid(86_400))[..5].to_owned()))
}

/// `check_teams`: every team's line-up, and what does not fit about it.
pub fn check_teams(request: &Request<'_>) -> Value {
    let year = stage::ordered_stages(request)
        .first()
        .and_then(|s| stage::stage_date(request, s).get(..4).and_then(|y| y.parse().ok()))
        .unwrap_or(0);
    let teams: Vec<Value> = request
        .data
        .get("teams")
        .iter()
        .map(|team| {
            let members = members_of(request, &field(team, "id"));
            let category_id = category_of(team, &members);
            let category = request.data.get("categories").iter().find(|c| field(c, "id") == category_id);
            let notes: Vec<Value> =
                line_up(request, team, year).into_iter().map(|(message, values)| json!({ "message": message, "values": values })).collect();
            json!({ "id": field(team, "id"), "name": field(team, "name"), "size": size_of(request, category),
                    "category_id": category_id, "notes": notes })
        })
        .collect();
    let held: HashSet<String> = request.data.get("teams").iter().map(|t| field(t, "id")).collect();
    let without = request
        .data
        .get("competitors")
        .iter()
        .filter(|c| !super::is_vacant(c) && !held.contains(&field(c, "team_id")))
        .count();
    let to_place = place_members(request)["operations"].as_array().map_or(0, Vec::len);
    let line_ups: Vec<Value> = stage::ordered_stages(request)
        .into_iter()
        .filter_map(|round| line_ups_close(request, round).map(|(date, time)| json!({ "stage": field(round, "name"), "date": date, "time": time })))
        .collect();
    json!({ "teams": teams, "without_team": without, "to_place": to_place, "line_ups": line_ups, "form": form_of(request) })
}

/// Whether the first, second and third runners of a category have courses of their own here: a
/// championship's groups, a relay whose legs differ.
fn own_courses(request: &Request<'_>) -> bool {
    request.setting_str("team_courses", "same") == "own"
}

/// `place_members`: the categories the places of a team run in (`F21-1`, `F21-2`…) and every
/// member in the one their place says, on every stage — where the places have courses of their own.
pub fn place_members(request: &Request<'_>) -> Value {
    let mut operations = Vec::new();
    if is_team_race(request) && own_courses(request) {
        let categories = request.data.get("categories");
        let stages = stage::ordered_stage_ids(request);
        let used: HashSet<String> = request
            .data
            .get("teams")
            .iter()
            .map(|team| category_of(team, &members_of(request, &field(team, "id"))))
            .collect();
        let mut place_class: HashMap<(String, i64), String> = HashMap::new();
        for base in categories.iter().filter(|c| !splits::is_split(c) && used.contains(&field(c, "id"))) {
            for nth in 1..=size_of(request, Some(base)) {
                let (doc, operation) = splits::place_doc(request, base, &stages, nth);
                place_class.insert((field(base, "id"), nth), field(&doc, "id"));
                operations.extend(operation);
            }
        }
        for member in request.data.get("competitors").iter().filter(|c| !trimmed(c, "team_id").is_empty()) {
            let class = place_class.get(&(field(member, "category_id"), place_of(member)));
            let mut doc = member.clone();
            let mut rounds = member.get("round_classes").and_then(Value::as_object).cloned().unwrap_or_default();
            for stage_id in &stages {
                match class.filter(|_| super::enters(member, stage_id)) {
                    Some(class) => rounds.insert(stage_id.clone(), json!(class)),
                    None => rounds.remove(stage_id),
                };
            }
            if !(rounds.is_empty() && member.get("round_classes").is_none()) {
                doc["round_classes"] = Value::Object(rounds);
            }
            if doc != *member {
                operations.push(json!({ "op": "update", "plugin_id": "multiday", "collection": "competitors",
                                        "id": field(member, "id"), "doc": doc }));
            }
        }
    }
    json!({ "operations": operations })
}

/// `team_categories`: the categories of a championship (`championship`), those this race has by
/// that name already only told their size and places. Without one, which championships fit the form.
pub fn team_categories(request: &Request<'_>) -> Value {
    let form = form_of(request);
    let wanted = request.input_object().get("championship").map(text).unwrap_or_default();
    let categories = request.data.get("categories");
    let mut next = categories.iter().filter_map(|c| c.get("position").and_then(integer)).max().unwrap_or(0);
    let plain = |name: &str| name.to_lowercase().split_whitespace().collect::<String>();
    let operations: Vec<Value> = rules::team_categories(&wanted)
        .into_iter()
        .map(|c| {
            let held = categories.iter().find(|held| !splits::is_split(held) && plain(&field(held, "name")) == plain(&c.name));
            let mut doc = held.cloned().unwrap_or_else(|| {
                next += 1;
                json!({ "id": format!("{wanted}-{}", super::public::slug_of(c.name.clone()).to_lowercase()), "name": c.name, "position": next })
            });
            doc["team_size"] = json!(c.size);
            doc["min_age_sum"] = json!(c.min_age_sum);
            doc["min_women"] = json!(c.min_women);
            doc["place_rules"] = json!(c.places);
            json!({ "op": if held.is_some() { "update" } else { "create" }, "plugin_id": "multiday",
                    "collection": "categories", "id": field(&doc, "id"), "doc": doc })
        })
        .collect();
    let offered: Vec<&str> = rules::TEAM_CHAMPIONSHIPS.iter().filter(|(_, f)| *f == form).map(|(id, _)| *id).collect();
    json!({ "operations": operations, "championships": offered })
}

/// `make_teams`: the entries in no team put into teams of their club, category by category, as many
/// full teams as there are runners for. Who is left over stays without one; nobody is moved.
pub fn make_teams(request: &Request<'_>) -> Value {
    let teams = request.data.get("teams");
    let held: HashSet<String> = teams.iter().map(|t| field(t, "id")).collect();
    let mut free: BTreeMap<(String, String), Vec<&Value>> = BTreeMap::new();
    for person in request.data.get("competitors") {
        // Its own club, not the one it is linked with: a link is for keeping runners apart.
        let club = super::draw::club_key(&trimmed(person, "club"));
        if !super::is_vacant(person) && !club.is_empty() && !held.contains(&field(person, "team_id")) {
            free.entry((field(person, "category_id"), club)).or_default().push(person);
        }
    }
    let mut operations = Vec::new();
    let (mut made, mut left) = (0, 0);
    for ((category_id, _), mut people) in free {
        let category = request.data.get("categories").iter().find(|c| field(c, "id") == category_id);
        let size = size_of(request, category) as usize;
        people.sort_by_key(|c| field(c, "name"));
        let club = trimmed(people[0], "club");
        let before = teams.iter().filter(|t| trimmed(t, "club") == club && trimmed(t, "category_id") == category_id).count();
        let several = before > 0 || people.len() >= 2 * size;
        for (nth, members) in people.chunks(size).enumerate() {
            if members.len() < size {
                left += members.len();
                continue;
            }
            made += 1;
            let id = format!("team-{}", field(members[0], "id"));
            let name = if several { format!("{club} {}", before + nth + 1) } else { club.clone() };
            operations.push(json!({ "op": "create", "plugin_id": "multiday", "collection": "teams", "id": id,
                                    "doc": { "id": id, "name": name, "club": club, "category_id": category_id } }));
            for (at, member) in members.iter().enumerate() {
                let mut doc = (*member).clone();
                doc["team_id"] = json!(id);
                doc["team_place"] = json!(at + 1);
                operations.push(json!({ "op": "update", "plugin_id": "multiday", "collection": "competitors",
                                        "id": field(member, "id"), "doc": doc }));
            }
        }
    }
    json!({ "operations": operations, "teams": made, "left": left })
}

/// The teams a start list is drawn by, in place of runners: every team of `category`, with the
/// members it sends at once — all of them, or a relay's first leg.
pub fn units_of<'a>(request: &'a Request<'a>, category_id: &str, stage_id: &str) -> Vec<(&'a Value, Vec<&'a Value>)> {
    let relay = form_of(request) == RELAY;
    request
        .data
        .get("teams")
        .iter()
        .filter_map(|team| {
            let members = members_of(request, &field(team, "id"));
            (category_of(team, &members) == category_id).then_some((team, members))
        })
        .map(|(team, members)| {
            let going: Vec<&Value> = members.into_iter().filter(|m| super::enters(m, stage_id)).collect();
            (team, if relay { going.into_iter().take(1).collect() } else { going })
        })
        .filter(|(_, going)| !going.is_empty())
        .collect()
}

/// Whether teams go off as one: the whole team, or its first leg.
pub fn start_together(request: &Request<'_>) -> bool {
    [COLLECT, RELAY].contains(&form_of(request).as_str())
}

/// **Variations that even out inside every team** (V 20.3, B A.5.3.1.1): over the places sharing one
/// course each team has the same variations, in an order its neighbours do not have. By runner.
pub fn balanced(request: &Request<'_>, stage_id: &str, seed: i64) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if ![SUM, RELAY].contains(&form_of(request).as_str()) {
        return out;
    }
    let courses = splits::docs_on(request, "courses", stage_id);
    let mut by_category: BTreeMap<String, Vec<(i64, String, Vec<&Value>)>> = BTreeMap::new();
    for team in request.data.get("teams") {
        let members = members_of(request, &field(team, "id"));
        let minute = request
            .data
            .get("start_list")
            .iter()
            .find(|r| field(r, "stage_id") == stage_id && members.first().is_some_and(|m| field(m, "id") == field(r, "competitor_id")))
            .and_then(|r| r.get("start_minute").and_then(integer))
            .unwrap_or(0);
        by_category.entry(category_of(team, &members)).or_default().push((minute, field(team, "name"), members));
    }
    for (_, mut teams) in by_category {
        teams.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        for (nth, (_, _, members)) in teams.iter().enumerate() {
            // The members by what their courses have to share out: places with courses of their own
            // may run the same loops all the same.
            let mut on: BTreeMap<String, Vec<(&Value, Vec<Vec<char>>)>> = BTreeMap::new();
            for member in members.iter().filter(|m| super::enters(m, stage_id)) {
                let class = splits::class_in(member, stage_id);
                if let Some(course) = stage::course_doc(&courses, stage_id, &class).map(Course::of).filter(Course::has_variations) {
                    on.entry(course.loops()).or_default().push((member, course.letters()));
                }
            }
            // Somebody alone with their loops is dealt them with the rest of the course.
            for sharing in on.into_values().filter(|sharing| sharing.len() > 1) {
                let letters = &sharing[0].1;
                // Block by block, so that each of them evens out on its own.
                let mut codes = vec![String::new(); sharing.len()];
                for (block, options) in letters.iter().enumerate() {
                    let orders = super::forks::balanced_orders(sharing.len(), options.len());
                    let order = &orders[(nth * (block + 1) + block + seed.unsigned_abs() as usize) % orders.len()];
                    for (code, option) in codes.iter_mut().zip(order) {
                        code.push(options[*option]);
                    }
                }
                for ((member, _), code) in sharing.iter().zip(codes) {
                    out.insert(field(member, "id"), code);
                }
            }
        }
    }
    out
}

/// The shortest interval between teams the rules ask for: six to ten minutes at a collecting
/// championship (B A.3.4).
pub fn minimum_interval(request: &Request<'_>) -> Option<i64> {
    (form_of(request) == COLLECT && request.setting_str("rules", "") == rules::MTFSZ_CHAMPIONSHIP).then_some(6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_says_who_may_run_it() {
        let read = |rule: &str| {
            let p = Place::read(rule);
            (p.sex, p.at_most, p.at_least)
        };
        assert_eq!(read("14"), (None, Some(14), None));
        assert_eq!(read("FN16-18"), (None, Some(18), None));
        assert_eq!(read("20-21"), (None, None, None), "21 is anybody's");
        assert_eq!(read("N"), (Some('F'), None, None));
        assert_eq!(read("F35"), (Some('M'), None, Some(35)));
    }
}
