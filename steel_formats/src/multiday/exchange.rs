//! What comes in from other systems, and what goes back out.
//!
//! IOF XML is the interchange format of the sport: entries arrive from a national entry system
//! as an `EntryList`, and the start list and results go back out to be published or ranked.
//! The punch backup is the other direction of the same idea — a file the start unit wrote,
//! read so the finish knows who actually set off.
//!
//! **Everything here is one round.** A start list is a start list, so a round is named and its
//! rows are the file. A result list of one round of several also carries the rounds before it
//! and the standings after it, because that is what OE writes and what a reader of OE's files
//! expects. Reading an entry list is the exception and is shared ([`crate::exchange`]), because
//! entries belong to the event rather than to any round of it.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{
    field, index_by_id, integer, is_digits, iso_time, parse_delimited, punch_time, text, trimmed,
    visited_controls,
};
use crate::iof::{self, IofClass, IofDocument, IofListKind, IofOverall, IofPerson, IofRaceResult};

use super::stage::{ordered_stages, zero_time};

/// The round a call is about, named by the caller.
fn chosen<'a>(request: &'a Request<'a>) -> Result<&'a Value> {
    let wanted = request.input_object().get("stage_id").map(text).unwrap_or_default();
    let stages = ordered_stages(request);
    if wanted.trim().is_empty() {
        // A one-round event has nothing to choose, and asking would be a question with one
        // answer. Anything longer names the round it means.
        return match stages.len() {
            1 => Ok(stages[0]),
            0 => bail!("this event has no stages yet"),
            _ => bail!("say which stage to export"),
        };
    }
    stages
        .into_iter()
        .find(|s| field(s, "id") == wanted)
        .ok_or_else(|| anyhow::anyhow!("that stage is not part of this event"))
}

/// The date, zero time and UTC offset an exported timestamp is written from.
///
/// The offset is the round's own, then the event's, then Budapest's on the round's date.
fn timing(request: &Request<'_>, stage: &Value) -> (String, i64, String) {
    let date = super::stage::stage_date(request, stage);
    let own = trimmed(stage, "utc_offset");
    let offset = if own.is_empty() {
        request.setting_str("utc_offset", budapest_offset(&date))
    } else {
        own
    };
    (date, zero_time(request, stage), offset)
}

/// Which race of the event a round is, as an IOF file names it: its place among the rounds,
/// counting from one, its name, and its date and zero time. OE writes it, and the entry system
/// reads `raceNumber` to tell an event's races apart.
fn race_of(request: &Request<'_>, stage: &Value) -> iof::IofRace {
    let id = field(stage, "id");
    let stages = super::stage::ordered_stages(request);
    let number = stages.iter().position(|s| field(s, "id") == id).map_or(1, |i| i as i64 + 1);
    let (date, zero, _) = timing(request, stage);
    let name = match trimmed(stage, "name") {
        none if none.is_empty() => date.clone(),
        named => named,
    };
    iof::IofRace {
        number,
        name,
        time: (!date.is_empty())
            // With the milliseconds, as OE writes every clock time.
            .then(|| format!("{:02}:{:02}:{:02}.000", zero / 3600, zero / 60 % 60, zero % 60)),
        date: (!date.is_empty()).then_some(date),
        alone: stages.len() <= 1,
    }
}

/// Budapest's UTC offset on `date` (`2026-11-22`): `+02:00` from the last Sunday of March to
/// the last Sunday of October, `+01:00` otherwise.
///
/// **Hardcoded for now**, until an event can name its own zone. The rule is the EU's, so it
/// is every central European zone's; on the changeover Sundays it answers for the daytime,
/// which is when a race is. A date that does not read is taken as summer, when races are.
pub fn budapest_offset(date: &str) -> &'static str {
    use chrono::{Datelike, NaiveDate, Weekday};
    let Ok(day) = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d") else {
        return "+02:00";
    };
    let last_sunday = |month: u32| {
        let mut d = NaiveDate::from_ymd_opt(day.year(), month, 31).expect("March and October have 31 days");
        while d.weekday() != Weekday::Sun {
            d = d.pred_opt().expect("not the first day of the calendar");
        }
        d
    };
    if day >= last_sunday(3) && day < last_sunday(10) { "+02:00" } else { "+01:00" }
}

/// One competitor as the standard writes a person: the name split in two, the club, the card.
fn person_of(competitor: &Value, clubs: &serde_json::Map<String, Value>) -> IofPerson {
    // The halves as entered, where there are any: the displayed name is family first, and
    // splitting it at the last space files a Hungarian surname as the given name.
    let (family, given) = (trimmed(competitor, "last_name"), trimmed(competitor, "first_name"));
    let mut person = if family.is_empty() && given.is_empty() {
        IofPerson::default().with_name(&field(competitor, "name"))
    } else {
        IofPerson {
            family: Some(family),
            given: (!given.is_empty()).then_some(given),
            ..IofPerson::default()
        }
    };
    let club = trimmed(competitor, "club");
    person.club = if club.is_empty() || unaffiliated(&club) {
        None
    } else {
        Some(club)
    };
    let card = trimmed(competitor, "si_card");
    person.card = if card.is_empty() { None } else { Some(card) };
    // The date where one was kept, otherwise the year, which is what most entries carry.
    let born = match trimmed(competitor, "birth_date") {
        none if none.is_empty() => trimmed(competitor, "birth_year"),
        date => date,
    };
    person.birth_date = (!born.is_empty()).then_some(born);
    let sex = trimmed(competitor, "sex");
    person.sex = (sex == "M" || sex == "F").then_some(sex);
    // The entering system's own ids, where an entry list gave them: what it matches a list
    // handed back to it against.
    let some = |key: &str| Some(trimmed(competitor, key)).filter(|v| !v.is_empty());
    person.club_id = person.club.as_ref().and_then(|_| some("club_id"));
    // Named as OE names it — code and name, `SDS Salgótarjáni Dornyay SE` — where the register
    // knows the club by its id; as the entry has it otherwise.
    if let Some(name) = person.club_id.as_ref().and_then(|id| clubs.get(id)).and_then(Value::as_str) {
        person.club = Some(name.to_owned());
    }
    person.id = some("person_id");
    person.entry_id = some("entry_id");
    person.email = some("email");
    // The club's country, which OE writes on every organisation; a Hungarian club where the
    // entry says nothing, which is nearly all of them.
    person.country = person.club.as_ref().map(|_| {
        some("country")
            .unwrap_or_else(|| "HUN".to_owned())
            .to_uppercase()
    });
    person
}

