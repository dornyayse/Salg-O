//! **A course with blocks in it**: variations, free order, collecting. `docs/COMPETITION_SETUP.md`,
//! *Courses*, has the notation.
//!
//! One thing is asked of this module by everything that scores a card: *what was this runner owed,
//! in the order they took it* ([`Course::owed`]). The answer is an ordinary list of controls, so the
//! legs, the missed ones, the penalties and the slip work on it as on any course.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

use crate::helpers::{field, text, trimmed};

/// The most variations listed or tried: past this a course has been mistyped.
const MOST_VARIATIONS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Control(String),
    /// One of the options, by its letter.
    Variation(BTreeMap<char, Vec<String>>),
    /// All of them, in any order.
    Free(Vec<String>),
    /// `spine` in order by everybody, `rest` by anybody of the team before the next control.
    Collect { spine: Vec<String>, rest: Vec<String> },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Course {
    pub items: Vec<Item>,
}

/// What a runner was owed, as they took it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owed {
    pub controls: Vec<String>,
    /// The variation it was read as; empty on a course without any.
    pub variation: String,
    /// The card did not complete the variation drawn and did complete this one.
    pub ran: Option<String>,
    /// What this runner brought home of the collecting blocks, for their team.
    pub collected: Vec<String>,
}

impl Course {
    /// A course off its document: its blocks where it has them, else its plain controls.
    pub fn of(doc: &Value) -> Self {
        let notation = trimmed(doc, "notation");
        if !notation.is_empty()
            && let Ok(course) = Self::parse(&notation)
        {
            return course;
        }
        Self::plain(doc.get("controls").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]).iter().map(text))
    }

    pub fn plain(controls: impl IntoIterator<Item = String>) -> Self {
        Self { items: controls.into_iter().map(Item::Control).collect() }
    }

    /// Reads the notation, and refuses what could be read two ways.
    pub fn parse(notation: &str) -> Result<Self, String> {
        let words = |s: &str| s.split([' ', '\t', '\n', ',']).filter(|w| !w.is_empty()).map(str::to_owned).collect::<Vec<_>>();
        let mut items = Vec::new();
        let mut rest = notation.trim();
        while !rest.is_empty() {
            if let Some(inside) = rest.strip_prefix('[') {
                let end = inside.find(']').ok_or("a block is missing its ]")?;
                let (block, after) = (inside[..end].trim(), &inside[end + 1..]);
                if block.contains('[') {
                    return Err("a block cannot hold another block".into());
                }
                items.push(if block.starts_with('(') {
                    let close = block.find(')').ok_or("a collecting block is missing its )")?;
                    Item::Collect { spine: words(&block[1..close]), rest: words(&block[close + 1..]) }
                } else if block.contains(':') {
                    let mut options = BTreeMap::new();
                    for part in block.split(';').filter(|p| !p.trim().is_empty()) {
                        let (letter, controls) = part.split_once(':').ok_or("each variation is a letter, a colon and its controls")?;
                        let mut letters = letter.trim().chars();
                        let (Some(letter), None) = (letters.next().map(|c| c.to_ascii_uppercase()), letters.next()) else {
                            return Err("each variation is named by one letter".into());
                        };
                        if !letter.is_ascii_uppercase() {
                            return Err("each variation is named by one letter".into());
                        }
                        if options.insert(letter, words(controls)).is_some() {
                            return Err(format!("variation {letter} is there twice in one block"));
                        }
                    }
                    Item::Variation(options)
                } else {
                    Item::Free(words(block))
                });
                rest = after.trim_start();
            } else {
                let end = rest.find([' ', '\t', '\n', ',', '[']).unwrap_or(rest.len());
                if end == 0 {
                    rest = rest[1..].trim_start();
                    continue;
                }
                if rest[..end].contains([']', '(', ')', ';', ':']) {
                    return Err(format!("{:?} is not a control", &rest[..end]));
                }
                items.push(Item::Control(rest[..end].to_owned()));
                rest = rest[end..].trim_start();
            }
        }
        let course = Self { items };
        course.unambiguous()?;
        Ok(course)
    }

    fn unambiguous(&self) -> Result<(), String> {
        for (at, item) in self.items.iter().enumerate() {
            let (codes, name): (Vec<&String>, &str) = match item {
                Item::Control(_) => continue,
                Item::Variation(options) => {
                    if options.len() < 2 {
                        return Err("a block of variations needs two at least".into());
                    }
                    continue;
                }
                Item::Free(set) => (set.iter().collect(), "a free-order block"),
                Item::Collect { spine, rest } => (spine.iter().chain(rest).collect(), "a collecting block"),
            };
            if codes.len() < 2 {
                return Err(format!("{name} needs two controls at least"));
            }
            let mut seen = HashSet::new();
            if let Some(twice) = codes.iter().find(|c| !seen.insert(**c)) {
                return Err(format!("control {twice} is in one block twice"));
            }
            if let Some(Item::Control(next)) = self.items.get(at + 1)
                && codes.contains(&next)
            {
                return Err(format!("control {next} is both in a block and right after it"));
            }
        }
        if self.variations().len() >= MOST_VARIATIONS {
            return Err(format!("more than {MOST_VARIATIONS} variations"));
        }
        Ok(())
    }

    /// Whether it is an ordinary list of controls.
    pub fn is_plain(&self) -> bool {
        self.items.iter().all(|i| matches!(i, Item::Control(_)))
    }

    pub fn has_variations(&self) -> bool {
        self.items.iter().any(|i| matches!(i, Item::Variation(_)))
    }

    /// Every code a runner can be given: a letter per block, `AABD`. One empty code where there
    /// are no variations.
    pub fn variations(&self) -> Vec<String> {
        let mut codes = vec![String::new()];
        for item in &self.items {
            if let Item::Variation(options) = item {
                codes = codes
                    .iter()
                    .flat_map(|code| options.keys().map(move |letter| format!("{code}{letter}")))
                    .take(MOST_VARIATIONS)
                    .collect();
            }
        }
        codes
    }

    /// The letters of each block of variations, in the order of the blocks.
    pub fn letters(&self) -> Vec<Vec<char>> {
        self.items
            .iter()
            .filter_map(|i| if let Item::Variation(options) = i { Some(options.keys().copied().collect()) } else { None })
            .collect()
    }

    /// The blocks of variations alone, as text: the same for two courses that share their loops.
    pub fn loops(&self) -> String {
        self.items
            .iter()
            .filter_map(|i| if let Item::Variation(options) = i { Some(format!("{options:?}")) } else { None })
            .collect()
    }

    /// What one member of a collecting team would run, the sharing out done evenly: for a rehearsal.
    pub fn share_of(&self, place: usize, size: usize) -> Vec<String> {
        let mut out = Vec::new();
        for item in &self.items {
            match item {
                Item::Control(code) => out.push(code.clone()),
                Item::Variation(options) => out.extend(options.values().next().cloned().unwrap_or_default()),
                Item::Free(all) => out.extend(all.iter().cloned()),
                Item::Collect { spine, rest } => {
                    out.extend(spine.iter().cloned());
                    out.extend(rest.iter().skip(place % size.max(1)).step_by(size.max(1)).cloned());
                }
            }
        }
        out
    }

    /// What a team has to bring home between them: the rest of every collecting block.
    pub fn to_collect(&self) -> Vec<String> {
        self.items
            .iter()
            .flat_map(|i| if let Item::Collect { rest, .. } = i { rest.clone() } else { Vec::new() })
            .collect()
    }

    /// The course with its variations settled by `code`; a block the code does not reach, or names
    /// wrongly, takes its first.
    pub fn settled(&self, code: &str) -> Self {
        let mut letters = code.chars();
        let mut items = Vec::with_capacity(self.items.len());
        for item in &self.items {
            match item {
                Item::Variation(options) => {
                    let letter = letters.next().map(|c| c.to_ascii_uppercase());
                    let chosen = letter.and_then(|l| options.get(&l)).or_else(|| options.values().next());
                    items.extend(chosen.into_iter().flatten().cloned().map(Item::Control));
                }
                other => items.push(other.clone()),
            }
        }
        Self { items }
    }

    /// Every control of one variation in the order it is written: what is printed, exported, and
    /// kept as the course's plain `controls`.
    pub fn written(&self, code: &str) -> Vec<String> {
        self.settled(code)
            .items
            .into_iter()
            .flat_map(|item| match item {
                Item::Control(code) => vec![code],
                Item::Free(set) => set,
                Item::Collect { mut spine, rest } => {
                    spine.extend(rest);
                    spine
                }
                Item::Variation(_) => Vec::new(),
            })
            .collect()
    }

    /// The course less the controls taken out of the round.
    pub fn without(&self, void: &HashSet<String>) -> Self {
        let keep = |set: &Vec<String>| set.iter().filter(|c| !void.contains(*c)).cloned().collect::<Vec<_>>();
        Self {
            items: self
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Control(code) => (!void.contains(code)).then(|| item.clone()),
                    Item::Variation(options) => {
                        Some(Item::Variation(options.iter().map(|(l, set)| (*l, keep(set))).collect()))
                    }
                    Item::Free(set) => Some(Item::Free(keep(set))),
                    Item::Collect { spine, rest } => Some(Item::Collect { spine: keep(spine), rest: keep(rest) }),
                })
                .collect(),
        }
    }

    /// **What a card was owed**, by the variation drawn for its runner. With none drawn the card
    /// says which was run: the one it completes, else the one it comes closest to.
    /// `team`: a collecting block's rest is the team's to find, and owed by nobody alone.
    pub fn owed(&self, punches: &[String], drawn: Option<&str>, team: bool) -> Owed {
        if !self.has_variations() {
            let (controls, _, collected) = self.taken(punches, team);
            return Owed { controls, collected, ..Default::default() };
        }
        let codes = self.variations();
        let read = |code: &str| self.settled(code).taken(punches, team);
        if let Some(drawn) = drawn.map(str::trim).filter(|d| !d.is_empty()) {
            let (controls, missed, collected) = read(drawn);
            let ran = (missed > 0)
                .then(|| codes.iter().find(|code| !code.eq_ignore_ascii_case(drawn) && read(code).1 == 0).cloned())
                .flatten();
            return Owed { controls, variation: drawn.to_uppercase(), ran, collected };
        }
        let closest = codes.iter().min_by_key(|code| read(code).1).cloned().unwrap_or_default();
        let (controls, _, collected) = read(&closest);
        Owed { controls, variation: closest, ran: None, collected }
    }

    /// The controls in the order the card has them, how many it lacks, and what it collected.
    ///
    /// Each block is taken as early as the card allows, which leaves the most of it for the rest;
    /// a control punched too early is then an extra punch, as on any course. A collecting block's
    /// window is as long as it can be: from the control before it to the last moment the rest of
    /// the course could still be run.
    fn taken(&self, punches: &[String], team: bool) -> (Vec<String>, usize, Vec<String>) {
        let next = |code: &str, from: usize| (from..punches.len()).find(|i| punches[*i] == code);
        let mut out = Vec::new();
        let mut missed = 0;
        let mut collected = Vec::new();
        let mut at = 0;
        for (index, item) in self.items.iter().enumerate() {
            let (spine, set): (&[String], &[String]) = match item {
                Item::Control(code) => {
                    match next(code, at) {
                        Some(i) => at = i + 1,
                        None => missed += 1,
                    }
                    out.push(code.clone());
                    continue;
                }
                Item::Free(set) => (&[], set),
                Item::Collect { spine, rest } => (spine, rest),
                Item::Variation(_) => continue,
            };
            let from = at;
            let mut found: Vec<(usize, String)> = Vec::new();
            let mut lacking = Vec::new();
            let mut along = from;
            for code in spine {
                match next(code, along) {
                    Some(i) => {
                        found.push((i, code.clone()));
                        along = i + 1;
                    }
                    None => lacking.push(code.clone()),
                }
            }
            at = along;
            if team && matches!(item, Item::Collect { .. }) {
                let until = self.latest_after(index, punches);
                for code in set {
                    if let Some(i) = next(code, from).filter(|i| *i < until) {
                        found.push((i, code.clone()));
                        collected.push(code.clone());
                    }
                }
            } else {
                for code in set {
                    match next(code, from) {
                        Some(i) => {
                            found.push((i, code.clone()));
                            at = at.max(i + 1);
                        }
                        None => lacking.push(code.clone()),
                    }
                }
            }
            found.sort();
            missed += lacking.len();
            out.extend(found.into_iter().map(|(_, code)| code));
            out.extend(lacking);
        }
        (out, missed, collected)
    }

    /// The last place on the card from which everything after item `index` can still be run.
    fn latest_after(&self, index: usize, punches: &[String]) -> usize {
        let mut until = punches.len();
        let last = |code: &str, before: usize| (0..before).rev().find(|i| punches[*i] == code);
        for item in self.items[index + 1..].iter().rev() {
            let in_order: &[String] = match item {
                Item::Control(code) => std::slice::from_ref(code),
                Item::Collect { spine, .. } => spine,
                Item::Free(set) => {
                    until = set.iter().filter_map(|code| last(code, until)).min().unwrap_or(until);
                    continue;
                }
                Item::Variation(_) => continue,
            };
            for code in in_order.iter().rev() {
                until = last(code, until).unwrap_or(until);
            }
        }
        until
    }
}

