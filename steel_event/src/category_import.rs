//! Importing categories and their courses from an IOF XML course file.
//!
//! This is a **host** feature, not a plugin one. Purple Pen and OCAD are what course
//! planners actually use, and every format steel can run — a single race, a relay leg,
//! a qualification heat — starts from the same file: classes, each with an ordered list
//! of control codes. Four bundles each carrying their own XML reader would be four
//! places for the same file to be read four slightly different ways, so the host reads
//! it once and a plugin *asks* for the feature from its manifest (see
//! [`HostFeature::CategoryImport`](steel_formats::HostFeature)).
//!
//! What stays with the plugin is the shape of its own documents: which field holds the
//! class name, which holds the controls. That is declared as a
//! [`CategoryFieldMap`] and is the only thing this module knows about the plugin.
//!
//! **Planning is separate from applying.** A course file routinely disagrees with the
//! event — a class renamed, a course with no start marked, classes the file has never
//! heard of — and the organiser is the only one who can judge that. So [`plan`] reads
//! the file and says what *would* happen, the UI shows it, and [`apply`] writes only
//! what was confirmed.

use serde::{Deserialize, Serialize};

use crate::iof::{IofCourse, IofCourseData};
use steel_formats::{CategoryFieldMap, CourseFieldMap};

/// What an import would do, before anything is written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportPlan {
    /// `Event/Name` from the file, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// The program that wrote the file — "Purple Pen 3.5.1", "OCAD 2020".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    pub categories: Vec<PlannedCategory>,
    /// Which field of the class document these courses go into, overriding the manifest's.
    ///
    /// For a format with a course per round — see `apply_category_import`. Absent means the
    /// one the manifest names, which is every other format and every file imported before
    /// this existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls_field: Option<String>,
    /// Whether this format keeps the file's start code at the head of a class's controls.
    ///
    /// Carried so the table somebody confirms can say what will actually be stored. A course
    /// with no start marked is a **warning** for a format that wants one and an ordinary
    /// course for a format that does not, and the browser cannot tell which without being
    /// told — the alternative being a check on the format's name in a component that is
    /// shared by all of them.
    #[serde(default = "crate::category_import::yes")]
    pub start_leads_the_controls: bool,
    /// The stage these courses are for, for a format whose courses are documents of their
    /// own ([`CourseFieldMap`]). Chosen by the caller when it sends the plan back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_id: Option<String>,
    /// The classes the event already has, so the person confirming can put a class of the
    /// file onto one of a different name, and see which of them the file says nothing about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub existing: Vec<ExistingCategory>,
    /// Where the file's controls are, in metres.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<crate::iof::IofControl>,
}

/// A class the event already has, as the import preview needs it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExistingCategory {
    pub id: String,
    pub name: String,
}

/// The default for a flag that has been true since before it was a flag.
pub(crate) fn yes() -> bool {
    true
}

impl ImportPlan {
    /// How many planned categories would create something new.
    pub fn created(&self) -> usize {
        self.categories.iter().filter(|c| c.existing_id.is_none()).count()
    }

    /// How many would update a category the event already has.
    pub fn updated(&self) -> usize {
        self.categories.iter().filter(|c| c.existing_id.is_some()).count()
    }
}

/// One class the file describes, matched against what the event already has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlannedCategory {
    /// Class name, which is also what an existing category was matched on.
    pub name: String,
    /// The id of the category this would update, or `None` to create one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_id: Option<String>,
    /// The existing class somebody chose for this one by hand, by id — "F10D" in the file is
    /// "F10" here. Honoured over the name when the plan comes back, as long as that class is
    /// still there; the class keeps its own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapped_to: Option<String>,
    /// The course this class runs, under the course's own name.
    pub course: String,
    /// That course's id in the file, where it gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_id: Option<String>,
    /// Control codes in order, **the start first**.
    pub controls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_metres: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub climb_metres: Option<f64>,
    /// Whether the file actually marked a start control.
    ///
    /// Surfaced rather than silently handled: the first code is taken to be the start,
    /// so when a file marks none, a real control is being read as one. Only the person
    /// importing can tell whether that is right, so the UI says so and lets them decide.
    pub has_start: bool,
    /// The finish it ends at, by the file's code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<String>,
}

