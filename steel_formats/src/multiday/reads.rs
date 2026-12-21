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

use std::collections::{BTreeMap, HashMap, HashSet};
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
        ColumnSpec::new("stage", "Stage").sortable().filterable().groupable().priority(3),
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
    // The class whose course a mispunched run is a clean run of — somebody who went out in
    // another class without saying. Hidden; what the finish's alert filters on.
    columns.push(
        ColumnSpec::new("likely_class_name", "Ran the course of")
            .about("The class whose course this run is a clean run of, where it is a mispunch on their own.")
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
    /// Whether the rounds are the competition's own results — of individuals, each read one
    /// run. A relay's and a knock-out's are worked out on reads told apart for the read log.
    plain: bool,
    /// Every read as it was annotated, by its id, with what that depended on — so that a read
    /// nothing has touched is handed back as it was ([`annotate_reusing`]).
    rows: HashMap<String, KeptRow>,
}

/// One annotated read, kept.
struct KeptRow {
    row: Arc<Value>,
    /// The classes its runner is ranked in. Empty for a read with no runner, which depends on
    /// who holds which card and is worked out every time.
    groups: Vec<String>,
    card: String,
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

    /// The start's list of strays and its lanes: nothing a round's results read.
    fn unread(&self) -> &[&str] {
        &["start_strangers", "start_lanes"]
    }