/// **What a course's document says, made to agree with itself.** `controls` is what everything
/// reads, so it is always there; `notation` is there only where the course has blocks.
///
/// Controls typed as a plain list — in the grid, by a course file — are the course: blocks written
/// for another list are dropped. Blocks typed among the controls become the notation.
pub fn settle(doc: &mut Value) -> Result<(), crate::Invalid> {
    let typed: Vec<String> = doc.get("controls").and_then(Value::as_array).map(|c| c.iter().map(text).collect()).unwrap_or_default();
    let joined = typed.join(" ");
    let own = trimmed(doc, "notation");
    let (notation, at) = if joined.contains(['[', ']']) { (joined, "controls") } else { (own, "notation") };
    if notation.is_empty() {
        return Ok(());
    }
    let course = Course::parse(&notation).map_err(|e| crate::Invalid::at(at, &e))?;
    let first = course.variations().into_iter().next().unwrap_or_default();
    let written = course.written(&first);
    let replaced = at == "notation" && !typed.is_empty() && typed != written;
    let blocks = !course.is_plain() && !replaced;
    doc["notation"] = if blocks { json!(notation) } else { Value::Null };
    if !replaced {
        doc["controls"] = json!(written);
    }
    Ok(())
}

/// Deals variations over runners in starting order: as evenly as the numbers allow, two in a row
/// never the same, and the runners of one club different ones for as long as there are any.
pub fn deal(codes: &[String], clubs_in_order: &[String], seed: i64) -> Vec<String> {
    if codes.is_empty() {
        return vec![String::new(); clubs_in_order.len()];
    }
    let codes = crate::helpers::shuffle(codes.to_vec(), seed);
    let mut used = vec![0usize; codes.len()];
    let mut by_club: std::collections::HashMap<&str, Vec<usize>> = Default::default();
    let mut before = usize::MAX;
    clubs_in_order
        .iter()
        .map(|club| {
            let least = used.iter().min().copied().unwrap_or(0);
            let mates = by_club.get(club.as_str());
            let pick = (0..codes.len())
                .min_by_key(|i| {
                    let with_mates = if club.is_empty() { 0 } else { mates.map_or(0, |m| m.iter().filter(|j| *j == i).count()) };
                    (used[*i] > least + 1, codes.len() > 1 && *i == before, with_mates, used[*i], *i)
                })
                .unwrap_or(0);
            used[pick] += 1;
            by_club.entry(club).or_default().push(pick);
            before = pick;
            codes[pick].clone()
        })
        .collect()
}

