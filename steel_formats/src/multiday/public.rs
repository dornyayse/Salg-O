//! What a stage race hands out.
//!
//! Two things: today's stage, and the standings after it. The standings are the reason people
//! come back every evening, so the row's breakdown here is the day-by-day times rather than
//! controls — which is what a multi-day results board has always been, one column per day and
//! the total at the end.
//!
//! A separate function from the ones the operating screens call, deliberately: what a
//! function returns is what leaves the server.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::helpers::{field, index_by_id, integer, text, trimmed};
use crate::Request;

use super::overall::{class_of_result, compute_overall_from, counting_stages, index_results, stage_result_for};

/// One public stage of the event: `overall` or `stage_results`.
/// Whether a board has a place for a class: the standings are by category, a stage's board by the
/// heats and finals run in it, and a category divided there is not one beside them.
fn there_is_one(request: &Request<'_>, stage: &str, class: &Value) -> bool {
    let of = trimmed(class, "base");
    if stage == "overall" {
        return of.is_empty();
    }
    let Some(round) = which_stage(request) else { return true };
    let (round, id) = (field(round, "id"), field(class, "id"));
    let categories = request.data.get("categories");
    if !of.is_empty() {
        return super::splits::splits_on(categories, &of, &round).iter().any(|s| field(s, "id") == id);
    }
    // A team is entered in the category its places were divided from.
    super::teams::is_team_race(request)
        || super::splits::splits_on(categories, &id, &round).is_empty()
        || request
            .data
            .get("competitors")
            .iter()
            .any(|c| field(c, "category_id") == id && super::enters(c, &round) && super::splits::class_in(c, &round) == id)
}

pub fn public_view(request: &Request<'_>) -> Result<Value> {
    let stage = match request.input.get("stage") {
        Some(value) => text(value),
        None => "overall".to_owned(),
    };
    // **Only how many rounds there are**, for the page to decide what to offer before it asks
    // for a board: a competition run once has no standings worth a tab of their own.
    if stage == "rounds" {
        return Ok(json!({ "stage": stage, "rounds": public_rounds(request) }));
    }
    let rows = match stage.as_str() {
        "overall" => public_overall(request),
        "stage_results" => public_stage_times(request),
        "start_list" => public_start_list(request),
        _ => bail!("that is not one of this event's public stages"),
    };

    // With each its name in a link (`class_slugs`), so a board can say `?class=A`.
    let ordered = super::ordered_categories(request.data.get("categories"));
    let slugs = class_slugs(&ordered);
    let classes: Vec<Value> = ordered
        .into_iter()
        .zip(slugs)
        .filter(|(c, _)| there_is_one(request, &stage, c))
        .map(|(c, slug)| json!({ "id": field(c, "id"), "name": field(c, "name"), "slug": slug }))
        .collect();

    Ok(json!({
        "stage": stage,
        // **Which round**, by name, because on a series that is not something the caller can
        // work out from `stage`. A day's board is `stage_results` whichever day it is, and a
        // printed sheet has to head itself with the round it is of — the ids are documents, so
        // the only place the name exists is here.
        // Only a day has one. The standings are of the whole series and naming a round there
        // would head a printed sheet of totals with one day's name.
        "stage_name": match stage.as_str() {
            "stage_results" | "start_list" => which_stage(request).map(stage_label).unwrap_or_default(),
            _ => String::new(),
        },
        // The round's day, `YYYY-MM-DD`, which a start time is a time of: what a board needs
        // to count down to somebody's start.
        "stage_date": match stage.as_str() {
            "stage_results" | "start_list" => which_stage(request)
                .map(|s| super::stage::stage_date(request, s))
                .unwrap_or_default(),
            _ => String::new(),
        },
        // **The rounds, so a spectator can choose one.** A day's board is `stage_results`
        // whichever day it is, so nothing outside this crate can name the rounds — the public
        // page reads no collections at all, and showed whichever round the server picked with
        // no way to ask for another. On the standings there is nothing to choose between.
        // A day's legs are left off unless asked for (`public_stage_times`), and this says they
        // can be: the board fetches a row's when it is opened, a class's for its split table.
        "splits_on_request": stage == "stage_results",
        "rounds": match stage.as_str() {
            "stage_results" | "start_list" => public_rounds(request),
            _ => Vec::new(),
        },
        // In the organiser's order, which is the order the board and the sheets draw them in.
        "classes": classes,
        // **The teams**, where the competition is run in them (`use_teams`): made from the rows
        // above, so a team's total cannot disagree with the times it is the sum of.
        "team_form": super::teams::form_of(request),
        "teams": match stage.as_str() {
            "stage_results" | "overall" if super::teams::form_of(request) == super::teams::BEST => public_teams(request, &rows),
            "stage_results" if super::teams::is_team_race(request) => which_stage(request)
                .map(|round| {
                    let own = super::stage::compute_stage_rows_splitting(request, round, &|_| false);
                    super::teams::team_rows(request, round, &own)
                })
                .unwrap_or_default(),
            "overall" if super::teams::is_team_race(request) => super::teams::team_overall(request),
            _ => Vec::new(),
        },
        "rows": rows,
    }))
}

