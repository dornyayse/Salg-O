//! The deployment's register of competitors — people known from a federation's database,
//! kept by the source they came from (`/api/super-admin/registry`, administrators only).
//!
//! **Two files fill a source, and each replaces its own people.** MTFSZ hands out an IOF XML
//! `CompetitorList` and OE's competitor archive CSV (`registry_csv`), and neither is the
//! whole story: the XML knows people by their database number (`HOFPersonId`, `235125`), the
//! archive by their competitor code (`7870417AB`, which e-nevezes also writes as an entry's
//! person id), and each lists people the other does not. Importing one is that file saying
//! who is in it now — whoever it no longer lists is gone unless the other file lists them —
//! and somebody in both is **one person carrying both ids** ([`merge`]).
//!
//! **Our own id for every person.** The federation's ids are kept and shown, but not trusted
//! to be unique or stable. A person keeps our id across imports when one key — the file's own
//! id, the IOF id, or the name and birth year — names exactly one person on each side;
//! anyone else gets a fresh one. `source_id`, what an entry's register id holds, is the HOF id
//! where there is one, else the code.
//!
//! Stored as two documents per source — `meta:{source}` (small, what the list of sources
//! reads) and `people:{source}` (the whole list) — untracked, like the other deployment-wide
//! documents: this is no race's history. The grid reads every person to answer a page
//! (`grid_query`'s rule); a few thousand people is the size it is built for, and the parsed
//! list is kept in memory until the source's import stamp changes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{bail, Context, Result};
use quick_xml::events::{BytesStart, Event as XmlEvent};
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use steel_core::Core;
use uuid::Uuid;

/// Namespace holding the register.
pub const NAMESPACE: &str = "competitor_registry";

/// The sources an import may name. One for now; each needs its own reader.
pub const SOURCES: &[&str] = &["MTFSZ"];

/// What a source is, in English — translated where it is shown, like a format's own words.
pub fn describe(source: &str) -> Option<&'static str> {
    match source {
        "MTFSZ" => Some(
            "The Hungarian orienteering federation's competitor register: entries are searched in \
             it and filled from it, and the IOF exports name clubs as it does.",
        ),
        _ => None,
    }
}

/// What is known about one source's list without reading it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegistryMeta {
    pub source: String,
    pub count: usize,
    /// RFC3339.
    pub imported_at: String,
    /// New on every import: what the in-memory copy is checked against, since two imports
    /// can share a timestamp.
    #[serde(default)]
    pub version: String,
    /// uid of the administrator who imported it.
    pub imported_by: String,
    /// The file's own `createTime`, when it says.
    #[serde(default)]
    pub file_created: Option<String>,
    /// Each kind of file imported into this source, and when — the latest import of each.
    #[serde(default)]
    pub files: std::collections::BTreeMap<String, FileMeta>,
}

/// One kind of file's last import into a source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileMeta {
    pub count: usize,
    pub imported_at: String,
    #[serde(default)]
    pub file_created: Option<String>,
}

/// The two files a source is filled from. Each replaces **its own** people: importing the
/// archive again does not drop somebody only the XML lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    IofXml,
    OeCsv,
}

impl FileKind {
    pub fn key(self) -> &'static str {
        match self {
            FileKind::IofXml => "iof_xml",
            FileKind::OeCsv => "oe_csv",
        }
    }

    /// The id this kind of file is the authority for.
    fn own_id(self, p: &RegistryPerson) -> Option<&str> {
        match self {
            FileKind::IofXml => p.hof_id.as_deref(),
            FileKind::OeCsv => p.mtfsz_id.as_deref(),
        }
    }

    /// What only this kind carries, emptied before its new copy goes on, so a field the new
    /// file no longer has does not linger from the old one.
    fn clear_own(self, p: &mut RegistryPerson) {
        match self {
            FileKind::IofXml => {
                p.hof_id = None;
                p.birth_date = None;
            }
            FileKind::OeCsv => {
                p.mtfsz_id = None;
                p.club_country = None;
                p.club_town = None;
                p.club_region = None;
                p.class_id = None;
                p.class_short = None;
                p.class_name = None;
                p.ranking_place = None;
                p.ranking_points = None;
                p.extra.clear();
            }
        }
    }
}

/// One person in the register.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegistryPerson {
    /// Ours. Survives a re-import when the source id is unambiguous — see the module note.
    pub id: String,
    pub source: String,
    /// The source's id for them that an entry's register id holds: the HOF id where the
    /// register has one, else the MTFSZ code. Both are kept beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// MTFSZ's database number (`HOFPersonId`, `235125`) — the XML list's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hof_id: Option<String>,
    /// MTFSZ's competitor code (`7870417AB`) — the OE archive's `Adatbázis Id`, and what
    /// e-nevezes writes as an entry's `Person/Id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtfsz_id: Option<String>,
    /// Which of the source's files name this person ([`FileKind`]). Empty on a register
    /// imported before there were two, which was always the XML.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iof_id: Option<String>,
    pub family: String,
    pub given: String,
    /// Family name first, as a Hungarian list reads.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nationality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_short: Option<String>,
    /// The club's three or four letters (`SDS`), from OE's archive: what OE puts before the
    /// club's name on the lists it writes ([`club_names`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub si_card: Option<String>,
    /// The year alone, which is all OE's archive gives; filled from `birth_date` for the XML.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth_year: Option<i64>,
    // What only the OE archive carries (`registry_csv`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_town: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub club_region: Option<String>,
    /// OE's default class for the person: its number, short and long name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_short: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranking_place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranking_points: Option<String>,
    /// OE's free fields — `num1`–`num3`, `text2`, `text3` — whose meaning is the exporter's,
    /// kept under OE's names rather than guessed at. Flattened, so each is a grid column.
    #[serde(default, flatten, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: std::collections::BTreeMap<String, String>,
}

fn meta_key(source: &str) -> String {
    format!("meta:{source}")
}

fn people_key(source: &str) -> String {
    format!("people:{source}")
}

/// The source as stored, or a refusal naming the ones there are.
pub fn known_source(source: &str) -> Result<&'static str> {
    SOURCES
        .iter()
        .find(|s| s.eq_ignore_ascii_case(source.trim()))
        .copied()
        .with_context(|| format!("unknown source {source:?}: only {} can be imported", SOURCES.join(", ")))
}

