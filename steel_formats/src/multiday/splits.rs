//! **A category divided for one stage** — heats drawn out of it, finals made from their results.
//! `docs/COMPETITION_SETUP.md`, *Splits*.
//!
//! A split is a category of its own with a `base`, so a course, a start row, a result and an
//! export name it like any other; which one a runner is in on a stage is their `round_classes`
//! there. Two things make that work without anybody assigning anything: [`class_in`], the class an
//! entry runs a stage in, and [`docs_on`], a stage's courses or start rows with a base standing
//! for every split of it that none of them names.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::Request;
use crate::helpers::{field, integer, round_setting, shuffle, text, trimmed};

use super::{draw::Clubs, rules, stage};

/// What a stage is in a competition that qualifies people from one to the next.
pub const NORMAL: &str = "normal";
pub const QUALIFICATION: &str = "qualification";
pub const FINAL: &str = "final";

/// How a split came to be.
const BY_DRAW: &str = "draw";
const BY_RESULT: &str = "progression";
const BY_PLACE: &str = "place";
/// A knock-out's rounds (`knockout`).
pub const BY_QUARTER: &str = "quarter";
pub const BY_SEMI: &str = "semi";
pub const BY_FINAL: &str = "final";

pub fn kind_of(stage: &Value) -> String {
    match trimmed(stage, "kind") {
        none if none.is_empty() => NORMAL.to_owned(),
        kind => kind,
    }
}

/// The class an entry runs a stage in: the one recorded for that stage, else its own.
pub fn class_in(competitor: &Value, stage_id: &str) -> String {
    competitor
        .get("round_classes")
        .and_then(|by| by.get(stage_id))
        .map(text)
        .filter(|class| !class.is_empty())
        .unwrap_or_else(|| field(competitor, "category_id"))
}

/// The entry as it runs one stage: its class there as its class.
pub fn as_on(competitor: &Value, stage_id: &str) -> Value {
    let mut on = competitor.clone();
    on["category_id"] = json!(class_in(competitor, stage_id));
    on
}

/// The category a split is of; a category that is none is its own.
pub fn base_of(categories: &[Value], id: &str) -> String {
    categories
        .iter()
        .find(|c| field(c, "id") == id)
        .map(|c| trimmed(c, "base"))
        .filter(|base| !base.is_empty())
        .unwrap_or_else(|| id.to_owned())
}

pub fn is_split(category: &Value) -> bool {
    !trimmed(category, "base").is_empty()
}

/// The splits of `base` on a stage, in the order they start: heats first to last, finals from the
/// lowest up so that the A final goes last.
pub fn splits_on<'a>(categories: &'a [Value], base: &str, stage_id: &str) -> Vec<&'a Value> {
    let mut out: Vec<&Value> = categories
        .iter()
        .filter(|c| trimmed(c, "base") == base)
        .filter(|c| c.get("stage_ids").and_then(Value::as_array).is_some_and(|ids| ids.iter().any(|id| text(id) == stage_id)))
        .collect();
    out.sort_by_key(|c| {
        let nth = c.get("split").and_then(integer).unwrap_or(0);
        (if trimmed(c, "split_by") == BY_RESULT { -nth } else { nth }, field(c, "name"))
    });
    out
}

/// One stage's courses or start rows, with every base standing for its splits there — after
/// itself, less the ones another of these documents names.
pub fn docs_on(request: &Request<'_>, collection: &str, stage_id: &str) -> Vec<Value> {
    let categories = request.data.get("categories");
    let classes = |doc: &Value| -> Vec<String> {
        doc.get("category_ids").and_then(Value::as_array).into_iter().flatten().map(text).collect()
    };
    let docs: Vec<&Value> = request.data.get(collection).iter().filter(|d| field(d, "stage_id") == stage_id).collect();
    if !categories.iter().any(is_split) {
        return docs.into_iter().cloned().collect();
    }
    let named: HashSet<String> = docs.iter().flat_map(|doc| classes(doc)).collect();
    docs.into_iter()
        .map(|doc| {
            let mut ids = Vec::new();
            for class in classes(doc) {
                let splits = splits_on(categories, &class, stage_id);
                ids.push(class);
                ids.extend(splits.iter().map(|s| field(s, "id")).filter(|id| !named.contains(id)));
            }
            let mut out = doc.clone();
            out["category_ids"] = json!(ids);
            out
        })
        .collect()
}

/// A final made by moving runners between the finals of the one before it (`finals_from`, IOF 12.22),
/// and that one; `None` for a final that follows its qualification.
pub fn final_before<'a>(request: &'a Request<'a>, round: &Value) -> Option<&'a Value> {
    if trimmed(round, "finals_from") != "final" {
        return None;
    }
    let id = field(round, "id");
    stage::ordered_stages(request).into_iter().take_while(|s| field(s, "id") != id).filter(|s| kind_of(s) == FINAL).last()
}

/// The stage whose results decide who runs which final of `round`.
pub fn made_from<'a>(request: &'a Request<'a>, round: &Value) -> Option<&'a Value> {
    final_before(request, round).or_else(|| source_of(request, &field(round, "id")))
}

/// The stage a final draws its runners from: the last qualification before it.
pub fn source_of<'a>(request: &'a Request<'a>, final_id: &str) -> Option<&'a Value> {
    stage::ordered_stages(request)
        .into_iter()
        .take_while(|s| field(s, "id") != final_id)
        .filter(|s| kind_of(s) == QUALIFICATION)
        .last()
}

/// A competition setting as a number, by name.
fn number(request: &Request<'_>, key: &str, fallback: i64) -> i64 {
    round_setting(request, None, key).and_then(integer).filter(|n| *n > 0).unwrap_or(fallback)
}

/// `F21E-1`, `F21E-A`: what one split of a category is called.
fn named(base: &Value, by: &str, nth: usize, iof: bool) -> String {
    let name = field(base, "name");
    match by {
        BY_QUARTER if iof => format!("{name}-QF{}", nth + 1),
        BY_SEMI if iof => format!("{name}-SF{}", nth + 1),
        BY_RESULT | BY_FINAL => format!("{name}-{}", (b'A' + nth.min(25) as u8) as char),
        // Negyeddöntő, elődöntő: a heat of the qualification is a number alone.
        BY_QUARTER => format!("{name}-ND{}", nth + 1),
        BY_SEMI => format!("{name}-ED{}", nth + 1),
        _ => format!("{name}-{}", nth + 1),
    }
}

/// The document of one split, reusing one that is there — planned beforehand, or made by a course
/// file that named it.
pub fn split_doc(request: &Request<'_>, base: &Value, stage_id: &str, by: &str, nth: usize) -> (Value, Option<Value>) {
    let categories = request.data.get("categories");
    let name = named(base, by, nth, request.setting_str("rules", rules::CLUB).starts_with("iof"));
    let base_id = field(base, "id");
    let held = splits_on(categories, &base_id, stage_id)
        .into_iter()
        .find(|c| trimmed(c, "split_by") == by && c.get("split").and_then(integer) == Some(nth as i64 + 1))
        // The A final of another stage is the same class there as here.
        .or_else(|| categories.iter().find(|c| trimmed(c, "base") == base_id && trimmed(c, "split_by") == by && trimmed(c, "name") == name))
        .or_else(|| categories.iter().find(|c| !is_split(c) && trimmed(c, "name") == name && field(c, "id") != base_id));
    let mut doc = held.cloned().unwrap_or_else(|| json!({ "id": format!("{base_id}--{stage_id}--{by}-{}", nth + 1) }));
    doc["name"] = json!(name);
    doc["base"] = json!(base_id);
    doc["split_by"] = json!(by);
    doc["split"] = json!(nth + 1);
    let mut stages: Vec<String> = doc.get("stage_ids").and_then(Value::as_array).into_iter().flatten().map(text).collect();
    if !stages.iter().any(|s| s == stage_id) {
        stages.push(stage_id.to_owned());
    }
    doc["stage_ids"] = json!(stages);
    for key in ["position", "sex"] {
        if let Some(value) = base.get(key) {
            doc[key] = value.clone();
        }
    }
    let operation = (held != Some(&doc)).then(|| match held {
        Some(_) => write("update", "categories", &doc),
        None => write("create", "categories", &doc),
    });
    (doc, operation)
}