/// The register's club names the host handed over (`FunctionSpec::register_clubs`), by club id.
fn register_clubs(request: &Request<'_>) -> serde_json::Map<String, Value> {
    request
        .input_object()
        .get("register_clubs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// MTFSZ's name for no club at all, which its register carries as if it were one (HOF id
/// 10134, `EK`). Somebody filled from the register has it as their club; on an IOF list they
/// have no organisation, as anybody else without a club.
fn unaffiliated(club: &str) -> bool {
    club.to_lowercase() == "egyesületen kívüli"
}

/// Who a class is for, as `Class/@sex` takes it; none where it does not say.
fn class_sex(category: &Value) -> Option<String> {
    Some(trimmed(category, "sex")).filter(|s| matches!(s.as_str(), "M" | "F" | "B"))
}

/// The id a class goes out under: the entering system's (`iof_id`, kept by the entry-list
/// import), which is what it matches the file against, and ours only where there is none.
fn class_id_out(category: &Value) -> String {
    match trimmed(category, "iof_id") {
        none if none.is_empty() => field(category, "id"),
        theirs => theirs,
    }
}

/// What a vacant place is called in a start list file: [`VACANT`] as the family name and
/// the club, no given name and no card — the shape SportSoftware's OE writes, and so the one
/// a program reading Hungarian start lists already knows.
fn vacant_person() -> IofPerson {
    IofPerson {
        family: Some(VACANT.to_owned()),
        club: Some(VACANT.to_owned()),
        ..IofPerson::default()
    }
}

/// The name a vacant place goes by in a file. Hungarian, because the files are.
const VACANT: &str = "Üres";

/// Whether a person in a file is a vacant place rather than somebody: [`VACANT`] with no
/// given name and no card, or no name at all.
fn is_vacant_person(person: &IofPerson) -> bool {
    let family = person.family.as_deref().unwrap_or("").trim();
    let given = person.given.as_deref().unwrap_or("").trim();
    let card = person.card.as_deref().unwrap_or("").trim();
    given.is_empty() && card.is_empty()
        && (family.is_empty() || family.to_lowercase() == VACANT.to_lowercase())
}

/// The classes of any IOF XML list, with the id the file gives each, matched by name onto
/// this event's — for putting the entry system's ids onto classes that were made without them.
///
/// A plan, like every other import here: the screen shows it, somebody corrects a match or an
/// id, and the page writes `iof_id` onto the classes it was told to. Matched on the name folded
/// to lower case, then on a name the class went by in a course file (`file_names`).
pub fn read_class_ids(request: &Request<'_>) -> Result<Value> {
    let xml = request.input_object().get("xml").map(text).unwrap_or_default();
    if xml.trim().is_empty() {
        bail!("no XML was supplied");
    }
    let doc = iof::parse(&xml)?;
    let categories = super::ordered_categories(request.data.get("categories"));
    let fold = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let matching = |name: &str| {
        let wanted = fold(name);
        categories
            .iter()
            .find(|c| fold(&field(c, "name")) == wanted)
            .or_else(|| {
                categories.iter().find(|c| {
                    c.get("file_names")
                        .and_then(Value::as_array)
                        .is_some_and(|names| names.iter().any(|n| fold(&text(n)) == wanted))
                })
            })
            .map(|c| field(c, "id"))
    };
    let mut seen = std::collections::HashSet::new();
    let classes: Vec<Value> = doc
        .classes
        .iter()
        .filter(|c| !c.name.trim().is_empty())
        .filter(|c| seen.insert((c.id.clone(), c.name.trim().to_owned())))
        .map(|c| {
            json!({
                "name": c.name.trim(),
                "iof_id": c.id.clone().unwrap_or_default(),
                "category_id": matching(&c.name),
            })
        })
        .collect();
    Ok(json!({
        "creator": doc.creator,
        "event": doc.event,
        "classes": classes,
        "categories": categories
            .iter()
            .map(|c| json!({ "id": field(c, "id"), "name": field(c, "name"), "iof_id": field(c, "iof_id") }))
            .collect::<Vec<_>>(),
    }))
}

/// What tells two start rows apart: the row's id, with the entry's beside it for a row that
/// has none.
pub(crate) fn row_key(row: &Value) -> String {
    format!("{}|{}", field(row, "id"), field(row, "competitor_id"))
}

/// The starts of one class on a round, as the exports count them: its start-list rows — or,
/// for a **free-start class**, which is never drawn, every entry in it, vacant places too,
/// each at minute 0. A free-start runner goes when ready, and to the entry system that reads
/// the file that is the round's zero time; a list leaving them out says they are not running.
/// A start-list row a free-start entry has (a map handed out) is used for it, so its id and
/// bib stay the same.
fn class_starts(request: &Request<'_>, stage_id: &str, class_id: &str, free: bool) -> Vec<Value> {
    // Only who runs this round (`enters`), whatever a draw made before somebody's rounds
    // changed still holds — and, for a class that starts when ready, whatever the class holds.
    let entries = crate::helpers::index_by_id(request.data.get("competitors"));
    let runs = |id: &str| entries.get(id).is_none_or(|c| super::enters(c, stage_id));
    let rows: Vec<&Value> = request
        .data
        .get("start_list")
        .iter()
        .filter(|row| field(row, "stage_id") == stage_id && field(row, "category_id") == class_id)
        .filter(|row| runs(&field(row, "competitor_id")))
        .collect();
    if !free {
        return rows.into_iter().cloned().collect();
    }
    request
        .data
        .get("competitors")
        .iter()
        .filter(|c| super::splits::class_in(c, stage_id) == class_id && super::enters(c, stage_id))
        .map(|c| {
            let id = field(c, "id");
            let mut row = rows
                .iter()
                .find(|r| field(r, "competitor_id") == id)
                .map(|r| (*r).clone())
                .unwrap_or_else(|| {
                    json!({ "stage_id": stage_id, "category_id": class_id, "competitor_id": id })
                });
            row["start_minute"] = json!(0);
            row
        })
        .collect()
}

/// The order a class's starts go out in: by minute, then — within a minute, which is the
/// whole of a free-start class — runners before vacant places, then by name.
fn start_order(
    competitors: &std::collections::HashMap<String, &Value>,
    row: &Value,
) -> (i64, bool, String, String) {
    let minute = row.get("start_minute").and_then(integer).unwrap_or(i64::MAX);
    let competitor = competitors.get(&field(row, "competitor_id"));
    let vacant = competitor.is_none_or(|c| super::is_vacant(c));
    (minute, vacant, competitor.map(|c| field(c, "name")).unwrap_or_default(), field(row, "id"))
}

/// One start row's bib: the entry's own, or the number [`stage_bibs`] gives it.
pub struct RowBib {
    /// [`row_key`] of the start row.
    pub row_id: String,
    /// Empty for a row holding no entry.
    pub competitor_id: String,
    pub bib: String,
    /// Whether the entry already holds it, rather than it being worked out here.
    pub stored: bool,
}

/// **A bib for every start of a round**, the entry's own where it has one.
///
/// The standard makes `BibNumber` optional and the entry system refuses a start list without
/// one ("a rajtszám kitöltése kötelező"), so an entry with none is given one the way OE numbers
/// a start list: class by class in the event's order, each class from the next round ten —
/// the first from 100 — in start order, vacant places included, skipping any number an entry
/// already holds. Worked out the same way every time, so the file and [`assign_bibs`], which
/// stores these numbers on the entries, agree.
pub fn stage_bibs(request: &Request<'_>, stage_id: &str) -> Vec<RowBib> {
    let competitors = index_by_id(request.data.get("competitors"));
    let stored = |competitor_id: &str| {
        competitors.get(competitor_id).map(|c| trimmed(c, "bib")).filter(|b| !b.is_empty())
    };
    let mut used: std::collections::HashSet<String> = request
        .data
        .get("competitors")
        .iter()
        .map(|c| trimmed(c, "bib"))
        .filter(|b| !b.is_empty())
        .collect();
    let round_up = |n: i64| (n + 9) / 10 * 10;
    let mut next = 100i64;
    let mut out = Vec::new();
    let free = super::free_start_classes(request.data.get("categories"));
    for category in super::ordered_categories(request.data.get("categories")) {
        let class_id = field(category, "id");
        let starts = class_starts(request, stage_id, &class_id, free.contains(&class_id));
        let mut rows: Vec<&Value> = starts.iter().collect();
        if rows.is_empty() {
            continue;
        }
        rows.sort_by_key(|row| start_order(&competitors, row));
        next = round_up(next);
        for row in rows {
            let competitor_id = field(row, "competitor_id");
            let bib = match stored(&competitor_id) {
                Some(bib) => RowBib { row_id: row_key(row), competitor_id, bib, stored: true },
                None => {
                    while used.contains(&next.to_string()) {
                        next += 1;
                    }
                    used.insert(next.to_string());
                    next += 1;
                    RowBib {
                        row_id: row_key(row),
                        competitor_id,
                        bib: (next - 1).to_string(),
                        stored: false,
                    }
                }
            };
            out.push(bib);
        }
    }
    out
}

/// The numbers [`stage_bibs`] would give, stored on the entries that have none — so the bib
/// somebody wears, the printed list and the exported file are one number.
pub fn assign_bibs(request: &Request<'_>) -> Result<Value> {
    let stage = chosen(request)?;
    let stage_id = field(stage, "id");
    let competitors = index_by_id(request.data.get("competitors"));
    let operations: Vec<Value> = stage_bibs(request, &stage_id)
        .into_iter()
        .filter(|b| !b.stored)
        .filter_map(|b| {
            let mut doc = (*competitors.get(&b.competitor_id)?).clone();
            doc["bib"] = json!(b.bib);
            Some(json!({ "op": "update", "plugin_id": "multiday", "collection": "competitors",
                         "id": b.competitor_id, "doc": doc }))
        })
        .collect();
    Ok(json!({ "count": operations.len(), "operations": operations }))
}

/// One round's start list as IOF XML.
pub fn export_start_list(request: &Request<'_>) -> Result<Value> {
    let stage = chosen(request)?;
    let stage_id = field(stage, "id");
    let (date, zero, offset) = timing(request, stage);
    let competitors = index_by_id(request.data.get("competitors"));
    let clubs = register_clubs(request);
    let bibs: std::collections::HashMap<String, String> =
        stage_bibs(request, &stage_id).into_iter().map(|b| (b.row_id, b.bib)).collect();

    let free = super::free_start_classes(request.data.get("categories"));
    let classes: Vec<IofClass> = super::ordered_categories(request.data.get("categories"))
        .into_iter()
        .map(|category| {
            let id = field(category, "id");
            let starts = class_starts(request, &stage_id, &id, free.contains(&id));
            let mut ordered: Vec<&Value> = starts.iter().collect();
            ordered.sort_by_key(|row| start_order(&competitors, row));
            let people: Vec<IofPerson> = ordered
                .into_iter()
                // **A vacant place goes out as one** — see [`vacant_person`]. Somebody reading
                // the file to run the start needs the minute held for a late entry as much as
                // the start box does, and a list that closed the gaps disagrees with the wall.
                .filter_map(|e| {
                    let unheld = e.get("competitor_id").is_none_or(Value::is_null);
                    let competitor = if unheld {
                        None
                    } else {
                        Some(competitors.get(&field(e, "competitor_id"))?)
                    };
                    let minute = e.get("start_minute").and_then(integer);
                    let start = match (date.is_empty(), minute) {
                        (false, Some(minute)) => Some(iso_time(&date, zero + minute * 60, &offset)),
                        _ => None,
                    };
                    let mut person = match competitor {
                        Some(competitor) if !super::is_vacant(competitor) => person_of(competitor, &clubs),
                        _ => vacant_person(),
                    };
                    person.start_time = start;
                    person.bib = bibs.get(&row_key(e)).cloned();
                    Some(person)
                })
                .collect();

            IofClass {
                teams: Vec::new(),
                id: Some(class_id_out(category)),
                name: field(category, "name"),
                short_name: None,
                sex: class_sex(category),
                people,
                course: None,
            }
        })
        .collect();

    Ok(Value::String(iof::write(&IofDocument {
        kind: Some(IofListKind::StartList),
        event: Some(request.event.name.clone()),
        created: None,
        creator: None,
        classes,
        race: Some(race_of(request, stage)),
        world_ranking: false,
    })?))
}

/// An IOF start list, read back in, as the rows a round would hold.
///
/// **The other direction of [`export_start_list`], and the reason it exists.** A club whose
/// draw is done elsewhere — a national entry system, another timing program, a spreadsheet
/// somebody exported — has a start list already, and typing two hundred minutes back in is
/// both a morning's work and a morning's worth of chances to type one wrong.
///
/// Returns a **plan**, not documents: what would be created, what would replace, and who in
/// the file this event has never heard of. The caller applies it. That is the same shape as
/// the draw and for the same reason — a start list half written by a closed tab is worse
/// than either end of it — and it is what lets the screen say "forty rows, three people not
/// entered" before anything is written.
///
/// # Matching a person to an entry
///
/// By **card number first**, because it is the one thing in the file that is an identifier
/// rather than a description: two people share a name far more often than they share a
/// stick. Then by name, case-folded and with the two halves in either order, since a file
/// written by another system may not agree with ours about which half is which.
///
/// Somebody the file names and this event does not is reported rather than created. An entry
/// list is how people get into a race; a start list saying "and also these forty" would be a
/// second, quieter way in, and the difference between "your file has three names we do not"
/// and forty new entries nobody meant to make is the difference between a warning and a mess.
///
/// # The minute, not the clock time
///
/// The file carries an absolute instant; a row here carries the minute after the round's zero
/// time, because that is what the rest of the format computes from. A start time before the
/// round's zero is reported as out of range rather than stored as a negative minute — it
/// means the file is of a different round, and filing it here would put a whole class in the
/// wrong morning.
pub fn read_start_list(request: &Request<'_>) -> Result<Value> {
    let xml = request.input_object().get("xml").map(text).unwrap_or_default();
    if xml.trim().is_empty() {
        bail!("no XML was supplied");
    }
    let stage = chosen(request)?;
    let stage_id = field(stage, "id");
    let zero = zero_time(request, stage);
    let doc = iof::parse(&xml)?;

    // Both ways in to an entry, built once. A card is an identifier and a name is a
    // description, so the card is tried first — see the header.
    let mut by_card: std::collections::HashMap<String, &Value> = Default::default();
    let mut by_name: std::collections::HashMap<String, &Value> = Default::default();
    for competitor in request.data.get("competitors") {
        let card = trimmed(competitor, "si_card");
        if !card.is_empty() {
            by_card.entry(card).or_insert(competitor);
        }
        for key in name_keys(&field(competitor, "name")) {
            by_name.entry(key).or_insert(competitor);
        }
    }

    // What this round already holds, so a second import replaces rather than doubles.
    let existing: std::collections::HashMap<String, String> = request
        .data
        .get("start_list")
        .iter()
        .filter(|row| field(row, "stage_id") == stage_id)
        .map(|row| (field(row, "competitor_id"), field(row, "id")))
        .filter(|(competitor, _)| !competitor.is_empty())
        .collect();

    // **A vacant place in the file is one here too**, not a person nobody entered. Each takes
    // a vacant entry of its class that this import has not used yet — the ones already held,
    // in id order, so importing the same file twice lands on the same entries — and where the
    // class has run out, a new one with the id the draw would give it.
    let mut spare: std::collections::HashMap<String, std::collections::VecDeque<String>> =
        Default::default();
    let mut vacant_ids: Vec<(String, String)> = request
        .data
        .get("competitors")
        .iter()
        .filter(|c| super::is_vacant(c))
        .map(|c| (field(c, "category_id"), field(c, "id")))
        .collect();
    vacant_ids.sort();
    for (class, id) in vacant_ids {
        spare.entry(class).or_default().push_back(id);
    }
    let held: std::collections::HashSet<String> =
        request.data.get("competitors").iter().map(|c| field(c, "id")).collect();
    let mut minted = 0usize;

    let mut rows = Vec::new();
    let mut operations: Vec<Value> = Vec::new();
    let mut unknown: Vec<Value> = Vec::new();
    let mut out_of_range = 0i64;
    let mut read = 0i64;
    let mut vacant = 0i64;

    for class in &doc.classes {
        for person in &class.people {
            read += 1;
            let name = person.full_name();
            let card = person.card.clone().unwrap_or_default();
            let vacancy = is_vacant_person(person);
            let found = if vacancy {
                None
            } else {
                by_card
                    .get(card.trim())
                    .copied()
                    .or_else(|| name_keys(&name).iter().find_map(|k| by_name.get(k).copied()))
            };
            let (competitor_id, category_id) = match (found, vacancy) {
                (Some(competitor), _) => (
                    field(competitor, "id"),
                    // The class the *file* puts them in, so an import can move somebody —
                    // falling back to the entry's, since a file need not name one.
                    class_id_for(request, &class.name)
                        .unwrap_or_else(|| field(competitor, "category_id")),
                ),
                (None, true) => {
                    let Some(category_id) = class_id_for(request, &class.name) else {
                        unknown.push(json!({ "name": name, "club": person.club, "card": card }));
                        continue;
                    };
                    let id = match spare.get_mut(&category_id).and_then(|ids| ids.pop_front()) {
                        Some(id) => id,
                        None => {
                            let id = loop {
                                let id = format!("spare-{stage_id}-{category_id}-{minted}");
                                minted += 1;
                                if !held.contains(&id) {
                                    break id;
                                }
                            };
                            operations.push(json!({ "op": "create", "plugin_id": "multiday",
                                "collection": "competitors",
                                "doc": { "id": id, "category_id": category_id, "vacant": true } }));
                            id
                        }
                    };
                    vacant += 1;
                    (id, category_id)
                }
                (None, false) => {
                    unknown.push(json!({ "name": name, "club": person.club, "card": card }));
                    continue;
                }
            };
            // A person in the file with no start time is in the class and not yet drawn,
            // which is a row worth having: it is a place at the start with no minute on it.
            let minute = match person.start_time.as_deref().and_then(clock_of) {
                Some(seconds) if seconds >= zero => Some((seconds - zero) / 60),
                Some(_) => {
                    out_of_range += 1;
                    continue;
                }
                None => None,
            };
            let doc = json!({
                "stage_id": stage_id,
                "competitor_id": competitor_id,
                "category_id": category_id,
                "start_minute": minute,
            });
            let held = existing.get(&competitor_id).cloned();
            rows.push(json!({ "id": held, "doc": doc }));
            // **The same answer twice, for two readers.** `rows` is what the screen counts
            // and shows before asking; `operations` is what the job runner applies. One call
            // rather than a plan and then a second computation of it — two of those are two
            // things that can disagree about what is about to happen.
            operations.push(match held {
                Some(id) => json!({ "op": "update", "plugin_id": "multiday",
                                    "collection": "start_list", "id": id, "doc": doc }),
                None => json!({ "op": "create", "plugin_id": "multiday",
                                "collection": "start_list", "doc": doc }),
            });
        }
    }

    Ok(json!({
        "operations": operations,
        "stage_id": stage_id,
        "read": read,
        "rows": rows,
        "unknown": unknown,
        "out_of_range": out_of_range,
        "vacant": vacant,
    }))
}

/// The keys a name is looked up by: folded, and with the halves both ways round.
///
/// A file written by another system need not agree with ours about which half of a name is
/// the family one — Hungarian writes it first and most of the sport writes it last — so a
/// list that matched on the string as written would miss every row of a file that had it the
/// other way, silently, and report two hundred people as not entered.
fn name_keys(name: &str) -> Vec<String> {
    let folded = name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if folded.is_empty() {
        return Vec::new();
    }
    let parts: Vec<&str> = folded.split(' ').collect();
    if parts.len() == 2 {
        vec![folded.clone(), format!("{} {}", parts[1], parts[0])]
    } else {
        vec![folded]
    }
}

/// The class in this event with that name, if it has one.
fn class_id_for(request: &Request<'_>, name: &str) -> Option<String> {
    let wanted = name.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    request
        .data
        .get("categories")
        .iter()
        .find(|c| field(c, "name").trim().to_lowercase() == wanted)
        .map(|c| field(c, "id"))
}

/// Seconds past midnight from an ISO instant like `2026-08-30T10:02:00+02:00`.
///
/// The date and the offset are dropped on purpose. A round's times are a clock time on the
/// day it is run, which is what the whole format computes in; carrying the offset here would
/// mean a file written in one zone and imported in another produced start minutes shifted by
/// an hour with nothing to say so.
fn clock_of(iso: &str) -> Option<i64> {
    let time = iso.split(['T', ' ']).nth(1)?;
    let time = time.split(['+', 'Z']).next()?;
    // A trailing `-` offset, which splitting on `+` does not catch. Skipped from index 1 so a
    // negative hour — which is not a thing a clock time has — cannot eat the string.
    let time = match time[1..].find('-') {
        Some(at) => &time[..at + 1],
        None => time,
    };
    crate::helpers::clock_seconds(&json!(time))
}

/// One round's results as IOF XML.
///
/// Timed here rather than read from anywhere, for the reason the standings are: the cards are
/// the record, and a stored copy would be a second answer free to disagree with the board the
/// same file is published beside.
///
/// Carries what [`export_start_list`] does — the entering system's entry, person, club and
/// class ids, the race number, the bibs — so the system that took the entries can match the
/// results back to them, and what a result adds: the clock times of the run, the time behind
/// the winner, and the course's controls as met or missed.
///
/// Written the way OE writes a round's results: the round alone, each class with the course
/// it ran, clock times in local time as OE has them, and a time behind for everybody with a
/// time, placed or not.
///
/// **`standings: true` adds what OE's multi-day list carries**, for a round of several:
/// everybody entered in the class, a `Result` for every round so far (the earlier ones without
/// splits), and the standings after this round as its `OverallResult`, the class in the order
/// of those standings. Somebody not drawn into a round is `Inactive` in it rather than missing
/// from the file.
pub fn export_results(request: &Request<'_>) -> Result<Value> {
    let stage = chosen(request)?;
    let stage_id = field(stage, "id");
    let ordered = ordered_stages(request);
    let at = ordered.iter().position(|s| field(s, "id") == stage_id).unwrap_or(0);
    let standings = request.input_object().get("standings").and_then(Value::as_bool) == Some(true);
    let series = ordered.len() > 1 && standings;
    let competitors = index_by_id(request.data.get("competitors"));
    let clubs = register_clubs(request);
    let free = super::free_start_classes(request.data.get("categories"));

    // Every round so far, this one last. A single race has only itself.
    let so_far: Vec<&Value> = if series { ordered[..=at].to_vec() } else { vec![stage] };
    let first = if series { 1 } else { at as i64 + 1 };
    let races: Vec<RoundResults> = so_far
        .iter()
        .enumerate()
        .map(|(i, round)| RoundResults::of(request, round, first + i as i64, &free))
        .collect();
    let void = super::stage::void_controls(stage);
    let (earlier, this) = races.split_at(races.len() - 1);
    let this = &this[0];
    let overall = if series { standings_after(request, &so_far) } else { Default::default() };

    let courses = super::splits::docs_on(request, "courses", &stage_id);
    // A category run in heats or finals goes out as those, not as an empty one beside them.
    let categories = request.data.get("categories");
    let divided = |id: &str| !super::splits::splits_on(categories, id, &stage_id).is_empty();
    // A championship and what is run beside it are two races to the federation (V, annex 1):
    // `main` is the race's own categories, `side` the others. Not said, every one.
    let which = request.input_object().get("categories").map(text).unwrap_or_default();
    let classes: Vec<IofClass> = super::ordered_categories(categories)
        .into_iter()
        .filter(|category| match (which.as_str(), super::rules::standing_of(categories, category).is_empty()) {
            ("main", own) => own,
            ("side", own) => !own,
            _ => true,
        })
        .filter(|category| {
            let id = field(category, "id");
            let ran = this.rows.iter().any(|r| field(r, "category_id") == id);
            ran || !(super::splits::is_split(category) || divided(&id))
        })
        .map(|category| {
            let id = field(category, "id");
            let mut people: Vec<IofPerson> = this
                .rows
                .iter()
                .filter(|r| field(r, "category_id") == id)
                .filter_map(|r| {
                    let competitor_id = field(r, "competitor_id");
                    let competitor = competitors.get(&competitor_id)?;
                    // A place held for a late entry nobody took has no result to report.
                    if super::is_vacant(competitor) {
                        return None;
                    }
                    let run = this.result_of(r, series)?;
                    let mut person = person_of(competitor, &clubs);
                    person.bib = run.bib;
                    person.start_time = run.start_time;
                    person.finish_time = run.finish_time;
                    person.time_seconds = run.time_seconds;
                    person.time_behind = run.time_behind;
                    person.position = run.position;
                    person.status = run.status;
                    person.splits = this.splits_of(request, r, person.status.as_deref());
                    person.earlier = earlier
                        .iter()
                        .filter_map(|round| round.result_for(&competitor_id, series))
                        .collect();
                    person.overall = overall.get(&competitor_id).cloned();
                    Some(person)
                })
                .collect();
            // In the standings' order where there are standings, then by the round's places;
            // the unplaced (mispunched, did not start) after the ranked.
            people.sort_by_key(|person| {
                (
                    person.overall.as_ref().and_then(|o| o.position).unwrap_or(i64::MAX),
                    person.position.unwrap_or(i64::MAX),
                )
            });

            let course = courses
                .iter()
                .find(|course| {
                    field(course, "stage_id") == stage_id
                        && course
                            .get("category_ids")
                            .and_then(Value::as_array)
                            .is_some_and(|ids| ids.iter().any(|c| text(c) == id))
                })
                .map(|course| iof::IofResultCourse {
                    id: Some(match trimmed(course, "iof_id") {
                        none if none.is_empty() => field(course, "number"),
                        theirs => theirs,
                    })
                    .filter(|id| !id.is_empty()),
                    name: match trimmed(course, "course_name") {
                        none if none.is_empty() => field(course, "number"),
                        named => named,
                    },
                    length: course.get("length_m").and_then(integer),
                    climb: course.get("climb_m").and_then(integer),
                    controls: course
                        .get("controls")
                        .and_then(Value::as_array)
                        .map_or(0, |list| list.iter().filter(|c| !void.contains(&text(c))).count()),
                });
            IofClass {
                id: Some(class_id_out(category)),
                name: field(category, "name"),
                short_name: Some(trimmed(category, "short_name")).filter(|s| !s.is_empty()),
                sex: class_sex(category),
                people,
                teams: Vec::new(),
                course,
            }
        })
        .collect();
    // A race between teams goes out as its teams, under the categories they are entered in.
    let classes = if super::teams::is_team_race(request) && !series {
        team_classes(request, stage, this, &competitors, &clubs)
    } else {
        classes
    };

    Ok(Value::String(iof::write(&IofDocument {
        kind: Some(IofListKind::ResultList),
        event: Some(request.event.name.clone()),
        created: None,
        creator: None,
        classes,
        race: Some(race_of(request, stage)),
        world_ranking: false,
    })?))
}

/// **A world ranking event's results for the IOF** (World Ranking Scheme Rules 9.1): the elite
/// classes of one stage, each runner by their IOF id. `classes` says which categories, and what the
/// IOF's system calls them. Who has no IOF id is left out, as its rules ask, and nothing personal
/// beyond the name, the club and the country goes with the rest. The places are the race's own.
///
/// Apart from [`export_results`], which is the list MTFSZ's system takes: the two read different
/// ids and one refuses what the other needs.
pub fn export_world_ranking(request: &Request<'_>) -> Result<Value> {
    let stage = chosen(request)?;
    let number = ordered_stages(request).iter().position(|s| field(s, "id") == field(stage, "id")).unwrap_or(0) as i64 + 1;
    let competitors = index_by_id(request.data.get("competitors"));
    let this = RoundResults::of(request, stage, number, &super::free_start_classes(request.data.get("categories")));
    let wanted: Vec<(String, String)> = request
        .input_object()
        .get("classes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| (field(c, "category_id"), trimmed(c, "name")))
        .collect();
    if wanted.is_empty() {
        bail!("say which categories are the world ranking's");
    }
    // With the venue's offset, which the Hungarian lists go without: this one is read abroad.
    let mut race = race_of(request, stage);
    let offset = budapest_offset(race.date.as_deref().unwrap_or_default());
    let zoned = |time: Option<String>| time.map(|t| format!("{t}{offset}"));
    race.time = zoned(race.time);
    let mut classes = Vec::new();
    for (category_id, name) in wanted {
        let Some(category) = request.data.get("categories").iter().find(|c| field(c, "id") == category_id) else {
            bail!("a category is not part of this event");
        };
        let mut people: Vec<IofPerson> = this
            .rows
            .iter()
            .filter(|r| field(r, "category_id") == category_id)
            .filter_map(|r| {
                let competitor = competitors.get(&field(r, "competitor_id"))?;
                let id = Some(trimmed(competitor, "iof_id")).filter(|id| !id.is_empty())?;
                let run = this.result_of(r, false)?;
                let whole = person_of(competitor, &Default::default());
                Some(IofPerson {
                    id: Some(id),
                    family: whole.family,
                    given: whole.given,
                    sex: whole.sex,
                    club: whole.club,
                    country: whole.country,
                    bib: run.bib,
                    start_time: zoned(run.start_time),
                    finish_time: zoned(run.finish_time),
                    time_seconds: run.time_seconds,
                    time_behind: run.time_behind,
                    position: run.position,
                    status: run.status,
                    ..Default::default()
                })
            })
            .collect();
        people.sort_by_key(|p| p.position.unwrap_or(i64::MAX));
        classes.push(IofClass {
            name: if name.is_empty() { field(category, "name") } else { name },
            sex: class_sex(category),
            people,
            ..Default::default()
        });
    }
    Ok(Value::String(iof::write(&IofDocument {
        kind: Some(IofListKind::ResultList),
        event: Some(request.event.name.clone()),
        classes,
        race: Some(race),
        world_ranking: true,
        ..Default::default()
    })?))
}

/// The teams of a stage by category, each member's leg placed among the same legs.
fn team_classes(
    request: &Request<'_>,
    stage: &Value,
    this: &RoundResults,
    competitors: &std::collections::HashMap<String, &Value>,
    clubs: &serde_json::Map<String, Value>,
) -> Vec<IofClass> {
    let teams = super::teams::team_rows(request, stage, &this.rows);
    let mut legs: std::collections::HashMap<(String, usize), Vec<i64>> = Default::default();
    let mut leader: std::collections::HashMap<(String, usize), i64> = Default::default();
    for team in &teams {
        for (leg, member) in team["members"].as_array().into_iter().flatten().enumerate() {
            let key = (field(team, "class_id"), leg);
            legs.entry(key.clone()).or_default().extend(member["time_seconds"].as_i64());
            if let Some(after) = member["after_seconds"].as_i64() {
                leader.entry(key).and_modify(|b| *b = (*b).min(after)).or_insert(after);
            }
        }
    }
    let relay = super::teams::form_of(request) == super::teams::RELAY;
    super::ordered_categories(request.data.get("categories"))
        .into_iter()
        .filter(|category| teams.iter().any(|t| t["class_id"] == category["id"]))
        .map(|category| {
            let id = field(category, "id");
            let of_team = |team: &Value| iof::IofTeam {
                name: field(team, "name"),
                club: Some(field(team, "club")).filter(|c| !c.is_empty()),
                bib: Some(field(team, "bib")).filter(|b| !b.is_empty()),
                members: team["members"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter_map(|(leg, member)| {
                        let who = field(member, "competitor_id");
                        let row = this.rows.iter().find(|r| field(r, "competitor_id") == who)?;
                        let mut person = person_of(competitors.get(&who)?, clubs);
                        let key = (id.clone(), leg);
                        let time = member["time_seconds"].as_i64();
                        let run = this.result_of(row, true)?;
                        person.start_time = run.start_time;
                        person.finish_time = run.finish_time;
                        person.time_seconds = run.time_seconds;
                        person.status = run.status;
                        person.splits = this.splits_of(request, row, person.status.as_deref());
                        let same = legs.get(&key);
                        person.position = time.zip(same).map(|(t, all)| all.iter().filter(|o| **o < t).count() as i64 + 1);
                        person.time_behind = time.zip(same.and_then(|all| all.iter().min())).map(|(t, best)| t - best);
                        // Where the team stood after the leg: a relay's running result, and for any
                        // other team its own after the last.
                        let last = leg + 1 == team["members"].as_array().map_or(0, Vec::len);
                        let status = iof::status_to_iof(&field(team, "status")).to_owned();
                        let after = if last {
                            Some(iof::IofOverall {
                                time_seconds: team["time_seconds"].as_i64(),
                                time_behind: team["diff_seconds"].as_i64(),
                                position: team["place"].as_i64(),
                                status,
                            })
                        } else {
                            member["after_seconds"].as_i64().filter(|_| relay).map(|after| iof::IofOverall {
                                time_seconds: Some(after),
                                time_behind: leader.get(&key).map(|best| after - best),
                                position: member["after_place"].as_i64(),
                                status: "OK".to_owned(),
                            })
                        };
                        Some(iof::IofTeamMember { leg: leg as i64 + 1, person, after })
                    })
                    .collect(),
            };
            IofClass {
                id: Some(class_id_out(category)),
                name: field(category, "name"),
                short_name: Some(trimmed(category, "short_name")).filter(|s| !s.is_empty()),
                sex: class_sex(category),
                people: Vec::new(),
                teams: teams.iter().filter(|t| field(t, "class_id") == id).map(of_team).collect(),
                course: None,
            }
        })
        .collect()
}

/// One round's results, ready to be written as `Result` elements.
struct RoundResults {
    stage_id: String,
    number: i64,
    rows: Vec<Value>,
    date: String,
    zero: i64,
    /// The bibs the start list went out with, so the two files say the same number.
    bibs: std::collections::HashMap<String, String>,
    /// Who was drawn into this round, and at what minute.
    drawn: std::collections::HashMap<String, Option<i64>>,
    /// What each class's winner took, for everybody's time behind.
    best: std::collections::HashMap<String, i64>,
}

impl RoundResults {
    fn of(
        request: &Request<'_>,
        stage: &Value,
        number: i64,
        free: &std::collections::HashSet<String>,
    ) -> Self {
        let stage_id = field(stage, "id");
        let (date, zero, _) = timing(request, stage);
        let rows = super::stage::compute_stage_rows(request, stage);
        let bibs = stage_bibs(request, &stage_id)
            .into_iter()
            .filter(|b| !b.competitor_id.is_empty())
            .map(|b| (b.competitor_id, b.bib))
            .collect();
        let drawn = request
            .data
            .get("categories")
            .iter()
            .flat_map(|category| {
                let id = field(category, "id");
                class_starts(request, &stage_id, &id, free.contains(&id))
            })
            .filter(|e| !e.get("competitor_id").is_none_or(Value::is_null))
            .map(|e| (field(&e, "competitor_id"), e.get("start_minute").and_then(integer)))
            .collect();
        let mut best = std::collections::HashMap::<String, i64>::new();
        for row in rows.iter().filter(|r| r.get("place").and_then(integer).is_some()) {
            if let Some(elapsed) = row.get("elapsed_seconds").and_then(integer) {
                let class = field(row, "category_id");
                best.entry(class).and_modify(|b| *b = (*b).min(elapsed)).or_insert(elapsed);
            }
        }
        RoundResults { stage_id, number, rows, date, zero, bibs, drawn, best }
    }

    /// A clock time on the round's date, **local and without an offset**, as OE writes a
    /// result list: the entry system reads it as the time on the venue's clock.
    fn clock(&self, seconds: Option<i64>) -> Option<String> {
        match (self.date.is_empty(), seconds) {
            (false, Some(seconds)) => {
                let s = seconds.rem_euclid(86_400);
                Some(format!("{}T{:02}:{:02}:{:02}.000", self.date, s / 3600, s / 60 % 60, s % 60))
            }
            _ => None,
        }
    }

    fn result_for(&self, competitor_id: &str, series: bool) -> Option<IofRaceResult> {
        let row = self.rows.iter().find(|r| field(r, "competitor_id") == competitor_id)?;
        self.result_of(row, series)
    }

    /// One row as a `Result`. Somebody never drawn into the round and with no card read in
    /// it is left out of a single race — entered for four days of five, they have nothing to
    /// say on the fifth — and is `Inactive` in it in a series, as OE writes them.
    fn result_of(&self, row: &Value, series: bool) -> Option<IofRaceResult> {
        let competitor_id = field(row, "competitor_id");
        let status = match field(row, "status") {
            s if s.is_empty() => "OK".to_owned(),
            s => s,
        };
        let drawn = self.drawn.get(&competitor_id);
        let status = if status == "RUNNING" && drawn.is_none() {
            if !series {
                return None;
            }
            "Inactive".to_owned()
        } else {
            iof::status_to_iof(&status).to_owned()
        };
        // The card's own start where it punched one, otherwise the minute drawn.
        let drawn_start = drawn.copied().flatten().map(|minute| self.zero + minute * 60);
        let start = row.get("start_seconds").and_then(integer).or(drawn_start);
        let finish = row.get("finish_seconds").and_then(integer);
        // A run with no timed result — a mispunch, a runner not competing — still took the
        // time between its start and its finish, and OE writes it, behind the winner too.
        let time_seconds = row
            .get("elapsed_seconds")
            .and_then(integer)
            .or_else(|| start.zip(finish).map(|(s, f)| f - s).filter(|t| *t >= 0));
        let position = row.get("place").and_then(integer);
        let best = self.best.get(&field(row, "category_id")).copied();
        Some(IofRaceResult {
            race: self.number,
            bib: self.bibs.get(&competitor_id).cloned(),
            start_time: self.clock(start),
            finish_time: self.clock(finish),
            time_seconds,
            // Placed or not, as OE writes it: a mispunch's time is still a time. Not where it
            // would be ahead of the winner — a mispunch that cut the course is behind nobody.
            time_behind: match (time_seconds, best) {
                (Some(time), Some(best)) if time >= best => Some(time - best),
                _ => None,
            },
            position,
            status: Some(status),
        })
    }

    /// The course's controls in order, as met or missed. A punch that answered nothing on
    /// the course, and the run-in, are not controls of it. Somebody who did not run it — did
    /// not start, not taking part — missed every one of them, which is how OE writes them.
    fn splits_of(
        &self,
        request: &Request<'_>,
        row: &Value,
        status: Option<&str>,
    ) -> Vec<iof::IofSplit> {
        let met: Vec<iof::IofSplit> = row
            .get("splits")
            .and_then(Value::as_array)
            .map(|legs| {
                legs.iter()
                    .filter(|leg| {
                        leg.get("order").and_then(integer).is_some()
                            && leg.get("finish").and_then(Value::as_bool) != Some(true)
                    })
                    .map(|leg| iof::IofSplit {
                        control: field(leg, "control"),
                        time: leg.get("seconds").and_then(integer),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !met.is_empty() || matches!(status, Some("OK" | "Active") | None) {
            return met;
        }
        super::stage::course_for(&super::splits::docs_on(request, "courses", &self.stage_id), &self.stage_id, &field(row, "category_id"))
            .unwrap_or_default()
            .into_iter()
            .map(|control| iof::IofSplit { control, time: None })
            .collect()
    }
}

/// The standings after the last of `so_far`, keyed by competitor, as `OverallResult` writes
/// them: the total, its place and the time behind the class's leader, and for a series not
/// complete only `DidNotFinish`, as OE writes it. Empty where the competition has no overall,
/// or none of the rounds so far counts.
fn standings_after(
    request: &Request<'_>,
    so_far: &[&Value],
) -> std::collections::HashMap<String, IofOverall> {
    use super::overall::{OVERALL_LAST, OVERALL_NONE};
    let method = request.setting_str("overall", super::overall::OVERALL_SUM);
    if method == OVERALL_NONE {
        return Default::default();
    }
    let ids: std::collections::HashSet<String> = so_far.iter().map(|s| field(s, "id")).collect();
    let mut counting: Vec<&Value> = super::overall::counting_stages(request.data.get("stages"))
        .into_iter()
        .filter(|s| ids.contains(&field(s, "id")))
        .collect();
    if method == OVERALL_LAST {
        counting = counting.split_off(counting.len().saturating_sub(1));
    }
    if counting.is_empty() {
        return Default::default();
    }
    let rows = super::overall::compute_overall_over(request, &counting, None);
    let mut leader = std::collections::HashMap::<String, i64>::new();
    for row in rows.iter().filter(|r| r.get("place").and_then(integer).is_some()) {
        if let Some(total) = row.get("total_seconds").and_then(integer) {
            let class = field(row, "category_id");
            leader.entry(class).and_modify(|b| *b = (*b).min(total)).or_insert(total);
        }
    }
    rows.iter()
        .map(|row| {
            let position = row.get("place").and_then(integer);
            let total = row.get("total_seconds").and_then(integer);
            let overall = match (position, total) {
                (Some(position), Some(total)) => IofOverall {
                    time_seconds: Some(total),
                    time_behind: leader.get(&field(row, "category_id")).map(|best| total - best),
                    position: Some(position),
                    status: "OK".to_owned(),
                },
                _ => IofOverall { status: "DidNotFinish".to_owned(), ..IofOverall::default() },
            };
            (field(row, "competitor_id"), overall)
        })
        .collect()
}

/// Reads a punch backup from a check or start unit, for one round.
///
/// The unit at the start records every card that passes it, and that recording is the only
/// thing that actually says somebody set off. Without it "still out" can only mean "was drawn
/// a start time and has not been read", which counts the people who went home without telling
/// anybody as missing in the forest — and on a day when somebody really is missing, that is
/// the difference between a list worth acting on and a list nobody believes.
///
/// Returns the punches to store. Nothing is written from here.
pub fn read_check_punches(request: &Request<'_>) -> Result<Value> {
    let stage_id = field(chosen(request)?, "id");
    let text_in = request.input.get("csv").map(text).unwrap_or_default();
    if text_in.trim().is_empty() {
        bail!("no punch export was supplied");
    }

    let parsed = parse_delimited(&text_in);
    let Some(card_column) = parsed.column(&["siid", "si-card", "card", "chip"]) else {
        bail!(
            "that export has no card column — the ones understood mention SIID, SI-card, card \
             or chip"
        );
    };
    let time_column = parsed.column(&["punch time", "time", "read"]).map(str::to_owned);
    let code_column = parsed.column(&["code", "station", "control"]).map(str::to_owned);

    // The same backup imported twice — which happens, because an operator reads the unit again
    // after more people have started — must not double the list. Nor may one file contain the
    // same punch twice. Scoped to the round, since one card passes the start on every one.
    let mut seen: std::collections::HashSet<(String, String)> = request
        .data
        .get("start_punches")
        .iter()
        .filter(|p| field(p, "stage_id") == stage_id)
        .map(|p| (field(p, "card_number"), field(p, "at")))
        .collect();

    let mut punches = Vec::new();
    for row in &parsed.rows {
        let card = row.get(card_column).map(|c| c.trim().to_owned()).unwrap_or_default();
        if card.is_empty() || !is_digits(&card) {
            continue;
        }
        let cell = |column: &Option<String>| {
            column
                .as_ref()
                .and_then(|c| row.get(c))
                .map(|v| v.trim().to_owned())
                .unwrap_or_default()
        };
        let at = cell(&time_column);
        if !seen.insert((card.clone(), at.clone())) {
            continue;
        }
        punches.push(json!({
            "stage_id": stage_id,
            "card_number": card,
            "at": at,
            "control": cell(&code_column),
        }));
    }

    Ok(json!({ "punches": punches, "read": parsed.rows.len() }))
}

/// Cards nobody has claimed.
///
/// A card is read at the finish and matches no entry: the runner is on somebody else's stick,
/// the number was mistyped at registration, or they never entered at all. The finish must not
/// stop for it — the card is stored either way — but somebody has to come back to it before
/// the results mean anything.
///
/// What comes back is enough to guess whose it is: when they were out, how many controls they
/// visited and which, so it can be matched against a class and against the people nobody can
/// find. Every round's, because an unclaimed card belongs to no round until somebody says
/// whose it is — that is the whole of its problem.
pub fn unknown_cards(request: &Request<'_>) -> Vec<Value> {
    let claimed: std::collections::HashSet<String> = request
        .data
        .get("competitors")
        .iter()
        .map(|c| trimmed(c, "si_card"))
        .filter(|card| !card.is_empty())
        .collect();

    request
        .readouts
        .iter()
        .filter(|readout| {
            // A read somebody has already spoken for is not unclaimed, whatever its number.
            matches!(crate::helpers::whose(readout), crate::helpers::Whose::ByCard)
        })
        .filter_map(|readout| {
            let card = field(readout, "card_number");
            // Where the round's cards are not tied to runners, no entry's number claims a read.
            let tied = crate::helpers::cards_tied_in(request, &field(readout, "stage_id"));
            if card.trim().is_empty() || (tied && claimed.contains(card.trim())) {
                return None;
            }
            let empty = Vec::new();
            let punches = readout.get("punches").and_then(Value::as_array).unwrap_or(&empty);
            let visited = visited_controls(punches);
            Some(json!({
                "readout_id": readout.get("id").cloned().unwrap_or(Value::Null),
                "card_number": card,
                "stage_id": field(readout, "stage_id"),
                "start_time": punch_time(punches, "START").map(|t| json!(t)).unwrap_or(Value::Null),
                "finish_time": punch_time(punches, "FINISH").map(|t| json!(t)).unwrap_or(Value::Null),
                "control_count": visited.len(),
                "controls": visited,
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::budapest_offset;

    #[test]
    fn budapest_is_summer_between_the_last_sundays_of_march_and_october() {
        // 2026: summer time from 29 March to 25 October.
        assert_eq!(budapest_offset("2026-03-28"), "+01:00");
        assert_eq!(budapest_offset("2026-03-29"), "+02:00");
        assert_eq!(budapest_offset("2026-08-30"), "+02:00");
        assert_eq!(budapest_offset("2026-10-24"), "+02:00");
        assert_eq!(budapest_offset("2026-10-25"), "+01:00");
        assert_eq!(budapest_offset("2026-11-06"), "+01:00");
        assert_eq!(budapest_offset("2027-01-10"), "+01:00");
        assert_eq!(budapest_offset("not a date"), "+02:00");
    }
}
