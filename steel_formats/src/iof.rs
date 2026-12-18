//! IOF Data Standard 3.0 XML — reading and writing entry, start and result lists.
//!
//! This is the interchange format of the sport: entries arrive from a national entry
//! system as an `EntryList`, and a start list or results go back out to be published or
//! fed into a ranking. Supporting it is what lets an event run on steel without the rest
//! of the world having to know that it does.
//!
//! ## One neutral document, three list kinds
//!
//! The three lists differ only in what hangs off each person, so they are parsed into a
//! single [`IofDocument`]: classes, each with people, each carrying whichever of entry /
//! start / result fields the source had. A plugin then reads one shape regardless of
//! which file it was handed, and writing goes the other way from the same shape.
//!
//! The structure is deliberately lossy. The standard has a lot of surface — fees, teams,
//! services, courses, split times per control — and modelling all of it would be a large
//! amount of code no caller here uses. What is kept is what an event actually needs to
//! move: who, from where, in which class, with which card, at what time, with what
//! result. Unknown elements are skipped on read rather than rejected, so a richer file
//! from another system still imports.
//!
//! ## Parsing style
//!
//! Pull parsing with `quick-xml` rather than deriving serde structs, because real files
//! vary: some carry the default namespace, some prefix it, some carry elements in an
//! order the schema permits but a derived struct would not. Matching on local names and
//! ignoring anything unrecognised tolerates all of that.

use anyhow::{bail, Context, Result};
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event as XmlEvent};
use quick_xml::{Reader, Writer};
use serde::{Deserialize, Serialize};

/// IOF namespace and version this module reads and writes.
const IOF_NS: &str = "http://www.orienteering.org/datastandard/3.0";
const IOF_VERSION: &str = "3.0";
/// Who wrote a file, on its root's `creator` — with the version, so a file somebody sends
/// back says which build made it.
const CREATOR: &str = concat!("steel by Dornyay SE - ", env!("CARGO_PKG_VERSION"));

/// Which of the three lists a document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IofListKind {
    EntryList,
    StartList,
    ResultList,
}

impl IofListKind {
    /// The XML root element name.
    pub fn element(self) -> &'static str {
        match self {
            IofListKind::EntryList => "EntryList",
            IofListKind::StartList => "StartList",
            IofListKind::ResultList => "ResultList",
        }
    }

    fn from_element(name: &str) -> Option<Self> {
        match name {
            "EntryList" => Some(IofListKind::EntryList),
            "StartList" => Some(IofListKind::StartList),
            "ResultList" => Some(IofListKind::ResultList),
            _ => None,
        }
    }

    /// The element wrapping one class: `ClassStart`, `ClassResult`, or nothing at all —
    /// an `EntryList` has no class grouping, every entry names its own class.
    fn class_element(self) -> Option<&'static str> {
        match self {
            IofListKind::EntryList => None,
            IofListKind::StartList => Some("ClassStart"),
            IofListKind::ResultList => Some("ClassResult"),
        }
    }

    /// The element wrapping one person.
    fn person_element(self) -> &'static str {
        match self {
            IofListKind::EntryList => "PersonEntry",
            IofListKind::StartList => "PersonStart",
            IofListKind::ResultList => "PersonResult",
        }
    }
}

/// A parsed (or about-to-be-written) IOF list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofDocument {
    pub kind: Option<IofListKind>,
    /// `Event/Name`, when the file names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// ISO timestamp written into `createTime`. Filled in on write when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// `creator` attribute — which software produced the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    #[serde(default)]
    pub classes: Vec<IofClass>,
    /// Which race of the event this list is of, written as `Event/Race` and as the
    /// `raceNumber` on every start and result. Written only; reading ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub race: Option<IofRace>,
    /// Written for the IOF's own system, a world ranking event's results: people by their IOF id,
    /// and none of the race numbers and list modes the Hungarian entry system reads.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub world_ranking: bool,
}

/// One race of an event, as a list names the one it is of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofRace {
    pub number: i64,
    pub name: String,
    /// `YYYY-MM-DD`, when the race has a date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// `HH:MM:SS`, the race's zero time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    /// The event's only race, whose start is then the event's too: OE writes a one-race
    /// event's start on the `Event`, and one race of several's on its `Race` alone.
    #[serde(default)]
    pub alone: bool,
}

/// What one person did in one race, as `Result` writes it. The current race's is the
/// person's own fields; an earlier race's is one of [`IofPerson::earlier`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofRaceResult {
    /// The race's number — `Result/@raceNumber`.
    pub race: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bib: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_behind: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// The standings after this race (`Result/OverallResult`): the total so far, its place,
/// and how far behind the leader. A series not yet complete has a status and nothing else.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofOverall {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_behind: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
    pub status: String,
}

/// One class (category) and the people in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofClass {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub name: String,
    /// `Class/ShortName` on a result list; the name again where there is none. Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    /// `Class/@sex`: `M`, `F` or `B` for both; none leaves it to the schema's default, `B`.
    /// Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sex: Option<String>,
    #[serde(default)]
    pub people: Vec<IofPerson>,
    /// The teams of a relay or a team race (`TeamResult`), in place of people. Written only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<IofTeam>,
    /// The course the class ran, as a result list names it beside the class. Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course: Option<IofResultCourse>,
}

/// One team of a result list, with what each of its runners did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofTeam {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bib: Option<String>,
    pub members: Vec<IofTeamMember>,
}

/// A member's leg: the run in the person's own fields, its place and time behind among the same
/// legs, and where the team stood when it was over.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofTeamMember {
    pub leg: i64,
    pub person: IofPerson,
    pub after: Option<IofOverall>,
}

/// A class's course as a result list sums it up (`ClassResult/Course`): what it is called, how
/// long and how much climb, and how many controls.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofResultCourse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub climb: Option<i64>,
    pub controls: usize,
}

/// One person, carrying whichever fields the source list had for them.
///
/// Every field is optional because the three list kinds populate different subsets and
/// real files omit plenty even of their own — a runner entered without a card, a result
/// with no finish time. A missing value stays missing rather than becoming a default
/// that would be indistinguishable from a real one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofPerson {
    /// `Person/Id` — the entering system's identifier, not ours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// `PersonEntry/Id`, or `EntryId` on a start or a result: the entering system's id for
    /// the *entry*, which is what it matches a start list it is handed back against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<String>,
    /// Club or other organisation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club: Option<String>,
    /// `Organisation/Id` — the entering system's number for the club.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_id: Option<String>,
    /// `Organisation/Country/@code` — IOF's three letters (`HUN`). Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// `Person/Contact type="EmailAddress"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// `Person/BirthDate`, as the file wrote it — an ISO date, or in practice often the
    /// year alone. Not parsed here: what a format wants off it differs (a mikrosprint keeps
    /// the year), and a date that is not a date is still worth handing on rather than
    /// dropping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth_date: Option<String>,
    /// `Person/@sex`: `M` or `F`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sex: Option<String>,
    /// SI card number, as text: leading zeros and non-numeric hire cards both exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// `PersonEntry/RaceNumber`, once per race of a multi-race event the person is entered
    /// for. Empty — the ordinary file — is every race, as the standard says.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub races: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bib: Option<String>,
    /// ISO 8601 start time with offset, e.g. `2026-08-15T10:02:00+02:00`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_time: Option<String>,
    /// Elapsed seconds (`Result/Time`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
    /// `OK`, `MissingPunch`, `DidNotStart`, … as the standard spells them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Seconds behind the class's winner (`Result/TimeBehind`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_behind: Option<i64>,
    /// The course's controls as this run met them (`Result/SplitTime`), in course order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<IofSplit>,
    /// The event's earlier races, in order, each written as a `Result` of its own before
    /// this race's — what OE puts in a multi-day result list. Written only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<IofRaceResult>,
    /// The standings after this race. Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overall: Option<IofOverall>,
}

/// One control of a result's course: its code, and the seconds from the start it was
/// punched at — none where it was missed, which the file says as `status="Missing"`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofSplit {
    pub control: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
}

impl IofPerson {
    /// Given and family joined, in the order a start list is read out.
    pub fn full_name(&self) -> String {
        match (&self.given, &self.family) {
            (Some(g), Some(f)) => format!("{g} {f}"),
            (Some(g), None) => g.clone(),
            (None, Some(f)) => f.clone(),
            (None, None) => String::new(),
        }
    }