/// Where a stage's controls are, with the course's own start and finish.
#[derive(Default)]
struct Ground {
    at: std::collections::HashMap<String, (f64, f64)>,
    start: Option<(f64, f64)>,
    finish: Option<(f64, f64)>,
}

impl Ground {
    fn of(request: &crate::Request<'_>, input: &serde_json::Map<String, Value>) -> Self {
        let stage_id = input.get("stage_id").map(text).unwrap_or_default();
        let Some(doc) = request.data.get("control_positions").iter().find(|d| field(d, "stage_id") == stage_id) else {
            return Self::default();
        };
        let mut out = Self::default();
        let mut ends: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
        for control in doc.get("controls").and_then(Value::as_array).into_iter().flatten() {
            let (Some(x), Some(y)) = (control["x"].as_f64(), control["y"].as_f64()) else { continue };
            out.at.insert(field(control, "code"), (x, y));
            ends.entry(field(control, "kind")).or_default().push((x, y));
        }
        // The course's own, else the only one there is.
        let end = |key: &str, kind: &str| {
            let own = input.get(key).map(text).and_then(|code| out.at.get(&code).copied());
            own.or_else(|| ends.get(kind).filter(|all| all.len() == 1).map(|all| all[0]))
        };
        let (start, finish) = (end("map_start", "Start"), end("map_finish", "Finish"));
        (out.start, out.finish) = (start, finish);
        out
    }

