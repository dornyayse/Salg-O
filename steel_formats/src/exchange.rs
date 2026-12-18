//! Reading an entry list, for every format whose entries are people in classes.
//!
//! An IOF entry list is what a national entry system (`e-nevezes.hu`) hands out, and it is
//! exported again whenever somebody enters late, withdraws or corrects a card — so the same
//! file lands on the same event several times before a race. [`plan_import`] compares: an
//! entry the event already has is updated where the file disagrees, one it has never seen is
//! created, nothing is deleted.
//!
//! Nothing is stored from here. It returns a plan, and the caller creates the classes first
//! and then the people against the ids it got back — one operation, so an import that turns
//! out to be the wrong file is one press to undo. What a format
//! has of its own in it is [`EntryShape`].
//!
//! **Once a draw has left vacant places, newcomers take them.** Somebody the portal entered
//! late is put into a vacant place of their class — its start minute and bib — rather than
//! arriving with neither, and somebody the portal moved to another class takes a vacant place
//! there and leaves theirs vacant. When a class has none left the whole import is refused,
//! naming who did not fit: a late entry with no start is a problem on the day, and finding it
//! at the start is the worst time.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{Whose, field, text, whose};
use crate::iof;

/// What differs between the formats that import entries.
pub struct EntryShape {
    /// A class the file names and the event lacks, as the format stores a new one.
    pub new_class: fn(&str) -> Value,
    /// Whether entries carry a gender (`sex`, `M`/`F`).
    pub sex: bool,
    /// Whether entries keep the person's email (`email`), off `Person/Contact`.
    pub email: bool,
    /// Whether the format holds vacant places (`vacant`) that newcomers are put into — see
    /// the module header.
    pub vacancies: bool,
    /// The event's rounds in race order, where an entry may run some and not others: a file's
    /// `RaceNumber` *n* is the *n*-th, written to the entry's `stage_ids`. `None` for a format
    /// whose entries run every round.
    pub rounds: Option<fn(&Request<'_>) -> Vec<String>>,
}

/// The rounds a file enters somebody for, as `stage_ids`: `None` where the file does not say
/// (no `RaceNumber`, or a format without the idea), empty where it names every round — which
/// is what an entry with no rounds means already — else those rounds' ids. A race number with
/// no round behind it is left out rather than refused: the event may not have added it yet.
fn rounds_entered(races: &[u32], rounds: &[String]) -> Option<Vec<String>> {
    if races.is_empty() || rounds.len() < 2 {
        return None;
    }
    let mut ids: Vec<String> = Vec::new();
    for n in races {
        if let Some(id) = (*n as usize).checked_sub(1).and_then(|i| rounds.get(i))
            && !ids.contains(id)
        {
            ids.push(id.clone());
        }
    }
    if ids.len() == rounds.len() { Some(Vec::new()) } else { Some(ids) }
}

/// An entry's rounds as stored, for comparing with a file's: absent and empty are one answer.
fn held_rounds(entry: &Value) -> Vec<String> {
    entry.get("stage_ids").and_then(Value::as_array).map(|ids| ids.iter().map(text).collect()).unwrap_or_default()
}

/// Whether an entry is a place held for nobody yet.
fn is_vacant(entry: &Value) -> bool {
    matches!(entry.get("vacant"), Some(Value::Bool(true)))
        || matches!(entry.get("vacant"), Some(Value::String(s)) if s == "true")
}

/// The fields that make an entry somebody rather than a place: everything but where the place
/// is (`id`, `category_id`, `bib`) and whether it is vacant. What moves with a person into a
/// vacant place of another class.
fn person_fields(entry: &Value) -> serde_json::Map<String, Value> {
    entry
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "id" | "category_id" | "bib" | "vacant"))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// What the source last said for `key` on a held entry: the value kept when somebody
/// corrected it by hand ([`ColumnSpec::keeps_original`](crate::ColumnSpec::keeps_original)),
/// else the value itself. A file is compared with this, not with the correction — the file
/// still says what it said, and that is not a reason to undo the edit or to fail to
/// recognise the person.
fn sourced(entry: &Value, key: &str) -> String {
    entry
        .get(crate::ORIGINALS_FIELD)
        .and_then(|o| o.get(key))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| field(entry, key))
}

/// Whether `key` on a held entry is a hand correction of what its source gave.
fn corrected(entry: &Value, key: &str) -> bool {
    entry.get(crate::ORIGINALS_FIELD).and_then(|o| o.get(key)).is_some()
        && sourced(entry, key) != field(entry, key)
}