    /// Splits a display name into given and family parts.
    ///
    /// The last whitespace-separated word is taken as the family name, which is right
    /// for the western order these files use. A single word becomes the family name,
    /// since that is the one element the standard requires.
    pub fn with_name(mut self, full: &str) -> Self {
        let mut parts: Vec<&str> = full.split_whitespace().collect();
        match parts.len() {
            0 => {}
            1 => self.family = Some(parts.remove(0).to_owned()),
            _ => {
                let family = parts.pop().unwrap().to_owned();
                self.given = Some(parts.join(" "));
                self.family = Some(family);
            }
        }
        self
    }
}

/// The IOF spelling of a steel status code.
///
/// The standard writes statuses out in full (`MissingPunch`), while everything inside
/// steel — and every timing operator — uses the two- and three-letter codes. Translating
/// in one place keeps the abbreviations out of exported files and the long forms out of
/// the plugins.
pub fn status_to_iof(code: &str) -> &'static str {
    match code.trim().to_ascii_uppercase().as_str() {
        "OK" | "" => "OK",
        "MP" => "MissingPunch",
        "DNS" => "DidNotStart",
        "DNF" => "DidNotFinish",
        "DSQ" | "DQ" => "Disqualified",
        // Out on the course. The standard has a word for it, and using it is what lets a
        // published start-and-results feed be read mid-race instead of only afterwards.
        "RUNNING" => "Active",
        // Ran, but not against the field: a guest, or somebody in the wrong class by
        // arrangement.
        "OOC" => "NotCompeting",
        // Finished, deliberately untimed. `Finished` is the standard's "there is a result
        // but it is not a time", which is exactly this.
        "NOTIME" => "Finished",
        "OT" => "OverTime",
        "NC" => "NotCompeting",
        _ => "Inactive",
    }
}

/// The steel code for an IOF status, for imported results.
pub fn status_from_iof(status: &str) -> &'static str {
    match status.trim() {
        "OK" => "OK",
        "Finished" => "NOTIME",
        "MissingPunch" => "MP",
        "Active" => "RUNNING",
        "NotCompeting" => "OOC",
        "DidNotStart" | "Inactive" => "DNS",
        "DidNotFinish" | "Cancelled" => "DNF",
        "Disqualified" => "DSQ",
        "OverTime" => "OT",
        _ => "DNS",
    }
}

// ---- parsing ----------------------------------------------------------------

/// Parses an IOF XML list.
///
/// Fails only on malformed XML or an unrecognised root element; anything the standard
/// allows that this module does not model is skipped.
pub fn parse(xml: &str) -> Result<IofDocument> {
    let mut reader = Reader::from_str(xml);
    let config = reader.config_mut();
    config.trim_text(true);
    config.expand_empty_elements = true;

    let mut doc = IofDocument::default();
    // The element path, by local name, so a value is attributed to the right owner:
    // `Organisation/Name` and `Class/Name` are both `Name`.
    let mut path: Vec<String> = Vec::new();
    let mut buf = Vec::new();
    // Text is gathered until the element closes rather than applied per event: the
    // reader emits an entity reference (`&amp;`) as its own event, so "Bergen & Omegn"
    // arrives as three events that have to be rejoined before they mean anything.
    let mut text = String::new();

    // The class an EntryList person named, applied once their entry closes.
    let mut current_class: Option<IofClass> = None;
    let mut current_person: Option<IofPerson> = None;
    let mut entry_class: Option<(Option<String>, String)> = None;
    // The `type` of the `Contact` open, which is what tells an email from a phone number.
    let mut contact_type: Option<String> = None;

    loop {
        match reader.read_event_into(&mut buf).context("malformed XML")? {
            XmlEvent::Eof => break,
            XmlEvent::Start(e) => {
                let name = local_name(&e);
                if doc.kind.is_none() && path.is_empty() {
                    let Some(kind) = IofListKind::from_element(&name) else {
                        bail!("not an IOF entry, start or result list: <{name}>");
                    };
                    doc.kind = Some(kind);
                    doc.created = attribute(&e, "createTime");
                    doc.creator = attribute(&e, "creator");
                }
                let kind = doc.kind.unwrap_or(IofListKind::EntryList);

                if Some(name.as_str()) == kind.class_element() {
                    current_class = Some(IofClass::default());
                } else if name == kind.person_element() {
                    current_person = Some(IofPerson::default());
                    entry_class = None;
                }
                if name == "Person"
                    && let Some(person) = current_person.as_mut()
                {
                    person.sex = attribute(&e, "sex").filter(|s| s == "M" || s == "F");
                }
                if name == "Contact" {
                    contact_type = attribute(&e, "type");
                }
                path.push(name);
                text.clear();
            }
            XmlEvent::Text(t) => {
                text.push_str(&t.xml10_content());
            }
            XmlEvent::CData(t) => {
                text.push_str(&t.xml10_content());
            }
            XmlEvent::GeneralRef(r) => {
                match r.resolve_char_ref() {
                    Ok(Some(ch)) => text.push(ch),
                    // A named entity the reader does not resolve: keep it as written
                    // rather than dropping part of somebody's club name.
                    _ => {
                        text.push('&');
                        text.push_str(&r.as_ref());
                        text.push(';');
                    }
                }
            }
            XmlEvent::End(e) => {
                let name = local_name_end(&e);
                let kind = doc.kind.unwrap_or(IofListKind::EntryList);

                let value = text.trim().to_owned();
                text.clear();
                if name == "Contact"
                    && path.len() >= 2
                    && path[path.len() - 2] == "Person"
                    && contact_type.take().as_deref() == Some("EmailAddress")
                    && !value.is_empty()
                {
                    set(&mut current_person, |p| p.email = Some(value.clone()));
                }
                if !value.is_empty() {
                    apply_text(
                        &path,
                        &value,
                        &mut doc,
                        &mut current_class,
                        &mut current_person,
                        &mut entry_class,
                    );
                }

                if name == kind.person_element() {
                    if let Some(person) = current_person.take() {
                        match (&mut current_class, entry_class.take()) {
                            // Start/result lists group by class already.
                            (Some(class), _) => class.people.push(person),
                            // An entry names its own class, so people are gathered into
                            // the class they claim, creating it the first time.
                            (None, Some((id, class_name))) => {
                                class_for(&mut doc, id, class_name).people.push(person)
                            }
                            (None, None) => {
                                class_for(&mut doc, None, String::new()).people.push(person)
                            }
                        }
                    }
                } else if Some(name.as_str()) == kind.class_element() {
                    if let Some(class) = current_class.take() {
                        doc.classes.push(class);
                    }
                }
                path.pop();
            }
            _ => {}
        }
        buf.clear();
    }

    if doc.kind.is_none() {
        bail!("empty document: no IOF list element found");
    }
    if let Some(unclosed) = path.last() {
        // A truncated file would otherwise import as a short list rather than an error,
        // which is the worst way to lose half an entry list.
        bail!("document ends inside <{unclosed}>");
    }
    Ok(doc)
}

/// Routes one text node to the field its element path identifies.
fn apply_text(
    path: &[String],
    text: &str,
    doc: &mut IofDocument,
    class: &mut Option<IofClass>,
    person: &mut Option<IofPerson>,
    entry_class: &mut Option<(Option<String>, String)>,
) {
    let leaf = path.last().map(String::as_str).unwrap_or("");
    let parent = path.len().checked_sub(2).map(|i| path[i].as_str()).unwrap_or("");
    let grand = path.len().checked_sub(3).map(|i| path[i].as_str()).unwrap_or("");

    // A person element is open exactly while `person` is `Some`, which is what tells a
    // card or a start time apart from the same element name elsewhere in the file.
    let in_person = person.is_some();

    match (grand, parent, leaf) {
        (_, "Event", "Name") => doc.event = Some(text.to_owned()),

        // Class of a start/result block, or of an individual entry.
        (_, "Class", "Name") | (_, "Class", "ShortName") => {
            if let Some(c) = class.as_mut() {
                if c.name.is_empty() {
                    c.name = text.to_owned();
                }
            } else {
                let slot = entry_class.get_or_insert((None, String::new()));
                if slot.1.is_empty() {
                    slot.1 = text.to_owned();
                }
            }
        }
        (_, "Class", "Id") => {
            if let Some(c) = class.as_mut() {
                c.id = Some(text.to_owned());
            } else {
                entry_class.get_or_insert((None, String::new())).0 = Some(text.to_owned());
            }
        }

        // Person identity.
        ("Person", "Name", "Family") => set(person, |p| p.family = Some(text.to_owned())),
        ("Person", "Name", "Given") => set(person, |p| p.given = Some(text.to_owned())),
        (_, "Person", "Id") => set(person, |p| p.id = Some(text.to_owned())),
        (_, "PersonEntry", "Id") | (_, "PersonStart", "EntryId") | (_, "PersonResult", "EntryId") => {
            set(person, |p| p.entry_id = Some(text.to_owned()))
        }
        (_, "Person", "BirthDate") => set(person, |p| p.birth_date = Some(text.to_owned())),
        (_, "PersonEntry", "RaceNumber") => set(person, |p| {
            if let Ok(n) = text.trim().parse::<u32>()
                && !p.races.contains(&n)
            {
                p.races.push(n);
            }
        }),
        // **The short name wins** — "Salgótarjáni Dornyay SE", not the registered
        // "Salgótarjáni Dornyay Sportegyesület" — because a club is read off a start list, a
        // results board and a slip, where the long one does not fit. The full name only where
        // the file gives no short one, whichever of the two comes first.
        (_, "Organisation", "Name") => set(person, |p| {
            if p.club.is_none() {
                p.club = Some(text.to_owned())
            }
        }),
        (_, "Organisation", "ShortName") => set(person, |p| p.club = Some(text.to_owned())),
        (_, "Organisation", "Id") => set(person, |p| p.club_id = Some(text.to_owned())),

        // Card and bib appear directly under the entry, start or result element.
        (_, _, "ControlCard") if in_person => set(person, |p| p.card = Some(text.to_owned())),
        (_, _, "BibNumber") if in_person => set(person, |p| p.bib = Some(text.to_owned())),

        (_, _, "StartTime") if in_person => set(person, |p| p.start_time = Some(text.to_owned())),
        (_, _, "FinishTime") if in_person => set(person, |p| p.finish_time = Some(text.to_owned())),
        (_, "Result", "Time") => {
            set(person, |p| p.time_seconds = parse_seconds(text));
        }
        (_, "Result", "Position") => set(person, |p| p.position = text.parse().ok()),
        (_, "Result", "Status") => set(person, |p| p.status = Some(text.to_owned())),
        _ => {}
    }
}

