//! Invented data, for a demo event.
//!
//! Shared by every format, which it could not be before: a plugin was one self-contained
//! document — manifest, script, interface — so that a venue machine could be handed one by
//! fetching it, and there was nowhere for two bundles to keep a module in common. The
//! orienteering programme and the field that goes into it were therefore written twice, and
//! the two copies had already begun to differ.
//!
//! Nothing here writes. Each function returns a *plan*, and the caller creates the
//! documents, so an invented field is indistinguishable from an imported one by the time it
//! reaches the database — and goes through the same `validate` on the way.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::helpers::{field, is_digits, shuffle, text};
use crate::Request;

/// The default seed, so two runs of a demo produce the same race.
pub const SEED: i64 = 20260808;

/// Family names to draw invented runners from. Hungarian, because the events are.
pub const FAMILY_NAMES: [&str; 20] = [
    "Kovács", "Szabó", "Tóth", "Horváth", "Varga", "Kiss", "Molnár", "Németh", "Farkas",
    "Balogh", "Papp", "Takács", "Juhász", "Lakatos", "Mészáros", "Oláh", "Simon", "Rácz",
    "Fekete", "Szűcs",
];

pub const GIVEN_NAMES: [&str; 20] = [
    "Anna", "Béla", "Csaba", "Dóra", "Eszter", "Ferenc", "Gábor", "Hanna", "István", "Judit",
    "Katalin", "László", "Márton", "Nóra", "Orsolya", "Péter", "Réka", "Sándor", "Tímea",
    "Zoltán",
];

/// One of these is empty on purpose: a runner with no club is an ordinary entry, and a demo
/// where everybody has one hides every place that assumed otherwise.
pub const CLUBS: [&str; 8] = [
    "Tatabányai SC",
    "Budapesti TE",
    "Szegedi VSE",
    "Debreceni EAC",
    "Pécsi VSK",
    "Győri AC",
    "Miskolci SE",
    "",
];

/// The classes a club actually runs, and the starts they go from.
///
/// # The programme, in the order a real one fills up
///
/// Age classes are `M`/`F` (or `F`/`N` in Hungarian) then an age then a difficulty letter:
/// `E` elite, then `A`, `B`, `C`, `D` weakest. Which exist is not arbitrary — **B first,
/// then E, then A, then C, then D** — because that is the order a programme grows in: every
/// age has a B, the strong runners get an E, and the easier letters appear where there are
/// children to enter them. `D` is a young-age class; `M10DK` is the taped course for the
/// smallest. The open classes — advanced, beginner, taped, and the `M15-18C` clubs run for
/// teenagers — come last because they are added once the age classes exist.
///
/// Asked for more classes than a programme has, it starts numbering the popular ones:
/// `M21B-1`, `M21B-2`. Real events do this when a class is too big for one start.
///
/// # Random, but not arbitrary
///
/// The order *within* each difficulty band is shuffled from the caller's seed, so two demo
/// events do not have the same programme; the bands themselves are not shuffled, because
/// their order is the domain rule above.
///
/// # Starts
///
/// About **28% as many start controls as classes**, so three or four classes leave from
/// each. Everybody on one control is not a start list, it is a queue; one control each and
/// there is nothing to arrange.
pub fn orienteering_programme(request: &Request<'_>) -> Vec<Value> {
    let count = request.setting_i64("category_count", 40).clamp(1, 300) as usize;
    let seed = request.setting_i64("seed", SEED);
    let hungarian = request.setting_str("naming", "en") == "hu";

    // Férfi and Nő where the event is Hungarian, which is what the entry list will be read
    // out in.
    let male = if hungarian { "F" } else { "M" };
    let female = if hungarian { "N" } else { "F" };
    let ages = [10, 12, 14, 16, 18, 20, 21, 35, 40, 45, 50, 55, 65, 70, 75, 80];

    let mut names: Vec<String> = Vec::new();
    for (index, letter) in ["B", "E", "A", "C", "D"].iter().enumerate() {
        let mut band = Vec::new();
        for age in ages {
            // D is the easiest course and exists for the youngest only: a D at M50 is not a
            // class any club publishes.
            if *letter == "D" && age > 14 {
                continue;
            }
            // Elite is run where there is a field for it, which in practice is the open ages
            // rather than every veteran class.
            if *letter == "E" && !(16..=45).contains(&age) {
                continue;
            }
            band.push(format!("{male}{age}{letter}"));
            band.push(format!("{female}{age}{letter}"));
        }
        // Shuffled inside the band so the programme is not alphabetical, and different for
        // each demo event; the bands stay in order because that order is the rule.
        names.extend(shuffle(band, seed + index as i64));
    }

    // The ones that are not age classes. Last, because a programme gains them once the age
    // classes are there.
    names.extend([
        format!("{male}10DK"),
        if hungarian { "NYT" } else { "OA" }.to_owned(),
        if hungarian { "NYK" } else { "OB" }.to_owned(),
        if hungarian { "NYSZ" } else { "OT" }.to_owned(),
        format!("{male}15-18C"),
    ]);

    // Asked for more than the programme holds, the popular classes are numbered — which is
    // what a real event does when one class will not fit a single start.
    let popular = [21, 35, 14, 40, 16, 45];
    let mut round = 1;
    while names.len() < count && round <= 40 {
        for age in popular {
            if names.len() >= count {
                break;
            }
            names.push(format!("{male}{age}B-{round}"));
            if names.len() >= count {
                break;
            }
            names.push(format!("{female}{age}B-{round}"));
        }
        round += 1;
    }

    // About a quarter to a third of the classes have a start of their own; the rest share.
    let start_count = ((count * 28) / 100).max(1);
    let starts: Vec<String> = (0..start_count).map(|i| (31 + i).to_string()).collect();
    // Every start is used before any is used twice, so the row count is the intended one;
    // which class lands on which is then shuffled.
    let assignment = shuffle(
        (0..count).map(|i| starts[i % starts.len()].clone()).collect::<Vec<String>>(),
        seed + 97,
    );

    names
        .iter()
        .take(count)
        .enumerate()
        .map(|(n, name)| {
            let mut controls = vec![assignment[n].clone()];
            // Four to eight controls, varying with the seed, from the 50s up so a course
            // control can never be mistaken for somebody's start.
            let legs = 4 + ((seed + n as i64 * 7) % 5);
            for leg in 0..legs {
                controls.push((50 + ((seed + n as i64 * 13 + leg * 17) % 45)).to_string());
            }
            json!({
                "name": name,
                "controls": controls,
            })
        })
        .collect()
}

