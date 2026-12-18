//! Which stage a card read belongs to, and what that stage said about it.
//!
//! The reading of a card read — whose it was, what class, what verdict — is the same question
//! at every finish and is answered once, in [`crate::readouts`]. What is particular to a
//! series is that a competitor runs **every day on one card**, so which stage a read was filed
//! under decides which of their results it is being shown against. A day-three read matched
//! against day one's table would be handed the wrong run's time and would look entirely
//! plausible.
//!
//! **The stages are rows, not declarations.** Every other format naming stages here names
//! them in its source; a series' days are documents somebody added this morning, so the list
//! is built per request from the `stages` collection in day order — and it must be the same
//! order [`super::stage::readouts_for`] uses, since the two answer the same question from
//! opposite ends.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock};

use anyhow::Result;
use serde_json::{Value, json};

use crate::Request;
use crate::helpers::field;
use crate::readouts::{self, Reads};
use crate::reuse::{Dirty, Memo, Scoping};
use crate::spec::ColumnSpec;

/// The shared card-read columns, plus the one a series needs.
///
/// **`stage_id` is a document id here**, because a series' rounds are documents. Every other
/// format's is a word — `qualification`, `final` — so the host's own Stage column could show
/// it raw and read correctly; on a stage race it showed a thirty-two character hex string in
/// the middle of the finish screen. So the round's *name* is carried as a column of its own,
/// and the screen leaves the host's out.
pub static COLUMNS: LazyLock<Vec<ColumnSpec>> = LazyLock::new(|| {
    let mut columns = crate::readouts::COLUMNS.clone();
    columns.push(
        ColumnSpec::new("stage", "Stage").sortable().filterable().groupable().priority(1),
    );
    // The round the card's own start puts the run in, where that is not the one it is filed
    // under — two rounds on one day. Hidden; what the finish's alert filters on.
    columns.push(
        ColumnSpec::new("likely_stage_name", "Looks like")
            .about("The round this run's start time puts it in, where that is not the round it was read into.")
            .filterable()
            .default_hidden()
            .priority(9),
    );
    columns
});

/// Fills the shared card-read columns in, from the stage each read belongs to.
pub fn annotate(request: &Request<'_>, rows: &mut [Value]) -> Result<()> {
    annotate_reusing(request, rows, None).map(|_| ())
}

/// What [`annotate_reusing`] keeps: each round's results, by the class they are ranked in.
#[derive(Default)]
pub struct Kept {
    rounds: HashMap<String, BTreeMap<String, Arc<Vec<Value>>>>,
}

/// **Which class a document feeds** — the rule for an individual competition, where a
/// runner's result moves the places of their own class and nobody else's.
///
/// A team competition will want a rule of its own (a member's run moving the team's result
/// too) over the same comparison: see [`crate::reuse::Scoping`].
pub struct ByClass;

/// A class as a group name, so other kinds of group can sit beside it.
fn class_group(category_id: &str) -> String {
    format!("category:{category_id}")
}

/// What somebody's run moves: their own classes, and in a relay their team-mates', whose legs
/// begin where theirs end.
fn moved_by(entry: &Value, request: &Request<'_>) -> Vec<String> {
    let team = field(entry, "team_id");
    if team.is_empty() || super::teams::form_of(request) != super::teams::RELAY {
        return classes_of(entry);
    }
    request.data.get("competitors").iter().filter(|c| field(c, "team_id") == team).chain([entry]).flat_map(classes_of).collect()
}

/// Every class an entry runs in: its own, and the heat, final or earlier class it has in a round.
fn classes_of(entry: &Value) -> Vec<String> {
    let mut out = vec![class_group(&field(entry, "category_id"))];
    for class in entry.get("round_classes").and_then(Value::as_object).into_iter().flat_map(|by| by.values()) {
        out.push(class_group(&crate::helpers::text(class)));
    }
    out
}

fn entry_of<'a>(request: &'a Request<'_>, competitor_id: &str) -> Option<&'a Value> {
    request.data.get("competitors").iter().find(|c| field(c, "id") == competitor_id)
}

impl Scoping for ByClass {
    fn scoped(&self) -> &[&str] {
        &["competitors", "start_list", "start_checks", "stage_results"]
    }

    /// The start's list of strays: nothing a round's results read.
    fn unread(&self) -> &[&str] {
        &["start_strangers"]
    }