fn set(person: &mut Option<IofPerson>, f: impl FnOnce(&mut IofPerson)) {
    if let Some(p) = person.as_mut() {
        f(p);
    }
}

/// `Result/Time` is seconds, but files in the wild also carry `mm:ss` and `h:mm:ss`.
fn parse_seconds(text: &str) -> Option<i64> {
    if let Ok(n) = text.trim().parse::<f64>() {
        return Some(n.round() as i64);
    }
    let mut total: i64 = 0;
    for part in text.trim().split(':') {
        total = total * 60 + part.parse::<i64>().ok()?;
    }
    Some(total)
}

// ---- course data -------------------------------------------------------------

/// Courses as a course-setting program exports them.
///
/// This is a different root element from the three lists above (`CourseData`, not
/// `EntryList`), carrying what the planner drew rather than who entered: each course's
/// controls in order, and which class runs which course. It is what both Purple Pen and
/// OCAD write when asked for IOF XML, which is why importing it is the way to get a
/// season's courses into steel without retyping every control code.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofCourseData {
    /// `Event/Name`, when the file names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// `creator` attribute — "Purple Pen 3.5.1", "OCAD 2020", and so on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    #[serde(default)]
    pub courses: Vec<IofCourse>,
    /// Which class runs which course. A class with no assignment runs nothing; a course
    /// with no class is drawn but unused.
    #[serde(default)]
    pub class_courses: Vec<IofClassCourse>,
    /// Where the controls, starts and finishes are, in metres from the first of them: east and
    /// north. From their coordinates, else from the map and its scale; empty where there is neither.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<IofControl>,
}

/// One control of a course file, as a point on the ground.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofControl {
    pub code: String,
    /// `Start`, `Control`, `Finish`.
    pub kind: String,
    pub x: f64,
    pub y: f64,
}

/// A control as the file has it, before every one of them is known.
#[derive(Default)]
struct RawControl {
    code: String,
    kind: String,
    place: Option<(f64, f64)>,
    on_map: Option<(f64, f64)>,
}

/// The controls in metres. The earth is flat over a map: a degree of longitude is as long as the
/// first control's latitude makes it.
fn in_metres(raw: Vec<RawControl>, scale: Option<f64>) -> Vec<IofControl> {
    const DEGREE: f64 = 111_320.0;
    let placed = raw.iter().all(|c| c.place.is_some());
    let at = |c: &RawControl, first: &RawControl| -> Option<(f64, f64)> {
        if placed {
            let ((lng, lat), (lng0, lat0)) = (c.place?, first.place?);
            Some(((lng - lng0) * DEGREE * lat0.to_radians().cos(), (lat - lat0) * DEGREE))
        } else {
            // Millimetres on the paper, north up.
            let ((x, y), (x0, y0)) = (c.on_map?, first.on_map?);
            let metres = scale? / 1000.0;
            Some(((x - x0) * metres, (y - y0) * metres))
        }
    };
    let Some(first) = raw.first() else { return Vec::new() };
    let round = |v: f64| (v * 10.0).round() / 10.0;
    raw.iter()
        .filter_map(|c| {
            let (x, y) = at(c, first)?;
            Some(IofControl { code: c.code.clone(), kind: c.kind.clone(), x: round(x), y: round(y) })
        })
        .collect()
}

/// One course: its name, and the controls in the order they must be visited.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofCourse {
    /// `Course/Id`, where the planner's program writes one (OCAD does not).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub name: String,
    /// Course length in metres, when stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_metres: Option<f64>,
    /// Total climb in metres, when stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub climb_metres: Option<f64>,
    /// Control codes in course order: **the start first**, then the numbered controls.
    ///
    /// The finish and any crossing points are left out. They are not punched as codes —
    /// a SPORTident finish arrives as a `FINISH` marker, not a control number — so
    /// carrying them here would make every card look as if it had missed a control.
    #[serde(default)]
    pub controls: Vec<String>,
    /// Whether the file actually marked a start (`CourseControl type="Start"`).
    ///
    /// Reported because the first entry of `controls` is taken to be the start. When a
    /// file marks none, that first entry is a real control being read as one, and the
    /// importer says so rather than quietly dropping it from the course.
    #[serde(default)]
    pub has_start: bool,
    /// The finish the course ends at, by its code on the map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<String>,
}

/// "This class runs that course."
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IofClassCourse {
    pub class_name: String,
    pub course_name: String,
}

/// Parses an IOF XML `CourseData` document.
///
/// Same tolerance as [`parse`]: anything the standard allows but this module does not
/// model is skipped, so a file carrying map positions, symbols and taped routes imports
/// as the control codes it also carries.
pub fn parse_courses(xml: &str) -> Result<IofCourseData> {
    let mut reader = Reader::from_str(xml);
    let config = reader.config_mut();
    config.trim_text(true);
    config.expand_empty_elements = true;

    let mut data = IofCourseData::default();
    let mut path: Vec<String> = Vec::new();
    let mut buf = Vec::new();
    let mut text = String::new();

    let mut course: Option<IofCourse> = None;
    // The `type` of the CourseControl currently open, which is what decides whether the
    // code inside it is a start, a control, or a finish to be ignored.
    let mut control_kind: Option<String> = None;
    let mut assignment: Option<IofClassCourse> = None;
    let mut seen_root = false;
    let mut scale: Option<f64> = None;
    let mut placed: Vec<RawControl> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf).context("malformed XML")? {
            XmlEvent::Eof => break,
            XmlEvent::Start(e) => {
                let name = local_name(&e);
                if !seen_root && path.is_empty() {
                    if name != "CourseData" {
                        bail!("not IOF course data: <{name}>");
                    }
                    seen_root = true;
                    data.creator = attribute(&e, "creator");
                }
                match name.as_str() {
                    "Course" => course = Some(IofCourse::default()),
                    // Absent `type` is treated as an ordinary control: that is the only
                    // reading under which a file missing the attribute still describes a
                    // course, and the alternative would silently shorten it.
                    "CourseControl" => {
                        control_kind = Some(attribute(&e, "type").unwrap_or_else(|| "Control".into()))
                    }
                    "ClassCourseAssignment" => assignment = Some(IofClassCourse::default()),
                    // The control itself, with where it is — beside the courses, not in one.
                    "Control" if course.is_none() => placed.push(RawControl {
                        kind: attribute(&e, "type").unwrap_or_else(|| "Control".into()),
                        ..Default::default()
                    }),
                    "Position" | "MapPosition" if course.is_none() && path.last().is_some_and(|p| p == "Control") => {
                        let number = |key: &str| attribute(&e, key).and_then(|v| v.trim().parse::<f64>().ok());
                        if let Some(control) = placed.last_mut() {
                            if name == "Position" {
                                control.place = number("lng").zip(number("lat"));
                            } else {
                                control.on_map = number("x").zip(number("y"));
                            }
                        }
                    }
                    _ => {}
                }
                path.push(name);
                text.clear();
            }
            XmlEvent::Text(t) => text.push_str(&t.xml10_content()),
            XmlEvent::CData(t) => text.push_str(&t.xml10_content()),
            XmlEvent::GeneralRef(r) => match r.resolve_char_ref() {
                Ok(Some(ch)) => text.push(ch),
                _ => {
                    text.push('&');
                    text.push_str(&r.as_ref());
                    text.push(';');
                }
            },
            XmlEvent::End(e) => {
                let name = local_name_end(&e);
                let value = text.trim().to_owned();
                text.clear();
                if course.is_none() && !value.is_empty() {
                    match (path.len().checked_sub(2).map(|i| path[i].as_str()), name.as_str()) {
                        (Some("Control"), "Id") => {
                            if let Some(control) = placed.last_mut() {
                                control.code = value.clone();
                            }
                        }
                        (Some("Map"), "Scale") => scale = value.parse().ok(),
                        _ => {}
                    }
                }
                if !value.is_empty() {
                    apply_course_text(
                        &path,
                        &value,
                        &mut data,
                        &mut course,
                        control_kind.as_deref(),
                        &mut assignment,
                    );
                }

                match name.as_str() {
                    "Course" => {
                        if let Some(c) = course.take()
                            && !c.name.is_empty()
                        {
                            data.courses.push(c);
                        }
                    }
                    "CourseControl" => control_kind = None,
                    "ClassCourseAssignment" => {
                        if let Some(a) = assignment.take()
                            && !a.class_name.is_empty()
                            && !a.course_name.is_empty()
                        {
                            data.class_courses.push(a);
                        }
                    }
                    _ => {}
                }
                path.pop();
            }
            _ => {}
        }
        buf.clear();
    }

    if !seen_root {
        bail!("empty document: no <CourseData> element found");
    }
    if let Some(unclosed) = path.last() {
        bail!("document ends inside <{unclosed}>");
    }
    placed.retain(|c| !c.code.is_empty());
    data.controls = in_metres(placed, scale);
    Ok(data)
}

