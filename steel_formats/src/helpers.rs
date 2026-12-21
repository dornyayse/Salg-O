//! Data transforms every format needs, over the JSON documents the host loads.
//!
//! These are the Rust of what the Rhai host used to register on the engine. They grew out
//! of duplication: `trimmed` and `find_by_id` had been copied into all four bundles,
//! ranking into three, the deterministic draw into two, and the SI punch helpers were
//! near-identical between two of them. Copying them is not merely
//! repetitive — it means a fix lands in one format and not the others, which is exactly
//! how the `trim` and `split("")` bugs survived as long as they did.
//!
//! Everything here is a pure transform over values the caller already holds. None of it
//! reads storage, touches the filesystem or reaches the network.

use serde_json::{Value, json};

/// Punch markers that are not course controls.
pub const NON_CONTROL: [&str; 4] = ["START", "FINISH", "CHECK", "CLEAR"];

/// Seconds in a day, for readouts that run past midnight.
pub const DAY: i64 = 86_400;

/// A value as text. Strings give their contents, numbers and booleans their display form,
/// and everything else — including a missing field — the empty string.
///
/// An integral float prints without its `.0`: a card number that came back through JSON as
/// `1001.0` has to compare equal to the `"1001"` somebody typed at the entry desk.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 9e15 => format!("{}", f as i64),
            _ => n.to_string(),
        },
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// `doc[field]` as text, trimmed of nothing — see [`trimmed`] for that.
pub fn field(doc: &Value, name: &str) -> String {
    doc.get(name).map(text).unwrap_or_default()
}

/// `doc[field]` as text with the surrounding whitespace removed.
pub fn trimmed(doc: &Value, name: &str) -> String {
    field(doc, name).trim().to_owned()
}

/// Whether a string is a non-empty run of ASCII digits.
pub fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// A number, accepting either a JSON number or a numeric string.
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// A whole number, rounded from whatever the JSON carried.
pub fn integer(value: &Value) -> Option<i64> {
    number(value).map(|n| n as i64)
}

/// The documents in `items` grouped by one field, in the order they were given.
///
/// The answer to the shape that made the scripted host slow. A round matches every
/// competitor against every card read, and a race with two thousand of each is four
/// million comparisons done one string at a time — which is not a slow language, it is a
/// nested loop, and it stays a nested loop in Rust. Built once per call and asked
/// two thousand times.
pub fn index_by<'a>(
    items: &'a [Value],
    name: &str,
) -> std::collections::HashMap<String, Vec<&'a Value>> {
    let mut out: std::collections::HashMap<String, Vec<&'a Value>> = Default::default();
    for item in items {
        out.entry(field(item, name)).or_default().push(item);
    }
    out
}

/// The documents in `items` by their `id`, last one winning a duplicate.
pub fn index_by_id(items: &[Value]) -> std::collections::HashMap<String, &Value> {
    items.iter().map(|item| (field(item, "id"), item)).collect()
}

/// The document in `items` whose `id` matches, compared as text.
///
/// A linear scan, for the handful of places that ask once. Anything asking per competitor
/// wants [`index_by_id`] instead.
pub fn find_by_id<'a>(items: &'a [Value], id: &Value) -> Option<&'a Value> {
    find_where(items, "id", &text(id))
}

/// The first document in `items` whose `name` field equals `value`, compared as text.
pub fn find_where<'a>(items: &'a [Value], name: &str, value: &str) -> Option<&'a Value> {
    items.iter().find(|item| field(item, name) == value)
}

/// Deterministic Fisher-Yates.
///
/// A draw has to be reproducible: regenerating a published start list must not reshuffle
/// the field. The generator is a minimal-standard LCG, kept exactly as the scripted host
/// had it so an invented demo field comes out in the same order it always did.
pub fn shuffle<T>(items: Vec<T>, seed: i64) -> Vec<T> {
    let mut out = items;
    let mut state = seed.unsigned_abs() % 2_147_483_647;
    if state == 0 {
        state = 1;
    }
    let mut i = out.len();
    while i > 1 {
        i -= 1;
        state = state.wrapping_mul(48_271) % 2_147_483_647;
        let j = (state as usize) % (i + 1);
        out.swap(i, j);
    }
    out
}

/// Elapsed seconds from `start` to `finish`, wrapping a run that crossed midnight rather
/// than going negative.
pub fn elapsed_between(start: i64, finish: i64) -> i64 {
    wrapped(finish - start)
}

/// A difference between two times of day: a midnight crossing wrapped, a clock that
/// disagrees left negative.
///
/// **Not every negative is a midnight.** This used to add a day to any of them, which is
/// right for a race that started at 23:50 and wrong for the far commoner cause: a control
/// station whose clock was never synchronised, running a few seconds behind the one before
/// it. That turned a leg of minus nineteen seconds into 86,381 — printed as `1439:41`, a
/// twenty-four hour leg in the middle of a five minute run, on a sheet that is otherwise
/// correct.
///
/// So the size decides. Past twelve hours the only sane reading is that the clock went
/// round, because no leg of a race is that long; short of it the times simply disagree, and
/// the honest answer is the negative number — which says *these two stations do not agree*
/// rather than hiding it behind a figure that cannot be true.
pub fn wrapped(seconds: i64) -> i64 {
    if seconds < -DAY / 2 { seconds + DAY } else { seconds }
}