/// Brings `source` up to date with `file` — an IOF XML `CompetitorList`, or OE's competitor
/// archive (`registry_csv`), told apart by their first bytes.
///
/// The file replaces the people **its kind** brought: anybody it no longer lists and no other
/// kind of file does is gone, the rest are updated, newcomers added. Somebody in both files is
/// one person carrying both ids ([`merge`]).
pub async fn import(core: &Core, source: &str, file: &[u8], by: &str) -> Result<RegistryMeta> {
    let source = known_source(source)?;
    let (kind, people, file_created) = if crate::registry_csv::is_archive(file) {
        (FileKind::OeCsv, crate::registry_csv::parse(file)?, None)
    } else {
        let xml = std::str::from_utf8(file).context("neither an OE competitor archive nor UTF-8 XML")?;
        let (people, created) = parse_competitor_list(xml)?;
        (FileKind::IofXml, people, created)
    };
    if people.is_empty() {
        // An empty file replacing a federation's list is a mistake far more often than the
        // federation emptying itself, and the cost of getting it wrong is the whole source.
        bail!("the file lists nobody, so nothing was replaced");
    }
    let before: Vec<RegistryPerson> =
        core.get(NAMESPACE, &people_key(source)).await?.unwrap_or_default();
    let count = people.len();
    let people = merge(before, people, kind, source);

    let previous: Option<RegistryMeta> = core.get(NAMESPACE, &meta_key(source)).await?;
    let imported_at = steel_core::now_ts();
    let mut files = previous.map(|m| m.files).unwrap_or_default();
    files.insert(
        kind.key().to_owned(),
        FileMeta { count, imported_at: imported_at.clone(), file_created: file_created.clone() },
    );
    let meta = RegistryMeta {
        source: source.to_owned(),
        count: people.len(),
        imported_at,
        version: Uuid::new_v4().simple().to_string(),
        imported_by: by.to_owned(),
        file_created,
        files,
    };
    // The list before its meta: a reader that sees the new stamp must find the new list.
    core.set_untracked(NAMESPACE, &people_key(source), &people).await?;
    core.set_untracked(NAMESPACE, &meta_key(source), &meta).await?;
    Ok(meta)
}

/// The register after one file of `kind`: `incoming` merged into what `before` held.
///
/// A newcomer is the same person as somebody held when one key names exactly one of the
/// people **still unpaired** on each side — in order, the id this kind is the authority for,
/// the IOF id, the SI card with the name, the name with the birth year — and no id or sex
/// disagrees ([`compatible`]). Names are compared without accents, case or the titles the
/// archive appends to a given name (`József dr.`, `Herwig ifj.`), and uniqueness is counted
/// among the unpaired, so two namesakes of one year are told apart by a card and the one left
/// over on each side then pairs. Matched, they keep steel's id and every id either file gave;
/// the new file's values win where it has one. Held people this file no longer names stay
/// only if another kind of file still does — and one of those that is plainly somebody this
/// file just brought (a duplicate left by an earlier import) is folded into them.
fn merge(
    before: Vec<RegistryPerson>,
    incoming: Vec<RegistryPerson>,
    kind: FileKind,
    source: &str,
) -> Vec<RegistryPerson> {
    let before: Vec<RegistryPerson> = before.into_iter().map(repair).collect();
    let keys = match_keys(Some(kind));
    let pairs = pair(&before, &incoming, &keys);
    let mut matched: Vec<Option<usize>> = vec![None; incoming.len()];
    let mut taken = vec![false; before.len()];
    for (held, at) in pairs {
        matched[at] = Some(held);
        taken[held] = true;
    }

    let mut out = Vec::with_capacity(before.len().max(incoming.len()));
    for (person, held) in incoming.into_iter().zip(matched) {
        let mut merged = match held {
            Some(at) => {
                let mut base = before[at].clone();
                kind.clear_own(&mut base);
                overlay(base, person)
            }
            None => {
                let mut fresh = person;
                fresh.id = Uuid::new_v4().simple().to_string();
                fresh
            }
        };
        add_file(&mut merged, kind.key());
        finish(&mut merged, source);
        out.push(merged);
    }

    let mut left: Vec<RegistryPerson> = Vec::new();
    for (at, mut person) in before.into_iter().enumerate() {
        if taken[at] {
            continue;
        }
        person.files.retain(|f| f != kind.key());
        if person.files.is_empty() {
            continue;
        }
        kind.clear_own(&mut person);
        left.push(person);
    }
    // Somebody only the other file holds, beside somebody only this one does, who are one
    // person by the same rule: a duplicate an earlier import left. Folded together, the
    // other file's part under this file's.
    let lonely: Vec<usize> = (0..out.len()).filter(|&i| out[i].files.len() == 1).collect();
    let alone: Vec<RegistryPerson> = lonely.iter().map(|&i| out[i].clone()).collect();
    let mut folded = vec![false; left.len()];
    for (l, a) in pair(&left, &alone, &match_keys(None)) {
        let into = lonely[a];
        let mut base = left[l].clone();
        let files: Vec<String> = base.files.iter().chain(&out[into].files).cloned().collect();
        base.id = out[into].id.clone();
        let mut merged = overlay(base, out[into].clone());
        for f in files {
            add_file(&mut merged, &f);
        }
        finish(&mut merged, source);
        out[into] = merged;
        folded[l] = true;
    }
    for (l, mut person) in left.into_iter().enumerate() {
        if !folded[l] {
            finish(&mut person, source);
            out.push(person);
        }
    }
    out
}

/// A person as stored before there were two files, or by the release that first had two —
/// which took every old `source_id` for a HOF id, though the archive had put its code there.
/// The id's shape says which it is: HOF's are digits, the code is not.
fn repair(mut p: RegistryPerson) -> RegistryPerson {
    let is_hof = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    if p.files.is_empty() {
        let id = p.hof_id.clone().or_else(|| p.mtfsz_id.clone()).or_else(|| p.source_id.clone());
        match id {
            Some(id) if !is_hof(&id) => {
                p.mtfsz_id = Some(id);
                p.hof_id = None;
                p.files.push(FileKind::OeCsv.key().to_owned());
            }
            id => {
                p.hof_id = id;
                p.files.push(FileKind::IofXml.key().to_owned());
            }
        }
    } else if let Some(id) = p.hof_id.clone().filter(|id| !is_hof(id)) {
        p.hof_id = None;
        if p.mtfsz_id.is_none() {
            p.mtfsz_id = Some(id);
        }
        p.files = vec![FileKind::OeCsv.key().to_owned()];
    }
    p
}

fn add_file(p: &mut RegistryPerson, file: &str) {
    if !p.files.iter().any(|f| f == file) {
        p.files.push(file.to_owned());
        p.files.sort();
    }
}

type MatchKey = Box<dyn Fn(&RegistryPerson) -> Option<String>>;

