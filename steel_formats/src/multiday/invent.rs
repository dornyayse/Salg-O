//! Invented cards, for rehearsing a series before it is run.
//!
//! The same idea as [`crate::orienteering::invent`] and for the same reason — the second half
//! of the flow goes unexercised unless there is a field to exercise it with — with the one
//! thing a series adds: **a card belongs to a stage**. Every read invented here is stamped
//! with the stage it was invented for, so a two-round rehearsal produces two rounds rather
//! than one round read twice, and the standings it adds up are the standings Sunday will show.
//!
//! Which stage is `input.stage_id`; without one it is the first that has a start list drawn,
//! because that is the round somebody rehearsing is on.

use std::str::FromStr;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{cards_tied_in, field, find_by_id, index_by_id, integer, shuffle, text};

use super::stage::{course_for, ordered_stages, zero_time};

/// The stage a call is about, and the zero time to count its start minutes from.
///
/// Named explicitly where the caller knows. Where it does not — the host's own invent panel
/// sends only its proportions, and the invented station sends only a seed — it is **the first
/// drawn stage that is not finished**: drawn into, and still holding somebody the finish has
/// not read.
///
/// That last clause is what makes a two-round rehearsal possible from a control that cannot
/// name a round. "The first stage with a start list" would invent round one's cards for ever,
/// however many times somebody pressed it, and the second half of a same-day two-round race —
/// the half with the zero time that was wrong until this week — would never be rehearsed at
/// all. Self-advancing instead: fill round one, and the next press is round two.
fn chosen_stage<'a>(request: &'a Request<'a>) -> Result<&'a Value> {
    let wanted = request.input_object().get("stage_id").map(text).unwrap_or_default();
    let stages = ordered_stages(request);
    if stages.is_empty() {
        bail!("this event has no stages yet, so there is no stage to read a card into");
    }
    if !wanted.trim().is_empty() {
        return stages
            .into_iter()
            .find(|s| field(s, "id") == wanted)
            .ok_or_else(|| anyhow::anyhow!("that stage is not part of this event"));
    }

    let start_list = request.data.get("start_list");
    let drawn: Vec<&Value> = stages
        .iter()
        .copied()
        .filter(|s| start_list.iter().any(|e| field(e, "stage_id") == field(s, "id")))
        .collect();

    // Whoever is still owed a read, per stage. Counted over the reads rather than over the
    // results, because this is a question about what has been *recorded* and asking the
    // format would mean scoring every card to decide which one to invent next.
    let unread = |stage: &Value| {
        let stage_id = field(stage, "id");
        let read: std::collections::HashSet<String> = request
            .readouts
            .iter()
            .filter(|r| field(r, "stage_id") == stage_id)
            .map(|r| field(r, "card_number"))
            .collect();
        let cards: std::collections::HashMap<String, String> = request
            .data
            .get("competitors")
            .iter()
            .map(|c| (field(c, "id"), field(c, "si_card")))
            .collect();
        start_list
            .iter()
            .filter(|e| field(e, "stage_id") == stage_id)
            .filter_map(|e| cards.get(&field(e, "competitor_id")))
            .any(|card| !card.trim().is_empty() && !read.contains(card))
    };

    // The last drawn stage where everything is read, rather than the first: a series that has
    // been rehearsed all the way through should go on inventing cards for its final round
    // instead of starting the morning again.
    Ok(drawn
        .iter()
        .copied()
        .find(|s| unread(s))
        .or_else(|| drawn.last().copied())
        .unwrap_or(stages[0]))
}

/// This stage's start list, and nothing else's.
/// The course as one runner was dealt it, where it has variations.
fn dealt_course(request: &Request<'_>, stage_id: &str, class: &str, competitor: &str) -> Option<Vec<String>> {
    let courses = super::splits::docs_on(request, "courses", stage_id);
    let course = super::course::Course::of(super::stage::course_doc(&courses, stage_id, class)?);
    let dealt = super::stage::variations_drawn(request, stage_id);
    course.has_variations().then(|| course.written(dealt.get(competitor).map(String::as_str).unwrap_or_default()))
}

fn drawn_for<'a>(request: &'a Request<'a>, stage_id: &str) -> Vec<&'a Value> {
    request
        .data
        .get("start_list")
        .iter()
        .filter(|e| field(e, "stage_id") == stage_id)
        .collect()
}

/// When somebody goes in a stage, as seconds after midnight: the start check's minute (a late
/// start, a new start time) first, then the drawn one.
fn start_of(request: &Request<'_>, stage_id: &str, competitor_id: &str, zero: i64) -> Option<i64> {
    let moved = request
        .data
        .get("start_checks")
        .iter()
        .filter(|c| field(c, "stage_id") == stage_id && field(c, "competitor_id") == competitor_id)
        .find_map(|c| c.get("start_minute").and_then(integer));
    let drawn = || {
        drawn_for(request, stage_id)
            .into_iter()
            .filter(|e| field(e, "competitor_id") == competitor_id)
            .filter_map(|e| e.get("start_minute").and_then(integer))
            .next_back()
    };
    moved.or_else(drawn).map(|minute| zero + minute * 60).or_else(|| ticked_at(request, stage_id, competitor_id))
}

