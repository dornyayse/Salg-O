//! One stage of the series, timed from the cards read.
//!
//! Until this existed a stage race had no finish: its times were typed into a box, one
//! competitor at a time, and the SI reader on the desk had nowhere to put a card. Everything
//! here is the same reading of a card the single race does — start, finish, the course in
//! order — with the two things a series adds:
//!
//! * **Which stage a read belongs to.** A competitor runs every day on one card, so a read
//!   has to name its day or be given somebody's other result. The desk says which
//!   (`active_stage`, stamped as the read is recorded) and the card's own start punch is the
//!   fallback for the reads taken before anybody chose — see [`readouts_for`].
//! * **A zero time per stage.** Day one starts at ten and day two at two o'clock, and a
//!   drawn start minute counts from *that day's* zero. One zero time for the series would
//!   have timed the afternoon round from the morning's.
//!
//! **A course belongs to a round and names the classes that run it.** That is the way round
//! the sport works — a course is a set of controls in the terrain and several classes share
//! one — and it is the only way round that can describe a second round at all, since a field
//! per round cannot exist on a format whose rounds are documents.
//!
//! **The start is not a control.** A card records its start as a mark of its own, so the clock
//! begins at that punch or at the minute the runner was drawn — never at a code on the course.
//! Reading the start off the head of the control list worked until somebody typed a list that
//! did not lead with one.
//!
//! **A stored `stage_results` document wins.** It is how a day run by another club arrives —
//! a file, or somebody reading a result list out loud — and it is a person's decision in
//! exactly the sense a hand-set status is. The cards answer for every stage nobody has
//! overruled.

use serde_json::{Value, json};

use super::course::{Course, Owed};
use crate::Request;
use crate::helpers::{
    Whose, clock_seconds, course_walk_from, elapsed_between, field, in_order, integer, punch_time,
    rank_rows, text, trimmed, visited_controls, whose,
};

/// The stages of the series in day order — the order a card's runs are matched against.
pub fn ordered_stages<'a>(request: &'a Request<'a>) -> Vec<&'a Value> {
    in_run_order(request.data.get("stages"))
}

/// The same order, over a bare slice — for the callers that have the rows and no request.
///
/// **Date, then the hour it starts, then the id.** The day alone was enough while a series was
/// days; two rounds on one afternoon are the ordinary shape now and it cannot tell them apart
/// — which matters more than it looks, because a card read that names no round is filed by its
/// *position* in this list, the draw reads "the day before this one" off it, and the standings
/// sum the days in it. The id is the tiebreak so two rounds entered with the same day and hour
/// still have one order rather than whichever came back from the store first.
///
/// One copy, because there were four and each was found separately. `steel_ui`'s
/// `lib/stageOrder.ts` is the same rule for the screens, and the two must not drift: a picker
/// listing the rounds in one order while the results are computed in another is a desk
/// choosing the wrong round from a list that looks right.
pub fn in_run_order(stages: &[Value]) -> Vec<&Value> {
    let mut ordered: Vec<&Value> = stages.iter().collect();
    ordered.sort_by(|a, b| {
        // The date first; a stage from before dates carries a day number instead and sorts by
        // that among its own kind (see `stage_date`, which needs the race date this has not).
        let key = |s: &Value| {
            (
                trimmed(s, "date"),
                s.get("day").and_then(integer).unwrap_or(0),
                s.get("zero_time").and_then(clock_seconds).unwrap_or(i64::MAX),
                field(s, "id"),
            )
        };
        key(a).cmp(&key(b))
    });
    ordered
}

/// The day a stage is run, as `2026-11-22`: its own date, or — for a stage stored before stages
/// had dates — the race date plus its day number less one. Empty when neither is known.
pub fn stage_date(request: &Request<'_>, stage: &Value) -> String {
    let own = trimmed(stage, "date");
    if !own.is_empty() {
        return own;
    }
    let race = request.setting_str("start_date", &request.setting_str("race_date", ""));
    let Ok(first) = chrono::NaiveDate::parse_from_str(race.trim(), "%Y-%m-%d") else {
        return race;
    };
    let day = stage.get("day").and_then(integer).unwrap_or(1).max(1);
    (first + chrono::Duration::days(day - 1)).format("%Y-%m-%d").to_string()
}

/// Their ids, which is what a read carries and what [`crate::readouts::Reads`] wants.
pub fn ordered_stage_ids(request: &Request<'_>) -> Vec<String> {
    ordered_stages(request).into_iter().map(|s| field(s, "id")).collect()
}

/// One of a round's own options, falling back to the event's answer and then to a default.
///
/// **The round is asked first, and the event is what it falls back to.** That order is the
/// whole of what "options for each stage" means here, and it is why an event created before
/// any of these existed computes exactly what it computed before: its rounds carry none of
/// them, so every question reaches the event's config, which is where the answer has always
/// been. Filling one in on a round is what makes that round differ from the rest.
///
/// A blank string is *not* an answer. A round whose option was typed and then cleared falls
/// back rather than meaning the empty string, which is the same rule `zero_time` has always
/// had and the one a text box in a grid produces.
fn option<'a>(request: &'a Request<'a>, stage: &'a Value, key: &str) -> Option<&'a Value> {
    crate::helpers::round_setting(request, Some(stage), key)
}

/// A round's option as a whole number.
pub fn option_i64(request: &Request<'_>, stage: &Value, key: &str, fallback: i64) -> i64 {
    option(request, stage, key).and_then(integer).unwrap_or(fallback)
}

/// A round's option as text, trimmed. A blank one is the fallback, never `""`.
pub fn option_str(request: &Request<'_>, stage: &Value, key: &str, fallback: &str) -> String {
    let found = option(request, stage, key).map(crate::helpers::text).unwrap_or_default();
    if found.trim().is_empty() { fallback.to_owned() } else { found.trim().to_owned() }
}

/// A round's option as a yes or no, reading the string a grid's boolean editor may write.
pub fn option_bool(request: &Request<'_>, stage: &Value, key: &str, fallback: bool) -> bool {
    match option(request, stage, key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => match s.trim() {
            "true" | "yes" => true,
            "false" | "no" => false,
            _ => fallback,
        },
        Some(other) => integer(other).map(|n| n != 0).unwrap_or(fallback),
        None => fallback,
    }
}

/// What a wrong control costs in this round: seconds, or the race.
///
/// **Zero is the ordinary race** — a control punched that was not owed is a mispunch, and the
/// run does not place. A positive number is a punishment round: the control costs that many
/// seconds and the runner still finishes. Which of the two a round is used to be decided by
/// its name in a format written for one competition ("the final charges; the qualification
/// disqualifies"), which is exactly the kind of fact that belongs to the round rather than to
/// the source.
pub fn penalty_seconds(request: &Request<'_>, stage: &Value) -> i64 {
    option_i64(request, stage, "penalty_seconds", 0).max(0)
}

/// Whether this round's time counts towards the overall.
///
/// Absent means yes, because counting is what a round does. A training day or a spectator
/// race is still recorded and still has its own results; it is only left out of the sum.
pub fn counts(request: &Request<'_>, stage: &Value) -> bool {
    option_bool(request, stage, "counts", true)
}

/// Whether one card may hold **more than one run of this round**.
///
/// Off, in an ordinary competition, and that is the whole of the point. A card read into one
/// round twice with *different* punches — identical punches never reach here, the store
/// recognises the same read held to the station again — is not a second run in a race that
/// is run once: it is a partial first read, or a stick somebody borrowed, or the wrong round
/// stamped. So the first read stays the run and the second waits for a person, who says use
/// it or ignore it (`in_results` on the read).
///
/// On where a second run is a real thing: a final somebody runs again, a rerun after a
/// protest. There the reads are ranked and the best carries the result.
///
/// **This one does change what an old event computes**, unlike the other round options,
/// which is deliberate and is the reason it defaults off. Every round used to rank its reads
/// and take the best, silently — so a stick read into somebody else's round quietly took over
/// their result and the only sign was a row on the log reading "read again later". A
/// competition run once should be asking a person about that, not resolving it.
pub fn several_runs(request: &Request<'_>, stage: &Value) -> bool {
    option_bool(request, stage, "several_runs", false)
}

/// Whether one person may run several classes in this round (`AssignReads` on the finish).
pub fn several_categories(request: &Request<'_>, stage_id: &str) -> bool {
    let none = Value::Null;
    let stage = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id).unwrap_or(&none);
    option_bool(request, stage, "several_categories", false)
}

/// The round's time limit (*versenyidő*), in seconds; `None` where there is none. It says when the
/// controls can be collected ([`collect_controls`]), and costs a result only where it is hard
/// ([`limit_is_hard`]).
pub fn time_limit_seconds(request: &Request<'_>, stage: &Value) -> Option<i64> {
    Some(option_i64(request, stage, "time_limit_minutes", 0)).filter(|m| *m > 0).map(|m| m * 60)
}

/// Whether a complete run over the time limit has no result (`OT`), as the rulebooks have it. Soft
/// unless said: at most races the limit is for the organisers, not the runners.
pub fn limit_is_hard(request: &Request<'_>, stage: &Value) -> bool {
    option_str(request, stage, "time_limit_rule", "soft") == "hard"
}

/// Where this round's start times come from.
pub const STARTS_OWN: &str = "own";
/// The overall standings after the round before it, as a chase.
pub const STARTS_CHASE: &str = "chase";
/// A previous round's finishing order, best last. `seeded:{stage_id}` names which.
pub const STARTS_SEEDED: &str = "seeded";

/// Where this round's start list comes from, and which round it leans on where it leans.
///
/// Three answers, and the third carries a name: `own` draws the round like any other race,
/// `chase` starts everybody on the deficit they have accumulated, and `seeded:{id}` orders
/// them by how they finished a named round — the qualification-and-final shape, where the
/// best qualifier starts last.
///
/// Returned as a pair rather than parsed at each call site: three places wanted to know
/// which round was being leaned on and two of them would have split the string differently.
pub fn starts_from(request: &Request<'_>, stage: &Value) -> (String, Option<String>) {
    let raw = option_str(request, stage, "starts_from", STARTS_OWN);
    match raw.split_once(':') {
        Some((kind, named)) => (kind.trim().to_owned(), Some(named.trim().to_owned())),
        None => (raw, None),
    }
}

/// The clock time this stage's start minute 0 means, in seconds since midnight.
///
/// The stage's own `zero_time` where it has one, then the event's, then ten o'clock. Per
/// stage because that is what a stage is: a race with its own morning. A same-day two-round
/// event sets ten and two, and a five-day sets five of them.
pub fn zero_time(request: &Request<'_>, stage: &Value) -> i64 {
    stage
        .get("zero_time")
        .and_then(clock_seconds)
        .or_else(|| request.setting("zero_time").and_then(clock_seconds))
        .unwrap_or(10 * 3600)
}

/// The controls a class punches on a stage, or nothing where it has been given no course.
///
/// **Every code is a control**, including the first. A course used to lead with its start box
/// by convention and the reader dropped one entry — right until somebody typed a course that
/// did not, and then every card in the class was a control short and the whole class scored a
/// mispunch.
///
/// **There is no start control**, and there is nowhere to put one. A SPORTident card records
/// its start as a mark of its own — `PunchKind::Start`, not `PunchKind::Control`, reported as
/// the literal `"START"` — so a start is never a code on a course. The clock begins at that
/// punch, or at the minute the runner was drawn; nothing else has ever been true, and a field
/// offering a third answer could only ever be filled in wrongly.
///
/// Found from the **course's** side: a course names its round and ticks off the classes that
/// run it, because a course is one set of controls that several classes share. Two courses
/// claiming one class in one round is somebody's mistake mid-edit rather than a state to
/// resolve cleverly — the first in document order wins, deterministically.
pub fn course_for(courses: &[Value], stage_id: &str, category_id: &str) -> Option<Vec<String>> {
    course_doc(courses, stage_id, category_id)
        .map(|course| {
            course
                .get("controls")
                .and_then(Value::as_array)
                .map(|list| list.iter().map(text).collect())
                .unwrap_or_default()
        })
}

/// The document [`course_for`] finds: the course with its blocks (`course::Course::of`).
pub fn course_doc<'a>(courses: &'a [Value], stage_id: &str, category_id: &str) -> Option<&'a Value> {
    courses.iter().find(|course| {
        field(course, "stage_id") == stage_id
            && course
                .get("category_ids")
                .and_then(Value::as_array)
                .is_some_and(|ids| ids.iter().any(|id| text(id) == category_id))
    })
}

/// The variation each runner was dealt for a stage, off their place on its start list.
pub fn variations_drawn(request: &Request<'_>, stage_id: &str) -> std::collections::HashMap<String, String> {
    request
        .data
        .get("start_list")
        .iter()
        .filter(|row| field(row, "stage_id") == stage_id)
        .map(|row| (field(row, "competitor_id"), trimmed(row, "variation")))
        .filter(|(_, variation)| !variation.is_empty())
        .collect()
}

/// Every class's course for one stage, built once, less the controls taken out of it.
fn courses_for_stage(
    request: &Request<'_>,
    stage_id: &str,
    void: &std::collections::HashSet<String>,
) -> std::collections::HashMap<String, Course> {
    let courses = super::splits::docs_on(request, "courses", stage_id);
    request
        .data
        .get("categories")
        .iter()
        .filter_map(|category| {
            let id = field(category, "id");
            course_doc(&courses, stage_id, &id).map(|doc| (id, Course::of(doc).without(void)))
        })
        .collect()
}

