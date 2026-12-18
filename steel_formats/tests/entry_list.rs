//! Entries on their way in: an IOF entry list read over the entries there are, and what an entry
//! and a class may say of a birth year and a fee.

use serde_json::{Value, json};
use steel_formats::{Collections, EventRef, Format, Request, multiday::MULTIDAY};

/// Calls one of the format's functions the way `plugin_http::invoke` does.
fn call(function: &str, input: Value, data: Value, readouts: Vec<Value>, config: Value) -> Value {
    let event = EventRef {
        id: "e".into(),
        name: "Micro".into(),
        slug: "micro".into(),
        schema: Some("individual".into()),
    };
    let collections: Collections = data
        .as_object()
        .expect("data is an object of collections")
        .iter()
        .map(|(name, docs)| {
            (name.clone(), docs.as_array().cloned().unwrap_or_default())
        })
        .collect();
    let config = config.as_object().cloned().unwrap_or_default();
    let request = Request {
        event: &event,
        config: &config,
        input: &input,
        data: &collections,
        readouts: &readouts,
    };
    MULTIDAY
        .compute(function, &request)
        .unwrap_or_else(|e| panic!("{function} failed: {e}"))
}

// ---- importing an entry list -------------------------------------------------------

/// A cut-down copy of what `e-nevezes.hu` exports, with the shapes that matter: an entry with
/// a person id, one without, and an entry whose club is missing.
const ENTRY_LIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<EntryList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0">
 <Event><Name>Hungária Kupa - Mikrosprint</Name></Event>
 <PersonEntry>
  <Person sex="M"><Id>1090925BL</Id><Name><Family>Biró</Family><Given>Lőrinc</Given></Name></Person>
  <Organisation><Name>MOM Hegyvidék</Name></Organisation>
  <ControlCard>8090925</ControlCard>
  <Class><Id>20844</Id><Name>Férfi</Name><ShortName>F</ShortName></Class>
 </PersonEntry>
 <PersonEntry>
  <Person sex="M"><Name><Family>Oláh</Family><Given>Farkas</Given></Name></Person>
  <ControlCard>1394571</ControlCard>
  <Class><Id>20844</Id><Name>Férfi</Name><ShortName>F</ShortName></Class>
 </PersonEntry>
 <PersonEntry>
  <Person sex="F"><Name><Family>Bardon</Family><Given>Lili</Given></Name></Person>
  <ControlCard>8120020</ControlCard>
  <Class><Id>20851</Id><Name>Női gyerek</Name><ShortName>NGy</ShortName></Class>
 </PersonEntry>
</EntryList>"#;

fn import_into(categories: Value, competitors: Value) -> Value {
    call(
        "import_entries",
        json!({ "xml": ENTRY_LIST }),
        json!({ "categories": categories, "competitors": competitors }),
        vec![],
        json!({}),
    )
}

fn import(existing: Value) -> Value {
    import_into(existing, json!([]))
}

/// The classes the file names, by name alone: an entry list says who is running, never what.
#[test]
fn importing_creates_each_class_the_file_names() {
    let out = import(json!([]));
    let categories = out["categories"].as_array().unwrap();
    assert_eq!(categories.len(), 2, "two classes in the file");

    let names: Vec<&str> = categories.iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"Férfi") && names.contains(&"Női gyerek"), "{names:?}");
}

/// A class the event already has is left alone — with the courses somebody has already set on
/// it, which is the whole reason it is not proposed again.
#[test]
fn importing_does_not_propose_a_class_the_event_already_has() {
    let out = import(json!([{ "id": "c1", "name": "Férfi", "controls_qualification": ["31"] }]));
    let categories = out["categories"].as_array().unwrap();
    assert_eq!(categories.len(), 1);
    assert_eq!(categories[0]["name"], "Női gyerek");
}

#[test]
fn importing_brings_every_entry_with_its_club_card_and_class() {
    let out = import(json!([]));
    let people = out["create"].as_array().unwrap();
    assert_eq!(people.len(), 3);
    assert_eq!(out["update"].as_array().unwrap().len(), 0);
    assert_eq!(out["unchanged"], 0);

    let first = &people[0];
    assert_eq!(first["last_name"], "Biró");
    assert_eq!(first["first_name"], "Lőrinc");
    assert_eq!(first["club"], "MOM Hegyvidék");
    assert_eq!(first["si_card"], "8090925");
    assert_eq!(first["category_name"], "Férfi");
    assert_eq!(first["person_id"], "1090925BL", "kept, so a later file can match on it");

    // An entry with no club is still an entry.
    assert_eq!(people[1]["last_name"], "Oláh");
    assert_eq!(people[1]["club"], "");
}