/// The team table: each team's **N best times added up** (`team_results_count`; every time
/// when it is empty), and ranked on that.
///
/// A team is its members — the entries whose `team_id` names it, and only those: the same
/// person entered again in another class is not a second member. A member's time is their
/// best finished one on this board.
///
/// A team with fewer than N finished is **incomplete**: no place, after the complete ones,
/// more finished first. With no N every team is complete and ranks first on how many
/// finished, then on the total, so a team is not ahead for having fewer people's times added.
fn public_teams(request: &Request<'_>, rows: &[Value]) -> Vec<Value> {
    let wanted = request
        .setting("team_results_count")
        .and_then(|v| match v {
            Value::String(s) => s.trim().parse::<i64>().ok(),
            other => integer(other),
        })
        .filter(|n| *n > 0)
        .map(|n| n as usize);
    let mut best: std::collections::HashMap<String, i64> = Default::default();
    for row in rows {
        if field(row, "status") != "OK" {
            continue;
        }
        let Some(time) = row.get("time_seconds").and_then(integer) else { continue };
        best.entry(field(row, "competitor_id")).and_modify(|b| *b = (*b).min(time)).or_insert(time);
    }
    let competitors = request.data.get("competitors");
    let class_of: std::collections::HashMap<String, String> = rows
        .iter()
        .map(|r| (field(r, "competitor_id"), field(r, "class_id")))
        .collect();

    struct Scored {
        team: Value,
        finished: usize,
        total: i64,
        complete: bool,
    }
    let mut scored: Vec<Scored> = request
        .data
        .get("teams")
        .iter()
        .map(|team| {
            let id = field(team, "id");
            let mut members: Vec<(Option<i64>, String, Value)> = competitors
                .iter()
                .filter(|c| field(c, "team_id") == id && !super::is_vacant(c))
                .map(|c| {
                    let cid = field(c, "id");
                    let time = best.get(&cid).copied();
                    let class = class_of.get(&cid).cloned().unwrap_or_else(|| field(c, "category_id"));
                    (time, field(c, "name"), json!({ "competitor_id": cid, "name": field(c, "name"), "class_id": class, "time_seconds": time }))
                })
                .collect();
            // Fastest first, then those with no time, by name.
            members.sort_by(|a, b| match (a.0, b.0) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.1.cmp(&b.1),
            });
            let finished = members.iter().filter(|m| m.0.is_some()).count();
            let counting = wanted.unwrap_or(finished).min(finished);
            let total: i64 = members.iter().filter_map(|m| m.0).take(counting).sum();
            let complete = wanted.is_none_or(|n| finished >= n) && finished > 0;
            let members: Vec<Value> = members
                .into_iter()
                .enumerate()
                .map(|(i, (time, _, mut m))| {
                    m["counts"] = json!(time.is_some() && i < counting);
                    m
                })
                .collect();
            Scored {
                team: json!({ "id": id, "name": field(team, "name"), "members": members }),
                finished,
                total,
                complete,
            }
        })
        .collect();
    scored.sort_by(|a, b| {
        b.complete
            .cmp(&a.complete)
            .then_with(|| if wanted.is_none() { b.finished.cmp(&a.finished) } else { std::cmp::Ordering::Equal })
            .then_with(|| if a.complete { std::cmp::Ordering::Equal } else { b.finished.cmp(&a.finished) })
            .then_with(|| a.total.cmp(&b.total))
            .then_with(|| field(&a.team, "name").cmp(&field(&b.team, "name")))
    });
    let leader = scored.first().filter(|s| s.complete).map(|s| (s.total, s.finished));
    let mut place = 0;
    let mut previous: Option<(usize, i64)> = None;
    scored
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let mut team = s.team;
            if s.complete {
                // Equal totals share a place, the next one skips.
                if previous != Some((s.finished, s.total)) {
                    place = i + 1;
                }
                previous = Some((s.finished, s.total));
                team["place"] = json!(place);
                team["diff_seconds"] = match leader {
                    Some((lead, n)) if wanted.is_some() || n == s.finished => json!(s.total - lead),
                    _ => Value::Null,
                };
            } else {
                team["place"] = Value::Null;
                team["diff_seconds"] = Value::Null;
            }
            team["time_seconds"] = if s.finished > 0 { json!(s.total) } else { Value::Null };
            team["counted"] = json!(wanted.unwrap_or(s.finished).min(s.finished));
            team["finished"] = json!(s.finished);
            team["complete"] = json!(s.complete);
            team
        })
        .collect()
}

