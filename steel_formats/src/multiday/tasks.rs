//! **What is next**, for the organiser: the race's preparations in the order they are done, each
//! worked out from what the event holds. `docs/COMPETITION_SETUP.md`, *Teendők*.
//!
//! The readiness checks say what is missing from a collection; this says what to do, where, and
//! by when — and, once done, that it is. A format has no clock, so the caller says what day it
//! is (`input.today`) and a round already run asks for nothing more.

use std::collections::HashSet;

use chrono::{Duration, NaiveDate};
use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{field, integer, round_setting, text, trimmed};

use super::{splits, stage};

/// Done, worth reading for reassurance only.
const DONE: &str = "done";
/// The next thing: nothing else has to happen first.
const NEXT: &str = "next";
/// Something is wrong, or will be on the day.
const WARN: &str = "warn";
/// Waits for something above it.
const LATER: &str = "later";

fn task(id: &str, state: &str, message: &str, page: &str, values: Value) -> Value {
    json!({ "id": id, "state": state, "message": message, "page": page, "values": values })
}

/// Names for a sentence: the first few, and how many more.
fn some_of(names: &[String]) -> String {
    let shown = names.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > 4 { format!("{shown} +{}", names.len() - 4) } else { shown }
}

/// Whether a round has the thing `key` turns on; everything is on unless said otherwise.
fn uses(request: &Request<'_>, round: &Value, key: &str) -> bool {
    round_setting(request, Some(round), key).map(text).as_deref() != Some("false")
}