/// The two halves and **no** composed `name`: this format writes the displayed name itself,
/// family first, which is the order a Hungarian start list is read out in.
#[test]
fn an_imported_entry_is_named_family_first_by_the_format() {
    let out = import(json!([]));
    let first = &out["create"].as_array().unwrap()[0];
    assert!(first.get("name").is_none(), "{first}");

    let mut doc = first.clone();
    MULTIDAY.validate("competitors", &mut doc).ok();
    assert_eq!(doc["name"], "Biró Lőrinc", "family first, as the entry list reads it");
}

/// The classes as the event would hold them after a first import, for the re-import tests.
fn classes() -> Value {
    json!([
        { "id": "c-f", "name": "Férfi" },
        { "id": "c-ngy", "name": "Női gyerek" },
    ])
}

/// One entry as the event would hold it after a first import.
fn entered(id: &str, person_id: &str, last: &str, first: &str, club: &str, card: &str, class: &str)
    -> Value
{
    json!({ "sex": if first == "Lili" { "F" } else { "M" },
        "id": id, "person_id": person_id, "last_name": last, "first_name": first,
        "club": club, "si_card": card, "category_id": class,
    })
}

fn all_three() -> Value {
    json!([
        entered("p1", "1090925BL", "Biró", "Lőrinc", "MOM Hegyvidék", "8090925", "c-f"),
        entered("p2", "", "Oláh", "Farkas", "", "1394571", "c-f"),
        entered("p3", "", "Bardon", "Lili", "", "8120020", "c-ngy"),
    ])
}

/// **The same file twice changes nothing.** An entry list is exported again whenever somebody
/// enters late or corrects a chip, so the same file lands on the same event several times
/// before a race. Importing it twice used to mean the field twice.
#[test]
fn importing_the_same_file_again_adds_and_changes_nothing() {
    let out = import_into(classes(), all_three());
    assert_eq!(out["create"].as_array().unwrap().len(), 0, "nobody entered twice");
    assert_eq!(out["update"].as_array().unwrap().len(), 0, "and nothing rewritten");
    assert_eq!(out["unchanged"], 3);
    assert_eq!(out["categories"].as_array().unwrap().len(), 0, "and no class made again");
}

/// A corrected chip number in a later export reaches the entry it belongs to — matched on the
/// name, because this entry has no person id and the card is the thing that changed.
#[test]
fn a_changed_card_updates_the_entry_rather_than_adding_one() {
    let mut people = all_three();
    people[1]["si_card"] = json!("9999999");
    let out = import_into(classes(), people);

    assert_eq!(out["create"].as_array().unwrap().len(), 0, "not a new person");
    let updates = out["update"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["id"], "p2");
    assert_eq!(updates[0]["changes"]["si_card"], "1394571", "back to what the file says");
    assert_eq!(out["unchanged"], 2);
}

/// A corrected spelling reaches the right entry too — matched on the **card** this time,
/// since the name is what changed.
#[test]
fn a_changed_name_updates_the_entry_rather_than_adding_one() {
    let mut people = all_three();
    people[2]["last_name"] = json!("Bardonn");
    let out = import_into(classes(), people);

    assert_eq!(out["create"].as_array().unwrap().len(), 0);
    let updates = out["update"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["id"], "p3");
    assert_eq!(updates[0]["changes"]["last_name"], "Bardon");
}

/// Somebody who changed **both** their card and their name is still recognised, as long as
/// the file gave them a person id — which is the whole reason it is kept.
#[test]
fn a_person_id_survives_a_changed_card_and_a_changed_name() {
    let mut people = all_three();
    people[0]["si_card"] = json!("1111111");
    people[0]["last_name"] = json!("Biro");
    let out = import_into(classes(), people);

    assert_eq!(out["create"].as_array().unwrap().len(), 0, "matched on the person id");
    let updates = out["update"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["id"], "p1");
    assert_eq!(updates[0]["changes"]["si_card"], "8090925");
    assert_eq!(updates[0]["changes"]["last_name"], "Biró");
}