/// One heat of a qualification known beforehand, as [`split_doc`] would make it.
pub fn planned_heat(base: &Value, stage: &Value, nth: usize) -> Value {
    let (base_id, stage_id) = (field(base, "id"), field(stage, "id"));
    json!({ "id": format!("{base_id}--{stage_id}--{BY_DRAW}-{}", nth + 1), "name": named(base, BY_DRAW, nth, true), "base": base_id,
            "split_by": BY_DRAW, "split": nth + 1, "stage_ids": [stage_id], "position": base["position"], "sex": base["sex"] })
}

/// The category one place of a team runs in (`F21-2`), on every stage: its document, and what
/// makes or corrects it.
pub fn place_doc(request: &Request<'_>, base: &Value, stages: &[String], place: i64) -> (Value, Option<Value>) {
    let mut whole: Option<(Value, Option<Value>)> = None;
    for stage_id in stages {
        let held = whole.take();
        let (mut doc, mut operation) = split_doc(request, base, stage_id, BY_PLACE, (place - 1).max(0) as usize);
        // One category for all the stages, where the others are one a stage.
        doc["stage_ids"] = json!(stages);
        if let Some((first, earlier)) = held {
            doc["id"] = first["id"].clone();
            operation = earlier.or(operation);
        }
        let stored = request.data.get("categories").iter().find(|c| field(c, "id") == field(&doc, "id"));
        let operation = match stored {
            Some(stored) if *stored == doc => None,
            Some(_) => Some(write("update", "categories", &doc)),
            None => operation.map(|_| write("create", "categories", &doc)),
        };
        whole = Some((doc, operation));
    }
    whole.unwrap_or((Value::Null, None))
}

pub fn write(op: &str, collection: &str, doc: &Value) -> Value {
    json!({ "op": op, "plugin_id": "multiday", "collection": collection, "id": field(doc, "id"), "doc": doc })
}

/// An entry put in `class` on a stage — `None`, its own — and entered for the stage or taken off
/// it. `None` back where that is how it is already.
pub fn placed(request: &Request<'_>, competitor: &Value, stage_id: &str, class: Option<&str>, runs: bool) -> Option<Value> {
    let mut doc = competitor.clone();
    let mut classes: Map<String, Value> = competitor.get("round_classes").and_then(Value::as_object).cloned().unwrap_or_default();
    match class.filter(|c| *c != field(competitor, "category_id")) {
        Some(class) => classes.insert(stage_id.to_owned(), json!(class)),
        None => classes.remove(stage_id),
    };
    if !(classes.is_empty() && competitor.get("round_classes").is_none()) {
        doc["round_classes"] = Value::Object(classes);
    }
    if super::enters(competitor, stage_id) != runs {
        let all = stage::ordered_stage_ids(request);
        let now: Vec<String> =
            all.iter().filter(|s| if *s == stage_id { runs } else { super::enters(competitor, s) }).cloned().collect();
        doc["stage_ids"] = if now.len() == all.len() { json!([]) } else { json!(now) };
    }
    (doc != *competitor).then_some(doc)
}

// ---------------------------------------------------------------- heats

/// Who of the ranked goes to which heat (B A.3.2.2), by their place among the entered.
const SEEDS: [&[&[i64]]; 3] = [
    &[&[2, 3, 6, 7, 10, 11, 14, 15, 18, 19], &[1, 4, 5, 8, 9, 12, 13, 16, 17, 20]],
    &[&[3, 4, 8, 12, 13, 18, 19], &[2, 6, 7, 11, 14, 17, 20], &[1, 5, 9, 10, 15, 16, 21]],
    &[&[4, 6, 9, 16, 17], &[3, 5, 11, 15, 18], &[2, 8, 10, 14, 19], &[1, 7, 12, 13, 20]],
];

/// Deals runners into `count` heats as equal as the number allows, each club over all of them.
/// With `ranked`, the best by `ranking` are placed by the table first.
pub fn deal_heats<'a>(field_in: &[&'a Value], count: usize, how: &str, clubs: &Clubs, seed: i64) -> Vec<Vec<&'a Value>> {
    let drawn = shuffle(field_in.to_vec(), seed);
    let mut heats: Vec<Vec<&Value>> = vec![Vec::new(); count.max(1)];
    if count < 2 {
        return vec![drawn];
    }
    let room: Vec<usize> = (0..count).map(|h| drawn.len() / count + usize::from(h < drawn.len() % count)).collect();
    if how == "random" {
        for (i, runner) in drawn.into_iter().enumerate() {
            heats[i % count].push(runner);
        }
        return heats;
    }
    let mut rest = drawn;
    if how == "ranking" {
        let rank = |c: &&Value| c.get("ranking").and_then(integer).filter(|r| *r > 0);
        let mut ranked: Vec<&Value> = rest.iter().copied().filter(|c| rank(c).is_some()).collect();
        ranked.sort_by_key(rank);
        let mut seated = HashSet::new();
        for (i, runner) in ranked.into_iter().enumerate() {
            let nth = i as i64 + 1;
            let heat = match SEEDS.get(count - 2) {
                Some(table) => table.iter().position(|places| places.contains(&nth)),
                // More heats than the table has: there and back again.
                None if i < 20 => Some(if (i / count) % 2 == 0 { i % count } else { count - 1 - i % count }),
                None => None,
            };
            if let Some(heat) = heat.filter(|h| heats[*h].len() < room[*h]) {
                seated.insert(field(runner, "id"));
                heats[heat].push(runner);
            }
        }
        rest.retain(|c| !seated.contains(&field(c, "id")));
    }
    // The largest clubs first, each runner to the heat with the fewest of their club.
    let mut by_club: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for runner in rest {
        let club = clubs.club(runner);
        by_club.entry(if club.is_empty() { format!("#{}", field(runner, "id")) } else { club }).or_default().push(runner);
    }
    let mut groups: Vec<(String, Vec<&Value>)> = by_club.into_iter().collect();
    groups.sort_by_key(|(_, g)| std::cmp::Reverse(g.len()));
    for (club, group) in groups {
        for runner in group {
            let heat = (0..count)
                .filter(|h| heats[*h].len() < room[*h])
                .min_by_key(|h| {
                    let mates = heats[*h].iter().filter(|c| clubs.club(c) == club).count();
                    (mates, heats[*h].len() as i64 - room[*h] as i64, *h)
                })
                .unwrap_or(0);
            heats[heat].push(runner);
        }
    }
    heats
}