/// Reads a course file and works out what importing it would change.
///
/// `existing` is every document already in the plugin's category collection, and
/// `fields` says which of their fields to read — matching is by name, so an import onto
/// an event that already has its classes updates their courses instead of creating a
/// second set beside them.
///
/// Classes are taken from the file's class-to-course assignments. A course nobody was
/// assigned to is still offered under its own name: small events routinely name a course
/// the way they name the class that runs it and assign nothing at all.
pub fn plan(
    data: &IofCourseData,
    existing: &[serde_json::Value],
    fields: &CategoryFieldMap,
) -> ImportPlan {
    let mut categories: Vec<PlannedCategory> = Vec::new();
    let mut assigned: Vec<&str> = Vec::new();

    for assignment in &data.class_courses {
        let class_name = assignment.class_name.trim();
        let Some(course) = find_course(data, assignment.course_name.trim()) else {
            continue;
        };
        if class_name.is_empty() {
            continue;
        }
        assigned.push(course.name.as_str());
        push_unique(&mut categories, planned(existing, fields, class_name, course));
    }

    for course in &data.courses {
        let name = course.name.trim();
        // A course assigned to two classes appears twice in the list above and is
        // already covered; this pass is only for the ones nobody claimed.
        if name.is_empty() || assigned.contains(&course.name.as_str()) {
            continue;
        }
        push_unique(&mut categories, planned(existing, fields, name, course));
    }

    ImportPlan {
        event: data.event.clone(),
        creator: data.creator.clone(),
        categories,
        // Planning does not choose the field; the caller does, when it sends the plan back.
        controls_field: None,
        start_leads_the_controls: fields.start_leads_the_controls,
        stage_id: None,
        existing: existing_categories(existing, fields),
        controls: data.controls.clone(),
    }
}

/// Re-resolves which existing category each planned class would write to.
///
/// A plan travels to the browser, waits for a person to look at it, and comes back — by
/// which time a class may have been created, renamed or deleted. Trusting the ids the
/// client returns would let a stale plan overwrite an unrelated category (or resurrect a
/// deleted one under a new id), so matching is redone against what is stored *now*. The
/// class names and courses in the plan are the organiser's decision and are kept.
pub fn rematch(
    plan: &mut ImportPlan,
    existing: &[serde_json::Value],
    fields: &CategoryFieldMap,
) {
    for category in &mut plan.categories {
        if let Some(chosen) = &category.mapped_to
            && find_by_id(existing, chosen).is_some()
        {
            category.existing_id = Some(chosen.clone());
            continue;
        }
        // A class chosen by hand that has gone since: matched by name, like any other.
        category.mapped_to = None;
        category.existing_id = find_by_name(existing, fields, category.name.trim())
            .and_then(|doc| doc.get("id"))
            .and_then(|id| id.as_str())
            .map(str::to_owned);
    }
}

/// Turns a confirmed plan into documents to store, keyed by document id.
///
/// Updating **merges** rather than replaces: a category carries fields this importer
/// knows nothing about — vacant places, a fee, a start row — and a course file is not a
/// reason to lose them. Only the mapped fields are touched.
pub fn apply(
    plan: &ImportPlan,
    existing: &[serde_json::Value],
    fields: &CategoryFieldMap,
) -> Vec<(Option<String>, serde_json::Value)> {
    let mut out = Vec::new();
    for category in &plan.categories {
        let base = category
            .existing_id
            .as_ref()
            .and_then(|id| find_by_id(existing, id))
            .cloned();
        let mut doc = match base {
            Some(serde_json::Value::Object(map)) => serde_json::Value::Object(map),
            _ => serde_json::json!({}),
        };

        // A class put onto another by hand keeps the name it has here, and remembers the
        // file's for next time.
        if category.mapped_to.is_none() {
            doc[&fields.name] = serde_json::Value::String(category.name.clone());
        } else if let Some(remembered) = remember_file_name(&doc, &category.name, fields) {
            doc = remembered;
        }
        // The start code comes off for a format whose class list is controls only — see
        // `CategoryFieldMap::start_leads_the_controls`. Only when the file **marked** a
        // start: where it marked none the head of the list is a real control, which is the
        // case the "no start" badge in the import table exists to point at.
        let drop_start = !fields.start_leads_the_controls && category.has_start;
        doc[&fields.controls] = serde_json::Value::Array(
            category
                .controls
                .iter()
                .skip(usize::from(drop_start))
                .map(|c| serde_json::Value::String(c.clone()))
                .collect(),
        );
        if let Some(field) = &fields.course {
            doc[field] = serde_json::Value::String(category.course.clone());
        }
        set_number(&mut doc, fields.length_metres.as_deref(), category.length_metres);
        set_number(&mut doc, fields.climb_metres.as_deref(), category.climb_metres);

        out.push((category.existing_id.clone(), doc));
    }
    out
}

