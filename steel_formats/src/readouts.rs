//! What a card read means, on the screen it lands on — for any format.
//!
//! The finish tent's screen is a list of cards as they arrive, and a card number alone answers
//! almost nothing. The questions asked over somebody's shoulder are *whose was that*, *what
//! class*, *what did they get* — and the one that matters most at the moment it happens, *did
//! that card belong to anybody at all*.
//!
//! An unclaimed card is why the screen shows every read rather than only the ones that matched.
//! Somebody has run with a stick no entry holds: a hire card handed out and never recorded, a
//! borrowed one, a number typed wrong at registration. The runner is standing there; ten minutes
//! later they are not, and the punches are the only evidence of a run that now belongs to nobody.
//! So the row says so, in a column that can be filtered on.
//!
//! **Here rather than in a format.** Written for the mikrosprint, where the above was learned,
//! and every other format wanted the same thing — an entry, a class, a verdict against a card.
//! What differs between formats is only *how the verdict is worked out*, which is the part they
//! each keep: a format supplies [`Reads`] — where its entries live, and a function returning the
//! results for a stage — and the card-to-entry join, the states and the column priorities are
//! decided once, here.
//!
//! **The verdict comes from the format, not from the card.** Reading the card against the course
//! here would be shorter and would be a second implementation of the race, free to disagree with
//! the results table about the same run. Instead each read is matched to the answer the results
//! computation produced, so the place shown here *is* the place on the results table.
//!
//! **A card read twice.** One stage yields one result per competitor, and when a card was read
//! into it twice that result comes from the later read. Both reads still appear — both happened,
//! and the desk is entitled to see that — with the earlier marked superseded rather than shown
//! with a result it did not produce.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use anyhow::Result;
use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{Whose, field, index_by_id, text, whose};
use crate::spec::{ColumnKind, ColumnSpec};

/// No entry holds the number on this card.
pub const UNCLAIMED: &str = "UNCLAIMED";
/// Nobody has said whose run this is, and the card cannot: the event does not tie cards to
/// runners ([`crate::helpers::cards_tied`]).
pub const UNCHOSEN: &str = "UNCHOSEN";
/// A run that was fine, but another run of the same person in this round is better and carries
/// the result — shown with its own time and no place.
///
/// Only where the round says a card may hold several runs of it — a final somebody ran
/// again, a rerun after a protest, a second go at a club event. Everywhere else a second read
/// is [`UNDECIDED`], because there was no second run for it to be. A run that was **not** fine
/// is shown with its own status instead (a mispunch), since "OK" would not be true of it.
pub const SUPERSEDED: &str = "SUPERSEDED";
/// Another read of a card that already has a run in this round, and nobody has said which.
///
/// The ordinary competition's answer, and the reason it is not [`SUPERSEDED`]: a race run
/// once has no second run to correct the first with, so a differing second read is a partial
/// read, a borrowed stick or the wrong round stamped — and the result already on the wall
/// must not change while somebody works out which. It counts for nothing until a person
/// says `use it` or `ignore it`.
pub const UNDECIDED: &str = "UNDECIDED";
/// Somebody looked at this read and said it is not the run.
pub const IGNORED: &str = "IGNORED";
/// Read outside any stage that produces a result — the finish had none selected.
pub const NO_ROUND: &str = "NO_ROUND";
/// The card's holder is not entered for the round it was read into ([`Reads::enters`]):
/// somebody in for day one alone who ran on day two after all, which the desk settles by
/// entering them for it — or a card that is somebody else's today.
pub const NOT_ENTERED: &str = "NOT_ENTERED";
/// Somebody looked at this read and detached it from everybody.
pub const UNASSIGNED: &str = "UNASSIGNED";