    fn groups_of(&self, collection: &str, doc: &Value, request: &Request<'_>) -> Option<Vec<String>> {
        let mut groups = Vec::new();
        if collection == "competitors" {
            groups.extend(moved_by(doc, request));
            return Some(groups);
        }
        let competitor = field(doc, "competitor_id");
        if competitor.is_empty() {
            // A row about nobody in particular: no telling what it moves.
            return None;
        }
        // Somebody not (or no longer) entered moves no class.
        if let Some(entry) = entry_of(request, &competitor) {
            groups.extend(moved_by(entry, request));
        }
        if collection == "stage_results" && doc.get("category_id").is_some() {
            groups.push(class_group(&field(doc, "category_id")));
        }
        Some(groups)
    }

    /// Whoever it was said to be, and whoever holds its number.
    fn groups_of_read(&self, read: &Value, request: &Request<'_>) -> Option<Vec<String>> {
        let mut groups = Vec::new();
        if let crate::helpers::Whose::Stated(id) = crate::helpers::whose(read)
            && let Some(entry) = entry_of(request, id)
        {
            groups.extend(moved_by(entry, request));
        }
        let card = field(read, "card_number");
        if !card.trim().is_empty() {
            for holder in request.data.get("competitors").iter().filter(|c| field(c, "si_card") == card) {
                groups.extend(moved_by(holder, request));
            }
        }
        Some(groups)
    }
}