/// Where a read holds its punches **packed**: `[start, first, finish, text]` — the array of
/// `punches` as JSON text, and before it the three times asked of a card far more often than
/// its controls are (its START punch, its first punch of any kind, its FINISH punch; `null`
/// where there is none).
///
/// A server holds every read of a race in memory for as long as the race is open, and a punch
/// as a JSON object costs some forty times its text (a map's node for two fields). So the
/// host hands a format its reads packed ([`pack`]) and everything that reads a card's punches
/// asks [`punches`], [`punch_time_of`] or [`started_of`], which take either form. The times
/// are beside the text because putting a card's reads in order asks each for its start, and
/// reading the text for that was a fifth of a busy server's work. The browser's reads are
/// never packed, and nothing a format answers with may be: an answer is made from
/// [`punches`], not from the read's own field.
pub const PACKED: &str = "punches_json";

fn packed(read: &Value) -> Option<&[Value]> {
    read.get(PACKED).and_then(Value::as_array).map(Vec::as_slice).filter(|parts| parts.len() == 4)
}

/// The punches of a read, in the order the card has them — from `punches`, or from the
/// packed form ([`PACKED`]). Empty for a read with neither.
pub fn punches(read: &Value) -> std::borrow::Cow<'_, [Value]> {
    if let Some(punches) = read.get("punches").and_then(Value::as_array) {
        return std::borrow::Cow::Borrowed(punches);
    }
    let unpacked = packed(read).and_then(|parts| parts[3].as_str()).and_then(|text| serde_json::from_str::<Vec<Value>>(text).ok());
    std::borrow::Cow::Owned(unpacked.unwrap_or_default())
}

/// [`punch_time`] of a read's punches, without reading them where the read says the answer
/// itself — its START and its FINISH, packed.
pub fn punch_time_of(read: &Value, control: &str) -> Option<i64> {
    if read.get("punches").is_none()
        && let Some(parts) = packed(read)
    {
        match control {
            "START" => return parts[0].as_i64(),
            "FINISH" => return parts[2].as_i64(),
            _ => {}
        }
    }
    punch_time(&punches(read), control)
}

/// When the run on a read began: its START punch, or failing that its first punch.
pub fn started_of(read: &Value) -> Option<i64> {
    if read.get("punches").is_none()
        && let Some(parts) = packed(read)
    {
        return parts[0].as_i64().or_else(|| parts[1].as_i64());
    }
    let punches = punches(read);
    punch_time(&punches, "START").or_else(|| punches.first().and_then(|p| p.get("timestamp")).and_then(integer))
}

/// `read` with its punches packed ([`PACKED`]). One without a `punches` array is left alone.
pub fn pack(mut read: Value) -> Value {
    let Some(fields) = read.as_object_mut() else { return read };
    if let Some(punches) = fields.remove("punches") {
        let text = punches.as_array().and_then(|list| {
            let time = |found: Option<i64>| found.map(Value::from).unwrap_or(Value::Null);
            let first = list.first().and_then(|p| p.get("timestamp")).and_then(integer);
            Some(Value::Array(vec![
                time(punch_time(list, "START")),
                time(first),
                time(punch_time(list, "FINISH")),
                Value::String(serde_json::to_string(list).ok()?),
            ]))
        });
        match text {
            Some(packed) => fields.insert(PACKED.to_owned(), packed),
            None => fields.insert("punches".to_owned(), punches),
        };
    }
    read
}

/// `read` with its punches as an array again, whichever way it held them.
pub fn unpacked(read: &Value) -> Value {
    let list = punches(read).into_owned();
    let mut read = read.clone();
    if let Some(fields) = read.as_object_mut()
        && fields.remove(PACKED).is_some()
    {
        fields.insert("punches".to_owned(), Value::Array(list));
    }
    read
}

/// The time of the first punch at `control`, or `None` if the card has none.
pub fn punch_time(punches: &[Value], control: &str) -> Option<i64> {
    punches
        .iter()
        .find(|p| field(p, "control") == control)
        .and_then(|p| p.get("timestamp").and_then(integer))
}

/// Course controls in the order visited, with the timing punches removed.
pub fn visited_controls(punches: &[Value]) -> Vec<String> {
    punches
        .iter()
        .map(|p| field(p, "control"))
        .filter(|c| !c.is_empty() && !NON_CONTROL.contains(&c.as_str()))
        .collect()
}

/// Whether `seen` shows `required` in order.
///
/// Extra punches between required controls are tolerated: picking up a neighbouring
/// control by mistake and correcting it is a navigational error, not a disqualification.
pub fn in_order(seen: &[String], required: &[String]) -> bool {
    let mut owed = 0usize;
    for control in seen {
        if owed < required.len() && *control == required[owed] {
            owed += 1;
        }
    }
    owed >= required.len()
}