/// The standings, each row carrying the days it is made of.
fn public_overall(request: &Request<'_>) -> Vec<Value> {
    let results = index_results(request);
    let rows = compute_overall_from(request, &results);
    let stages = counting_stages(request.data.get("stages"));
    let competitors = index_by_id(request.data.get("competitors"));

    let mut best: std::collections::HashMap<String, i64> = Default::default();
    for row in &rows {
        if field(row, "status") != "OK" {
            continue;
        }
        let Some(total) = row.get("total_seconds").and_then(integer) else { continue };
        let class = field(row, "category_id");
        best.entry(class).and_modify(|b| *b = (*b).min(total)).or_insert(total);
    }
    let mut best_percent: std::collections::HashMap<String, f64> = Default::default();
    for row in rows.iter().filter(|r| field(r, "status") == "OK") {
        if let Some(percent) = row.get("total_percent").and_then(Value::as_f64) {
            best_percent.entry(field(row, "category_id")).and_modify(|b| *b = b.min(percent)).or_insert(percent);
        }
    }

    let mut out = Vec::new();
    for row in &rows {
        let id = field(row, "competitor_id");
        let Some(competitor) = competitors.get(&id) else { continue };
        // A vacant place is a map held for a late entry, not somebody who ran: on a results
        // board it was a row of nobody, "incomplete", in every class with a spare.
        if super::is_vacant(competitor) {
            continue;
        }
        let class = field(row, "category_id");
        let total = row.get("total_seconds").and_then(integer);
        let behind = match (field(row, "status").as_str(), total, best.get(&class)) {
            ("OK", Some(total), Some(best)) => json!(total - best),
            _ => Value::Null,
        };
        out.push(json!({
            // Opaque, and what a printed slip's link names the runner by: the board finds
            // their row with it. Without it the link opened a board saying "not here yet".
            "competitor_id": id,
            "class_id": class,
            "place": row.get("place").cloned().unwrap_or(Value::Null),
            "name": field(competitor, "name"),
            "club": field(competitor, "club"),
            // "INCOMPLETE" and "NOT_TAKING_PART" are different answers and both are published
            // as they are: one is a card somebody still has to find, the other is a competitor
            // who entered four days of five and is complete at four.
            "status": field(row, "status"),
            "time_seconds": row.get("total_seconds").cloned().unwrap_or(Value::Null),
            "diff_seconds": behind,
            // Where percentages are added up, the sum the place is by, and how far behind.
            "percent": row.get("total_percent").cloned().unwrap_or(Value::Null),
            // Which final the place was run in, where the finals are the result.
            "heat": row.get("final").cloned().unwrap_or(Value::Null),
            "diff_percent": match (field(row, "status").as_str(), row.get("total_percent").and_then(Value::as_f64), best_percent.get(&field(row, "category_id"))) {
                ("OK", Some(percent), Some(best)) => json!(((percent - best) * 100.0).round() / 100.0),
                _ => Value::Null,
            },
            "splits": public_days(&stages, &results, &id, row.get("ran_in").map(text).as_deref(), request.data.get("categories")),
        }));
    }
    out
}