/// [`annotate`], reusing the classes of `previous` that nothing since has touched
/// ([`crate::reuse`]). Returns what to keep for next time.
pub fn annotate_reusing(request: &Request<'_>, rows: &mut [Value], previous: Option<(&Request<'_>, &Memo)>) -> Result<Kept> {
    let earlier = previous.and_then(|(was, memo)| Some((was, memo.downcast_ref::<Kept>()?)));
    let dirty = earlier.map_or(Dirty::All, |(was, _)| crate::reuse::dirty(was, request, &ByClass));
    super::teams::say(rows, "competitor_id", &super::teams::legs_of_reads(request));
    super::teams::say(rows, "stage_id", &super::knockout::rounds_of_reads(request));
    let told_apart = super::teams::told_apart(request);
    let request = &Request { readouts: told_apart.as_deref().unwrap_or(request.readouts), ..*request };
    let mut kept = Kept::default();
    let ids = super::stage::ordered_stage_ids(request);
    let stages: Vec<&str> = ids.iter().map(String::as_str).collect();
    let reads = Reads {
        entries: "competitors",
        card_field: "si_card",
        name_field: "name",
        categories: "categories",
        stages: &stages,
        // **The desk stamps; this is the safety net.** A series' days do not overlap, so the
        // finish is genuinely *on* a day and says so, and every read recorded afterwards
        // carries it. The reads that arrive before anybody picks — the reader was listening
        // before the morning was chosen — would otherwise sit on the screen saying "Not in a
        // stage" with no result beside them for the rest of the day. Position on the card
        // answers those, and a stamped read keeps its stamp.
        stage_by_run_order: true,
        hire: Some(readouts::HireFields { hired: "hire_card", returned: "hire_returned" }),
        enters: Some(super::enters),
    };
    // **One round is every read's round.** Run order only places a read with somebody behind
    // it, so on an event with nobody picked as the finish's round a read nobody has been named
    // for sat in no round at all — and on an event with one round there is nothing to decide.
    if let [only] = stages.as_slice() {
        for row in rows.iter_mut() {
            if field(row, "stage_id").is_empty()
                && let Some(object) = row.as_object_mut()
            {
                object.insert("stage_id".to_owned(), json!(only));
            }
        }
    }
    let stages_data = request.data.get("stages");
    readouts::annotate(request, rows, &reads, |stage_id| {
        let Some(stage) = stages_data.iter().find(|s| field(s, "id") == stage_id) else {
            // A read filed under a stage that has since been deleted. Nobody's result, which
            // is what the screen will say.
            return Ok(Vec::new());
        };
        let before = earlier.and_then(|(_, k)| k.rounds.get(stage_id));
        let fresh = |wanted: &dyn Fn(&str) -> bool| {
            super::stage::stage_rows_by_class(request, stage, wanted)
                .into_iter()
                .map(|(class, rows)| (class, Arc::new(rows)))
        };
        let by_class: BTreeMap<String, Arc<Vec<Value>>> = match (before, &dirty) {
            (Some(before), Dirty::Groups(_)) => before
                .iter()
                .filter(|(class, _)| !dirty.touches(&class_group(class)))
                .map(|(class, rows)| (class.clone(), rows.clone()))
                .chain(fresh(&|class| dirty.touches(&class_group(class))))
                .collect(),
            _ => fresh(&|_| true).collect(),
        };
        let parts = by_class.values().cloned().collect();
        kept.rounds.insert(stage_id.to_owned(), by_class);
        Ok(parts)
    })?;

    // The round's name, now that `annotate` has settled which round each read is in —
    // including the ones it worked out from the card. Done after, deliberately: doing it
    // before would name the round a read arrived carrying rather than the one it counts in.
    for row in rows.iter_mut() {
        let stage_id = field(row, "stage_id");
        let name = stages_data
            .iter()
            .find(|s| field(s, "id") == stage_id)
            .map(|s| field(s, "name"))
            .unwrap_or_default();
        if let Some(object) = row.as_object_mut() {
            object.insert("stage".to_owned(), json!(name));
        }
    }

    // **A run that looks like another round's** — two rounds on one day, the finish already
    // switched to the afternoon while a morning straggler's card is read. Filed under the
    // afternoon it is a mispunch on the wrong course and the morning still has them out, and
    // nothing on the screen says why. The card's own start says which round it was: of the
    // rounds on the same day, the last whose zero time it is not more than ten minutes
    // before. Said on the row (`likely_stage`, `likely_stage_name`), never acted on: the desk
    // moves it, or knows better.
    let rounds_by_day: Vec<(String, String, i64, String)> = stages_data
        .iter()
        .map(|s| {
            (
                field(s, "id"),
                super::stage::stage_date(request, s),
                super::stage::zero_time(request, s),
                field(s, "name"),
            )
        })
        .collect();
    // Where the stages overlap the clock says nothing about which one a run was of.
    let rounds_by_day = if request.setting_bool("rounds_overlap", false) { Vec::new() } else { rounds_by_day };
    for row in rows.iter_mut() {
        let stamped = field(row, "stage_id");
        let Some((_, day, own_zero, _)) = rounds_by_day.iter().find(|(id, ..)| *id == stamped) else { continue };
        if day.is_empty() {
            continue;
        }
        let run = readouts::as_run(row);
        let Some(start) = run
            .get("punches")
            .and_then(Value::as_array)
            .and_then(|p| crate::helpers::punch_time(p, "START").or_else(|| p.first().and_then(|x| x.get("timestamp")).and_then(crate::helpers::integer)))
        else {
            continue;
        };
        let likely = rounds_by_day
            .iter()
            .filter(|(_, d, zero, _)| d == day && *zero - 600 <= start)
            .max_by_key(|(_, _, zero, _)| *zero);
        // Two rounds with one zero time cannot be told apart by the clock, so nothing is said.
        if let Some((id, _, zero, name)) = likely
            && *id != stamped
            && zero != own_zero
            && let Some(object) = row.as_object_mut()
        {
            object.insert("likely_stage".to_owned(), json!(id));
            object.insert("likely_stage_name".to_owned(), json!(name));
        }
    }

    // Where cards are not tied, a read nobody has been named for yet gets the class its
    // punches point to, marked as a guess — the desk's starting point, never a result.
    if rows.iter().any(|row| field(row, "result") == readouts::UNCHOSEN) {
        let courses = request.data.get("courses");
        let classes = request.data.get("categories");
        for row in rows.iter_mut() {
            if field(row, "result") != readouts::UNCHOSEN {
                continue;
            }
            let Some(course) = guess_course(courses, row) else { continue };
            let ids: Vec<String> = course
                .get("category_ids")
                .and_then(Value::as_array)
                .map(|ids| ids.iter().map(crate::helpers::text).collect())
                .unwrap_or_default();
            let names: Vec<String> = ids
                .iter()
                .filter_map(|id| classes.iter().find(|c| field(c, "id") == *id))
                .map(|c| field(c, "name"))
                .collect();
            if let Some(object) = row.as_object_mut() {
                object.insert("category".to_owned(), json!(names.join(", ")));
                object.insert("category_guessed".to_owned(), json!(true));
                object.insert("guessed_category_ids".to_owned(), json!(ids));
                // Its name from the course file, else its number — as the export names it.
                let name = match crate::helpers::trimmed(course, "course_name") {
                    none if none.is_empty() => field(course, "number"),
                    named => named,
                };
                object.insert("guessed_course".to_owned(), json!(name));
            }
        }
    }
    Ok(kept)
}