/// The leg times of one card against one course, **punches only**.
///
/// `{ order, control, seconds, split_seconds }` per punch the card actually carries:
/// `seconds` is elapsed from the start, `split_seconds` the leg from the punch before. A
/// control the runner never punched is **absent** rather than present with a null, so a
/// results page shows a short list instead of a row of dashes claiming to be legs.
///
/// [`course_walk`] is the same walk with those controls left in, for paper that has to say
/// what went wrong rather than only what happened.
///
/// The run's own START is the zero. A card with no start punch has no splits at all, for
/// the same reason it has no time: there is nothing to measure from, and an invented zero
/// would publish times that never happened.
///
/// # The card's order, not the course's
///
/// This walks the **punches**, not the course, which is what lets a punch that is on no
/// course appear at all. `order` is the control's place in the course — 1, 2, 3 — or
/// **null** for a punch that answered nothing owed: the neighbouring control taken by
/// mistake, the second visit to one already counted. Those used to be dropped silently, so
/// a card with a wrong punch and a card without one printed identically and the runner
/// asking "what did I do" could not be answered from the paper.
///
/// A punch counts for the earliest control still owed that it matches, so missing one and
/// taking the next still numbers the next correctly rather than calling it an extra. That
/// is the same forward matching the course-order walk did, which is why a clean run's legs
/// come out unchanged: `split_seconds` only differs from the old reading when there is an
/// extra punch between two controls, and then it differs because it is now right.
///
/// Which way round that matching goes is the whole of [`align`] — and getting it backwards
/// is what made a runner who punched one control early appear to have skipped two they were
/// holding times for.
pub fn course_splits(punches: &[Value], controls: &[String]) -> Vec<Value> {
    let mut walk = course_walk(punches, controls);
    walk.retain(|entry| entry.get("missed").and_then(Value::as_bool) != Some(true));
    walk
}
/// Reading a card against a course under the **punishment rule**.
///
/// A punch is *right* when it is the control the runner owes next and *wrong* otherwise —
/// including one that is on the course but taken out of turn, which is the case that
/// surprises people: punching 33 before 32 is wrong, because at that moment 32 was owed. A
/// wrong control is charged once unless something right has been punched since, so the charge
/// is for **going wrong** rather than for how long the beeping went on.
///
/// Here rather than in one format, because what a wrong control *costs* is a property of a
/// round now and any round may charge. Worked, from the specification:
///
/// ```text
///   course 31 32 33, card 31 42 43 42 32 42 33  ->  3
///     31 right. 42 wrong (1). 43 wrong (2). 42 wrong again with nothing right in between,
///     so free. 32 right, which clears the slate. 42 wrong (3). 33 right.
///
///   course 31 32 33, card 31 33 32 33           ->  1
///     31 right. 33 is on the course but 32 was owed, so wrong (1). 32 right. 33 right.
///
///   course 31 32 33, card 31 32 32 32 33        ->  0
///     31 right. 32 right. 32 again, standing at the same post, so free — and again.
///     33 right. A clean run with a sticky box in the middle of it.
/// ```
/// What one card said when read against one course.
pub struct CardRead {
    /// The number of *charged* wrong controls.
    pub wrong: i64,
    /// Whether every required control was eventually punched in order.
    pub complete: bool,
    /// The controls that were never punched.
    pub missing: Vec<String>,
}

/// Reads one card against one course, applying the punishment rule.
pub fn read_against_course(punches: &[Value], controls: &[String]) -> CardRead {
    let mut owed = 0usize;
    let mut wrong = 0i64;
    // The wrong controls already charged since the last right one. Cleared by a right
    // punch, which is the whole rule.
    let mut charged: Vec<String> = Vec::new();

    for punch in punches {
        let code = field(punch, "control");
        // The station's own marks are not controls: they say the card was cleared, checked
        // or read, and none of them is a place in the forest.
        if NON_CONTROL.contains(&code.as_str()) {
            continue;
        }

        if owed < controls.len() && code == controls[owed] {
            owed += 1;
            charged.clear();
            continue;
        }

        // The control the runner has just taken, punched again without going anywhere: an
        // extra punch, free. Asked *after* the test above, so a course that lists a control
        // twice over — a loop that returns to the same post — still has it satisfied twice
        // rather than swallowing the second as a repeat.
        //
        // `charged` is deliberately left alone: nothing was cleared and nothing forgiven,
        // because standing still is not the same event as punching something right. A
        // runner who goes wrong, comes back, and re-punches the control they were already
        // on has not earned a fresh slate for the wrong one.
        if owed > 0 && code == controls[owed - 1] {
            continue;
        }

        if charged.contains(&code) {
            continue;
        }
        charged.push(code);
        wrong += 1;
    }

    CardRead {
        wrong,
        complete: owed >= controls.len(),
        missing: controls[owed.min(controls.len())..].to_vec(),
    }
}