/// One competitor's day-by-day times, as the row's breakdown.
///
/// `seconds` is the running total after that day and `split_seconds` the day itself — the
/// same pair a course split carries, so one table renders both.
///
/// `ran_in`: only the days run in that class, for somebody who ran a round in another and is
/// listed in each class's standings with that class's days (`overall`); the others carry no
/// time and the name of the class they were run in (`class_name`), so the gap explains itself.
fn public_days(
    stages: &[&Value],
    results: &std::collections::HashMap<String, Value>,
    competitor_id: &str,
    ran_in: Option<&str>,
    categories: &[Value],
) -> Vec<Value> {
    let mut running = 0i64;
    // A heat or a final is its category's day.
    let base = |class: String| {
        categories
            .iter()
            .find(|c| field(c, "id") == class && super::splits::is_split(c))
            .map(|c| field(c, "base"))
            .unwrap_or(class)
    };
    stages
        .iter()
        .map(|stage| {
            let any = stage_result_for(results, &field(stage, "id"), competitor_id);
            let elsewhere = any
                .and_then(class_of_result)
                .map(&base)
                .filter(|own| ran_in.is_some_and(|class| own != class));
            if let Some(other) = elsewhere {
                let name = categories.iter().find(|c| field(c, "id") == other).map(|c| field(c, "name")).unwrap_or(other);
                return json!({
                    "stage_name": stage_label(stage),
                    "status": "",
                    "place": Value::Null,
                    "seconds": Value::Null,
                    "split_seconds": Value::Null,
                    "class_name": name,
                });
            }
            let result = any;
            let status = result
                .map(|r| match field(r, "status") {
                    s if s.is_empty() => "OK".to_owned(),
                    s => s,
                })
                .unwrap_or_default();
            let elapsed = result.and_then(|r| r.get("elapsed_seconds")).and_then(integer);
            if let (Some(elapsed), "OK") = (elapsed, status.as_str()) {
                running += elapsed;
            }
            json!({
                "stage_name": stage_label(stage),
                "status": status,
                // Where that stage placed them: a total is read as "how did they do in each".
                "place": result.and_then(|r| r.get("place")).cloned().unwrap_or(Value::Null),
                "seconds": elapsed.map(|_| json!(running)).unwrap_or(Value::Null),
                "split_seconds": elapsed.map(|e| json!(e)).unwrap_or(Value::Null),
            })
        })
        .collect()
}

