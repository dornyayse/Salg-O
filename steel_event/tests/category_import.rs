//! Reading classes and courses out of a course file.
//!
//! A *host* facility rather than something a format implements: reading a Purple Pen or OCAD
//! export is the same job whether the event is a single race, a relay or a qualification, and
//! four formats each carrying their own XML reader would be four subtly different readers. A
//! format asks for it and says which of *its* fields the result lands in, so these run the
//! importer through the multiday format's own declaration — the pairing, not just the
//! importer, is what is covered.

use serde_json::{Value, json};
use steel_formats::{CategoryFieldMap, Format, HostFeature, multiday::MULTIDAY};

/// A Purple Pen export: two courses, three classes assigned across them.
const COURSE_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<CourseData xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0"
            creator="Purple Pen 3.5.1">
  <Event><Name>Spring Cup</Name></Event>
  <RaceCourseData>
    <Control type="Start"><Id>S1</Id></Control>
    <Control type="Control"><Id>31</Id></Control>
    <Course>
      <Name>Long</Name><Length>5300</Length><Climb>140</Climb>
      <CourseControl type="Start"><Control>33</Control></CourseControl>
      <CourseControl type="Control"><Control>31</Control></CourseControl>
      <CourseControl type="Control"><Control>32</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course>
      <Name>Short</Name><Length>2900</Length>
      <CourseControl type="Start"><Control>33</Control></CourseControl>
      <CourseControl type="Control"><Control>32</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <ClassCourseAssignment><ClassName>M21</ClassName><CourseName>Long</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>W21</ClassName><CourseName>Long</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>M14</ClassName><CourseName>Short</CourseName></ClassCourseAssignment>
  </RaceCourseData>
</CourseData>"#;

/// The field map the multiday format actually declares.
fn declared_fields() -> CategoryFieldMap {
    match MULTIDAY.host_feature("category_import").expect("the format asks for the importer") {
        HostFeature::CategoryImport(spec) => spec.fields.clone(),
    }
}

fn import_courses(xml: &str, existing: &[Value]) -> steel_event::category_import::ImportPlan {
    let data = steel_formats::iof::parse_courses(xml).expect("course file parses");
    steel_event::category_import::plan(&data, existing, &declared_fields())
}

#[test]
fn the_format_asks_for_the_importer_and_points_it_at_its_own_classes() {
    let feature = MULTIDAY.host_feature("category_import").expect("importer requested");
    assert_eq!(feature.collection(), "categories");
    // The collection it writes into must be one the format declares, or the host has no
    // policy to check the import against.
    assert!(MULTIDAY.collection(feature.collection()).is_some());
}

#[test]
fn a_course_file_becomes_one_category_per_class() {
    let plan = import_courses(COURSE_XML, &[]);
    let names: Vec<&str> = plan.categories.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["M21", "W21", "M14"]);

    let m21 = &plan.categories[0];
    assert_eq!(m21.course, "Long");
    // The start leads the list and the finish is dropped: a SPORTident finish arrives
    // as a marker, not a control code.
    assert_eq!(m21.controls, vec!["33", "31", "32"]);
    assert_eq!(m21.length_metres, Some(5300.0));
    assert_eq!(m21.climb_metres, Some(140.0));
    assert_eq!(plan.creator.as_deref(), Some("Purple Pen 3.5.1"));
    assert_eq!(plan.event.as_deref(), Some("Spring Cup"));
    assert_eq!(plan.created(), 3);
    assert_eq!(plan.updated(), 0);
}

#[test]
fn a_class_that_already_exists_is_planned_as_an_update() {
    let existing = vec![json!({ "id": "cat-m21", "name": "M21", "vacant_places": 2 })];
    let plan = import_courses(COURSE_XML, &existing);
    assert_eq!(plan.categories[0].existing_id.as_deref(), Some("cat-m21"));
    assert_eq!(plan.updated(), 1);

    // Applying it merges: what the importer knows nothing about is not a casualty of
    // re-importing a course file.
    let docs = steel_event::category_import::apply(&plan, &existing, &declared_fields());
    let (id, doc) = &docs[0];
    assert_eq!(id.as_deref(), Some("cat-m21"));
    assert_eq!(doc["vacant_places"], json!(2));
    // Without the start: a multiday course has none (`CategoryFieldMap::start_leads_the_controls`).
    assert_eq!(doc["controls"], json!(["31", "32"]));
    assert_eq!(doc["course"], json!("Long"));
}