/// The keys two records are one person by, strongest first. `kind`'s own id leads when a
/// file of that kind is being read.
fn match_keys(kind: Option<FileKind>) -> Vec<MatchKey> {
    let mut keys: Vec<MatchKey> = Vec::new();
    if let Some(kind) = kind {
        keys.push(Box::new(move |p: &RegistryPerson| kind.own_id(p).map(str::to_owned)));
    }
    keys.push(Box::new(|p: &RegistryPerson| p.iof_id.clone()));
    keys.push(Box::new(|p: &RegistryPerson| {
        p.si_card.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(|c| format!("{c}|{}", match_name(p)))
    }));
    keys.push(Box::new(|p: &RegistryPerson| p.birth_year.map(|y| format!("{}|{y}", match_name(p)))));
    keys
}

/// The words a name is compared by: accents and case aside, without a title.
fn match_name(p: &RegistryPerson) -> String {
    const TITLES: &[&str] = &["dr", "ifj", "id", "ozv", "prof", "jr", "sr", "phd", "ifjabb", "idosebb"];
    crate::event::slugify(&p.name)
        .split('-')
        .filter(|w| !w.is_empty() && !TITLES.contains(w))
        .collect::<Vec<_>>()
        .join("-")
}

/// Pairs of `(left, right)` that are one person: key by key, among those not yet paired, a
/// value held by exactly one on each side.
fn pair(left: &[RegistryPerson], right: &[RegistryPerson], keys: &[MatchKey]) -> Vec<(usize, usize)> {
    let mut l_done = vec![false; left.len()];
    let mut r_done = vec![false; right.len()];
    let mut pairs = Vec::new();
    for key in keys {
        // Until a pass pairs nobody: a pair made can leave a namesake alone on each side.
        loop {
            let unique = |list: &[RegistryPerson], done: &[bool]| {
                let mut seen: HashMap<String, Option<usize>> = HashMap::new();
                for (at, person) in list.iter().enumerate() {
                    if done[at] {
                        continue;
                    }
                    if let Some(k) = key(person).filter(|k| !k.is_empty()) {
                        seen.entry(k).and_modify(|slot| *slot = None).or_insert(Some(at));
                    }
                }
                seen
            };
            let ls = unique(left, &l_done);
            let rs = unique(right, &r_done);
            let mut made = 0;
            for (k, r) in &rs {
                let (Some(r), Some(Some(l))) = (r, ls.get(k)) else { continue };
                if compatible(&left[*l], &right[*r]) {
                    l_done[*l] = true;
                    r_done[*r] = true;
                    pairs.push((*l, *r));
                    made += 1;
                }
            }
            if made == 0 {
                break;
            }
        }
    }
    pairs
}

/// Two records that disagree on an id both carry, or on sex, are two people whatever the
/// key that brought them together says.
fn compatible(a: &RegistryPerson, b: &RegistryPerson) -> bool {
    let clash = |x: &Option<String>, y: &Option<String>| matches!((x, y), (Some(x), Some(y)) if x != y);
    !(clash(&a.hof_id, &b.hof_id)
        || clash(&a.mtfsz_id, &b.mtfsz_id)
        || clash(&a.iof_id, &b.iof_id)
        || clash(&a.sex, &b.sex))
}

/// `held` with every field `incoming` has a value for replaced by it, steel's id kept.
fn overlay(held: RegistryPerson, incoming: RegistryPerson) -> RegistryPerson {
    let id = held.id.clone();
    let files = held.files.clone();
    let mut base = serde_json::to_value(&held).expect("a register person serialises");
    let top = serde_json::to_value(&incoming).expect("a register person serialises");
    if let (Some(base), Some(top)) = (base.as_object_mut(), top.as_object()) {
        for (k, v) in top {
            let empty = v.is_null() || v.as_str() == Some("") || v.as_array().is_some_and(Vec::is_empty);
            if !empty {
                base.insert(k.clone(), v.clone());
            }
        }
    }
    let mut out: RegistryPerson = serde_json::from_value(base).expect("a register person deserialises");
    out.id = id;
    out.files = files;
    out
}

fn finish(person: &mut RegistryPerson, source: &str) {
    person.source = source.to_owned();
    person.source_id = person.hof_id.clone().or_else(|| person.mtfsz_id.clone());
}

/// Empties `source`: its people and its meta, so it reads as never imported. Returns how many
/// people it held.
pub async fn reset(core: &Core, source: &str) -> Result<usize> {
    let source = known_source(source)?;
    let held: Vec<Value> = core.get(NAMESPACE, &people_key(source)).await?.unwrap_or_default();
    // The meta first: a reader that no longer sees the source never reads its list.
    core.delete_untracked(NAMESPACE, &meta_key(source)).await?;
    core.delete_untracked(NAMESPACE, &people_key(source)).await?;
    Ok(held.len())
}

/// Every source imported so far.
pub async fn sources(core: &Core) -> Result<Vec<RegistryMeta>> {
    let mut list: Vec<RegistryMeta> = core
        .get_by_prefix::<RegistryMeta>(NAMESPACE, "meta:", "$")
        .await?
        .into_iter()
        .map(|(_, meta)| meta)
        .collect();
    list.sort_by(|a, b| a.source.cmp(&b.source));
    Ok(list)
}

/// Each club the register knows a code for, by its id, named as OE writes a club on its lists:
/// the code and the short name, `SDS Salgótarjáni Dornyay SE`. What the IOF exports name a club
/// by (`steel_formats::FunctionSpec::register_clubs`). Empty on a machine with no register.
pub async fn club_names(core: &Core) -> Result<HashMap<String, String>> {
    club_names_in(core, None).await
}

/// [`club_names`], from the people of `sources` only.
pub async fn club_names_in(core: &Core, sources: Option<&[String]>) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for row in rows(core).await?.iter().filter(|row| from_sources(row, sources)) {
        let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        if let (Some(id), Some(code), Some(name)) =
            (text("club_id"), text("club_code"), text("club_short").or_else(|| text("club")))
        {
            out.entry(id.to_owned()).or_insert_with(|| format!("{code} {name}"));
        }
    }
    Ok(out)
}

/// Every person of every source, as grid rows. Read once per import, per process.
pub async fn rows(core: &Core) -> Result<Arc<Vec<Value>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (String, Arc<Vec<Value>>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut all = Vec::new();
    for meta in sources(core).await? {
        let held = cache
            .lock()
            .expect("registry cache")
            .get(&meta.source)
            .filter(|(stamp, _)| *stamp == meta.version)
            .map(|(_, rows)| rows.clone());
        let rows = match held {
            Some(rows) => rows,
            None => {
                let people: Vec<Value> =
                    core.get(NAMESPACE, &people_key(&meta.source)).await?.unwrap_or_default();
                let rows = Arc::new(people);
                cache
                    .lock()
                    .expect("registry cache")
                    .insert(meta.source.clone(), (meta.version.clone(), rows.clone()));
                rows
            }
        };
        all.extend(rows.iter().cloned());
    }
    Ok(Arc::new(all))
}