/// One day's times on their own, ranked within the class they were run in.
///
/// `input.stage_id` picks the day; without one it is the last that counts, which is the one an
/// evening list is about.
///
/// The rows come from [`stage::compute_stage_rows`], which has already ranked them and has
/// already walked each card against the course it was read against. Both matter: a board that
/// ranked the day a second time here would be free to disagree with the finish screen about
/// who won it, and the legs cannot be recovered afterwards without knowing which of a card's
/// runs this day was.
fn public_stage_times(request: &Request<'_>) -> Vec<Value> {
    let Some(stage) = which_stage(request) else { return Vec::new() };

    let competitors = index_by_id(request.data.get("competitors"));
    // **The legs on request** (`splits`): a board is read for places and times, and walking
    // every card leg by leg was most of what it cost. `true` is every runner — the printed
    // split sheet; a class id is that class — its split table; `splits_for` one runner — a row
    // opened, and then only their row comes back.
    let input = request.input_object();
    let only = input.get("splits_for").map(text).filter(|id| !id.is_empty());
    let asked = input.get("splits").cloned().unwrap_or(Value::Null);
    let splits_for = |c: &Value| -> bool {
        match (&only, &asked) {
            (Some(id), _) => field(c, "id") == *id,
            (None, Value::Bool(all)) => *all,
            (None, Value::String(class)) => {
                !class.is_empty() && super::splits::class_in(c, &field(stage, "id")) == *class
            }
            _ => false,
        }
    };
    // Nobody's legs asked for: the round as it is already known, where it is.
    let no_legs = only.is_none() && !matches!(&asked, Value::Bool(true)) && !matches!(&asked, Value::String(class) if !class.is_empty());
    let ranked = if no_legs {
        super::stage::rows_without_legs(request, stage)
    } else {
        super::stage::compute_stage_rows_splitting(request, stage, &splits_for)
    };
    let ranked: Vec<Value> = match &only {
        Some(id) => ranked.into_iter().filter(|r| field(r, "competitor_id") == *id).collect(),
        None => ranked,
    };
    let free = super::free_start_classes(request.data.get("categories"));
    // A class whose course has variations shows no legs until the stage publishes them: the
    // controls say who ran what, and somebody is still to start.
    let secret: std::collections::HashSet<String> = if truthy(stage.get("variations_public")) {
        Default::default()
    } else {
        super::splits::docs_on(request, "courses", &field(stage, "id"))
            .iter()
            .filter(|c| super::course::Course::of(c).has_variations())
            .flat_map(|c| c.get("category_ids").and_then(Value::as_array).cloned().unwrap_or_default())
            .map(|c| text(&c))
            .collect()
    };

    let mut best: std::collections::HashMap<String, i64> = Default::default();
    for row in &ranked {
        if field(row, "status") != "OK" {
            continue;
        }
        let Some(elapsed) = row.get("elapsed_seconds").and_then(integer) else { continue };
        let class = field(row, "category_id");
        best.entry(class).and_modify(|b| *b = (*b).min(elapsed)).or_insert(elapsed);
    }

    let mut out: Vec<Value> = ranked
        .iter()
        .filter_map(|row| {
            let competitor = competitors.get(&field(row, "competitor_id"))?;
            // Nobody runs on a vacant place; see `public_overall`.
            if super::is_vacant(competitor) {
                return None;
            }
            // The class it was *run* in, not the one the competitor is in now: somebody who
            // changed class mid-series has times in two, and adding them together silently is
            // the mistake this format exists to avoid.
            let class = class_of_result(row)
                .unwrap_or_else(|| field(competitor, "category_id"));
            let elapsed = row.get("elapsed_seconds").and_then(integer);
            let behind = match (field(row, "status").as_str(), elapsed, best.get(&class)) {
                ("OK", Some(elapsed), Some(best)) => json!(elapsed - best),
                _ => Value::Null,
            };
            Some(json!({
                // See `public_overall`: what a slip's link finds the runner's row by.
                "competitor_id": field(row, "competitor_id"),
                "class_id": class,
                "place": row.get("place").cloned().unwrap_or(Value::Null),
                "name": field(competitor, "name"),
                "club": field(competitor, "club"),
                "status": field(row, "status"),
                "time_seconds": row.get("elapsed_seconds").cloned().unwrap_or(Value::Null),
                "diff_seconds": behind,
                // What the wrong controls cost, where the stage charges for them: a time thirty
                // seconds worse for no stated reason is a wrong time to whoever reads it.
                "penalty_seconds": if field(row, "status") == "OK" {
                    row.get("penalty_seconds").cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                },
                // The legs off the card, as the day was scored. A day's board is the one place
                // a spectator can see where the race was won, and it was publishing `[]`.
                "splits": if secret.contains(&class) {
                    json!([])
                } else {
                    row.get("splits").cloned().unwrap_or_else(|| json!([]))
                },
                // When somebody not read yet goes, so the board can say "not started yet" and
                // count down to it rather than call them out on the course.
                "start_time": if field(row, "status") == "RUNNING" {
                    row.get("start_seconds").cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                },
                // A free start goes whenever it is ready, so not read yet says nothing about
                // whether they have gone: the board leaves the status blank rather than
                // putting them on the course.
                "free_start": field(row, "status") == "RUNNING" && free.contains(&class),
            }))
        })
        .collect();
    // **The ones not read yet in the order they go**, after everybody with an answer: their
    // place on the board is their start, not the order the entries were typed in. A stable
    // sort, so the ranked rows keep the order the ranking gave them.
    let waiting = |row: &Value| field(row, "status") == "RUNNING";
    out.sort_by_key(|row| {
        if waiting(row) {
            (1, row.get("start_time").and_then(integer).unwrap_or(i64::MAX))
        } else {
            (0, 0)
        }
    });
    out
}