/// Where a format keeps the things a card can belong to, and which stages produce results.
pub struct Reads<'a> {
    /// The collection of people (or teams) a card number can be matched against.
    pub entries: &'a str,
    /// The field on one of those holding the card number registration recorded.
    pub card_field: &'a str,
    /// The field holding the name to show.
    pub name_field: &'a str,
    /// The collection of classes, for the class column.
    pub categories: &'a str,
    /// The stages a read can be filed under and be given a result.
    ///
    /// **Empty means the format has one result per competitor for the whole event**, and
    /// the stage a read carries is then not part of the question — every read is looked up
    /// in the same table. That is most formats; the ones that name stages here are the ones
    /// where a competitor legitimately has several runs (rounds, days), and where a read
    /// filed under the wrong one would otherwise be given somebody's other result.
    pub stages: &'a [&'a str],
    /// Whether a read with **no stage** takes one from its position among that
    /// competitor's runs: the first run is [`stages`](Reads::stages)`[0]`, the second is
    /// `[1]`, and so on.
    ///
    /// For the formats whose rounds overlap, where nothing stamps a stage because there is
    /// no round the finish is *on* — see `Format::routes_readouts_by_run_order`. Without
    /// this every read would arrive here unstaged and the screen would say "Not in a round"
    /// for the whole day, with no result beside any of them.
    ///
    /// Ordered by the card's own **start punch**, and grouped by *competitor* rather than
    /// by card — the same grouping the results use, because a desk that has said whose a
    /// read is has said it for both screens. A read past the last stage keeps no stage and
    /// shows as out of any round, which is the honest answer and the visible symptom of a
    /// card that produced more runs than the format has.
    ///
    /// A read that already carries a stage keeps it, and still occupies its place in the
    /// order, so an event that stamped its qualifications this morning and stopped this
    /// afternoon reads correctly either side of the change.
    pub stage_by_run_order: bool,
    /// The entry's field saying its card is the event's, hired for the day, and the one saying
    /// it has come back — `None` for a format that hires none out.
    ///
    /// Carried onto the read's row as `hired_card` and `hired_card_returned`, so the finish can
    /// stop the person reading it: a hired card leaves with the runner unless somebody at the
    /// desk takes it, and the desk is the last place anybody will.
    pub hire: Option<HireFields<'a>>,
    /// Whether an entry runs in a round, where a format lets somebody run some rounds and
    /// not others — `None` where every entry runs every round.
    ///
    /// Two things hang on it. A card lent across rounds (one stick, one child each day) is
    /// several entries holding one number, and a read goes to whichever of them runs the round
    /// it was read in. And a read whose holder does not run that round says so
    /// ([`NOT_ENTERED`]) rather than "not in a round", which is a different job for the desk.
    pub enters: Option<fn(&Value, &str) -> bool>,
}

/// See [`Reads::hire`].
#[derive(Clone, Copy)]
pub struct HireFields<'a> {
    pub hired: &'a str,
    pub returned: &'a str,
}

/// When a card's run started, for ordering one competitor's runs.
///
/// The card's own START punch, falling back to its first punch. That is what makes the
/// order safe: a laptop syncing late or two stations answering out of turn cannot change
/// which run began first, because it is recorded on the card rather than observed here.
fn run_started(row: &Value) -> i64 {
    crate::helpers::started_of(row).unwrap_or(0)
}

/// Gives each unstaged read the stage its position among that competitor's runs implies.
///
/// See [`Reads::stage_by_run_order`]. Writes `stage_id` onto the rows, so everything after
/// this — the results lookup, the stage column, the grouping — works exactly as it does for
/// a format whose desk stamped them.
fn stage_by_run_order<'v>(rows: &mut [Value], reads: &Reads<'_>, owner_of: impl Fn(&Value) -> Option<&'v Value>) {
    // Whose runs these are. A read nobody can be found for is left alone: it has no runs to
    // be the first or second of, and it is already shown as unclaimed.
    let mut runs: HashMap<String, (&'v Value, Vec<usize>)> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(owner) = owner_of(row) {
            runs.entry(field(owner, "id")).or_insert((owner, Vec::new())).1.push(index);
        }
    }

    for (owner, indices) in runs.values_mut() {
        // **Along the rounds this runner runs** ([`Reads::enters`]): somebody in for day two
        // alone has one run, and it is day two's — counted along every round it was day one's.
        let theirs: Vec<&str> = reads
            .stages
            .iter()
            .copied()
            .filter(|stage| reads.enters.is_none_or(|enters| enters(owner, stage)))
            .collect();
        indices.sort_by_key(|&index| run_started(&rows[index]));
        for (position, &index) in indices.iter().enumerate() {
            if !field(&rows[index], "stage_id").is_empty() {
                continue;
            }
            let Some(stage) = theirs.get(position) else { continue };
            rows[index]["stage_id"] = json!(stage);
        }
    }
}

