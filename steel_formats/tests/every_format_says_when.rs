//! Every format says which of its config fields is the day the event is run.
//!
//! A directory of races cannot put one under *today* without knowing when it is, and each
//! format spells that key differently — `race_date` for a single race, `start_date` for a
//! series. So the field carries a mark (`ConfigField::is_event_date`) and whoever needs the
//! answer reads the mark.
//!
//! The failure this guards is silent. A format added next year declares a date field, and
//! nobody marks it: its races are then placed by the day the event was *created* instead of
//! the day it is run, which for a race set up three months in advance means it never appears
//! under today at all. Nothing errors, nothing logs, and the only symptom is a race missing
//! from the front page on the one morning it mattered.

use steel_formats::{ConfigFieldKind, all};

/// A schema that records a date must say which one is the event's day — and only one.
#[test]
fn a_schema_with_a_date_names_exactly_one_of_them_as_the_day() {
    for format in all() {
        for schema in format.event_schemas() {
            let dates: Vec<&str> = schema
                .config
                .iter()
                .filter(|field| field.kind == ConfigFieldKind::Date)
                .map(|field| field.key.as_str())
                .collect();
            let marked: Vec<&str> = schema
                .config
                .iter()
                .filter(|field| field.is_event_date)
                .map(|field| field.key.as_str())
                .collect();

            if dates.is_empty() {
                assert!(
                    marked.is_empty(),
                    "{}/{} marks {marked:?} as the event's day, but it is not a date field",
                    format.id(),
                    schema.id,
                );
                continue;
            }

            assert_eq!(
                marked.len(),
                1,
                "{}/{} has date fields {dates:?} and marks {marked:?} as the day it is run — \
                 exactly one of them should be marked with `.is_when()`",
                format.id(),
                schema.id,
            );
        }
    }
}

/// The marked field is one the schema actually has, and it is a date.
#[test]
fn the_day_is_a_date_field_of_that_schema() {
    for format in all() {
        for schema in format.event_schemas() {
            for field in schema.config.iter().filter(|field| field.is_event_date) {
                assert_eq!(
                    field.kind,
                    ConfigFieldKind::Date,
                    "{}/{}'s {} is marked as the day the event runs but is not a date",
                    format.id(),
                    schema.id,
                    field.key,
                );
            }
        }
    }
}

/// Schema ids are unique across every format, because things outside them are keyed by one.
///
/// A print template is stored per event type, and "event type" is the schema an organiser
/// picked. If two formats ever declared a `single_race`, they would silently share one
/// template — a relay's slip printing at an orienteering finish, with no error anywhere and
/// nothing to see but the wrong piece of paper.
#[test]
fn a_schema_id_belongs_to_one_format_only() {
    let mut seen: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for format in all() {
        for schema in format.event_schemas() {
            if let Some(other) = seen.insert(schema.id.as_str(), format.id()) {
                panic!(
                    "both {other} and {} declare the schema `{}` — ids key things outside \
                     the formats and have to name one event type each",
                    format.id(),
                    schema.id,
                );
            }
        }
    }
}