/// The card walked against the course with **the controls it never punched left in**.
///
/// Everything [`course_splits`] gives, plus an entry for each owed control the run went past:
/// same `order`, the code, no times, marked `"missed": true`. A clean run's list is identical.
///
/// **A missed control appears where it was skipped**: a punch answering a control further down
/// the course means everything owed before it was passed, so those come out just before it, and
/// whatever is owed when the card runs out follows at the end. Course 31 32 33 35 punched
/// 31 34 33 35 reads
///
/// ```text
///   31  time     the control it owed
///   34  time     on no course, so no order — an extra
///   32  -        owed, and 33 proves it was passed
///   33  time
///   35  time
/// ```
///
/// **Not the format's `missing`, deliberately.** The scoring rule reports
/// everything from the first control not answered *in order*, which is what scoring means and no
/// use on paper: a runner who missed one control would be handed a slip claiming three, two of
/// which they hold times for. The result says the run was not completed; the paper says which
/// control was not punched.
/// Which punch answered which control, matched **course-first**.
///
/// Returns, for each control of the course in order, the index into `card` of the punch
/// that answered it — or `None` for one the run never punched.
///
/// **Course-first, not punch-first.** Walking punch by punch and scanning forward through the
/// course is wrong whenever a runner punches a control **early** that they punch properly later:
/// course `31 32 33 34` run as `31 34 32 33 34` lets the accidental 34 consume the course's
/// fourth control, so 32 and 33 read as skipped and the real 32, 33 and 34 are demoted to extras
/// — a slip claiming two missed controls the runner holds split times for.
///
/// This direction cannot make that mistake: each control takes the **earliest punch at or after
/// the one before it took**, so a control is reported missed only when the card has no punch left
/// for it, and the early 34 falls out as the extra it was. Greedy is correct rather than merely
/// convenient — taking the earliest available punch can never strand a later control, since any
/// punch a later control could use lies further along the card.
fn align(card: &[String], controls: &[String]) -> Vec<Option<usize>> {
    let mut answered = Vec::with_capacity(controls.len());
    let mut cursor = 0usize;
    for control in controls {
        match card.iter().skip(cursor).position(|punched| punched == control) {
            Some(ahead) => {
                let at = cursor + ahead;
                answered.push(Some(at));
                cursor = at + 1;
            }
            None => answered.push(None),
        }
    }
    answered
}

pub fn course_walk(punches: &[Value], controls: &[String]) -> Vec<Value> {
    if punch_time(punches, "START").is_none() {
        return Vec::new();
    }
    course_walk_from(punches, controls, None)
}

/// [`course_walk`], timed from `fallback` where the card punched no start — the minute the
/// runner was drawn.
///
/// **A card with no start still gets its controls listed**: a card that was not cleared, or
/// that comes from a race whose start box was not a punch, still shows which of the course's
/// controls it has and which it has not, and the extras. With no start to time from at all,
/// the punches are listed with no times rather than not at all — an empty slip says the
/// printer failed; a list of controls says what the card held.
pub fn course_walk_from(punches: &[Value], controls: &[String], fallback: Option<i64>) -> Vec<Value> {
    let start = punch_time(punches, "START").or(fallback);
    let since = |from: Option<i64>, at: i64| from.map_or(Value::Null, |from| json!(wrapped(at - from)));

    // The card as it will be walked: the punches that are controls and carry a time, in the
    // order they happened. Collected first because the matching below has to look ahead,
    // and an index into this list has to mean the same thing in both passes.
    let card: Vec<(String, i64)> = punches
        .iter()
        .filter_map(|punch| {
            let control = field(punch, "control");
            if control.is_empty() || NON_CONTROL.contains(&control.as_str()) {
                return None;
            }
            Some((control, punch.get("timestamp").and_then(integer)?))
        })
        .collect();

    let codes: Vec<String> = card.iter().map(|(control, _)| control.clone()).collect();
    let answered = align(&codes, controls);

    // The other way round: which control, if any, each punch answered.
    let mut place_of: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for (index, at) in answered.iter().enumerate() {
        if let Some(at) = at {
            place_of.insert(*at, index + 1);
        }
    }

    let mut out = Vec::new();
    let mut previous = start;
    // How much of the course has been accounted for — punched or reported missed.
    let mut owed = 0usize;

    for (index, (control, at)) in card.iter().enumerate() {
        let order = match place_of.get(&index) {
            Some(place) => {
                // Everything owed before this one was gone past. It goes on the list here,
                // before the punch that proves it, because that is where it happened.
                for skipped in owed..place - 1 {
                    out.push(missed(skipped + 1, &controls[skipped]));
                }
                owed = *place;
                json!(place)
            }
            None => Value::Null,
        };

        out.push(json!({
            "order": order,
            "control": control,
            "seconds": since(start, *at),
            "split_seconds": since(previous, *at),
        }));
        previous = Some(*at);
    }
    // Whatever the card never reached. A run that stopped at the third control of five ends
    // with the two it owes, which is the case a runner most wants the paper to be explicit
    // about.
    for still_owed in owed..controls.len() {
        out.push(missed(still_owed + 1, &controls[still_owed]));
    }

    // **The run-in: the last control to the line.**
    //
    // Without it the legs stop at the final control and simply do not add up to the time
    // printed beside them — which is the first thing anybody checks on a split sheet, and
    // the discrepancy is exactly as long as the run-in, so it looks like a fault in the
    // timing rather than a leg nobody drew. It is also a leg that is *run*: on a sprint it
    // is often the difference between two people, and a coach reading the sheet wants it.
    //
    // Numbered one past the course so it sorts last and cannot collide with a missed
    // control's place, and ranked like any other leg — the field all ran the same run-in,
    // which is what makes a place on it mean something.
    //
    // Only where the card has a finish punch. A run that has no finish has no run-in, and
    // inventing one from the last punch would draw a leg that never happened.
    if let Some(finish) = punch_time(punches, "FINISH") {
        out.push(json!({
            "order": controls.len() + 1,
            "control": FINISH_LEG,
            "seconds": since(start, finish),
            "split_seconds": since(previous, finish),
            "finish": true,
        }));
    }
    out
}