/// Invents a field spread across the classes the event already has.
///
/// Classes are filled round-robin rather than randomly, so every class ends up with a
/// runnable field — a random spread leaves some class with one entry and a start list that
/// proves nothing about intervals. They are not filled *equally*, because a demo where every
/// class has the same number of entries hides every bug that only appears in a big one.
///
/// `programme` is what to invent when the event has no classes at all. Each format supplies
/// its own: the four a mikrosprint is run in, the forty a club publishes.
/// A birth year that fits the class: an age class names the age it is run at — a youth class
/// the most a runner may be that year, a veteran class the least — and a class with no number
/// in its name takes any adult.
/// The gender a class is for, from its first letter. `hungarian` is a programme with `N`
/// (nő) classes, where `F` is férfi — men — rather than IOF's female; elsewhere `M`/`H` are men
/// and `F`/`W`/`D` women. `None` for an open class or a course name.
pub fn sex_for(class: &str, hungarian: bool) -> Option<&'static str> {
    let mut letters = class.trim().chars();
    let first = letters.next()?.to_ascii_uppercase();
    // A letter then digits, "F21" or "N14": "Open" or "Direct" is nobody's gender.
    if !letters.next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    match (first, hungarian) {
        ('F', true) | ('M' | 'H', _) => Some("M"),
        ('N', true) | ('F' | 'W' | 'D', false) => Some("F"),
        _ => None,
    }
}

/// Whether a programme is named the Hungarian way: any class `N` and a digit.
pub fn hungarian_classes<'a>(mut classes: impl Iterator<Item = &'a str>) -> bool {
    classes.any(|c| {
        let mut letters = c.trim().chars();
        letters.next().is_some_and(|l| l.eq_ignore_ascii_case(&'N'))
            && letters.next().is_some_and(|d| d.is_ascii_digit())
    })
}