    fn between(points: impl IntoIterator<Item = (f64, f64)>) -> i64 {
        let points: Vec<(f64, f64)> = points.into_iter().collect();
        points.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum::<f64>().round() as i64
    }

    /// A course in straight lines, start to finish; nothing where a control's place is not known.
    fn along(&self, controls: &[String]) -> Option<i64> {
        let on: Option<Vec<(f64, f64)>> = controls.iter().map(|c| self.at.get(c).copied()).collect();
        let on = on.filter(|on| !on.is_empty())?;
        Some(Self::between(self.start.into_iter().chain(on).chain(self.finish)))
    }
}

impl Course {
    /// Each block of variations with how long each way through it is, from the control before it to
    /// the one after — what there is to balance.
    fn blocks(&self, ground: &Ground) -> Vec<Value> {
        let place = |item: Option<&Item>, last: bool| match item {
            Some(Item::Control(code)) => ground.at.get(code).copied(),
            Some(Item::Variation(options)) => {
                let codes = options.values().next()?;
                if last { codes.last() } else { codes.first() }.and_then(|c| ground.at.get(c).copied())
            }
            Some(_) => None,
            None => if last { ground.start } else { ground.finish },
        };
        self.items
            .iter()
            .enumerate()
            .filter_map(|(n, item)| if let Item::Variation(options) = item { Some((n, options)) } else { None })
            .map(|(n, options)| {
                let before = if n == 0 { ground.start } else { place(self.items.get(n - 1), true) };
                let after = place(self.items.get(n + 1), false);
                let lengths: serde_json::Map<String, Value> = options
                    .iter()
                    .map(|(letter, controls)| {
                        let on: Option<Vec<(f64, f64)>> = controls.iter().map(|c| ground.at.get(c).copied()).collect();
                        let length = on.map(|on| Ground::between(before.into_iter().chain(on).chain(after)));
                        (letter.to_string(), json!(length))
                    })
                    .collect();
                json!({ "item": n, "lengths": lengths })
            })
            .collect()
    }
}