/// The categories a stage divides: every one that is not a split itself, in the organiser's order.
pub fn bases<'a>(request: &'a Request<'a>) -> Vec<&'a Value> {
    super::ordered_categories(request.data.get("categories")).into_iter().filter(|c| !is_split(c)).collect()
}

fn yes(doc: &Value, key: &str) -> bool {
    matches!(doc.get(key), Some(Value::Bool(true))) || trimmed(doc, key) == "true"
}

/// How many heats a field is run in: one per so many, or a knock-out's own number.
fn heats_in(request: &Request<'_>, field_size: usize, most: usize) -> usize {
    let fixed = number(request, "heat_count", 0) as usize;
    if super::knockout::is_knockout(request) {
        super::knockout::heats_for(request, field_size)
    } else if fixed > 0 {
        // So many side by side, whatever the field (IOF 3.6).
        fixed.min(field_size).min(26)
    } else {
        field_size.div_ceil(most.max(2))
    }
}

/// `draw_heats`: divides the entries of a qualification stage into heats — one per so many, a
/// category under that staying whole. Answers the plan and the operations that carry it out.
/// `category_ids` limits it to some; `planned` makes the heats, for a number said beforehand,
/// without putting anybody in them.
pub fn draw_heats(request: &Request<'_>) -> Result<Value> {
    let input = request.input_object();
    let stage_id = input.get("stage_id").map(text).unwrap_or_default();
    let Some(round) = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id) else {
        bail!("that stage is not part of this event");
    };
    if kind_of(round) != QUALIFICATION {
        bail!("heats are drawn on a qualification stage");
    }
    let only: HashSet<String> = input.get("category_ids").and_then(Value::as_array).into_iter().flatten().map(text).collect();
    let planned = input.get("planned").and_then(Value::as_object);
    let most = number(request, "heat_size", 30) as usize;
    let how = request.setting_str("heat_split", "clubs");
    // A draw asked to be another one is remembered, so that drawing again gives that one.
    let drawn_before = round.get("heats_seed").and_then(integer);
    let asked = input.get("seed").and_then(integer);
    let seed = asked.or(drawn_before).unwrap_or_else(|| request.setting_i64("draw_seed", crate::invent::SEED));
    let clubs = Clubs::of(request);

    let mut plan = Vec::new();
    let mut operations = Vec::new();
    let mut entries_off = Vec::new();
    for base in bases(request) {
        let base_id = field(base, "id");
        if !only.is_empty() && !only.contains(&base_id) {
            continue;
        }
        let entered: Vec<&Value> = request
            .data
            .get("competitors")
            .iter()
            .filter(|c| field(c, "category_id") == base_id && !super::is_vacant(c))
            .collect();
        // Straight to the final: off this stage.
        if yes(base, "final_only") {
            entries_off.extend(entered.iter().filter_map(|c| placed(request, c, &stage_id, None, false)));
            continue;
        }
        if let Some(planned) = planned {
            let count = planned.get(&base_id).and_then(integer).unwrap_or(0).clamp(0, 26) as usize;
            if count > 1 {
                operations.extend((0..count).filter_map(|n| split_doc(request, base, &stage_id, BY_DRAW, n).1));
                plan.push(json!({ "category_id": base_id, "name": field(base, "name"), "heats": count }));
            }
            continue;
        }
        let running: Vec<&Value> = entered.into_iter().filter(|c| super::enters(c, &stage_id)).collect();
        if running.is_empty() {
            continue;
        }
        let count = heats_in(request, running.len(), most);
        let heats = deal_heats(&running, count, &how, &clubs, seed + base_id.bytes().map(i64::from).sum::<i64>());
        let mut shown = Vec::new();
        for (n, heat) in heats.iter().enumerate() {
            let class = if count > 1 {
                let (doc, operation) = split_doc(request, base, &stage_id, BY_DRAW, n);
                operations.extend(operation);
                Some(doc)
            } else {
                None
            };
            let class_id = class.as_ref().map(|c| field(c, "id"));
            operations.extend(
                heat.iter().filter_map(|c| placed(request, c, &stage_id, class_id.as_deref(), true)).map(|doc| write("update", "competitors", &doc)),
            );
            shown.push(json!({
                "name": class.as_ref().map(|c| field(c, "name")).unwrap_or_else(|| field(base, "name")),
                "runners": heat.iter().map(|c| json!({ "id": field(c, "id"), "name": field(c, "name"), "club": field(c, "club"),
                                                        "ranking": c.get("ranking").cloned().unwrap_or(Value::Null) })).collect::<Vec<_>>(),
            }));
        }
        operations.extend(left_over(request, &base_id, &stage_id, BY_DRAW, if count > 1 { count } else { 0 }));
        plan.push(json!({ "category_id": base_id, "name": field(base, "name"), "entrants": running.len(), "groups": shown }));
    }
    operations.extend(entries_off.iter().map(|doc| write("update", "competitors", doc)));
    if asked.is_some() && asked != drawn_before {
        let mut doc = round.clone();
        doc["heats_seed"] = json!(seed);
        operations.push(write("update", "stages", &doc));
    }
    Ok(json!({ "plan": plan, "operations": operations }))
}

/// Takes away the splits beyond `count` that no course and no start row names; one another stage
/// has as well, from this stage alone.
fn left_over(request: &Request<'_>, base_id: &str, stage_id: &str, by: &str, count: usize) -> Vec<Value> {
    let named: HashSet<String> = ["courses", "start_rows"]
        .iter()
        .flat_map(|collection| request.data.get(collection))
        .flat_map(|doc| doc.get("category_ids").and_then(Value::as_array).into_iter().flatten().map(text).collect::<Vec<_>>())
        .collect();
    splits_on(request.data.get("categories"), base_id, stage_id)
        .into_iter()
        .filter(|c| trimmed(c, "split_by") == by && c.get("split").and_then(integer).unwrap_or(0) > count as i64)
        .filter(|c| !named.contains(&field(c, "id")))
        .map(|c| {
            let others: Vec<String> = c.get("stage_ids").and_then(Value::as_array).into_iter().flatten().map(text).filter(|s| s != stage_id).collect();
            if others.is_empty() {
                return json!({ "op": "delete", "plugin_id": "multiday", "collection": "categories", "id": field(c, "id") });
            }
            let mut doc = c.clone();
            doc["stage_ids"] = json!(others);
            write("update", "categories", &doc)
        })
        .collect()
}

/// Where a qualification's heats stand.
pub enum HeatsState {
    /// Every category fits one heat.
    NotNeeded,
    /// The categories to divide, none of them divided yet.
    ToDraw(Vec<String>),
    /// The categories whose heats no longer fit who is entered.
    Stale(Vec<String>),
    Drawn(usize),
}