/// Turns a confirmed plan into one stage's course documents, keyed by document id.
///
/// One document per course of the file, naming the classes that run it — `class_ids` maps a
/// planned class's name (lower-cased) to its id, every one of them existing by now. A course
/// is matched on its name in the file, or, for one stored before it had that name, on its
/// number when the file's name is that number. Updating merges, like [`apply`]: maps printed
/// and anything else the file does not speak to are kept, and so is a class already on the
/// course that the file does not place anywhere. The start never goes in: a course here has
/// none.
pub fn apply_courses(
    plan: &ImportPlan,
    stage_id: &str,
    existing: &[serde_json::Value],
    class_ids: &std::collections::HashMap<String, String>,
    fields: &CourseFieldMap,
) -> Vec<(Option<String>, serde_json::Value)> {
    let in_stage: Vec<&serde_json::Value> = existing
        .iter()
        .filter(|doc| doc.get(&fields.stage).and_then(|v| v.as_str()) == Some(stage_id))
        .collect();
    let id_of = |name: &str| class_ids.get(&name.trim().to_lowercase()).cloned();
    let placed: std::collections::HashSet<String> = plan
        .categories
        .iter()
        .filter_map(|c| id_of(&c.name))
        .collect();
    let number_of = |doc: &serde_json::Value| {
        fields
            .number
            .as_ref()
            .and_then(|f| doc.get(f))
            .and_then(|n| {
                n.as_i64()
                    .or_else(|| n.as_str().and_then(|s| s.trim().parse().ok()))
            })
    };
    let mut taken: Vec<i64> = in_stage.iter().filter_map(|d| number_of(d)).collect();

    let mut courses: Vec<&str> = Vec::new();
    for category in &plan.categories {
        if !courses
            .iter()
            .any(|c| c.eq_ignore_ascii_case(category.course.trim()))
        {
            courses.push(category.course.trim());
        }
    }
    let mut out = Vec::new();
    for course in courses {
        let classes: Vec<&PlannedCategory> = plan
            .categories
            .iter()
            .filter(|c| c.course.trim().eq_ignore_ascii_case(course))
            .collect();
        let first = classes[0];
        let as_number: Option<i64> = course.parse().ok().filter(|n| *n >= 1);
        let base = in_stage
            .iter()
            .find(|doc| {
                doc.get(&fields.name)
                    .and_then(|v| v.as_str())
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case(course))
            })
            .or_else(|| {
                in_stage.iter().find(|doc| {
                    as_number.is_some()
                        && number_of(doc) == as_number
                        && doc
                            .get(&fields.name)
                            .and_then(|v| v.as_str())
                            .is_none_or(|v| v.trim().is_empty())
                })
            })
            .map(|doc| (*doc).clone());
        let id = base
            .as_ref()
            .and_then(|d| d.get("id"))
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let mut doc = match base {
            Some(serde_json::Value::Object(map)) => serde_json::Value::Object(map),
            _ => serde_json::json!({}),
        };

        let mut ids: Vec<String> = classes.iter().filter_map(|c| id_of(&c.name)).collect();
        if let Some(kept) = doc.get(&fields.classes).and_then(|v| v.as_array()) {
            for kept in kept.iter().filter_map(|v| v.as_str()) {
                if !placed.contains(kept) && !ids.iter().any(|i| i == kept) {
                    ids.push(kept.to_owned());
                }
            }
        }
        doc[&fields.stage] = serde_json::json!(stage_id);
        doc[&fields.name] = serde_json::json!(course);
        doc[&fields.classes] = serde_json::json!(ids);
        doc[&fields.controls] = serde_json::Value::Array(
            first
                .controls
                .iter()
                .skip(usize::from(first.has_start))
                .map(|c| serde_json::Value::String(c.clone()))
                .collect(),
        );
        set_number(
            &mut doc,
            fields.length_metres.as_deref(),
            first.length_metres,
        );
        set_number(&mut doc, fields.climb_metres.as_deref(), first.climb_metres);
        if let (Some(field), Some(id)) = (&fields.iof_id, &first.course_id) {
            doc[field] = serde_json::json!(id);
        }
        let start = first.has_start.then(|| first.controls.first()).flatten();
        for (field, code) in [(&fields.map_start, start), (&fields.map_finish, first.finish.as_ref())] {
            if let (Some(field), Some(code)) = (field, code) {
                doc[field] = serde_json::json!(code);
            }
        }
        if let (Some(field), None, Some(n)) = (&fields.number, &id, as_number)
            && !taken.contains(&n)
        {
            doc[field] = serde_json::json!(n);
            taken.push(n);
        }
        out.push((id, doc));
    }
    // A new course whose name is not a number goes after every number the file did claim,
    // rather than being handed one by the store before a later course claims it.
    if let Some(field) = &fields.number {
        for (id, doc) in &mut out {
            if id.is_none() && doc.get(field).is_none() {
                let next = taken.iter().max().copied().unwrap_or(0) + 1;
                doc[field] = serde_json::json!(next);
                taken.push(next);
            }
        }
    }
    out
}

