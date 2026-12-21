//! The standings: the stage times that count, added up.

use serde_json::{Value, json};

use crate::helpers::{field, integer, rank_rows, text};
use crate::Request;

/// Stages that count towards the overall, in day order.
///
/// A stage is counting unless it says otherwise, so a training or spectator stage can be
/// excluded without deleting its results.
pub fn counting_stages(stages: &[Value]) -> Vec<&Value> {
    // **The rounds' own order**, not the day alone: the standings sum the days in this order
    // and the board's day-by-day columns are built from it, so two rounds of one afternoon
    // sorted by day were two columns in whichever order the store held them.
    super::stage::in_run_order(stages)
        .into_iter()
        .filter(|s| s.get("counts").map(|c| c != &Value::Bool(false)).unwrap_or(true))
        .collect()
}

/// Whether a status means "deliberately not in this stage".
///
/// Not Taking Part, and the distinction is the whole point: a competitor who
/// entered four days of five is complete at four, while one whose card has not been read is
/// a job somebody has to do before the results go up.
fn is_not_taking_part(status: &str) -> bool {
    let s = status.to_uppercase();
    s == "NTP" || s == "NOT_TAKING_PART"
}

/// The class a stage result was run in, or `None` when it does not say.
///
/// Recorded on the result rather than looked up on the competitor, because a competitor
/// changes class and their earlier days do not: the class they ran day one in is a fact
/// about day one.
pub fn class_of_result(result: &Value) -> Option<String> {
    let class = field(result, "category_id");
    if class.is_empty() { None } else { Some(class) }
}

/// Every stage result, keyed `{stage_id}|{competitor_id}`.
///
/// **Timed from the cards**, through [`stage::stage_times`], rather than read out of the
/// `stage_results` collection the way this used to be. The cards are the record; a stored
/// copy of a day would be a second answer free to disagree with them, and the standings
/// would be stale for as long as nobody had pressed anything. A day somebody *has* answered
/// for by hand still wins — that decision is applied inside `stage_times`, in one place, so
/// every screen sees the same day.
pub fn index_results(request: &Request<'_>) -> std::collections::HashMap<String, Value> {
    let mut out = std::collections::HashMap::new();
    for (stage_id, rows) in super::stage::stage_times(request) {
        for row in rows {
            out.insert(format!("{stage_id}|{}", field(&row, "competitor_id")), row);
        }
    }
    out
}

/// The competitor's result on one stage, if there is one.
pub fn stage_result_for<'a>(
    results: &'a std::collections::HashMap<String, Value>,
    stage_id: &str,
    competitor_id: &str,
) -> Option<&'a Value> {
    results.get(&format!("{stage_id}|{competitor_id}"))
}

/// **Whether this competition has an overall result at all, and what it is made of.**
///
/// Not every competition has one. A single race's overall would be its only round said twice,
/// and a qualification that exists to seed a final is not half of a total — which is why the
/// formats that ran those shapes each had their own answer, and why this is now an answer the
/// organiser gives.
pub const OVERALL_NONE: &str = "none";
/// The times added up — the stage race, and the default.
pub const OVERALL_SUM: &str = "sum";
/// The last counting round decides, earlier ones only leading to it.
pub const OVERALL_LAST: &str = "last";
/// Each round's time as a percentage of that round's winner in the class, added up: the rounds
/// weigh the same whatever their length (MTFSZ 21.2.1). Lowest wins; a clean sweep of three
/// rounds is 300.
pub const OVERALL_PERCENT: &str = "percent";
/// The finals themselves: everybody placed in the A final, then everybody in the B.
pub const OVERALL_FINALS: &str = "finals";