/// The grid's columns.
pub fn columns() -> Vec<steel_formats::ColumnSpec> {
    serde_json::from_value(serde_json::json!([
        { "field": "name", "label": "Name", "kind": "text",
          "sortable": true, "searchable": true, "sticky": true, "priority": 0 },
        { "field": "club", "label": "Club", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "searchable": true, "priority": 1 },
        { "field": "birth_year", "label": "Birth year", "kind": "number",
          "sortable": true, "filterable": true, "priority": 2 },
        { "field": "birth_date", "label": "Date of birth", "kind": "date",
          "sortable": true, "searchable": true, "default_hidden": true, "priority": 2 },
        { "field": "si_card", "label": "SI card", "kind": "text",
          "sortable": true, "searchable": true, "priority": 1 },
        { "field": "mtfsz_id", "label": "MTFSZ ID", "kind": "text",
          "sortable": true, "searchable": true, "priority": 3 },
        { "field": "hof_id", "label": "HOF ID", "kind": "text",
          "sortable": true, "searchable": true, "priority": 3 },
        { "field": "source_id", "label": "Source ID", "kind": "text",
          "sortable": true, "searchable": true, "default_hidden": true, "priority": 4 },
        { "field": "id", "label": "Steel ID", "kind": "text",
          "searchable": true, "priority": 4 },
        { "field": "sex", "label": "Sex", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "default_hidden": true, "priority": 4 },
        { "field": "nationality", "label": "Nationality", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "default_hidden": true, "priority": 4 },
        { "field": "iof_id", "label": "IOF ID", "kind": "text",
          "sortable": true, "searchable": true, "default_hidden": true, "priority": 4 },
        { "field": "club_short", "label": "Club (short)", "kind": "text",
          "sortable": true, "default_hidden": true, "priority": 4 },
        { "field": "club_code", "label": "Club code", "kind": "text",
          "sortable": true, "searchable": true, "default_hidden": true, "priority": 4 },
        { "field": "club_id", "label": "Club ID", "kind": "text",
          "sortable": true, "searchable": true, "default_hidden": true, "priority": 4 },
        { "field": "club_country", "label": "Club country", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "default_hidden": true, "priority": 5 },
        { "field": "club_town", "label": "Club town", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "default_hidden": true, "priority": 5 },
        { "field": "club_region", "label": "Club region", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "default_hidden": true, "priority": 5 },
        { "field": "class_short", "label": "Class", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "default_hidden": true, "priority": 5 },
        { "field": "class_name", "label": "Class (long)", "kind": "text",
          "sortable": true, "default_hidden": true, "priority": 5 },
        { "field": "class_id", "label": "Class ID", "kind": "text",
          "sortable": true, "default_hidden": true, "priority": 5 },
        { "field": "ranking_place", "label": "Ranking place", "kind": "text",
          "sortable": true, "default_hidden": true, "priority": 5 },
        { "field": "ranking_points", "label": "Ranking points", "kind": "text",
          "sortable": true, "default_hidden": true, "priority": 5 },
        { "field": "num1", "label": "Num1", "kind": "text",
          "sortable": true, "filterable": true, "default_hidden": true, "priority": 6 },
        { "field": "num2", "label": "Num2", "kind": "text",
          "sortable": true, "filterable": true, "default_hidden": true, "priority": 6 },
        { "field": "num3", "label": "Num3", "kind": "text",
          "sortable": true, "filterable": true, "default_hidden": true, "priority": 6 },
        { "field": "text2", "label": "Text2", "kind": "text",
          "sortable": true, "filterable": true, "default_hidden": true, "priority": 6 },
        { "field": "text3", "label": "Text3", "kind": "text",
          "sortable": true, "filterable": true, "default_hidden": true, "priority": 6 },
        { "field": "source", "label": "Source", "kind": "text",
          "sortable": true, "filterable": true, "groupable": true, "priority": 3 }
    ]))
    .expect("the registry columns are a literal and always parse")
}

// ---- looking somebody up -------------------------------------------------------

/// One person found, as an entry form takes them: names apart, a year rather than a date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegistryHit {
    pub id: String,
    pub source: String,
    pub source_id: Option<String>,
    #[serde(default)]
    pub hof_id: Option<String>,
    #[serde(default)]
    pub mtfsz_id: Option<String>,
    /// The IOF's number for them, which a world ranking event's results are sent in by.
    #[serde(default)]
    pub iof_id: Option<String>,
    pub family: String,
    pub given: String,
    pub name: String,
    /// The club's short name where the register has one, as an IOF import writes it.
    pub club: Option<String>,
    pub birth_year: Option<i64>,
    pub sex: Option<String>,
    pub si_card: Option<String>,
    /// Both of the club's names, for matching an entry that carries either.
    #[serde(skip)]
    pub club_names: Vec<String>,
}

/// Most a search answers.
pub const SEARCH_LIMIT: usize = 20;

/// People with a word of their name, club, card, year or source id starting with each word of
/// `query`, accents and case aside — best first: a name starting with the query, then a family
/// name starting with its first word, then any word of the name, then the rest, each by name.
pub async fn search(core: &Core, query: &str, limit: usize) -> Result<Vec<RegistryHit>> {
    search_in(core, None, query, limit).await
}

/// Whether a register row is from one of `sources`; `None` is every source.
fn from_sources(row: &Value, sources: Option<&[String]>) -> bool {
    sources.is_none_or(|wanted| {
        row.get("source").and_then(Value::as_str).is_some_and(|s| wanted.iter().any(|w| w == s))
    })
}