/// The run as a round reads it: the card's `punches`, with a start or finish given by hand
/// (`added_punches`) in place of the card's own — a start first, a finish last — and a control
/// given by hand (one the station's memory shows and the card missed) beside the card's, in
/// time order. The card's
/// punches are kept as the card said them; this is the one place the two are combined, for
/// the server and the browser alike.
pub fn as_run(read: &Value) -> Value {
    let added = read.get("added_punches").and_then(Value::as_array).filter(|a| !a.is_empty());
    let Some(added) = added else { return read.clone() };
    let mut punches: Vec<Value> = crate::helpers::punches(read).into_owned();
    for hand in added {
        let control = field(hand, "control");
        match control.as_str() {
            // A start or finish given by hand stands in place of the card's own.
            "START" => {
                punches.retain(|p| field(p, "control") != control);
                punches.insert(0, hand.clone());
            }
            "FINISH" => {
                punches.retain(|p| field(p, "control") != control);
                punches.push(hand.clone());
            }
            // A control is one the card missed: added beside the card's punches in time order,
            // never replacing one — a course can visit the same control twice.
            _ => {
                let at = hand.get("timestamp").and_then(Value::as_f64).unwrap_or(0.0);
                let position = punches
                    .iter()
                    .position(|p| {
                        let other = field(p, "control");
                        other == "FINISH"
                            || (other != "START"
                                && other != "CLEAR"
                                && other != "CHECK"
                                && p.get("timestamp").and_then(Value::as_f64).unwrap_or(0.0) > at)
                    })
                    .unwrap_or(punches.len());
                punches.insert(position, hand.clone());
            }
        }
    }
    let mut run = read.clone();
    if let Some(fields) = run.as_object_mut() {
        fields.remove(crate::helpers::PACKED);
    }
    run["punches"] = Value::Array(punches);
    run
}

/// The columns a card read gets, whatever the format.
///
/// Ahead of the host's (card 2, stage 3, start/finish 4): who it was and how it went are
/// what a finish reads, so they are what a narrow table keeps.
pub static COLUMNS: LazyLock<Vec<ColumnSpec>> = LazyLock::new(|| {
    vec![
        ColumnSpec::new("competitor", "Runner").sortable().searchable().priority(0),
        ColumnSpec::new("category", "Class").sortable().filterable().groupable().priority(1),
        ColumnSpec::new("result", "Result")
            // The same words the results screens use for the same states, because they are
            // the same states — a read that reads "Mispunch" here and something else two
            // screens along is two names for one fact. Short, too: this is a cell in a
            // narrow column, and a label that truncates is a label nobody reads.
            .options(&[
                ("OK", "OK"),
                ("MP", "Mispunch"),
                ("OT", "Over the time limit"),
                ("DNF", "Retired"),
                ("DSQ", "Disqualified"),
                ("DNS", "Did not start"),
                ("OOC", "Not competing"),
                ("RUNNING", "Running"),
                (UNCLAIMED, "No entry holds this card"),
                (UNCHOSEN, "Whose run — not said yet"),
                (SUPERSEDED, "OK, but there is a better result"),
                (UNDECIDED, "Another read — decide which"),
                (IGNORED, "Ignored"),
                (NO_ROUND, "Not in a round"),
                (NOT_ENTERED, "Not entered in this round"),
                (UNASSIGNED, "Unassigned"),
            ])
            .sortable()
            .filterable()
            .groupable()
            .priority(0),
        ColumnSpec::new("result_seconds", "Time").kind(ColumnKind::Duration).sortable().priority(1),
        ColumnSpec::new("penalties", "Penalties").kind(ColumnKind::Number).sortable().priority(5),
        ColumnSpec::new("place", "Place").kind(ColumnKind::Number).sortable().priority(2),
    ]
});