/// **The controls taken out of a round** (`stages.void_controls`): a station that stopped
/// working, a flag that was stolen. Off every course of the round, for everybody, so the legs
/// either side of it become one; a punch there is an extra punch, free.
pub(crate) fn void_controls(stage: &Value) -> std::collections::HashSet<String> {
    stage
        .get("void_controls")
        .and_then(Value::as_array)
        .map(|list| list.iter().map(|c| text(c).trim().to_owned()).filter(|c| !c.is_empty()).collect())
        .unwrap_or_default()
}

/// A round's corrections to what the cards say, set by the organiser after the fact:
///
/// - **`clock_offsets`** — a station whose clock was wrong all day: `"31:-12"` moves every
///   punch at 31 twelve seconds earlier (`START` and `FINISH` name the start and finish units).
/// - **`replacement_controls`** — a control replaced during the race: `"31=131"` makes a punch
///   at 131 count as 31.
/// - **`neutralised_legs`** — a leg whose time does not count (a road crossing, a feed):
///   `"45-46"` takes the time from the punch at 45 to the next at 46 off the result.
///
/// Text lists, so the round's own grid edits them; anything that does not parse is ignored.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct PunchRules {
    offsets: std::collections::HashMap<String, i64>,
    replaced_by: std::collections::HashMap<String, String>,
    neutralised: Vec<(String, String)>,
}

impl PunchRules {
    pub(crate) fn of(stage: &Value) -> Self {
        let list = |key: &str| -> Vec<String> {
            stage
                .get(key)
                .and_then(Value::as_array)
                .map(|items| items.iter().map(|c| text(c).trim().to_owned()).filter(|c| !c.is_empty()).collect())
                .unwrap_or_default()
        };
        let mut rules = Self::default();
        for entry in list("clock_offsets") {
            if let Some((code, seconds)) = entry.split_once(':')
                && let Ok(seconds) = seconds.trim().trim_start_matches('+').parse::<i64>()
            {
                rules.offsets.insert(code.trim().to_uppercase(), seconds);
            }
        }
        for entry in list("replacement_controls") {
            if let Some((original, replacement)) = entry.split_once('=') {
                let (original, replacement) = (original.trim(), replacement.trim());
                if !original.is_empty() && !replacement.is_empty() {
                    rules.replaced_by.insert(replacement.to_owned(), original.to_owned());
                }
            }
        }
        for entry in list("neutralised_legs") {
            if let Some((from, to)) = entry.split_once('-') {
                let (from, to) = (from.trim(), to.trim());
                if !from.is_empty() && !to.is_empty() {
                    rules.neutralised.push((from.to_owned(), to.to_owned()));
                }
            }
        }
        rules
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.offsets.is_empty() && self.replaced_by.is_empty() && self.neutralised.is_empty()
    }

    /// The card's punches with the station clocks corrected and the replaced controls renamed.
    pub(crate) fn apply(&self, punches: &[Value]) -> Vec<Value> {
        punches
            .iter()
            .map(|punch| {
                let control = field(punch, "control");
                let mut punch = punch.clone();
                if let Some(original) = self.replaced_by.get(&control) {
                    punch["control"] = json!(original);
                }
                if let Some(offset) = self.offsets.get(&control.to_uppercase())
                    && let Some(at) = punch.get("timestamp").and_then(integer)
                {
                    punch["timestamp"] = json!((at + offset).rem_euclid(86_400));
                }
                punch
            })
            .collect()
    }

    /// The seconds the neutralised legs took on this card, each counted once: from a punch at
    /// the leg's first control to the next punch at its second.
    pub(crate) fn neutralised_seconds(&self, punches: &[Value]) -> i64 {
        let mut total = 0;
        for (from, to) in &self.neutralised {
            let at = |i: usize| punches[i].get("timestamp").and_then(integer);
            let Some(start) = punches.iter().position(|p| field(p, "control") == *from) else { continue };
            let Some(end) = punches.iter().skip(start + 1).position(|p| field(p, "control") == *to) else { continue };
            if let (Some(a), Some(b)) = (at(start), at(start + 1 + end)) {
                total += elapsed_between(a, b);
            }
        }
        total
    }
}

/// **A control accepted for one runner in one round** (`control_credits`): the station did
/// not record them, and the map or a pin punch shows they were there. By competitor. The
/// control stays on their course and on their splits, marked `excused`; it is only not owed.
fn credited_controls(
    request: &Request<'_>,
    stage_id: &str,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut out: std::collections::HashMap<String, std::collections::HashSet<String>> =
        Default::default();
    for credit in request.data.get("control_credits") {
        let control = trimmed(credit, "control");
        if field(credit, "stage_id") == stage_id && !control.is_empty() {
            out.entry(field(credit, "competitor_id")).or_default().insert(control);
        }
    }
    out
}

/// **What was decided of one runner in one round** (`stage_decisions`): out of it, whatever the card
/// says, or seconds on their time — a jumped start, a heat's referee. By competitor. The entry's
/// own `status` and `time_adjust_seconds` are every round's.
fn decided(request: &Request<'_>, stage_id: &str) -> std::collections::HashMap<String, (String, i64)> {
    request
        .data
        .get("stage_decisions")
        .iter()
        .filter(|d| field(d, "stage_id") == stage_id)
        .map(|d| (field(d, "competitor_id"), (trimmed(d, "status"), d.get("adjust_seconds").and_then(integer).unwrap_or(0))))
        .collect()
}

/// Marks the legs a runner was let off, so the paper says "accepted" rather than "missed".
fn mark_excused(splits: &mut [Value], excused: &std::collections::HashSet<String>) {
    if excused.is_empty() {
        return;
    }
    for leg in splits {
        if leg.get("missed") == Some(&Value::Bool(true)) && excused.contains(&field(leg, "control")) {
            leg["excused"] = Value::Bool(true);
        }
    }
}

/// The card reads, indexed the two ways a read finds its runner: by somebody at the desk
/// saying so, and by the number on the card. A read that has been spoken for is left out of
/// the card index entirely — including one detached from everybody — so the number cannot
/// hand it back to the person it was just taken from.
struct CardIndex<'a> {
    by_card: std::collections::HashMap<String, Vec<&'a Value>>,
    assigned: std::collections::HashMap<String, Vec<&'a Value>>,
}

impl<'a> CardIndex<'a> {
    /// `tied`: whether a card's number may answer for a read nobody has spoken for
    /// ([`crate::helpers::cards_tied`]).
    fn new(readouts: &'a [Value], tied: bool) -> Self {
        let mut index = Self { by_card: Default::default(), assigned: Default::default() };
        for readout in readouts {
            match whose(readout) {
                Whose::Stated(id) => index.assigned.entry(id.to_owned()).or_default().push(readout),
                Whose::Nobody => {}
                Whose::ByCard => {
                    if tied && readout.get("card_number").is_some() {
                        index.by_card.entry(field(readout, "card_number")).or_default().push(readout);
                    }
                }
            }
        }
        index
    }

    /// What the desk has given this competitor, and nothing their card number claims.
    fn stated(&self, competitor: &Value) -> Vec<&'a Value> {
        self.assigned.get(field(competitor, "id").as_str()).cloned().unwrap_or_default()
    }

    /// What could be this competitor's **in one round**: everything [`candidates`] says where
    /// they are entered for it (`enters`), and only what the desk gave them where they are
    /// not. A card lent across days — one child on Saturday, the other on Sunday, one stick —
    /// is two runners holding one number, and each round's read is the one entered for it.
    fn in_round(&self, competitor: &Value, stage_id: &str) -> Vec<&'a Value> {
        if super::enters(competitor, stage_id) {
            self.candidates(competitor)
        } else {
            self.stated(competitor).into_iter().filter(|r| field(r, "stage_id") == stage_id).collect()
        }
    }

    /// Everything that could be this competitor's: what they have been given, and what
    /// their own card claims where nobody has said otherwise.
    fn candidates(&self, competitor: &Value) -> Vec<&'a Value> {
        let id = field(competitor, "id");
        let mut out = self.assigned.get(id.as_str()).cloned().unwrap_or_default();
        let card = field(competitor, "si_card");
        if !card.trim().is_empty() {
            out.extend(self.by_card.get(&card).map(Vec::as_slice).unwrap_or(&[]));
        }
        out
    }
}

/// Each entry's start in `stage`, as seconds after the stage's zero time (negative for a
/// card that punched the start before it), onto `rows` as `start_offset_seconds`.
///
/// The card's own START where a read of this stage has one, then the entry's own minute or
/// the drawn one after the stage's zero time, then the zero time itself — the same order
/// the results time a run in, with the zero as the last word so no entry shows a blank.
/// Except a free-start class, which has no time before its card is read.
pub fn fill_start_seconds(request: &Request<'_>, stage: &Value, rows: &mut [Value]) {
    let stage_id = field(stage, "id");
    let stage_ids = ordered_stage_ids(request);
    let zero = zero_time(request, stage);
    let start_minutes = StartMinutes::of(request.data.get("start_list"), &stage_id);
    let cards = CardIndex::new(request.readouts, crate::helpers::cards_tied_in(request, &stage_id));
    let free = super::free_start_classes(request.data.get("categories"));
    let moved = moved_at_the_start(request, &stage_id);
    for row in rows.iter_mut() {
        let id = field(row, "id");
        // Not in this round: no start in it to show, unless the desk gave them a read here.
        let theirs = cards.in_round(row, &stage_id);
        if !super::enters(row, &stage_id) && theirs.is_empty() {
            if let Some(object) = row.as_object_mut() {
                object.insert("start_offset_seconds".to_owned(), Value::Null);
            }
            continue;
        }
        let punched = readouts_for(&theirs, &stage_id, &super::rounds_of(row, &stage_ids))
            .into_iter()
            .find_map(|read| {
                crate::helpers::punch_time_of(read, "START")
            });
        let allocated = moved
            .get(&id)
            .copied()
            .or_else(|| row.get("start_minute").and_then(integer))
            .or_else(|| start_minutes.get(&id));
        // A free start has no time until the card says when they went.
        let offset = match punched {
            Some(start) => Some(start - zero),
            None if free.contains(&super::splits::class_in(row, &stage_id)) => None,
            None => Some(allocated.unwrap_or(0) * 60),
        };
        if let Some(object) = row.as_object_mut() {
            object.insert("start_offset_seconds".to_owned(), json!(offset));
        }
    }
}

/// This stage's start minute for a competitor, from the stage's own start list.
///
/// Filtered by stage, which is the whole difference from the single race's: a series has one
/// `start_list` collection holding every day, and reading a competitor's first row out of it
/// would start them at day one's minute on every day of the week.
///
/// Built once per stage, in one pass: a lookup per competitor walked the whole list — every
/// day of a series — once per entry, which at 2,000 entries over five days was most of the
/// time it took to read the cards. The first row naming a competitor wins.
struct StartMinutes(std::collections::HashMap<String, Option<i64>>);

impl StartMinutes {
    fn of(start_list: &[Value], stage_id: &str) -> Self {
        let mut minutes = std::collections::HashMap::new();
        for entry in start_list {
            if field(entry, "stage_id") != stage_id
                || entry.get("competitor_id").is_none_or(Value::is_null)
            {
                continue;
            }
            minutes
                .entry(field(entry, "competitor_id"))
                .or_insert_with(|| entry.get("start_minute").and_then(integer));
        }
        Self(minutes)
    }

    fn get(&self, competitor_id: &str) -> Option<i64> {
        self.0.get(competitor_id).copied().flatten()
    }
}

/// When a card's run began, for putting one competitor's runs in day order.
///
/// The card's own START punch, falling back to its first punch of any kind. Recorded on the
/// card rather than observed here, so a laptop syncing a day late cannot reorder somebody's
/// week.
fn run_started(readout: &Value) -> i64 {
    crate::helpers::started_of(readout).unwrap_or(0)
}

/// Which of this card's reads belong to `stage_id` — all of them, best chosen later.
///
/// **The desk stamps, and the card is the fallback.** A stage race's days do not overlap, so
/// "which stage the finish is on" is a question with a true answer and somebody at the desk
/// gives it: every read is stamped as it is recorded. That is better than guessing and it is
/// what the picker in the bar is for.
///
/// What is left is the reads taken before anybody chose, which on a real morning is the first
/// few — the reader was listening before the day was picked. Those carry no stage, and rather
/// than showing as belonging to no day they take the stage their **position** among that
/// competitor's runs implies: first run is the first stage, second the second. Ordered by the
/// card's own start punch, for the reason [`run_started`] gives.
///
/// **Reads sharing a start punch are one run.** A partial read — a card lifted early, a
/// glitch — is stored beside the read of the same run that worked; counted as two runs they
/// would become two days, and the truncated half would take the later day's place. So they go
/// back together and the scoring below chooses between them.
///
/// A read that names *another* stage is never this one's, whatever position it falls in. That
/// is the mixed case: a competitor holding one read, stamped day two, has nothing at position
/// 1 — and without this test day one would take position 0 of the same list and score the very
/// same run a second time.
pub fn readouts_for<'a>(candidates: &[&'a Value], stage_id: &str, stages: &[String]) -> Vec<&'a Value> {
    let mine: Vec<&Value> =
        candidates.iter().copied().filter(|r| field(r, "stage_id") == stage_id).collect();
    // Everything the desk filed under this stage, however many runs they came from: a rerun
    // after a protest, a run read again off a backup. Which one counts is a question about
    // results, and it is answered below rather than here.
    if !mine.is_empty() {
        return mine;
    }

    // **One round is every read's round.** Position on the card tells a series' days apart;
    // with one round there is nothing to tell apart, and reading position as "the second run
    // is day two" threw away every run after the first — on a one-round race with second runs
    // allowed (`several_runs`), the better time somebody went out again for. The finish list
    // already put these reads in the round (`reads::annotate`); the results now agree.
    if let [only] = stages
        && only == stage_id
    {
        return candidates.iter().copied().filter(|r| field(r, "stage_id").is_empty()).collect();
    }

    // Nothing stamped for this stage, so position decides. Over *every* read of the card,
    // stamped or not, so a series that stamped its mornings and stopped in the afternoon
    // still counts the right number of runs.
    let Some(wanted) = stages.iter().position(|s| s == stage_id) else { return Vec::new() };
    let mut reads: Vec<&Value> = candidates.to_vec();
    reads.sort_by_key(|r| run_started(r));
    let mut runs: Vec<Vec<&Value>> = Vec::new();
    for read in reads {
        match runs.last_mut() {
            Some(run) if run_started(run[0]) == run_started(read) => run.push(read),
            _ => runs.push(vec![read]),
        }
    }
    let Some(run) = runs.get(wanted) else { return Vec::new() };
    run.iter()
        .copied()
        .filter(|r| {
            let stamped = field(r, "stage_id");
            stamped.is_empty() || stamped == stage_id
        })
        .collect()
}

