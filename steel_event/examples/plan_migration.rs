//! What a migration would do to a **real** event, and whether it changes anybody's result.
//!
//! Takes an exported event file and runs the migration that applies to it, offline, against
//! no database — which is possible only because `Migration::plan` is pure. Then it does the
//! thing a plan alone cannot: computes the results **both ways** and diffs them, competitor by
//! competitor.
//!
//! That second half is the check no unit test replaces. A migration is correct when the race
//! comes out the same afterwards, and the only way to know that about a particular race is to
//! score it twice.
//!
//!     cargo run -p steel_event --example plan_migration -- <export.json>

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use steel_event::migrate::{ReadoutRef, Source};
use steel_formats::{Collections, EventRef, Request};

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("give me an exported event file");
    let file: Value = serde_json::from_slice(&std::fs::read(&path)?)?;

    let event = &file["event"];
    let schema = &event["schema"];
    let from_format = schema["plugin_id"].as_str().unwrap_or_default().to_owned();
    let config: Map<String, Value> =
        schema["config"].as_object().cloned().unwrap_or_default();

    let mut documents: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if let Some(collections) = file["plugins"][&from_format].as_object() {
        for (name, docs) in collections {
            documents.insert(name.clone(), docs.as_array().cloned().unwrap_or_default());
        }
    }
    let readouts: Vec<Value> = file["readouts"].as_array().cloned().unwrap_or_default();

    println!("{} — {}", event["name"].as_str().unwrap_or("?"), from_format);
    for (name, docs) in &documents {
        println!("  {name:24} {}", docs.len());
    }
    println!("  {:24} {}", "readouts", readouts.len());
    let unstamped = readouts.iter().filter(|r| r["stage_id"].is_null()).count();
    println!("  {:24} {unstamped} of them carry no round", "");

    // ---- the plan -------------------------------------------------------------------
    let source = Source {
        preset: None,
        event_id: event["id"].as_str().unwrap_or_default().to_owned(),
        event_name: event["name"].as_str().unwrap_or_default().to_owned(),
        schema: Some(steel_event::EventSchemaBinding::new(
            &from_format,
            schema["schema_id"].as_str().unwrap_or_default(),
            Value::Object(config.clone()),
        )),
        documents: documents.clone(),
        readouts: readouts
            .iter()
            .map(|r| ReadoutRef {
                id: r["id"].as_str().unwrap_or_default().to_owned(),
                card_number: r["card_number"].as_str().map(str::to_owned),
                stage_id: r["stage_id"].as_str().map(str::to_owned),
            })
            .collect(),
    };

    let migration = steel_event::migrations::all()
        .iter()
        .copied()
        .find(|m| m.from().0 == from_format)
        .expect("no migration for that format");

    let plan = migration.plan(&source).map_err(anyhow::Error::msg)?;
    println!("\n{}\n", migration.label());
    let mut per_collection: BTreeMap<&str, usize> = BTreeMap::new();
    for write in &plan.writes {
        *per_collection.entry(write.collection.as_str()).or_default() += 1;
    }
    for (collection, count) in &per_collection {
        println!("  writes {count:4} {collection}");
    }
    println!("  refiles {} card read(s)", plan.readouts.len());
    for note in &plan.notes {
        println!("  · {note}");
    }

    // ---- the same race, scored both ways ---------------------------------------------
    let before = score_with(&from_format, &documents, &readouts, &config, "compute_overall", json!({}))?;

    let mut after_docs: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for write in &plan.writes {
        let mut doc = write.doc.clone();
        doc["id"] = json!(write.id);
        after_docs.entry(write.collection.clone()).or_default().push(doc);
    }
    let after_config = plan
        .schema
        .as_ref()
        .and_then(|s| s.config.as_object().cloned())
        .unwrap_or_default();
    let after =
        score_with("multiday", &after_docs, &readouts, &after_config, "compute_overall", json!({}))?;

    // **Each round, not only the overall.** A course converted wrongly would mispunch a whole
    // class, and in the overall that is invisible: a mispunch and a missing round both come
    // out as no time at all. The rounds are where it would show.
    for round in ["qualification", "final"] {
        let was = score_with(
            &from_format,
            &documents,
            &readouts,
            &config,
            "compute_stage",
            json!({ "round": round }),
        )?;
        let now = score_with(
            "multiday",
            &after_docs,
            &readouts,
            &after_config,
            "compute_stage",
            json!({ "stage_id": round }),
        )?;
        diff(round, &was, &now);
    }

    diff("overall", &before, &after);
    Ok(())
}

/// One format's answer for every competitor, keyed by id.
fn score_with(
    format_id: &str,
    documents: &BTreeMap<String, Vec<Value>>,
    readouts: &[Value],
    config: &Map<String, Value>,
    function: &str,
    input: Value,
) -> anyhow::Result<BTreeMap<String, Value>> {
    let mut data = Collections::new();
    for (name, docs) in documents {
        data.insert(name.clone(), docs.clone());
    }
    let format = steel_formats::all()
        .iter()
        .copied()
        .find(|f| f.id() == format_id)
        .expect("that format is in this build");
    let request = Request {
        event: &EventRef::default(),
        config,
        input: &input,
        data: &data,
        readouts,
    };
    let rows = format.compute(function, &request).map_err(anyhow::Error::msg)?;
    Ok(rows
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|row| (row["competitor_id"].as_str().unwrap_or_default().to_owned(), row))
        .collect())
}

/// Where the two answers differ, per competitor.
fn diff(what: &str, before: &BTreeMap<String, Value>, after: &BTreeMap<String, Value>) {
    println!("\n{what}: {} rows before, {} after", before.len(), after.len());
    // The three a person would notice. Names are deliberately not printed: this runs over a
    // real entry list and its output goes into a terminal somebody may paste.
    let fields = ["status", "total_seconds", "elapsed_seconds", "place", "penalties"];
    let mut changed = 0;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for (id, was) in before {
        let Some(now) = after.get(id) else {
            *kinds.entry("gone from the results".into()).or_default() += 1;
            changed += 1;
            continue;
        };
        for field in fields {
            if was.get(field).unwrap_or(&Value::Null) != now.get(field).unwrap_or(&Value::Null) {
                *kinds
                    .entry(format!(
                        "{field}: {} → {}",
                        was.get(field).unwrap_or(&Value::Null),
                        now.get(field).unwrap_or(&Value::Null)
                    ))
                    .or_default() += 1;
                changed += 1;
            }
        }
    }
    if changed == 0 {
        println!("  identical — every competitor's status, time and place is unchanged");
        return;
    }
    println!("  {changed} difference(s):");
    for (kind, count) in kinds.iter().take(40) {
        println!("    {count:4} × {kind}");
    }
}