/// Fills them in.
///
/// `results_for` is called once per stage the reads actually mention — so a screen showing
/// only the qualification does not compute the final — and never more than once for the
/// same stage, however many reads it has to explain. Formats with no stages
/// ([`Reads::stages`] empty) are asked once, with an empty stage.
pub fn annotate(
    request: &Request<'_>,
    rows: &mut [Value],
    reads: &Reads<'_>,
    mut results_for: impl FnMut(&str) -> Result<Vec<Arc<Vec<Value>>>>,
) -> Result<()> {
    // Which entry holds each card. The whole join, built once: a card number is what the
    // station reports and an entry's card field is what registration recorded, and matching
    // each read against each entry is the shape that has to be avoided here as much as
    // anywhere else.
    let people = request.data.get(reads.entries);
    let entries = index_by_id(people);
    // Every entry holding each number, in the store's order: one where cards are personal,
    // several where a stick is lent from one round to the next.
    let mut holders: HashMap<String, Vec<&Value>> = HashMap::new();
    for person in people.iter() {
        let card = field(person, reads.card_field);
        if !card.is_empty() {
            holders.entry(card).or_default().push(person);
        }
    }
    // **Whose card it is in a round**: the first holder who runs that round, else the first
    // holder — so two entries sharing a number stay deterministic rather than depending on
    // the order the store handed them over, and a lent card finds that day's runner.
    // Where the round's cards are not tied to runners, the number answers nothing.
    let mut tied_by: HashMap<String, bool> = reads
        .stages
        .iter()
        .map(|stage| ((*stage).to_owned(), crate::helpers::cards_tied_in(request, stage)))
        .collect();
    tied_by.insert(String::new(), crate::helpers::cards_tied(request));
    let tied_in = |stage: &str| tied_by.get(stage).copied().unwrap_or_else(|| tied_by[""]);
    let holder_in = |card: &str, stage: &str| -> Option<&Value> {
        if !tied_in(stage) {
            return None;
        }
        let all = holders.get(card)?;
        match reads.enters {
            Some(enters) if !stage.is_empty() => {
                all.iter().find(|p| enters(p, stage)).or_else(|| all.first()).copied()
            }
            _ => all.first().copied(),
        }
    };
    let classes = index_by_id(request.data.get(reads.categories));

    // Formats whose rounds overlap stamp nothing, so the round is the run's position on the
    // card. Done here, before anything looks at `stage_id`, so the results lookup, the stage
    // column and the grouping all see the same answer — and grouped by the same owner rule
    // the results use, since a desk that has said whose a read is has said it for both.
    if reads.stage_by_run_order {
        stage_by_run_order(rows, reads, |row| match whose(row) {
            Whose::Stated(id) => entries.get(id).copied(),
            // A read taken away from everybody is nobody's run and orders nothing.
            Whose::Nobody => None,
            Whose::ByCard => holder_in(&field(row, reads.card_field_on_read()), &field(row, "stage_id")),
        });
    }

    // The stages these reads belong to, and the results of each — held as the format hands
    // them over, in shared parts, and looked up by reference rather than copied.
    let wanted: Vec<String> = if reads.stages.is_empty() {
        vec![String::new()]
    } else {
        reads
            .stages
            .iter()
            .filter(|stage| rows.iter().any(|row| field(row, "stage_id") == **stage))
            .map(|stage| (*stage).to_owned())
            .collect()
    };
    let mut held: Vec<(String, Vec<Arc<Vec<Value>>>)> = Vec::with_capacity(wanted.len());
    for stage in wanted {
        let parts = results_for(&stage)?;
        held.push((stage, parts));
    }
    let mut results: HashMap<&str, HashMap<String, &Value>> = HashMap::new();
    // How many have a place in each class, per stage: "of how many" beside a runner's place,
    // which a printed slip says and a single row cannot know.
    let mut placed: HashMap<&str, HashMap<String, usize>> = HashMap::new();
    for (stage, parts) in &held {
        let counts = placed.entry(stage.as_str()).or_default();
        let by_competitor = results.entry(stage.as_str()).or_default();
        for result in parts.iter().flat_map(|part| part.iter()) {
            if result.get("place").is_some_and(|p| !p.is_null()) {
                *counts.entry(field(result, "category_id")).or_default() += 1;
            }
            let id = result.get("competitor_id").map(text).unwrap_or_default();
            if !id.is_empty() {
                by_competitor.insert(id, result);
            }
        }
    }

    for row in rows.iter_mut() {
        let card = field(row, reads.card_field_on_read());
        // A format with no stages has one table, so the stage a read carries is not part of
        // the lookup — it is where the desk filed it, not which race it was.
        let stage = if reads.stages.is_empty() { String::new() } else { field(row, "stage_id") };

        // Whose run this is, by the one rule the results themselves use — so the name on the
        // finish screen and the name in the results are the same name.
        let entry = match whose(row) {
            Whose::Stated(id) => entries.get(id).copied(),
            Whose::Nobody => {
                // Detached on purpose. Distinct from a card nobody claims: this one had an
                // answer and somebody took it away, and saying "unclaimed" would invite
                // them to do it again.
                merge(row, json!({ "result": UNASSIGNED }));
                continue;
            }
            Whose::ByCard => holder_in(&card, &stage),
        };
        let Some(entry) = entry else {
            // The heart of the screen: a card nobody claims. Named rather than left blank,
            // because blank is what a column that has not loaded looks like.
            merge(row, json!({ "result": if tied_in(&stage) { UNCLAIMED } else { UNCHOSEN } }));
            continue;
        };

        // The class they ran this round in, where it is not their own: a heat, a final.
        let category_id = entry
            .get("round_classes")
            .and_then(|by| by.get(&stage))
            .map(text)
            .filter(|class| !class.is_empty())
            .unwrap_or_else(|| field(entry, "category_id"));
        let mut fields = json!({
            // Carried, not a column: nobody wants an opaque id in a cell. It is what a
            // printed slip builds its "your result" link out of, and the row is the only
            // place that knows which entry this card turned out to belong to.
            "competitor_id": field(entry, "id"),
            "competitor": field(entry, reads.name_field),
            "category": classes.get(&category_id).map(|c| field(c, "name")).unwrap_or_default(),
            // The team they run for, where the competition has teams — printed on the slip
            // under the name. Empty everywhere else.
            "team": request
                .data
                .get("teams")
                .iter()
                .find(|t| !field(entry, "team_id").is_empty() && field(t, "id") == field(entry, "team_id"))
                .map(|t| field(t, "name"))
                .unwrap_or_default(),
        });
        if let Some(hire) = reads.hire {
            let truthy = |key: &str| entry.get(key).and_then(Value::as_bool) == Some(true);
            merge(
                &mut fields,
                json!({
                    "hired_card": truthy(hire.hired),
                    "hired_card_returned": truthy(hire.returned),
                }),
            );
        }

        // A read the finish never stamped. It is nobody's result — the format decides which
        // reads it counts — and saying which entry it was is still worth doing, because that
        // is who has to be asked about it.
        let result = results.get(stage.as_str()).and_then(|by| by.get(&field(entry, "id")));
        // Read into a round the holder does not run: the card's number found them, and the
        // round has no place for them until somebody enters them for it.
        let outside = !stage.is_empty() && reads.enters.is_some_and(|enters| !enters(entry, &stage));
        match result {
            None if outside => merge(&mut fields, json!({ "result": NOT_ENTERED })),
            None => merge(&mut fields, json!({ "result": NO_ROUND })),
            // Checked before anything else, because it is true whether or not the round
            // found another read to compute from: a competitor whose only read was ignored
            // has no result at all, and reading the result off the round would put that
            // round's "still out" on a row somebody has already dealt with.
            Some(_) if row.get("in_results") == Some(&Value::Bool(false)) => {
                merge(&mut fields, json!({ "result": IGNORED }))
            }
            Some(result) => {
                let used = text(result.get("readout_id").unwrap_or(&Value::Null));
                if !used.is_empty() && used != field(row, "id") {
                    // This read is not the one the round computed from, and the two reasons
                    // are two different things to do about it: a later run replaced it, or
                    // nothing has been decided and the desk is being asked.
                    //
                    // **Superseded unless the round says otherwise**, because that is the
                    // rule a round follows unless it says otherwise: `several_runs` is one
                    // format's option, and a format that has not taken a view goes on ranking
                    // its reads and taking the best — for which "a later read replaced this
                    // one" is the true description. Only a round that has explicitly turned
                    // second runs off leaves the question open, and only there is there
                    // anything for somebody to decide.
                    if result.get("several_runs") == Some(&Value::Bool(false)) {
                        merge(&mut fields, json!({ "result": UNDECIDED }));
                    } else {
                        // Its own run, as the round scored it: the time, never a place — the
                        // place belongs to the run that counts.
                        let own = result.get("other_reads").and_then(|o| o.get(field(row, "id")));
                        let status = own.map(|o| field(o, "status")).unwrap_or_default();
                        merge(
                            &mut fields,
                            json!({
                                "result": if status.is_empty() || status == "OK" { SUPERSEDED.to_owned() } else { status },
                                "result_seconds": own.and_then(|o| o.get("elapsed_seconds")).cloned().unwrap_or(Value::Null),
                            }),
                        );
                    }
                } else {
                    merge(
                        &mut fields,
                        json!({
                            "result": field(result, "status"),
                            "result_seconds": result.get("elapsed_seconds").cloned(),
                            // The clock's own answer, before anything was added to it.
                            // Absent on the formats that charge nothing, which is most of
                            // them, and there it is the same number as `result_seconds`.
                            //
                            // Carried because the difference between the two *is* what the
                            // penalty cost, and it is knowable here and nowhere later: a
                            // printed slip would otherwise have to be told the punishment
                            // setting and do the format's arithmetic a second time.
                            "running_seconds": result.get("running_seconds").cloned(),
                            "penalties": result.get("penalties").cloned(),
                            // Whether this round charges for a wrong control at all — see
                            // the round that set it. It is what lets a slip print "0" where
                            // zero is news and print nothing where the whole idea is absent.
                            "charges": result.get("charges").cloned(),
                            "place": result.get("place").cloned(),
                            // Everybody placed in the class this run was ranked in — the class
                            // on the result, which is the one the day was run in.
                            "class_finished": placed
                                .get(stage.as_str())
                                .and_then(|counts| counts.get(&field(result, "category_id")))
                                .copied()
                                .unwrap_or(0),
                            // The start the run was timed from: the card's own punch, or the
                            // minute drawn where it punched none — which the slip prints
                            // beside the finish.
                            "start_seconds": result.get("start_seconds").cloned(),
                            // Carried, not a column: a list of legs is not a cell. It is
                            // what a printed slip is mostly made of, and the format has
                            // just worked it out against the course this card was read
                            // against — recovering it downstream would be that rule
                            // written a second time.
                            "splits": result.get("splits").cloned(),
                            // The controls the run still owes, in course order: what a
                            // mispunch *is*, said on the row so the list can say it without
                            // the legs — "Mispunch" alone sends somebody to open every one.
                            "missing": result.get("splits").and_then(Value::as_array).map(|legs| {
                                legs.iter()
                                    .filter(|leg| {
                                        leg.get("missed") == Some(&Value::Bool(true))
                                            && leg.get("excused") != Some(&Value::Bool(true))
                                    })
                                    .filter_map(|leg| leg.get("control").cloned())
                                    .collect::<Vec<Value>>()
                            }),
                            // Which variation of the course it was read as, and which it
                            // really was where the runner took another's map.
                            "variation": result.get("variation").cloned(),
                            "ran_variation": result.get("ran_variation").cloned(),
                        }),
                    );
                }
            }
        }
        merge(row, fields);
    }
    Ok(())
}