/// [`search`], over the people of `sources` only (`None`: all of them) — an event's choice of
/// registers.
pub async fn search_in(
    core: &Core,
    sources: Option<&[String]>,
    query: &str,
    limit: usize,
) -> Result<Vec<RegistryHit>> {
    let words: Vec<String> =
        crate::event::slugify(query).split('-').filter(|w| !w.is_empty()).map(str::to_owned).collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let wanted = crate::event::slugify(query);
    let mut found: Vec<(u8, String, RegistryHit)> = Vec::new();
    for row in rows(core).await?.iter().filter(|row| from_sources(row, sources)) {
        let hit = hit_of(row);
        let folded_name = crate::event::slugify(&hit.name);
        let haystack = format!(
            "{folded_name}-{}-{}-{}-{}-{}-{}",
            crate::event::slugify(hit.club.as_deref().unwrap_or_default()),
            hit.si_card.as_deref().unwrap_or_default(),
            hit.birth_year.map(|y| y.to_string()).unwrap_or_default(),
            hit.source_id.as_deref().unwrap_or_default(),
            hit.hof_id.as_deref().map(crate::event::slugify).unwrap_or_default(),
            hit.mtfsz_id.as_deref().map(crate::event::slugify).unwrap_or_default(),
        );
        // Each word typed starts a word of theirs: "kiss an" is Kiss Anna, not Kiss Orsolya
        // of Silvanus.
        if !words.iter().all(|w| haystack.split('-').any(|part| part.starts_with(w.as_str()))) {
            continue;
        }
        let rank = if folded_name.starts_with(&wanted) {
            0
        } else if folded_name.split('-').next().is_some_and(|family| family.starts_with(&words[0])) {
            1
        } else if folded_name.split('-').any(|part| part.starts_with(&words[0])) {
            2
        } else {
            3
        };
        found.push((rank, folded_name, hit));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    Ok(found.into_iter().take(limit).map(|(_, _, hit)| hit).collect())
}

/// One entry to find in the register: its name as written, and its club when it has one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchQuery {
    /// The caller's own handle for it — an entry id — handed back with the answer.
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub club: Option<String>,
    /// Tells apart people of one name before the club does: the year is what an entry list
    /// and the register both carry, and a club changes more often than a birthday.
    #[serde(default)]
    pub birth_year: Option<i64>,
    /// The entry system's id for the person, when it gave one. e-nevezes writes MTFSZ's code
    /// (`7870417AB`) there, so an entry carrying it is found by it before any name is read.
    #[serde(default)]
    pub person_id: Option<String>,
    /// The register id the entry already holds. Still in the register, it is the answer; gone —
    /// the source was reset or re-imported under other ids — the name decides, and the caller
    /// can re-link the entry to whoever that finds.
    #[serde(default)]
    pub register_id: Option<String>,
}

/// Most entries one match request may carry.
pub const MATCH_LIMIT: usize = 5000;

/// The register's one person for each entry, where there is exactly one: the same name,
/// accents and case aside, and among several of that name the same birth year, then the
/// same club, where the entry says. Two people it could be is no answer, because a wrong card on an
/// entry is worse than a missing one.
pub async fn match_people(core: &Core, queries: &[MatchQuery]) -> Result<HashMap<String, RegistryHit>> {
    match_people_in(core, None, queries).await
}

/// [`match_people`], over the people of `sources` only.
pub async fn match_people_in(
    core: &Core,
    sources: Option<&[String]>,
    queries: &[MatchQuery],
) -> Result<HashMap<String, RegistryHit>> {
    let fold = crate::event::slugify;
    let mut by_name: HashMap<String, Vec<RegistryHit>> = HashMap::new();
    let mut by_id: HashMap<String, Vec<RegistryHit>> = HashMap::new();
    let wanted: std::collections::HashSet<String> = queries.iter().map(|q| fold(&q.name)).collect();
    let ids: std::collections::HashSet<&str> = queries
        .iter()
        .flat_map(|q| [q.register_id.as_deref(), q.person_id.as_deref()])
        .flatten()
        .map(str::trim)
        .collect();
    for hit in search_all(core, sources).await? {
        for id in [hit.mtfsz_id.as_deref(), hit.hof_id.as_deref()].into_iter().flatten() {
            if ids.contains(id) {
                by_id.entry(id.to_owned()).or_default().push(hit.clone());
            }
        }
        let name = fold(&hit.name);
        if wanted.contains(&name) {
            by_name.entry(name).or_default().push(hit);
        }
    }
    let mut out = HashMap::new();
    for query in queries {
        let by_own = [query.register_id.as_deref(), query.person_id.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|id| match by_id.get(id.trim()).map(Vec::as_slice) {
                Some([one]) => Some(one.clone()),
                _ => None,
            });
        if let Some(one) = by_own {
            out.insert(query.key.clone(), one);
            continue;
        }
        let Some(candidates) = by_name.get(&fold(&query.name)) else { continue };
        let mut narrowed: Vec<&RegistryHit> = candidates.iter().collect();
        if let Some(year) = query.birth_year
            && narrowed.len() > 1
        {
            narrowed.retain(|h| h.birth_year == Some(year));
        }
        let club = query.club.as_deref().map(fold).filter(|c| !c.is_empty());
        if let Some(club) = &club
            && narrowed.len() > 1
        {
            narrowed.retain(|h| h.club_names.iter().any(|c| fold(c) == *club));
        }
        if let [one] = narrowed.as_slice() {
            out.insert(query.key.clone(), (*one).clone());
        }
    }
    Ok(out)
}

/// Every person in the register, as a hit.
async fn search_all(core: &Core, sources: Option<&[String]>) -> Result<Vec<RegistryHit>> {
    Ok(rows(core).await?.iter().filter(|row| from_sources(row, sources)).map(hit_of).collect())
}

fn hit_of(row: &Value) -> RegistryHit {
    let text = |field: &str| row.get(field).and_then(Value::as_str).map(str::to_owned);
    RegistryHit {
        id: text("id").unwrap_or_default(),
        source: text("source").unwrap_or_default(),
        source_id: text("source_id"),
        hof_id: text("hof_id"),
        mtfsz_id: text("mtfsz_id"),
        iof_id: text("iof_id").filter(|id| !id.trim().is_empty() && id.trim() != "0"),
        family: text("family").unwrap_or_default(),
        given: text("given").unwrap_or_default(),
        name: text("name").unwrap_or_default(),
        club: text("club_short").filter(|c| !c.trim().is_empty()).or_else(|| text("club")),
        club_names: ["club", "club_short"].into_iter().filter_map(text).collect(),
        birth_year: row
            .get("birth_year")
            .and_then(Value::as_i64)
            .or_else(|| text("birth_date").and_then(|d| d.get(..4).and_then(|y| y.parse().ok()))),
        sex: text("sex"),
        si_card: text("si_card"),
    }
}

// ---- reading an IOF CompetitorList --------------------------------------------