/// A yes, however a grid or a form wrote it.
fn truthy(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(true))) || value.map(text).as_deref() == Some("true")
}

/// One round's start list: who goes out, in what class, at what time.
///
/// **Not a results table with the times taken off.** It is ordered by the minute people set
/// off rather than by place, it has no time and no rank to show, and its rows are the ones
/// drawn rather than the ones read — a competitor who has not run yet is the entire content
/// of it. `ResultsBoard` and `PrintableSheet` both already know this shape; what was missing
/// was a format willing to answer for it.
///
/// **Vacant slots are kept**, with no name. They are places held for a late entry, and the
/// start line works from this sheet: a printed list that quietly closed the gaps would have
/// the person at the start box calling names against a list that does not match the one on
/// the wall. The published IOF file drops them, which is the other rule and the right one
/// there — a vacancy means nothing to a system reading the file.
fn public_start_list(request: &Request<'_>) -> Vec<Value> {
    let Some(stage) = which_stage(request) else { return Vec::new() };
    let stage_id = field(stage, "id");
    let zero = super::stage::zero_time(request, stage);
    let competitors = index_by_id(request.data.get("competitors"));
    // **A free-start class is on the start list, saying so.** Its runners go when they are
    // ready and are never drawn, so they have no row — or a row with no minute, where a map
    // was handed out — and a start list without them reads as though they are not running.
    // They come first, and the sheet prints "Free start" where the time would be.
    let free = super::free_start_classes(request.data.get("categories"));
    // Only who runs this round (`enters`): a draw made before somebody was taken off a day
    // still holds their row, and the list should not wait for a redraw to say so.
    let on_stage: Vec<&Value> = request
        .data
        .get("start_list")
        .iter()
        .filter(|row| field(row, "stage_id") == stage_id)
        .filter(|row| competitors.get(&field(row, "competitor_id")).is_none_or(|c| super::enters(c, &stage_id)))
        .collect();
    let listed: std::collections::HashSet<String> =
        on_stage.iter().map(|row| field(row, "competitor_id")).collect();
    // The bib each start goes out under in the IOF file, so the paper and the file agree.
    let bibs: std::collections::HashMap<String, String> = super::exchange::stage_bibs(request, &stage_id)
        .into_iter()
        .map(|b| (b.row_id, b.bib))
        .collect();
    let unlisted: Vec<Value> = request
        .data
        .get("competitors")
        .iter()
        .filter(|c| free.contains(&super::splits::class_in(c, &stage_id)))
        .filter(|c| super::enters(c, &stage_id))
        // Vacant places too: a free-start class's spare maps are places at its start like
        // anybody's, and the sheet lists them after the runners.
        .filter(|c| !listed.contains(&field(c, "id")))
        .map(|c| json!({ "competitor_id": field(c, "id"), "category_id": super::splits::class_in(c, &stage_id) }))
        .collect();

    let mut rows: Vec<(i64, bool, String, Value)> = on_stage
        .into_iter()
        .chain(unlisted.iter())
        .map(|row| {
            let competitor = competitors.get(&field(row, "competitor_id"));
            let class = match trimmed(row, "category_id") {
                empty if empty.is_empty() =>
                    competitor.map(|c| super::splits::class_in(c, &stage_id)).unwrap_or_default(),
                named => named,
            };
            let minute = row.get("start_minute").and_then(integer);
            let free_start = minute.is_none() && free.contains(&class);
            let name = competitor.map(|c| field(c, "name")).unwrap_or_default();
            // A row naming nobody, or a vacant entry: a place held, which the sheet marks.
            let vacant = competitor.is_none_or(|c| super::is_vacant(c));
            (
                if free_start { -1 } else { minute.unwrap_or(i64::MAX) },
                vacant,
                name.clone(),
                json!({
                    // The class the *row* names, falling back to the competitor's: a start
                    // list is drawn per class and a row may hold a slot nobody is in yet.
                    "class_id": class,
                    "name": name,
                    "club": competitor.map(|c| field(c, "club")).unwrap_or_default(),
                    // Seconds past midnight, which is what a start column renders. A row with
                    // no minute has no time rather than a time of zero — the two would print
                    // the same and mean opposite things.
                    "start_time": minute.map(|m| json!(zero + m * 60)).unwrap_or(Value::Null),
                    "free_start": free_start,
                    "vacant": vacant,
                    // For the organiser's printout, and **not published**: a card number is
                    // not something a signed-out visitor needs, and the sheet asks for these
                    // columns only when somebody picks them.
                    "bib": bibs
                        .get(&super::exchange::row_key(row))
                        .cloned()
                        .or_else(|| competitor.map(|c| trimmed(c, "bib")).filter(|b| !b.is_empty())),
                    "si_card": competitor.map(|c| trimmed(c, "si_card")).filter(|c| !c.is_empty()),
                    "hire_card": competitor.is_some_and(|c| c.get("hire_card") == Some(&Value::Bool(true))),
                }),
            )
        })
        .collect();
    // The order the start box calls them in, and names within a minute so a mass start reads
    // alphabetically rather than in whatever order the draw happened to write.
    // Within a minute, the vacant places after the runners — which for a free-start class,
    // all of whose rows share one, puts its spare places at the end of the class.
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    rows.into_iter().map(|(_, _, _, row)| row).collect()
}