/// What the run-in leg is called, where a control would carry its code.
///
/// The marker the card itself uses, so anything already mapping punch names — a slip, an
/// export — meets a word it knows rather than a second spelling of the same thing.
pub const FINISH_LEG: &str = "FINISH";

/// One control the run went past: its place in the course, its code, and no times.
///
/// `seconds` and `split_seconds` are **null** rather than absent, so a reader that formats
/// every entry the same way produces an empty cell instead of throwing; `missed` is what
/// anything deciding to print a dash actually asks.
fn missed(order: usize, control: &str) -> Value {
    json!({
        "order": order,
        "control": control,
        "seconds": Value::Null,
        "split_seconds": Value::Null,
        "missed": true,
    })
}

/// Seconds since midnight from `hh:mm` or `hh:mm:ss`.
///
/// A time of day, not a duration: the leading field is always hours, so `11:30` is half
/// past eleven and never eleven and a half minutes.
pub fn clock_seconds(value: &Value) -> Option<i64> {
    let s = text(value);
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let hours: i64 = parts[0].trim().parse().ok()?;
    let minutes: i64 = parts[1].trim().parse().ok()?;
    let seconds: i64 = if parts.len() == 3 { parts[2].trim().parse().ok()? } else { 0 };
    Some(hours * 3600 + minutes * 60 + seconds)
}

/// `hh:mm:ss` from seconds since midnight, wrapping a day.
pub fn clock_time(seconds: i64) -> String {
    let s = seconds.rem_euclid(DAY);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// Places rows within each group, smallest value first, ties sharing a place and the next
/// place skipping — which is what a results board does and what somebody comparing two of
/// them expects.
///
/// Rows whose `status` is not `OK`, or which carry no value, are returned unplaced rather
/// than dropped: somebody who mispunched is still on the list.
///
/// **`finish_order` parts equal values**: where the judge saw who crossed the line first — a mass
/// start, a chase — the rows carrying one are placed by it, before any on the same second that
/// carry none. It never moves a row past a better time.
///
/// Groups come out in sorted key order, which is what the scripted host did (its map was
/// ordered) and what keeps a published results page stable between two calls.
pub fn rank_rows(rows: Vec<Value>, group_field: &str, value_field: &str) -> Vec<Value> {
    rank_rows_into(rows, group_field, value_field, "place")
}

/// As [`rank_rows`], writing the place into a field of the caller's choosing.
pub fn rank_rows_into(
    rows: Vec<Value>,
    group_field: &str,
    value_field: &str,
    place_field: &str,
) -> Vec<Value> {
    let mut groups: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
    for row in rows {
        groups.entry(field(&row, group_field)).or_default().push(row);
    }

    let mut out = Vec::new();
    for (_, group) in groups {
        let (mut timed, rest): (Vec<Value>, Vec<Value>) = group.into_iter().partition(|r| {
            field(r, "status") == "OK" && r.get(value_field).and_then(number).is_some()
        });
        let judged = |row: &Value| row.get("finish_order").and_then(integer).unwrap_or(i64::MAX);
        timed.sort_by(|a, b| {
            let (x, y) = (a.get(value_field).and_then(number), b.get(value_field).and_then(number));
            x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal).then(judged(a).cmp(&judged(b)))
        });

        let mut place = 0i64;
        let mut seen = 0i64;
        let mut previous: Option<(f64, i64)> = None;
        for mut row in timed {
            seen += 1;
            let value = (row.get(value_field).and_then(number).unwrap_or_default(), judged(&row));
            if previous != Some(value) {
                place = seen;
                previous = Some(value);
            }
            if let Some(object) = row.as_object_mut() {
                object.insert(place_field.to_owned(), json!(place));
            }
            out.push(row);
        }
        // **Out of competition straight after the placed**, by their time — the run was
        // real, only not ranked — and then everybody else as they came. "VK" on a Hungarian
        // list sits under the last place, above the mispunches.
        let (mut aside, others): (Vec<Value>, Vec<Value>) = rest.into_iter().partition(|r| {
            field(r, "status") == "OOC" && r.get(value_field).and_then(number).is_some()
        });
        aside.sort_by(|a, b| {
            let (a, b) = (
                a.get(value_field).and_then(number).unwrap_or(f64::MAX),
                b.get(value_field).and_then(number).unwrap_or(f64::MAX),
            );
            a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
        });
        out.extend(aside);
        out.extend(others);
    }
    out
}

/// An object with the given keys removed, for building a public row out of a private one.
pub fn without(mut doc: Value, keys: &[&str]) -> Value {
    if let Some(object) = doc.as_object_mut() {
        for key in keys {
            object.remove(*key);
        }
    }
    doc
}

/// The two halves of a name, and the whole one composed from them.
///
/// Hungarian order — family name first — because that is how a Hungarian start list, a
/// results board and a loudspeaker announcement all read. A document that only carries the
/// old single `name` is left exactly as it is: it is somebody's entry from before this
/// existed, and guessing where to cut it would put half a surname in the wrong column.
pub fn compose_name(doc: &Value) -> Option<String> {
    let last = trimmed(doc, "last_name");
    let first = trimmed(doc, "first_name");
    match (last.is_empty(), first.is_empty()) {
        (true, true) => None,
        (true, false) => Some(first),
        (false, true) => Some(last),
        (false, false) => Some(format!("{last} {first}")),
    }
}