/// The people in an IOF 3.0 `CompetitorList`, and the file's `createTime`.
///
/// Fails on malformed XML, on any other root, and on a file that ends inside an element —
/// a truncated upload must not replace a federation's list with half of it.
pub fn parse_competitor_list(xml: &str) -> Result<(Vec<RegistryPerson>, Option<String>)> {
    let mut reader = Reader::from_str(xml);
    // Not trimmed per event: "Anna &amp; Bea" arrives as three events, and trimming each would
    // lose the spaces around the ampersand. The whole value is trimmed when its element ends.
    reader.config_mut().expand_empty_elements = true;

    let mut people = Vec::new();
    let mut created = None;
    let mut path: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut buf = Vec::new();
    let mut person: Option<RegistryPerson> = None;
    // The `type` of the `Id` being read, and whether the `ControlCard` is an SI one.
    let mut id_type: Option<String> = None;
    let mut si_card = false;

    loop {
        match reader.read_event_into(&mut buf).context("malformed XML")? {
            XmlEvent::Eof => break,
            XmlEvent::Start(e) => {
                let name = local(e.name().as_ref());
                if path.is_empty() {
                    if name != "CompetitorList" {
                        bail!("not an IOF competitor list: <{name}>");
                    }
                    created = attribute(&e, "createTime");
                }
                match name.as_str() {
                    "Competitor" => person = Some(RegistryPerson::default()),
                    "Person" => {
                        if let Some(p) = person.as_mut() {
                            p.sex = attribute(&e, "sex");
                        }
                    }
                    "Nationality" if path.last().map(String::as_str) == Some("Person") => {
                        if let Some(p) = person.as_mut() {
                            p.nationality = attribute(&e, "code");
                        }
                    }
                    "Id" => id_type = attribute(&e, "type"),
                    "ControlCard" => {
                        si_card = attribute(&e, "punchingSystem")
                            .is_none_or(|s| s.eq_ignore_ascii_case("SI"));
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
                _ if let Some(ch) = named_entity(&r.as_ref()) => {
                    text.push(ch)
                }
                _ => {
                    text.push('&');
                    text.push_str(&r.as_ref());
                    text.push(';');
                }
            },
            XmlEvent::End(e) => {
                let name = local(e.name().as_ref());
                let value = text.trim().to_owned();
                text.clear();
                if let (Some(p), false) = (person.as_mut(), value.is_empty()) {
                    let parent = path.iter().rev().nth(1).map(String::as_str);
                    let some = || Some(value.clone());
                    match (parent, name.as_str()) {
                        (Some("Person"), "Id") => match id_type.as_deref() {
                            Some("IOF") => p.iof_id = some(),
                            _ if p.source_id.is_none() => {
                                p.source_id = some();
                                p.hof_id = some();
                            }
                            _ => {}
                        },
                        (Some("Name"), "Family") => p.family = value.clone(),
                        (Some("Name"), "Given") => p.given = value.clone(),
                        (Some("Person"), "BirthDate") => {
                            p.birth_year = value.get(..4).and_then(|y| y.parse().ok());
                            p.birth_date = some();
                        }
                        (Some("Organisation"), "Name") => p.club = some(),
                        (Some("Organisation"), "ShortName") => p.club_short = some(),
                        (Some("Organisation"), "Id") => p.club_id = some(),
                        (Some("Competitor"), "ControlCard") if si_card && p.si_card.is_none() => {
                            p.si_card = some()
                        }
                        _ => {}
                    }
                }
                if name == "Competitor" {
                    if let Some(mut p) = person.take() {
                        p.name = [p.family.as_str(), p.given.as_str()]
                            .iter()
                            .filter(|s| !s.is_empty())
                            .copied()
                            .collect::<Vec<_>>()
                            .join(" ");
                        if !p.name.is_empty() {
                            people.push(p);
                        }
                    }
                }
                path.pop();
            }
            _ => {}
        }
        buf.clear();
    }
    if let Some(unclosed) = path.last() {
        bail!("the file ends inside <{unclosed}>");
    }
    Ok((people, created))
}

/// The five entities XML predefines.
fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => return None,
    })
}

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_owned()
}