/// The result of a race decided in finals: one list per category, each final's places behind the
/// whole of the one above — winning the B final does not beat finishing last in the A.
fn finals_of(
    request: &Request<'_>,
    stage: &Value,
    results: &std::collections::HashMap<String, Value>,
) -> Vec<Value> {
    let categories = request.data.get("categories");
    let stage_id = field(stage, "id");
    let mut lists: std::collections::BTreeMap<String, Vec<(i64, i64, f64, Value)>> = Default::default();
    for competitor in request.data.get("competitors").iter().filter(|c| !super::is_vacant(c)) {
        let id = field(competitor, "id");
        let found = stage_result_for(results, &stage_id, &id);
        if found.is_none() && super::enters(competitor, &stage_id) {
            continue;
        }
        let class = found.and_then(class_of_result).unwrap_or_else(|| field(competitor, "category_id"));
        let split = categories.iter().find(|c| field(c, "id") == class);
        let nth = split.filter(|c| super::splits::is_split(c)).and_then(|c| c.get("split")).and_then(integer).unwrap_or(1);
        let status = found.map(|r| field(r, "status")).unwrap_or_else(|| "NOT_TAKING_PART".to_owned());
        let place = found.and_then(|r| r.get("place")).and_then(integer);
        let total = found.and_then(|r| r.get("elapsed_seconds")).cloned().unwrap_or(Value::Null);
        let after = if place.is_some() { 0 } else if status == "OOC" { 1 } else { 2 };
        // Unplaced last in the whole list, whatever final they ran.
        let behind = total.as_f64().unwrap_or(f64::MAX);
        lists.entry(super::splits::base_of(categories, &class)).or_default().push((
            if place.is_some() { nth } else { i64::MAX - 2 + after },
            place.unwrap_or(i64::MAX),
            behind,
            json!({
                "competitor_id": id,
                "total_seconds": total,
                "stages_counted": i64::from(found.is_some()),
                "stages_absent": 0,
                "status": status,
                "place": Value::Null,
                "final": split.filter(|c| super::splits::is_split(c)).map(|c| field(c, "name")),
            }),
        ));
    }
    let mut out = Vec::new();
    for (base, mut rows) in lists {
        rows.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)));
        let mut ahead = 0;
        let mut seen = 0;
        let mut within = 0;
        for (nth, place, _, mut row) in rows {
            if nth != within {
                (within, ahead) = (nth, seen);
            }
            row["category_id"] = json!(base);
            if place != i64::MAX {
                seen += 1;
                row["place"] = json!(ahead + place);
            }
            out.push(row);
        }
    }
    out
}

/// The standings, as this competition works them out.
///
/// The method applies **here and not in [`compute_overall_over`]**, which is the machinery the
/// chase and the seeded draw ask for the standings *so far*: those want the running total
/// whatever the competition's own answer is, and a final seeded by "the last stage decides"
/// would be seeded by the round that has not happened.
pub fn compute_overall(request: &Request<'_>) -> Vec<Value> {
    // No overall, nothing to work out.
    if request.setting_str("overall", OVERALL_SUM) == OVERALL_NONE {
        return Vec::new();
    }
    compute_overall_from(request, &index_results(request))
}

/// As [`compute_overall`], from the stages' results the caller already worked out — the public
/// standings show each day beside the total, and working every day out twice was half of what
/// they cost.
pub fn compute_overall_from(
    request: &Request<'_>,
    results: &std::collections::HashMap<String, Value>,
) -> Vec<Value> {
    let counting = counting_stages(request.data.get("stages"));
    let method = request.setting_str("overall", OVERALL_SUM);
    let chosen: Vec<&Value> = match method.as_str() {
        // Nothing to say, and saying it as an empty table rather than an error: the screen
        // that asks is a screen somebody may still open.
        OVERALL_NONE => return Vec::new(),
        OVERALL_LAST => counting.last().into_iter().copied().collect(),
        _ => counting,
    };
    if method == OVERALL_FINALS && super::knockout::is_knockout(request) {
        return super::knockout::standings(request);
    }
    if method == OVERALL_FINALS {
        // The last final there is; a race that names the method and has none yet has no list.
        let last = super::stage::ordered_stages(request).into_iter().rfind(|s| super::splits::kind_of(s) == super::splits::FINAL);
        return last.map(|stage| finals_of(request, stage, results)).unwrap_or_default();
    }
    let through = request.setting("through_stage_id").map(text).filter(|t| !t.is_empty());
    overall_of(request, &chosen, through.as_deref(), results)
}