/// The years a birth year is allowed to be.
///
/// Wide enough that nothing plausible is refused and narrow enough to catch a mistyped one:
/// 1907 is a competitor somebody could still enter, `19998` and `198` are typing.
pub const BIRTH_YEARS: std::ops::RangeInclusive<i64> = 1900..=2100;

/// A competitor's birth year as it was written, or nothing where there is none.
///
/// Three answers rather than two, and the middle one is the point: `None` is *no year given*
/// — absent, `null`, or a cleared cell that wrote an empty string — which is an ordinary
/// entry and not an error, while `Some(None)` is somebody having typed a year that is not a
/// year, which is worth refusing while they are still looking at the box.
///
/// A number and a string are both accepted because both arrive: the grid's number editor
/// commits a JSON number, an import writes what the file said, and an entry made at the
/// finish carries whatever was in the input. Which one it is is not the writer's problem.
pub fn birth_year(doc: &Value) -> Option<Option<i64>> {
    // `trimmed` reads a JSON number and a string alike, which is what makes the two ways a
    // year arrives one case here: the grid's number editor commits a number, an import and
    // an entry made at the finish carry what was typed.
    let written = trimmed(doc, "birth_year");
    if written.is_empty() {
        return None;
    }
    Some(if is_digits(&written) { written.parse().ok() } else { None })
}