/// `course_variations`: every variation of one course with its controls, for printing and checking.
pub fn variations_of(request: &crate::Request<'_>) -> anyhow::Result<Value> {
    let input = request.input_object();
    let typed = input.get("notation").map(text).filter(|n| !n.trim().is_empty());
    let course = match typed {
        Some(notation) => match Course::parse(&notation) {
            Ok(course) => course,
            Err(message) => return Ok(json!({ "error": message })),
        },
        None => {
            let id = input.get("course_id").map(text).unwrap_or_default();
            request.data.get("courses").iter().find(|c| field(c, "id") == id).map(Course::of).unwrap_or_default()
        }
    };
    let ground = Ground::of(request, input);
    let items: Vec<Value> = course
        .items
        .iter()
        .map(|item| match item {
            Item::Control(code) => json!({ "control": code }),
            Item::Variation(options) => json!({ "variation": options.iter().map(|(l, c)| (l.to_string(), json!(c))).collect::<serde_json::Map<_, _>>() }),
            Item::Free(set) => json!({ "free": set }),
            Item::Collect { spine, rest } => json!({ "spine": spine, "collect": rest }),
        })
        .collect();
    let mut out = json!({
        "items": items,
        "variations": course
            .variations()
            .into_iter()
            .map(|code| {
                let controls = course.written(&code);
                json!({ "length_m": ground.along(&controls), "controls": controls, "code": code })
            })
            .collect::<Vec<_>>(),
    });
    out["blocks"] = json!(course.blocks(&ground));
    // A card tried against it, as it would be at the finish.
    if let Some(card) = input.get("card").map(text).filter(|c| !c.trim().is_empty()) {
        let punches: Vec<String> = card.split([' ', ',', '\n']).filter(|w| !w.is_empty()).map(str::to_owned).collect();
        let owed = course.owed(&punches, input.get("drawn").map(text).as_deref(), false);
        let missing: Vec<&String> = {
            let mut at = 0;
            owed.controls
                .iter()
                .filter(|c| match (at..punches.len()).find(|i| punches[*i] == **c) {
                    Some(i) => {
                        at = i + 1;
                        false
                    }
                    None => true,
                })
                .collect()
        };
        out["tried"] = json!({ "missing": missing, "variation": owed.variation, "ran": owed.ran });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORKED: &str = "31 32 [A: 34; B: 35 36; C: 37] 38 [A: 39 40; B: 41; C: 42] 44 45 [A: 50; B: 55] 52 [A: 51; B: 53; C: 62; D: 80] 100";

    fn card(codes: &str) -> Vec<String> {
        codes.split(' ').map(str::to_owned).collect()
    }

    fn lacks(course: &str, codes: &str, drawn: Option<&str>) -> usize {
        let course = Course::parse(course).unwrap();
        let course = drawn.map_or(course.clone(), |d| course.settled(d));
        course.taken(&card(codes), false).1
    }

    #[test]
    fn a_variation_is_one_of_its_options() {
        let course = Course::parse(FORKED).unwrap();
        assert_eq!(course.variations().len(), 3 * 3 * 2 * 4);
        assert_eq!(course.written("AABD").join(" "), "31 32 34 38 39 40 44 45 55 52 80 100");
        assert_eq!(lacks(FORKED, "31 32 34 38 39 40 44 45 55 52 80 100", Some("AABD")), 0);
    }

    #[test]
    fn the_wrong_map_is_named_and_is_still_the_wrong_map() {
        let course = Course::parse(FORKED).unwrap();
        let ran = card("31 32 35 36 38 41 44 45 50 52 62 100");
        let owed = course.owed(&ran, Some("aabd"), false);
        assert_eq!((owed.variation.as_str(), owed.ran.as_deref()), ("AABD", Some("BBAC")));
        assert_eq!(owed.controls, course.written("AABD"), "owed what was drawn");
        let undrawn = course.owed(&ran, None, false);
        assert_eq!((undrawn.variation.as_str(), undrawn.controls == ran), ("BBAC", true), "nothing drawn: the card says");
    }

    #[test]
    fn free_order_is_any_order_between_its_neighbours() {
        let course = "31 32 [33 35 36 38] 40 100";
        assert_eq!(lacks(course, "31 32 36 33 38 35 40 100", None), 0);
        assert_eq!(lacks(course, "31 32 36 33 38 40 35 100", None), 1, "40 only counts after all of them");
        assert_eq!(lacks(course, "33 31 32 36 38 35 40 100", None), 1, "nor do they before the block");
        assert_eq!(lacks("31 [33 35] 36 100", "31 33 36 35 36 100", None), 0, "an early visit is an extra punch");
        assert_eq!(lacks("31 [33 35] [40 41] 100", "31 35 33 41 40 100", None), 0, "two blocks in a row");
        let taken = Course::parse(course).unwrap().taken(&card("31 32 36 33 38 35 40 100"), false).0;
        assert_eq!(taken.join(" "), "31 32 36 33 38 35 40 100", "owed in the order they were taken");
    }

    #[test]
    fn a_team_collects_inside_the_window() {
        let course = Course::parse("31 [(32 33 34 35) 40 41 42 43] 100").unwrap();
        let owed = |codes: &str| {
            let owed = course.owed(&card(codes), None, true);
            let missed = course.taken(&card(codes), true).1;
            (missed, owed.collected.join(" "))
        };
        assert_eq!(owed("31 32 40 33 34 35 41 100"), (0, "40 41".into()));
        assert_eq!(owed("31 32 33 34 35 100"), (0, String::new()), "collecting nothing is valid");
        assert_eq!(owed("40 31 32 33 34 35 100 41"), (0, String::new()), "before the first and after the last is outside");
        assert_eq!(owed("31 32 33 34 41 100"), (1, "41".into()), "35 is compulsory");
        assert_eq!(owed("31 32 33 34 35 100 42 100").1, "42", "the last 100 closes the window");
    }

    #[test]
    fn what_could_be_read_two_ways_is_refused() {
        for (course, why) in [
            ("31 [33 35] 33", "right after"),
            ("31 [33 33] 40", "twice"),
            ("31 [A: 33] 40", "two at least"),
            ("31 [A: 33; A: 34] 40", "twice"),
            ("31 [33 34", "missing"),
            ("31 [(33 34 40] 41", "missing"),
            ("31 ] 40", "not a control"),
        ] {
            let error = Course::parse(course).expect_err(course);
            assert!(error.contains(why), "{course}: {error}");
        }
    }

    #[test]
    fn a_document_agrees_with_itself() {
        let mut doc = json!({ "controls": ["31", "[A:", "33;", "B:", "34]", "40"] });
        settle(&mut doc).unwrap();
        assert_eq!(doc, json!({ "controls": ["31", "33", "40"], "notation": "31 [A: 33; B: 34] 40" }));
        let mut again = doc.clone();
        settle(&mut again).unwrap();
        assert_eq!(again, doc);
        // A course file re-imported with another course: the blocks were for the old one.
        doc["controls"] = json!(["31", "50", "40"]);
        settle(&mut doc).unwrap();
        assert_eq!(doc, json!({ "controls": ["31", "50", "40"], "notation": null }));
        let mut edited = json!({ "controls": [], "notation": "31 [33 34] 40" });
        settle(&mut edited).unwrap();
        assert_eq!(edited["controls"], json!(["31", "33", "34", "40"]));
        assert!(settle(&mut json!({ "notation": "31 [33" })).is_err());
    }

    #[test]
    fn variations_are_dealt_evenly_and_apart() {
        let codes: Vec<String> = ["A", "B", "C", "D"].map(str::to_owned).to_vec();
        for seed in 1..40 {
            let clubs: Vec<String> = "aabacbbaacddabca".chars().map(|c| c.to_string()).collect();
            let dealt = deal(&codes, &clubs, seed);
            let count = |code: &str| dealt.iter().filter(|d| *d == code).count();
            let counts: Vec<usize> = codes.iter().map(|c| count(c)).collect();
            assert!(counts.iter().max().unwrap() - counts.iter().min().unwrap() <= 2, "{counts:?}");
            assert!(dealt.windows(2).all(|w| w[0] != w[1]));
            let of_b: HashSet<&String> = clubs.iter().zip(&dealt).filter(|(c, _)| *c == "c").map(|(_, d)| d).collect();
            assert_eq!(of_b.len(), clubs.iter().filter(|c| *c == "c").count(), "three club-mates, three variations");
        }
    }
}