/// Routes one text node of a course file to the field its element path identifies.
fn apply_course_text(
    path: &[String],
    text: &str,
    data: &mut IofCourseData,
    course: &mut Option<IofCourse>,
    control_kind: Option<&str>,
    assignment: &mut Option<IofClassCourse>,
) {
    let leaf = path.last().map(String::as_str).unwrap_or("");
    let parent = path.len().checked_sub(2).map(|i| path[i].as_str()).unwrap_or("");

    match (parent, leaf) {
        ("Event", "Name") => data.event = Some(text.to_owned()),

        ("Course", "Name") => {
            if let Some(c) = course.as_mut()
                && c.name.is_empty()
            {
                c.name = text.to_owned();
            }
        }
        ("Course", "Id") => {
            if let Some(c) = course.as_mut() {
                c.id = Some(text.to_owned());
            }
        }
        ("Course", "Length") => {
            if let Some(c) = course.as_mut() {
                c.length_metres = text.parse().ok();
            }
        }
        ("Course", "Climb") => {
            if let Some(c) = course.as_mut() {
                c.climb_metres = text.parse().ok();
            }
        }

        // The code lives in a `<Control>` child of the `<CourseControl>`, whose `type`
        // says what it is. Top-level `<Control><Id>` blocks — the control descriptions
        // with their map positions — sit at a different path and are ignored.
        ("CourseControl", "Control") => {
            if let Some(c) = course.as_mut() {
                match control_kind {
                    // Placed at the front rather than appended, so the start leads the
                    // list whatever order the file wrote it in. Only the first counts: a
                    // course has one start, and a second would push the real one down.
                    Some("Start") if !c.has_start => {
                        c.has_start = true;
                        c.controls.insert(0, text.to_owned());
                    }
                    Some("Start") => {}
                    // Everything that is not a start, a finish or a crossing point is a
                    // control to be punched, in the order the file lists it.
                    Some("Finish") => c.finish = Some(text.to_owned()),
                    Some("CrossingPoint") => {}
                    _ => c.controls.push(text.to_owned()),
                }
            }
        }

        ("ClassCourseAssignment", "ClassName") => {
            if let Some(a) = assignment.as_mut() {
                a.class_name = text.to_owned();
            }
        }
        ("ClassCourseAssignment", "CourseName") => {
            if let Some(a) = assignment.as_mut() {
                a.course_name = text.to_owned();
            }
        }
        _ => {}
    }
}

/// The class with this id/name, appending it if this is the first person in it.
fn class_for(doc: &mut IofDocument, id: Option<String>, name: String) -> &mut IofClass {
    let found = doc
        .classes
        .iter()
        .position(|c| (id.is_some() && c.id == id) || (id.is_none() && c.name == name));
    match found {
        Some(i) => &mut doc.classes[i],
        None => {
            doc.classes.push(IofClass { id, name, people: Vec::new(), teams: Vec::new(), course: None, short_name: None, sex: None });
            doc.classes.last_mut().unwrap()
        }
    }
}

/// The element name without its namespace prefix.
fn local_name(e: &BytesStart<'_>) -> String {
    strip_prefix(e.name().as_ref())
}

fn local_name_end(e: &BytesEnd<'_>) -> String {
    strip_prefix(e.name().as_ref())
}

fn strip_prefix(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_owned()
}

fn attribute(e: &BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find_map(|a| (strip_prefix(a.key.as_ref()) == key).then(|| a.value.into_owned()))
}

// ---- writing ----------------------------------------------------------------

/// Serialises a document as IOF XML 3.0.
///
/// `kind` comes from the document; a document with none is an error rather than a guess,
/// because the three lists are not interchangeable to whatever reads the file next.
pub fn write(doc: &IofDocument) -> Result<String> {
    let kind = doc.kind.context("document does not say which IOF list it is")?;
    let mut w = Writer::new_with_indent(Vec::new(), b' ', 2);

    w.write_event(XmlEvent::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))?;

    let mut root = BytesStart::new(kind.element());
    root.push_attribute(("xmlns", IOF_NS));
    root.push_attribute(("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"));
    root.push_attribute(("iofVersion", IOF_VERSION));
    let created = doc
        .created
        .clone()
        // Whole seconds: nanoseconds are valid XML Schema and more than a .NET reader parses.
        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    root.push_attribute(("createTime", created.as_str()));
    root.push_attribute(("creator", doc.creator.as_deref().unwrap_or(CREATOR)));
    if doc.world_ranking {
        root.push_attribute(("status", "Complete"));
    }
    w.write_event(XmlEvent::Start(root))?;

    if let Some(name) = &doc.event {
        w.write_event(XmlEvent::Start(BytesStart::new("Event")))?;
        text_element(&mut w, "Name", name)?;
        let start_time = |w: &mut Writer<Vec<u8>>, race: &IofRace| -> Result<()> {
            if let Some(date) = &race.date {
                w.write_event(XmlEvent::Start(BytesStart::new("StartTime")))?;
                text_element(w, "Date", date)?;
                if let Some(time) = &race.time {
                    text_element(w, "Time", time)?;
                }
                w.write_event(XmlEvent::End(BytesEnd::new("StartTime")))?;
            }
            Ok(())
        };
        // As OE writes them: a one-race event carries its start itself, one race of several
        // carries it on its `Race`. The `Race` goes out either way, because OE's multi-day
        // edition writes one even for a single race, and the entry system reads its number.
        match &doc.race {
            Some(race) => {
                if race.alone || doc.world_ranking {
                    start_time(&mut w, race)?;
                }
            }
            None => {}
        }
        match doc.race.as_ref().filter(|_| !doc.world_ranking) {
            Some(race) => {
                w.write_event(XmlEvent::Start(BytesStart::new("Race")))?;
                text_element(&mut w, "RaceNumber", &race.number.to_string())?;
                text_element(&mut w, "Name", &race.name)?;
                start_time(&mut w, race)?;
                w.write_event(XmlEvent::End(BytesEnd::new("Race")))?;
            }
            None => {}
        }
        w.write_event(XmlEvent::End(BytesEnd::new("Event")))?;
    }
    let race_number = doc.race.as_ref().filter(|_| !doc.world_ranking).map(|r| r.number.to_string());
    let opened = |name: &'static str| {
        let mut element = BytesStart::new(name);
        if let Some(number) = &race_number {
            element.push_attribute(("raceNumber", number.as_str()));
        }
        element
    };

    for class in &doc.classes {
        if let Some(class_el) = kind.class_element() {
            w.write_event(XmlEvent::Start(BytesStart::new(class_el)))?;
            if kind == IofListKind::ResultList {
                write_result_class(&mut w, class, doc.world_ranking)?;
            } else {
                write_class(&mut w, class)?;
            }
        }
        for person in &class.people {
            w.write_event(XmlEvent::Start(BytesStart::new(kind.person_element())))?;
            // First in all three, as the schema orders them: `Id` on an entry, `EntryId` on
            // a start or a result.
            if let Some(entry) = &person.entry_id {
                let element = match kind {
                    IofListKind::EntryList => "Id",
                    _ => "EntryId",
                };
                text_element(&mut w, element, entry)?;
            }
            write_person(&mut w, person, kind == IofListKind::ResultList, doc.world_ranking.then_some("IOF"))?;

            match kind {
                IofListKind::EntryList => {
                    // The schema's order is the card, then the class. No class block wraps an
                    // entry, so each one names its class.
                    if let Some(card) = &person.card {
                        text_element(&mut w, "ControlCard", card)?;
                    }
                    write_class(&mut w, class)?;
                }
                IofListKind::StartList => {
                    w.write_event(XmlEvent::Start(opened("Start")))?;
                    if let Some(bib) = &person.bib {
                        text_element(&mut w, "BibNumber", bib)?;
                    }
                    if let Some(t) = &person.start_time {
                        text_element(&mut w, "StartTime", t)?;
                    }
                    if let Some(card) = &person.card {
                        text_element(&mut w, "ControlCard", card)?;
                    }
                    w.write_event(XmlEvent::End(BytesEnd::new("Start")))?;
                }
                IofListKind::ResultList => {
                    for race in &person.earlier {
                        let number = race.race.to_string();
                        write_result(&mut w, Some(&number), race, None, &[], person.card.as_deref())?;
                    }
                    let current = IofRaceResult {
                        race: 0,
                        bib: person.bib.clone(),
                        start_time: person.start_time.clone(),
                        finish_time: person.finish_time.clone(),
                        time_seconds: person.time_seconds,
                        time_behind: person.time_behind,
                        position: person.position,
                        status: person.status.clone(),
                    };
                    write_result(
                        &mut w,
                        race_number.as_deref(),
                        &current,
                        person.overall.as_ref(),
                        &person.splits,
                        person.card.as_deref(),
                    )?;
                }
            }

            w.write_event(XmlEvent::End(BytesEnd::new(kind.person_element())))?;
        }
        for team in &class.teams {
            write_team(&mut w, team, race_number.as_deref())?;
        }
        if let Some(class_el) = kind.class_element() {
            w.write_event(XmlEvent::End(BytesEnd::new(class_el)))?;
        }
    }

    w.write_event(XmlEvent::End(BytesEnd::new(kind.element())))?;
    Ok(String::from_utf8(w.into_inner())?)
}