/// Somebody who changed class moves, rather than being entered twice.
#[test]
fn a_changed_class_moves_the_entry() {
    let mut people = all_three();
    people[2]["category_id"] = json!("c-f");
    let out = import_into(classes(), people);

    let updates = out["update"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["id"], "p3");
    assert_eq!(updates[0]["category_name"], "Női gyerek", "the class the file puts them in");
}

/// A late entry in a re-exported file arrives, and everybody already there is left alone.
#[test]
fn a_late_entry_is_added_and_the_rest_untouched() {
    let people = json!([
        entered("p1", "1090925BL", "Biró", "Lőrinc", "MOM Hegyvidék", "8090925", "c-f"),
        entered("p3", "", "Bardon", "Lili", "", "8120020", "c-ngy"),
    ]);
    let out = import_into(classes(), people);

    let created = out["create"].as_array().unwrap();
    assert_eq!(created.len(), 1, "only the one who was not there");
    assert_eq!(created[0]["last_name"], "Oláh");
    assert_eq!(out["update"].as_array().unwrap().len(), 0);
    assert_eq!(out["unchanged"], 2);
}

/// **A card that has already been read is not the file's to change.**
///
/// Somebody ran, their stick was read, and the read is tied to the entry by that number. A
/// later export still naming their old chip would, applied, cut the entry away from the run
/// it already has — the results lose a competitor and a card turns up unclaimed, both on race
/// day and both hours after the cause.
#[test]
fn a_card_that_has_been_read_is_not_changed_by_a_later_file() {
    let mut people = all_three();
    // The desk corrected this chip; the file still has the old one.
    people[1]["si_card"] = json!("9999999");
    let read = json!([{ "card_number": "9999999", "punches": [] }]);

    let out = call(
        "import_entries",
        json!({ "xml": ENTRY_LIST }),
        json!({ "categories": classes(), "competitors": people }),
        read.as_array().unwrap().clone(),
        json!({}),
    );

    assert_eq!(out["create"].as_array().unwrap().len(), 0, "still the same person");
    assert_eq!(out["update"].as_array().unwrap().len(), 0, "and nothing to change");
    assert_eq!(out["kept_cards"], 1, "the card was held, and says so");
}

/// The same, for a read the desk **assigned** to somebody — a hire stick handed out at the
/// start, which is the ordinary way an entry ends up on a number its club never knew.
#[test]
fn a_card_assigned_at_the_desk_is_not_changed_by_a_later_file() {
    let mut people = all_three();
    people[1]["si_card"] = json!("9999999");
    let read = json!([{ "card_number": "5555555", "competitor_id": "p2", "punches": [] }]);

    let out = call(
        "import_entries",
        json!({ "xml": ENTRY_LIST }),
        json!({ "categories": classes(), "competitors": people }),
        read.as_array().unwrap().clone(),
        json!({}),
    );

    assert_eq!(out["update"].as_array().unwrap().len(), 0);
    assert_eq!(out["kept_cards"], 1);
}