    fn groups_of(&self, collection: &str, doc: &Value, request: &Request<'_>) -> Option<Vec<String>> {
        let mut groups = Vec::new();
        if collection == "competitors" {
            groups.extend(moved_by(doc, request));
            // **And whoever else holds their card.** A read is its card's first holder's, so
            // an entry taking a card up or giving it up changes whose reads those are — and
            // with them the results of a class this entry was never in. Asked of the entry as
            // it was and as it is, so both the card given up and the card taken are covered.
            let card = field(doc, "si_card");
            if !card.is_empty() {
                let id = field(doc, "id");
                for other in request.data.get("competitors").iter().filter(|c| field(c, "si_card") == card && field(c, "id") != id) {
                    groups.extend(moved_by(other, request));
                }
            }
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

    /// **A runner ticked off at the start moves no result.** A round reads two things of a
    /// start check — that somebody did not start, and a start time the start gave them
    /// (`stage::not_started_at`, `stage::moved_at_the_start`) — and a tick that changes
    /// neither is half of what is written on a race morning. When it was made, by which card,
    /// what was noted: none of it is a place or a time.
    fn unmoved(&self, collection: &str, before: Option<&Value>, after: Option<&Value>) -> bool {
        if collection != "start_checks" {
            return false;
        }
        let read = |check: Option<&Value>| {
            let absent = check.is_some_and(|c| field(c, "status") == "dns");
            let minute = check.and_then(|c| c.get("start_minute")).and_then(crate::helpers::integer);
            (absent, minute)
        };
        // Whose and which round it is, where both are there: a check is never moved to somebody else.
        let about = |check: &Value| (field(check, "stage_id"), field(check, "competitor_id"));
        let same_runner = match (before, after) {
            (Some(was), Some(is)) => about(was) == about(is),
            _ => true,
        };
        same_runner && read(before) == read(after)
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
///
/// **A read nothing touched is the read as it was.** A card read moves one class; every other
/// read's row — whose it was, its verdict, its time and place — is what it was a moment ago,
/// and making all of them again was most of what a card cost on a large race. A row is kept
/// only when all of this holds, and worked out otherwise:
///
/// - the competition is of individuals (a relay's legs and a knock-out's rounds are told
///   apart across reads, [`super::teams::told_apart`]);
/// - only classes moved ([`Dirty::Groups`]) — a course, a round or a setting moves everything;
/// - its runner is in none of the classes that moved, and it had a runner;
/// - the read itself is as it was, and its card is no card that a changed read or a changed
///   entry carries or carried — a card changing hands is how a read changes whose it is.
///
/// The guarantee is a test: after every kind of change, and after a long random run of them,
/// kept plus worked out equals worked out whole (`reusing_last_answer_gives_the_whole_answer`,
/// `a_long_random_morning_reused_is_the_morning_worked_out_whole`).
pub fn annotate_reusing(request: &Request<'_>, rows: &mut [Value], previous: Option<(&Request<'_>, &Memo)>) -> Result<Kept> {
    let ids: Vec<String> = rows.iter().map(|row| field(row, "id")).collect();
    let taken: Vec<std::cell::RefCell<Value>> = rows.iter_mut().map(|row| std::cell::RefCell::new(std::mem::take(row))).collect();
    let (shared, kept) = annotate_shared(request, &ids, &|at| taken[at].take(), previous, &[])?;
    for (row, made) in rows.iter_mut().zip(shared) {
        *row = (*made).clone();
    }
    Ok(kept)
}

/// [`annotate_reusing`], handing the rows back shared: a row kept from last time is that very
/// row, and one worked out is made once and kept as it is handed over. `ids` are the reads'
/// in order, `row` makes the unannotated row at a place in that order and is asked only for
/// the ones worked out.
pub fn annotate_shared(
    request: &Request<'_>,
    ids: &[String],
    row: &dyn Fn(usize) -> Value,
    previous: Option<(&Request<'_>, &Memo)>,
    detail: &[&str],
) -> Result<(Vec<Arc<Value>>, Kept)> {
    let earlier = previous.and_then(|(was, memo)| Some((was, memo.downcast_ref::<Kept>()?)));
    let dirty = earlier.map_or(Dirty::All, |(was, _)| crate::reuse::dirty(was, request, &ByClass));
    let plain = !super::teams::is_team_race(request)
        && super::teams::legs_of_reads(request).is_empty()
        && super::knockout::rounds_of_reads(request).is_empty();
    let keep: Vec<Option<&KeptRow>> = match (&dirty, earlier) {
        (Dirty::Groups(moved), Some((was, kept))) if plain && !kept.rows.is_empty() => match touched(was, request) {
            Some((reads, cards)) => ids
                .iter()
                .map(|id| {
                    let held = kept.rows.get(id)?;
                    (!held.groups.is_empty()
                        && !held.groups.iter().any(|group| moved.contains(group))
                        && !reads.contains(id)
                        && !cards.contains(&held.card))
                    .then_some(held)
                })
                .collect(),
            None => vec![None; ids.len()],
        },
        _ => vec![None; ids.len()],
    };
    // The rows to work out, made; the rest are the rows they were.
    let mut work: Vec<Value> = Vec::new();
    let mut places: Vec<usize> = Vec::new();
    let mut also: std::collections::BTreeSet<String> = Default::default();
    for (at, held) in keep.iter().enumerate() {
        match held {
            Some(held) => {
                also.insert(field(&held.row, "stage_id"));
            }
            None => {
                places.push(at);
                work.push(row(at));
            }
        }
    }
    // The classes whose results the rows being made will read are worked out again, legs and
    // all, whether or not they moved: what is kept of a class is kept without its legs.
    //
    // **Unless nobody asked for legs.** A list of the reads shows none (`detail` names
    // `splits`) and reads one thing off them, the controls a run still owes. So for a list
    // each class keeps only its missed legs, from the moment it is worked out
    // ([`missed_legs_only`]): every leg of every card of three days, held until the rows were
    // made, was the most memory a race ever asked of a server.
    let legs = !detail.contains(&"splits");
    let dirty = if legs { with_legs_for(request, earlier.map(|(_, kept)| kept), &work, dirty) } else { dirty };
    let mut kept = annotate_rows(request, &mut work, earlier, &dirty, &also, legs)?;
    // **Where each runner is ranked, which is not always their class**: a result given by
    // hand names the class it counts in, and stays there when the runner is moved. A row says
    // how many finished in *that* class, so it is that class moving that makes the row stale.
    let mut ranked_in: HashMap<(&str, String), Vec<String>> = HashMap::new();
    for (stage_id, by_class) in &kept.rounds {
        for (class, results) in by_class {
            for result in results.iter() {
                let who = field(result, "competitor_id");
                if !who.is_empty() {
                    ranked_in.entry((stage_id.as_str(), who)).or_default().push(class_group(class));
                }
            }
        }
    }
    // Handed back, and kept for next time: the ones as they were, and the ones just made.
    // Every entry by its id, once: looked for one row at a time it was a walk of the whole
    // field for each read.
    let entries: HashMap<&str, &Value> = if places.is_empty() {
        HashMap::new()
    } else {
        request.data.get("competitors").iter().filter_map(|entry| Some((entry.get("id")?.as_str()?, entry))).collect()
    };
    let mut made: Vec<(String, KeptRow)> = Vec::with_capacity(ids.len());
    let mut shared: Vec<Arc<Value>> = Vec::with_capacity(ids.len());
    let mut worked = work.into_iter();
    for (at, id) in ids.iter().enumerate() {
        let held = match keep[at] {
            Some(held) => KeptRow { row: held.row.clone(), groups: held.groups.clone(), card: held.card.clone() },
            None => {
                let row = worked.next().unwrap_or_default();
                let who = field(&row, "competitor_id");
                let stage_id = field(&row, "stage_id");
                let mut groups = entries.get(who.as_str()).copied().map(classes_of).unwrap_or_default();
                // Only a row with a runner depends on classes at all.
                if !groups.is_empty() {
                    groups.extend(ranked_in.get(&(stage_id.as_str(), who)).into_iter().flatten().cloned());
                }
                let card = field(&row, "card_number");
                // Kept without what only one read's detail needs (`detail`).
                KeptRow { row: Arc::new(crate::without(row, detail)), groups, card }
            }
        };
        shared.push(held.row.clone());
        if !id.is_empty() {
            made.push((id.clone(), held));
        }
    }
    drop(ranked_in);
    kept.rows.extend(made);
    kept.plain = plain;
    // For a list the classes already hold only their missed legs, which the next list reads.
    if legs {
        without_legs(&mut kept);
    }
    Ok((shared, kept))
}

/// **A class's results are kept without their legs.** Every runner's walk of their course,
/// control by control, for every day of the race, is most of what the results weigh — a
/// hundred megabytes on a three-day race of three thousand — and is read only when a row of
/// that class is made. So it is dropped from what is kept, and a class whose rows are being
/// made is worked out again with it ([`with_legs_for`]).
fn without_legs(kept: &mut Kept) {
    for by_class in kept.rounds.values_mut() {
        for results in by_class.values_mut() {
            if results.iter().any(|result| result.get("splits").is_some()) {
                *results = Arc::new(results.iter().map(|result| crate::without(result.clone(), &["splits"])).collect());
            }
        }
    }
}

/// `dirty` with the classes added that `rows` — reads about to be annotated, as the host
/// makes them — will read results of: the classes of whoever each is said to be or holds its
/// card, and any class one of them is ranked in.
fn with_legs_for(request: &Request<'_>, earlier: Option<&Kept>, rows: &[Value], dirty: Dirty) -> Dirty {
    let Dirty::Groups(mut groups) = dirty else { return Dirty::All };
    let Some(earlier) = earlier else { return Dirty::Groups(groups) };
    if rows.is_empty() {
        return Dirty::Groups(groups);
    }
    let mut cards: HashSet<String> = HashSet::new();
    let mut runners: HashSet<String> = HashSet::new();
    for row in rows {
        match crate::helpers::whose(row) {
            crate::helpers::Whose::Stated(id) => {
                runners.insert(id.to_owned());
            }
            crate::helpers::Whose::ByCard => {
                cards.insert(field(row, "card_number"));
            }
            crate::helpers::Whose::Nobody => {}
        }
    }
    cards.remove("");
    for entry in request.data.get("competitors") {
        let id = field(entry, "id");
        if runners.contains(&id) || cards.contains(&field(entry, "si_card")) {
            groups.extend(moved_by(entry, request));
            runners.insert(id);
        }
    }
    // Ranked elsewhere than their own class: a result given by hand says where.
    for by_class in earlier.rounds.values() {
        for (class, results) in by_class {
            let group = class_group(class);
            if !groups.contains(&group) && results.iter().any(|result| runners.contains(&field(result, "competitor_id"))) {
                groups.insert(group);
            }
        }
    }
    Dirty::Groups(groups)
}

/// A few reads' rows with everything on them, from the classes' results as `kept` holds them
/// — the request being the one `kept` was made from, so no class is worked out again. Each
/// row says its round already, which is what a row alone could not settle: a read with no
/// round stamped is placed by its runner's other reads, and those are not here.
pub fn annotate_in_full(request: &Request<'_>, rows: &mut [Value], kept: Option<&Memo>) -> Result<()> {
    let earlier = kept.and_then(|memo| memo.downcast_ref::<Kept>()).map(|kept| (request, kept));
    // Their classes again with the legs, which is what "in full" is; every other class as kept.
    let dirty = with_legs_for(request, earlier.map(|(_, kept)| kept), rows, Dirty::Groups(Default::default()));
    annotate_rows(request, rows, earlier, &dirty, &Default::default(), true).map(|_| ())
}

/// The reads that changed between two requests, by id, and every card a changed read or a
/// changed entry carries or carried. `None` where a list cannot be compared by id.
fn touched(was: &Request<'_>, now: &Request<'_>) -> Option<(HashSet<String>, HashSet<String>)> {
    let mut reads: HashSet<String> = HashSet::new();
    let mut cards: HashSet<String> = HashSet::new();
    let same_reads = std::ptr::eq(was.readouts.as_ptr(), now.readouts.as_ptr()) && was.readouts.len() == now.readouts.len();
    if !same_reads {
        let mut before: HashMap<String, &Value> = HashMap::with_capacity(was.readouts.len());
        for read in was.readouts {
            let id = field(read, "id");
            if id.is_empty() {
                return None;
            }
            before.insert(id, read);
        }
        for read in now.readouts {
            let id = field(read, "id");
            if id.is_empty() {
                return None;
            }
            match before.remove(&id) {
                Some(old) if old == read => {}
                old => {
                    cards.insert(field(read, "card_number"));
                    cards.extend(old.map(|old| field(old, "card_number")));
                    reads.insert(id);
                }
            }
        }
        for (id, old) in before {
            cards.insert(field(old, "card_number"));
            reads.insert(id);
        }
    }
    let same_entries = match (was.data.shared("competitors"), now.data.shared("competitors")) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if !same_entries {
        let before: HashMap<String, &Value> = was.data.get("competitors").iter().map(|c| (field(c, "id"), c)).collect();
        let mut seen: HashSet<String> = HashSet::new();
        for entry in now.data.get("competitors") {
            let id = field(entry, "id");
            match before.get(&id) {
                Some(old) if *old == entry => {}
                old => {
                    cards.insert(field(entry, "si_card"));
                    cards.extend(old.map(|old| field(old, "si_card")));
                }
            }
            seen.insert(id);
        }
        for (id, old) in &before {
            if !seen.contains(id) {
                cards.insert(field(old, "si_card"));
            }
        }
    }
    cards.remove("");
    Some((reads, cards))
}

/// One round's results by class: the classes of `before` that did not move, and the ones
/// that did worked out again. `None` for a round that is no longer there.
fn round_by_class(
    request: &Request<'_>,
    stage_id: &str,
    earlier: Option<(&Request<'_>, &Kept)>,
    dirty: &Dirty,
    legs: bool,
) -> Option<BTreeMap<String, Arc<Vec<Value>>>> {
    let stage = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id)?;
    let before = earlier.and_then(|(_, k)| k.rounds.get(stage_id));
    let fresh = |wanted: &dyn Fn(&str) -> bool| {
        super::stage::stage_rows_by_class(request, stage, wanted)
            .into_iter()
            .map(move |(class, rows)| (class, Arc::new(if legs { rows } else { rows.into_iter().map(missed_legs_only).collect() })))
    };
    Some(match (before, dirty) {
        (Some(before), Dirty::Groups(_)) => before
            .iter()
            .filter(|(class, _)| !dirty.touches(&class_group(class)))
            .map(|(class, rows)| (class.clone(), rows.clone()))
            .chain(fresh(&|class| dirty.touches(&class_group(class))))
            .collect(),
        _ => fresh(&|_| true).collect(),
    })
}

/// The rounds' results a memo of the read log holds, for a board to be made from
/// ([`super::stage::knowing`]) — `None` where they are not the competition's own.
pub fn known_rounds(memo: &Memo) -> Option<super::stage::Known> {
    let kept = memo.downcast_ref::<Kept>().filter(|kept| kept.plain)?;
    Some(Arc::new(kept.rounds.iter().map(|(stage, classes)| (stage.clone(), classes.values().cloned().collect())).collect()))
}

/// A result with, of its legs, only the ones missed — all a list of the reads says of them
/// (`readouts::annotate`, `missing`).
fn missed_legs_only(mut result: Value) -> Value {
    if let Some(Value::Array(legs)) = result.get_mut("splits") {
        legs.retain(|leg| leg.get("missed") == Some(&Value::Bool(true)));
        legs.shrink_to_fit();
    }
    result
}

/// The work itself, on the rows it is given — all of them, or the ones not kept. `also` are
/// rounds whose rows were all kept: their results are still brought up to date, so what is
/// kept for next time has no round in it older than this request.
fn annotate_rows(
    request: &Request<'_>,
    rows: &mut [Value],
    earlier: Option<(&Request<'_>, &Kept)>,
    dirty: &Dirty,
    also: &std::collections::BTreeSet<String>,
    legs: bool,
) -> Result<Kept> {
    let dirty = dirty.clone();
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
        // A read filed under a stage that has since been deleted is nobody's result, which
        // is what the screen will say.
        let Some(by_class) = round_by_class(request, stage_id, earlier, &dirty, legs) else { return Ok(Vec::new()) };
        let parts = by_class.values().cloned().collect();
        kept.rounds.insert(stage_id.to_owned(), by_class);
        Ok(parts)
    })?;
    for stage_id in also {
        if !kept.rounds.contains_key(stage_id)
            && let Some(by_class) = round_by_class(request, stage_id, earlier, &dirty, legs)
        {
            kept.rounds.insert(stage_id.clone(), by_class);
        }
    }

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
        let Some(start) = Some(crate::helpers::punches(&run))
            .and_then(|p| crate::helpers::punch_time(&p, "START").or_else(|| p.first().and_then(|x| x.get("timestamp")).and_then(crate::helpers::integer)))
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

    // **A mispunch that is a clean run of another class's course** — day two run in F21B by
    // somebody entered in F21A, who told nobody. On their own course it is every control
    // wrong and nothing says why. Said on the row (`likely_class`, `likely_class_name`),
    // never acted on: counting the round in that class is the desk's to do, with its map and
    // its minute (`docs/ROUNDS_ENTERED.md`, *Another class for a round*).
    {
        let courses = request.data.get("courses");
        let classes = request.data.get("categories");
        let entries = request.data.get("competitors");
        for row in rows.iter_mut() {
            let (who, stage_id) = (field(row, "competitor_id"), field(row, "stage_id"));
            if field(row, "result") != "MP" || who.is_empty() || stage_id.is_empty() {
                continue;
            }
            let Some(entry) = entries.iter().find(|c| field(c, "id") == who) else { continue };
            let own = super::stage::course_doc(courses, &stage_id, &super::splits::class_in(entry, &stage_id));
            let run = readouts::as_run(row);
            let Some(course) = guess_course(courses, &run) else { continue };
            if own.is_some_and(|own| field(own, "id") == field(course, "id")) || !fully_run(course, &run) {
                continue;
            }
            // The classes on that course somebody can be entered in; the first is offered.
            let on: Vec<&Value> = course
                .get("category_ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|id| classes.iter().find(|c| field(c, "id") == crate::helpers::text(id)))
                .filter(|c| !super::splits::is_split(c))
                .collect();
            let Some(first) = on.first() else { continue };
            let names: Vec<String> = on.iter().map(|c| field(c, "name")).collect();
            let id = field(first, "id");
            if let Some(object) = row.as_object_mut() {
                object.insert("likely_class".to_owned(), json!(id));
                object.insert("likely_class_name".to_owned(), json!(names.join(", ")));
            }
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
    let card: Vec<String> = Some(crate::helpers::punches(row))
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

/// Whether a card holds every control of `course`, in order.
fn fully_run(course: &Value, row: &Value) -> bool {
    let controls: Vec<String> = course
        .get("controls")
        .and_then(Value::as_array)
        .map(|list| list.iter().map(crate::helpers::text).collect())
        .unwrap_or_default();
    let card: Vec<String> = Some(crate::helpers::punches(row))
        .map(|punches| punches.iter().map(|p| field(p, "control")).collect())
        .unwrap_or_default();
    !controls.is_empty() && in_order(&controls, &card) == controls.len()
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

        // **The start's ticks.** One that says somebody went moves nothing a result reads, and
        // the answer worked out before it is the answer after it; "did not start" and a start
        // time given at the start are read, and move their runner's class.
        let unmoved = |was: &crate::Collections, now: &crate::Collections, reads: &[Value]| {
            use crate::Format;
            let before = Request { event: &event, config: &config, input: &input, data: was, readouts: reads };
            let after = Request { event: &event, config: &config, input: &input, data: now, readouts: reads };
            crate::multiday::MULTIDAY.results_unmoved(&before, &after)
        };
        let tick = |status: &str, extra: Value| {
            let mut check = json!({ "id": "s-p8", "stage_id": "s", "competitor_id": "p8", "status": status, "at": "2026-08-15T09:00:00Z", "by_card": "108" });
            for (k, v) in extra.as_object().into_iter().flatten() {
                check[k] = v.clone();
            }
            check
        };
        let before_ticks = data.clone();
        let rows_before = whole(&data, &reads);
        data.insert("start_checks", vec![tick("started", json!({}))]);
        assert!(unmoved(&before_ticks, &data, &reads), "ticked off as started: nothing a result reads");
        assert_eq!(whole(&data, &reads), rows_before, "and indeed the same answer");
        step(&data, &reads, "a runner ticked off at the start", false);
        let started = data.clone();
        data.insert("start_checks", vec![tick("started", json!({ "comment": "new shoes", "at": "2026-08-15T09:01:00Z" }))]);
        assert!(unmoved(&started, &data, &reads), "a note on the tick");
        data.insert("start_checks", vec![tick("dns", json!({}))]);
        assert!(!unmoved(&started, &data, &reads), "did not start is a result");
        step(&data, &reads, "marked as not started", false);
        let absent = data.clone();
        data.insert("start_checks", vec![tick("late", json!({ "start_minute": 42 }))]);
        assert!(!unmoved(&absent, &data, &reads), "a late start with a new minute");
        step(&data, &reads, "a late start at a new minute", false);
        let late = data.clone();
        data.insert("start_checks", vec![]);
        assert!(!unmoved(&late, &data, &reads), "the new minute taken back");
        step(&data, &reads, "the start's record removed", false);
        // A read of nobody's changes the list of reads, whatever it does to the classes: the
        // host asks only where the reads are the same, and the format is not asked to tell.

        let mut courses = data.get("courses").to_vec();
        courses[0]["controls"] = json!(["31"]);
        data.insert("courses", courses);
        step(&data, &reads, "a course changed", true);
    }
    /// **A long random morning, kept and worked out whole, is the same morning.** Four hundred
    /// changes of every kind the finish and the start make — cards read, read again, taken
    /// back, given to somebody or to nobody; entries moved between classes, their cards
    /// swapped, lent and changed; ticks, absences and late starts; results by hand — and after
    /// each one the rows kept from before plus the rows worked out are exactly the rows worked
    /// out from nothing. And most of the time most rows really were kept, or this proves little.
    #[test]
    fn a_long_random_morning_reused_is_the_morning_worked_out_whole() {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let config = serde_json::Map::new();
        let input = Value::Null;
        let classes = ["c1", "c2", "c3", "c4"];
        let mut data = crate::Collections::new();
        data.insert("stages", vec![json!({ "id": "s", "name": "Day", "day": 1, "zero_time": "10:00" })]);
        data.insert("categories", classes.iter().map(|c| json!({ "id": c, "name": c })).collect());
        data.insert(
            "courses",
            classes.iter().map(|c| json!({ "id": format!("k{c}"), "stage_id": "s", "controls": ["31", "32"], "category_ids": [c] })).collect(),
        );
        data.insert(
            "competitors",
            (0..40).map(|n| json!({ "id": format!("p{n:02}"), "name": format!("P{n}"), "category_id": classes[n % 4], "si_card": format!("{}", 100 + n) })).collect(),
        );
        for name in ["start_list", "start_checks", "stage_results", "teams"] {
            data.insert(name, vec![]);
        }
        for morning in 0..3u64 {
        let mut data = data.clone();
        let mut seed: u64 = 0x5EED_2026 + morning * 7919;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % below.max(1)
        };
        let mut reads: Vec<Value> = Vec::new();
        let mut next_read = 0usize;

        let annotate = |data: &crate::Collections, reads: &[Value], previous: Option<(&Request<'_>, &Memo)>| {
            let request = Request { event: &event, config: &config, input: &input, data, readouts: reads };
            let mut rows = reads.to_vec();
            let kept = annotate_reusing(&request, &mut rows, previous).unwrap();
            (rows, Arc::new(kept) as Memo)
        };
        let (_, mut memo) = annotate(&data, &reads, None);
        // The same morning as a server lists it: rows without their detail, classes holding
        // only their missed legs, reads packed — reused step after step alongside.
        const LIST: [&str; 3] = ["punches", "splits", crate::helpers::PACKED];
        let listing = |data: &crate::Collections, reads: &[Value], previous: Option<(&Request<'_>, &Memo)>| {
            let packed: Vec<Value> = reads.iter().cloned().map(crate::helpers::pack).collect();
            let request = Request { event: &event, config: &config, input: &input, data, readouts: &packed };
            let ids: Vec<String> = reads.iter().map(|read| field(read, "id")).collect();
            let (rows, kept) = annotate_shared(&request, &ids, &|at| packed[at].clone(), previous, &LIST).unwrap();
            (rows, Arc::new(kept) as Memo, packed)
        };
        let (_, mut list_memo, mut was_packed) = listing(&data, &reads, None);
        let (mut was_data, mut was_reads) = (data.clone(), reads.clone());
        let (mut kept_rows, mut all_rows) = (0usize, 0usize);

        for step in 0..400 {
            let what = random(14);
            let mut entries = data.get("competitors").to_vec();
            let who = random(entries.len());
            match what {
                // A card read: somebody's, with a time, sometimes a control short.
                0..=4 => {
                    let card = if random(12) == 0 { "999".to_owned() } else { field(&entries[who], "si_card") };
                    let mut punches = vec![json!({ "control": "START", "timestamp": 36000 })];
                    punches.push(json!({ "control": "31", "timestamp": 36100 }));
                    if random(6) != 0 {
                        punches.push(json!({ "control": "32", "timestamp": 36200 }));
                    }
                    punches.push(json!({ "control": "FINISH", "timestamp": 36300 + random(900) as i64 }));
                    reads.push(json!({ "id": format!("r{next_read:04}"), "card_number": card, "stage_id": "s", "punches": punches }));
                    next_read += 1;
                }
                5 if !reads.is_empty() => {
                    reads.remove(random(reads.len()));
                }
                // Whose a read is, said by the desk: somebody, nobody, or the card again.
                6 if !reads.is_empty() => {
                    let at = random(reads.len());
                    match random(3) {
                        0 => reads[at][crate::helpers::ASSIGNED_TO] = json!(field(&entries[who], "id")),
                        1 => reads[at][crate::helpers::ASSIGNED_TO] = json!(crate::helpers::NOBODY),
                        _ => {
                            reads[at].as_object_mut().unwrap().remove(crate::helpers::ASSIGNED_TO);
                        }
                    }
                }
                7 if !reads.is_empty() => {
                    let at = random(reads.len());
                    reads[at]["in_results"] = json!(random(2) == 0);
                }
                8 => entries[who]["category_id"] = json!(classes[random(4)]),
                // A card changed: a new one, somebody else's, or none.
                9 => {
                    let other = random(entries.len());
                    entries[who]["si_card"] = match random(3) {
                        0 => json!(format!("{}", 500 + step)),
                        1 => json!(field(&entries[other], "si_card")),
                        _ => json!(""),
                    };
                }
                10 => entries[who]["name"] = json!(format!("P{who} renamed {step}")),
                // The start.
                11 | 12 => {
                    let id = format!("s-{}", field(&entries[who], "id"));
                    let mut checks: Vec<Value> = data.get("start_checks").iter().filter(|c| field(c, "id") != id).cloned().collect();
                    match random(5) {
                        0 => {}
                        1 => checks.push(json!({ "id": id, "stage_id": "s", "competitor_id": field(&entries[who], "id"), "status": "dns" })),
                        2 => checks.push(json!({ "id": id, "stage_id": "s", "competitor_id": field(&entries[who], "id"), "status": "late", "start_minute": random(60) })),
                        _ => checks.push(json!({ "id": id, "stage_id": "s", "competitor_id": field(&entries[who], "id"), "status": "started", "at": format!("t{step}") })),
                    }
                    data.insert("start_checks", checks);
                }
                // A result by hand.
                _ => {
                    let id = format!("o-{}", field(&entries[who], "id"));
                    let mut results: Vec<Value> = data.get("stage_results").iter().filter(|c| field(c, "id") != id).cloned().collect();
                    if random(3) != 0 {
                        results.push(json!({ "id": id, "stage_id": "s", "competitor_id": field(&entries[who], "id"), "category_id": field(&entries[who], "category_id"), "status": "OK", "elapsed_seconds": 300 + random(900) }));
                    }
                    data.insert("stage_results", results);
                }
            }
            if entries.as_slice() != data.get("competitors") {
                data.insert("competitors", entries);
            }

            let before = Request { event: &event, config: &config, input: &input, data: &was_data, readouts: &was_reads };
            let (rows, kept) = annotate(&data, &reads, Some((&before, &memo)));
            let (whole, _) = annotate(&data, &reads, None);
            let before_packed = Request { event: &event, config: &config, input: &input, data: &was_data, readouts: &was_packed };
            let (listed, list_kept, now_packed) = listing(&data, &reads, Some((&before_packed, &list_memo)));
            for (got, want) in listed.iter().zip(&whole) {
                assert_eq!(**got, crate::without(want.clone(), &LIST), "morning {morning}, step {step}: a row as a server lists it");
            }
            // **A board made from what the read log kept is the board worked out**: the
            // standings and the day's results, from the server's memo and from a browser's.
            for board in ["overall", "stage_results"] {
                let asked = json!({ "stage": board });
                let request = Request { event: &event, config: &config, input: &asked, data: &data, readouts: &now_packed };
                let worked = crate::multiday::public::public_view(&request).unwrap();
                for (whose, memo) in [("a server's", &list_kept), ("a browser's", &kept)] {
                    let known = known_rounds(memo);
                    assert!(known.is_some(), "an individual race's rounds are its results");
                    let made = crate::multiday::stage::knowing(known, || crate::multiday::public::public_view(&request)).unwrap();
                    assert_eq!(made, worked, "morning {morning}, step {step}: {board} from {whose} memo");
                }
            }
            list_memo = list_kept;
            was_packed = now_packed;
            if rows != whole {
                // Which row, and what of it: the whole lists are megabytes of nothing to read.
                for (got, want) in rows.iter().zip(&whole).filter(|(got, want)| got != want) {
                    let differs: Vec<String> = want
                        .as_object()
                        .unwrap()
                        .iter()
                        .filter(|(key, value)| got.get(key.as_str()) != Some(*value))
                        .map(|(key, value)| format!("{key}: kept {} but is {value}", got.get(key.as_str()).unwrap_or(&Value::Null)))
                        .collect();
                    eprintln!("read {} of card {}: {differs:?}", field(got, "id"), field(got, "card_number"));
                }
            }
            assert!(rows == whole, "morning {morning}, step {step}, a change of kind {what}");
            let (held_before, held_now) = (memo.downcast_ref::<Kept>().unwrap(), kept.downcast_ref::<Kept>().unwrap());
            kept_rows += held_now.rows.iter().filter(|(id, row)| held_before.rows.get(*id).is_some_and(|was| Arc::ptr_eq(&was.row, &row.row))).count();
            all_rows += held_now.rows.len();
            memo = kept;
            was_data = data.clone();
            was_reads = reads.clone();
        }
        // **A read opened is the read in full**: kept as a list shows it, without its punches
        // and legs, and made again with them from what was kept — the same row as working
        // everything out gives, for every read of the morning.
        let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &reads };
        let ids: Vec<String> = reads.iter().map(|read| field(read, "id")).collect();
        // **Packed or not, the same race**: a server hands the reads with their punches
        // packed (`helpers::PACKED`), a browser as they are.
        let packed: Vec<Value> = reads.iter().cloned().map(crate::helpers::pack).collect();
        assert!(packed.iter().all(|read| read.get("punches").is_none()), "packed");
        let as_packed = Request { event: &event, config: &config, input: &input, data: &data, readouts: &packed };
        for stage in data.get("stages") {
            assert_eq!(
                crate::multiday::stage::stage_rows_by_class(&request, stage, &|_: &str| true),
                crate::multiday::stage::stage_rows_by_class(&as_packed, stage, &|_: &str| true),
                "morning {morning}: a round's results from packed reads"
            );
        }
        let (from_packed, _) = annotate_shared(&as_packed, &ids, &|at| reads[at].clone(), None, &[]).unwrap();
        let (from_plain, _) = annotate_shared(&request, &ids, &|at| reads[at].clone(), None, &[]).unwrap();
        assert_eq!(from_packed, from_plain, "morning {morning}: the read log from packed reads");
        let (listed, kept) = annotate_shared(&request, &ids, &|at| reads[at].clone(), None, &["punches", "splits"]).unwrap();
        let kept: Memo = Arc::new(kept);
        let (whole, _) = annotate(&data, &reads, None);
        for chunk in (0..reads.len()).collect::<Vec<_>>().chunks(7) {
            let mut opened: Vec<Value> = chunk
                .iter()
                .map(|&at| {
                    let mut row = reads[at].clone();
                    row["stage_id"] = listed[at]["stage_id"].clone();
                    row
                })
                .collect();
            annotate_in_full(&request, &mut opened, Some(&kept)).unwrap();
            for (row, &at) in opened.iter().zip(chunk) {
                assert!(listed[at].get("punches").is_none() && listed[at].get("splits").is_none(), "kept without its detail");
                assert_eq!(*listed[at], crate::without(whole[at].clone(), &["punches", "splits"]), "morning {morning}, read {} listed", ids[at]);
                assert_eq!(row, &whole[at], "morning {morning}, read {} opened", ids[at]);
            }
        }
        assert!(reads.len() > 60, "the morning had its cards: {}", reads.len());
        assert!(kept_rows * 2 > all_rows, "more rows kept than made: {kept_rows} of {all_rows}");        }
    }

}
