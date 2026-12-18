//! Chasing start for the final stage.
//!
//! The leader in each category starts at zero and everyone else starts at the time they
//! trail, so the running order on the road *is* the standings and the first person to finish
//! has won. Anyone without a complete series cannot be chased into position, so they go off
//! together after the chase field, at a fixed interval.
//!
//! Two things real events need:
//!
//! * **Scaling.** A forty-minute spread going into the last day makes a last day that takes
//!   forty minutes to finish. `chase_scale_percent` of 50 halves every deficit, so the order
//!   is kept and the race is watchable. The winner is still whoever crosses first, which is
//!   the only property that matters.
//! * **A seeded interval start falls out of it.** Set the largest deficit to zero and nobody
//!   but the leader is chased: everyone else goes at the tail interval, in standings order,
//!   best first. That is the other thing organisers want from this screen and it needs no
//!   second function.

use serde_json::{Value, json};

use crate::helpers::{field, integer, text};
use crate::Request;

use super::overall::{compute_overall_over, counting_stages};

/// Start times for the final stage, one row per competitor.
pub fn chasing_starts(request: &Request<'_>) -> Vec<Value> {
    let final_stage_id = request.setting("final_stage_id").map(text).filter(|s| !s.is_empty());
    // The config states the largest deficit in minutes, because that is the number an
    // organiser decides; seconds are what the arithmetic below wants.
    // **Asked of the stage that chases, not of the event.** How far a field may trail and by
    // how much it is scaled are properties of the day being run as a chase — a five-day race
    // could chase twice and want different answers — and the stage's own reader falls back to
    // the event's config, so an event that answered these at creation still gets what it
    // said. `stage::option` has the order.
    let chasing = final_stage_id
        .as_deref()
        .and_then(|id| request.data.get("stages").iter().find(|s| field(s, "id") == id));
    let stage_option_i64 = |key: &str, fallback: i64| -> i64 {
        match chasing {
            Some(stage) => super::stage::option_i64(request, stage, key, fallback),
            None => request.setting_i64(key, fallback),
        }
    };
    let max_gap = request
        .setting("max_gap_seconds")
        .and_then(integer)
        .unwrap_or_else(|| stage_option_i64("max_deficit_minutes", 60) * 60);
    let tail_interval = request.setting_i64("tail_interval_seconds", 60);
    // Percent rather than a fraction: an organiser says "half" or "two thirds", and a whole
    // number is what a form field can hold without a decimal point argument.
    let scale_percent = stage_option_i64("chase_scale_percent", 100).clamp(1, 100);

    // The chase is computed from the stages *before* the final one — that is the whole point,
    // the deficit going into the last day.
    let before: Vec<&Value> = counting_stages(request.data.get("stages"))
        .into_iter()
        .filter(|s| final_stage_id.as_deref().is_none_or(|id| field(s, "id") != id))
        .collect();
    // With the event's own configuration, which the scripted version dropped: it built a
    // fresh argument carrying only the data, so a series counting each competitor's three
    // best days chased on the sum of all of them. The deficit a runner is sent off at has to
    // be the deficit the standings beside it show, or the last day is a race about a number
    // nobody published.
    let standings = compute_overall_over(request, &before, None);

    // Leader per category.
    let mut leaders: std::collections::HashMap<String, i64> = Default::default();
    for row in &standings {
        if field(row, "status") != "OK" {
            continue;
        }
        let Some(total) = row.get("total_seconds").and_then(integer) else { continue };
        let class = field(row, "category_id");
        leaders.entry(class).and_modify(|b| *b = (*b).min(total)).or_insert(total);
    }

    let mut starts = Vec::new();
    let mut tail: std::collections::HashMap<String, i64> = Default::default();
    // Only those running the chased day (`enters`): somebody in for the earlier days alone
    // has a total and no start on the last one.
    let competitors = crate::helpers::index_by_id(request.data.get("competitors"));

    for row in &standings {
        if let (Some(chased_id), Some(competitor)) =
            (final_stage_id.as_deref(), competitors.get(&field(row, "competitor_id")))
            && !super::enters(competitor, chased_id)
        {
            continue;
        }
        let class = field(row, "category_id");
        let total = row.get("total_seconds").and_then(integer);

        let (start, chased) = match (field(row, "status").as_str(), total, leaders.get(&class)) {
            ("OK", Some(total), Some(leader)) => {
                // Scaled before it is compared with the largest deficit, so the setting means
                // "nobody starts more than this far back", which is what it says.
                let gap = ((total - leader) * scale_percent) / 100;
                if gap <= max_gap {
                    (gap, true)
                } else {
                    // One interval clear of the cap: the last runner chased may be sitting on
                    // exactly `max_gap`, and two people sent off on the same second is a start
                    // line with an argument in it.
                    let n = tail.entry(class.clone()).or_insert(0);
                    *n += 1;
                    (max_gap + (*n * tail_interval), false)
                }
            }
            // No complete series: started after the chase field rather than in it.
            _ => {
                let n = tail.entry(class.clone()).or_insert(0);
                *n += 1;
                (max_gap + (*n * tail_interval), false)
            }
        };

        starts.push(json!({
            "competitor_id": row.get("competitor_id").cloned().unwrap_or(Value::Null),
            "category_id": row.get("category_id").cloned().unwrap_or(Value::Null),
            "start_seconds": start,
            "chased": chased,
        }));
    }

    starts.sort_by(|a, b| {
        field(a, "category_id")
            .cmp(&field(b, "category_id"))
            .then(a["start_seconds"].as_i64().cmp(&b["start_seconds"].as_i64()))
    });
    starts
}