/// One read of a card, scored against one stage's course.
///
/// The verdict, the numbers behind it, and how good a run it was, kept together because they
/// have to agree: scoring a read once to rank it and again to report it is how a results table
/// comes to disagree with the slip printed off the same card.
struct Scored {
    status: &'static str,
    extra: Value,
    /// **Lower is better.** A finished run beats an unfinished one — a mispunch with a quick
    /// time is not a better run than a slow clean one — then the time, then the later run,
    /// because two equally good reads are one run read twice and the later is the one
    /// somebody watched happen.
    rank: (u8, i64, i64),
}

/// Which of a card's reads of one round is the run.
///
/// Three rules in order, and the order is the whole of it:
///
/// 1. **A read somebody ignored is not a candidate.** It stays on the log — it happened —
///    but nothing is computed from it.
/// 2. **A read somebody chose beats everything.** That is what choosing means, and it is
///    how a partial first read gets replaced: the desk says "use the second one".
/// 3. Otherwise the round decides. Where a card may hold several runs, the reads are ranked
///    and the best carries the result. Where it may not — an ordinary competition, and the
///    default — **the first read is the run** and stays the run: a second, differing read
///    arriving an hour later must not change a result that is already on a wall, and the
///    only honest thing to do with it is ask somebody. `readouts.rs` is what asks.
///
/// "First" is when the card was read, then the start punch, then the id: the last two are
/// for reads stored before `read_at` existed, and are stable rather than meaningful.
fn choose_read<'a>(
    reads: &[&'a Value],
    several: bool,
    mut score: impl FnMut(&'a Value) -> Scored,
) -> Option<Scored> {
    let kept: Vec<&&'a Value> =
        reads.iter().filter(|r| r.get("in_results") != Some(&Value::Bool(false))).collect();
    if kept.is_empty() {
        return None;
    }
    let chosen: Vec<&&'a Value> = kept
        .iter()
        .copied()
        .filter(|r| r.get("in_results") == Some(&Value::Bool(true)))
        .collect();
    let pool = if chosen.is_empty() { &kept } else { &chosen };

    if several || pool.len() == 1 || !chosen.is_empty() {
        return pool.iter().map(|r| score(**r)).min_by(|a, b| a.rank.cmp(&b.rank));
    }
    let first = pool.iter().min_by_key(|r| arrival(r))?;
    Some(score(**first))
}

/// A read's place in the order the cards were read, for the rule above.
fn arrival(readout: &Value) -> (String, i64, String) {
    // The empty string sorts before every stamp, so a read from before `read_at` existed is
    // treated as older than one recorded since — which it is.
    (field(readout, "read_at"), run_started(readout), field(readout, "id"))
}

/// What being in a team changes about how a card is read.
#[derive(Debug, Clone, Copy, Default)]
struct TeamRun {
    /// A collecting team: the controls to be shared out are the team's to find.
    collects: bool,
    /// When a relay's runner began, whatever their card says of a start: the hand they took over
    /// from finished then, or the restart did.
    began: Option<i64>,
}

/// Scores one read against one course.
#[allow(clippy::too_many_arguments)]
fn score_read(
    readout: &Value,
    course: &Course,
    drawn_variation: Option<&str>,
    team: &TeamRun,
    excused: &std::collections::HashSet<String>,
    void: &std::collections::HashSet<String>,
    allocated: Option<i64>,
    zero: i64,
    adjust: Option<i64>,
    penalty: i64,
    limit: Option<i64>,
    rules: &PunchRules,
    with_splits: bool,
) -> Scored {
    let as_read = crate::helpers::punches(readout);
    let as_read: &[Value] = &as_read;
    // The round's corrections first — clocks, replaced controls — so everything below reads the
    // card as it should have been.
    let corrected;
    let punches: &[Value] = if rules.is_empty() {
        as_read
    } else {
        corrected = rules.apply(as_read);
        &corrected
    };
    let changed_over: Vec<Value>;
    let punches: &[Value] = if team.began.is_none() {
        punches
    } else {
        changed_over = punches.iter().filter(|p| field(p, "control") != "START").cloned().collect();
        &changed_over
    };
    // The course as this runner was owed it: its variation settled and its free-order controls in
    // the order the card has them. From here on it is a list like any other.
    let owed_run = if course.is_plain() {
        Owed { controls: course.written(""), ..Default::default() }
    } else {
        course.owed(&visited_controls(punches), drawn_variation, team.collects)
    };
    let controls: &[String] = &owed_run.controls;
    // Which read this result came from. A stage holding several reads yields one result, so
    // the finish screen needs to know which of them it is looking at, and this is the only
    // place that decides.
    let from = readout.get("id").cloned().unwrap_or(Value::Null);
    // **The legs, only where somebody will look at them** (`with_splits`). Walking every card
    // leg by leg was most of the cost of a round, and the standings never read a leg: they are
    // asked for by the slip, the finish's log and a board showing one runner's or one class's.
    let walk = |start: Option<i64>| -> Vec<Value> {
        if with_splits { excused_walk(punches, controls, excused, start) } else { Vec::new() }
    };
    // Negated, so "later is better" sorts the same way as "smaller is better" does above it.
    let latest = -run_started(readout);

    // The minute they were drawn, as a clock time: what the legs are timed from on a card
    // that punched no start.
    let drawn = team.began.or(allocated.map(|minute| zero + minute * 60));

    let Some(finish) = punch_time(punches, "FINISH") else {
        // Punches and no finish: they went out and there is no time to give, which is a
        // retirement rather than a nil time. The legs still go with it — the slip of a run
        // that stopped short is the one that most needs to say where.
        return Scored {
            status: "DNF",
            extra: json!({
                "readout_id": from,
                "splits": walk(drawn),
            }),
            rank: (2, 0, latest),
        };
    };

    // **The card's own START, then the minute they were drawn. Always in that order.**
    //
    // This was a setting — "time from the START punch when the card has one", which could be
    // turned off to time everybody from their allocated minute whether they punched or not.
    // Nobody should: a card that recorded its own start recorded when the runner actually
    // went, and a drawn minute is a plan. Where they differ the card is right, and the
    // setting existed only to be able to be wrong.
    let punched = punch_time(punches, "START");
    let start = match (punched.or(team.began), allocated) {
        (Some(start), _) => start,
        // Punches are seconds since midnight and a drawn start is minutes after this stage's
        // zero, so the offset is what keeps somebody who forgot to punch the start from being
        // timed from midnight.
        (None, Some(allocated)) => zero + allocated * 60,
        // A finish, no start punch, and never drawn: they ran, and there is no way to say how
        // long it took.
        (None, None) => {
            return Scored {
                status: "NOTIME",
                extra: json!({
                    "readout_id": from,
                    "splits": walk(None),
                    "finish_seconds": finish,
                }),
                rank: (2, 0, latest),
            };
        }
    };

    // A card read after midnight wraps past zero; `elapsed_between` applies the only sane
    // correction, which is what every timing system does here.
    let mut elapsed = elapsed_between(start, finish);
    // A penalty, or credit for a control missing through no fault of the runner. Applied to
    // the clock's own answer, and `running_seconds` below reports it after the adjustment
    // because that is the time the runner is placed on.
    if let Some(adjust) = adjust {
        elapsed = (elapsed + adjust).max(0);
    }
    // A neutralised leg's time is not the runner's.
    elapsed = (elapsed - rules.neutralised_seconds(punches)).max(0);
    // Against the limit before any wrong control is charged: the limit is on the running.
    let over = limit.is_some_and(|limit| elapsed > limit);
    // Owed: the course, less what this runner was let off.
    let owed: Vec<String> = controls.iter().filter(|c| !excused.contains(*c)).cloned().collect();
    let complete = in_order(&visited_controls(punches), &owed);
    // The legs, off the card that was just read against the course it was read against.
    // Carried on the row rather than worked out again downstream: this is the one place that
    // knows which of a card's runs this is, and recovering that later would be the same rule
    // written twice. A mispunch gets its legs too — the runner who most needs to know which
    // control they missed is the one who missed it.
    let splits = walk(Some(start));

    // **What a wrong control costs, where this round charges for one.**
    //
    // Only the going-wrong is charged: a control never punched is a mispunch here as in any
    // other round, because the penalty is for going to the wrong place rather than for
    // skipping the right one — otherwise the quickest way round a punishing course would be
    // to leave out the far half of it and pay for the privilege.
    //
    // Counted before the completeness test below, so the seconds are on the clock the runner
    // is placed on and on the time the slip prints.
    let mut charged = 0i64;
    if penalty > 0 {
        // A punch at a control taken out of the round went to a real place on the map, and is
        // not going wrong.
        let kept: Vec<Value> =
            punches.iter().filter(|p| !void.contains(&field(p, "control"))).cloned().collect();
        charged = crate::helpers::read_against_course(&kept, controls).wrong;
        elapsed += charged * penalty;
    }

    let said = |extra: &mut Value| {
        if !owed_run.variation.is_empty() {
            extra["variation"] = json!(owed_run.variation);
        }
        if let Some(ran) = &owed_run.ran {
            extra["ran_variation"] = json!(ran);
        }
        if team.collects {
            extra["collected"] = json!(owed_run.collected);
        }
    };
    if !complete || over {
        let mut extra = json!({
            "readout_id": from,
            "splits": splits,
            // What the clock said on a run that has no result. Not a time — the row's
            // `elapsed_seconds` stays null and nothing ranks this — but the runner did
            // cross the line and it is what the last leg on the paper is measured to.
            "running_seconds": elapsed,
            // The clock times of the run, which a result file carries beside the time.
            "start_seconds": start,
            "finish_seconds": finish,
        });
        // A mispunched run in a charging round still went wrong however many times, and the
        // count is the runner's answer to "what happened out there". Dropping it here was a
        // real loss, found by scoring a real race both ways: ninety of them had a count on
        // the old format's board and none on the new one's.
        if penalty > 0 {
            extra["penalties"] = json!(charged);
            extra["penalty_seconds"] = json!(charged * penalty);
        }
        said(&mut extra);
        return Scored { status: if complete { "OT" } else { "MP" }, extra, rank: (1, elapsed, latest) };
    }

    let mut extra = json!({
        "elapsed_seconds": elapsed,
        "running_seconds": elapsed,
        "readout_id": from,
        "splits": splits,
        "start_seconds": start,
        "finish_seconds": finish,
    });
    // Reported only where it is a **charge**. A round that cannot charge has no penalties to
    // have none of, and a column of zeroes down an ordinary race says a thing that is not
    // true about it.
    if penalty > 0 {
        extra["penalties"] = json!(charged);
        extra["penalty_seconds"] = json!(charged * penalty);
    }

    said(&mut extra);
    Scored { status: "OK", extra, rank: (0, elapsed, latest) }
}

/// [`course_walk_from`], with the legs this runner was let off marked.
fn excused_walk(
    punches: &[Value],
    controls: &[String],
    excused: &std::collections::HashSet<String>,
    start: Option<i64>,
) -> Vec<Value> {
    let mut splits = course_walk_from(punches, controls, start);
    mark_excused(&mut splits, excused);
    splits
}

/// Times one stage from the cards read. `input.stage_id` says which.
pub fn compute_stage(request: &Request<'_>) -> anyhow::Result<Vec<Value>> {
    let stage_id = request.input_object().get("stage_id").map(text).unwrap_or_default();
    if stage_id.trim().is_empty() {
        anyhow::bail!("say which stage to time");
    }
    let stages = ordered_stages(request);
    let Some(stage) = stages.iter().copied().find(|s| field(s, "id") == stage_id) else {
        anyhow::bail!("that stage is not part of this event");
    };
    Ok(compute_stage_rows(request, stage))
}

/// As [`compute_stage`], for a stage the caller already holds.
///
/// Separate so the standings can ask for every stage without building a second [`Request`]
/// with different input — which would mean converting every collection again per day.
pub fn compute_stage_rows(request: &Request<'_>, stage: &Value) -> Vec<Value> {
    stage_rows_by_class(request, stage, |_| true).into_values().flatten().collect()
}

/// [`compute_stage_rows`] with the legs walked only for the competitors `splits_for` names
/// — none for the standings, one runner for a board row opened, one class for its split table.
/// Everything else on the rows is the same, since nothing but `splits` reads the walk.
pub fn compute_stage_rows_splitting(
    request: &Request<'_>,
    stage: &Value,
    splits_for: &dyn Fn(&Value) -> bool,
) -> Vec<Value> {
    stage_rows_by_class_splitting(request, stage, |_| true, splits_for).into_values().flatten().collect()
}

/// [`compute_stage_rows`] for the classes `wanted` names, grouped by the class each row is
/// ranked in — in the order [`compute_stage_rows`] gives them, so a kept class and a
/// recomputed one put back together are the whole answer ([`crate::reuse`]).
///
/// The class is the one the **row** carries: an entered-by-hand result says which class the
/// day was run in, and that is the class it is placed in.
pub fn stage_rows_by_class(
    request: &Request<'_>,
    stage: &Value,
    wanted: impl Fn(&str) -> bool,
) -> std::collections::BTreeMap<String, Vec<Value>> {
    stage_rows_by_class_splitting(request, stage, wanted, &|_| true)
}

/// [`stage_rows_by_class`], with the legs walked only for the competitors `splits_for` names.
pub fn stage_rows_by_class_splitting(
    request: &Request<'_>,
    stage: &Value,
    wanted: impl Fn(&str) -> bool,
    splits_for: &dyn Fn(&Value) -> bool,
) -> std::collections::BTreeMap<String, Vec<Value>> {
    let stage_id = field(stage, "id");
    // Asked once for the round rather than once per runner: it is the round's answer, and
    // every card in it is read against the same one.
    let penalty = penalty_seconds(request, stage);
    let limit = time_limit_seconds(request, stage).filter(|_| limit_is_hard(request, stage));
    // Whether a card may hold more than one run of this round, which decides what happens
    // when it was read into the round twice. See `several_runs`.
    let several = several_runs(request, stage);
    let stage_ids = ordered_stage_ids(request);
    let zero = zero_time(request, stage);
    let void = void_controls(stage);
    let rules = PunchRules::of(stage);
    let courses = courses_for_stage(request, &stage_id, &void);
    let dealt = variations_drawn(request, &stage_id);
    let collects = super::teams::form_of(request) == super::teams::COLLECT;
    let legs = super::teams::legs_of(request, stage);
    let credits = credited_controls(request, &stage_id);
    let decided = decided(request, &stage_id);
    let start_minutes = StartMinutes::of(request.data.get("start_list"), &stage_id);

    // A read finds its runner two ways: by the number on the card, and by somebody at the
    // desk saying so. A read that has been spoken for is left out of the card index
    // entirely — including one detached from everybody — so the number cannot hand it back
    // to the person it was just taken from.
    //
    // Built once and asked once per competitor: a five-day event is thousands of reads
    // against thousands of entries, and matching each against each is the shape that has to
    // be avoided here as much as anywhere.
    let cards = CardIndex::new(request.readouts, crate::helpers::cards_tied_in(request, &stage_id));

    // The days somebody has already answered for: a file from another club, a result read
    // out over the phone. Keyed by competitor, since this is one stage.
    let overridden: std::collections::HashMap<String, &Value> = request
        .data
        .get("stage_results")
        .iter()
        .filter(|r| field(r, "stage_id") == stage_id)
        .map(|r| (field(r, "competitor_id"), r))
        .collect();

    // Who the start said never went (`start_checks`). Only consulted where no card was read:
    // somebody marked absent whose card then lands at the finish started after all.
    let not_started = not_started_at(request, &stage_id);
    let moved = moved_at_the_start(request, &stage_id);

    // Who crossed the line before whom, where the judge had to say (`finish_orders`).
    let judged: std::collections::HashMap<String, i64> = request
        .data
        .get("finish_orders")
        .iter()
        .filter(|o| field(o, "stage_id") == stage_id)
        .filter_map(|o| Some((field(o, "competitor_id"), o.get("order").and_then(integer)?)))
        .collect();

    let mut rows = Vec::new();
    for competitor in request.data.get("competitors") {
        let id = competitor.get("id").cloned().unwrap_or(Value::Null);
        // **The class this round was run in**: the one recorded when the entry changed class
        // after running it (`round_classes`, written by whoever moved them), else the entry's
        // own. Moved from M21 to M35 on Sunday morning, their Saturday is still an M21 run —
        // recomputed in M35 it won a class they never ran in.
        let category_id = competitor
            .get("round_classes")
            .and_then(|by| by.get(&stage_id))
            .filter(|c| !text(c).is_empty())
            .or_else(|| competitor.get("category_id"))
            .cloned()
            .unwrap_or(Value::Null);
        let ranked_in = overridden
            .get(&text(&id))
            .and_then(|stored| stored.get("category_id"))
            .map(text)
            .unwrap_or_else(|| text(&category_id));
        if !wanted(&ranked_in) {
            continue;
        }
        let row = |status: &str, extra: Value| -> Value {
            let mut row = json!({
                "stage_id": stage_id,
                "competitor_id": id,
                // The class they ran **this** stage in. Recorded on the result rather than
                // looked up later, because a competitor moved from M21 to M35 on day three
                // did not move the two days they had already run.
                "category_id": category_id,
                "status": status,
                "elapsed_seconds": Value::Null,
                "place": Value::Null,
            });
            if let (Some(row), Some(extra)) = (row.as_object_mut(), extra.as_object()) {
                for (key, value) in extra {
                    row.insert(key.clone(), value.clone());
                }
            }
            row
        };

        // Out of this round by decision, over the card and over a time typed in.
        let (out_of_it, seconds) = decided.get(&text(&id)).cloned().unwrap_or_default();
        if !out_of_it.is_empty() {
            rows.push(row(&out_of_it, json!({})));
            continue;
        }

        // Somebody has answered for this day already. Their document wins whole — including
        // the class it says the day was run in, which is the fact it was stored to record.
        if let Some(stored) = overridden.get(&text(&id)) {
            let mut kept = (*stored).clone();
            if let Some(object) = kept.as_object_mut() {
                object.insert("stage_id".to_owned(), json!(stage_id));
                object.insert("competitor_id".to_owned(), id.clone());
                object.entry("category_id").or_insert(category_id.clone());
                object.entry("status").or_insert(json!("OK"));
                object.entry("place").or_insert(Value::Null);
                object.insert("entered_by_hand".to_owned(), Value::Bool(true));
            }
            rows.push(kept);
            continue;
        }

        // Everything that could be theirs: what they have been given, and what their own card
        // claims where nobody has said otherwise — in a round they are not entered for, only
        // the first (`CardIndex::in_round`).
        let candidates = cards.in_round(competitor, &stage_id);
        // **Not entered for this round, and nothing of theirs in it**: no row — before the
        // entry's own status, which is about the rounds they run. Not a non-starter and not
        // out on the course: the round is not theirs, and the standings read the gap as
        // deliberate (`overall`).
        if !super::enters(competitor, &stage_id) && candidates.is_empty() {
            continue;
        }

        // A person's decision beats the card: somebody withdrawn before the start has no
        // time however many punches turn up on their stick. Set on the entry, so it holds
        // for the whole series — a retirement on day three is recorded as that day's result,
        // which is what the document above is for.
        let stated = trimmed(competitor, "status");
        if ["DNS", "DNF", "DSQ"].contains(&stated.as_str()) {
            rows.push(row(&stated, json!({})));
            continue;
        }

        let no_course = Course::default();
        let course = courses.get(&text(&category_id)).unwrap_or(&no_course);
        let drawn_variation = dealt.get(&text(&id)).map(String::as_str);
        let team_run = TeamRun { collects, began: legs.began.get(&text(&id)).copied() };

        // The minute the start sent them off at, where they came late; their own minute if
        // somebody gave them one — the runner sent off out of order; otherwise the one they
        // were drawn.
        let allocated = moved
            .get(&text(&id))
            .copied()
            .or_else(|| competitor.get("start_minute").and_then(integer))
            .or_else(|| start_minutes.get(&text(&id)));

        let mine = readouts_for(&candidates, &stage_id, &super::rounds_of(competitor, &stage_ids));
        if mine.is_empty() {
            // Nobody has read this card yet. Not a non-starter — at eleven in the morning it
            // is most of the field, out on the course — unless the start said so. When they
            // go, as seconds after midnight, so a board can tell "not started yet" from "out
            // there" and say when.
            let status = if not_started.contains(&text(&id)) { "DNS" } else { "RUNNING" };
            let start = team_run
                .began
                .or(allocated.map(|minute| zero + minute * 60))
                .map_or(Value::Null, |start| json!(start));
            rows.push(row(status, json!({ "start_seconds": start })));
            continue;
        }

        let adjust = Some(competitor.get("time_adjust_seconds").and_then(integer).unwrap_or(0) + seconds).filter(|s| *s != 0);
        let with_splits = splits_for(competitor);
        let no_credits = std::collections::HashSet::new();
        let excused = credits.get(&text(&id)).unwrap_or(&no_credits);
        let score =
            |readout: &Value| score_read(readout, course, drawn_variation, &team_run, excused, &void, allocated, zero, adjust, penalty, limit, &rules, with_splits);
        let Some(best) = choose_read(&mine, several, score) else {
            // Every read of this round was ignored by somebody, which leaves this competitor
            // exactly where they were before any of them: unaccounted for, and on the still
            // out list, which is where somebody will deal with it. Not a non-starter — the
            // desk did not say they never went out, only that none of these reads was theirs.
            rows.push(row("RUNNING", json!({})));
            continue;
        };
        // Out of competition (the entry's own status, or this round's `ooc_stage_ids`), or
        // finished with no timing: they ran and their splits are real, so the time is kept
        // and they are simply not ranked against the field. **Only a clean
        // run**: somebody out of competition who missed a control mispunched all the same, and
        // calling it "out of competition" hid that.
        let status = match (best.status, stated.as_str()) {
            ("OK", "NOTIME") => "NOTIME",
            ("OK", _) if super::out_of_competition(competitor, &stage_id) => "OOC",
            (own, _) => own,
        };
        let mut extra = best.extra;
        // What the *other* reads of this card in this round are, if there are any: replaced
        // by a later run, or waiting for somebody to say. Only this computation knows which,
        // because only it knows the round's option — see `crate::readouts`, which turns it
        // into the word on the log.
        if let Some(object) = extra.as_object_mut() {
            object.insert("several_runs".to_owned(), json!(several));
        }
        // **How each other read went on its own**, by read: a run that was fine but not the
        // best is "OK, but a better run counts" on the log, with its own time — and a run that
        // was not fine says what it was. Only where there are others; scored as this one was.
        if mine.len() > 1 {
            let chosen = field(&extra, "readout_id");
            let others: serde_json::Map<String, Value> = mine
                .iter()
                .filter(|r| field(r, "id") != chosen)
                .map(|r| {
                    let own = score(r);
                    (field(r, "id"), json!({ "status": own.status, "elapsed_seconds": own.extra.get("elapsed_seconds") }))
                })
                .collect();
            extra["other_reads"] = Value::Object(others);
        }
        rows.push(row(status, extra));
    }

    for row in rows.iter_mut() {
        if let Some(order) = judged.get(&field(row, "competitor_id")) {
            row["finish_order"] = json!(order);
        }
    }

    let mut by_class: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
    let unranked = super::teams::is_team_race(request) && request.setting_str("team_individual", "no") != "yes";
    for mut row in rank_rows(rows, "category_id", "elapsed_seconds") {
        // The place is the team's: a member has a time.
        if unranked {
            row["place"] = Value::Null;
        }
        by_class.entry(field(&row, "category_id")).or_default().push(row);
    }
    by_class
}

/// Who was drawn into a stage, has not been read, and whom nobody has accounted for.
///
/// The list an organiser needs before the courses can close, and the reason the times do not
/// call these people non-starters: at eleven in the morning that is most of the field.
///
/// **Per stage**, which is the difference from the single race's: a series holds every day's
/// start list in one collection, and a competitor is out on day three while being entirely
/// accounted for on days one and two.
///
/// Deliberately *not* filtered by the clock. A format has no clock, and the honest place to
/// decide "overdue" is where the current time is known — so every row carries the start minute
/// and the stage's zero time, and the caller does that arithmetic itself.
pub fn still_out(request: &Request<'_>) -> anyhow::Result<Vec<Value>> {
    let (stage, awaited) = awaited(request)?;
    let stage_id = field(stage, "id");
    let zero = zero_time(request, stage);
    let mut out: Vec<Value> = awaited
        .into_iter()
        // Never drawn into this stage, so not out on it. Somebody entered for four days of five
        // is not missing on the fifth.
        .filter_map(|(competitor, minute)| Some((competitor, minute?)))
        .map(|(competitor, minute)| {
            json!({
                "stage_id": stage_id,
                "competitor_id": competitor.get("id").cloned().unwrap_or(Value::Null),
                "name": competitor.get("name").cloned().unwrap_or(Value::Null),
                "category_id": super::splits::class_in(competitor, &stage_id),
                "club": trimmed(competitor, "club"),
                "si_card": field(competitor, "si_card"),
                "start_minute": minute,
                // The clock time they set off at, so the caller can subtract it from now without
                // knowing which stage's zero to count from.
                "start_seconds": zero + minute * 60,
            })
        })
        .collect();
    // Longest out first: the earliest start is the one somebody should be worried about.
    out.sort_by(|a, b| {
        let minute = |row: &Value| row.get("start_minute").and_then(integer).unwrap_or(i64::MAX);
        minute(a).cmp(&minute(b)).then_with(|| field(a, "name").cmp(&field(b, "name")))
    });
    Ok(out)
}

/// Everybody entered for the stage the input names whom no card and nobody has accounted for, and
/// the minute they start where it is known.
type Awaited<'a> = (&'a Value, Vec<(&'a Value, Option<i64>)>);
fn awaited<'a>(request: &'a Request<'_>) -> anyhow::Result<Awaited<'a>> {
    let stage_id = request.input_object().get("stage_id").map(text).unwrap_or_default();
    if stage_id.trim().is_empty() {
        anyhow::bail!("say which stage to look at");
    }
    let stages = ordered_stages(request);
    let Some(stage) = stages.iter().copied().find(|s| field(s, "id") == stage_id) else {
        anyhow::bail!("that stage is not part of this event");
    };

    let zero = zero_time(request, stage);
    let stage_ids = ordered_stage_ids(request);
    let start_minutes = StartMinutes::of(request.data.get("start_list"), &stage_id);

    let cards = CardIndex::new(request.readouts, crate::helpers::cards_tied_in(request, &stage_id));
    let not_started = not_started_at(request, &stage_id);
    let decided = decided(request, &stage_id);
    let legs = super::teams::legs_of(request, stage);
    let moved = moved_at_the_start(request, &stage_id);

    let mut out = Vec::new();
    for competitor in request.data.get("competitors") {
        // Anybody the organiser has already answered for is left out: a withdrawal, a
        // retirement reported at the finish, a disqualification. Those are answered questions.
        if !trimmed(competitor, "status").is_empty() {
            continue;
        }
        // A vacancy is a place held for a late entry, with no card to read and nobody to
        // send looking for.
        if matches!(competitor.get("vacant"), Some(Value::Bool(true)))
            || matches!(competitor.get("vacant"), Some(Value::String(v)) if v == "true")
        {
            continue;
        }
        let id = field(competitor, "id");
        // Marked absent at the start, or out of this round by decision: nobody goes looking.
        if not_started.contains(&id) || decided.get(&id).is_some_and(|(status, _)| !status.is_empty()) {
            continue;
        }
        // Not entered for this round, whatever an old draw still says about them.
        if !super::enters(competitor, &stage_id) {
            continue;
        }
        // A minute the start gave them first: somebody entered at the box with a card nobody
        // held has that and no row in the draw, and is out there all the same.
        let changed_over = legs.began.get(&id).map(|began| (began - zero).div_euclid(60));
        let minute = moved.get(&id).copied().or(changed_over).or_else(|| start_minutes.get(&id));

        let candidates = cards.in_round(competitor, &stage_id);
        if !readouts_for(&candidates, &stage_id, &super::rounds_of(competitor, &stage_ids)).is_empty() {
            continue;
        }

        out.push((competitor, minute));
    }
    Ok((stage, out))
}

/// **When the controls can be collected**: each control of the stage with the moment the last
/// runner who may still come to it is out of time, by their start and the time limit. `null` once
/// nobody is left who may. A plan before the race and a count of who is missing during it.
///
/// Like [`still_out`], it knows no clock: whether a moment has passed is the caller's to say, and a
/// moment passed with somebody still `out` is a runner to look for, not a control to fetch.
pub fn collect_controls(request: &Request<'_>) -> anyhow::Result<Value> {
    let (stage, awaited) = awaited(request)?;
    let stage_id = field(stage, "id");
    let Some(limit) = time_limit_seconds(request, stage) else {
        return Ok(json!({ "limit_seconds": null, "controls": [] }));
    };
    let zero = zero_time(request, stage);
    let relay = super::teams::form_of(request) == super::teams::RELAY;
    let start_minutes = StartMinutes::of(request.data.get("start_list"), &stage_id);
    let last_start = start_minutes.0.values().flatten().copied().max().unwrap_or(0);
    // Out of time by when; a relay's runner who waits for a changeover at the latest after as many
    // limits as there are legs up to theirs. Nobody can say it of a runner with no start time.
    let mut unknown = 0;
    let mut out: Vec<(i64, &Value)> = Vec::new();
    for (runner, minute) in awaited {
        match minute {
            Some(minute) => out.push((zero + minute * 60 + limit, runner)),
            None if relay => out.push((zero + last_start * 60 + limit * super::teams::place_of(runner).max(1), runner)),
            None => unknown += 1,
        }
    }
    let courses = courses_for_stage(request, &stage_id, &void_controls(stage));
    let on = |course: &Course| -> std::collections::BTreeSet<String> {
        course.variations().iter().flat_map(|code| course.written(code)).collect()
    };
    let mut controls: std::collections::BTreeMap<String, (Option<i64>, i64)> = Default::default();
    let by_class: std::collections::HashMap<&String, _> = courses.iter().map(|(class, course)| (class, on(course))).collect();
    for code in by_class.values().flatten() {
        controls.entry(code.clone()).or_default();
    }
    for (until, runner) in &out {
        for code in by_class.get(&super::splits::class_in(runner, &stage_id)).into_iter().flatten() {
            let (latest, count) = controls.entry(code.clone()).or_default();
            *latest = (*latest).max(Some(*until));
            *count += 1;
        }
    }
    let last = out.iter().max_by_key(|(until, _)| *until).map(|(until, runner)| {
        json!({ "until": until, "name": runner.get("name"), "category_id": super::splits::class_in(runner, &stage_id) })
    });
    Ok(json!({
        "limit_seconds": limit,
        "out": out.len(),
        "unknown": unknown,
        "last": last,
        "controls": controls.into_iter()
            .map(|(control, (until, out))| json!({ "control": control, "until": until, "out": out }))
            .collect::<Vec<_>>(),
    }))
}

/// [`still_out`] as the function answers it: the whole list, or with a `limit` the earliest
/// starters and how many there are in all. At eleven in the morning the list is most of the
/// field, and a screen of seven hundred names says no more than the count does.
pub fn still_out_limited(request: &Request<'_>) -> anyhow::Result<Value> {
    let mut rows = still_out(request)?;
    let Some(limit) = request.input_object().get("limit").and_then(Value::as_u64) else {
        return Ok(Value::Array(rows));
    };
    let total = rows.len();
    rows.truncate(limit as usize);
    Ok(json!({ "total": total, "rows": rows }))
}

/// The competitors the start marked as not starting this stage (`start_checks`, status
/// `dns`). A late start, marked after, replaces the DNS on the same document.
fn not_started_at(request: &Request<'_>, stage_id: &str) -> std::collections::HashSet<String> {
    request
        .data
        .get("start_checks")
        .iter()
        .filter(|c| field(c, "stage_id") == stage_id && field(c, "status") == "dns")
        .map(|c| field(c, "competitor_id"))
        .collect()
}

/// The start minutes the start gave runners who came late (`start_checks.start_minute`),
/// by competitor. This stage's alone: a late start on day one says nothing about day two,
/// which is why it is not the entry's own `start_minute`.
fn moved_at_the_start(
    request: &Request<'_>,
    stage_id: &str,
) -> std::collections::HashMap<String, i64> {
    request
        .data
        .get("start_checks")
        .iter()
        .filter(|c| field(c, "stage_id") == stage_id)
        .filter_map(|c| Some((field(c, "competitor_id"), c.get("start_minute").and_then(integer)?)))
        .collect()
}

/// Each round's results as somebody has already worked them out, by the round's id: its
/// classes' rows in order ([`stage_rows_by_class`]), legs or no legs.
pub type Known = std::sync::Arc<std::collections::HashMap<String, Vec<std::sync::Arc<Vec<Value>>>>>;

thread_local! {
    static KNOWN: std::cell::RefCell<Option<Known>> = const { std::cell::RefCell::new(None) };
}

/// Runs `work` with `rounds` there to be read by [`rows_without_legs`] instead of worked out
/// again. **The caller answers for them being the same race**: the results of exactly the
/// request `work` computes on — which is what a server's snapshot keeps beside its read log
/// (`reads::known_rounds`), one class brought up to date per card.
///
/// For the thread and for the length of `work`, because a format's functions take a
/// [`Request`] and nothing else, and a board asks for a round's rows several calls down.
pub fn knowing<T>(rounds: Option<Known>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Known>);
    impl Drop for Restore {
        fn drop(&mut self) {
            KNOWN.with(|known| *known.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(KNOWN.with(|known| known.replace(rounds)));
    work()
}

/// A round's rows with no legs on them — [`compute_stage_rows_splitting`] naming nobody —
/// from what is already known of the round ([`knowing`]) where there is anything.
///
/// What the standings and a board are made of. Worked out whole after every card it was two
/// fifths of a busy server's work on a race of several days, to move one class.
pub fn rows_without_legs(request: &Request<'_>, stage: &Value) -> Vec<Value> {
    let known = KNOWN.with(|known| known.borrow().as_ref().and_then(|rounds| rounds.get(&field(stage, "id")).cloned()));
    match known {
        Some(classes) => classes
            .iter()
            .flat_map(|rows| rows.iter())
            .map(|row| {
                let mut row = row.clone();
                if let Some(legs) = row.get_mut("splits") {
                    *legs = Value::Array(Vec::new());
                }
                row
            })
            .collect(),
        None => compute_stage_rows_splitting(request, stage, &|_| false),
    }
}

/// Every stage's rows, keyed by stage id.
///
/// The one place the standings, the chase and the public board get a day's times from, so
/// none of them can be looking at a different answer from the finish screen.
pub fn stage_times(request: &Request<'_>) -> std::collections::HashMap<String, Vec<Value>> {
    // No legs: the standings add times up and never read one.
    ordered_stages(request)
        .into_iter()
        .map(|stage| (field(stage, "id"), rows_without_legs(request, stage)))
        .collect()
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_rounds_corrections_fix_a_clock_rename_a_control_and_take_a_leg_off() {
        let stage = json!({
            "clock_offsets": ["31:-12", "START:+5", "nonsense"],
            "replacement_controls": ["32=132"],
            "neutralised_legs": ["33-34"],
        });
        let rules = PunchRules::of(&stage);
        let card = vec![
            json!({ "control": "START", "timestamp": 36_000 }),
            json!({ "control": "31", "timestamp": 36_112 }),
            json!({ "control": "132", "timestamp": 36_200 }),
            json!({ "control": "33", "timestamp": 36_300 }),
            json!({ "control": "34", "timestamp": 36_420 }),
            json!({ "control": "FINISH", "timestamp": 36_500 }),
        ];
        let fixed = rules.apply(&card);
        assert_eq!(fixed[0]["timestamp"], json!(36_005));
        assert_eq!(fixed[1]["timestamp"], json!(36_100));
        assert_eq!(fixed[2]["control"], json!("32"));
        assert_eq!(rules.neutralised_seconds(&fixed), 120);
        assert!(PunchRules::of(&json!({})).is_empty());
    }

    use super::*;
    use crate::{Collections, EventRef};
    use serde_json::Map;

    /// Day one at ten, day two at two o'clock — the shape of a same-day two-round race.
    fn stages() -> Vec<Value> {
        vec![
            json!({ "id": "s1", "name": "Stage 1", "day": 1, "zero_time": "10:00" }),
            json!({ "id": "s2", "name": "Stage 2", "day": 2, "zero_time": "14:00" }),
        ]
    }

    fn categories() -> Vec<Value> {
        vec![json!({ "id": "c1", "name": "M21" })]
    }

    /// One course per round, both run by the one class, both starting at box 31.
    fn courses() -> Vec<Value> {
        vec![
            json!({ "id": "k1", "stage_id": "s1", "name": "A1",
                    "controls": ["61", "62", "63"], "category_ids": ["c1"] }),
            json!({ "id": "k2", "stage_id": "s2", "name": "A2",
                    "controls": ["61", "62", "63"], "category_ids": ["c1"] }),
        ]
    }

    fn competitors() -> Vec<Value> {
        vec![json!({ "id": "p1", "name": "Anna", "category_id": "c1", "si_card": "1000" })]
    }

    /// Drawn at minute 0 of both rounds, so a missing start punch is timed from the round's
    /// own zero and the two answers are visibly different.
    fn start_list() -> Vec<Value> {
        vec![
            json!({ "stage_id": "s1", "competitor_id": "p1", "start_minute": 0 }),
            json!({ "stage_id": "s2", "competitor_id": "p1", "start_minute": 0 }),
        ]
    }

    /// A clean run: the card's own start, the three controls, the line.
    fn clean(start: i64, elapsed: i64) -> Value {
        json!({ "punches": [
            { "control": "START", "timestamp": start },
            { "control": "61", "timestamp": start + 100 },
            { "control": "62", "timestamp": start + 200 },
            { "control": "63", "timestamp": start + 300 },
            { "control": "FINISH", "timestamp": start + elapsed },
        ] })
    }

    fn read(id: &str, card: &str, stage: Option<&str>, mut punches: Value) -> Value {
        let object = punches.as_object_mut().expect("a readout is an object");
        object.insert("id".to_owned(), json!(id));
        object.insert("card_number".to_owned(), json!(card));
        if let Some(stage) = stage {
            object.insert("stage_id".to_owned(), json!(stage));
        }
        punches
    }

    struct Fixture {
        event: EventRef,
        config: Map<String, Value>,
        input: Value,
        data: Collections,
        readouts: Vec<Value>,
    }

    impl Fixture {
        fn new(readouts: Vec<Value>, extra: &[(&str, Vec<Value>)]) -> Self {
            let mut data = Collections::new();
            data.insert("stages", stages());
            data.insert("categories", categories());
            data.insert("competitors", competitors());
            data.insert("start_list", start_list());
            data.insert("courses", courses());
            for (name, docs) in extra {
                data.insert(*name, docs.clone());
            }
            Fixture {
                event: EventRef::default(),
                config: json!({ "zero_time": "10:00" }).as_object().unwrap().clone(),
                input: json!({}),
                data,
                readouts,
            }
        }

        fn request(&self) -> Request<'_> {
            Request {
                event: &self.event,
                config: &self.config,
                input: &self.input,
                data: &self.data,
                readouts: &self.readouts,
            }
        }

        fn round(&self, stage_id: &str) -> Value {
            let request = self.request();
            let stage = self
                .data
                .get("stages")
                .iter()
                .find(|s| field(s, "id") == stage_id)
                .expect("a stage by that id");
            compute_stage_rows(&request, stage)
                .into_iter()
                .next()
                .expect("one competitor, one row")
        }
    }

    // ----------------------------------------------------------------------------------
    // A card read into one round twice.
    //
    // Identical punches never get this far — the store recognises the same read held to the
    // station again and stores nothing — so two reads under one round are always two
    // different sets of punches, and which of them is the run is a question about the race.
    // ----------------------------------------------------------------------------------

    /// Two reads of one card in one round, the second faster, and `read_at` saying which
    /// came off the station first.
    fn read_twice() -> Vec<Value> {
        let mut first = read("r1", "1000", Some("s1"), clean(36_000, 600));
        first["read_at"] = json!("2026-08-30T10:20:00Z");
        let mut second = read("r2", "1000", Some("s1"), clean(36_000, 300));
        second["read_at"] = json!("2026-08-30T10:40:00Z");
        vec![first, second]
    }

    /// A round with `several_runs` set the way the argument says.
    fn twice_with(several: bool) -> Fixture {
        let mut fixture = Fixture::new(read_twice(), &[]);
        fixture.data.insert(
            "stages",
            vec![
                json!({ "id": "s1", "day": 1, "zero_time": "10:00", "several_runs": several }),
                json!({ "id": "s2", "day": 2, "zero_time": "14:00" }),
            ],
        );
        fixture
    }

    /// **The first read is the run, and a faster second one does not quietly become it.**
    ///
    /// The whole point of the option being off by default: a result on a wall does not
    /// change because a stick was held to the reader again an hour later. Ten minutes here
    /// rather than five, and the five-minute read is the one somebody has to ask about.
    #[test]
    fn an_ordinary_round_keeps_the_first_read_until_somebody_says_otherwise() {
        let row = twice_with(false).round("s1");
        assert_eq!(row["elapsed_seconds"], json!(600), "the first read, not the faster one");
        assert_eq!(row["readout_id"], json!("r1"));
        assert_eq!(row["several_runs"], json!(false), "so the log can say which word to use");
    }

    /// A round that really does have second runs ranks them and takes the best, which is
    /// what every round did before the option existed.
    #[test]
    fn a_round_with_second_runs_takes_the_better_of_them() {
        let row = twice_with(true).round("s1");
        assert_eq!(row["elapsed_seconds"], json!(300), "the better run");
        assert_eq!(row["readout_id"], json!("r2"));
    }

    /// Somebody chose the second read. That beats the round's rule, which is what choosing
    /// means — and it is how a partial first read gets replaced.
    #[test]
    fn a_read_somebody_chose_beats_the_rounds_own_rule() {
        let mut fixture = twice_with(false);
        fixture.readouts[1]["in_results"] = json!(true);
        let row = fixture.round("s1");
        assert_eq!(row["elapsed_seconds"], json!(300));
        assert_eq!(row["readout_id"], json!("r2"));
    }

    /// An ignored read is not a candidate, whatever the round would have made of it.
    #[test]
    fn an_ignored_read_is_not_a_candidate() {
        let mut fixture = twice_with(true);
        // The better one, so the round would certainly have taken it.
        fixture.readouts[1]["in_results"] = json!(false);
        let row = fixture.round("s1");
        assert_eq!(row["elapsed_seconds"], json!(600), "the one that was left");
        assert_eq!(row["readout_id"], json!("r1"));
    }

    /// Every read ignored leaves the competitor exactly where they were before any of them:
    /// unaccounted for, and on the still-out list. Not a non-starter — nobody said that.
    #[test]
    fn ignoring_every_read_is_not_a_non_starter() {
        let mut fixture = twice_with(false);
        fixture.readouts[0]["in_results"] = json!(false);
        fixture.readouts[1]["in_results"] = json!(false);
        let row = fixture.round("s1");
        assert_eq!(row["status"], json!("RUNNING"));
        assert_eq!(row["elapsed_seconds"], Value::Null);
    }

    /// A read stored before `read_at` existed is older than one recorded since, which is
    /// what it is — and two of them still order the same way twice running.
    #[test]
    fn a_read_from_before_the_stamp_is_the_older_one() {
        let mut fixture = twice_with(false);
        fixture.readouts[1].as_object_mut().unwrap().remove("read_at");
        let row = fixture.round("s1");
        assert_eq!(row["readout_id"], json!("r2"), "the unstamped read came first");
    }

    // ----------------------------------------------------------------------------------
    // A round's own options.
    //
    // The rule everything in this rework rests on: **the round is asked first and the event
    // is what it falls back to**, so an event created before any of these existed computes
    // exactly what it always did.
    // ----------------------------------------------------------------------------------

    /// A request whose event answers one way and whose two rounds disagree with it.
    fn with_options(round_two: Value) -> Fixture {
        let mut fixture = Fixture::new(vec![], &[]);
        fixture.config = json!({ "zero_time": "10:00", "penalty_seconds": 15 })
            .as_object()
            .unwrap()
            .clone();
        let mut stages = stages();
        stages[1] = round_two;
        fixture.data.insert("stages", stages);
        fixture
    }

    #[test]
    fn a_round_without_an_option_takes_the_events_answer() {
        let fixture = with_options(json!({ "id": "s2", "day": 2 }));
        let request = fixture.request();
        let round = fixture.data.get("stages")[1].clone();
        assert_eq!(penalty_seconds(&request, &round), 15, "the event's, because it has none");
    }

    #[test]
    fn a_round_with_one_overrules_the_event() {
        let fixture = with_options(json!({ "id": "s2", "day": 2, "penalty_seconds": 30 }));
        let request = fixture.request();
        let round = fixture.data.get("stages")[1].clone();
        assert_eq!(penalty_seconds(&request, &round), 30);
    }

    /// A grid's text box writes `""` for a cleared cell, and an empty string is not an answer
    /// — it is somebody having taken the answer away, which means "do what the event does".
    #[test]
    fn a_cleared_option_falls_back_rather_than_meaning_nothing() {
        let fixture = with_options(json!({ "id": "s2", "day": 2, "penalty_seconds": "" }));
        let request = fixture.request();
        let round = fixture.data.get("stages")[1].clone();
        assert_eq!(penalty_seconds(&request, &round), 15);
    }

    /// Zero is an answer, and it is the ordinary race: a wrong control is a mispunch.
    #[test]
    fn zero_is_an_answer_and_it_means_the_run_does_not_place() {
        let fixture = with_options(json!({ "id": "s2", "day": 2, "penalty_seconds": 0 }));
        let request = fixture.request();
        let round = fixture.data.get("stages")[1].clone();
        assert_eq!(penalty_seconds(&request, &round), 0);
    }

    /// Counting is what a round does, so saying nothing is saying yes.
    #[test]
    fn a_round_counts_unless_it_says_otherwise() {
        let fixture = with_options(json!({ "id": "s2", "day": 2 }));
        let request = fixture.request();
        let stages = fixture.data.get("stages").to_vec();
        assert!(counts(&request, &stages[1]));
        assert!(!counts(&request, &json!({ "id": "s3", "counts": false })));
        // The grid's boolean editor may commit either.
        assert!(!counts(&request, &json!({ "id": "s3", "counts": "false" })));
    }

    #[test]
    fn where_a_round_starts_from_carries_the_round_it_leans_on() {
        let fixture = with_options(json!({ "id": "s2", "day": 2 }));
        let request = fixture.request();
        let plain = json!({ "id": "s3" });
        assert_eq!(starts_from(&request, &plain), (STARTS_OWN.to_owned(), None));

        let chasing = json!({ "id": "s3", "starts_from": "chase" });
        assert_eq!(starts_from(&request, &chasing), (STARTS_CHASE.to_owned(), None));

        // The one that carries a name: the best qualifier starts last in *that* round.
        let seeded = json!({ "id": "s3", "starts_from": "seeded:s1" });
        assert_eq!(
            starts_from(&request, &seeded),
            (STARTS_SEEDED.to_owned(), Some("s1".to_owned()))
        );
    }

    /// A round that charges: the wrong controls cost seconds and the runner still finishes.
    #[test]
    fn a_charging_round_puts_the_seconds_on_the_clock_instead_of_the_race() {
        let mut fixture = Fixture::new(vec![], &[]);
        // The course is 61 62 63; this card takes 99 between the first two, which is one
        // charged wrong control, and then finishes the course properly.
        let card = json!({ "punches": [
            { "control": "START", "timestamp": 10 * 3600 },
            { "control": "61", "timestamp": 10 * 3600 + 100 },
            { "control": "99", "timestamp": 10 * 3600 + 150 },
            { "control": "62", "timestamp": 10 * 3600 + 200 },
            { "control": "63", "timestamp": 10 * 3600 + 300 },
            { "control": "FINISH", "timestamp": 10 * 3600 + 400 },
        ] });
        fixture.readouts = vec![read("r1", "1000", Some("s1"), card)];

        // The ordinary race first: a wrong control is not a mispunch, because the course was
        // completed — it simply costs nothing.
        let plain = fixture.round("s1");
        assert_eq!(plain["status"], json!("OK"));
        assert_eq!(plain["elapsed_seconds"], json!(400));
        assert_eq!(plain.get("penalties"), None, "an ordinary stage has no penalties column");

        // The same card in a round that charges thirty seconds.
        let mut stages = stages();
        stages[0] = json!({ "id": "s1", "name": "Final", "day": 1, "zero_time": "10:00",
                            "penalty_seconds": 30 });
        fixture.data.insert("stages", stages);
        let charged = fixture.round("s1");
        assert_eq!(charged["status"], json!("OK"), "they finished; it cost them");
        assert_eq!(charged["elapsed_seconds"], json!(430));
        assert_eq!(charged["penalties"], json!(1));
        assert_eq!(charged["penalty_seconds"], json!(30));
    }

    /// The rule that stops a punishing course being shortened on purpose.
    #[test]
    fn a_control_never_punched_is_a_mispunch_even_where_the_round_charges() {
        let mut fixture = Fixture::new(vec![], &[]);
        let card = json!({ "punches": [
            { "control": "START", "timestamp": 10 * 3600 },
            { "control": "61", "timestamp": 10 * 3600 + 100 },
            { "control": "63", "timestamp": 10 * 3600 + 300 },
            { "control": "FINISH", "timestamp": 10 * 3600 + 400 },
        ] });
        fixture.readouts = vec![read("r1", "1000", Some("s1"), card)];
        let mut stages = stages();
        stages[0] = json!({ "id": "s1", "name": "Final", "day": 1, "zero_time": "10:00",
                            "penalty_seconds": 30 });
        fixture.data.insert("stages", stages);

        let row = fixture.round("s1");
        assert_eq!(row["status"], json!("MP"), "62 was never punched, and seconds do not buy it");
    }

    /// The standings' order is the rounds' order, not the day's.
    ///
    /// Its own test because `counting_stages` was a *second* implementation of this sort and
    /// was found separately: it decides the order the days are summed in and the order of the
    /// day-by-day columns on the board, so two rounds of one afternoon came out in whichever
    /// order the store held them while every other screen had them right.
    #[test]
    fn the_standings_sum_the_rounds_in_the_order_they_are_run() {
        let stages = vec![
            json!({ "id": "afternoon", "day": 1, "zero_time": "14:00" }),
            json!({ "id": "morning", "day": 1, "zero_time": "10:00" }),
            json!({ "id": "training", "day": 1, "zero_time": "08:00", "counts": false }),
        ];
        let ids: Vec<String> = super::super::overall::counting_stages(&stages)
            .into_iter()
            .map(|s| field(s, "id"))
            .collect();
        assert_eq!(ids, vec!["morning", "afternoon"], "by the hour, and the training day is out");
    }

    /// Two rounds on one afternoon are told apart by the hour they start, not by the day
    /// they share — and the order matters beyond display, because a card read naming no
    /// round is filed by its position in this list.
    #[test]
    fn rounds_on_one_day_are_ordered_by_the_hour_they_start() {
        let mut fixture = Fixture::new(vec![], &[]);
        fixture.data.insert(
            "stages",
            vec![
                json!({ "id": "afternoon", "day": 1, "zero_time": "14:00" }),
                json!({ "id": "morning", "day": 1, "zero_time": "10:00" }),
                json!({ "id": "day2", "day": 2, "zero_time": "09:00" }),
            ],
        );
        let request = fixture.request();
        assert_eq!(ordered_stage_ids(&request), vec!["morning", "afternoon", "day2"]);
    }

    /// A round with no hour of its own sorts after the ones that have one, and two rounds
    /// that agree on everything still have an order rather than whichever came back first.
    #[test]
    fn an_hourless_round_and_a_tie_still_have_one_order() {
        let mut fixture = Fixture::new(vec![], &[]);
        fixture.data.insert(
            "stages",
            vec![
                json!({ "id": "b", "day": 1 }),
                json!({ "id": "a", "day": 1 }),
                json!({ "id": "timed", "day": 1, "zero_time": "10:00" }),
            ],
        );
        let request = fixture.request();
        assert_eq!(ordered_stage_ids(&request), vec!["timed", "a", "b"]);
    }

    /// **Each round is timed from its own zero time.** The one thing a series could not do
    /// before there was a zero time per stage: an afternoon round measured from the morning's
    /// zero comes out four hours long, and every row of it looks like a plausible disaster.
    #[test]
    fn each_round_is_timed_from_its_own_zero_time() {
        let fixture = Fixture::new(
            vec![
                read("r1", "1000", Some("s1"), clean(10 * 3600, 400)),
                read("r2", "1000", Some("s2"), clean(14 * 3600, 500)),
            ],
            &[],
        );

        let first = fixture.round("s1");
        assert_eq!(field(&first, "status"), "OK");
        assert_eq!(first["elapsed_seconds"], json!(400));

        let second = fixture.round("s2");
        assert_eq!(field(&second, "status"), "OK");
        assert_eq!(second["elapsed_seconds"], json!(500));
    }

    /// An entry's start: the card's START, then its own or drawn minute, then the zero time.
    #[test]
    fn an_entry_starts_by_its_card_then_its_minute_then_the_zero_time() {
        let mut fixture = Fixture::new(
            vec![
                read("r1", "1000", Some("s1"), clean(10 * 3600 + 125, 400)),
                read("r2", "2000", Some("s1"), clean(10 * 3600 - 30, 400)),
                read("r3", "3000", Some("s1"), clean(10 * 3600 + 600, 400)),
            ],
            &[],
        );
        fixture.data.insert(
            "start_list",
            vec![
                json!({ "stage_id": "s1", "competitor_id": "p1", "start_minute": 3 }),
                json!({ "stage_id": "s1", "competitor_id": "p2", "start_minute": 7 }),
                json!({ "stage_id": "s1", "competitor_id": "p3", "start_minute": 7 }),
            ],
        );
        let mut categories = fixture.data.get("categories").to_vec();
        categories.push(json!({ "id": "free", "name": "Open", "free_start": true }));
        fixture.data.insert("categories", categories);
        let request = fixture.request();
        let stage = ordered_stages(&request)[0];
        let mut rows = vec![
            json!({ "id": "p1", "si_card": "1000" }),
            json!({ "id": "p2" }),
            json!({ "id": "p3", "start_minute": 12 }),
            json!({ "id": "p4" }),
            // Punched the start half a minute before the zero time.
            json!({ "id": "p5", "si_card": "2000" }),
            // A free start: no time until the card is read, then the card's.
            json!({ "id": "p6", "category_id": "free" }),
            json!({ "id": "p7", "category_id": "free", "si_card": "3000" }),
        ];
        fill_start_seconds(&request, stage, &mut rows);
        let starts: Vec<Option<i64>> =
            rows.iter().map(|r| r["start_offset_seconds"].as_i64()).collect();
        assert_eq!(starts, [Some(125), Some(420), Some(720), Some(0), Some(-30), None, Some(600)]);
    }

    /// The entry list carries how their run in the round went, and the read behind it.
    #[test]
    fn an_entry_carries_its_run_in_the_round() {
        use crate::Format;
        let fixture = Fixture::new(vec![read("r1", "1000", Some("s1"), clean(10 * 3600, 400))], &[]);
        let request = fixture.request();
        let mut rows: Vec<Value> = request.data.get("competitors").to_vec();
        super::super::Multiday.annotate_rows("competitors", &request, &mut rows).unwrap();
        assert_eq!(field(&rows[0], "run_status"), "OK");
        assert_eq!(rows[0]["run_seconds"], json!(400));
        assert_eq!(field(&rows[0], "run_readout_id"), "r1");
        assert_eq!(field(&rows[0], "run_card"), "1000");
    }

    /// The overall is the two rounds added together, and exists only once both are run.
    #[test]
    fn the_overall_is_the_sum_of_the_two_rounds() {
        let fixture = Fixture::new(
            vec![
                read("r1", "1000", Some("s1"), clean(10 * 3600, 400)),
                read("r2", "1000", Some("s2"), clean(14 * 3600, 500)),
            ],
            &[],
        );
        let rows = super::super::overall::compute_overall(&fixture.request());
        assert_eq!(field(&rows[0], "status"), "OK");
        assert_eq!(rows[0]["total_seconds"], json!(900));
        assert_eq!(rows[0]["place"], json!(1));
    }

    /// A run in each round, the second of them charging for a wrong control.
    fn two_rounds_one_charging() -> Fixture {
        let mut fixture = Fixture::new(
            vec![
                read("r1", "1000", Some("s1"), clean(10 * 3600, 400)),
                // 99 between the first two controls: one charged wrong control, +30s.
                read(
                    "r2",
                    "1000",
                    Some("s2"),
                    json!({ "punches": [
                        { "control": "START", "timestamp": 14 * 3600 },
                        { "control": "61", "timestamp": 14 * 3600 + 100 },
                        { "control": "99", "timestamp": 14 * 3600 + 150 },
                        { "control": "62", "timestamp": 14 * 3600 + 200 },
                        { "control": "63", "timestamp": 14 * 3600 + 300 },
                        { "control": "FINISH", "timestamp": 14 * 3600 + 470 },
                    ] }),
                ),
            ],
            &[],
        );
        let mut stages = stages();
        stages[1] = json!({ "id": "s2", "name": "Final", "day": 2, "zero_time": "14:00",
                            "penalty_seconds": 30 });
        fixture.data.insert("stages", stages);
        fixture
    }

    fn overall_with(fixture: &Fixture, config: Value) -> Vec<Value> {
        let mut fixture = Fixture {
            event: fixture.event.clone(),
            config: fixture.config.clone(),
            input: fixture.input.clone(),
            data: fixture.data.clone(),
            readouts: fixture.readouts.clone(),
        };
        for (key, value) in config.as_object().expect("an object") {
            fixture.config.insert(key.clone(), value.clone());
        }
        super::super::overall::compute_overall(&fixture.request())
    }

    /// The winner's time is 100 in every round, so a short round weighs what a long one does: the
    /// order by percentages may not be the order by time.
    #[test]
    fn percentages_weigh_every_round_the_same() {
        let mut fixture = two_rounds_one_charging();
        fixture.data.insert(
            "competitors",
            vec![
                json!({ "id": "a", "name": "A", "category_id": "f21", "si_card": "1" }),
                json!({ "id": "b", "name": "B", "category_id": "f21", "si_card": "2" }),
            ],
        );
        fixture.readouts.clear();
        let day = |who: &str, stage: &str, seconds: i64| {
            json!({ "id": format!("{stage}-{who}"), "stage_id": stage, "competitor_id": who,
                    "category_id": "f21", "status": "OK", "elapsed_seconds": seconds })
        };
        // A wins the sprint by a fifth and loses the long race by a tenth.
        fixture.data.insert(
            "stage_results",
            vec![day("a", "s1", 500), day("b", "s1", 600), day("a", "s2", 5500), day("b", "s2", 5000)],
        );
        let by = |method: &str| {
            let rows = overall_with(&fixture, json!({ "overall": method }));
            rows.iter().map(|r| (field(r, "competitor_id"), r["total_percent"].as_f64())).collect::<Vec<_>>()
        };
        assert_eq!(by("sum")[0].0, "b");
        assert_eq!(by("percent"), [("a".to_owned(), Some(210.0)), ("b".to_owned(), Some(220.0))]);
    }

    /// A competition with no overall says so by having none, rather than by a table of
    /// everybody with no time in it.
    #[test]
    fn a_competition_with_no_overall_has_none() {
        let fixture = two_rounds_one_charging();
        assert!(overall_with(&fixture, json!({ "overall": "none" })).is_empty());
    }

    /// The qualification-and-final shape: the earlier round only leads to the last one.
    #[test]
    fn the_last_round_can_be_the_whole_result() {
        let fixture = two_rounds_one_charging();
        let summed = overall_with(&fixture, json!({ "overall": "sum" }));
        let last = overall_with(&fixture, json!({ "overall": "last" }));
        assert_eq!(summed[0]["total_seconds"], json!(400 + 500), "both stages added up");
        assert_eq!(last[0]["total_seconds"], json!(500), "the final alone, penalty included");
        assert_eq!(last[0]["stages_counted"], json!(1));
    }

    /// Both halves of the rule: the competition has to want the column, and a round has to
    /// have charged for there to be one.
    #[test]
    fn penalties_reach_the_overall_only_where_a_round_charges_and_it_is_wanted() {
        let fixture = two_rounds_one_charging();
        let on = overall_with(&fixture, json!({ "overall_penalties": true }));
        assert_eq!(on[0]["penalties"], json!(1), "the final's one wrong control");

        let off = overall_with(&fixture, json!({ "overall_penalties": false }));
        assert_eq!(off[0].get("penalties"), None);

        // A series where nothing charges shows no column rather than a column of zeroes.
        let plain = Fixture::new(
            vec![
                read("r1", "1000", Some("s1"), clean(10 * 3600, 400)),
                read("r2", "1000", Some("s2"), clean(14 * 3600, 500)),
            ],
            &[],
        );
        assert_eq!(overall_with(&plain, json!({}))[0].get("penalties"), None);
    }

    /// One round run and the other not is somebody still in the event, not last in it.
    #[test]
    fn one_round_run_is_no_overall_time_yet() {
        let fixture =
            Fixture::new(vec![read("r1", "1000", Some("s1"), clean(10 * 3600, 400))], &[]);
        let rows = super::super::overall::compute_overall(&fixture.request());
        assert_eq!(field(&rows[0], "status"), "INCOMPLETE");
        assert!(rows[0]["total_seconds"].is_null());

        // And the round nobody has read is a runner still out, not a non-starter — at the
        // interval that is the whole second half of the field.
        assert_eq!(field(&fixture.round("s2"), "status"), "RUNNING");
    }

    /// **A read stamped with round two is never round one's**, whatever position it falls in.
    ///
    /// The mixed case that cost the mikrosprint a race: with only one read on the card, round
    /// one finds nothing stamped, falls back to position 0 of the card's runs — and scores the
    /// very same run a second time, in a round the desk has just said did not happen yet.
    #[test]
    fn a_read_stamped_with_the_second_round_does_not_also_score_the_first() {
        let fixture =
            Fixture::new(vec![read("r2", "1000", Some("s2"), clean(14 * 3600, 500))], &[]);
        assert_eq!(field(&fixture.round("s1"), "status"), "RUNNING");
        assert_eq!(fixture.round("s2")["elapsed_seconds"], json!(500));
    }

    /// The reads taken before anybody picked a round still land, by their position on the
    /// card. That is the first few minutes of every morning: the reader is listening before
    /// the desk has chosen.
    #[test]
    fn unstamped_reads_take_the_round_their_position_implies() {
        let fixture = Fixture::new(
            vec![
                read("r2", "1000", None, clean(14 * 3600, 500)),
                read("r1", "1000", None, clean(10 * 3600, 400)),
            ],
            &[],
        );
        // Ordered by the card's own start punch, not by the order they arrived.
        assert_eq!(fixture.round("s1")["elapsed_seconds"], json!(400));
        assert_eq!(fixture.round("s2")["elapsed_seconds"], json!(500));
    }

    /// A `courses` row replaces the class's own list for that stage, and only that stage.
    #[test]
    fn a_stage_may_run_a_course_of_its_own() {
        let mut punches = clean(14 * 3600, 500);
        // Round two's course is 71 72; the card carries them instead of 61 62 63.
        punches["punches"] = json!([
            { "control": "START", "timestamp": 14 * 3600 },
            { "control": "71", "timestamp": 14 * 3600 + 100 },
            { "control": "72", "timestamp": 14 * 3600 + 200 },
            { "control": "FINISH", "timestamp": 14 * 3600 + 500 },
        ]);
        let fixture = Fixture::new(
            vec![
                read("r1", "1000", Some("s1"), clean(10 * 3600, 400)),
                read("r2", "1000", Some("s2"), punches),
            ],
            &[(
                "courses",
                vec![
                    json!({ "id": "k1", "stage_id": "s1", "name": "A1",
                            "controls": ["61", "62", "63"], "category_ids": ["c1"] }),
                    json!({ "id": "k2", "stage_id": "s2", "name": "B2",
                            "controls": ["71", "72"], "category_ids": ["c1"] }),
                ],
            )],
        );
        assert_eq!(field(&fixture.round("s1"), "status"), "OK", "stage one keeps the class course");
        assert_eq!(field(&fixture.round("s2"), "status"), "OK");
        assert_eq!(fixture.round("s2")["elapsed_seconds"], json!(500));
    }

    /// No start punch: timed from the drawn minute counted off **this** round's zero.
    #[test]
    fn a_card_with_no_start_punch_is_timed_from_the_rounds_own_zero() {
        let mut punches = clean(14 * 3600, 500);
        punches["punches"] = json!([
            { "control": "61", "timestamp": 14 * 3600 + 100 },
            { "control": "62", "timestamp": 14 * 3600 + 200 },
            { "control": "63", "timestamp": 14 * 3600 + 300 },
            { "control": "FINISH", "timestamp": 14 * 3600 + 500 },
        ]);
        let fixture = Fixture::new(vec![read("r2", "1000", Some("s2"), punches)], &[]);
        let row = fixture.round("s2");
        assert_eq!(field(&row, "status"), "OK");
        // 14:00 plus start minute 0. From the event's zero of ten o'clock it would be 14900.
        assert_eq!(row["elapsed_seconds"], json!(500));
    }

    /// A missed control is a mispunch with its legs and its running time, not a bare verdict.
    #[test]
    fn a_missed_control_is_a_mispunch_that_still_says_what_happened() {
        let mut punches = clean(10 * 3600, 400);
        punches["punches"] = json!([
            { "control": "START", "timestamp": 10 * 3600 },
            { "control": "61", "timestamp": 10 * 3600 + 100 },
            { "control": "63", "timestamp": 10 * 3600 + 300 },
            { "control": "FINISH", "timestamp": 10 * 3600 + 400 },
        ]);
        let fixture = Fixture::new(vec![read("r1", "1000", Some("s1"), punches)], &[]);
        let row = fixture.round("s1");
        assert_eq!(field(&row, "status"), "MP");
        assert!(row["elapsed_seconds"].is_null(), "a mispunch has no time to rank");
        assert_eq!(row["running_seconds"], json!(400));
        assert!(
            row["splits"].as_array().is_some_and(|legs| !legs.is_empty()),
            "the runner who missed a control is the one who needs the legs"
        );
    }

    /// **A stored result wins.** It is how a round run somewhere else arrives, and it is a
    /// person's decision in the same sense a hand-set status is.
    #[test]
    fn a_result_entered_by_hand_beats_the_cards() {
        let fixture = Fixture::new(
            vec![read("r1", "1000", Some("s1"), clean(10 * 3600, 400))],
            &[(
                "stage_results",
                vec![json!({
                    "id": "x1",
                    "stage_id": "s1",
                    "competitor_id": "p1",
                    "category_id": "c1",
                    "status": "OK",
                    "elapsed_seconds": 999,
                })],
            )],
        );
        let row = fixture.round("s1");
        assert_eq!(row["elapsed_seconds"], json!(999));
        assert_eq!(row["entered_by_hand"], json!(true));
    }

    /// **Who is still out, per stage.** A competitor is out on round two while being entirely
    /// accounted for on round one, and a series holds both start lists in one collection — so
    /// a list that did not filter by stage would call everybody missing all afternoon.
    #[test]
    fn still_out_is_asked_of_one_stage() {
        let fixture =
            Fixture::new(vec![read("r1", "1000", Some("s1"), clean(10 * 3600, 400))], &[]);
        let input = json!({ "stage_id": "s1" });
        let request = Request { input: &input, ..fixture.request() };
        assert!(still_out(&request).unwrap().is_empty(), "stage one has been read");

        let input = json!({ "stage_id": "s2" });
        let request = Request { input: &input, ..fixture.request() };
        let waiting = still_out(&request).unwrap();
        assert_eq!(waiting.len(), 1);
        // The clock time they set off at, off round two's own zero — the caller has no way to
        // know which stage's zero to count a start minute from.
        assert_eq!(waiting[0]["start_seconds"], json!(14 * 3600));

        let input = json!({ "stage_id": "s2", "limit": 0 });
        let request = Request { input: &input, ..fixture.request() };
        assert_eq!(
            still_out_limited(&request).unwrap(),
            json!({ "total": 1, "rows": [] }),
            "a limit keeps the count of everybody it leaves off"
        );
    }

    /// Somebody the organiser has already answered for is not on the list. A withdrawal is a
    /// question with an answer, and a list that keeps reporting it is a list nobody reads.
    #[test]
    fn a_withdrawal_is_not_somebody_to_go_looking_for() {
        let mut fixture = Fixture::new(vec![], &[]);
        fixture
            .data
            .insert("competitors", vec![json!({
                "id": "p1", "name": "Anna", "category_id": "c1",
                "si_card": "1000", "status": "DNS",
            })]);
        let input = json!({ "stage_id": "s1" });
        let request = Request { input: &input, ..fixture.request() };
        assert!(still_out(&request).unwrap().is_empty());
    }

    /// **Absent at the start.** Marked DNS by the start check and never read: that stage's
    /// result is DNS, and the finish stops waiting for them. A card read after all wins —
    /// they started without being ticked off.
    #[test]
    fn a_runner_absent_at_the_start_did_not_start() {
        let absent = json!({ "id": "s1-p1", "stage_id": "s1", "competitor_id": "p1", "status": "dns" });
        let fixture = Fixture::new(vec![], &[("start_checks", vec![absent.clone()])]);
        assert_eq!(fixture.round("s1")["status"], json!("DNS"));
        assert_eq!(fixture.round("s2")["status"], json!("RUNNING"), "only the stage it was said of");
        let input = json!({ "stage_id": "s1" });
        let request = Request { input: &input, ..fixture.request() };
        assert!(still_out(&request).unwrap().is_empty());

        let read_anyway = Fixture::new(
            vec![read("r1", "1000", Some("s1"), clean(10 * 3600, 400))],
            &[("start_checks", vec![absent])],
        );
        assert_eq!(read_anyway.round("s1")["status"], json!("OK"));

        let late = json!({ "id": "s1-p1", "stage_id": "s1", "competitor_id": "p1", "status": "late" });
        let fixture = Fixture::new(vec![], &[("start_checks", vec![late])]);
        assert_eq!(fixture.round("s1")["status"], json!("RUNNING"));
    }

    /// **Sent off late.** The start's minute for a late runner times their run on that
    /// stage, where the card has no start punch of its own — and that stage alone.
    #[test]
    fn a_late_start_is_timed_from_the_minute_the_start_gave() {
        let punches = json!({ "punches": [
            { "control": "61", "timestamp": 10 * 3600 + 400 },
            { "control": "62", "timestamp": 10 * 3600 + 500 },
            { "control": "63", "timestamp": 10 * 3600 + 600 },
            { "control": "FINISH", "timestamp": 10 * 3600 + 900 },
        ] });
        let late = json!({
            "id": "s1-p1", "stage_id": "s1", "competitor_id": "p1",
            "status": "late", "start_minute": 5,
        });
        let fixture = Fixture::new(
            vec![read("r1", "1000", Some("s1"), punches.clone())],
            &[("start_checks", vec![late])],
        );
        assert_eq!(fixture.round("s1")["elapsed_seconds"], json!(600));
        let on_time = Fixture::new(vec![read("r1", "1000", Some("s1"), punches)], &[]);
        assert_eq!(on_time.round("s1")["elapsed_seconds"], json!(900));
    }

    /// A vacancy is drawn like an entry and never read: nobody is out on it.
    #[test]
    fn a_vacancy_is_not_out_on_the_course() {
        let mut fixture = Fixture::new(vec![], &[]);
        fixture
            .data
            .insert("competitors", vec![json!({
                "id": "p1", "category_id": "c1", "vacant": true,
            })]);
        let input = json!({ "stage_id": "s1" });
        let request = Request { input: &input, ..fixture.request() };
        assert!(still_out(&request).unwrap().is_empty());
    }

    /// **A class is on a course, or it is on none.** No course for this round means no card
    /// can be read against it, rather than an empty course every card completes.
    #[test]
    fn a_class_on_no_course_this_round_has_none() {
        let courses = courses();
        assert!(course_for(&courses, "s1", "c1").is_some());
        assert!(course_for(&courses, "s1", "c9").is_none(), "a class nobody ticked");
        assert!(course_for(&courses, "s9", "c1").is_none(), "a stage with no course");
    }

    /// **The first code of a course is a control**, and there is no start among them. A course
    /// used to lead with its start box by convention and the reader dropped one entry, so a
    /// course typed without one lost a control and the whole class mispunched.
    #[test]
    fn the_first_code_of_a_course_is_a_control() {
        let controls = course_for(&courses(), "s1", "c1").expect("a course");
        assert_eq!(controls, ["61", "62", "63"]);
    }

    /// The clock starts at the card's own START, which is a mark of its own kind and never a
    /// code on the course — so it is not a leg either.
    #[test]
    fn the_clock_starts_at_the_cards_own_start_and_that_is_not_a_leg() {
        let fixture =
            Fixture::new(vec![read("r1", "1000", Some("s1"), clean(10 * 3600, 400))], &[]);
        let row = fixture.round("s1");
        assert_eq!(field(&row, "status"), "OK");
        assert_eq!(row["elapsed_seconds"], json!(400));
        let legs = row["splits"].as_array().expect("legs");
        assert_eq!(legs.len(), 4, "three controls and the run-in");
    }

    /// Where cards are not tied to runners, the number on a card answers nothing: the run is
    /// nobody's until somebody says whose — and then it is theirs, whatever the number.
    #[test]
    fn untied_cards_wait_for_somebody_to_say_whose_run_it_was() {
        let read = |assigned: Option<&str>| {
            let mut read = json!({
                "id": "r", "card_number": "1000", "stage_id": "s1",
                "punches": [
                    { "control": "61", "timestamp": 10 * 3600 + 100 },
                    { "control": "62", "timestamp": 10 * 3600 + 200 },
                    { "control": "63", "timestamp": 10 * 3600 + 300 },
                    { "control": "FINISH", "timestamp": 10 * 3600 + 450 },
                ],
            });
            if let Some(id) = assigned {
                read["competitor_id"] = json!(id);
            }
            read
        };
        let mut fixture = Fixture::new(vec![read(None)], &[]);
        fixture.data.insert(
            "courses",
            vec![json!({ "id": "k1", "stage_id": "s1", "name": "A1",
                         "controls": ["61", "62", "63"], "category_ids": ["c1"] })],
        );
        assert_eq!(field(&fixture.round("s1"), "status"), "OK", "tied, the card finds its runner");

        fixture.config.insert("cards_tied".into(), json!(false));
        assert_ne!(field(&fixture.round("s1"), "status"), "OK", "untied, it finds nobody");

        fixture.readouts = vec![read(Some("p1"))];
        assert_eq!(field(&fixture.round("s1"), "status"), "OK", "said at the desk, it is theirs");
    }

    /// A card with no start punch is timed from the minute the runner was drawn — the
    /// ordinary interval start, where the clock ran whether they were on it or not.
    #[test]
    fn a_card_with_no_start_punch_is_timed_from_the_drawn_minute() {
        let mut fixture = Fixture::new(vec![], &[]);
        fixture.data.insert(
            "courses",
            vec![json!({ "id": "k1", "stage_id": "s1", "name": "A1",
                         "controls": ["61", "62", "63"], "category_ids": ["c1"] })],
        );
        fixture.readouts = vec![json!({
            "id": "r", "card_number": "1000", "stage_id": "s1",
            "punches": [
                { "control": "61", "timestamp": 10 * 3600 + 100 },
                { "control": "62", "timestamp": 10 * 3600 + 200 },
                { "control": "63", "timestamp": 10 * 3600 + 300 },
                { "control": "FINISH", "timestamp": 10 * 3600 + 450 },
            ],
        })];
        let row = fixture.round("s1");
        assert_eq!(field(&row, "status"), "OK");
        assert_eq!(row["elapsed_seconds"], json!(450));
    }

    /// A stage is run on its date; one stored before stages had dates is run on the race date
    /// plus its day number less one, so nothing old has to be rewritten.
    #[test]
    fn a_stage_is_run_on_its_date_and_an_old_one_on_its_day_from_the_race_date() {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let mut config = serde_json::Map::new();
        config.insert("start_date".into(), json!("2026-11-22"));
        let input = Value::Null;
        let data = crate::Collections::new();
        let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] };
        assert_eq!(stage_date(&request, &json!({ "date": "2026-12-01", "day": 1 })), "2026-12-01");
        assert_eq!(stage_date(&request, &json!({ "day": 3 })), "2026-11-24");
        assert_eq!(stage_date(&request, &json!({})), "2026-11-22");
    }

    #[test]
    fn stages_run_in_date_then_zero_time_order() {
        let stages = vec![
            json!({ "id": "c", "date": "2026-11-23", "zero_time": "09:00" }),
            json!({ "id": "b", "date": "2026-11-22", "zero_time": "14:00" }),
            json!({ "id": "a", "date": "2026-11-22", "zero_time": "10:00" }),
        ];
        let order: Vec<String> = in_run_order(&stages).into_iter().map(|s| field(s, "id")).collect();
        assert_eq!(order, ["a", "b", "c"]);
    }

    /// The public page's rounds: in run order, each on its own date or the race's plus its
    /// day, at its own hour or the event's, named or numbered.
    #[test]
    fn rounds_for_the_public_page() {
        use crate::Format;
        let docs = vec![
            json!({ "id": "b", "name": "Hosszútáv", "day": 2, "zero_time": "10:00" }),
            json!({ "id": "a", "day": 1 }),
        ];
        let config = json!({ "start_date": "2026-04-25", "zero_time": "11:00" }).as_object().unwrap().clone();
        let rounds = super::super::Multiday.rounds(&docs, &config);
        assert_eq!(rounds.len(), 2);
        assert_eq!(rounds[0].name, "#1", "day one first, numbered for want of a name");
        assert_eq!(rounds[0].date.as_deref(), Some("2026-04-25"), "the race's date plus its day less one");
        assert_eq!(rounds[0].time.as_deref(), Some("11:00"), "the event's hour");
        assert_eq!((rounds[1].id.as_str(), rounds[1].date.as_deref(), rounds[1].time.as_deref()), ("b", Some("2026-04-26"), Some("10:00")));
        let dated = vec![json!({ "id": "x", "name": "E1", "date": "2026-04-24" })];
        assert_eq!(super::super::Multiday.rounds(&dated, &config)[0].date.as_deref(), Some("2026-04-24"), "its own date");
    }
}