fn attribute(e: &BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        (local(a.key.as_ref()) == key).then(|| a.value.into_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CompetitorList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0" createTime="2026-11-15T20:45:44+01:00">
  <Competitor>
    <Person sex="M"><Id type="HOFPersonId">100001</Id><Id type="IOF">6770</Id>
      <Name><Family>Ababi</Family><Given>Balázs</Given></Name>
      <BirthDate>1987-04-17</BirthDate><Nationality code="HUN">Hungary</Nationality></Person>
    <Organisation type="Club"><Id type="HOFOrganisationId">10257</Id><Name>Silvanus Sportegyesület</Name>
      <ShortName>Silvanus SE</ShortName><Address type="visitor"><Country code="HUN">Hungary</Country></Address></Organisation>
    <ControlCard punchingSystem="SI">8002666</ControlCard>
  </Competitor>
  <Competitor>
    <Person sex="F"><Id type="HOFPersonId">100002</Id><Name><Family>Kovács</Family><Given>Anna &amp; Bea</Given></Name></Person>
  </Competitor>
</CompetitorList>"#;

    #[test]
    fn an_mtfsz_list_reads_into_people() {
        let (people, created) = parse_competitor_list(SAMPLE).unwrap();
        assert_eq!(created.as_deref(), Some("2026-11-15T20:45:44+01:00"));
        assert_eq!(people.len(), 2);
        let a = &people[0];
        assert_eq!(a.name, "Ababi Balázs");
        assert_eq!(a.source_id.as_deref(), Some("100001"));
        assert_eq!(a.iof_id.as_deref(), Some("6770"));
        assert_eq!(a.birth_date.as_deref(), Some("1987-04-17"));
        assert_eq!(a.club.as_deref(), Some("Silvanus Sportegyesület"));
        assert_eq!(a.club_id.as_deref(), Some("10257"));
        assert_eq!(a.si_card.as_deref(), Some("8002666"));
        assert_eq!(a.sex.as_deref(), Some("M"));
        assert_eq!(a.nationality.as_deref(), Some("HUN"));
        assert_eq!(people[1].name, "Kovács Anna & Bea");
        assert_eq!(people[1].si_card, None);
        assert_eq!(people[1].club, None);
    }

    #[test]
    fn a_truncated_or_foreign_file_is_refused() {
        assert!(parse_competitor_list(&SAMPLE[..SAMPLE.len() - 40]).is_err());
        assert!(parse_competitor_list("<EntryList/>").is_err());
    }

    fn person(name: &str, year: i64) -> RegistryPerson {
        RegistryPerson { name: name.into(), birth_year: Some(year), ..Default::default() }
    }

    /// The archive writes `József dr.` where the XML writes `József`; two namesakes of one
    /// year are told apart by their cards and the last left on each side pair; and a register
    /// the first two-file release spoiled — the archive's codes read as HOF ids, the XML's
    /// people beside them — comes back to one person each on the next import.
    #[test]
    fn titles_namesakes_and_a_spoiled_register_all_come_out_as_one_person_each() {
        let x = |name: &str, hof: &str, card: Option<&str>| RegistryPerson {
            hof_id: Some(hof.into()),
            si_card: card.map(str::to_owned),
            sex: Some("M".into()),
            ..person(name, 1980)
        };
        let c = |name: &str, code: &str, card: Option<&str>| RegistryPerson {
            mtfsz_id: Some(code.into()),
            source_id: Some(code.into()),
            si_card: card.map(str::to_owned),
            sex: Some("M".into()),
            ..person(name, 1980)
        };
        let xml = vec![x("Adorján József", "1", None), x("Kiss Gábor", "2", Some("84")), x("Kiss Gábor", "3", None)];
        let csv = vec![c("Adorján József dr.", "A1", None), c("Kiss Gábor", "K2", None), c("Kiss Gábor", "K1", Some("84"))];
        let after = merge(merge(vec![], xml.clone(), FileKind::IofXml, "M"), csv.clone(), FileKind::OeCsv, "M");
        assert_eq!(after.len(), 3, "{after:#?}");
        let by_hof = |h: &str| after.iter().find(|p| p.hof_id.as_deref() == Some(h)).unwrap();
        assert_eq!(by_hof("1").mtfsz_id.as_deref(), Some("A1"));
        assert_eq!(by_hof("2").mtfsz_id.as_deref(), Some("K1"), "the card tells the namesakes apart");
        assert_eq!(by_hof("3").mtfsz_id.as_deref(), Some("K2"), "and the one left on each side pairs");

        let spoiled: Vec<RegistryPerson> = csv
            .iter()
            .map(|p| RegistryPerson { hof_id: p.mtfsz_id.clone(), mtfsz_id: None, files: vec!["iof_xml".into()], ..p.clone() })
            .chain(xml.iter().map(|p| RegistryPerson { files: vec!["iof_xml".into()], ..p.clone() }))
            .collect();
        for (kind, file) in [(FileKind::OeCsv, csv), (FileKind::IofXml, xml)] {
            let healed = merge(spoiled.clone(), file, kind, "M");
            assert_eq!(healed.len(), 3, "{kind:?}: {healed:#?}");
            assert!(healed.iter().all(|p| p.files.len() == 2 && p.hof_id.is_some() && p.mtfsz_id.is_some()));
        }
    }

    #[test]
    fn our_id_survives_a_reimport_only_when_the_source_id_is_unambiguous() {
        let xml = |id: &str, hof: &str| RegistryPerson {
            id: id.into(),
            hof_id: Some(hof.into()),
            files: vec!["iof_xml".into()],
            ..Default::default()
        };
        let before = vec![xml("a", "1"), xml("b", "2"), xml("c", "3"), xml("d", "3")];
        let after = vec![xml("", "1"), xml("", "2"), xml("", "2"), xml("", "3")];
        let after = merge(before, after, FileKind::IofXml, "MTFSZ");
        assert_eq!(after.len(), 4, "nobody the XML dropped is kept");
        assert_eq!(after[0].id, "a", "unique on both sides keeps its id");
        assert_ne!(after[1].id, "b", "now ambiguous in the new list");
        assert_ne!(after[1].id, after[2].id);
        assert_ne!(after[3].id, "c", "ambiguous in the old list");
        assert!(after.iter().all(|p| p.source == "MTFSZ"));
    }

    /// The XML and the archive are two halves of one register: one person carries the HOF id
    /// from one and the MTFSZ code from the other, and each file replaces only its own people.
    #[test]
    fn the_two_files_merge_into_one_person_with_both_ids() {
        let from_xml = |name: &str, year: i64, hof: &str| RegistryPerson {
            hof_id: Some(hof.into()),
            source_id: Some(hof.into()),
            birth_date: Some(format!("{year}-01-01")),
            ..person(name, year)
        };
        let from_csv = |name: &str, year: i64, code: &str| RegistryPerson {
            mtfsz_id: Some(code.into()),
            club_town: Some("Salgótarján".into()),
            ..person(name, year)
        };
        // A register from before there were two files: no `files`, the HOF id as `source_id`.
        let legacy = RegistryPerson {
            id: "steel-1".into(),
            source_id: Some("235125".into()),
            ..person("Ababi Balázs", 1987)
        };
        let xml_only = RegistryPerson { id: "steel-2".into(), ..from_xml("Kiss Anna", 1990, "100") };
        let held = vec![legacy, xml_only];

        let csv = vec![from_csv("Ababi Balazs", 1987, "7870417AB"), from_csv("Új Ember", 2001, "1111111AA")];
        let after = merge(held, csv, FileKind::OeCsv, "MTFSZ");
        assert_eq!(after.len(), 3, "Kiss Anna is still in the XML");
        let a = after.iter().find(|p| p.id == "steel-1").expect("matched by name and year, accents aside");
        assert_eq!(a.hof_id.as_deref(), Some("235125"));
        assert_eq!(a.mtfsz_id.as_deref(), Some("7870417AB"));
        assert_eq!(a.source_id.as_deref(), Some("235125"), "the HOF id stays what entries hold");
        assert_eq!(a.files, vec!["iof_xml", "oe_csv"]);
        let anna = after.iter().find(|p| p.id == "steel-2").unwrap();
        assert_eq!(anna.files, vec!["iof_xml"]);
        let new = after.iter().find(|p| p.name == "Új Ember").unwrap();
        assert_eq!(new.source_id.as_deref(), Some("1111111AA"));

        // The archive again, without Ababi: he stays, being in the XML, but loses what only
        // the archive said; the newcomer it no longer lists is gone.
        let after = merge(after, vec![from_csv("Kiss Anna", 1990, "2222222BB")], FileKind::OeCsv, "MTFSZ");
        assert_eq!(after.len(), 2);
        let a = after.iter().find(|p| p.id == "steel-1").unwrap();
        assert_eq!((a.mtfsz_id.as_deref(), a.club_town.as_deref()), (None, None));
        assert_eq!(a.files, vec!["iof_xml"]);
        let anna = after.iter().find(|p| p.id == "steel-2").unwrap();
        assert_eq!(anna.mtfsz_id.as_deref(), Some("2222222BB"));
        assert_eq!(anna.hof_id.as_deref(), Some("100"));

        // Two people of one name and year are nobody's match: neither gains the other's id.
        let twins = vec![from_xml("Nagy Pál", 1980, "7"), from_xml("Nagy Pál", 1980, "8")];
        let after = merge(twins, vec![from_csv("Nagy Pál", 1980, "3333333CC")], FileKind::OeCsv, "MTFSZ");
        assert_eq!(after.len(), 3);
        assert!(after.iter().all(|p| p.hof_id.is_none() || p.mtfsz_id.is_none()));
    }

    /// An event's choice of registers narrows every lookup: none chosen finds nobody.
    #[tokio::test]
    async fn only_the_chosen_registers_are_searched() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        import(&core, "MTFSZ", SAMPLE.as_bytes(), "admin").await.unwrap();
        let mtfsz = ["MTFSZ".to_owned()];
        assert_eq!(search_in(&core, Some(&mtfsz), "ababi", 5).await.unwrap().len(), 1);
        assert!(search_in(&core, Some(&[]), "ababi", 5).await.unwrap().is_empty());
        assert!(club_names_in(&core, Some(&[])).await.unwrap().is_empty());
        let asked = [MatchQuery {
            key: "a".into(),
            name: "Ababi Balázs".into(),
            birth_year: None,
            club: None,
            person_id: None,
            register_id: None,
        }];
        assert_eq!(match_people_in(&core, Some(&mtfsz), &asked).await.unwrap().len(), 1);
        assert!(match_people_in(&core, Some(&[]), &asked).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_search_ignores_accents_and_case_and_names_the_year() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        import(&core, "MTFSZ", SAMPLE.as_bytes(), "admin").await.unwrap();

        let hits = search(&core, "ababi bal", SEARCH_LIMIT).await.unwrap();
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!((hit.family.as_str(), hit.given.as_str()), ("Ababi", "Balázs"));
        assert_eq!(hit.birth_year, Some(1987));
        assert_eq!(hit.si_card.as_deref(), Some("8002666"));
        assert_eq!(search(&core, "KOVACS", 5).await.unwrap()[0].name, "Kovács Anna & Bea");
        assert_eq!(search(&core, "silvanus", 5).await.unwrap().len(), 1, "by club");
        assert_eq!(search(&core, "8002666", 5).await.unwrap().len(), 1, "by card");
        assert!(search(&core, "ababi kovacs", 5).await.unwrap().is_empty(), "every word must match");
        assert!(search(&core, "ababi lvanus", 5).await.unwrap().is_empty(), "the start of a word, not its middle");
        assert!(search(&core, " - ", 5).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_match_is_one_person_or_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let twins = SAMPLE.replace(
            "</CompetitorList>",
            r#"<Competitor><Person><Id type="HOFPersonId">9</Id><Name><Family>Ababi</Family><Given>Balázs</Given></Name></Person>
               <Organisation><Name>Other SE</Name></Organisation></Competitor></CompetitorList>"#,
        );
        import(&core, "MTFSZ", twins.as_bytes(), "admin").await.unwrap();
        let q = |key: &str, name: &str, club: Option<&str>| MatchQuery {
            key: key.into(),
            name: name.into(),
            club: club.map(str::to_owned),
            birth_year: None,
            person_id: None,
            register_id: None,
        };
        let found = match_people(
            &core,
            &[
                q("a", "ababi balazs", None),
                q("b", "Ababi Balázs", Some("silvanus sportegyesület")),
                q("f", "Ababi Balázs", Some("Silvanus SE")),
                q("c", "Kovács Anna & Bea", None),
                q("d", "Nobody Here", None),
                MatchQuery { birth_year: Some(1987), ..q("e", "Ababi Balázs", None) },
                // The HOF id finds one of the two, whatever the name says.
                MatchQuery { person_id: Some("9".into()), ..q("g", "A. Balázs", None) },
            ],
        )
        .await
        .unwrap();
        assert!(!found.contains_key("a"), "two of that name and no club to tell them apart");
        assert_eq!(found["b"].si_card.as_deref(), Some("8002666"), "the club tells them apart");
        assert_eq!(found["b"].club.as_deref(), Some("Silvanus SE"), "named by its short name");
        assert_eq!(found["c"].family, "Kovács");
        assert!(!found.contains_key("d"));
        assert_eq!(found["e"].si_card.as_deref(), Some("8002666"), "so does the year");
        assert_eq!(found["f"].si_card.as_deref(), Some("8002666"), "the short name tells them apart too");
        assert_eq!(found["g"].hof_id.as_deref(), Some("9"));
    }

    #[tokio::test]
    async fn an_import_replaces_its_own_source_and_keeps_ids() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let first = import(&core, "mtfsz", SAMPLE.as_bytes(), "admin").await.unwrap();
        assert_eq!(first.source, "MTFSZ");
        assert_eq!(first.count, 2);
        let ids: Vec<String> = rows(&core).await.unwrap().iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect();

        let smaller = SAMPLE.replace(
            r#"<Competitor>
    <Person sex="F">"#,
            r#"<Ignored>
    <Person sex="F">"#,
        )
        .replace("</Competitor>\n</CompetitorList>", "</Ignored>\n</CompetitorList>");
        let second = import(&core, "MTFSZ", smaller.as_bytes(), "admin").await.unwrap();
        assert_eq!(second.count, 1);
        let rows = rows(&core).await.unwrap();
        assert_eq!(rows.len(), 1, "replaced, not merged");
        assert_eq!(rows[0]["id"].as_str().unwrap(), ids[0]);
        assert!(import(&core, "SPORTIDENT", SAMPLE.as_bytes(), "admin").await.is_err());

        assert_eq!(reset(&core, "MTFSZ").await.unwrap(), 1);
        assert!(sources(&core).await.unwrap().is_empty(), "reads as never imported");
        assert!(super::rows(&core).await.unwrap().is_empty());
        let again = import(&core, "MTFSZ", SAMPLE.as_bytes(), "admin").await.unwrap();
        assert_eq!(again.count, 2);
        assert!(again.files.len() == 1, "the old imports' record went with it");
    }

    /// OE's archive goes in beside the XML: the person in both is one person with both ids,
    /// the one only the XML lists stays, and what only the archive carries arrives as columns.
    #[tokio::test]
    async fn the_oe_archive_joins_the_xml_and_brings_its_own_fields() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        import(&core, "MTFSZ", SAMPLE.as_bytes(), "admin").await.unwrap();
        let meta = import(&core, "MTFSZ", &crate::registry_csv::tests::sample(), "admin").await.unwrap();
        assert_eq!(meta.count, 3, "Ababi in both, Kovács Anna & Bea in the XML, Kovács Ildikó in the CSV");
        assert_eq!(meta.files["iof_xml"].count, 2);
        assert_eq!(meta.files["oe_csv"].count, 2);
        let rows = rows(&core).await.unwrap();
        let a = rows.iter().find(|r| r["mtfsz_id"] == "7870417AB").expect("the archive's people");
        assert_eq!(a["hof_id"], "100001", "and the XML's id beside it");
        assert_eq!(a["club_town"], "Labašov");
        assert_eq!(a["num1"], "61");
        assert_eq!(a["birth_year"], 1987);
        assert_eq!(hit_of(a).birth_year, Some(1987));
        let columns: Vec<String> = columns().into_iter().map(|c| c.field).collect();
        for field in ["hof_id", "mtfsz_id", "club_town", "club_code", "num1", "text2", "birth_year"] {
            assert!(columns.iter().any(|c| c == field), "{field} is a column");
        }
        // The club as OE writes it on its lists: the archive's code before its name.
        let clubs = club_names(&core).await.unwrap();
        assert_eq!(clubs.get("10257").map(String::as_str), Some("SIL Silvanus SE"));
    }
}