/// How an entry in a file is recognised as somebody the event already has.
///
/// Three keys, tried in this order, because no single one survives everything a real entry
/// list does between exports:
///
/// * **The entering system's person id.** The strongest, because it survives both a changed
///   card and a corrected spelling — but this file's own export carries one for only 26 of
///   42 entries, so it cannot be the only rule.
/// * **The card.** Present on every entry here, and what an operator thinks in. Fails when
///   somebody's chip changed between exports, which is exactly what the person id covers.
/// * **The name.** The last resort, and the one that catches a changed card on an entry with
///   no person id. Two different people with one name in one event would be merged by this;
///   that is rarer than a chip being swapped, and the two stronger keys are tried first.
///
/// Both halves have to be exhausted in order, per entry, or a file where one person gained a
/// person id would match nobody and arrive as a duplicate.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Person(String),
    Card(String),
    Name(String),
}

/// The keys one entry can be found by, strongest first.
fn keys_of(person_id: &str, card: &str, last: &str, first: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    if !person_id.trim().is_empty() {
        keys.push(Key::Person(person_id.trim().to_owned()));
    }
    if !card.trim().is_empty() {
        keys.push(Key::Card(card.trim().to_owned()));
    }
    let name = format!("{} {}", last.trim(), first.trim()).trim().to_lowercase();
    if !name.is_empty() {
        keys.push(Key::Name(name));
    }
    keys
}