/// As [`compute_overall`], over a list of stages the caller has already chosen.
///
/// The chase needs the standings *before* the final day, and the seeded draw needs them
/// before the day being drawn. Both used to build a second request with a different `data`
/// — which meant converting every collection again for one answer.
/// `through` cuts the series short: the standings as they stood after one particular stage.
/// The evening list of every multi-day event — "after day three", posted while days four and
/// five are still to come. Without it the only answerable question is the one asked once, at
/// the end.
pub fn compute_overall_over(
    request: &Request<'_>,
    chosen: &[&Value],
    through: Option<&str>,
) -> Vec<Value> {
    overall_of(request, chosen, through, &index_results(request))
}

fn overall_of(
    request: &Request<'_>,
    chosen: &[&Value],
    through: Option<&str>,
    results: &std::collections::HashMap<String, Value>,
) -> Vec<Value> {
    let mut stages = chosen.to_vec();
    if let Some(through) = through
        && let Some(at) = stages.iter().position(|s| field(s, "id") == through)
    {
        stages.truncate(at + 1);
    }

    // Some series let competitors drop their worst day. Off unless asked for. The schema
    // config states how many stages count instead, which is how an organiser thinks about
    // it; dropping the difference is the same rule.
    let mut drop_worst = request.setting_i64("drop_worst", 0);
    let counting = request.setting_i64("counting_stages", 0);
    if drop_worst == 0 && counting > 0 && stages.len() as i64 > counting {
        drop_worst = stages.len() as i64 - counting;
    }
    let carry_across = matches!(
        request.setting("carry_across_classes").map(text).as_deref(),
        Some("yes") | Some("true")
    );

    // Each round's best time in each class: what 100 percent is.
    let percent = request.setting_str("overall", OVERALL_SUM) == OVERALL_PERCENT;
    let mut best: std::collections::HashMap<(String, String), i64> = Default::default();
    if percent {
        for (key, result) in results {
            let (Some((stage, _)), Some(elapsed)) =
                (key.split_once('|'), result.get("elapsed_seconds").and_then(integer))
            else {
                continue;
            };
            if field(result, "status") == "OK" {
                let class = class_of_result(result).unwrap_or_default();
                best.entry((stage.to_owned(), class)).and_modify(|b| *b = (*b).min(elapsed)).or_insert(elapsed);
            }
        }
    }

    let bases: std::collections::HashMap<String, String> = request
        .data
        .get("categories")
        .iter()
        .filter(|c| super::splits::is_split(c))
        .map(|c| (field(c, "id"), field(c, "base")))
        .collect();

    let mut rows = Vec::new();

    for competitor in request.data.get("competitors") {
        let id = field(competitor, "id");
        // What each round counts for, and its time: the same number unless percentages are added.
        let mut times: Vec<(f64, i64)> = Vec::new();
        // **What the wrong controls cost, over every counting round they were charged in.**
        //
        // Kept apart from the times on purpose: a runner who mispunched the final has no
        // overall time and was still charged nineteen times, and that number is most of what
        // they want to know. Tying it to the rounds that *counted* reported a nought to
        // exactly the people it was about — found by scoring a real race both ways.
        let mut charged = 0i64;
        let mut anything_charged = false;
        let mut complete = true;
        let mut absent = 0i64;
        let mut classes_run: Vec<String> = Vec::new();
        let mut ooc = false;

        for stage in &stages {
            let Some(result) = stage_result_for(&results, &field(stage, "id"), &id) else {
                // Not entered for the round (`enters`) is the deliberate gap, like `NTP`; a
                // round they are entered for with no result is the gap somebody has to fix.
                if !super::enters(competitor, &field(stage, "id")) {
                    absent += 1;
                }
                complete = false;
                continue;
            };
            // Before the verdict is looked at, because a charge stands whatever the verdict.
            if let Some(penalties) = result.get("penalties").and_then(integer) {
                charged += penalties;
                anything_charged = true;
            }
            let status = match field(result, "status") {
                s if s.is_empty() => "OK".to_owned(),
                s => s,
            };
            if is_not_taking_part(&status) {
                // Deliberately not in this stage. Counted separately from a gap, so the
                // difference between "entered four days" and "we have lost a card" is visible
                // in the standings instead of being flattened into one word.
                absent += 1;
                complete = false;
                continue;
            }
            // A round run out of competition is a real time and counts towards the total — the
            // total is then out of competition too: shown, not
            // placed.
            if status == "OOC" {
                ooc = true;
            } else if status != "OK" {
                complete = false;
                continue;
            }
            let Some(elapsed) = result.get("elapsed_seconds").and_then(integer) else {
                complete = false;
                continue;
            };
            // A heat and a final are one category run twice, not two.
            if let Some(ran_in) = class_of_result(result).map(|c| bases.get(&c).cloned().unwrap_or(c)) {
                if !classes_run.contains(&ran_in) {
                    classes_run.push(ran_in);
                }
            }
            let worth = match best
                .get(&(field(stage, "id"), class_of_result(result).unwrap_or_default()))
                .filter(|b| **b > 0)
            {
                Some(best) => elapsed as f64 * 100.0 / *best as f64,
                None if percent => 100.0,
                None => elapsed as f64,
            };
            times.push((worth, elapsed));
        }

        // Dropping the worst days only helps someone who actually ran enough of them.
        let needed = stages.len() as i64 - drop_worst;
        if drop_worst > 0 && times.len() as i64 >= needed {
            times.sort_by(|a, b| a.0.total_cmp(&b.0));
            times.truncate(needed.max(0) as usize);
            complete = true;
        }

        // **Both halves of the rule.** The competition has to want the column, and a round
        // has to have charged for there to be one: a series whose rounds all disqualify would
        // otherwise show a column of noughts saying a thing that is not true about it.
        let show_penalties = request.setting_bool("overall_penalties", true) && anything_charged;

        let row = |status: &str, total: Value, counted: usize| {
            let mut row = json!({
                "competitor_id": competitor.get("id").cloned().unwrap_or(Value::Null),
                "category_id": competitor.get("category_id").cloned().unwrap_or(Value::Null),
                "total_seconds": total,
                "stages_counted": counted,
                "stages_absent": absent,
                "status": status,
                "place": Value::Null,
            });
            if show_penalties {
                row["penalties"] = json!(charged);
            }
            row
        };

        // **Days run in two different classes do not add up**, and the standings say so: each
        // class's lists them with the days they ran in that class and no total — a day won in
        // M21 and a day won in M35 are two day wins and no overall. One row per class run in
        // (`ran_in`, which `public_days` shows the days of, naming the class of the others),
        // and `CLASS_CHANGED` as the reason: "incomplete" would be a card to look for.
        if classes_run.len() > 1 && !carry_across {
            for class in &classes_run {
                let mut each = row("CLASS_CHANGED", Value::Null, times.len());
                each["category_id"] = json!(class);
                each["ran_in"] = json!(class);
                rows.push(each);
            }
            continue;
        }

        if !complete || times.is_empty() {
            // Listed, but with no overall time: an incomplete series is not a result. Which
            // kind of incomplete is said out loud, because one of them is somebody's job to
            // fix and the other is nobody's.
            let why = if absent > 0 && times.len() as i64 + absent == stages.len() as i64 {
                "NOT_TAKING_PART"
            } else {
                "INCOMPLETE"
            };
            rows.push(row(why, Value::Null, times.len()));
            continue;
        }

        let total: i64 = times.iter().map(|(_, elapsed)| elapsed).sum();
        let mut done = row(if ooc { "OOC" } else { "OK" }, json!(total), times.len());
        if percent {
            // To two places, which is what is shown: a difference nobody can see is a tie.
            let sum: f64 = times.iter().map(|(worth, _)| worth).sum();
            done["total_percent"] = json!((sum * 100.0).round() / 100.0);
        }
        rows.push(done);
    }

    rank_rows(rows, "category_id", if percent { "total_percent" } else { "total_seconds" })
}