/// One `TeamResult`, its runners in the order of their legs.
fn write_team(w: &mut Writer<Vec<u8>>, team: &IofTeam, race_number: Option<&str>) -> Result<()> {
    w.write_event(XmlEvent::Start(BytesStart::new("TeamResult")))?;
    text_element(w, "Name", &team.name)?;
    if let Some(club) = &team.club {
        w.write_event(XmlEvent::Start(BytesStart::new("Organisation")))?;
        text_element(w, "Name", club)?;
        w.write_event(XmlEvent::End(BytesEnd::new("Organisation")))?;
    }
    if let Some(bib) = &team.bib {
        text_element(w, "BibNumber", bib)?;
    }
    let of_leg = |w: &mut Writer<Vec<u8>>, name: &str, value: Option<i64>| -> Result<()> {
        let Some(value) = value else { return Ok(()) };
        let mut element = BytesStart::new(name);
        element.push_attribute(("type", "Leg"));
        w.write_event(XmlEvent::Start(element))?;
        w.write_event(XmlEvent::Text(BytesText::new(&value.to_string())))?;
        w.write_event(XmlEvent::End(BytesEnd::new(name)))?;
        Ok(())
    };
    for IofTeamMember { leg, person, after } in &team.members {
        w.write_event(XmlEvent::Start(BytesStart::new("TeamMemberResult")))?;
        if let Some(entry) = &person.entry_id {
            text_element(w, "EntryId", entry)?;
        }
        write_person(w, person, true, None)?;
        let mut element = BytesStart::new("Result");
        if let Some(number) = race_number {
            element.push_attribute(("raceNumber", number));
        }
        w.write_event(XmlEvent::Start(element))?;
        text_element(w, "Leg", &leg.to_string())?;
        for (name, value) in [("BibNumber", &person.bib), ("StartTime", &person.start_time), ("FinishTime", &person.finish_time)] {
            if let Some(value) = value {
                text_element(w, name, value)?;
            }
        }
        if let Some(secs) = person.time_seconds {
            text_element(w, "Time", &secs.to_string())?;
        }
        of_leg(w, "TimeBehind", person.time_behind)?;
        of_leg(w, "Position", person.position)?;
        text_element(w, "Status", person.status.as_deref().unwrap_or("OK"))?;
        if let Some(after) = after {
            write_overall(w, after)?;
        }
        write_splits(w, &person.splits)?;
        if let Some(card) = &person.card {
            text_element(w, "ControlCard", card)?;
        }
        w.write_event(XmlEvent::End(BytesEnd::new("Result")))?;
        w.write_event(XmlEvent::End(BytesEnd::new("TeamMemberResult")))?;
    }
    w.write_event(XmlEvent::End(BytesEnd::new("TeamResult")))?;
    Ok(())
}

/// One `Result`, in the schema's order: the run, its status, the standings, the splits, and
/// the card last.
fn write_result(
    w: &mut Writer<Vec<u8>>,
    race_number: Option<&str>,
    race: &IofRaceResult,
    overall: Option<&IofOverall>,
    splits: &[IofSplit],
    card: Option<&str>,
) -> Result<()> {
    let mut element = BytesStart::new("Result");
    if let Some(number) = race_number {
        element.push_attribute(("raceNumber", number));
    }
    w.write_event(XmlEvent::Start(element))?;
    if let Some(bib) = &race.bib {
        text_element(w, "BibNumber", bib)?;
    }
    if let Some(t) = &race.start_time {
        text_element(w, "StartTime", t)?;
    }
    if let Some(t) = &race.finish_time {
        text_element(w, "FinishTime", t)?;
    }
    if let Some(secs) = race.time_seconds {
        text_element(w, "Time", &secs.to_string())?;
    }
    if let Some(behind) = race.time_behind {
        text_element(w, "TimeBehind", &behind.to_string())?;
    }
    if let Some(pos) = race.position {
        text_element(w, "Position", &pos.to_string())?;
    }
    // Status is required by the schema; a result with none is a finish.
    text_element(w, "Status", race.status.as_deref().unwrap_or("OK"))?;
    if let Some(overall) = overall {
        write_overall(w, overall)?;
    }
    write_splits(w, splits)?;
    if let Some(card) = card {
        text_element(w, "ControlCard", card)?;
    }
    w.write_event(XmlEvent::End(BytesEnd::new("Result")))?;
    Ok(())
}

fn write_overall(w: &mut Writer<Vec<u8>>, overall: &IofOverall) -> Result<()> {
    w.write_event(XmlEvent::Start(BytesStart::new("OverallResult")))?;
    if let Some(secs) = overall.time_seconds {
        text_element(w, "Time", &secs.to_string())?;
    }
    if let Some(behind) = overall.time_behind {
        text_element(w, "TimeBehind", &behind.to_string())?;
    }
    if let Some(pos) = overall.position {
        text_element(w, "Position", &pos.to_string())?;
    }
    text_element(w, "Status", &overall.status)?;
    w.write_event(XmlEvent::End(BytesEnd::new("OverallResult")))?;
    Ok(())
}

fn write_splits(w: &mut Writer<Vec<u8>>, splits: &[IofSplit]) -> Result<()> {
    for split in splits {
        let mut element = BytesStart::new("SplitTime");
        if split.time.is_none() {
            element.push_attribute(("status", "Missing"));
        }
        w.write_event(XmlEvent::Start(element))?;
        text_element(w, "ControlCode", &split.control)?;
        if let Some(time) = split.time {
            text_element(w, "Time", &time.to_string())?;
        }
        w.write_event(XmlEvent::End(BytesEnd::new("SplitTime")))?;
    }
    Ok(())
}

fn write_class(w: &mut Writer<Vec<u8>>, class: &IofClass) -> Result<()> {
    w.write_event(XmlEvent::Start(class_start(class)))?;
    if let Some(id) = &class.id {
        text_element(w, "Id", id)?;
    }
    text_element(w, "Name", &class.name)?;
    w.write_event(XmlEvent::End(BytesEnd::new("Class")))?;
    Ok(())
}