pub fn heats_to_draw(request: &Request<'_>, stage_id: &str) -> HeatsState {
    let categories = request.data.get("categories");
    let most = if number(request, "heat_count", 0) > 0 { usize::MAX } else { number(request, "heat_size", 30).max(2) as usize };
    let (mut undrawn, mut stale, mut heats) = (Vec::new(), Vec::new(), 0);
    for base in bases(request).into_iter().filter(|b| !yes(b, "final_only")) {
        let base_id = field(base, "id");
        let mut sizes: BTreeMap<String, usize> = BTreeMap::new();
        for entry in request.data.get("competitors").iter().filter(|c| field(c, "category_id") == base_id) {
            if super::enters(entry, stage_id) && !super::is_vacant(entry) {
                *sizes.entry(class_in(entry, stage_id)).or_default() += 1;
            }
        }
        let count = heats_in(request, sizes.values().sum::<usize>(), most);
        let divided: Vec<&Value> = splits_on(categories, &base_id, stage_id)
            .into_iter()
            .filter(|s| sizes.contains_key(&field(s, "id")))
            .collect();
        if count < 2 && divided.is_empty() {
            continue;
        }
        if divided.is_empty() {
            undrawn.push(field(base, "name"));
        } else if divided.len() != count || sizes.contains_key(&base_id) || (!super::knockout::is_knockout(request) && sizes.values().any(|n| *n > most)) {
            stale.push(field(base, "name"));
        } else {
            heats += count;
        }
    }
    match (undrawn.is_empty(), stale.is_empty(), heats) {
        (true, true, 0) => HeatsState::NotNeeded,
        (true, true, heats) => HeatsState::Drawn(heats),
        (false, true, 0) => HeatsState::ToDraw(undrawn),
        _ => HeatsState::Stale(stale.into_iter().chain(undrawn).collect()),
    }
}

// ---------------------------------------------------------------- finals

/// One runner of the qualification, as the finals see them.
#[derive(Debug, Clone, PartialEq)]
pub struct Qualified {
    pub id: String,
    pub heat: usize,
    /// `None`: no valid result.
    pub place: Option<i64>,
    pub time: Option<i64>,
    /// Never set off, as far as anybody knows.
    pub absent: bool,
}

/// How a category's finals are sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sizes {
    /// So many in each.
    Each(usize),
    /// Below twice that many entrants, half of every heat to the A final (B A.3.2.1).
    Half(usize),
    /// IOF 12.21: halves up to twice that many, then that many or just above.
    Masters(usize),
    /// The first so many of each heat in the one final there is (IOF 12.10).
    Places(usize),
}

/// Who runs which final, A first. `entered` is how many each heat had; everybody placed is in
/// one, ties at a cut all in the higher, and the runners without a result are not.
pub fn fill_finals(runners: &[Qualified], entered: &[usize], sizes: Sizes) -> Vec<Vec<Qualified>> {
    let heats = entered.len().max(1);
    let entrants: usize = entered.iter().sum();
    let mut left: Vec<Vec<Qualified>> = vec![Vec::new(); heats];
    for runner in runners.iter().filter(|r| r.place.is_some()) {
        left[runner.heat.min(heats - 1)].push(runner.clone());
    }
    for heat in &mut left {
        heat.sort_by_key(|r| (r.place, r.time));
        heat.reverse();
    }
    let everybody = |left: &mut Vec<Vec<Qualified>>| left.iter_mut().flat_map(|h| h.drain(..).rev()).collect::<Vec<_>>();
    let take = |heat: &mut Vec<Qualified>, n: usize, into: &mut Vec<Qualified>| {
        for _ in 0..n {
            into.extend(heat.pop());
        }
        // The same place as the last one in is in as well.
        while n > 0 && heat.last().is_some_and(|next| into.iter().rev().find(|r| r.heat == next.heat).is_some_and(|r| r.place == next.place)) {
            into.extend(heat.pop());
        }
    };
    if let Sizes::Places(places) = sizes {
        let mut first = Vec::new();
        for heat in &mut left {
            take(heat, places, &mut first);
        }
        return vec![first];
    }
    let mut finals = Vec::new();
    let halves = match sizes {
        Sizes::Each(_) => None,
        Sizes::Half(size) if entrants < 2 * size => Some((9, entered.iter().map(|n| n.div_ceil(2)).collect::<Vec<_>>())),
        Sizes::Masters(size) if entrants <= 2 * size => Some((19, vec![entrants.div_ceil(2 * heats); heats])),
        _ => None,
    };
    if let Some((small, quota)) = halves {
        if entrants > small {
            let mut first = Vec::new();
            for (heat, n) in left.iter_mut().zip(&quota) {
                take(heat, *n, &mut first);
            }
            finals.push(first);
        }
        let rest = everybody(&mut left);
        if finals.is_empty() || !rest.is_empty() {
            finals.push(rest);
        }
        return finals;
    }
    let (Sizes::Each(size) | Sizes::Half(size) | Sizes::Masters(size) | Sizes::Places(size)) = sizes;
    let size = size.max(1);
    let (per, room) = match sizes {
        Sizes::Masters(_) => (size.div_ceil(heats), size.div_ceil(heats) * heats),
        _ => (size / heats, size),
    };
    while left.iter().any(|h| !h.is_empty()) {
        let mut into = Vec::new();
        for heat in &mut left {
            take(heat, per, &mut into);
        }
        // What does not divide, and what a short heat left open: the fastest of the next in line.
        while into.len() < room {
            let Some(best) = left.iter().filter_map(|h| h.last()).filter_map(|r| r.time).min() else { break };
            for heat in &mut left {
                if heat.last().is_some_and(|r| r.time == Some(best)) {
                    into.extend(heat.pop());
                }
            }
        }
        finals.push(into);
    }
    if finals.is_empty() {
        finals.push(Vec::new());
    }
    finals
}

/// How many a category's finals take.
fn sizes_for(request: &Request<'_>, base: &Value) -> Sizes {
    let own = base.get("final_size").and_then(integer).filter(|n| *n > 1);
    let championship = request.setting_str("rules", rules::CLUB) == rules::MTFSZ_CHAMPIONSHIP;
    // FN14 has finals of 36 (B A.3.2.1).
    let size = own.unwrap_or_else(|| match number(request, "final_size", 24) {
        24 if championship && rules::age_of(&field(base, "name")) == Some(14) => 36,
        size => size,
    }) as usize;
    match request.setting_str("finals_rule", "size").as_str() {
        "half" => Sizes::Half(size),
        "masters" => Sizes::Masters(size),
        "places" => Sizes::Places(number(request, "final_places", 15) as usize),
        _ => Sizes::Each(size),
    }
}

/// **Places for countries with nobody in the final** (IOF 12.10 a–c): the best placed of each, in the
/// order of their places, until the final has `most`. Level on place, the one who lost less to the
/// winner of their heat; nobody who took over twice the winner's time; and countries level for the
/// last place are all in.
fn countries_in(finals: &mut [Vec<Qualified>], runners: &[Qualified], most: usize, country: impl Fn(&str) -> String) {
    let Some(last) = finals.first_mut() else { return };
    let best: HashMap<usize, i64> = runners.iter().filter(|r| r.place == Some(1)).filter_map(|r| Some((r.heat, r.time?))).collect();
    let lost = |r: &Qualified| Some(r.time? - best.get(&r.heat)?);
    let mut there: HashSet<String> = last.iter().map(|r| country(&r.id)).collect();
    let mut next: Vec<&Qualified> = runners
        .iter()
        .filter(|r| r.place.is_some() && !last.iter().any(|in_it| in_it.id == r.id))
        .filter(|r| lost(r).is_some_and(|lost| lost <= best[&r.heat]))
        .collect();
    next.sort_by_key(|r| (r.place, lost(r)));
    let mut level = None;
    for runner in next {
        let from = country(&runner.id);
        if from.is_empty() || there.contains(&from) || (last.len() >= most && runner.place != level) {
            continue;
        }
        // Once it is full, only who is level with the last one in.
        level = runner.place;
        there.insert(from);
        last.push(runner.clone());
    }
}