/// Writes a measurement, leaving the field alone when the file did not state one.
///
/// Absent is not zero: a course file that omits the climb is saying it does not know,
/// and writing `0` would claim the course is flat.
fn set_number(doc: &mut serde_json::Value, field: Option<&str>, value: Option<f64>) {
    let (Some(field), Some(value)) = (field, value) else {
        return;
    };
    if let Some(number) = serde_json::Number::from_f64(value) {
        doc[field] = serde_json::Value::Number(number);
    }
}

/// The event's classes by name, for the preview to choose among.
fn existing_categories(existing: &[serde_json::Value], fields: &CategoryFieldMap) -> Vec<ExistingCategory> {
    let mut out: Vec<ExistingCategory> = existing
        .iter()
        .filter_map(|doc| {
            Some(ExistingCategory {
                id: doc.get("id")?.as_str()?.to_owned(),
                name: doc.get(&fields.name).and_then(|v| v.as_str()).unwrap_or_default().trim().to_owned(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn planned(
    existing: &[serde_json::Value],
    fields: &CategoryFieldMap,
    name: &str,
    course: &IofCourse,
) -> PlannedCategory {
    PlannedCategory {
        name: name.to_owned(),
        existing_id: find_by_name(existing, fields, name)
            .and_then(|doc| doc.get("id"))
            .and_then(|id| id.as_str())
            .map(str::to_owned),
        mapped_to: None,
        course: course.name.clone(),
        course_id: course.id.clone(),
        controls: course.controls.clone(),
        length_metres: course.length_metres,
        climb_metres: course.climb_metres,
        has_start: course.has_start,
        finish: course.finish.clone(),
    }
}

/// Adds a planned class unless one of the same name is already planned.
///
/// A file can name the same class twice — two assignments, or a course sharing its
/// class's name — and importing it twice would create a duplicate class on the event.
fn push_unique(into: &mut Vec<PlannedCategory>, category: PlannedCategory) {
    if into.iter().any(|c| c.name.eq_ignore_ascii_case(&category.name)) {
        return;
    }
    into.push(category);
}

fn find_course<'a>(data: &'a IofCourseData, name: &str) -> Option<&'a IofCourse> {
    data.courses.iter().find(|c| c.name.trim() == name)
}

/// Case-insensitive, because "W21" and "w21" are the same class to everyone but a
/// string comparison, and matching them apart would silently create a duplicate. A class's
/// own name first; then a name it was given in an earlier file ([`CategoryFieldMap::file_names`]).
fn find_by_name<'a>(
    docs: &'a [serde_json::Value],
    fields: &CategoryFieldMap,
    name: &str,
) -> Option<&'a serde_json::Value> {
    let same = |v: &serde_json::Value| v.as_str().is_some_and(|v| v.trim().eq_ignore_ascii_case(name));
    docs.iter().find(|doc| doc.get(&fields.name).is_some_and(same)).or_else(|| {
        let field = fields.file_names.as_deref()?;
        docs.iter().find(|doc| {
            doc.get(field).and_then(|v| v.as_array()).is_some_and(|names| names.iter().any(same))
        })
    })
}

/// The class document with `alias` added to the names it went by in course files, or `None`
/// when there is nothing to add — no such field, the class's own name, or already there.
pub fn remember_file_name(
    doc: &serde_json::Value,
    alias: &str,
    fields: &CategoryFieldMap,
) -> Option<serde_json::Value> {
    let field = fields.file_names.as_deref()?;
    let alias = alias.trim();
    let same = |v: &serde_json::Value| v.as_str().is_some_and(|v| v.trim().eq_ignore_ascii_case(alias));
    if alias.is_empty() || doc.get(&fields.name).is_some_and(same) {
        return None;
    }
    let mut names = doc.get(field).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if names.iter().any(same) {
        return None;
    }
    names.push(serde_json::json!(alias));
    let mut doc = doc.clone();
    doc[field] = serde_json::Value::Array(names);
    Some(doc)
}

fn find_by_id<'a>(docs: &'a [serde_json::Value], id: &str) -> Option<&'a serde_json::Value> {
    docs.iter()
        .find(|doc| doc.get("id").and_then(|v| v.as_str()) == Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const COURSES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CourseData xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0" creator="Purple Pen 3.5.1">
  <Event><Name>Dornyay Cup</Name></Event>
  <RaceCourseData>
    <Course>
      <Name>Long</Name>
      <Length>7300</Length>
      <Climb>210</Climb>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>31</Control></CourseControl>
      <CourseControl type="Control"><Control>32</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course>
      <Name>Short</Name>
      <Length>3100</Length>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>41</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <ClassCourseAssignment><ClassName>M21</ClassName><CourseName>Long</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>W21</ClassName><CourseName>Long</CourseName></ClassCourseAssignment>
  </RaceCourseData>
</CourseData>"#;

    fn parsed() -> IofCourseData {
        crate::iof::parse_courses(COURSES).unwrap()
    }

    /// A course's id in the file lands on the course, where the format keeps one; OCAD writes
    /// none, and the course is imported all the same.
    #[test]
    fn a_courses_id_in_the_file_is_kept() {
        let xml = COURSES.replace("<Name>Long</Name>", "<Id>7</Id><Name>Long</Name>");
        let data = crate::iof::parse_courses(&xml).unwrap();
        let plan = plan(&data, &[], &CategoryFieldMap::default());
        let fields = CourseFieldMap {
            collection: "courses".into(),
            stage: "stage_id".into(),
            classes: "category_ids".into(),
            controls: "controls".into(),
            name: "course_name".into(),
            number: None,
            length_metres: None,
            climb_metres: None,
            iof_id: Some("iof_id".into()),
            map_start: None,
            map_finish: None,
            positions: None,
        };
        let ids = std::collections::HashMap::from([
            ("m21".to_owned(), "c1".to_owned()),
            ("w21".to_owned(), "c2".to_owned()),
            ("short".to_owned(), "c3".to_owned()),
        ]);
        let docs = apply_courses(&plan, "s1", &[], &ids, &fields);
        assert_eq!(docs[0].1["course_name"], json!("Long"));
        assert_eq!(docs[0].1["iof_id"], json!("7"));
        assert_eq!(docs[1].1["course_name"], json!("Short"));
        assert!(docs[1].1.get("iof_id").is_none(), "{:?}", docs[1].1);
    }

    #[test]
    fn assigned_classes_and_unclaimed_courses_are_both_planned() {
        let plan = plan(&parsed(), &[], &CategoryFieldMap::default());
        let names: Vec<&str> = plan.categories.iter().map(|c| c.name.as_str()).collect();
        // M21 and W21 by assignment; "Short" under its own name because nobody claimed it.
        assert_eq!(names, vec!["M21", "W21", "Short"]);
        assert_eq!(plan.creator.as_deref(), Some("Purple Pen 3.5.1"));
        assert_eq!(plan.event.as_deref(), Some("Dornyay Cup"));
    }

    #[test]
    fn the_start_leads_the_controls_and_the_finish_is_dropped() {
        let plan = plan(&parsed(), &[], &CategoryFieldMap::default());
        let m21 = &plan.categories[0];
        assert_eq!(m21.controls, vec!["S1", "31", "32"]);
        assert!(m21.has_start);
        assert_eq!(m21.length_metres, Some(7300.0));
        assert_eq!(m21.climb_metres, Some(210.0));
    }

    #[test]
    fn a_class_the_event_already_has_is_updated_not_duplicated() {
        let existing = vec![json!({ "id": "cat-1", "name": "m21", "vacant_places": 3 })];
        let plan = plan(&parsed(), &existing, &CategoryFieldMap::default());
        assert_eq!(plan.categories[0].existing_id.as_deref(), Some("cat-1"));
        assert_eq!(plan.created(), 2);
        assert_eq!(plan.updated(), 1);

        let docs = apply(&plan, &existing, &CategoryFieldMap::default());
        let (id, doc) = &docs[0];
        assert_eq!(id.as_deref(), Some("cat-1"));
        // The course arrives, and what the importer knows nothing about survives.
        assert_eq!(doc["controls"], json!(["S1", "31", "32"]));
        assert_eq!(doc["vacant_places"], json!(3));
        assert_eq!(doc["name"], json!("M21"));
    }

    /// A format whose class list is controls only gets the start code taken off on the way
    /// in. Mikrosprint is the one: its start box has no code at all — the clock starts on the
    /// card's own START punch — so a start code stored as a control would be a control every
    /// runner in the class is owed and none of them can punch.
    #[test]
    fn a_format_with_no_start_box_does_not_store_the_files_start_code() {
        let fields = CategoryFieldMap { start_leads_the_controls: false, ..Default::default() };
        let plan = plan(&parsed(), &[], &fields);
        assert!(!plan.start_leads_the_controls, "the plan says so, for the table to read");
        // The plan still carries what the file said, start and all: it describes the file.
        assert_eq!(plan.categories[0].controls, vec!["S1", "31", "32"]);

        let docs = apply(&plan, &[], &fields);
        assert_eq!(docs[0].1["controls"], json!(["31", "32"]));
    }

    /// ...and only when the file **marked** one. A file that marked no start has a real
    /// control at the head, and taking it off would be the same bug with its sign flipped.
    #[test]
    fn a_course_with_no_start_marked_keeps_every_code_it_has() {
        let fields = CategoryFieldMap { start_leads_the_controls: false, ..Default::default() };
        let mut plan = plan(&parsed(), &[], &fields);
        for category in &mut plan.categories {
            category.has_start = false;
        }
        let docs = apply(&plan, &[], &fields);
        assert_eq!(docs[0].1["controls"], json!(["S1", "31", "32"]));
    }

    #[test]
    fn field_names_come_from_the_plugin() {
        let fields = CategoryFieldMap {
            name: "class".into(),
            controls: "codes".into(),
            course: None,
            length_metres: None,
            climb_metres: None,
            start_leads_the_controls: true,
            file_names: None,
        };
        let plan = plan(&parsed(), &[], &fields);
        let docs = apply(&plan, &[], &fields);
        let doc = &docs[0].1;
        assert_eq!(doc["class"], json!("M21"));
        assert_eq!(doc["codes"], json!(["S1", "31", "32"]));
        // Unmapped fields are simply not written.
        assert!(doc.get("course").is_none());
        assert!(doc.get("length_metres").is_none());
    }

    #[test]
    fn a_course_with_no_start_marked_is_reported_rather_than_shortened() {
        let xml = COURSES.replace(r#"type="Start""#, r#"type="Control""#);
        let data = crate::iof::parse_courses(&xml).unwrap();
        let plan = plan(&data, &[], &CategoryFieldMap::default());
        let m21 = &plan.categories[0];
        assert!(!m21.has_start);
        // The codes are all still there; which one is the start is the organiser's call.
        assert_eq!(m21.controls, vec!["S1", "31", "32"]);
    }

    #[test]
    fn a_class_named_twice_is_planned_once() {
        let xml = COURSES.replace(
            "<ClassCourseAssignment><ClassName>W21</ClassName><CourseName>Long</CourseName></ClassCourseAssignment>",
            "<ClassCourseAssignment><ClassName>M21</ClassName><CourseName>Short</CourseName></ClassCourseAssignment>",
        );
        let data = crate::iof::parse_courses(&xml).unwrap();
        let plan = plan(&data, &[], &CategoryFieldMap::default());
        assert_eq!(plan.categories.iter().filter(|c| c.name == "M21").count(), 1);
    }
}