/// When a runner with no start of their own went: some second in the hour after zero time —
/// a free start, or no start times at all, is people setting off whenever they are ready, and
/// everybody leaving at zero would make every run look like a mass start.
///
/// From the seed, but mixed, since the seed also sets the pace and which control goes wrong.
fn free_start(zero: i64, seed: i64) -> i64 {
    zero + (seed.wrapping_mul(2_654_435_761) >> 7).rem_euclid(3_601)
}

/// When the start ticked somebody off, as seconds after the round's midnight — the start of a
/// runner in a class that starts when ready, who has no minute. From the tick's own timestamp
/// (`at`, UTC) on the round's clock: its offset, or Budapest's on its date.
fn ticked_at(request: &Request<'_>, stage_id: &str, competitor_id: &str) -> Option<i64> {
    let check = request.data.get("start_checks").iter().find(|c| {
        field(c, "stage_id") == stage_id
            && field(c, "competitor_id") == competitor_id
            && ["started", "late"].contains(&field(c, "status").as_str())
    })?;
    let at = chrono::DateTime::parse_from_rfc3339(&field(check, "at")).ok()?;
    let stage = ordered_stages(request).into_iter().find(|s| field(s, "id") == stage_id)?;
    let date = super::stage::stage_date(request, stage);
    let offset = match field(stage, "utc_offset").trim() {
        "" => request.setting_str("utc_offset", super::exchange::budapest_offset(&date)),
        own => own.to_owned(),
    };
    let local = at.with_timezone(&chrono::FixedOffset::from_str(&offset).ok()?);
    let day = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").ok()?;
    Some((local.naive_local() - day.and_hms_opt(0, 0, 0)?).num_seconds())
}

/// The caller's clock as seconds after **the round's** midnight: `now_seconds` is a time of
/// day on the device and `today` its date, so a round run yesterday is a day of seconds
/// further back. Without the date, everybody on yesterday's round started "later today" and
/// nobody had gone.
fn now_on_round(request: &Request<'_>, stage_id: &str, input: &serde_json::Map<String, Value>) -> Option<i64> {
    let now = input.get("now_seconds").and_then(integer)?;
    let Some(today) = input.get("today").map(text).filter(|t| !t.trim().is_empty()) else {
        return Some(now);
    };
    let stage = ordered_stages(request).into_iter().find(|s| field(s, "id") == stage_id)?;
    let parse = |d: &str| chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").ok();
    match (parse(&today), parse(&super::stage::stage_date(request, stage))) {
        (Some(today), Some(round)) => Some(now + (today - round).num_days() * 86_400),
        _ => Some(now),
    }
}

/// Whether the start ticked somebody off in a stage: started, or a late start.
fn went_off(request: &Request<'_>, stage_id: &str, competitor_id: &str) -> bool {
    request.data.get("start_checks").iter().any(|c| {
        field(c, "stage_id") == stage_id
            && field(c, "competitor_id") == competitor_id
            && ["started", "late"].contains(&field(c, "status").as_str())
    })
}

/// The outcomes the demo station can produce.
///
/// Listed so the interface can offer exactly what this understands, rather than hard-coding a
/// list that drifts from it.
pub fn readout_outcomes() -> Value {
    json!([
        { "id": "clean", "label": "A clean run" },
        { "id": "missing_control", "label": "Missed a control" },
        { "id": "wrong_order", "label": "Controls in the wrong order" },
        { "id": "extra_control", "label": "An extra control that is not on the course" },
        { "id": "no_finish", "label": "Retired: punches but never finished" },
        { "id": "no_start_punch", "label": "No start punch on the card" },
        { "id": "empty_card", "label": "An empty card" },
        { "id": "unknown_card", "label": "A card nobody entered" },
    ])
}

/// What each outcome did to the card, in a sentence.
///
/// A demo where you cannot tell an intentional mispunch from a bug is a demo that teaches
/// nothing.
fn note_for(outcome: &str) -> &str {
    match outcome {
        "clean" => "a clean run",
        "missing_control" => "one control missed in the middle of the course",
        "wrong_order" => "two controls punched the wrong way round",
        "extra_control" => "an extra control that is not on this course",
        "no_finish" => "went out and never finished",
        "no_start_punch" => "no start punch, so the drawn time has to be used",
        other => other,
    }
}