/// How many move between a class's finals, by how many it has (IOF 12.22): for each final from the
/// top, how many of its last go down one, and how many of its first go up, to which, best first.
type Moves = [(usize, &'static [(usize, usize)])];
const THREE: &Moves = &[(12, &[]), (10, &[(10, 0)]), (0, &[(2, 0), (8, 1)])];
const FOUR: &Moves = &[(15, &[]), (12, &[(12, 0)]), (10, &[(1, 0), (9, 1)]), (0, &[(2, 0), (8, 2)])];
const FIVE: &Moves = &[(18, &[]), (14, &[(14, 0)]), (12, &[(1, 0), (10, 1)]), (10, &[(1, 0), (9, 2)]), (0, &[(2, 0), (8, 3)])];

/// **The finals after the finals before them** (IOF 12.22): the best of each go up and the last go
/// down, who was among the first four of a qualification heat stays in the A final, and `others`, who
/// did not run the final before, join the last. `finals` are in order of result, A first.
fn promote(finals: &[Vec<Qualified>], safe: &HashSet<String>, others: Vec<Qualified>) -> Vec<Vec<Qualified>> {
    let count = finals.len();
    let mut out: Vec<Vec<Qualified>> = vec![Vec::new(); count];
    // `n` from one end, and whoever shares the place of the last of them.
    let tied = |group: &[&Qualified], n: usize| -> usize {
        let mut n = n.min(group.len());
        while n > 0 && n < group.len() && group[n].place == group[n - 1].place {
            n += 1;
        }
        n
    };
    let down_of_two = finals.first().map_or(0, Vec::len) / 10;
    let mut relegated = 0;
    for (at, group) in finals.iter().enumerate() {
        let mut left: Vec<&Qualified> = group.iter().collect();
        // Two finals trade a tenth of the A final; a sixth and those under it stay as they were.
        let pair = [(relegated, 0)];
        let (down, up): (usize, &[(usize, usize)]) = match count {
            0 | 1 => (0, &[]),
            2 if at == 0 => (down_of_two, &[]),
            2 => (0, &pair),
            _ => match [THREE, FOUR, FIVE][count.min(5) - 3].get(at) {
                Some((down, up)) => (if at + 1 < count.min(5) { *down } else { 0 }, up),
                None => (0, &[]),
            },
        };
        for (n, to) in up {
            let placed: Vec<&Qualified> = left.iter().copied().take_while(|r| r.place.is_some()).collect();
            let n = tied(&placed, *n);
            out[*to].extend(left.drain(..n).cloned());
        }
        let backwards: Vec<&Qualified> = left.iter().rev().copied().collect();
        let going = left.split_off(left.len() - tied(&backwards, down));
        relegated = going.len();
        for runner in going {
            out[if safe.contains(&runner.id) { 0 } else { at + 1 }].push(runner.clone());
        }
        out[at].extend(left.into_iter().cloned());
    }
    // Guaranteed the A final, wherever the one before left them.
    for at in 1..count {
        let (kept, up): (Vec<_>, Vec<_>) = out[at].drain(..).partition(|r| !safe.contains(&r.id));
        out[at] = kept;
        out[0].extend(up);
    }
    if let Some(last) = out.last_mut() {
        last.extend(others);
    }
    out
}

/// A class's finals made from the ones before: everybody in the order they came there (`heat`, the
/// final they ran, A first), then moved (`promote`).
fn promoted(request: &Request<'_>, round: &Value, before: &Value, base_id: &str) -> Vec<Vec<Qualified>> {
    let stage_id = field(round, "id");
    let people = crate::helpers::index_by_id(request.data.get("competitors"));
    let runs = |r: &Qualified| people.get(&r.id).is_some_and(|c| super::enters(c, &stage_id));
    let ran = finals_run(request, before, base_id);
    let count = ran.iter().map(|r| r.heat + 1).max().unwrap_or(1);
    let mut finals = vec![Vec::new(); count];
    for runner in ran.iter().filter(|r| runs(r)) {
        finals[runner.heat].push(runner.clone());
    }
    for group in &mut finals {
        group.sort_by_key(|r| (r.place.is_none(), r.place));
    }
    let qualification = source_of(request, &stage_id).map(|source| qualified(request, source, base_id).0).unwrap_or_default();
    let safe = qualification
        .iter()
        .filter(|q| q.place.is_some_and(|place| place <= 4))
        .filter(|q| ran.iter().any(|r| r.id == q.id && !r.absent))
        .map(|q| q.id.clone())
        .collect();
    let others = qualification
        .into_iter()
        .filter(|q| runs(q) && !ran.iter().any(|r| r.id == q.id))
        .map(|q| Qualified { heat: count, place: None, time: None, ..q })
        .collect();
    promote(&finals, &safe, others)
}

/// A class's finals as they were run, `heat` the final from the top.
fn finals_run(request: &Request<'_>, round: &Value, base_id: &str) -> Vec<Qualified> {
    let (mut runners, entered) = qualified(request, round, base_id);
    // The splits of a final are listed from the lowest up.
    runners.iter_mut().for_each(|r| r.heat = entered.len() - 1 - r.heat);
    runners
}

/// One category's qualification: its runners by heat, and how many each heat had.
pub fn qualified(request: &Request<'_>, source: &Value, base_id: &str) -> (Vec<Qualified>, Vec<usize>) {
    let source_id = field(source, "id");
    let categories = request.data.get("categories");
    let heats: Vec<String> = match splits_on(categories, base_id, &source_id) {
        none if none.is_empty() => vec![base_id.to_owned()],
        splits => splits.iter().map(|s| field(s, "id")).collect(),
    };
    let mut entered = vec![0; heats.len()];
    let vacant: HashSet<String> =
        request.data.get("competitors").iter().filter(|c| super::is_vacant(c)).map(|c| field(c, "id")).collect();
    let mut out = Vec::new();
    let mine = |class: &str| class == base_id || heats.iter().any(|h| h == class);
    for row in stage::stage_rows_by_class_splitting(request, source, mine, &|_| false).into_values().flatten() {
        let id = field(&row, "competitor_id");
        if vacant.contains(&id) {
            continue;
        }
        let heat = heats.iter().position(|h| *h == field(&row, "category_id")).unwrap_or(0);
        entered[heat] += 1;
        let status = field(&row, "status");
        out.push(Qualified {
            id,
            heat,
            place: row.get("place").and_then(integer),
            time: row.get("elapsed_seconds").and_then(integer),
            absent: matches!(status.as_str(), "DNS" | "RUNNING"),
        });
    }
    (out, entered)
}

/// `make_finals`: puts the runners of a qualification into the finals of a stage. The plan says
/// where everybody goes and why; `moves` (`{ competitor: "A" | "B" … | "out" }`) overrules it and
/// is kept on the stage, so making them again after a protest moves only whom it has to. A category
/// that has run the stage already (`run` in the plan) is left as it was run, unless `again`.
pub fn make_finals(request: &Request<'_>) -> Result<Value> {
    let input = request.input_object();
    let stage_id = input.get("stage_id").map(text).unwrap_or_default();
    let Some(round) = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id) else {
        bail!("that stage is not part of this event");
    };
    let moves: Map<String, Value> = match input.get("moves").and_then(Value::as_object) {
        Some(given) => given.clone(),
        None => round.get("finals_by_hand").and_then(Value::as_object).cloned().unwrap_or_default(),
    };
    let again = input.get("again") == Some(&Value::Bool(true));
    if kind_of(round) == super::knockout::KNOCKOUT {
        let (plan, mut operations) = super::knockout::make(request, round, &moves, again)?;
        operations.extend(remembered(round, moves));
        return Ok(json!({ "plan": plan, "operations": operations }));
    }
    let Some(source) = source_of(request, &stage_id).filter(|_| kind_of(round) == FINAL) else {
        bail!("finals are made on a final stage with a qualification before it");
    };
    let before_it = final_before(request, round);
    let only: HashSet<String> = input.get("category_ids").and_then(Value::as_array).into_iter().flatten().map(text).collect();
    let least = number(request, "last_final_min", 20) as usize;
    let unplaced = request.setting_str("unplaced", "ranked");
    let absent_too = request.setting_str("not_started", "auto") == "auto";
    let people = crate::helpers::index_by_id(request.data.get("competitors"));

    let mut plan = Vec::new();
    let mut operations = Vec::new();
    for base in bases(request) {
        let base_id = field(base, "id");
        if yes(base, "final_only") || (!only.is_empty() && !only.contains(&base_id)) {
            continue;
        }
        let (mut runners, entered) = qualified(request, source, &base_id);
        if runners.is_empty() {
            continue;
        }
        let over = made_and_run(request, round, &base_id);
        let before = operations.len();
        let sizes = sizes_for(request, base);
        let moving = before_it.map(|before| promoted(request, round, before, &base_id));
        if let Some(finals) = &moving {
            runners = finals.concat();
        }
        let mut finals = moving.clone().unwrap_or_else(|| fill_finals(&runners, &entered, sizes));
        let most = number(request, "final_countries", 0) as usize;
        if moving.is_none() && matches!(sizes, Sizes::Places(_)) && most > 0 {
            countries_in(&mut finals, &runners, most, |id| people.get(id).map(|c| trimmed(c, "country").to_uppercase()).unwrap_or_default());
        }
        // Those without a result start the last final, or none; somebody who never set off there
        // only where the race says so, or somebody asked (`moves`).
        let (mut without, mut out): (Vec<Qualified>, Vec<Qualified>) = runners
            .iter()
            .filter(|r| moving.is_none() && r.place.is_none())
            .cloned()
            .partition(|r| unplaced != "out" && !matches!(sizes, Sizes::Places(_)) && (absent_too || !r.absent));
        // Where there is one final for the first of each heat, the others are done.
        if moving.is_none() && matches!(sizes, Sizes::Places(_)) {
            out.extend(runners.iter().filter(|r| r.place.is_some() && !finals[0].iter().any(|f| f.id == r.id)).cloned());
        }
        // A last final too small joins the one above.
        if moving.is_none() && finals.len() > 1 && finals.last().map_or(0, Vec::len) + without.len() < least {
            let last = finals.pop().unwrap_or_default();
            finals.last_mut().expect("there is one above").extend(last);
        }
        let mut by_hand = HashSet::new();
        for (id, to) in moves.iter().map(|(id, to)| (id, text(to))) {
            let Some(runner) = runners.iter().find(|r| r.id == *id) else { continue };
            by_hand.insert(id.clone());
            finals.iter_mut().chain([&mut without, &mut out]).for_each(|group| group.retain(|r| r.id != *id));
            match to.chars().next().filter(|c| to.len() == 1 && c.is_ascii_uppercase()) {
                Some(letter) => {
                    let at = (letter as u8 - b'A') as usize;
                    let last = finals.len() - 1;
                    finals[at.min(last)].push(runner.clone());
                }
                None => out.push(runner.clone()),
            }
        }
        let count = finals.len();
        let unranked = moving.is_none() && (unplaced == "unranked"
            || (count == 1 && unplaced == "ranked" && rules::single_final_unplaced(&request.setting_str("rules", rules::CLUB), &field(base, "name"))));
        let mut shown = Vec::new();
        let mut moved = 0;
        for (n, group) in finals.iter().enumerate() {
            let class = (count > 1).then(|| {
                let (doc, operation) = split_doc(request, base, &stage_id, BY_RESULT, n);
                operations.extend(operation);
                doc
            });
            let class_id = class.as_ref().map(|c| field(c, "id"));
            let tail: &[Qualified] = if n + 1 == count { &without } else { &[] };
            let mut runners_shown = Vec::new();
            for runner in group.iter().chain(tail) {
                let Some(person) = people.get(&runner.id) else { continue };
                let doc = placed(request, person, &stage_id, class_id.as_deref(), true);
                let doc = marked(doc, person, &stage_id, unranked && runner.place.is_none());
                moved += usize::from(doc.is_some());
                runners_shown.push(json!({
                    "id": runner.id, "name": field(person, "name"), "club": field(person, "club"),
                    "heat": if moving.is_none() && entered.len() > 1 { json!(runner.heat + 1) } else { Value::Null },
                    // The final they ran before this one.
                    "from": moving.as_ref().filter(|_| runner.heat < count).map(|_| letter(runner.heat)),
                    "place": runner.place, "time_seconds": runner.time, "by_hand": by_hand.contains(&runner.id),
                    "moved": doc.is_some(),
                }));
                operations.extend(doc.map(|doc| write("update", "competitors", &doc)));
            }
            shown.push(json!({
                "name": class.as_ref().map(|c| field(c, "name")).unwrap_or_else(|| field(base, "name")),
                "letter": letter(n),
                "runners": runners_shown,
            }));
        }
        let mut out_shown = Vec::new();
        for runner in &out {
            let Some(person) = people.get(&runner.id) else { continue };
            let doc = placed(request, person, &stage_id, None, false);
            moved += usize::from(doc.is_some());
            out_shown.push(json!({ "id": runner.id, "name": field(person, "name"), "club": field(person, "club"), "absent": runner.absent }));
            operations.extend(doc.map(|doc| write("update", "competitors", &doc)));
        }
        operations.extend(left_over(request, &base_id, &stage_id, BY_RESULT, if count > 1 { count } else { 0 }));
        if over && !again {
            operations.truncate(before);
        }
        plan.push(json!({ "category_id": base_id, "name": field(base, "name"), "entrants": runners.len(), "run": over,
                          "groups": shown, "out": out_shown, "moved": moved }));
    }
    operations.extend(remembered(round, moves));
    Ok(json!({ "plan": plan, "operations": operations }))
}

fn letter(nth: usize) -> String {
    ((b'A' + nth.min(25) as u8) as char).to_string()
}

/// Whether a category's heats or finals on a stage are made and somebody has run them: what is
/// decided afterwards of the stage before must not deal them out again.
pub(super) fn made_and_run(request: &Request<'_>, round: &Value, base_id: &str) -> bool {
    yes(round, "finals_made") && super::knockout::ran(request, round, base_id)
}

/// The stage saying its finals are made, and what was decided by hand in them.
fn remembered(round: &Value, moves: Map<String, Value>) -> Option<Value> {
    let held = round.get("finals_by_hand").and_then(Value::as_object).cloned().unwrap_or_default();
    (held != moves || !yes(round, "finals_made")).then(|| {
        let mut doc = round.clone();
        doc["finals_by_hand"] = Value::Object(moves);
        doc["finals_made"] = json!(true);
        write("update", "stages", &doc)
    })
}

/// `doc`, or the entry as it is, with the stage among those run out of competition or not. A
/// runner without a qualification result runs the final for the time alone (B A.3.3.1).
fn marked(doc: Option<Value>, competitor: &Value, stage_id: &str, unranked: bool) -> Option<Value> {
    let mut stages: Vec<String> =
        competitor.get("ooc_stage_ids").and_then(Value::as_array).into_iter().flatten().map(text).collect();
    let is = stages.iter().any(|s| s == stage_id);
    if is == unranked {
        return doc;
    }
    if unranked {
        stages.push(stage_id.to_owned());
    } else {
        stages.retain(|s| s != stage_id);
    }
    let mut doc = doc.unwrap_or_else(|| competitor.clone());
    doc["ooc_stage_ids"] = json!(stages);
    Some(doc)
}

/// How many entries of a final stage are not where the qualification now puts them: the list was
/// made, and a result has changed since.
pub fn finals_out_of_date(request: &Request<'_>, stage: &Value) -> Vec<String> {
    if !yes(stage, "finals_made") {
        return Vec::new();
    }
    let input = json!({ "stage_id": field(stage, "id") });
    let again = Request { input: &input, ..*request };
    let Ok(plan) = make_finals(&again) else { return Vec::new() };
    plan["plan"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|category| category["run"] != true)
        .flat_map(|category| category["groups"].as_array().into_iter().flatten())
        .flat_map(|group| group["runners"].as_array().into_iter().flatten())
        .filter(|runner| runner["moved"] == true)
        .map(|runner| field(runner, "name"))
        .collect()
}

/// A final's starting order by the qualification, by the race's `final_order`: those without a
/// result first, and ties by lot — the order `drawn` gives them.
pub fn by_qualification<'a>(drawn: Vec<&'a Value>, of: &HashMap<String, Qualified>, how: &str) -> Vec<&'a Value> {
    let result = |c: &&Value| of.get(&field(c, "id")).filter(|q| q.place.is_some());
    let (mut placed, without): (Vec<&Value>, Vec<&Value>) = drawn.into_iter().partition(|c| result(c).is_some());
    match how {
        // The winner of the highest heat last, before them the winners of the others.
        "place" => placed.sort_by_key(|c| result(c).map(|q| (-q.place.unwrap_or(0), q.heat))),
        "time" => placed.sort_by_key(|c| result(c).map(|q| -q.time.unwrap_or(0))),
        "time_first" => placed.sort_by_key(|c| result(c).map(|q| q.time.unwrap_or(0))),
        // After the finals before (IOF 12.22): from the lowest up, in each those without a place
        // first and the winner last.
        "finals" => {
            let mut all: Vec<&Value> = without.into_iter().chain(placed).collect();
            all.sort_by_key(|c| of.get(&field(c, "id")).map(|q| (std::cmp::Reverse(q.heat), q.place.is_some(), -q.place.unwrap_or(0))));
            return all;
        }
        _ => {}
    }
    without.into_iter().chain(placed).collect()
}