/// Reads an IOF entry list and works out what to create, what to change, and what to leave.
///
/// # Re-importing is the normal case, not the exception
///
/// An entry list is exported again whenever somebody enters late, withdraws, or corrects a
/// chip number — so the same file lands on the same event several times before a race, each
/// time slightly different. Importing it twice used to mean forty-two people twice.
///
/// So this compares. An entry the event already has is **updated** where the file disagrees
/// and **left alone** where it does not; one it has never seen is **created**. Nothing is
/// deleted: a person missing from a later export has withdrawn, been removed from the file
/// by their club, or the organiser is importing a partial list, and those are three different
/// things with one appearance. Withdrawal is a status somebody sets, and it survives this.
///
/// # What a re-import will and will not overwrite
///
/// Only the fields the file carries: the two name halves, the club, the card and the class —
/// and a card the file leaves empty is left as it is.
/// A status set at the desk, a card corrected by hand *and* since corrected in the file too —
/// those are the file's to change. A status is never touched, because the file has no opinion
/// about it and a runner marked DNF must not come back to life because somebody re-imported.
pub fn plan_import(request: &Request<'_>, shape: &EntryShape) -> Result<Value> {
    let xml = request.input.get("xml").map(text).unwrap_or_default();
    if xml.trim().is_empty() {
        bail!("no XML was supplied");
    }
    let doc = iof::parse(&xml)?;
    let rounds = shape.rounds.map(|of| of(request)).unwrap_or_default();
    // **The races this file speaks for**: every race number any of its entries names. A list
    // exported for Sunday alone has an opinion about Sunday and none about Saturday, so a
    // re-import changes a held entry's Sunday and leaves its Saturday as it was — rather
    // than taking Saturday away from everybody running both days.
    let mut file_races: Vec<u32> = doc.classes.iter().flat_map(|c| c.people.iter()).flat_map(|p| p.races.iter().copied()).collect();
    file_races.sort_unstable();
    file_races.dedup();
    let spoken_for: Vec<String> = rounds_entered(&file_races, &rounds)
        .map(|ids| if ids.is_empty() { rounds.clone() } else { ids })
        .unwrap_or_default();

    // Matched on the trimmed name, which is what a person reads and what the file writes.
    // Two classes whose names differ only in spacing are one class to everybody involved.
    let categories = request.data.get("categories");
    let existing_names: std::collections::HashSet<String> =
        categories.iter().map(|c| field(c, "name").trim().to_owned()).collect();
    // Which class each competitor is in, by name, so the comparison below is name-to-name
    // rather than name-to-id: the file only ever says a name.
    let class_of: std::collections::HashMap<String, String> = categories
        .iter()
        .map(|c| (field(c, "id"), field(c, "name").trim().to_owned()))
        .collect();

    // Everybody already entered, findable by each of the three keys.
    let entered = request.data.get("competitors");

    // The vacant places still free, per class, in start order: the earliest start minute
    // first, then the bib; a place with no start (a free-start class's spare map) last.
    let vacancies = shape.vacancies && entered.iter().any(is_vacant);
    let mut first_minute: std::collections::HashMap<String, i64> = Default::default();
    for row in request.data.get("start_list") {
        if let Some(minute) = row.get("start_minute").and_then(crate::helpers::integer) {
            let at = first_minute.entry(field(row, "competitor_id")).or_insert(minute);
            *at = (*at).min(minute);
        }
    }
    let mut free_places: std::collections::HashMap<String, std::collections::VecDeque<usize>> =
        Default::default();
    if vacancies {
        let mut places: Vec<usize> = (0..entered.len()).filter(|&i| is_vacant(&entered[i])).collect();
        places.sort_by_key(|&i| {
            let place = &entered[i];
            let bib = field(place, "bib");
            (
                first_minute.get(&field(place, "id")).copied().unwrap_or(i64::MAX),
                bib.parse::<i64>().unwrap_or(i64::MAX),
                field(place, "id"),
            )
        });
        for i in places {
            free_places.entry(field(&entered[i], "category_id")).or_default().push_back(i);
        }
    }
    // A class's id by its name, for finding a vacant place in the class a file names.
    let class_by_name: std::collections::HashMap<String, String> =
        class_of.iter().map(|(id, name)| (name.clone(), id.clone())).collect();
    // Whoever could not be given a place, said all at once rather than one per attempt.
    let mut no_place: Vec<String> = Vec::new();
    // **A place in a round they run**, where rounds are a thing (`EntryShape::rounds`): a spare
    // map is printed for one round, and somebody in for Sunday alone given Saturday's has a
    // minute on a day they are not running. `wanted` empty is every round — any place will do.
    let mut take_place = |class_name: &str, wanted: &[String]| -> Option<usize> {
        let queue = free_places.get_mut(class_by_name.get(class_name)?)?;
        let at = queue.iter().position(|&i| {
            wanted.is_empty() || rounds.is_empty() || wanted.iter().any(|r| crate::multiday::enters(&entered[i], r))
        })?;
        queue.remove(at)
    };
    // Entries emptied into vacant places, written whole rather than merged.
    let mut replace: Vec<Value> = Vec::new();
    let mut filled = 0usize;
    let mut moved_into = 0usize;
    let mut by_key: std::collections::HashMap<Key, usize> = Default::default();
    for (index, person) in entered.iter().enumerate() {
        for key in keys_of(
            &sourced(person, "person_id"),
            &field(person, "si_card"),
            &field(person, "last_name"),
            &field(person, "first_name"),
        ) {
            // First wins, so two entries sharing a card stay deterministic rather than
            // depending on the order the store handed them over.
            by_key.entry(key).or_insert(index);
        }
    }

    // Who has already had a card read for them.
    //
    // By the one rule the rest of the format uses (`helpers::whose`): a statement at the desk
    // beats the number, and otherwise the number on the card answers. Built once — a race is
    // hundreds of reads and hundreds of entries, and asking per entry would be the shape this
    // codebase avoids everywhere else.
    let mut by_card: std::collections::HashMap<String, usize> = Default::default();
    for (index, person) in entered.iter().enumerate() {
        let card = field(person, "si_card");
        if !card.trim().is_empty() {
            by_card.entry(card.trim().to_owned()).or_insert(index);
        }
    }
    let mut has_been_read: std::collections::HashSet<usize> = Default::default();
    for readout in request.readouts {
        match whose(readout) {
            Whose::Stated(id) => {
                if let Some(index) = entered.iter().position(|p| field(p, "id") == id) {
                    has_been_read.insert(index);
                }
            }
            Whose::Nobody => {}
            Whose::ByCard if !crate::helpers::cards_tied_in(request, &field(readout, "stage_id")) => {}
            Whose::ByCard => {
                let card = field(readout, "card_number");
                if let Some(index) = by_card.get(card.trim()) {
                    has_been_read.insert(*index);
                }
            }
        }
    }

    let mut new_categories: Vec<Value> = Vec::new();
    // Existing classes the file gives an id for that they do not hold yet — see `iof_id`.
    let mut category_updates: Vec<Value> = Vec::new();
    let mut named: std::collections::HashSet<String> = Default::default();
    let mut create = Vec::new();
    let mut update = Vec::new();
    let mut unchanged = 0usize;
    // Cards the file disagreed with and did not get to change, because the entry already has
    // a run against the number it holds. Counted so the screen can say so: quietly declining
    // to do what a file said is worth a line.
    let mut kept_cards = 0usize;
    // An existing entry is claimed once: two rows in one file matching one person is a file
    // with a duplicate in it, and the second should arrive as its own entry rather than
    // overwriting the first.
    let mut claimed: std::collections::HashSet<usize> = Default::default();

    for class in &doc.classes {
        let class_name = class.name.trim().to_owned();
        if class_name.is_empty() {
            continue;
        }
        // **The entering system's id for the class**, kept as `iof_id`: it is what that system
        // matches a start list it is handed back against, and ours means nothing to it.
        // Filled in or corrected by a file that carries one, never cleared by one that does not.
        let iof_id = class.id.clone().unwrap_or_default();
        if !existing_names.contains(&class_name) {
            if named.insert(class_name.clone()) {
                let mut made = (shape.new_class)(&class_name);
                if !iof_id.is_empty() {
                    made["iof_id"] = json!(iof_id);
                }
                new_categories.push(made);
            }
        } else if !iof_id.is_empty() && named.insert(class_name.clone()) {
            for held in categories.iter().filter(|c| field(c, "name").trim() == class_name) {
                if field(held, "iof_id") != iof_id {
                    category_updates
                        .push(json!({ "id": field(held, "id"), "changes": { "iof_id": iof_id } }));
                }
            }
        }

        for person in &class.people {
            let given = person.given.clone().unwrap_or_default();
            let family = person.family.clone().unwrap_or_default();
            if given.trim().is_empty() && family.trim().is_empty() {
                continue;
            }
            let card = person.card.clone().unwrap_or_default();
            let club = person.club.clone().unwrap_or_default();
            let person_id = person.id.clone().unwrap_or_default();
            let entry_id = person.entry_id.clone().unwrap_or_default();
            let club_id = person.club_id.clone().unwrap_or_default();
            // The year off whatever the file wrote — `1998-04-02`, or the year alone, which
            // is what several Hungarian exports carry. Anything else is left out rather than
            // guessed at: a birth year is optional here, so no year is an ordinary entry and
            // a wrong one is a person aged wrongly on every list they appear on.
            let birth_year = birth_year_of(person.birth_date.as_deref());
            let sex = if shape.sex { person.sex.clone().unwrap_or_default() } else { String::new() };
            let email = if shape.email { person.email.clone().unwrap_or_default() } else { String::new() };
            let stage_ids = rounds_entered(&person.races, &rounds);

            // **Two different entry ids are two different people**, whatever else they share. A
            // hire card handed on, or a chip a club passed to another runner, would otherwise
            // find the card's previous holder and rename them into the newcomer.
            let differs = |index: &usize| {
                let held = &entered[*index];
                let theirs = |key: &str, ours: &str| {
                    let held = sourced(held, key);
                    !ours.is_empty() && !held.is_empty() && held != ours
                };
                theirs("entry_id", &entry_id) || theirs("person_id", &person_id)
            };
            let found = keys_of(&person_id, &card, &family, &given)
                .into_iter()
                .find_map(|key| by_key.get(&key).copied())
                .filter(|index| !claimed.contains(index) && !differs(index));

            let label = format!("{} {} ({class_name})", family.trim(), given.trim());
            let Some(index) = found else {
                if vacancies {
                    let Some(place) = take_place(&class_name, stage_ids.as_deref().unwrap_or_default()) else {
                        no_place.push(label);
                        continue;
                    };
                    claimed.insert(place);
                    let mut changes = serde_json::Map::new();
                    for (key, value) in [
                        ("last_name", json!(family)),
                        ("first_name", json!(given)),
                        ("club", json!(club)),
                        ("si_card", json!(card)),
                        ("person_id", json!(person_id)),
                        ("entry_id", json!(entry_id)),
                        ("club_id", json!(club_id)),
                        ("birth_year", json!(birth_year)),
                        ("sex", json!(sex)),
                        ("email", json!(email)),
                    ] {
                        if !value.is_null() && value != json!("") {
                            changes.insert(key.to_owned(), value);
                        }
                    }
                    changes.insert("vacant".to_owned(), Value::Bool(false));
                    // The file's rounds, and every round where it names none — as the standard
                    // reads a missing `RaceNumber`. Not the spare place's own: that was the round
                    // its map was printed for, not a statement about the person filling it.
                    if rounds.len() > 1 {
                        changes.insert("stage_ids".to_owned(), json!(stage_ids.clone().unwrap_or_default()));
                    }
                    update.push(json!({ "id": field(&entered[place], "id"), "changes": changes }));
                    filled += 1;
                    continue;
                }
                create.push(json!({
                    // The two halves, and **not** a composed `name`: this format writes the
                    // displayed name itself, family first, which is the order a Hungarian
                    // start list is read out in.
                    "last_name": family,
                    "first_name": given,
                    "club": club,
                    "si_card": card,
                    "person_id": person_id,
                    "entry_id": entry_id,
                    "club_id": club_id,
                    "birth_year": birth_year,
                    "sex": sex,
                    "email": email,
                    "category_name": class_name,
                    "stage_ids": stage_ids.clone().unwrap_or_default(),
                }));
                continue;
            };
            claimed.insert(index);

            // Only what the file has an opinion about. A status set at the desk is not in
            // here, and a re-import must not bring a retired runner back to life.
            let held = &entered[index];
            let mut changes = serde_json::Map::new();
            for (key, value) in [
                ("last_name", family.clone()),
                ("first_name", given.clone()),
                ("club", club.clone()),
                ("si_card", card.clone()),
            ] {
                if field(held, key) == value {
                    continue;
                }
                // No card in the file is not an opinion about the card. An export must not
                // empty one handed out at the desk — a hired card given the evening before is
                // exactly what such an export lacks. (No club is one: unaffiliated.)
                if value.trim().is_empty() && key == "si_card" {
                    continue;
                }
                // **A card that has already been read is not the file's to change.**
                //
                // Somebody ran, their stick was read, and the read is tied to this entry by
                // that number. A later export that still says their old chip — or their club
                // has since corrected it to a third one — would, applied, cut the entry away
                // from the run it already has: the results lose a competitor and a card
                // appears as unclaimed, both on race day and both hours after the cause.
                //
                // The desk is what put the number right, and it stands. Everything else in
                // the file still applies to them; only the card is held.
                if key == "si_card" && has_been_read.contains(&index) {
                    kept_cards += 1;
                    continue;
                }
                changes.insert(key.to_owned(), Value::String(value));
            }
            // The year, filled in when the file carries one and never cleared by a file that
            // does not. An export that has stopped including birth dates — or one produced by
            // a system that never did — should not empty a column somebody has been filling
            // in by hand at the desk.
            if let Some(year) = birth_year
                && crate::helpers::birth_year(held).flatten() != Some(year)
            {
                changes.insert("birth_year".to_owned(), json!(year));
            }
            // The rounds likewise, where the file names races: a later export that moves
            // somebody from both days to Sunday alone says so in the only place it can. Only
            // the rounds the file speaks for change (`spoken_for`).
            if let Some(ids) = &stage_ids {
                let named: Vec<String> = if ids.is_empty() { rounds.clone() } else { ids.clone() };
                let held_now = held_rounds(held);
                let held_now: Vec<String> = if held_now.is_empty() { rounds.clone() } else { held_now };
                let mut next: Vec<String> = rounds
                    .iter()
                    .filter(|r| if spoken_for.contains(r) { named.contains(r) } else { held_now.contains(r) })
                    .cloned()
                    .collect();
                if next.len() == rounds.len() {
                    next.clear();
                }
                if held_rounds(held) != next {
                    changes.insert("stage_ids".to_owned(), json!(next));
                }
            }
            // The gender likewise: filled in or corrected by a file that says, never cleared
            // by one that does not.
            if !sex.is_empty() && field(held, "sex") != sex {
                changes.insert("sex".to_owned(), Value::String(sex.clone()));
            }
            // The email likewise.
            if !email.is_empty() && field(held, "email") != email {
                changes.insert("email".to_owned(), Value::String(email.clone()));
            }
            // Provenance is filled in when the file starts carrying one, and never cleared:
            // an export that has stopped including person ids should not throw away the
            // identifier that lets the *next* one match.
            //
            // An id corrected by hand stands: the file's value becomes its original, so the
            // grid still says what the source thinks. One the file changes otherwise is
            // written with its original, so the server does not take the change for an edit.
            let mut originals = serde_json::Map::new();
            for (key, value) in [("person_id", person_id), ("entry_id", entry_id), ("club_id", club_id)] {
                if value.is_empty() || sourced(held, key) == value {
                    continue;
                }
                if !corrected(held, key) {
                    changes.insert(key.to_owned(), Value::String(value.clone()));
                }
                originals.insert(key.to_owned(), Value::String(value));
            }
            if !originals.is_empty() {
                let mut kept = held
                    .get(crate::ORIGINALS_FIELD)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                kept.extend(originals);
                changes.insert(crate::ORIGINALS_FIELD.to_owned(), Value::Object(kept));
            }
            // The class, compared by name because a name is all the file says.
            let held_class = class_of.get(&field(held, "category_id")).cloned().unwrap_or_default();
            let moved = held_class != class_name;

            if changes.is_empty() && !moved {
                unchanged += 1;
                continue;
            }
            // Moved to another class after the draw: into a vacant place of that class, with
            // its start and bib, and theirs left vacant. Not once a card has been read for
            // them — the run is tied to this entry, and that is a move for somebody to make.
            if moved && vacancies {
                if has_been_read.contains(&index) {
                    no_place.push(format!("{label}: already read in {held_class}"));
                    continue;
                }
                let theirs = stage_ids.clone().unwrap_or_else(|| held_rounds(held));
                let Some(place) = take_place(&class_name, &theirs) else {
                    no_place.push(label);
                    continue;
                };
                claimed.insert(place);
                let mut person = person_fields(held);
                person.extend(changes);
                person.insert("vacant".to_owned(), Value::Bool(false));
                // Emptied first, so the card is never held by two entries at once.
                let mut left = json!({ "id": field(held, "id"), "category_id": field(held, "category_id"), "vacant": true });
                if !field(held, "bib").is_empty() {
                    left["bib"] = held["bib"].clone();
                }
                replace.push(left);
                update.push(json!({ "id": field(&entered[place], "id"), "changes": person }));
                moved_into += 1;
                continue;
            }
            let mut row = json!({ "id": field(held, "id"), "changes": Value::Object(changes) });
            if moved {
                // Resolved to an id by the caller, once any new class exists.
                row["category_name"] = json!(class_name);
            }
            update.push(row);
        }
    }

    if !no_place.is_empty() {
        bail!(
            "nothing was imported: {} {} no vacant place left in their class — {}. Add vacant places to those classes, or enter them by hand.",
            no_place.len(),
            if no_place.len() == 1 { "entry has" } else { "entries have" },
            no_place.join("; ")
        );
    }

    Ok(json!({
        "event": doc.event,
        // Where the file came from, for the entries' `data_source`: the exporting system's
        // host (`https://www.e-nevezes.hu` → `e-nevezes.hu`), or the standard when it says not.
        "source": source_of(doc.creator.as_deref()),
        "categories": new_categories,
        "category_updates": category_updates,
        "create": create,
        "update": update,
        "unchanged": unchanged,
        "kept_cards": kept_cards,
        "replace": replace,
        "filled": filled,
        "moved": moved_into,
    }))
}