/// The course a card was run on, from its punches, among its round's courses.
///
/// Each course is scored by how many of its controls the card holds in order (longest common
/// subsequence): fully punched beats partly, a longer fully punched course beats a shorter one
/// it contains, and fewer controls the course does not have breaks a tie. Nothing fully
/// punched still guesses the closest, provided more than half of it was found.
pub(crate) fn guess_course<'a>(courses: &'a [Value], row: &Value) -> Option<&'a Value> {
    const MARKERS: [&str; 4] = ["START", "CHECK", "CLEAR", "FINISH"];
    let card: Vec<String> = row
        .get("punches")
        .and_then(Value::as_array)
        .map(|punches| punches.iter().map(|p| field(p, "control")).filter(|c| !MARKERS.contains(&c.as_str())).collect())
        .unwrap_or_default();
    if card.is_empty() {
        return None;
    }
    let stage = field(row, "stage_id");
    let of_round: Vec<&Value> = courses.iter().filter(|c| !stage.is_empty() && field(c, "stage_id") == stage).collect();
    let pool: Vec<&Value> = if of_round.is_empty() { courses.iter().collect() } else { of_round };

    let mut best: Option<(&Value, (bool, f64, i64))> = None;
    for course in pool {
        let controls: Vec<String> = course
            .get("controls")
            .and_then(Value::as_array)
            .map(|list| list.iter().map(crate::helpers::text).collect())
            .unwrap_or_default();
        let classes = course.get("category_ids").and_then(Value::as_array).map_or(0, Vec::len);
        if controls.is_empty() || classes == 0 {
            continue;
        }
        let found = in_order(&controls, &card);
        if found * 2 <= controls.len() {
            continue;
        }
        let complete = found == controls.len();
        let extra = card.iter().filter(|c| !controls.contains(c)).count() as i64;
        let reach = if complete { controls.len() as f64 } else { found as f64 / controls.len() as f64 };
        let key = (complete, reach, -extra);
        let better = match &best {
            None => true,
            Some((_, held)) => key.partial_cmp(held) == Some(std::cmp::Ordering::Greater),
        };
        if better {
            best = Some((course, key));
        }
    }
    best.map(|(course, _)| course)
}