/// The round a day's board is of: `input.stage_id`, or the last that counts.
///
/// One place, because two things ask: the rows, and the name at the top of them. They were the
/// same expression written twice, and a sheet headed with one round and filled with another is
/// a mistake nothing on the page would show.
fn which_stage<'a>(request: &'a Request<'a>) -> Option<&'a Value> {
    let wanted = request.input.get("stage_id").filter(|v| !v.is_null()).map(text);
    match wanted {
        // A round's id, or its slug as a link carries it (`?round=kozeptav`, [`round_slugs`]).
        Some(id) => request.data.get("stages").iter().find(|s| field(s, "id") == id).or_else(|| {
            let rounds = rounds_in_order(request);
            let slugs = round_slugs(&rounds);
            rounds.into_iter().zip(slugs).find(|(_, slug)| *slug == id.to_lowercase()).map(|(stage, _)| stage)
        }),
        // **In the rounds' own order**, which is day, then the hour, then the id — not the
        // day alone. Two rounds on one afternoon are the ordinary shape now, and sorting by
        // day cannot tell them apart: "the last one that counts" was whichever of the two
        // came back from the store first.
        None => rounds_in_order(request).into_iter().filter(counts).next_back(),
    }
}

/// The rounds, in the order they are run, whether or not they count towards the overall.
fn rounds_in_order<'a>(request: &'a Request<'a>) -> Vec<&'a Value> {
    super::stage::ordered_stages(request)
}

/// Whether a round is part of the overall. A round that is not is still a round to look at.
fn counts(stage: &&Value) -> bool {
    stage.get("counts").map(|c| c != &Value::Bool(false)).unwrap_or(true)
}

/// The rounds as a spectator's picker needs them: an id and what to call it.
///
/// **Every round, not only the counting ones.** A round left out of the overall was still
/// run, and its times are the thing the people who ran it came to look at.
fn public_rounds(request: &Request<'_>) -> Vec<Value> {
    let rounds = rounds_in_order(request);
    let slugs = round_slugs(&rounds);
    rounds
        .into_iter()
        .zip(slugs)
        .map(|(stage, slug)| json!({ "id": field(stage, "id"), "name": stage_label(stage), "slug": slug }))
        .collect()
}