/// `<Class>`, with the sex it is for where it says.
fn class_start(class: &IofClass) -> BytesStart<'_> {
    let mut element = BytesStart::new("Class");
    if let Some(sex) = class.sex.as_deref().filter(|s| matches!(*s, "M" | "F" | "B")) {
        element.push_attribute(("sex", sex));
    }
    element
}

/// A result list's class, as OE writes one: the list mode and a short name on the class, then
/// the course it ran.
fn write_result_class(w: &mut Writer<Vec<u8>>, class: &IofClass, world_ranking: bool) -> Result<()> {
    let mut element = class_start(class);
    if !world_ranking {
        element.push_attribute(("resultListMode", "Default"));
    }
    w.write_event(XmlEvent::Start(element))?;
    if let Some(id) = &class.id {
        text_element(w, "Id", id)?;
    }
    text_element(w, "Name", &class.name)?;
    text_element(
        w,
        "ShortName",
        class.short_name.as_deref().unwrap_or(&class.name),
    )?;
    w.write_event(XmlEvent::End(BytesEnd::new("Class")))?;
    if let Some(course) = &class.course {
        w.write_event(XmlEvent::Start(BytesStart::new("Course")))?;
        if let Some(id) = &course.id {
            text_element(w, "Id", id)?;
        }
        text_element(w, "Name", &course.name)?;
        if let Some(length) = course.length {
            text_element(w, "Length", &length.to_string())?;
        }
        if let Some(climb) = course.climb {
            text_element(w, "Climb", &climb.to_string())?;
        }
        text_element(w, "NumberOfControls", &course.controls.to_string())?;
        w.write_event(XmlEvent::End(BytesEnd::new("Course")))?;
    }
    Ok(())
}

/// `short_names`: the club's name again as its `ShortName`, as OE's result lists carry it.
/// `issuer`: whose number the person's id is, said on it (`Id/@type`).
fn write_person(w: &mut Writer<Vec<u8>>, person: &IofPerson, short_names: bool, issuer: Option<&str>) -> Result<()> {
    let mut element = BytesStart::new("Person");
    if let Some(sex) = person.sex.as_deref().filter(|s| *s == "M" || *s == "F") {
        element.push_attribute(("sex", sex));
    }
    w.write_event(XmlEvent::Start(element))?;
    if let Some(id) = &person.id {
        let mut element = BytesStart::new("Id");
        if let Some(issuer) = issuer {
            element.push_attribute(("type", issuer));
        }
        w.write_event(XmlEvent::Start(element))?;
        w.write_event(XmlEvent::Text(BytesText::new(id)))?;
        w.write_event(XmlEvent::End(BytesEnd::new("Id")))?;
    }
    w.write_event(XmlEvent::Start(BytesStart::new("Name")))?;
    // Order matters to the schema: Family then Given, and both are required.
    text_element(w, "Family", person.family.as_deref().unwrap_or(""))?;
    text_element(w, "Given", person.given.as_deref().unwrap_or(""))?;
    w.write_event(XmlEvent::End(BytesEnd::new("Name")))?;
    if let Some(born) = person.birth_date.as_deref().and_then(schema_date) {
        text_element(w, "BirthDate", &born)?;
    }
    // Last of the person's, as the schema orders them and OE writes them.
    if let Some(email) = &person.email {
        let mut element = BytesStart::new("Contact");
        element.push_attribute(("type", "EmailAddress"));
        w.write_event(XmlEvent::Start(element))?;
        w.write_event(XmlEvent::Text(BytesText::new(email)))?;
        w.write_event(XmlEvent::End(BytesEnd::new("Contact")))?;
    }
    w.write_event(XmlEvent::End(BytesEnd::new("Person")))?;

    if let Some(club) = &person.club {
        w.write_event(XmlEvent::Start(BytesStart::new("Organisation")))?;
        if let Some(id) = &person.club_id {
            text_element(w, "Id", id)?;
        }
        text_element(w, "Name", club)?;
        if short_names {
            text_element(w, "ShortName", club)?;
        }
        // After the short name, as the schema orders them; OE writes the code as the text too.
        if let Some(code) = &person.country {
            let mut element = BytesStart::new("Country");
            element.push_attribute(("code", code.as_str()));
            w.write_event(XmlEvent::Start(element))?;
            w.write_event(XmlEvent::Text(BytesText::new(code)))?;
            w.write_event(XmlEvent::End(BytesEnd::new("Country")))?;
        }
        w.write_event(XmlEvent::End(BytesEnd::new("Organisation")))?;
    }
    Ok(())
}

/// A birth date as the schema's `xs:date` will take it. A year alone — which is what most
/// entries carry — goes out as the first of January, as OE writes it; anything else that is
/// not a date is left out rather than making the file invalid.
fn schema_date(value: &str) -> Option<String> {
    let value = value.trim();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match value.len() {
        4 if digits(value) => Some(format!("{value}-01-01")),
        10 if chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok() => Some(value.to_owned()),
        _ => None,
    }
}