/// An entry fee as it was written, or nothing where the field is blank.
///
/// The same three answers as [`birth_year`] and for the same reason: `None` is *no price
/// set* — which is every class until somebody sets one, and every class an entry list
/// created — while `Some(None)` is somebody having typed something that is not a price,
/// worth refusing while they are still looking at the box.
///
/// Whole forints. A club race is priced in hundreds of them and nobody has ever charged
/// 1500.50, so a fractional fee is a typo rather than a price.
pub fn fee(doc: &Value, key: &str) -> Option<Option<i64>> {
    let written = trimmed(doc, key);
    if written.is_empty() {
        return None;
    }
    Some(if is_digits(&written) { written.parse().ok() } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_reads_a_number_the_way_a_card_number_is_typed() {
        assert_eq!(text(&json!(1001)), "1001");
        assert_eq!(text(&json!(1001.0)), "1001");
        assert_eq!(text(&json!("1001")), "1001");
        assert_eq!(text(&json!(null)), "");
    }

    #[test]
    fn the_draw_is_reproducible() {
        let a = shuffle((0..20).collect::<Vec<i32>>(), 4242);
        let b = shuffle((0..20).collect::<Vec<i32>>(), 4242);
        assert_eq!(a, b);
        assert_ne!(a, shuffle((0..20).collect::<Vec<i32>>(), 4243));
    }

    #[test]
    fn a_run_across_midnight_is_not_negative() {
        assert_eq!(elapsed_between(86_340, 60), 120);
        assert_eq!(elapsed_between(100, 160), 60);
    }

    /// **A station whose clock is behind gives a negative leg, and it stays negative.**
    ///
    /// Adding a day to it — which is right for midnight and nothing else — turned nineteen
    /// seconds of disagreement into 86,381, printed on the sheet as a leg of `1439:41`. The
    /// negative is the honest reading: it says these two stations do not agree, which is a
    /// thing somebody can go and fix.
    #[test]
    fn a_clock_that_disagrees_is_negative_rather_than_a_whole_day() {
        assert_eq!(wrapped(-19), -19);
        assert_eq!(wrapped(-3600), -3600);
        // Half a day is the line: past it, nothing but a midnight explains the difference.
        assert_eq!(wrapped(-DAY / 2 - 1), DAY / 2 - 1);
        assert_eq!(wrapped(-86_380), 20, "a twenty second leg across midnight");
    }

    #[test]
    fn splits_are_the_legs_of_the_controls_actually_punched() {
        let punches = json!([
            { "control": "START", "timestamp": 0 },
            { "control": "31", "timestamp": 10 },
            { "control": "33", "timestamp": 40 },
            { "control": "FINISH", "timestamp": 50 },
        ]);
        let controls = ["31".to_owned(), "32".to_owned(), "33".to_owned()];
        let splits = course_splits(punches.as_array().unwrap(), &controls);
        // 32 was never punched, so it is absent rather than a dash. 33 is still the third
        // control of the course, not the second: skipping one does not renumber the rest.
        // The third entry is the run-in, which every finished card has.
        assert_eq!(splits.len(), 3);
        assert_eq!(
            splits[1],
            json!({ "order": 3, "control": "33", "seconds": 40, "split_seconds": 30 }),
        );
        assert_eq!(
            splits[2],
            json!({
                "order": 4,
                "control": "FINISH",
                "seconds": 50,
                "split_seconds": 10,
                "finish": true,
            }),
            "the last control to the line, numbered one past the course",
        );
    }

    /// **The legs add up to the time.** That is the property a split sheet is read for, and
    /// without the run-in they came up short by exactly its length — which looks like a
    /// timing fault rather than a leg nobody drew.
    #[test]
    fn the_legs_add_up_to_the_finish_time() {
        let punches = json!([
            { "control": "START", "timestamp": 1000 },
            { "control": "31", "timestamp": 1030 },
            { "control": "32", "timestamp": 1075 },
            { "control": "33", "timestamp": 1120 },
            { "control": "FINISH", "timestamp": 1150 },
        ]);
        let controls = ["31".to_owned(), "32".to_owned(), "33".to_owned()];
        let splits = course_splits(punches.as_array().unwrap(), &controls);
        let total: i64 =
            splits.iter().filter_map(|leg| leg.get("split_seconds").and_then(integer)).sum();
        assert_eq!(total, 150, "start to finish, leg by leg: {splits:?}");
        assert_eq!(splits.last().unwrap()["split_seconds"], 30, "the run-in");
    }

    /// A card with no finish punch has no run-in: there is no line to draw a leg to, and
    /// inventing one from the last punch would print a leg that never happened.
    #[test]
    fn a_card_that_never_finished_has_no_run_in() {
        let punches = json!([
            { "control": "START", "timestamp": 0 },
            { "control": "31", "timestamp": 10 },
        ]);
        let controls = ["31".to_owned()];
        let splits = course_splits(punches.as_array().unwrap(), &controls);
        assert_eq!(splits.len(), 1, "the one control it punched, and nothing else: {splits:?}");
    }

    #[test]
    fn a_punch_on_no_course_is_kept_and_left_unnumbered() {
        // The neighbouring control taken by mistake. It used to vanish, which made a card
        // with a wrong punch print exactly like a card without one.
        let punches = json!([
            { "control": "START", "timestamp": 0 },
            { "control": "31", "timestamp": 10 },
            { "control": "99", "timestamp": 25 },
            { "control": "32", "timestamp": 40 },
            { "control": "FINISH", "timestamp": 50 },
        ]);
        let controls = ["31".to_owned(), "32".to_owned()];
        let splits = course_splits(punches.as_array().unwrap(), &controls);

        assert_eq!(splits.len(), 4, "two controls, the extra, and the run-in");
        assert_eq!(splits[1]["control"], "99");
        assert_eq!(splits[1]["order"], Value::Null);
        // Its leg runs from the punch before it, and the control after it from the extra —
        // the legs are what the card says happened, not what the course wishes had.
        assert_eq!(splits[1]["split_seconds"], 15);
        assert_eq!(splits[2], json!({ "order": 2, "control": "32", "seconds": 40, "split_seconds": 15 }));
    }

    #[test]
    fn punching_the_same_control_twice_counts_once_and_the_rest_are_extras() {
        let punches = json!([
            { "control": "START", "timestamp": 0 },
            { "control": "31", "timestamp": 10 },
            { "control": "31", "timestamp": 20 },
            { "control": "FINISH", "timestamp": 30 },
        ]);
        let controls = ["31".to_owned()];
        let splits = course_splits(punches.as_array().unwrap(), &controls);

        assert_eq!(splits.len(), 3, "the control, the second visit to it, and the run-in");
        assert_eq!(splits[0]["order"], 1);
        assert_eq!(splits[1]["order"], Value::Null);
        assert_eq!(splits[2]["control"], "FINISH");
    }

    #[test]
    fn a_card_with_no_start_has_no_splits() {
        let punches = json!([{ "control": "31", "timestamp": 10 }]);
        assert!(course_splits(punches.as_array().unwrap(), &["31".to_owned()]).is_empty());
    }

    #[test]
    fn equal_times_share_a_place_and_the_next_one_skips() {
        let rows = vec![
            json!({ "c": "a", "status": "OK", "t": 60, "id": 1 }),
            json!({ "c": "a", "status": "OK", "t": 60, "id": 2 }),
            json!({ "c": "a", "status": "OK", "t": 70, "id": 3 }),
            json!({ "c": "a", "status": "MP", "t": null, "id": 4 }),
        ];
        let ranked = rank_rows(rows, "c", "t");
        let place = |id: i64| {
            ranked.iter().find(|r| r["id"] == json!(id)).unwrap()["place"].clone()
        };
        assert_eq!(place(1), json!(1));
        assert_eq!(place(2), json!(1));
        assert_eq!(place(3), json!(3));
        assert_eq!(ranked.iter().find(|r| r["id"] == json!(4)).unwrap()["place"], json!(null));
    }
}

// ---- delimited exports ------------------------------------------------------
//
// The files timing hardware produces. SPORTident's Config+ writes a punch backup as
// semicolon-separated text, and the column names differ between versions and languages, so
// rows are keyed by header rather than by position: that is what lets a format look for "the
// column whose name mentions a card" instead of "column four", which is the difference
// between an import that works on the operator's actual file and one that works on the file
// it was written against.

/// A delimited export, split into its header row and the rows below it.
pub struct Delimited {
    /// Column names, trimmed and lower-cased.
    pub headers: Vec<String>,
    /// One map per row, keyed by the header above each cell.
    pub rows: Vec<std::collections::HashMap<String, String>>,
}

impl Delimited {
    /// The first header containing any of `needles`, or `None` when none does.
    ///
    /// What finds the card column in a file whose header says `SIID`, `SI-card` or `Card no.`
    /// depending on who exported it.
    pub fn column(&self, needles: &[&str]) -> Option<&str> {
        self.headers
            .iter()
            .find(|header| needles.iter().any(|needle| header.contains(&needle.to_lowercase())))
            .map(String::as_str)
    }
}

/// Splits delimited text into its header row and the rows below it.
///
/// Deliberately small: these are machine-written exports, not arbitrary spreadsheets. It
/// honours quoting and both common separators, and does nothing else — a full CSV dialect is
/// a dependency to keep up to date for a job that is one screenful.
pub fn parse_delimited(text: &str) -> Delimited {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return Delimited { headers: Vec::new(), rows: Vec::new() };
    };
    // Whichever separator the header actually uses. Counting on the header rather than the
    // whole file keeps a stray comma inside a station name from choosing for us.
    let separator = if header_line.matches(';').count() > header_line.matches(',').count() {
        ';'
    } else {
        ','
    };

    let headers: Vec<String> = split_row(header_line, separator)
        .into_iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let rows = lines
        .map(|line| {
            let cells = split_row(line, separator);
            headers
                .iter()
                .enumerate()
                .map(|(i, header)| (header.clone(), cells.get(i).cloned().unwrap_or_default()))
                .collect()
        })
        .collect();
    Delimited { headers, rows }
}