/// The year out of an IOF `BirthDate`, where there is one to have.
///
/// `1998-04-02` and `1998` both answer 1998; anything else answers nothing. Leading four
/// digits rather than a date parse, because the field is a date in the standard and a year
/// in several of the exports that actually land here, and both mean the same thing to a
/// format that only keeps the year.
fn birth_year_of(written: Option<&str>) -> Option<i64> {
    let written = written.unwrap_or_default().trim();
    let head: String = written.chars().take(4).collect();
    if head.len() < 4 || !crate::helpers::is_digits(&head) {
        return None;
    }
    // Nothing after the year, or a separator and the rest of a date. `19984` is neither.
    let separated = matches!(written.as_bytes().get(4), Some(b'-') | Some(b'/') | Some(b'.'));
    if written.len() > 4 && !separated {
        return None;
    }
    // Refused rather than imported where it is not a year anybody was born in, because an
    // entry the format would then reject is an import that fails wholesale on one bad row.
    head.parse().ok().filter(|year| crate::helpers::BIRTH_YEARS.contains(year))
}

/// A file's `creator` as a short name for where an entry came from.
fn source_of(creator: Option<&str>) -> String {
    let creator = creator.unwrap_or_default().trim();
    let host = creator
        .split("://")
        .last()
        .unwrap_or_default()
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() { "IOF XML".to_owned() } else { host.chars().take(40).collect() }
}