fn text_element(w: &mut Writer<Vec<u8>>, name: &str, value: &str) -> Result<()> {
    w.write_event(XmlEvent::Start(BytesStart::new(name)))?;
    w.write_event(XmlEvent::Text(BytesText::new(value)))?;
    w.write_event(XmlEvent::End(BytesEnd::new(name)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY_LIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<EntryList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0"
           createTime="2026-07-01T09:00:00+02:00" creator="Entries R Us">
  <Event><Name>Summer Cup</Name></Event>
  <PersonEntry>
    <Person><Id>1234</Id><Name><Family>Kovács</Family><Given>Anna</Given></Name></Person>
    <Organisation><Name>Dornyay SE</Name></Organisation>
    <ControlCard>8012345</ControlCard>
    <Class><Id>21</Id><Name>W21</Name></Class>
  </PersonEntry>
  <PersonEntry>
    <Person><Name><Family>Nagy</Family><Given>Béla</Given></Name></Person>
    <Organisation><Name>Salgó SE</Name></Organisation>
    <Class><Id>21</Id><Name>W21</Name></Class>
  </PersonEntry>
  <PersonEntry>
    <Person><Name><Family>Tóth</Family><Given>Csaba</Given></Name></Person>
    <ControlCard>8055555</ControlCard>
    <Class><Id>35</Id><Name>M35</Name></Class>
  </PersonEntry>
</EntryList>"#;

    #[test]
    fn a_course_file_says_where_its_controls_are() {
        let file = |place: &str| {
            parse_courses(&format!(
                r#"<CourseData xmlns="http://www.orienteering.org/datastandard/3.0"><RaceCourseData><Map><Scale>10000</Scale></Map>
                <Control type="Start"><Id>S1</Id>{}</Control><Control type="Control"><Id>31</Id>{}</Control>
                <Control type="Finish"><Id>F1</Id>{}</Control>
                <Course><Name>A</Name><CourseControl type="Start"><Control>S1</Control></CourseControl>
                <CourseControl type="Control"><Control>31</Control></CourseControl>
                <CourseControl type="Finish"><Control>F1</Control></CourseControl></Course></RaceCourseData></CourseData>"#,
                place.replace('@', "10"),
                place.replace('@', "20"),
                place.replace('@', "20"),
            ))
            .unwrap()
        };
        // A centimetre on a 1:10 000 map is a hundred metres.
        let on_map = file(r#"<MapPosition x="@" y="-5" unit="mm"/>"#);
        assert_eq!((on_map.controls[1].x, on_map.controls[1].y), (100.0, 0.0));
        assert_eq!((on_map.controls[0].kind.as_str(), on_map.controls[2].code.as_str()), ("Start", "F1"));
        assert_eq!(on_map.courses[0].finish.as_deref(), Some("F1"));
        assert_eq!(on_map.courses[0].controls, ["S1", "31"], "the places beside the courses are no part of one");
        // The coordinates, where there are any: ten degrees north.
        let on_earth = file(r#"<Position lng="19" lat="@"/><MapPosition x="1" y="1"/>"#);
        assert_eq!((on_earth.controls[1].x, on_earth.controls[1].y), (0.0, 1_113_200.0));
    }

    #[test]
    fn parses_an_entry_list_and_groups_people_by_the_class_they_entered() {
        let doc = parse(ENTRY_LIST).unwrap();
        assert_eq!(doc.kind, Some(IofListKind::EntryList));
        assert_eq!(doc.event.as_deref(), Some("Summer Cup"));
        assert_eq!(doc.creator.as_deref(), Some("Entries R Us"));
        assert_eq!(doc.classes.len(), 2);

        let w21 = &doc.classes[0];
        assert_eq!(w21.name, "W21");
        assert_eq!(w21.id.as_deref(), Some("21"));
        assert_eq!(w21.people.len(), 2);
        assert_eq!(w21.people[0].full_name(), "Anna Kovács");
        assert_eq!(w21.people[0].club.as_deref(), Some("Dornyay SE"));
        assert_eq!(w21.people[0].card.as_deref(), Some("8012345"));
        // A runner without a card is entered all the same; the field stays empty.
        assert_eq!(w21.people[1].card, None);

        assert_eq!(doc.classes[1].name, "M35");
        assert_eq!(doc.classes[1].people.len(), 1);
    }

    #[test]
    fn a_club_is_named_by_its_short_name_where_the_file_gives_one() {
        let entry = |org: &str| {
            format!(
                r#"<EntryList xmlns="http://www.orienteering.org/datastandard/3.0"><PersonEntry>
                <Person><Name><Family>A</Family><Given>B</Given></Name></Person>
                <Organisation>{org}</Organisation><Class><Name>F21</Name></Class>
                </PersonEntry></EntryList>"#
            )
        };
        let club = |org: &str| parse(&entry(org)).unwrap().classes[0].people[0].club.clone();
        let long = "<Name>Salgótarjáni Dornyay Sportegyesület</Name>";
        let short = "<ShortName>Salgótarjáni Dornyay SE</ShortName>";
        assert_eq!(club(&format!("{long}{short}")).as_deref(), Some("Salgótarjáni Dornyay SE"));
        assert_eq!(club(&format!("{short}{long}")).as_deref(), Some("Salgótarjáni Dornyay SE"));
        assert_eq!(club(long).as_deref(), Some("Salgótarjáni Dornyay Sportegyesület"));
    }

    #[test]
    fn reads_a_prefixed_namespace_and_ignores_elements_it_does_not_model() {
        let xml = r#"<?xml version="1.0"?>
<iof:StartList xmlns:iof="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0">
  <iof:ClassStart>
    <iof:Class><iof:Name>H21</iof:Name></iof:Class>
    <iof:Course><iof:Length>4800</iof:Length></iof:Course>
    <iof:PersonStart>
      <iof:Person><iof:Name><iof:Family>Szabó</iof:Family><iof:Given>Dóra</iof:Given></iof:Name></iof:Person>
      <iof:Start>
        <iof:BibNumber>7</iof:BibNumber>
        <iof:StartTime>2026-08-15T10:04:00+02:00</iof:StartTime>
        <iof:ControlCard>8099999</iof:ControlCard>
      </iof:Start>
    </iof:PersonStart>
  </iof:ClassStart>
</iof:StartList>"#;
        let doc = parse(xml).unwrap();
        assert_eq!(doc.kind, Some(IofListKind::StartList));
        let person = &doc.classes[0].people[0];
        assert_eq!(doc.classes[0].name, "H21");
        assert_eq!(person.full_name(), "Dóra Szabó");
        assert_eq!(person.bib.as_deref(), Some("7"));
        assert_eq!(person.start_time.as_deref(), Some("2026-08-15T10:04:00+02:00"));
        assert_eq!(person.card.as_deref(), Some("8099999"));
    }

    #[test]
    fn parses_results_including_times_written_as_clock_values() {
        let xml = r#"<ResultList iofVersion="3.0">
  <ClassResult>
    <Class><Name>M21</Name></Class>
    <PersonResult>
      <Person><Name><Family>Kiss</Family><Given>Elek</Given></Name></Person>
      <Result><Time>2145</Time><Position>1</Position><Status>OK</Status></Result>
    </PersonResult>
    <PersonResult>
      <Person><Name><Family>Varga</Family><Given>Ferenc</Given></Name></Person>
      <Result><Time>38:12</Time><Position>2</Position><Status>OK</Status></Result>
    </PersonResult>
    <PersonResult>
      <Person><Name><Family>Farkas</Family><Given>Gábor</Given></Name></Person>
      <Result><Status>MissingPunch</Status></Result>
    </PersonResult>
  </ClassResult>
</ResultList>"#;
        let doc = parse(xml).unwrap();
        let people = &doc.classes[0].people;
        assert_eq!(people[0].time_seconds, Some(2145));
        // 38:12 is minutes and seconds, not a number of seconds.
        assert_eq!(people[1].time_seconds, Some(38 * 60 + 12));
        assert_eq!(people[2].status.as_deref(), Some("MissingPunch"));
        assert_eq!(people[2].time_seconds, None);
    }

    #[test]
    fn rejects_xml_that_is_not_one_of_the_three_lists() {
        assert!(parse("<CourseData iofVersion=\"3.0\"><Course/></CourseData>").is_err());
        assert!(parse("<EntryList><PersonEntry>").is_err());
    }

    #[test]
    fn writing_then_parsing_returns_the_same_document() {
        let original = parse(ENTRY_LIST).unwrap();
        let xml = write(&original).unwrap();
        assert!(xml.contains(IOF_NS));
        let round_tripped = parse(&xml).unwrap();
        assert_eq!(round_tripped, original);
    }

    #[test]
    fn writes_a_start_list_with_times_and_cards() {
        let doc = IofDocument {
            kind: Some(IofListKind::StartList),
            world_ranking: false,
            event: Some("Summer Cup".into()),
            created: Some("2026-08-15T08:00:00+02:00".into()),
            // Written files always name their creator, so a round-trip reports ours.
            creator: Some("steel".into()),
            race: None,
            classes: vec![IofClass {
                teams: Vec::new(),
                id: Some("21".into()),
                name: "W21".into(),
                people: vec![IofPerson {
                    card: Some("8012345".into()),
                    start_time: Some("2026-08-15T10:02:00+02:00".into()),
                    ..IofPerson::default().with_name("Anna Kovács")
                }],
                course: None,
                short_name: None,
                sex: None,
            }],
        };
        let xml = write(&doc).unwrap();
        assert!(xml.contains("<StartTime>2026-08-15T10:02:00+02:00</StartTime>"));
        assert!(xml.contains("creator=\"steel\""));
        assert_eq!(parse(&xml).unwrap(), doc);
    }

    #[test]
    fn a_result_list_round_trips_through_our_own_writer() {
        let doc = IofDocument {
            kind: Some(IofListKind::ResultList),
            classes: vec![IofClass {
                teams: Vec::new(),
                id: None,
                name: "M21".into(),
                people: vec![
                    IofPerson {
                        time_seconds: Some(2145),
                        position: Some(1),
                        status: Some("OK".into()),
                        ..IofPerson::default().with_name("Elek Kiss")
                    },
                    IofPerson {
                        status: Some("MissingPunch".into()),
                        ..IofPerson::default().with_name("Gábor")
                    },
                ],
                course: None,
                short_name: None,
                sex: None,
            }],
            created: Some("2026-08-15T13:00:00+02:00".into()),
            ..IofDocument::default()
        };
        let parsed = parse(&write(&doc).unwrap()).unwrap();
        assert_eq!(parsed.classes[0].people[0].position, Some(1));
        assert_eq!(parsed.classes[0].people[1].status.as_deref(), Some("MissingPunch"));
        // A one-word name is a family name — the element the schema requires.
        assert_eq!(parsed.classes[0].people[1].family.as_deref(), Some("Gábor"));
    }

    #[test]
    fn the_event_carries_its_start_where_oe_writes_it() {
        let race = IofRace {
            number: 2,
            name: "Éjszakai".into(),
            date: Some("2026-04-24".into()),
            time: Some("21:00:00".into()),
            alone: false,
        };
        let doc = |race: IofRace| IofDocument {
            kind: Some(IofListKind::ResultList),
            event: Some("Nógrád Nagydíj 2026".into()),
            race: Some(race),
            classes: vec![IofClass {
                teams: Vec::new(),
                id: None,
                name: "F21".into(),
                people: vec![IofPerson::default().with_name("Kiss Anna")],
                course: None,
                short_name: None,
                sex: None,
            }],
            ..IofDocument::default()
        };
        let squeeze = |xml: &str| xml.split_whitespace().collect::<String>();

        // One race of several: its start on its `Race`, and every result says which race.
        let xml = write(&doc(race.clone())).unwrap();
        assert!(
            squeeze(&xml).contains(
                "<Event><Name>NógrádNagydíj2026</Name><Race><RaceNumber>2</RaceNumber><Name>Éjszakai</Name><StartTime><Date>2026-04-24</Date><Time>21:00:00</Time></StartTime></Race></Event>"
            ),
            "{xml}"
        );
        assert!(xml.contains(r#"<Result raceNumber="2">"#), "{xml}");
        assert!(xml.contains(r#"xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#), "{xml}");

        // The only race: its start on the event as well, before the race, as the schema
        // orders them.
        let xml = write(&doc(IofRace { alone: true, ..race })).unwrap();
        assert!(
            squeeze(&xml).contains(
                "<Event><Name>NógrádNagydíj2026</Name><StartTime><Date>2026-04-24</Date><Time>21:00:00</Time></StartTime><Race><RaceNumber>2</RaceNumber>"
            ),
            "{xml}"
        );
        assert_eq!(parse(&xml).unwrap().event.as_deref(), Some("Nógrád Nagydíj 2026"));

        // And OE's own header, which has no race in it, still reads.
        let oe = r#"<?xml version="1.0" encoding="utf-8"?>
 <ResultList xmlns="http://www.orienteering.org/datastandard/3.0"
 xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
 iofVersion="3.0" createTime="2026-11-19T21:07:14.301" creator="SportSoftware OE (M) V.12.1">
<Event><Name>Nógrád Nagydíj 2026 - Éjszakai</Name>
<StartTime><Date>2026-04-24</Date><Time>21:00:00.000</Time></StartTime></Event>
</ResultList>"#;
        let parsed = parse(oe).unwrap();
        assert_eq!(parsed.event.as_deref(), Some("Nógrád Nagydíj 2026 - Éjszakai"));
        assert!(parsed.classes.is_empty());
    }

    #[test]
    fn statuses_translate_both_ways() {
        assert_eq!(status_to_iof("MP"), "MissingPunch");
        assert_eq!(status_to_iof("ok"), "OK");
        // An unset status on a finisher is a finish.
        assert_eq!(status_to_iof(""), "OK");
        assert_eq!(status_from_iof("MissingPunch"), "MP");
        assert_eq!(status_from_iof("DidNotStart"), "DNS");
        // Anything unrecognised is treated as not having run, never as a valid time.
        assert_eq!(status_from_iof("SomethingNew"), "DNS");
    }

    #[test]
    fn writing_without_a_kind_is_refused_rather_than_guessed() {
        assert!(write(&IofDocument::default()).is_err());
    }

    // ---- course data ---------------------------------------------------------

    /// A Purple Pen export, in the shape it actually writes: the control descriptions
    /// first, then a course per control sequence, then the class assignments.
    const PURPLE_PEN: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<CourseData xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0"
            createTime="2026-08-01T18:22:11+02:00" creator="Purple Pen 3.5.1">
  <Event><Name>Spring Cup</Name></Event>
  <RaceCourseData>
    <Map><Scale>10000</Scale></Map>
    <Control type="Start"><Id>S1</Id><Position lat="47.1" lng="19.2"/></Control>
    <Control type="Control"><Id>31</Id><Position lat="47.2" lng="19.3"/></Control>
    <Control type="Control"><Id>32</Id></Control>
    <Control type="Finish"><Id>F1</Id></Control>
    <Course>
      <Name>Long</Name>
      <Length>5300</Length>
      <Climb>140</Climb>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>31</Control><LegLength>900</LegLength></CourseControl>
      <CourseControl type="Control"><Control>32</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course>
      <Name>Short</Name>
      <Length>2900</Length>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>32</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <ClassCourseAssignment><ClassName>M21</ClassName><CourseName>Long</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>W21</ClassName><CourseName>Long</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>M14</ClassName><CourseName>Short</CourseName></ClassCourseAssignment>
  </RaceCourseData>
</CourseData>"#;

    #[test]
    fn reads_a_purple_pen_course_export() {
        let data = parse_courses(PURPLE_PEN).unwrap();
        assert_eq!(data.event.as_deref(), Some("Spring Cup"));
        assert_eq!(data.creator.as_deref(), Some("Purple Pen 3.5.1"));
        assert_eq!(data.courses.len(), 2);

        let long = &data.courses[0];
        assert_eq!(long.name, "Long");
        assert_eq!(long.length_metres, Some(5300.0));
        assert_eq!(long.climb_metres, Some(140.0));
        // Start first, then the controls. The finish is not a punchable code.
        assert_eq!(long.controls, vec!["S1", "31", "32"]);
        assert!(long.has_start);

        assert_eq!(data.courses[1].controls, vec!["S1", "32"]);
        assert_eq!(data.courses[1].climb_metres, None);
    }

    #[test]
    fn class_assignments_map_classes_onto_courses() {
        let data = parse_courses(PURPLE_PEN).unwrap();
        let pairs: Vec<(&str, &str)> = data
            .class_courses
            .iter()
            .map(|a| (a.class_name.as_str(), a.course_name.as_str()))
            .collect();
        assert_eq!(pairs, vec![("M21", "Long"), ("W21", "Long"), ("M14", "Short")]);
    }

    #[test]
    fn the_top_level_control_descriptions_are_not_mistaken_for_a_course() {
        // `RaceCourseData/Control/Id` and `Course/CourseControl/Control` both carry a
        // code; only the second is part of a course.
        let data = parse_courses(PURPLE_PEN).unwrap();
        assert!(data.courses.iter().all(|c| !c.controls.contains(&"F1".to_owned())));
        assert_eq!(data.courses.iter().map(|c| c.controls.len()).sum::<usize>(), 5);
    }

    #[test]
    fn an_ocad_export_with_a_prefixed_namespace_reads_the_same() {
        // OCAD prefixes the namespace and orders elements differently; matching on local
        // names is what makes both files one code path.
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<iof:CourseData xmlns:iof="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0"
                creator="OCAD 2020">
  <iof:Event><iof:Name>Autumn Trophy</iof:Name></iof:Event>
  <iof:RaceCourseData>
    <iof:Course>
      <iof:Name>Bahn A</iof:Name>
      <iof:CourseControl type="Start"><iof:Control>101</iof:Control></iof:CourseControl>
      <iof:CourseControl type="Control"><iof:Control>45</iof:Control></iof:CourseControl>
      <iof:CourseControl type="CrossingPoint"><iof:Control>99</iof:Control></iof:CourseControl>
      <iof:CourseControl type="Control"><iof:Control>46</iof:Control></iof:CourseControl>
      <iof:CourseControl type="Finish"><iof:Control>100</iof:Control></iof:CourseControl>
    </iof:Course>
    <iof:ClassCourseAssignment>
      <iof:ClassName>H21</iof:ClassName><iof:CourseName>Bahn A</iof:CourseName>
    </iof:ClassCourseAssignment>
  </iof:RaceCourseData>
</iof:CourseData>"#;

        let data = parse_courses(xml).unwrap();
        assert_eq!(data.event.as_deref(), Some("Autumn Trophy"));
        assert_eq!(data.courses.len(), 1);
        // The crossing point is not punched, so it is not part of the sequence.
        assert_eq!(data.courses[0].controls, vec!["101", "45", "46"]);
        assert_eq!(data.class_courses[0].class_name, "H21");
    }

    #[test]
    fn a_course_with_no_marked_start_says_so() {
        let xml = r#"<CourseData iofVersion="3.0"><RaceCourseData>
  <Course><Name>Plain</Name>
    <CourseControl type="Control"><Control>31</Control></CourseControl>
    <CourseControl type="Control"><Control>32</Control></CourseControl>
  </Course>
</RaceCourseData></CourseData>"#;
        let data = parse_courses(xml).unwrap();
        assert!(!data.courses[0].has_start);
        assert_eq!(data.courses[0].controls, vec!["31", "32"]);
    }

    #[test]
    fn a_course_control_with_no_type_counts_as_a_control() {
        let xml = r#"<CourseData iofVersion="3.0"><RaceCourseData>
  <Course><Name>Loose</Name>
    <CourseControl><Control>31</Control></CourseControl>
  </Course>
</RaceCourseData></CourseData>"#;
        assert_eq!(parse_courses(xml).unwrap().courses[0].controls, vec!["31"]);
    }

    #[test]
    fn an_entry_list_is_not_accepted_as_course_data() {
        // The two are different documents; reading one as the other would produce an
        // event with no courses rather than an error worth acting on.
        let err = parse_courses(ENTRY_LIST).unwrap_err().to_string();
        assert!(err.contains("not IOF course data"), "{err}");
    }

    #[test]
    fn a_truncated_course_file_is_an_error_not_a_short_list() {
        let xml = r#"<CourseData iofVersion="3.0"><RaceCourseData><Course><Name>Cut</Name>"#;
        assert!(parse_courses(xml).is_err());
    }

    #[test]
    fn courses_without_a_name_are_dropped_rather_than_imported_nameless() {
        let xml = r#"<CourseData iofVersion="3.0"><RaceCourseData>
  <Course><CourseControl type="Control"><Control>31</Control></CourseControl></Course>
  <Course><Name>Real</Name><CourseControl type="Control"><Control>32</Control></CourseControl></Course>
</RaceCourseData></CourseData>"#;
        let data = parse_courses(xml).unwrap();
        assert_eq!(data.courses.len(), 1);
        assert_eq!(data.courses[0].name, "Real");
    }
}