/// Each round's name in a link (`?round=kozeptav`), in the order given — made as a class's is
/// ([`class_slugs`]) and lower-case, numbered where two rounds share a name, the id where a
/// round has no name at all.
pub fn round_slugs(rounds: &[&Value]) -> Vec<String> {
    let mut taken = std::collections::HashSet::new();
    rounds
        .iter()
        .map(|r| {
            let base = slug_of(field(r, "name")).to_lowercase();
            let base = if base.is_empty() { field(r, "id") } else { base };
            let mut slug = base.clone();
            let mut n = 2;
            while !taken.insert(slug.clone()) {
                slug = format!("{base}-{n}");
                n += 1;
            }
            slug
        })
        .collect()
}

/// A round's name, falling back to its id — which is wrong-looking, and better than blank.
fn stage_label(stage: &Value) -> String {
    match field(stage, "name") {
        name if name.is_empty() => field(stage, "id"),
        name => name,
    }
}

/// Each class's name in a link, in the order given: its own `slug` where it has one, else made
/// from its name — letters and digits kept as they are (`A`, `F21`), accents dropped, anything
/// else one `-`. Two that come out the same are told apart by a number (`F21`, `F21-2`), and a
/// name with nothing left in it falls back to the id. Compared without case by the board.
pub fn class_slugs(classes: &[&Value]) -> Vec<String> {
    let mut taken = std::collections::HashSet::new();
    classes
        .iter()
        .map(|c| {
            let own = trimmed(c, "slug");
            let base = slug_of(if own.is_empty() { field(c, "name") } else { own });
            let base = if base.is_empty() { field(c, "id") } else { base };
            let mut slug = base.clone();
            let mut n = 2;
            while !taken.insert(slug.to_lowercase()) {
                slug = format!("{base}-{n}");
                n += 1;
            }
            slug
        })
        .collect()
}

pub(super) fn slug_of(text: String) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let folded = match ch {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => "a",
            'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => "A",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'É' | 'È' | 'Ê' | 'Ë' => "E",
            'í' | 'ì' | 'î' | 'ï' => "i",
            'Í' | 'Ì' | 'Î' | 'Ï' => "I",
            'ó' | 'ò' | 'ô' | 'ö' | 'ő' | 'õ' => "o",
            'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Ő' | 'Õ' => "O",
            'ú' | 'ù' | 'û' | 'ü' | 'ű' => "u",
            'Ú' | 'Ù' | 'Û' | 'Ü' | 'Ű' => "U",
            c if c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => "-",
        };
        if folded == "-" {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push_str(folded);
        }
    }
    out.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_is_named_in_a_link_by_its_name_or_its_own_slug() {
        let classes = [
            json!({ "id": "x1", "name": "A" }),
            json!({ "id": "x2", "name": "Nyílt rövid" }),
            json!({ "id": "x3", "name": "F21 / E" }),
            json!({ "id": "x4", "name": "a" }),
            json!({ "id": "x5", "name": "!!" }),
            json!({ "id": "x6", "name": "Felnőtt", "slug": " my class " }),
        ];
        let refs: Vec<&Value> = classes.iter().collect();
        assert_eq!(class_slugs(&refs), ["A", "Nyilt-rovid", "F21-E", "a-2", "x5", "my-class"]);
    }

    /// A round is named in a link by its name, lower-case and without accents, numbered where
    /// two share one — and the public view finds it by that as by its id.
    #[test]
    fn a_round_is_named_in_a_link_and_found_by_it() {
        let rounds = [
            json!({ "id": "a", "name": "Középtáv", "date": "2026-12-19" }),
            json!({ "id": "b", "name": "Középtáv", "date": "2026-12-20" }),
            json!({ "id": "c", "name": "", "date": "2026-12-21" }),
        ];
        let refs: Vec<&Value> = rounds.iter().collect();
        assert_eq!(round_slugs(&refs), vec!["kozeptav", "kozeptav-2", "c"]);

        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let config = serde_json::Map::new();
        let mut data = crate::Collections::new();
        data.insert("stages", rounds.to_vec());
        for (asked, want) in [("kozeptav-2", "b"), ("b", "b"), ("KOZEPTAV", "a")] {
            let input = json!({ "stage": "start_list", "stage_id": asked });
            let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] };
            assert_eq!(which_stage(&request).map(|s| field(s, "id")), Some(want.to_owned()), "{asked}");
        }
    }
}