impl Reads<'_> {
    /// The field a *read* keeps its card number in, which is the host's and never a
    /// format's — `card_field` is the entry's side of the same join.
    fn card_field_on_read(&self) -> &'static str {
        "card_number"
    }
}

/// Copies `extra`'s fields onto `target`, both being objects.
fn merge(target: &mut Value, extra: Value) {
    let (Some(target), Value::Object(extra)) = (target.as_object_mut(), extra) else {
        return;
    };
    for (key, value) in extra {
        target.insert(key, value);
    }
}

#[cfg(test)]
mod as_run_tests {
    use super::as_run;
    use serde_json::json;

    #[test]
    fn a_control_given_by_hand_goes_in_by_time_and_replaces_nothing() {
        let read = json!({
            "punches": [
                { "control": "START", "timestamp": 100 },
                { "control": "31", "timestamp": 200 },
                { "control": "33", "timestamp": 400 },
                { "control": "FINISH", "timestamp": 500 },
            ],
            "added_punches": [
                { "control": "32", "timestamp": 300 },
                { "control": "31", "timestamp": 450 },
            ],
        });
        let run = as_run(&read);
        let order: Vec<(String, u64)> = run["punches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["control"].as_str().unwrap().to_owned(), p["timestamp"].as_u64().unwrap()))
            .collect();
        assert_eq!(order, vec![
            ("START".into(), 100),
            ("31".into(), 200),
            ("32".into(), 300),
            ("33".into(), 400),
            ("31".into(), 450),
            ("FINISH".into(), 500),
        ]);
    }
}