/// Invents one SI card read, into one stage.
pub fn invent_readout(request: &Request<'_>) -> Result<Value> {
    let input = request.input_object();
    let outcome = input.get("outcome").map(text).unwrap_or_else(|| "clean".to_owned());
    let seed = input.get("seed").and_then(integer).unwrap_or(1);
    let given_card = input.get("card_number").map(text).unwrap_or_default();
    let stage = chosen_stage(request)?;
    let stage_id = field(stage, "id");
    let zero = zero_time(request, stage);

    // A card that matches no entry. Deliberately not derived from anybody's real card, so it
    // cannot collide with one and quietly become a valid read.
    if outcome == "unknown_card" {
        let number = if given_card.trim().is_empty() {
            (8_000_000 + (seed % 999_999)).to_string()
        } else {
            given_card
        };
        let at = zero + 3600 + (seed % 1800);
        return Ok(json!({
            "readout": { "card_number": number, "stage_id": stage_id, "punches": [
                { "control": "START", "timestamp": at },
                { "control": "31", "timestamp": at + 240 },
                { "control": "FINISH", "timestamp": at + 900 },
            ] },
            "note": "a card nobody entered",
            "competitor_id": Value::Null,
        }));
    }

    // **A card put together by hand** (the composer, `formats/AddReadout.tsx`): exactly these
    // punches on exactly this card, so that what was typed goes through the reader as a card
    // does — the host puts the card's memory beside it, as for any run made up here.
    if let Some(exact) = input.get("exact") {
        let card = exact.get("card_number").map(text).unwrap_or_default();
        if card.trim().is_empty() {
            bail!("say which card these punches are on (card_number)");
        }
        return Ok(json!({
            "readout": {
                "card_number": card,
                "stage_id": stage_id,
                "punches": exact.get("punches").cloned().unwrap_or_else(|| json!([])),
            },
            "note": "a card put together by hand",
            "competitor_id": Value::Null,
        }));
    }

    let competitors = request.data.get("competitors");
    let start_list = drawn_for(request, &stage_id);
    // **Only runners who have gone**: ticked off at the start (started, or a late start) and
    // past their start — the start check's minute first, then the drawn one — by the clock the
    // caller sends, since a format has none. What a rehearsal of a finish wants once the start
    // is being rehearsed too: no card read for somebody still standing in the box.
    let started_only = input.get("started_only").and_then(Value::as_bool).unwrap_or(false);
    let now = now_on_round(request, &stage_id, input);
    if started_only && now.is_none() {
        bail!("say what time it is (now_seconds) to read only those who have started");
    }
    let tied = cards_tied_in(request, &stage_id);
    let courses_here = super::splits::docs_on(request, "courses", &stage_id);
    // **Several classes in a round** (`several_categories`): somebody already read may run
    // again, and a run may be on another class's course — what the setting exists for, so a
    // rehearsal of it has to produce both.
    let several = super::stage::several_categories(request, &stage_id);
    let named = input
        .get("competitor_id")
        .filter(|id| !text(id).is_empty())
        .and_then(|id| find_by_id(competitors, id));

    // Nobody in particular, asked for outright: a course's run with no entry behind it.
    let nobody = named.is_none() && input.get("nobody").and_then(Value::as_bool).unwrap_or(false);
    // A course named outright, whoever runs it.
    let asked_course: Option<Vec<String>> = input
        .get("course_id")
        .map(text)
        .filter(|id| !id.trim().is_empty())
        .and_then(|id| courses_here.iter().find(|c| field(c, "id") == id).cloned())
        .and_then(|course| course.get("controls").and_then(Value::as_array).map(|list| list.iter().map(text).collect()));

    let chosen: Option<&Value> = if nobody { None } else { match named {
        Some(chosen) => Some(chosen),
        None => {
            // Who has not been read **into this stage**. Read across the whole event it would
            // find nobody the moment round one was finished, and a rehearsal would stop at the
            // interval — which is the half of a two-round day that most needs rehearsing.
            //
            // Where cards are tied to entries a card read is that card's holder's run, so
            // "read" is by card. Where they are not, a card says nobody's name: read is by
            // runner — a read the desk has assigned, or one the caller says it already made
            // up for them (`exclude_competitors`), since it lands assigned to nobody.
            let mut already: std::collections::HashSet<String> = request
                .readouts
                .iter()
                // A read the desk never stamped counts too: on a one-round race, or before
                // anybody chose the round, that is every read there is.
                .filter(|r| {
                    let stamped = field(r, "stage_id");
                    stamped == stage_id || stamped.is_empty()
                })
                .map(|r| field(r, if tied { "card_number" } else { "competitor_id" }))
                .filter(|key| !key.is_empty())
                .collect();
            if !tied {
                for id in input.get("exclude_competitors").and_then(Value::as_array).into_iter().flatten() {
                    already.insert(text(id));
                }
            }
            let by_id = index_by_id(competitors);
            // Drawn, and — reading only who has gone — whoever the start ticked off without
            // a place on the list: a free starter, somebody entered at the box.
            let mut ids: Vec<String> = start_list
                .iter()
                .filter(|e| e.get("competitor_id").is_some_and(|c| !c.is_null()))
                .map(|e| field(e, "competitor_id"))
                .collect();
            // Cards not tied: anybody entered may come in — an event run like that often has
            // no start list at all.
            if !tied && !started_only {
                for c in competitors {
                    let id = field(c, "id");
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
            if started_only {
                for check in request.data.get("start_checks") {
                    let id = field(check, "competitor_id");
                    if field(check, "stage_id") == stage_id && !ids.contains(&id) && went_off(request, &stage_id, &id) {
                        ids.push(id);
                    }
                }
            }
            // Where people may run again, a third of the draws — and every draw once nobody is
            // left — reach for somebody whether or not they have been read.
            let again = several && seed.rem_euclid(3) == 0;
            let relay = super::teams::form_of(request) == super::teams::RELAY;
            let legs = super::teams::legs_of(request, stage);
            let home = super::teams::finishes_on(request, &stage_id);
            let candidates = |again: bool| -> Vec<&Value> {
                ids.iter()
                    .filter_map(|id| by_id.get(id).copied())
                    // Only who runs this round, whatever an older draw still lists.
                    .filter(|c| super::enters(c, &stage_id))
                    .filter(|c| {
                        if relay {
                            // Whose leg has begun and is not over; a runner of several legs has one card.
                            let id = field(c, "id");
                            return !field(c, "si_card").trim().is_empty() && legs.began.contains_key(&id) && !home.contains_key(&id);
                        }
                        if !tied {
                            return again || !already.contains(&field(c, "id"));
                        }
                        let card = field(c, "si_card");
                        !card.trim().is_empty() && (again || !already.contains(&card))
                    })
                    .collect()
            };
            let mut pool = candidates(again);
            if several && pool.is_empty() {
                pool = candidates(true);
            }
            let waiting: Vec<&Value> = pool
                .into_iter()
                // Five minutes out at least, so there is a run to have punched.
                .filter(|c| {
                    !started_only
                        || (went_off(request, &stage_id, &field(c, "id"))
                            && start_of(request, &stage_id, &field(c, "id"), zero)
                                .zip(now)
                                .is_some_and(|(start, now)| start <= now - 300))
                })
                .collect();
            if waiting.is_empty() && !tied && !started_only {
                // Nobody entered left to read: a run on one of the round's courses by somebody
                // the desk will add when the card comes in — the ordinary case on a day where
                // people turn up, take a card and go.
                None
            } else {
            if waiting.is_empty() && started_only {
                bail!(
                    "nobody who has started is still to be read — tick runners off at the \
                     start, or let the demo read anybody"
                );
            }
            if waiting.is_empty() {
                bail!(
                    "everybody drawn into this stage has been read already — draw the next \
                     stage, or pick somebody to read again"
                );
            }
            Some(shuffle(waiting, seed)[0])
            }
        }
    } };

    // A card the caller names instead of the one they were issued: somebody who ran on a
    // borrowed stick. The run is theirs and the card is not, which is exactly the case the
    // finish has to notice.
    //
    // Where cards are not tied to entries the caller names the card — one of those that go
    // round, kept by the demo station — and the read lands with nobody against it.
    let card = if !given_card.trim().is_empty() {
        given_card
    } else if let (true, Some(chosen)) = (tied, chosen) {
        field(chosen, "si_card")
    } else if nobody {
        // A number no entry was given, as `unknown_card` makes one.
        (8_000_000 + (seed.unsigned_abs() % 999_999)).to_string()
    } else {
        bail!("cards here are not tied to entries: say which card the run was on (card_number)");
    };
    if card.trim().is_empty() {
        bail!("that competitor has no SI card, so there is nothing to read");
    }

    let mut ran_in = Value::Null;
    let (controls, start_at) = match chosen {
        Some(chosen) => {
            let _class = find_by_id(
                request.data.get("categories"),
                chosen.get("category_id").unwrap_or(&Value::Null),
            )
            .ok_or_else(|| {
                anyhow::anyhow!("that competitor is in no category, so there is no course to run")
            })?;
            let own = super::splits::class_in(chosen, &stage_id);
            // The class the run is in: their own — or, where several are allowed, any class
            // with a course in this stage, theirs included, each as likely as the next. Even
            // rather than "half their own": a field entered in one class would otherwise run
            // half its cards there and split the rest. A caller may name the class.
            let asked = input.get("category_id").map(text).filter(|id| !id.trim().is_empty());
            let class = match asked {
                Some(asked) => asked,
                None if several => {
                    let running: Vec<String> = request
                        .data
                        .get("categories")
                        .iter()
                        .map(|c| field(c, "id"))
                        .filter(|id| {
                            course_for(&courses_here, &stage_id, id)
                                .is_some_and(|controls| !controls.is_empty())
                        })
                        .collect();
                    if running.is_empty() {
                        own.clone()
                    } else {
                        running[(seed.wrapping_mul(40_503) >> 3).unsigned_abs() as usize % running.len()].clone()
                    }
                }
                None => own.clone(),
            };
            let Some(controls) = asked_course
                .clone()
                .or_else(|| course_for(&courses_here, &stage_id, &class))
                .filter(|controls| !controls.is_empty())
            else {
                bail!("that class has no course for this stage, so there is nothing to run");
            };
            ran_in = json!(class);
            // Their start on this stage — a minute the start gave them first, then the drawn
            // one — so the elapsed time means something against the list.
            let id = field(chosen, "id");
            let controls = match super::teams::form_of(request).as_str() {
                super::teams::COLLECT => super::stage::course_doc(&courses_here, &stage_id, &class)
                    .map(|doc| {
                        let size = super::teams::size_of(request, find_by_id(request.data.get("categories"), &chosen["category_id"]));
                        super::course::Course::of(doc).share_of(super::teams::place_of(chosen).max(1) as usize - 1, size as usize)
                    })
                    .unwrap_or(controls),
                _ => dealt_course(request, &stage_id, &class, &id).unwrap_or(controls),
            };
            let began = super::teams::legs_of(request, stage).began.get(&id).copied();
            (controls, began.or_else(|| start_of(request, &stage_id, &id, zero)).unwrap_or_else(|| free_start(zero, seed)))
        }
        None => {
            // Nobody in particular: one of this round's courses, started some time in the
            // first two hours.
            let courses: Vec<Vec<String>> = request
                .data
                .get("courses")
                .iter()
                .filter(|course| field(course, "stage_id") == stage_id)
                .filter_map(|course| course.get("controls").and_then(Value::as_array))
                .map(|list| list.iter().map(text).collect::<Vec<String>>())
                .filter(|controls| !controls.is_empty())
                .collect();
            if courses.is_empty() {
                bail!("this stage has no course with controls, so there is nothing to run");
            }
            // The course asked for, or a class's; else any of the round's.
            let of_class = input
                .get("category_id")
                .map(text)
                .filter(|id| !id.trim().is_empty())
                .and_then(|class| course_for(&courses_here, &stage_id, &class));
            let pick = seed.unsigned_abs() as usize % courses.len();
            let controls = asked_course.clone().or(of_class).filter(|c| !c.is_empty()).unwrap_or_else(|| courses[pick].clone());
            (controls, free_start(zero, seed))
        }
    };
    let start_at = start_at + input.get("late_seconds").and_then(integer).unwrap_or(0);
    // Where a card's runs are told apart by when they started, one for a later stage starts after
    // the card's last run was over.
    let start_at = if crate::answers(Some(&Value::Object(request.config.clone())), "rounds_overlap", "true") {
        let over = request
            .readouts
            .iter()
            .filter(|r| field(r, "card_number") == card)
            .filter_map(|r| crate::helpers::punch_time_of(r, "FINISH"))
            .max();
        over.map_or(start_at, |over| start_at.max(over + 600))
    } else {
        start_at
    };
    let competitor = chosen.and_then(|c| c.get("id")).cloned().unwrap_or(Value::Null);

    if outcome == "empty_card" {
        return Ok(json!({
            "readout": { "card_number": card, "stage_id": stage_id, "punches": [] },
            "note": "an empty card — nothing on it at all",
            "competitor_id": competitor,
        }));
    }

    let percent = input.get("pace_percent").and_then(integer).unwrap_or(100).max(20);
    let base = (150 + (seed * 37) % 210) * percent / 100;

    let mut punches = Vec::new();
    if outcome != "no_start_punch" {
        punches.push(json!({ "control": "START", "timestamp": start_at }));
    }

    // Which control gets skipped or swapped: the middle of the course, never the last. A
    // missing *final* control is the one case a naive "did they punch enough" check still
    // catches, so it is the least useful thing to demonstrate.
    let pivot = controls.len() / 2;
    let mut order: Vec<String> = controls
        .iter()
        .enumerate()
        .filter(|(leg, _)| !(outcome == "missing_control" && *leg == pivot && controls.len() > 2))
        .map(|(_, c)| c.clone())
        .collect();
    if outcome == "wrong_order" && order.len() > 2 {
        order.swap(pivot, pivot - 1);
    }

    let mut at = start_at;
    for (i, control) in order.iter().enumerate() {
        at += base + (i as i64 * 23 + seed * 11) % 90;
        punches.push(json!({ "control": control, "timestamp": at }));
        if outcome == "extra_control" && i == pivot {
            at += 40;
            punches.push(json!({ "control": "99", "timestamp": at }));
        }
    }

    if outcome != "no_finish" {
        at += base;
        punches.push(json!({ "control": "FINISH", "timestamp": at }));
    }

    // A run that would end after now is squeezed to end half a minute ago: a card cannot be
    // read before its finish was punched.
    if let (true, Some(now)) = (started_only, now) {
        let span = now - 30 - start_at;
        let total = at - start_at;
        if total > span && span > 0 {
            for punch in &mut punches {
                if let Some(t) = punch.get("timestamp").and_then(integer).filter(|t| *t > start_at) {
                    punch["timestamp"] = json!(start_at + (t - start_at) * span / total);
                }
            }
        }
    }

    Ok(json!({
        "readout": { "card_number": card, "stage_id": stage_id, "punches": punches },
        "note": note_for(&outcome),
        "competitor_id": competitor,
        // The class whose course was run, which where several are allowed need not be theirs.
        "category_id": ran_in,
    }))
}

/// Invents the cards one stage's drawn competitors would hand in.
pub fn invent_punches(request: &Request<'_>) -> Result<Value> {
    let stage = chosen_stage(request)?;
    let stage_id = field(stage, "id");
    let start_list = drawn_for(request, &stage_id);
    if start_list.is_empty() {
        bail!("this stage has not been drawn yet, so nobody has a start time to punch from");
    }

    let input = request.input_object();
    let zero = zero_time(request, stage);
    let mispunch_every = input.get("mispunch_every").and_then(integer).unwrap_or(11);
    let dnf_every = input.get("dnf_every").and_then(integer).unwrap_or(17);
    let dns_every = input.get("dns_every").and_then(integer).unwrap_or(23);

    let competitors = index_by_id(request.data.get("competitors"));
    let categories = index_by_id(request.data.get("categories"));
    let courses = request.data.get("courses");
    let mut readouts = Vec::new();
    let mut nth = 0i64;

    for entry in start_list {
        // Vacant slots hold a place for a late entry; nobody punches them.
        if entry.get("competitor_id").is_none_or(Value::is_null) {
            continue;
        }
        let Some(competitor) = competitors.get(&field(entry, "competitor_id")) else { continue };
        let card = field(competitor, "si_card");
        if card.trim().is_empty() {
            continue;
        }
        let Some(category) = categories.get(&field(competitor, "category_id")) else { continue };
        let Some(controls) = course_for(courses, &stage_id, &field(category, "id")) else {
            continue;
        };
        let controls =
            dealt_course(request, &stage_id, &field(category, "id"), &field(entry, "competitor_id")).unwrap_or(controls);
        if controls.is_empty() {
            continue;
        }

        nth += 1;
        if nth % dns_every == 0 {
            continue;
        }
        let mispunches = nth % mispunch_every == 0 && controls.len() > 2;
        let retires = nth % dnf_every == 0;

        let start_at = zero + entry.get("start_minute").and_then(integer).unwrap_or(0) * 60;
        let mut punches = vec![json!({ "control": "START", "timestamp": start_at })];

        // A per-runner pace, so two runners on the same course do not tie. Offset by the
        // stage's day as well, so a competitor's two rounds are two different runs rather
        // than the same time twice — which would make every overall a dead heat.
        // A number for the stage, so two of them give two different runs: its day where it
        // has one, otherwise drawn from its id.
        let day = stage
            .get("day")
            .and_then(integer)
            .unwrap_or_else(|| field(stage, "id").bytes().map(i64::from).sum::<i64>() % 7 + 1);
        let pace = 150 + ((nth * 37) + day * 53) % 210;
        let mut at = start_at;
        for (leg, control) in controls.iter().enumerate() {
            // The runner who mispunches skips one control in the middle of the course, which
            // is the case a missing *final* control would not test: the sequence check has to
            // notice a gap, not just a short card.
            let skip = mispunches && leg == controls.len() / 2;
            at += pace + (leg as i64 * 23 + nth * 11) % 90;
            if !skip {
                punches.push(json!({ "control": control, "timestamp": at }));
            }
        }

        if !retires {
            at += pace;
            punches.push(json!({ "control": "FINISH", "timestamp": at }));
        }
        // Stamped, because the whole point is that this is *one round* of several.
        readouts.push(json!({ "card_number": card, "stage_id": stage_id, "punches": punches }));
    }

    Ok(json!({ "readouts": readouts }))
}


/// A programme of classes, and a course per round for them to run.
///
/// Separate from [`crate::invent::orienteering_programme`], which puts the controls on the
/// class with the start box leading them. A series keeps courses of their own — that is the
/// whole of this week's change — so inventing one has to invent both halves and tie them
/// together.
///
/// **Two courses per round**, not one per class: a course is shared, and a demo where every
/// class has a course to itself would rehearse the one arrangement that never happens and
/// hide the join entirely. Classes are dealt out between them, so both are populated whatever
/// the programme's size.
///
/// The classes are named rather than identified where they are being invented in the same
/// call — `jobs_http` swaps in the ids the store assigns — and identified where they already
/// exist, which is what an organiser pressing this on an event with a programme wants.
pub fn programme(request: &Request<'_>) -> Value {
    let seed = request.setting_i64("seed", crate::invent::SEED);
    let existing = request.data.get("categories");

    // Classes, without a control between them. The shared programme invents courses onto the
    // class and this format has nowhere to put them, so what is kept is the naming.
    let invented: Vec<Value> = if existing.is_empty() {
        with_open_classes(
            request,
            crate::invent::orienteering_programme(request)
                .into_iter()
                .map(|category| json!({ "name": field(&category, "name") }))
                .collect(),
        )
    } else {
        Vec::new()
    };

    // Whichever list is the real one: the classes this call is creating, or the ones the
    // event already has. A course names the first by name and the second by id.
    let names: Vec<String> = if invented.is_empty() {
        existing.iter().map(|c| field(c, "id")).collect()
    } else {
        invented.iter().map(|c| field(c, "name")).collect()
    };

    json!({ "categories": invented, "courses": courses_for(request, &names, seed, 2) })
}

/// **Open Beginner and Open Advanced**, in any programme of six classes or more, ticked
/// free start — the two a real event always offers to whoever turns up on the day, and the
/// two that start whenever they are ready. They take the last two places, so the programme
/// is still the size asked for, and the shared programme's own short open classes give way
/// to them rather than appearing twice.
fn with_open_classes(request: &Request<'_>, mut classes: Vec<Value>) -> Vec<Value> {
    if classes.len() < 6 {
        return classes;
    }
    let hungarian = request.setting_str("naming", "en") == "hu";
    let open = if hungarian {
        ["Nyílt Kezdő", "Nyílt Technikás"]
    } else {
        ["Open Beginner", "Open Advanced"]
    };
    let count = classes.len();
    classes.retain(|c| !["NYT", "NYK", "OA", "OB"].contains(&field(c, "name").as_str()));
    classes.truncate(count - open.len());
    classes.extend(open.iter().map(|name| json!({ "name": name, "free_start": true })));
    classes
}

/// How many courses a demo event gets per round unless it says otherwise.
///
/// Two, because one is a race where every class runs the same thing and three is more
/// bookkeeping than a rehearsal needs. It is a default rather than a rule: an organiser
/// practising a five-class event with five courses should be able to have one.
pub const COURSES_PER_ROUND: i64 = 2;

/// **A course per round for every class, with nobody left off one.**
///
/// The classes are dealt round-robin across however many courses were asked for, so each
/// runs exactly one course in each round and every course has somebody on it — which is the
/// state a demo event has to be in before a card can be read against anything, and the state
/// it was never in: `programme` invents courses only when it invents the classes too, so an
/// event whose classes came from an entry list had classes and no courses, and every read was
/// refused one class at a time.
///
/// Asking for more courses than there are classes gives one course per class and no empty
/// ones: an empty course is a readiness warning of its own, and inventing one to satisfy a
/// number nobody meant literally would be inventing a problem.
pub fn courses_for(
    request: &Request<'_>,
    names: &[String],
    seed: i64,
    wanted: i64,
) -> Vec<Value> {
    let per_round = wanted.clamp(1, names.len().max(1) as i64);
    let mut courses = Vec::new();
    for (round, stage) in ordered_stages(request).into_iter().enumerate() {
        let stage_id = field(stage, "id");
        let r = round as i64;
        // **Laid out the way a planner does.** Courses leave the start in runs of two to four
        // that share a first control, and every course in the stage comes in to one last
        // control before the finish — 100 or 200, out of the range the rest are drawn from.
        let last = if (seed + r) % 2 == 0 { "100" } else { "200" };
        let mut firsts: Vec<i64> = Vec::new();
        let mut run_left = 0;
        for nth in 0..per_round {
            let members: Vec<&String> =
                names.iter().skip(nth as usize).step_by(per_round as usize).collect();
            if members.is_empty() {
                continue;
            }
            if run_left == 0 {
                let run = firsts.len() as i64;
                run_left = 2 + (seed + r * 3 + run * 5) % 3;
                // A first control no other run in this stage leaves through.
                let mut first = 31 + (seed + r * 11 + run * 23) % 19;
                while firsts.contains(&first) {
                    first = 31 + (first - 31 + 1) % 19;
                }
                firsts.push(first);
            }
            run_left -= 1;
            let first = *firsts.last().unwrap_or(&31);
            // Three to seven controls between, from the 50s up, never the same twice running.
            let legs = 3 + ((seed + r * 7 + nth) % 5);
            let mut controls = vec![first.to_string()];
            for leg in 0..legs {
                let mut code = 50 + ((seed + r * 13 + nth * 29 + leg * 17) % 45);
                if controls.last() == Some(&code.to_string()) {
                    code = 50 + (code - 50 + 1) % 45;
                }
                controls.push(code.to_string());
            }
            controls.push(last.to_owned());
            courses.push(json!({
                "stage_id": stage_id,
                "controls": controls,
                "category_ids": members,
            }));
        }
    }
    courses
}

/// Courses for the classes an event **already has**, which is the case `programme` cannot
/// serve: it invents courses only alongside the classes it invents itself.
pub fn invent_courses(request: &Request<'_>) -> Result<Value> {
    let seed = request.setting_i64("seed", crate::invent::SEED);
    let names: Vec<String> =
        request.data.get("categories").iter().map(|c| field(c, "id")).collect();
    if names.is_empty() {
        bail!("there are no classes yet, so there is nobody to put on a course");
    }
    if ordered_stages(request).is_empty() {
        bail!("there are no stages yet, and a course belongs to one");
    }
    let wanted = request
        .input_object()
        .get("count")
        .and_then(integer)
        .unwrap_or(COURSES_PER_ROUND);
    Ok(json!({ "courses": courses_for(request, &names, seed, wanted) }))
}

/// A field to practise on: the shared one, plus what only this format's entries carry — a
/// birth year that fits the class, and a borrowed card on about one entry in eight, which is
/// what a club race lends. Added here rather than in the shared body for mikrosprint's reason:
/// an invented entry carrying a field its own format has never heard of proves the wrong thing.
pub fn entries(request: &Request<'_>) -> Result<Value> {
    let mut invented = crate::invent::invent_entries(request, |r| {
        programme(r).get("categories").and_then(Value::as_array).cloned().unwrap_or_default()
    })?;
    let input = request.input_object();
    let seed = input.get("seed").and_then(integer).unwrap_or(crate::invent::SEED);
    // The plugin has no clock, so the year comes from the caller.
    let year = input.get("year").and_then(integer).unwrap_or(crate::invent::SEED / 10_000);

    // What each class is called: an id for one already stored, the name for one invented in
    // this same call (the shared body writes whichever it has).
    let mut named: std::collections::HashMap<String, String> = Default::default();
    for category in request.data.get("categories") {
        named.insert(field(category, "id"), field(category, "name"));
    }
    if let Some(made) = invented.get("categories").and_then(Value::as_array) {
        for category in made {
            named.insert(field(category, "name"), field(category, "name"));
        }
    }
    let hungarian = crate::invent::hungarian_classes(named.values().map(String::as_str));
    if let Some(people) = invented.get_mut("competitors").and_then(Value::as_array_mut) {
        for (i, person) in people.iter_mut().enumerate() {
            let i = i as i64;
            let class = named.get(&field(person, "category_id")).cloned().unwrap_or_default();
            if let Some(object) = person.as_object_mut() {
                object.insert(
                    "birth_year".to_owned(),
                    json!(crate::invent::birth_year_for(&class, year, seed + i)),
                );
                object.insert("hire_card".to_owned(), json!((seed + i * 7) % 8 == 0));
                if let Some(sex) = crate::invent::sex_for(&class, hungarian) {
                    object.insert("sex".to_owned(), json!(sex));
                }
            }
        }
        weekend(people, &super::stage::ordered_stage_ids(request), seed);
    }
    Ok(invented)
}

/// **Who runs which day**, where there are several: most of a field runs them all, and a real
/// weekend has the rest too — one in ten in for the first day alone, one in ten for the last,
/// and one in twenty a stick lent across the days (a child on each, one card number). Only
/// the first and last rounds are given out, so with two rounds every shape a two-day race
/// meets is in the field.
fn weekend(people: &mut [Value], rounds: &[String], seed: i64) {
    let (Some(first), Some(last)) = (rounds.first(), rounds.last()) else { return };
    if first == last {
        return;
    }
    let mut i = 0;
    while i < people.len() {
        let roll = (seed + i as i64 * 13).rem_euclid(20);
        match roll {
            0 | 1 => people[i]["stage_ids"] = json!([first]),
            2 | 3 => people[i]["stage_ids"] = json!([last]),
            4 if i + 1 < people.len() => {
                let card = people[i].get("si_card").cloned().unwrap_or(Value::Null);
                people[i]["stage_ids"] = json!([first]);
                people[i + 1]["stage_ids"] = json!([last]);
                people[i + 1]["si_card"] = card;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
}