pub fn tasks(request: &Request<'_>) -> Vec<Value> {
    let today = request
        .input_object()
        .get("today")
        .and_then(Value::as_str)
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let mut out = Vec::new();

    let categories = request.data.get("categories");
    let entries: Vec<&Value> =
        request.data.get("competitors").iter().filter(|c| !super::is_vacant(c)).collect();
    let free = super::free_start_classes(categories);
    let federation = request
        .setting("registers")
        .and_then(Value::as_array)
        .is_some_and(|r| r.iter().any(|source| text(source) == "MTFSZ"));

    out.push(if categories.is_empty() {
        task("categories", NEXT, "Import the course file, or add the categories by hand", "courses", json!({}))
    } else {
        task("categories", DONE, "{count} categories", "categories", json!({ "count": categories.iter().filter(|c| !splits::is_split(c)).count() }))
    });

    let rounds = stage::ordered_stages(request);
    let upcoming: Vec<(&Value, String, Option<NaiveDate>)> = rounds
        .iter()
        .map(|round| {
            let date = NaiveDate::parse_from_str(&stage::stage_date(request, round), "%Y-%m-%d").ok();
            (*round, field(round, "name"), date)
        })
        .filter(|(_, _, date)| !matches!((date, today), (Some(date), Some(today)) if *date < today))
        .collect();

    // The heats of each qualification still to come, and the finals made from it.
    let coming = |round: &Value| upcoming.iter().any(|(u, _, _)| field(u, "id") == field(round, "id"));
    for round in rounds.iter().filter(|r| coming(r)) {
        let id = field(round, "id");
        let name = field(round, "name");
        match splits::kind_of(round).as_str() {
            splits::QUALIFICATION if !entries.is_empty() => {
                let wrong = splits::heats_to_draw(request, &id);
                let key = format!("heats-{id}");
                out.push(match wrong {
                    splits::HeatsState::NotNeeded => continue,
                    splits::HeatsState::ToDraw(names) => {
                        task(&key, NEXT, "{stage}: draw the heats once the entries are in ({names})", "finals", json!({ "stage": name, "names": some_of(&names) }))
                    }
                    splits::HeatsState::Stale(names) => {
                        task(&key, WARN, "{stage}: draw the heats again, the entries have changed ({names})", "finals", json!({ "stage": name, "names": some_of(&names) }))
                    }
                    splits::HeatsState::Drawn(count) => task(&key, DONE, "{stage}: {count} heats", "finals", json!({ "stage": name, "count": count })),
                });
            }
            super::knockout::KNOCKOUT => {
                let key = format!("finals-{id}");
                let changed = splits::finals_out_of_date(request, round);
                out.push(if !changed.is_empty() {
                    task(&key, WARN, "{stage}: the round before has changed for {names}", "finals", json!({ "stage": name, "names": some_of(&changed) }))
                } else if round.get("finals_made") == Some(&Value::Bool(true)) {
                    task(&key, DONE, "{stage}: the heats are made", "finals", json!({ "stage": name }))
                } else {
                    task(&key, LATER, "{stage}: make the heats when the round before is over", "finals", json!({ "stage": name }))
                });
            }
            splits::FINAL => {
                let Some(source) = splits::made_from(request, round) else { continue };
                let key = format!("finals-{id}");
                let changed = splits::finals_out_of_date(request, round);
                let read = request.readouts.iter().any(|r| field(r, "stage_id") == field(source, "id"));
                out.push(if !changed.is_empty() {
                    task(&key, WARN, "{stage}: the qualification has changed for {names}", "finals", json!({ "stage": name, "names": some_of(&changed) }))
                } else if round.get("finals_made") == Some(&Value::Bool(true)) {
                    task(&key, DONE, "{stage}: the finals are made", "finals", json!({ "stage": name }))
                } else {
                    task(&key, if read { NEXT } else { LATER }, "{stage}: make the finals when the qualification is over", "finals", json!({ "stage": name }))
                });
                // B A.4: three hours between the last start of the qualification, plus the winning
                // time, and the final of the same day.
                let sprint = stage::option_str(request, source, "distance", "") == "sprint";
                if request.setting_str("rules", "") == super::rules::MTFSZ_CHAMPIONSHIP
                    && sprint
                    && stage::stage_date(request, source) == stage::stage_date(request, round)
                    && let Some(last) = request
                        .data
                        .get("start_list")
                        .iter()
                        .filter(|r| field(r, "stage_id") == field(source, "id"))
                        .filter_map(|r| r.get("start_minute").and_then(integer))
                        .max()
                {
                    let earliest = stage::zero_time(request, source) + (last + 15 + 180) * 60;
                    if stage::zero_time(request, round) < earliest {
                        out.push(task(
                            &format!("rest-{id}"),
                            WARN,
                            "{stage}: by the rules it may start at {time} at the earliest, three hours after the qualification",
                            "stages",
                            json!({ "stage": name, "time": crate::helpers::clock_time(earliest)[..5] }),
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    // Run, and its variations still kept back.
    for round in &rounds {
        let id = field(round, "id");
        let date = NaiveDate::parse_from_str(&stage::stage_date(request, round), "%Y-%m-%d").ok();
        let run = matches!((date, today), (Some(date), Some(today)) if date <= today)
            && request.readouts.iter().any(|r| field(r, "stage_id") == id);
        let forked = request
            .data
            .get("courses")
            .iter()
            .any(|c| field(c, "stage_id") == id && super::course::Course::of(c).has_variations());
        if run && forked && round.get("variations_public") != Some(&Value::Bool(true)) {
            out.push(task(
                &format!("variations-{id}"),
                NEXT,
                "{stage}: publish the variations when the race is over",
                "stages",
                json!({ "stage": field(round, "name") }),
            ));
        }
    }

    for (round, name, _) in &upcoming {
        let id = field(round, "id");
        let runs = |class: &str| entries.iter().any(|e| super::splits::class_in(e, &id) == class && super::enters(e, &id));
        let courses = super::splits::docs_on(request, "courses", &id);
        let covered: HashSet<String> = courses
            .iter()
            .flat_map(|c| c.get("category_ids").and_then(Value::as_array).cloned().unwrap_or_default())
            .map(|c| text(&c))
            .collect();
        let without: Vec<String> = super::ordered_categories(categories)
            .into_iter()
            .filter(|c| !covered.contains(&field(c, "id")) && runs(&field(c, "id")))
            .map(|c| field(c, "name"))
            .collect();
        let key = format!("courses-{id}");
        out.push(if courses.is_empty() {
            let state = if categories.is_empty() { LATER } else { NEXT };
            task(&key, state, "Courses of {stage}: none yet", "courses", json!({ "stage": name }))
        } else if without.is_empty() {
            task(&key, DONE, "Courses of {stage}: {count}", "courses", json!({ "stage": name, "count": courses.len() }))
        } else {
            task(&key, WARN, "{stage}: no course for {names}", "courses", json!({ "stage": name, "names": some_of(&without) }))
        });
    }

    out.push(if entries.is_empty() {
        task("entries", if categories.is_empty() { LATER } else { NEXT }, "Entries: import a list, or add them one by one", "competitors", json!({}))
    } else {
        task("entries", DONE, "{count} entries", "competitors", json!({ "count": entries.len() }))
    });

    if super::teams::is_team_race(request) {
        team_tasks(request, &upcoming, &mut out);
    }

    for (round, name, date) in &upcoming {
        let id = field(round, "id");
        // A knock-out round's list and field come with its heats.
        if splits::kind_of(round) == super::knockout::KNOCKOUT {
            continue;
        }
        let running: Vec<&&Value> = entries.iter().filter(|e| super::enters(e, &id)).collect();
        if uses(request, round, "use_start_times") && stage::starts_from(request, round).0 != stage::STARTS_CHASE {
            let listed: HashSet<String> = request
                .data
                .get("start_list")
                .iter()
                .filter(|r| field(r, "stage_id") == id)
                .map(|r| field(r, "competitor_id"))
                .collect();
            let drawn: Vec<&&&Value> =
                running.iter().filter(|e| !free.contains(&super::splits::class_in(e, &id))).collect();
            // Somebody in no team has no start in a race of teams: the line-ups say so above.
            let teamless = super::teams::start_together(request);
            let missing = drawn
                .iter()
                .filter(|e| !listed.contains(&field(e, "id")) && !(teamless && trimmed(e, "team_id").is_empty()))
                .count();
            let key = format!("start-list-{id}");
            let mut draw = if drawn.is_empty() {
                task(&key, LATER, "Start list of {stage}", "start_list", json!({ "stage": name }))
            } else if listed.is_empty() {
                task(&key, NEXT, "Start list of {stage}: draw it once the entries are in", "start_list", json!({ "stage": name }))
            } else if missing > 0 {
                task(&key, WARN, "{stage}: {count} entries have no start time", "start_list", json!({ "stage": name, "count": missing }))
            } else {
                task(&key, DONE, "Start list of {stage}: {count} starts", "start_list", json!({ "stage": name, "count": drawn.len() }))
            };
            // Four days before, on the federation's portal (8.5).
            if federation && draw["state"] != DONE && let Some(date) = date {
                draw["due"] = json!((*date - Duration::days(4)).to_string());
            }
            out.push(draw);
        }
        if uses(request, round, "use_maps") && !running.is_empty() {
            let mut short = Vec::new();
            let mut counted = 0;
            for course in super::splits::docs_on(request, "courses", &id) {
                let Some(printed) = course.get("maps_printed").and_then(integer) else { continue };
                counted += 1;
                let classes = course.get("category_ids").and_then(Value::as_array).cloned().unwrap_or_default();
                let needed = running.iter().filter(|e| classes.iter().any(|c| text(c) == super::splits::class_in(e, &id))).count() as i64;
                if needed > printed {
                    short.push(format!("{} ({printed}/{needed})", course.get("number").map(text).unwrap_or_default()));
                }
            }
            let key = format!("maps-{id}");
            out.push(if !short.is_empty() {
                task(&key, WARN, "{stage}: too few maps for course {names}", "maps", json!({ "stage": name, "names": some_of(&short) }))
            } else if counted == 0 {
                task(&key, LATER, "Maps of {stage}: count the printed ones", "maps", json!({ "stage": name }))
            } else {
                task(&key, DONE, "Maps of {stage}: enough", "maps", json!({ "stage": name }))
            });
        }
    }
    out
}

/// The line-ups: who is in no team, what does not fit, and until when they may change.
fn team_tasks(request: &Request<'_>, upcoming: &[(&Value, String, Option<NaiveDate>)], out: &mut Vec<Value>) {
    let teams = request.data.get("teams");
    if teams.is_empty() {
        out.push(task("teams", NEXT, "Teams: add them, or take them over from the entries", "teams", json!({})));
        return;
    }
    let checked = super::teams::check_teams(request);
    let wrong: Vec<String> = checked["teams"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["notes"].as_array().is_some_and(|n| !n.is_empty()))
        .map(|t| field(t, "name"))
        .collect();
    let without = checked["without_team"].as_i64().unwrap_or(0);
    out.push(if !wrong.is_empty() {
        task("teams", WARN, "Something is not right with the line-up of {names}", "teams", json!({ "names": some_of(&wrong) }))
    } else if without > 0 {
        task("teams", WARN, "{count} entries are in no team", "teams", json!({ "count": without }))
    } else {
        task("teams", DONE, "{count} teams", "teams", json!({ "count": teams.len() }))
    });
    if checked["to_place"].as_i64().unwrap_or(0) > 0 {
        out.push(task("places", WARN, "The runners' places have changed: put them in the categories of their places", "teams", json!({})));
    }
    for (round, name, _) in upcoming {
        let Some((date, time)) = super::teams::line_ups_close(request, round) else { continue };
        let mut close = task(
            &format!("line-ups-{}", field(round, "id")),
            LATER,
            "{stage}: line-ups close at {time}",
            "teams",
            json!({ "stage": name, "time": time }),
        );
        close["due"] = json!(date);
        out.push(close);
    }
}