/// Everybody's qualification for a final stage, by competitor.
pub fn all_qualified(request: &Request<'_>, final_id: &str) -> HashMap<String, Qualified> {
    let round = request.data.get("stages").iter().find(|s| field(s, "id") == final_id);
    if let Some(before) = round.and_then(|round| final_before(request, round)) {
        return bases(request)
            .into_iter()
            .flat_map(|base| finals_run(request, before, &field(base, "id")))
            .map(|q| (q.id.clone(), q))
            .collect();
    }
    let Some(source) = source_of(request, final_id) else { return HashMap::new() };
    bases(request)
        .into_iter()
        .flat_map(|base| qualified(request, source, &field(base, "id")).0)
        .map(|q| (q.id.clone(), q))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `heats` heats of `n` runners, the last of each `lost` without a result; nobody tied.
    fn field_of(n: usize, heats: usize, lost: usize) -> (Vec<Qualified>, Vec<usize>) {
        let entered: Vec<usize> = (0..heats).map(|h| n / heats + usize::from(h < n % heats)).collect();
        let mut out = Vec::new();
        for (heat, size) in entered.iter().enumerate() {
            for place in 1..=*size {
                let valid = place + lost <= *size;
                out.push(Qualified {
                    id: format!("{heat}-{place}"),
                    heat,
                    place: valid.then_some(place as i64),
                    time: valid.then_some(1000 + place as i64 * 10 + heat as i64),
                    absent: false,
                });
            }
        }
        (out, entered)
    }

    fn sizes(n: usize, per_heat: usize, rule: Sizes) -> Vec<usize> {
        let (runners, entered) = field_of(n, n.div_ceil(per_heat), 0);
        fill_finals(&runners, &entered, rule).iter().map(Vec::len).collect()
    }

    #[test]
    fn finals_are_as_the_rules_say() {
        let mtfsz = |n| sizes(n, 40, Sizes::Half(24));
        assert_eq!(mtfsz(9), [9]);
        assert_eq!(mtfsz(10), [5, 5]);
        assert_eq!(mtfsz(47), [24, 23]);
        assert_eq!(mtfsz(48), [24, 24]);
        assert_eq!(mtfsz(95), [24, 24, 24, 23]);
        assert_eq!(sizes(71, 40, Sizes::Half(36)), [36, 35]);
        assert_eq!(sizes(95, 30, Sizes::Each(24)), [24, 24, 24, 23]);
        assert_eq!(sizes(28, 30, Sizes::Each(25)), [25, 3]);
        assert_eq!(sizes(19, 80, Sizes::Masters(80)), [19]);
        assert_eq!(sizes(100, 80, Sizes::Masters(80)), [50, 50]);
        assert_eq!(sizes(161, 80, Sizes::Masters(80)), [81, 80]);
    }

    #[test]
    fn the_first_of_each_heat_and_then_countries_with_nobody_in() {
        let (runners, entered) = field_of(90, 3, 0);
        let first = || fill_finals(&runners, &entered, Sizes::Places(15));
        assert_eq!(first().iter().map(Vec::len).collect::<Vec<_>>(), [45]);
        // Everybody in the first fifteens is from one of two countries, and behind them each place is
        // a country of its own, the same in the three heats.
        let country = |id: &str| {
            let (_, place) = id.split_once('-').unwrap();
            let place: i64 = place.parse().unwrap();
            if place <= 15 { format!("T{}", place % 2) } else { format!("X{place}") }
        };
        let mut finals = first();
        countries_in(&mut finals, &runners, 60, country);
        assert_eq!(finals[0].len(), 60, "the sixteenth to the thirtieth, one of each");
        assert!(finals[0][45..].iter().enumerate().all(|(i, r)| r.place == Some(16 + i as i64)));
        assert!(finals[0][45..].iter().all(|r| r.heat == 0 || r.time.unwrap() - 1010 - r.heat as i64 == (r.place.unwrap() - 1) * 10));
        // Countries level for the last place are all in, one that has somebody is not, nor who was
        // over twice the winner's time.
        let mut finals = first();
        countries_in(&mut finals, &runners, 46, |id| if id.ends_with("-16") { id.to_owned() } else { "T".into() });
        assert_eq!(finals[0].len(), 48);
        let mut finals = first();
        let slow: Vec<Qualified> = runners.iter().cloned().map(|mut r| { if r.place > Some(15) { r.time = Some(9000); } r }).collect();
        countries_in(&mut finals, &slow, 60, |id| id.to_owned());
        assert_eq!(finals[0].len(), 45);
    }

    /// Finals of `size` runners each, `a1` the winner of the A final.
    fn run_finals(sizes: &[usize]) -> Vec<Vec<Qualified>> {
        let group = |(heat, size): (usize, &usize)| {
            (1..=*size).map(|n| Qualified { id: format!("{}{n}", letter(heat).to_lowercase()), heat, place: Some(n as i64), time: Some(n as i64), absent: false }).collect()
        };
        sizes.iter().enumerate().map(group).collect()
    }

    #[test]
    fn the_best_of_a_final_go_up_and_the_last_go_down() {
        let none = HashSet::new();
        let from = |finals: &[Vec<Qualified>], at: usize, which: char| finals[at].iter().filter(|r| r.id.starts_with(which)).count();
        // Every final keeps its size, whatever their number (12.22).
        for sizes in [&[50][..], &[50, 50], &[80, 80, 40], &[80, 80, 80, 30], &[80, 80, 80, 80, 25], &[80, 80, 80, 80, 80, 25]] {
            let after = promote(&run_finals(sizes), &none, vec![]);
            assert_eq!(after.iter().map(Vec::len).collect::<Vec<_>>(), sizes);
        }
        let two = promote(&run_finals(&[55, 54]), &none, vec![]);
        assert_eq!((from(&two, 0, 'b'), from(&two, 1, 'a')), (5, 5), "a tenth, rounded down");
        assert!(two[1].iter().any(|r| r.id == "a51") && !two[1].iter().any(|r| r.id == "a50"));
        let three = promote(&run_finals(&[80, 80, 40]), &none, vec![]);
        assert_eq!((from(&three, 0, 'b'), from(&three, 0, 'c'), from(&three, 1, 'a'), from(&three, 1, 'c'), from(&three, 2, 'b')), (10, 2, 12, 8, 10));
        let five = promote(&run_finals(&[80, 80, 80, 80, 25]), &none, vec![]);
        assert_eq!((from(&five, 0, 'c'), from(&five, 0, 'd'), from(&five, 0, 'e'), from(&five, 1, 'c'), from(&five, 2, 'd'), from(&five, 3, 'e')), (1, 1, 2, 10, 9, 8));
    }

    #[test]
    fn ties_move_together_and_the_first_four_of_a_heat_stay() {
        let mut finals = run_finals(&[50, 50]);
        // The last six of the A final have no place: all last, so all go down, and as many come up.
        finals[0][44..].iter_mut().for_each(|r| r.place = None);
        finals[1][6].place = Some(6);
        let after = promote(&finals, &HashSet::new(), vec![]);
        assert_eq!((after[1].iter().filter(|r| r.id.starts_with('a')).count(), after[0].iter().filter(|r| r.id.starts_with('b')).count()), (6, 7), "the sixth place is shared");
        let safe = ["a50".to_owned(), "b40".to_owned()].into_iter().collect();
        let late = Qualified { id: "z".into(), heat: 2, place: None, time: None, absent: false };
        let after = promote(&run_finals(&[50, 50]), &safe, vec![late]);
        assert!(["a50", "b40"].iter().all(|id| after[0].iter().any(|r| r.id == *id)));
        assert_eq!((after[0].len(), after[1].len(), after[1].last().unwrap().id.as_str()), (52, 49, "z"), "extra starters");
    }

    #[test]
    fn everybody_placed_is_in_one_final_whatever_the_numbers() {
        for n in 1..200 {
            for (per_heat, rule) in [(30, Sizes::Each(24)), (40, Sizes::Half(24)), (80, Sizes::Masters(80)), (30, Sizes::Each(25))] {
                for lost in [0, 1] {
                    let (runners, entered) = field_of(n, n.div_ceil(per_heat), lost);
                    let finals = fill_finals(&runners, &entered, rule);
                    let mut ids: Vec<&String> = finals.iter().flatten().map(|r| &r.id).collect();
                    let placed = runners.iter().filter(|r| r.place.is_some()).count();
                    assert_eq!(ids.len(), placed, "{n} {rule:?}");
                    ids.sort();
                    ids.dedup();
                    assert_eq!(ids.len(), placed, "nobody twice");
                    // A better place in a heat is never in a lower final.
                    for heat in 0..entered.len() {
                        let mut last = 0;
                        for (f, group) in finals.iter().enumerate() {
                            for _ in group.iter().filter(|r| r.heat == heat) {
                                assert!(f >= last, "{n} {rule:?}");
                                last = f;
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_place_shared_at_the_cut_goes_through_whole() {
        let (mut runners, entered) = field_of(48, 2, 0);
        for runner in runners.iter_mut().filter(|r| r.heat == 0 && matches!(r.place, Some(12 | 13))) {
            (runner.place, runner.time) = (Some(12), Some(1120));
        }
        let finals = fill_finals(&runners, &entered, Sizes::Half(24));
        assert_eq!(finals.iter().map(Vec::len).collect::<Vec<_>>(), [25, 23]);
    }

    #[test]
    fn places_that_do_not_divide_go_to_the_fastest() {
        let (mut runners, entered) = field_of(60, 2, 0);
        // 25 places over two heats of thirty: the thirteenth of the second heat was faster.
        for runner in runners.iter_mut().filter(|r| r.heat == 1) {
            runner.time = runner.time.map(|t| t - 5);
        }
        let finals = fill_finals(&runners, &entered, Sizes::Each(25));
        assert_eq!(finals[0].iter().filter(|r| r.heat == 1).count(), 13);
    }

    fn entry(id: usize, club: &str, ranking: Option<usize>) -> Value {
        json!({ "id": format!("c{id}"), "club": club, "ranking": ranking })
    }

    #[test]
    fn heats_are_equal_and_a_club_is_spread_over_them() {
        let none = Clubs::of(&empty(&Default::default()));
        let names = ["DSE", "DSE", "PVS", "SPA", "TTE", "HSE", "DSE", "PVS"];
        let field_in: Vec<Value> = (0..95).map(|i| entry(i, names[i * i % names.len()], Some(i + 1).filter(|r| r % 2 == 1))).collect();
        let refs: Vec<&Value> = field_in.iter().collect();
        for how in ["clubs", "ranking", "random"] {
            let heats = deal_heats(&refs, 3, how, &none, 5);
            let lens: Vec<usize> = heats.iter().map(Vec::len).collect();
            assert_eq!(lens.iter().sum::<usize>(), 95);
            assert!(lens.iter().max().unwrap() - lens.iter().min().unwrap() <= 1, "{how} {lens:?}");
            if how == "clubs" {
                for club in names {
                    let per: Vec<usize> = heats.iter().map(|h| h.iter().filter(|c| c["club"] == club).count()).collect();
                    assert!(per.iter().max().unwrap() - per.iter().min().unwrap() <= 1, "{club} {per:?}");
                }
            }
        }
        // The table goes by the place among the entered ranked, not the place on the list.
        let seeded = deal_heats(&refs, 3, "ranking", &none, 5);
        assert!(seeded[2].iter().any(|c| c["id"] == "c0") && seeded[1].iter().any(|c| c["id"] == "c2") && seeded[0].iter().any(|c| c["id"] == "c4"));
    }

    fn empty<'a>(data: &'a crate::Collections) -> Request<'a> {
        static EVENT: std::sync::LazyLock<crate::EventRef> = std::sync::LazyLock::new(|| crate::EventRef {
            id: "e".into(), name: "e".into(), slug: "e".into(), schema: None,
        });
        static CONFIG: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);
        static INPUT: Value = Value::Null;
        Request { event: &EVENT, config: &CONFIG, input: &INPUT, data, readouts: &[] }
    }
}