#[test]
fn a_course_nobody_is_assigned_to_is_offered_under_its_own_name() {
    let xml = COURSE_XML.replace(
        "<ClassCourseAssignment><ClassName>M14</ClassName><CourseName>Short</CourseName></ClassCourseAssignment>",
        "",
    );
    let plan = import_courses(&xml, &[]);
    let names: Vec<&str> = plan.categories.iter().map(|c| c.name.as_str()).collect();
    // Small events routinely name the course the way they name the class that runs it.
    assert_eq!(names, vec!["M21", "W21", "Short"]);
}

#[test]
fn an_assigned_course_is_not_offered_a_second_time_under_its_own_name() {
    let plan = import_courses(COURSE_XML, &[]);
    assert!(!plan.categories.iter().any(|c| c.name == "Long"));
}

#[test]
fn a_course_with_no_marked_start_is_flagged_rather_than_silently_reinterpreted() {
    let xml = COURSE_XML.replace(r#"type="Start""#, r#"type="Control""#);
    let plan = import_courses(&xml, &[]);
    let m21 = &plan.categories[0];
    assert!(!m21.has_start);
    // Nothing is dropped — which code is the start is the organiser's call, so the UI
    // says so and lets them decide.
    assert_eq!(m21.controls, vec!["33", "31", "32"]);
}

#[test]
fn a_stale_plan_cannot_overwrite_an_unrelated_category() {
    let mut plan = import_courses(COURSE_XML, &[]);
    // What a browser might send back after sitting on the page: an id that is now
    // someone else's class.
    plan.categories[0].existing_id = Some("cat-w21".into());

    let existing = vec![
        json!({ "id": "cat-w21", "name": "W21" }),
        json!({ "id": "cat-m21", "name": "M21" }),
    ];
    steel_event::category_import::rematch(&mut plan, &existing, &declared_fields());
    assert_eq!(plan.categories[0].existing_id.as_deref(), Some("cat-m21"));
}

#[test]
fn importing_something_that_is_not_a_course_file_fails_loudly() {
    let err = steel_formats::iof::parse_courses("<html><body>not xml</body></html>")
        .expect_err("a page of HTML is not a course file");
    assert!(!err.to_string().is_empty());
}

#[test]
fn a_class_put_onto_another_by_hand_keeps_its_own_name() {
    let existing = vec![json!({ "id": "cat-men", "name": "Men" })];
    let mut plan = import_courses(COURSE_XML, &existing);
    assert_eq!(plan.existing.len(), 1);
    assert_eq!(plan.categories[0].existing_id, None, "M21 is not Men by name");
    plan.categories[0].mapped_to = Some("cat-men".into());
    steel_event::category_import::rematch(&mut plan, &existing, &declared_fields());
    assert_eq!(plan.categories[0].existing_id.as_deref(), Some("cat-men"));
    let docs = steel_event::category_import::apply(&plan, &existing, &declared_fields());
    assert_eq!(docs[0].0.as_deref(), Some("cat-men"));
    assert_eq!(docs[0].1["name"], json!("Men"));
    assert_eq!(docs[0].1["file_names"], json!(["M21"]), "and remembers the file's name");

    // The next file's M21 goes onto Men without being asked.
    let remembered = vec![docs[0].1.clone()];
    let again = import_courses(COURSE_XML, &remembered);
    assert_eq!(again.categories[0].existing_id.as_deref(), Some("cat-men"));

    // A chosen class that has gone since is forgotten, and the row matched by name again.
    plan.categories[0].mapped_to = Some("cat-gone".into());
    steel_event::category_import::rematch(&mut plan, &existing, &declared_fields());
    assert_eq!(plan.categories[0].existing_id, None);
    assert_eq!(plan.categories[0].mapped_to, None);
}