/// Holding the card holds **only** the card. Everything else in the file still applies to
/// somebody who has already run.
#[test]
fn holding_a_card_does_not_hold_the_rest_of_the_entry() {
    let mut people = all_three();
    people[1]["si_card"] = json!("9999999");
    people[1]["club"] = json!("Wrong club");
    let read = json!([{ "card_number": "9999999", "punches": [] }]);

    let out = call(
        "import_entries",
        json!({ "xml": ENTRY_LIST }),
        json!({ "categories": classes(), "competitors": people }),
        read.as_array().unwrap().clone(),
        json!({}),
    );

    let updates = out["update"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    let changes = updates[0]["changes"].as_object().unwrap();
    assert_eq!(changes["club"], "", "the file says this entry has no club");
    assert!(!changes.contains_key("si_card"), "but the card stays where the read is");
    assert_eq!(out["kept_cards"], 1);
}

/// Nobody has run yet, so a corrected chip in the file still reaches the entry. The hold is
/// about protecting a *run*, not about freezing the card for ever.
#[test]
fn a_card_with_no_read_against_it_is_still_updated() {
    let mut people = all_three();
    people[1]["si_card"] = json!("9999999");

    let out = import_into(classes(), people);
    let updates = out["update"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["changes"]["si_card"], "1394571");
    assert_eq!(out["kept_cards"], 0);
}

/// **A status set at the desk is never touched.** The file has no opinion about it, and a
/// runner marked as retired must not come back to life because somebody re-imported.
#[test]
fn a_status_set_here_is_not_in_what_the_import_would_change() {
    let mut people = all_three();
    people[1]["status"] = json!("DNF");
    people[1]["si_card"] = json!("9999999");
    let out = import_into(classes(), people);

    let updates = out["update"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    let changes = updates[0]["changes"].as_object().unwrap();
    assert!(changes.contains_key("si_card"));
    assert!(!changes.contains_key("status"), "the file does not get to un-retire anybody");
}

#[test]
fn the_event_name_comes_back_so_the_screen_can_say_what_it_read() {
    assert_eq!(import(json!([]))["event"], "Hungária Kupa - Mikrosprint");
}

#[test]
fn importing_nothing_is_refused_rather_than_importing_nothing() {
    let event = EventRef {
        id: "e".into(),
        name: "Micro".into(),
        slug: "micro".into(),
        schema: Some("mikrosprint".into()),
    };
    let collections: Collections = Default::default();
    let input = json!({ "xml": "   " });
    let config = serde_json::Map::new();
    let request = Request {
        event: &event,
        config: &config,
        input: &input,
        data: &collections,
        readouts: &[],
    };
    assert!(MULTIDAY.compute("import_entries", &request).is_err());
}

// ---- the birth year on an entry ------------------------------------------------------

/// The whole document as `validate` leaves it, which is the only thing that decides what is
/// stored: the format normalises in place and the host writes what comes back.
fn validated(doc: Value) -> Result<Value, String> {
    let mut doc = doc;
    MULTIDAY.validate("competitors", &mut doc)?;
    Ok(doc)
}

fn entry_born(year: Value) -> Value {
    json!({
        "last_name": "Biró", "first_name": "Lőrinc", "category_id": "c1", "birth_year": year,
    })
}

/// **No year is an ordinary entry.** Every competitor entered before the column existed has
/// none, an entry list that carries no birth date produces none, and somebody entered at the
/// finish while they are standing there is not asked. All three arrive differently — absent,
/// `null`, an empty string from a cleared cell — and all three mean the same thing.
#[test]
fn an_entry_with_no_birth_year_is_accepted_however_the_absence_arrives() {
    for written in [None, Some(Value::Null), Some(json!("")), Some(json!("  "))] {
        let doc = match written.clone() {
            None => json!({ "last_name": "Biró", "first_name": "L", "category_id": "c1" }),
            Some(year) => entry_born(year),
        };
        assert!(validated(doc).is_ok(), "{written:?} is somebody with no year given");
    }
}

/// Typed as text and committed as a number are the same year, and it is **stored** as a
/// number either way — so sorting a class list by age sorts numerically and a re-import
/// compares like with like rather than `"1998"` against `1998`.
#[test]
fn a_birth_year_is_kept_as_a_number_whichever_way_it_was_written() {
    for written in [json!("1998"), json!(1998), json!(" 1998 ")] {
        let doc = validated(entry_born(written.clone())).expect("a year");
        assert_eq!(doc["birth_year"], json!(1998), "{written} is 1998");
    }
}

/// A year that is *there* and is not a year is refused while somebody is still looking at
/// the box — which is the only moment it can be corrected cheaply. `06` is somebody meaning
/// 2006 and `19998` is a finger held down; neither is a birth year and neither should be
/// stored as one.
#[test]
fn something_that_is_not_a_four_digit_year_is_refused() {
    for written in [json!("06"), json!("19998"), json!("1. 1998"), json!("nineteen"), json!(198)] {
        assert!(validated(entry_born(written.clone())).is_err(), "{written} is not a year");
    }
}

/// The ends of the range are competitors somebody could really enter.
#[test]
fn the_oldest_and_youngest_plausible_years_are_accepted() {
    for year in [json!(1900), json!(1930), json!(2026), json!(2100)] {
        assert!(validated(entry_born(year.clone())).is_ok(), "{year}");
    }
}

/// An entry list with birth dates in it, in the two shapes the exports actually carry: the
/// standard's full date, and the year on its own.
const ENTRY_LIST_WITH_YEARS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<EntryList xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0">
 <Event><Name>Hungária Kupa - Mikrosprint</Name></Event>
 <PersonEntry>
  <Person sex="M"><Id>1090925BL</Id><Name><Family>Biró</Family><Given>Lőrinc</Given></Name><BirthDate>1998-04-02</BirthDate></Person>
  <Organisation><Name>MOM Hegyvidék</Name></Organisation>
  <ControlCard>8090925</ControlCard>
  <Class><Id>20844</Id><Name>Férfi</Name><ShortName>F</ShortName></Class>
 </PersonEntry>
 <PersonEntry>
  <Person sex="M"><Name><Family>Oláh</Family><Given>Farkas</Given></Name><BirthDate>2006</BirthDate></Person>
  <ControlCard>1394571</ControlCard>
  <Class><Id>20844</Id><Name>Férfi</Name><ShortName>F</ShortName></Class>
 </PersonEntry>
 <PersonEntry>
  <Person sex="F"><Name><Family>Bardon</Family><Given>Lili</Given></Name></Person>
  <ControlCard>8120020</ControlCard>
  <Class><Id>20851</Id><Name>Női gyerek</Name><ShortName>NGy</ShortName></Class>
 </PersonEntry>
</EntryList>"#;

fn import_years(existing: Value) -> Value {
    call(
        "import_entries",
        json!({ "xml": ENTRY_LIST_WITH_YEARS }),
        json!({ "categories": existing, "competitors": json!([]) }),
        vec![],
        json!({}),
    )
}

/// The year off whatever the file wrote, and **nothing** where it wrote nothing — an entry
/// with no birth date is an ordinary entry here, not one to guess a year for.
#[test]
fn an_imported_entry_carries_the_year_its_birth_date_names() {
    let out = import_years(json!([]));
    let people = out["create"].as_array().unwrap();
    assert_eq!(people[0]["birth_year"], json!(1998), "off a full date");
    assert_eq!(people[1]["birth_year"], json!(2006), "off a year on its own");
    assert_eq!(people[2]["birth_year"], Value::Null, "the file said nothing");

    // And what the file said survives the format's own validation, which is what the host
    // runs on every one of these before it is stored — with the class resolved to an id,
    // which is the one thing the caller does to a planned entry on its way in.
    let mut doc = people[0].clone();
    doc["category_id"] = json!("c1");
    MULTIDAY.validate("competitors", &mut doc).expect("an imported entry is storable");
    assert_eq!(doc["birth_year"], json!(1998));
}

/// A file that does not carry birth dates must not empty a column somebody has been filling
/// in by hand. The same rule as `person_id`, and for the same reason: an export that has
/// stopped carrying a field has no opinion about it rather than an empty one.
#[test]
fn a_file_with_no_birth_date_does_not_clear_a_year_already_entered() {
    let out = import_into(
        classes(),
        json!([{
            "id": "p1",
            "person_id": "1090925BL",
            "last_name": "Biró",
            "first_name": "Lőrinc",
            "club": "MOM Hegyvidék",
            "si_card": "8090925",
            "birth_year": 1998,
            "category_id": "c1",
        }]),
    );
    // `ENTRY_LIST` carries no birth dates at all.
    for change in out["update"].as_array().unwrap() {
        assert!(
            change["changes"].get("birth_year").is_none(),
            "the file has no opinion about the year: {change}"
        );
    }
    assert_eq!(out["create"].as_array().unwrap().len(), 2, "the other two are new");
}

/// A year the file *does* carry, on somebody already entered without one.
#[test]
fn a_year_in_the_file_fills_in_an_entry_that_had_none() {
    let out = call(
        "import_entries",
        json!({ "xml": ENTRY_LIST_WITH_YEARS }),
        json!({
            "categories": classes(),
            "competitors": [{
                "id": "p1",
                "person_id": "1090925BL",
                "last_name": "Biró",
                "first_name": "Lőrinc",
                "club": "MOM Hegyvidék",
                "si_card": "8090925",
                "category_id": "c1",
            }],
        }),
        vec![],
        json!({}),
    );
    let changed = out["update"].as_array().unwrap();
    assert_eq!(changed.len(), 1, "one entry gained a year: {out}");
    assert_eq!(changed[0]["changes"]["birth_year"], json!(1998));
}

/// The invented field carries years, because a class list is where somebody looks to see
/// whether the column works — and it carries the entries with **no** year too, which is the
/// state every screen downstream has to cope with.

// ---- the entry fee ---------------------------------------------------------------------

/// A class as `validate` leaves it, the counterpart of [`validated`] for the other
/// collection: the format normalises in place and the host stores what comes back.
fn validated_class(doc: Value) -> Result<Value, String> {
    let mut doc = doc;
    MULTIDAY.validate("categories", &mut doc)?;
    Ok(doc)
}

fn class_priced(full: Value, discounted: Value) -> Value {
    json!({ "name": "Férfi felnőtt", "fee_full": full, "fee_discounted": discounted })
}

/// **A class with no price is an ordinary class.** Every class an entry list created has
/// none, and a race that charges nothing never sets one. All the ways an absence arrives
/// mean the same thing and none of them is an error.
#[test]
fn a_class_with_no_fee_set_is_accepted_however_the_absence_arrives() {
    for written in [Value::Null, json!(""), json!("  ")] {
        let doc = class_priced(written.clone(), written.clone());
        assert!(validated_class(doc).is_ok(), "{written:?} is a class with no price set");
    }
    assert!(validated_class(json!({ "name": "Férfi felnőtt" })).is_ok());
}

/// Typed at the desk and committed by the number editor are the same price, and it is
/// stored as a number either way — so the fee that lands on an entry is a number the grid
/// can sort and total rather than a string that happens to look like one.
#[test]
fn a_fee_is_kept_as_a_number_whichever_way_it_was_written() {
    for written in [json!("1500"), json!(1500), json!(" 1500 ")] {
        let doc = validated_class(class_priced(written.clone(), json!(2200))).expect("a price");
        assert_eq!(doc["fee_full"], json!(1500), "{written} is 1500");
        assert_eq!(doc["fee_discounted"], json!(2200));
    }
}

/// A price that is *there* and is not a price is refused while somebody is still looking at
/// the box. `1500 Ft` and `1.500` are both somebody meaning fifteen hundred forints, and
/// storing either as written would put a string where every screen expects a number.
#[test]
fn something_that_is_not_a_whole_number_of_forints_is_refused() {
    for written in [json!("1500 Ft"), json!("1.500"), json!("1 500"), json!("-500"), json!("free")]
    {
        assert!(
            validated_class(class_priced(written.clone(), Value::Null)).is_err(),
            "{written} is not a fee"
        );
    }
}

/// The two ticks are stored as booleans whatever shape they arrive in, and an entry that
/// predates the columns has neither — which reads as *not paid, not discounted*, the state
/// the desk starts everybody in.
#[test]
fn the_money_ticks_are_stored_as_booleans_and_default_to_off() {
    let bare = validated(json!({ "last_name": "B", "first_name": "L", "category_id": "c1" }))
        .expect("an entry with no ticks");
    assert!(bare.get("paid").is_none(), "nothing is written where nothing was said");

    for (written, expected) in [
        (json!(true), true),
        (json!("true"), true),
        (json!("yes"), true),
        (json!("1"), true),
        (json!(false), false),
        (json!("no"), false),
        (json!(""), false),
        (Value::Null, false),
    ] {
        let doc = validated(json!({
            "last_name": "B", "first_name": "L", "category_id": "c1",
            "paid": written.clone(), "discounted": written.clone(),
        }))
        .expect("a tick");
        assert_eq!(doc["paid"], json!(expected), "{written} is {expected}");
        assert_eq!(doc["discounted"], json!(expected), "{written} is {expected}");
    }

    assert!(
        validated(json!({
            "last_name": "B", "first_name": "L", "category_id": "c1", "paid": "maybe",
        }))
        .is_err(),
        "a word with no obvious meaning is refused rather than guessed at"
    );
}

/// The fee an entry owes is **declared, not stored**: the column says where to read it from
/// and which tick chooses between the two prices, and the server fills it in as a page is
/// answered. Asserted here because it is the only statement of the rule — the entry itself
/// never holds a number, so nothing downstream can be tested against a stored one.
#[test]
fn the_fee_due_column_reads_the_class_and_the_discount_tick() {
    let collection = MULTIDAY
        .collection("competitors")
        .expect("the entries collection");
    let column = collection
        .columns
        .iter()
        .find(|c| c.field == "fee_due")
        .expect("a fee due column");

    assert!(column.edit.is_none(), "a computed fee is not typed on the entry");
    let lookup = column.lookup.as_ref().expect("it is looked up");
    assert_eq!(lookup.via, "category_id");
    assert_eq!(lookup.collection, "categories");
    assert_eq!(lookup.field, "fee_full");
    assert_eq!(lookup.alternate.as_deref(), Some("fee_discounted"));
    assert_eq!(lookup.when.as_deref(), Some("discounted"));
    // And a paid entry owes nothing, so the column empties rather than repeating a number
    // the tick beside it has already answered.
}