/// How many of `course` appear in `card` in the same order.
fn in_order(course: &[String], card: &[String]) -> usize {
    let mut row = vec![0usize; card.len() + 1];
    for control in course {
        let mut diagonal = 0;
        for j in 1..=card.len() {
            let above = row[j];
            row[j] = if *control == card[j - 1] { diagonal + 1 } else { row[j].max(row[j - 1]) };
            diagonal = above;
        }
    }
    row[card.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn course(id: &str, controls: &[&str], classes: &[&str]) -> Value {
        json!({ "id": id, "stage_id": "s", "controls": controls, "category_ids": classes, "course_name": id })
    }

    fn read(controls: &[&str]) -> Value {
        let punches: Vec<Value> = controls.iter().map(|c| json!({ "control": c, "timestamp": 0 })).collect();
        json!({ "stage_id": "s", "punches": punches })
    }

    /// With one round there is nothing to decide: a read with no round, and nobody named for
    /// it, is still that round's.
    #[test]
    fn with_one_round_every_read_is_in_it() {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let config: serde_json::Map<String, Value> = [("cards_tied".to_owned(), json!(false))].into_iter().collect();
        let input = Value::Null;
        let mut data = crate::Collections::new();
        data.insert("stages", vec![json!({ "id": "only", "name": "Day", "day": 1 })]);
        let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] };
        let mut rows = vec![json!({ "id": "r1", "card_number": "5", "punches": [] })];
        annotate(&request, &mut rows).unwrap();
        assert_eq!(field(&rows[0], "stage_id"), "only");
        assert_eq!(field(&rows[0], "stage"), "Day");
    }

    #[test]
    fn a_card_is_put_on_the_course_its_punches_run() {
        let courses = [
            course("short", &["31", "32", "33"], &["a"]),
            course("long", &["31", "32", "34", "33"], &["b", "c"]),
            course("other", &["40", "41", "42"], &["d"]),
        ];
        let id = |r: &Value| guess_course(&courses, r).map(|c| field(c, "id"));
        assert_eq!(id(&read(&["START", "31", "32", "33", "FINISH"])).as_deref(), Some("short"));
        assert_eq!(id(&read(&["31", "32", "34", "33"])).as_deref(), Some("long"), "not the course it contains");
        assert_eq!(id(&read(&["31", "34", "33"])).as_deref(), Some("long"), "the closest, mispunched");
        assert_eq!(id(&read(&["40", "42"])).as_deref(), Some("other"));
        assert_eq!(id(&read(&["99"])), None, "too little of anything is no guess");
    }

    /// **Reusing is never a different answer.** After each kind of change, the classes kept
    /// from last time plus the ones worked out again are exactly what working it all out gives.
    #[test]
    fn reusing_last_answer_gives_the_whole_answer() {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let config = serde_json::Map::new();
        let input = Value::Null;
        let mut data = crate::Collections::new();
        data.insert("stages", vec![json!({ "id": "s", "name": "Day", "day": 1, "zero_time": "10:00" })]);
        data.insert("categories", ["c1", "c2", "c3"].iter().map(|c| json!({ "id": c, "name": c })).collect());
        data.insert(
            "courses",
            ["c1", "c2", "c3"].iter().map(|c| json!({ "id": format!("k{c}"), "stage_id": "s", "controls": ["31", "32"], "category_ids": [c] })).collect(),
        );
        let entry = |n: usize, class: &str| json!({ "id": format!("p{n}"), "name": format!("P{n}"), "category_id": class, "si_card": format!("{}", 100 + n) });
        data.insert("competitors", (0..9).map(|n| entry(n, ["c1", "c2", "c3"][n % 3])).collect());
        for name in ["start_list", "start_checks", "stage_results", "teams"] {
            data.insert(name, vec![]);
        }
        let card = |n: usize, finish: i64, controls: &[&str]| {
            let mut punches = vec![json!({ "control": "START", "timestamp": 36000 })];
            punches.extend(controls.iter().map(|c| json!({ "control": c, "timestamp": 36100 })));
            punches.push(json!({ "control": "FINISH", "timestamp": 36000 + finish }));
            json!({ "id": format!("r{n}"), "card_number": format!("{}", 100 + n), "stage_id": "s", "punches": punches })
        };
        let mut reads: Vec<Value> = (0..6).map(|n| card(n, 600 + 30 * n as i64, &["31", "32"])).collect();

        let run = |data: &crate::Collections, reads: &[Value], previous: Option<(&Request<'_>, &Memo)>| {
            let request = Request { event: &event, config: &config, input: &input, data, readouts: reads };
            let mut rows = reads.to_vec();
            let kept = annotate_reusing(&request, &mut rows, previous).unwrap();
            (rows, Arc::new(kept) as Memo)
        };
        let whole = |data: &crate::Collections, reads: &[Value]| run(data, reads, None).0;

        let (_, mut memo) = run(&data, &reads, None);
        let mut was_data = data.clone();
        let mut was_reads = reads.clone();
        let mut step = |data: &crate::Collections, reads: &[Value], what: &str, touches_all: bool| {
            let before = Request { event: &event, config: &config, input: &input, data: &was_data, readouts: &was_reads };
            let now = Request { event: &event, config: &config, input: &input, data, readouts: reads };
            assert_eq!(crate::reuse::dirty(&before, &now, &ByClass) == Dirty::All, touches_all, "{what}");
            let (rows, kept) = run(data, reads, Some((&before, &memo)));
            assert_eq!(rows, whole(data, reads), "{what}");
            memo = kept;
            was_data = data.clone();
            was_reads = reads.to_vec();
        };

        reads.push(card(6, 500, &["31", "32"]));
        step(&data, &reads, "a new read places its runner first in c1", false);

        reads.push(card(7, 700, &["31"]));
        step(&data, &reads, "a mispunch", false);

        let mut competitors = data.get("competitors").to_vec();
        competitors[0]["category_id"] = json!("c3");
        data.insert("competitors", competitors);
        step(&data, &reads, "a runner moved from c1 to c3", false);

        data.insert("stage_results", vec![json!({ "id": "o", "stage_id": "s", "competitor_id": "p1", "category_id": "c1", "status": "OK", "elapsed_seconds": 1 })]);
        step(&data, &reads, "a result by hand, ranked in another class", false);

        reads.remove(2);
        step(&data, &reads, "a read deleted", false);

        let mut courses = data.get("courses").to_vec();
        courses[0]["controls"] = json!(["31"]);
        data.insert("courses", courses);
        step(&data, &reads, "a course changed", true);
    }
}