pub fn birth_year_for(class: &str, year: i64, seed: i64) -> i64 {
    let age_class: Option<i64> = {
        let digits: String =
            class.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let spread = seed.rem_euclid(1000);
    let age = match age_class {
        Some(n) if n <= 20 => n - spread % 2,
        Some(21) => 21 + spread % 14,
        Some(n) => n + spread % 5,
        None => 18 + spread % 43,
    };
    year - age
}

pub fn invent_entries(
    request: &Request<'_>,
    programme: impl Fn(&Request<'_>) -> Vec<Value>,
) -> Result<Value> {
    let input = request.input_object();
    let count = input.get("count").and_then(crate::helpers::integer).unwrap_or(60);
    if count < 1 {
        bail!("invent at least one entry");
    }
    if count > 10_000 {
        bail!("that is more entries than any race this software is for");
    }
    let seed = input.get("seed").and_then(crate::helpers::integer).unwrap_or(SEED);

    let stored = request.data.get("categories");
    let made: Vec<Value> = if stored.is_empty() { programme(request) } else { vec![] };
    let mut categories: Vec<&Value> =
        if stored.is_empty() { made.iter().collect() } else { stored.iter().collect() };

    // Which classes the field goes into. Given a list, only those — a demo of one class
    // filling up is a different thing to show than a demo of a whole programme.
    if let Some(wanted) = input.get("category_ids").and_then(Value::as_array).filter(|w| !w.is_empty())
    {
        let chosen: Vec<&Value> = wanted
            .iter()
            .flat_map(|id| categories.iter().copied().filter(move |c| field(c, "id") == text(id)))
            .collect();
        if !chosen.is_empty() {
            categories = chosen;
        }
    }
    if categories.is_empty() {
        bail!("there are no classes to enter anybody in");
    }

    let families = shuffle(FAMILY_NAMES.to_vec(), seed);
    let givens = shuffle(GIVEN_NAMES.to_vec(), seed + 1);

    // Cards carry on from the highest already entered, so inventing twice does not issue one
    // number to two people.
    let highest = request
        .data
        .get("competitors")
        .iter()
        .map(|c| field(c, "si_card"))
        .filter(|card| is_digits(card))
        .filter_map(|card| card.parse::<i64>().ok())
        .max()
        .unwrap_or(0);
    let next_card = if highest >= 200_000 { highest + 1 } else { 200_001 };

    let mut bag: Vec<&Value> = Vec::new();
    for (j, category) in categories.iter().enumerate() {
        let popularity = 1 + ((seed + j as i64 * 13) % 5);
        for _ in 0..popularity {
            bag.push(category);
        }
    }
    let bag = shuffle(bag, seed + 2);

    let competitors: Vec<Value> = (0..count)
        .map(|i| {
            let category = bag[(i as usize) % bag.len()];
            let family = families[(i as usize) % families.len()];
            let given = givens[((i / families.len() as i64 + i) as usize) % givens.len()];
            json!({
                "last_name": family,
                "first_name": given,
                // Family name first, as `compose_name` writes it and as a Hungarian start
                // list reads it — invented data shaped differently from typed data is a demo
                // that proves the wrong thing.
                "name": format!("{family} {given}"),
                // A class invented in this same call has no id yet, so the entry carries its
                // name and the host swaps in the real one once it has created it.
                "category_id": match category.get("id") {
                    Some(id) if !id.is_null() => text(id),
                    _ => field(category, "name"),
                },
                // From where the seed says, like the names: starting at the first club every
                // time put every one-person invention in the same club.
                "club": CLUBS[((seed.rem_euclid(CLUBS.len() as i64) + i) as usize) % CLUBS.len()],
                "si_card": (next_card + i).to_string(),
            })
        })
        .collect();

    Ok(json!({ "categories": made, "competitors": competitors }))
}

#[cfg(test)]
mod one_at_a_time {
    use super::*;
    use serde_json::json;

    /// One entry at a time, with a different seed each time, is not one club every time.
    #[test]
    fn a_single_invented_entry_is_not_always_in_the_same_club() {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let config = serde_json::Map::new();
        let mut data = crate::Collections::new();
        data.insert("categories", vec![json!({ "id": "c", "name": "F21" })]);
        let clubs: std::collections::HashSet<String> = (0..20)
            .map(|seed| {
                let input = json!({ "count": 1, "seed": seed });
                let request = crate::Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] };
                let made = invent_entries(&request, |_| Vec::new()).unwrap();
                crate::helpers::field(&made["competitors"][0], "club")
            })
            .collect();
        assert!(clubs.len() > 5, "{clubs:?}");
    }
}