/// One row, respecting double quotes and doubled quotes inside them.
fn split_row(line: &str, separator: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == separator && !quoted => out.push(std::mem::take(&mut cell).trim().to_owned()),
            c => cell.push(c),
        }
    }
    out.push(cell.trim().to_owned());
    out
}

/// An IOF timestamp: a date, seconds since midnight, and the event's UTC offset.
///
/// Start and finish times in the standard are absolute, not times of day.
pub fn iso_time(date: &str, seconds: i64, offset: &str) -> String {
    let s = seconds.rem_euclid(DAY);
    let offset = if offset.is_empty() { "Z" } else { offset };
    format!("{date}T{:02}:{:02}:{:02}{offset}", s / 3600, (s % 3600) / 60, s % 60)
}

// ---- whose run a card is -----------------------------------------------------

/// The field a card read carries when a person has said whose run it is.
///
/// Mirrors `steel_event::SiReadout::competitor_id`. Named here because it is the format
/// that has to honour it: the host stores the answer, and only the format knows what a
/// competitor is or how a card would otherwise have found one.
pub const ASSIGNED_TO: &str = "competitor_id";

/// [`ASSIGNED_TO`] for a read somebody has detached from everybody.
pub const NOBODY: &str = "";

/// Who a card read belongs to, as far as anybody has said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose<'a> {
    /// Somebody at the desk said it: this run is theirs, whatever stick it was read from.
    Stated(&'a str),
    /// Somebody at the desk said it belongs to no entry here.
    Nobody,
    /// Nobody has said anything, so the number on the card answers.
    ByCard,
}

/// One setting as a round has it: its own answer, else the competition's. A blank is no answer.
pub fn round_setting<'a>(request: &'a crate::Request<'a>, stage: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    stage
        .and_then(|stage| stage.get(key))
        .filter(|v| !v.is_null() && !matches!(v, Value::String(s) if s.trim().is_empty()))
        .or_else(|| request.setting(key))
}

/// [`cards_tied`] in one round, by its id; a read filed under none is the competition's.
pub fn cards_tied_in(request: &crate::Request<'_>, stage_id: &str) -> bool {
    let stage = request.data.get("stages").iter().find(|s| field(s, "id") == stage_id);
    !matches!(
        round_setting(request, stage, "cards_tied").map(text).as_deref(),
        Some("false") | Some("no") | Some("0")
    )
}

/// Whether the number on a card says whose run it is — the event's `cards_tied` setting, on
/// unless it says otherwise; a round may have its own ([`cards_tied_in`]). Off, a card is anybody's stick for the day: a read nobody has
/// spoken for belongs to nobody yet, and [`Whose::ByCard`] finds no one.
pub fn cards_tied(request: &crate::Request<'_>) -> bool {
    request.setting_bool("cards_tied", true)
}

/// Reads whose run this is.
///
/// The whole rule, in one place, because it is asked from both directions — a round asking
/// "which reads are this competitor's" and a finish screen asking "whose read is this" —
/// and two implementations of it would be two answers to one question on two screens.
///
/// **A statement beats the number, always.** The number on a card is a guess about who was
/// carrying it, and it is wrong in both directions on any real race day: a hire stick
/// nobody wrote down, a borrowed one, two people who swapped at the start. When somebody
/// has looked at the read and answered, that is the answer.
pub fn whose(readout: &Value) -> Whose<'_> {
    match readout.get(ASSIGNED_TO).and_then(Value::as_str) {
        None => Whose::ByCard,
        Some(NOBODY) => Whose::Nobody,
        Some(id) => Whose::Stated(id),
    }
}

/// The field a missing name is refused at: the surname where the form splits the name in
/// two (the whole one is composed from the halves), `name` where it does not.
pub fn name_field(doc: &Value) -> &'static str {
    if doc.get("last_name").is_some() || doc.get("first_name").is_some() { "last_name" } else { "name" }
}
