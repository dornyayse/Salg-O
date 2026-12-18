//! The migrations this build knows, and what each of them decides.
//!
//! Here rather than beside the formats, because `steel_formats` does not depend on this crate
//! — a format is handed documents and returns JSON, and knows nothing about events, stores or
//! operations. The knowledge that *does* belong to a format, what its shapes mean, is written
//! down in the plans below.
//!
//! How one runs is [`crate::migrate`]; this is only what they say.

use serde_json::{json, Value};

use crate::event::EventSchemaBinding;
use crate::helpers_migrate::*;
use crate::migrate::{DocWrite, Migration, Plan, Source, stable_id};

/// The format every individual competition runs, and the one schema it now has.
const INDIVIDUAL: (&str, &str) = ("multiday", "individual");

/// The four shapes a series used to be created as.
///
/// They were four schemas so that an organiser was asked only the questions their shape
/// raised. Rounds carrying their own options replaced that, so all four are one competition
/// with a different number of rounds in it — which is what these migrations say, one at a
/// time, in the only place it can be said once per shape.
pub struct OntoIndividual {
    from_schema: &'static str,
    label: &'static str,
    describe: &'static str,
    /// Whether the shape had rounds already. The two single-race shapes did not, and the
    /// round has to be invented, because everything in a competition hangs off one.
    invents_a_round: bool,
    /// Whether everybody in this race left together.
    ///
    /// It used to be the *schema* that said so. A mass start is now a start row with a zero
    /// interval, which is a thing one class in one round can be while the rest are drawn — so
    /// the row that says it has to be written, or a migrated mass start would silently become
    /// an interval start on the next draw.
    mass_start: bool,
}

pub static FROM_SINGLE_RACE: OntoIndividual = OntoIndividual {
    from_schema: "single_race",
    label: "Single race → individual competition",
    describe: "Creates the one round this race is, named after the event and carrying its \
               zero time, and files every card read under it. Nothing else moves.",
    invents_a_round: true,
    mass_start: false,
};

pub static FROM_MASS_START: OntoIndividual = OntoIndividual {
    from_schema: "mass_start",
    label: "Mass start → individual competition",
    describe: "Creates the one round this race is and a start line everybody leaves from \
               together, which is how a mass start is said now, and files every card read \
               under the round.",
    invents_a_round: true,
    mass_start: true,
};

pub static FROM_STAGE_RACE: OntoIndividual = OntoIndividual {
    from_schema: "stage_race",
    label: "Stage race → individual competition",
    describe: "The rounds are already there. If the last one was set to be a chase, it is \
               marked as one on the round itself, which is where that now lives.",
    invents_a_round: false,
    mass_start: false,
};

pub static FROM_TWO_ROUND: OntoIndividual = OntoIndividual {
    from_schema: "two_round",
    label: "Two rounds → individual competition",
    describe: "The rounds are already there and nothing about them changes.",
    invents_a_round: false,
    mass_start: false,
};

impl Migration for OntoIndividual {
    fn id(&self) -> &'static str {
        self.from_schema
    }

    fn label(&self) -> &'static str {
        self.label
    }

    fn describe(&self) -> &'static str {
        self.describe
    }

    fn from(&self) -> (&'static str, Option<&'static str>) {
        (INDIVIDUAL.0, Some(self.from_schema))
    }

    fn to(&self) -> (&'static str, &'static str) {
        INDIVIDUAL
    }

    fn reads(&self) -> &'static [&'static str] {
        &["stages", "categories"]
    }

    fn plan(&self, source: &Source) -> Result<Plan, String> {
        let mut plan = Plan {
            schema: Some(EventSchemaBinding::new(
                INDIVIDUAL.0,
                INDIVIDUAL.1,
                // Carried verbatim. Every key the old shape asked for is either still asked
                // for or is now a round's business, and in the second case the round falls
                // back to it — so dropping one here would change an answer.
                source.schema.as_ref().map(|s| s.config.clone()).unwrap_or_else(|| json!({})),
            )),
            ..Default::default()
        };

        let rounds = source.collection("stages");

        if self.invents_a_round {
            // **The round has to exist**, because a start, a course and a result all name
            // one. A race created as a single race has none, and every card read on it
            // carries no round either — which is exactly the state that stays correct only
            // while there is precisely one round to mean.
            if rounds.is_empty() {
                let id = stable_id(&[&source.event_id, "stage", "1"]);
                plan.writes.push(DocWrite {
                    collection: "stages".to_owned(),
                    id: id.clone(),
                    doc: json!({
                        "day": 1,
                        "name": source.event_name,
                        "counts": true,
                    }),
                });
                // Filed rather than left unstamped: with one round the two were the same
                // thing, and with a second round added tomorrow they stop being.
                for readout in &source.readouts {
                    if readout.stage_id.is_none() {
                        plan.readouts.push(crate::migrate::ReadoutStamp {
                            readout_id: readout.id.clone(),
                            stage_id: Some(id.clone()),
                        });
                    }
                }
                plan.notes.push(format!(
                    "One round, named after the event, with {} card read(s) filed under it.",
                    plan.readouts.len()
                ));

                if self.mass_start {
                    let classes: Vec<Value> = source
                        .collection("categories")
                        .iter()
                        .map(|c| Value::String(field(c, "id")))
                        .collect();
                    plan.writes.push(DocWrite {
                        collection: "start_rows".to_owned(),
                        id: stable_id(&[&source.event_id, "start_row", "mass"]),
                        doc: json!({
                            "stage_id": id,
                            "name": "Mass start",
                            "offset_minutes": 0,
                            "interval_minutes": 0,
                            "category_ids": classes,
                        }),
                    });
                    plan.notes.push(
                        "A start line every class leaves from at minute zero, which is what \
                         a mass start is now."
                            .to_owned(),
                    );
                }
            } else {
                plan.notes
                    .push("This race already has rounds; none was invented.".to_owned());
            }
        }

        // **A chase stops being an answer given before the race and becomes a property of the
        // round it happens to.** An event that said so keeps saying so, on the last round,
        // which is the one the setting always meant.
        if source.config("final_stage_format").map(text) == Some("chase".to_owned())
            && let Some(last) = last_round(rounds)
        {
            let mut round = last.clone();
            round["starts_from"] = json!(crate::migrate::CHASE);
            plan.writes.push(DocWrite {
                collection: "stages".to_owned(),
                id: field(last, "id"),
                doc: round,
            });
            plan.notes.push(format!(
                "The last round ({}) is marked as a chase, which is where that setting now lives.",
                field(last, "name")
            ));
        }

        Ok(plan)
    }
}

/// A mikrosprint, as an individual competition of two rounds.
///
/// The format existed because two things could not be said anywhere else: that a round
/// charges seconds for a wrong control, and that its two rounds are two rounds. Both are
/// properties of a round now, so what is left is a competition like any other.
///
/// **The rounds keep the ids the cards were stamped with.** A read carries `qualification`
/// or `final` and there are hundreds of them; giving the new round documents those same ids
/// means not one read has to move, which is the difference between a migration that could
/// misfile somebody's run and one that cannot.
pub struct MikrosprintOntoIndividual;

pub static FROM_MIKROSPRINT: MikrosprintOntoIndividual = MikrosprintOntoIndividual;

/// What the two rounds are called on a card and on the screens.
const QUALIFICATION: &str = "qualification";
const FINAL: &str = "final";

impl Migration for MikrosprintOntoIndividual {
    fn id(&self) -> &'static str {
        "v0_11_0_mikrosprint"
    }

    fn label(&self) -> &'static str {
        "Mikrosprint → individual competition"
    }

    fn version(&self) -> Option<&'static str> {
        Some(OLD_FORMATS_GONE)
    }

    fn describe(&self) -> &'static str {
        "Two stages, the final charging what this event charged for a wrong control. The classes, the \
         entries and the courses come across; the card reads do not move at all, because the stages \
         keep the names the cards were stamped with."
    }

    fn from(&self) -> (&'static str, Option<&'static str>) {
        ("mikrosprint", None)
    }

    fn to(&self) -> (&'static str, &'static str) {
        INDIVIDUAL
    }

    fn reads(&self) -> &'static [&'static str] {
        &["categories", "competitors"]
    }

    fn plan(&self, source: &Source) -> Result<Plan, String> {
        // What this format was is what these answers say: no start list, the clock started by the
        // card; a run read twice counted at its best; the two rounds added up, with what the wrong
        // controls cost beside them.
        let mut config = carried(source);
        for (key, value) in [
            ("overall", json!("sum")),
            ("overall_penalties", json!(true)),
            ("use_start_times", json!(false)),
            ("use_maps", json!(false)),
            ("several_runs", json!(true)),
            ("rounds_overlap", json!(true)),
            // The desk's money, which no other competition shows by itself.
            ("columns", json!({ "competitors": { "paid": "shown", "discounted": "shown", "fee_due": "shown" },
                                "categories": { "fee_full": "shown", "fee_discounted": "shown" } })),
        ] {
            config.insert(key.to_owned(), value);
        }
        let config = Value::Object(config);

        let mut plan = Plan {
            schema: Some(EventSchemaBinding::new(INDIVIDUAL.0, INDIVIDUAL.1, config)),
            ..Default::default()
        };

        // What a wrong control cost, moved from the event onto the round that charged. The
        // qualification never did: "the final charges; the qualification disqualifies" was
        // the rule, and it was decided by the round's *name* for want of anywhere to put it.
        let penalty = source
            .config("punishment_seconds")
            .and_then(Value::as_i64)
            .unwrap_or(30)
            .max(0);

        // One day, both of them, and overlapping. Nothing is measured from a zero time here; the two
        // differ so that the final is the second whatever else is edited on them.
        let date = source.config("race_date").cloned().unwrap_or(Value::Null);
        plan.writes.push(DocWrite {
            collection: "stages".to_owned(),
            id: QUALIFICATION.to_owned(),
            doc: json!({ "day": 1, "date": date, "name": "Selejtező", "zero_time": "10:00", "counts": true }),
        });
        plan.writes.push(DocWrite {
            collection: "stages".to_owned(),
            id: FINAL.to_owned(),
            doc: json!({
                "day": 2,
                "date": date,
                "name": "Döntő",
                "zero_time": "11:00",
                "counts": true,
                "penalty_seconds": penalty,
            }),
        });

        // **A course is its own document and owns the controls.** The class kept two lists;
        // each becomes a course for its round, with the classes that run it ticked on. The
        // single older `controls` is what a class that never had per-round lists used for
        // both, so it is the fallback for each.
        let mut courses = 0;
        for category in source.collection("categories") {
            let category_id = field(category, "id");
            for (round, key) in [(QUALIFICATION, "controls_qualification"), (FINAL, "controls_final")]
            {
                let controls = category
                    .get(key)
                    .and_then(Value::as_array)
                    .filter(|list| !list.is_empty())
                    .or_else(|| category.get("controls").and_then(Value::as_array));
                let Some(controls) = controls else { continue };
                plan.writes.push(DocWrite {
                    collection: "courses".to_owned(),
                    id: stable_id(&[&source.event_id, "course", round, &category_id]),
                    // No name: a course is the classes that run it and the controls they
                    // punch, and the class it came from is already one of the two.
                    doc: json!({
                        "stage_id": round,
                        "controls": controls,
                        "category_ids": [category_id],
                    }),
                });
                courses += 1;
            }
        }

        // The classes and the entries themselves. A different format is a different set of
        // storage keys, so these are copied rather than left where they are — **keeping
        // their ids**, because an entry names its class by one and a card read names its
        // runner by one.
        for collection in ["categories", "competitors"] {
            for (nth, doc) in source.collection(collection).iter().enumerate() {
                plan.writes.push(DocWrite {
                    collection: collection.to_owned(),
                    id: field(doc, "id"),
                    doc: {
                        let mut doc = doc.clone();
                        if let Some(object) = doc.as_object_mut() {
                            // On courses of their own now.
                            for gone in ["controls", "controls_qualification", "controls_final"] {
                                object.remove(gone);
                            }
                            // The order the board had them in; it had no other.
                            if collection == "categories" {
                                object.insert("position".to_owned(), json!(nth + 1));
                            }
                        }
                        doc
                    },
                });
            }
        }

        plan.notes.push(format!(
            "Two rounds, the final charging {penalty}s a wrong control. {courses} course(s), \
             {} class(es) and {} entr(ies) carried across.",
            source.collection("categories").len(),
            source.collection("competitors").len(),
        ));
        plan.notes.push(
            "No card read moves: the rounds keep the names the cards were stamped with."
                .to_owned(),
        );

        Ok(plan)
    }
}

/// **0.8.3: an individual competition's days are its rounds' dates.** The race date, "runs over
/// several days" and the last day stopped being settings; a round with no date of its own took
/// the race date plus its day number less one, so it gets that date written onto it. The old
/// answers stay in the event's config, unread.
pub struct DatesOnRounds;

impl Migration for DatesOnRounds {
    fn id(&self) -> &'static str {
        "v0_8_3_dates_on_rounds"
    }
    fn label(&self) -> &'static str {
        "Dates on the rounds"
    }
    fn describe(&self) -> &'static str {
        "The competition's days now come from its rounds: the race date, \"runs over several \
         days\" and the last day are no longer settings. Every round without a date of its own \
         gets the one it was already run on — the race date, plus its day number less one."
    }
    fn version(&self) -> Option<&'static str> {
        Some("0.8.3")
    }
    fn from(&self) -> (&'static str, Option<&'static str>) {
        (INDIVIDUAL.0, Some(INDIVIDUAL.1))
    }
    fn to(&self) -> (&'static str, &'static str) {
        INDIVIDUAL
    }
    fn reads(&self) -> &'static [&'static str] {
        &["stages"]
    }
    fn plan(&self, source: &Source) -> Result<Plan, String> {
        let race = source
            .config("start_date")
            .or_else(|| source.config("race_date"))
            .and_then(Value::as_str)
            .and_then(|d| chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").ok());
        let mut plan = Plan::default();
        for round in source.collection("stages") {
            let own = round.get("date").and_then(Value::as_str).map(str::trim).unwrap_or("");
            if !own.is_empty() {
                continue;
            }
            let name = round.get("name").and_then(Value::as_str).unwrap_or("?").to_owned();
            let Some(id) = round.get("id").and_then(Value::as_str) else {
                plan.blocked.push(format!("A round ({name}) has no id and cannot be rewritten."));
                continue;
            };
            let Some(race) = race else {
                plan.blocked.push(format!(
                    "The round \"{name}\" has no date and the event has no race date to give it \
                     one: set its date on the Settings page."
                ));
                continue;
            };
            let day = round.get("day").and_then(Value::as_i64).unwrap_or(1).max(1);
            let date = (race + chrono::Duration::days(day - 1)).format("%Y-%m-%d").to_string();
            let mut doc = round.clone();
            doc["date"] = json!(date);
            plan.notes.push(format!("The round \"{name}\" is dated {date}."));
            plan.writes.push(DocWrite { collection: "stages".to_owned(), id: id.to_owned(), doc });
        }
        if plan.writes.is_empty() && plan.blocked.is_empty() {
            plan.notes.push("Every round already had its date; nothing was written.".to_owned());
        }
        Ok(plan)
    }
}

pub static DATES_ON_ROUNDS: DatesOnRounds = DatesOnRounds;

/// **0.8.6: every event has a preset.** A preset is the base its settings are compared with;
/// an event from before presets gets the empty one, which is only a name — its settings stay
/// exactly as they were.
pub struct EveryEventHasAPreset;

impl Migration for EveryEventHasAPreset {
    fn id(&self) -> &'static str {
        "v0_8_6_every_event_has_a_preset"
    }
    fn label(&self) -> &'static str {
        "A preset for every event"
    }
    fn describe(&self) -> &'static str {
        "Every competition now has a preset its settings start from and are compared with. One \
         created before presets gets the empty preset, which is only a name: none of its settings \
         change."
    }
    fn version(&self) -> Option<&'static str> {
        Some("0.8.6")
    }
    fn from(&self) -> (&'static str, Option<&'static str>) {
        (crate::migrate::ANY_FORMAT, None)
    }
    fn to(&self) -> (&'static str, &'static str) {
        (crate::migrate::ANY_FORMAT, crate::migrate::ANY_FORMAT)
    }
    fn reads(&self) -> &'static [&'static str] {
        &[]
    }
    fn plan(&self, source: &Source) -> Result<Plan, String> {
        let mut plan = Plan::default();
        match &source.preset {
            Some(preset) => plan.notes.push(format!("The event already had the preset \"{}\".", preset.name)),
            None => {
                plan.preset = Some(crate::event::PresetRef {
                    id: crate::presets::EMPTY.to_owned(),
                    name: "Üres".to_owned(),
                });
                plan.notes.push("The event's preset is the empty one.".to_owned());
            }
        }
        Ok(plan)
    }
}

pub static EVERY_EVENT_HAS_A_PRESET: EveryEventHasAPreset = EveryEventHasAPreset;

/// **A qualification with finals, as an individual competition**: a qualification stage and a final
/// made from it. What the old format kept in collections of its own — who was in which heat, who
/// qualified for which final, the times typed in — is now on the entries and in the stage results.
pub struct QualFinalOntoIndividual;

pub static FROM_QUALFINAL: QualFinalOntoIndividual = QualFinalOntoIndividual;

/// The version that stopped having competitions on the old formats.
const OLD_FORMATS_GONE: &str = "0.11.0";

/// A document for the new format, keeping an id it was pointed at by.
fn write(collection: &str, id: &str, doc: Value) -> DocWrite {
    DocWrite { collection: collection.to_owned(), id: id.to_owned(), doc }
}

/// The day and the settings the old formats asked under other names.
fn carried(source: &Source) -> serde_json::Map<String, Value> {
    let mut config = serde_json::Map::new();
    for (old, new) in [("race_date", "start_date"), ("utc_offset", "utc_offset"), ("draw_seed", "draw_seed")] {
        if let Some(value) = source.config(old).filter(|v| !v.is_null()) {
            config.insert(new.to_owned(), value.clone());
        }
    }
    config
}

impl Migration for QualFinalOntoIndividual {
    fn id(&self) -> &'static str {
        "v0_11_0_qualification_and_finals"
    }

    fn label(&self) -> &'static str {
        "Qualification and finals → individual competition"
    }

    fn describe(&self) -> &'static str {
        "The qualification and the finals become two stages of an individual competition. Classes, \
         courses, entries, heats, finals and the times typed in come across; entries keep their ids, \
         so card reads stay theirs."
    }

    fn version(&self) -> Option<&'static str> {
        Some(OLD_FORMATS_GONE)
    }

    fn from(&self) -> (&'static str, Option<&'static str>) {
        ("qualfinal", None)
    }

    fn to(&self) -> (&'static str, &'static str) {
        INDIVIDUAL
    }

    fn reads(&self) -> &'static [&'static str] {
        &["categories", "competitors", "heat_allocation", "final_entries", "qual_results", "final_results"]
    }

    fn plan(&self, source: &Source) -> Result<Plan, String> {
        let mut config = carried(source);
        config.insert("overall".into(), json!("finals"));
        let seeded = source.config("heat_allocation").map(text).as_deref() == Some("seeded");
        config.insert("heat_split".into(), json!(if seeded { "ranking" } else { "random" }));
        config.insert("final_order".into(), json!("place"));
        let mut plan = Plan {
            schema: Some(EventSchemaBinding::new(INDIVIDUAL.0, INDIVIDUAL.1, Value::Object(config))),
            ..Default::default()
        };
        let date = source.config("race_date").cloned().unwrap_or(Value::Null);

        // Who was in which heat, and which final: by runner.
        let of = |collection: &str, key: &str| -> std::collections::BTreeMap<String, String> {
            source.collection(collection).iter().map(|d| (field(d, "competitor_id"), field(d, key))).filter(|(_, v)| !v.is_empty()).collect()
        };
        let heats = of("heat_allocation", "heat");
        let finals = of("final_entries", "final");
        let mut by_hand = serde_json::Map::new();
        let split = |base: &Value, stage: &str, by: &str, nth: usize, name: String| -> DocWrite {
            let base_id = field(base, "id");
            let id = format!("{base_id}--{stage}--{by}-{}", nth + 1);
            write("categories", &id, json!({ "id": id, "name": name, "base": base_id, "split_by": by, "split": nth + 1, "stage_ids": [stage] }))
        };

        let mut made_finals = false;
        for category in source.collection("categories") {
            let id = field(category, "id");
            let name = field(category, "name");
            let mine: Vec<&Value> = source.collection("competitors").iter().filter(|c| field(c, "category_id") == id).collect();
            let used = |by: &std::collections::BTreeMap<String, String>| -> std::collections::BTreeSet<String> {
                mine.iter().filter_map(|c| by.get(&field(c, "id")).cloned()).collect()
            };
            let heats_here = used(&heats);
            let finals_here = used(&finals);
            // Finals are named A, B, C; one named otherwise goes by its place among them.
            let final_names: Vec<String> = finals_here.iter().cloned().collect();
            made_finals |= !final_names.is_empty();

            let mut doc = category.clone();
            if let Some(object) = doc.as_object_mut() {
                for gone in ["heats", "finals", "controls"] {
                    object.remove(gone);
                }
                // So many of each heat to the A final is so many in it.
                let per_heat = category.get("finals").and_then(|f| f.get(0)).and_then(|f| f.get("per_heat")).and_then(Value::as_i64);
                let heats = category.get("heats").and_then(Value::as_i64).unwrap_or(1);
                if let Some(per_heat) = per_heat {
                    object.insert("final_size".into(), json!(per_heat * heats.max(1)));
                }
            }
            plan.writes.push(write("categories", &id, doc));
            if heats_here.len() > 1 {
                for (nth, heat) in heats_here.iter().enumerate() {
                    plan.writes.push(split(category, QUALIFICATION, "draw", nth, format!("{name}-{heat}")));
                }
            }
            if final_names.len() > 1 {
                for (nth, letter) in final_names.iter().enumerate() {
                    plan.writes.push(split(category, FINAL, "progression", nth, format!("{name}-{letter}")));
                }
            }
            if let Some(controls) = category.get("controls").and_then(Value::as_array).filter(|c| !c.is_empty()) {
                for stage in [QUALIFICATION, FINAL] {
                    plan.writes.push(write(
                        "courses",
                        &stable_id(&[&source.event_id, "course", stage, &id]),
                        json!({ "stage_id": stage, "controls": controls, "category_ids": [id] }),
                    ));
                }
            }
            for person in mine {
                let who = field(person, "id");
                let mut doc = person.clone();
                if let Some(seed) = person.get("seed").filter(|s| !s.is_null()) {
                    doc["ranking"] = seed.clone();
                }
                let mut rounds = serde_json::Map::new();
                if heats_here.len() > 1
                    && let Some(nth) = heats.get(&who).and_then(|h| heats_here.iter().position(|x| x == h))
                {
                    rounds.insert(QUALIFICATION.into(), json!(format!("{id}--{QUALIFICATION}--draw-{}", nth + 1)));
                }
                if let Some(nth) = finals.get(&who).and_then(|f| final_names.iter().position(|x| x == f)) {
                    by_hand.insert(who.clone(), json!(((b'A' + nth.min(25) as u8) as char).to_string()));
                    if final_names.len() > 1 {
                        rounds.insert(FINAL.into(), json!(format!("{id}--{FINAL}--progression-{}", nth + 1)));
                    }
                } else if !final_names.is_empty() {
                    // In no final: the qualification alone.
                    doc["stage_ids"] = json!([QUALIFICATION]);
                }
                if !rounds.is_empty() {
                    doc["round_classes"] = Value::Object(rounds);
                }
                plan.writes.push(write("competitors", &who, doc));
            }
        }

        plan.writes.insert(0, write("stages", QUALIFICATION, json!({ "name": "Selejtező", "date": date, "kind": "qualification", "counts": false })));
        let mut last = json!({ "name": "Döntő", "date": date, "kind": "final", "counts": true,
                               "zero_time": source.config("finals_start_time").map(text).unwrap_or_else(|| "13:00".into()) });
        if made_finals {
            last["finals_made"] = json!(true);
            last["finals_by_hand"] = Value::Object(by_hand);
        }
        plan.writes.insert(1, write("stages", FINAL, last));

        // The times typed in. They are the result whatever a card says, as they were.
        let mut typed = 0;
        for (collection, stage) in [("qual_results", QUALIFICATION), ("final_results", FINAL)] {
            for result in source.collection(collection) {
                let who = field(result, "competitor_id");
                let status = field(result, "status");
                plan.writes.push(write(
                    "stage_results",
                    &stable_id(&[&source.event_id, "result", stage, &who]),
                    json!({ "stage_id": stage, "competitor_id": who, "status": if status.is_empty() { "OK".to_owned() } else { status },
                            "elapsed_seconds": result.get("elapsed_seconds").cloned().unwrap_or(Value::Null) }),
                ));
                typed += 1;
            }
        }
        // A read filed nowhere was the qualification's, the only one that could have been running.
        for read in source.readouts.iter().filter(|r| r.stage_id.as_deref().is_none_or(|s| s != QUALIFICATION && s != FINAL)) {
            plan.readouts.push(crate::migrate::ReadoutStamp { readout_id: read.id.clone(), stage_id: Some(QUALIFICATION.to_owned()) });
        }
        plan.notes.push(format!(
            "Two stages. {} class(es), {} entr(ies) and {typed} typed-in time(s) carried across.",
            source.collection("categories").len(),
            source.collection("competitors").len(),
        ));
        Ok(plan)
    }
}

/// **A relay, as a competition between teams.** A team's members were a list on the team; each is an
/// entry now, in the team and with a leg. A leg's allowed variants become a block of variations on
/// the course it is run on.
pub struct RelayOntoIndividual;

pub static FROM_RELAY: RelayOntoIndividual = RelayOntoIndividual;

impl Migration for RelayOntoIndividual {
    fn id(&self) -> &'static str {
        "v0_11_0_relay"
    }

    fn label(&self) -> &'static str {
        "Relay → competition of teams"
    }

    fn describe(&self) -> &'static str {
        "The relay becomes one stage run by teams in legs. Classes, teams and their runners come \
         across, every runner as an entry of their own, and the courses with their variations. Card \
         reads are filed under the stage; results are worked out from them again."
    }

    fn version(&self) -> Option<&'static str> {
        Some(OLD_FORMATS_GONE)
    }

    fn from(&self) -> (&'static str, Option<&'static str>) {
        ("relay", None)
    }

    fn to(&self) -> (&'static str, &'static str) {
        INDIVIDUAL
    }

    fn reads(&self) -> &'static [&'static str] {
        &["categories", "teams"]
    }

    fn plan(&self, source: &Source) -> Result<Plan, String> {
        let stage = stable_id(&[&source.event_id, "stage", "relay"]);
        let variants = |category: &Value, leg: usize| -> Vec<Vec<String>> {
            category
                .get("leg_forks")
                .and_then(|all| all.get(leg))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|v| v.as_array().into_iter().flatten().map(text).collect())
                .collect()
        };
        let legs_of = |category: &Value| category.get("legs").and_then(Value::as_i64).unwrap_or(1).clamp(1, 20) as usize;
        // Legs with variants of their own need courses of their own.
        let differ = |category: &Value| (1..legs_of(category)).any(|leg| variants(category, leg) != variants(category, 0));
        let own = source.collection("categories").iter().any(differ);

        let mut config = carried(source);
        config.insert("use_teams".into(), json!("relay"));
        config.insert("team_courses".into(), json!(if own { "own" } else { "same" }));
        let mut plan = Plan {
            schema: Some(EventSchemaBinding::new(INDIVIDUAL.0, INDIVIDUAL.1, Value::Object(config))),
            ..Default::default()
        };
        plan.writes.push(write(
            "stages",
            &stage,
            json!({ "name": "Váltó", "date": source.config("race_date").cloned().unwrap_or(Value::Null), "counts": true,
                    "zero_time": source.config("mass_start_time").map(text).unwrap_or_else(|| "10:00".into()) }),
        ));

        let notation = |variants: &[Vec<String>]| match variants {
            [] => String::new(),
            [only] => only.join(" "),
            several => {
                let options: Vec<String> =
                    several.iter().take(26).enumerate().map(|(i, v)| format!("{}: {}", (b'A' + i as u8) as char, v.join(" "))).collect();
                format!("[{}]", options.join("; "))
            }
        };
        let mut classes = Vec::new();
        for category in source.collection("categories") {
            let id = field(category, "id");
            let name = field(category, "name");
            let legs = legs_of(category);
            classes.push(Value::String(id.clone()));
            let mut doc = category.clone();
            if let Some(object) = doc.as_object_mut() {
                object.remove("legs");
                object.remove("leg_forks");
                object.insert("team_size".into(), json!(legs));
            }
            plan.writes.push(write("categories", &id, doc));
            let mut course = |of: &str, leg: usize, class: &str| {
                let line = notation(&variants(category, leg));
                if !line.is_empty() {
                    plan.writes.push(write(
                        "courses",
                        &stable_id(&[&source.event_id, "course", of]),
                        json!({ "stage_id": stage, "notation": line, "category_ids": [class] }),
                    ));
                }
            };
            if !own {
                course(&id, 0, &id);
                continue;
            }
            for leg in 0..legs {
                let class = format!("{id}--{stage}--place-{}", leg + 1);
                course(&class, leg, &class);
            }
            for leg in 0..legs {
                let class = format!("{id}--{stage}--place-{}", leg + 1);
                plan.writes.push(write(
                    "categories",
                    &class,
                    json!({ "id": class, "name": format!("{name}-{}", leg + 1), "base": id, "split_by": "place", "split": leg + 1, "stage_ids": [stage] }),
                ));
            }
        }
        // The gun: one start line, everybody's first leg at zero.
        plan.writes.push(write(
            "start_rows",
            &stable_id(&[&source.event_id, "start_row", "mass"]),
            json!({ "stage_id": stage, "offset_minutes": 0, "interval_minutes": 0, "category_ids": classes }),
        ));

        let mut runners = 0;
        for team in source.collection("teams") {
            let id = field(team, "id");
            let category = field(team, "category_id");
            let mut doc = team.clone();
            if let Some(object) = doc.as_object_mut() {
                object.remove("members");
            }
            plan.writes.push(write("teams", &id, doc));
            for member in team.get("members").and_then(Value::as_array).into_iter().flatten() {
                let leg = member.get("leg").and_then(Value::as_i64).unwrap_or(0);
                let name = field(member, "name");
                // Hungarian order, as the entries are typed here: the family name first.
                let (last, first) = name.split_once(' ').unwrap_or((name.as_str(), ""));
                let mut entry = json!({ "last_name": last, "first_name": first, "name": name, "category_id": category, "club": field(team, "club"),
                                        "si_card": field(member, "si_card"), "team_id": id, "team_place": leg });
                if own {
                    entry["round_classes"] = json!({ (stage.as_str()): format!("{category}--{stage}--place-{leg}") });
                }
                plan.writes.push(write("competitors", &stable_id(&[&source.event_id, "runner", &id, &leg.to_string()]), entry));
                runners += 1;
            }
        }
        for read in &source.readouts {
            plan.readouts.push(crate::migrate::ReadoutStamp { readout_id: read.id.clone(), stage_id: Some(stage.clone()) });
        }
        plan.notes.push(format!(
            "One stage, {} team(s) with {runners} runner(s) as entries, {} card read(s) filed under it.",
            source.collection("teams").len(),
            source.readouts.len(),
        ));
        Ok(plan)
    }
}

/// **A competition onto a newer edition of its rulebook** (`multiday/rules.rs`). Offered and never
/// run by itself: a race keeps the edition it was made under until somebody moves it, and one that
/// has been run is not asked. Every setting still as the old edition has it follows the new one;
/// one set by hand stays, and is named. One static per pair of sets, added to [`all`] with the
/// edition — `docs/COMPETITION_SETUP.md`, *Rulebooks*.
pub struct RuleEdition {
    /// `rules_{from}_to_{to}`.
    pub id: &'static str,
    pub label: &'static str,
    pub from_set: &'static str,
    pub to_set: &'static str,
    /// What the edition changes beyond the settings, a sentence each.
    pub also: &'static [&'static str],
}

pub static IOF_2026_TO_2027: RuleEdition = RuleEdition {
    id: "rules_iof_2026_to_2027",
    label: "IOF 2026 → IOF 2027",
    from_set: "iof_2026",
    to_set: "iof_2027",
    also: &["In a knock-out sprint, who has no place in their heat comes after everybody who has one (24.15)."],
};

pub static IOF_MASTERS_2026_TO_2027: RuleEdition = RuleEdition {
    id: "rules_iof_masters_2026_to_2027",
    label: "IOF masters 2026 → IOF masters 2027",
    from_set: "iof_masters_2026",
    to_set: "iof_masters_2027",
    also: &[
        "The long finals other than the A final may start a minute apart (12.23).",
        "In the classes from 85 up, who has no result in the qualification is placed in a class's only final (12.21).",
    ],
};

impl Migration for RuleEdition {
    fn id(&self) -> &'static str {
        self.id
    }
    fn label(&self) -> &'static str {
        self.label
    }
    fn describe(&self) -> &'static str {
        "Puts the settings that follow the rulebook onto its newer edition. What was set by hand stays. \
         No start list is drawn again and no final made again, but results are worked out by the \
         new edition."
    }
    fn from(&self) -> (&'static str, Option<&'static str>) {
        (INDIVIDUAL.0, Some(INDIVIDUAL.1))
    }
    fn to(&self) -> (&'static str, &'static str) {
        INDIVIDUAL
    }
    fn applies(&self, event: &crate::event::Event, today: &str) -> bool {
        let rules = event.schema.as_ref().and_then(|s| s.config.get("rules")).map(text);
        rules.as_deref() == Some(self.from_set) && event.days.as_ref().is_none_or(|days| days.last.as_str() >= today)
    }
    fn reads(&self) -> &'static [&'static str] {
        &[]
    }
    fn plan(&self, source: &Source) -> Result<Plan, String> {
        let schema = steel_formats::format(INDIVIDUAL.0)
            .and_then(|f| f.event_schemas().iter().find(|s| s.id == INDIVIDUAL.1))
            .ok_or("the format has no such schema")?;
        let sets = schema.rule_sets.as_ref().ok_or("the format has no rule sets")?;
        let set = |id: &str| sets.sets.get(id).ok_or_else(|| format!("there is no rule set {id}"));
        let (old, new) = (set(self.from_set)?, set(self.to_set)?);
        let mut binding = source.schema.clone().ok_or("the event has no settings")?;
        if !binding.config.is_object() {
            return Err("the event has no settings".to_owned());
        }
        // A number is stored as it was typed or saved: `"40"`, `40` and `40.0` are one answer.
        let text = |value: &Value| {
            let said = text(value);
            said.parse::<f64>().map_or(said, |n| n.to_string())
        };
        let mut plan = Plan::default();
        for (key, wanted) in new {
            let Some(field) = schema.config.iter().find(|f| f.key == *key) else { continue };
            // An answer by its name, where it is one of several.
            let said = |value: &Value| {
                let value = text(value);
                field.options.iter().find(|o| o.value == value).map_or(value, |o| o.label.clone())
            };
            let default = field.default.clone().unwrap_or(Value::Null);
            // What it was before: the old edition's, or where that was silent the format's own.
            let before = old.get(key).unwrap_or(&default);
            if text(before) == text(wanted) {
                continue;
            }
            let now = binding.config.get(key).cloned().unwrap_or(default.clone());
            if text(&now) == text(before) {
                plan.notes.push(format!("\"{}\" goes from \"{}\" to \"{}\".", field.label, said(before), said(wanted)));
                binding.config[key.as_str()] = wanted.clone();
            } else if text(&now) != text(wanted) {
                plan.notes.push(format!("\"{}\" was set by hand and stays \"{}\"; the new edition asks for \"{}\".", field.label, said(&now), said(wanted)));
            }
        }
        if plan.notes.is_empty() {
            plan.notes.push("No setting differs between the two editions.".to_owned());
        }
        plan.notes.extend(self.also.iter().map(|&note| note.to_owned()));
        binding.config[sets.key.as_str()] = json!(self.to_set);
        plan.schema = Some(binding);
        Ok(plan)
    }
}

/// Every migration this build knows. The versioned ones run oldest first.
pub fn all() -> &'static [&'static dyn Migration] {
    static ALL: [&dyn Migration; 11] = [
        &IOF_2026_TO_2027,
        &IOF_MASTERS_2026_TO_2027,
        &FROM_SINGLE_RACE,
        &FROM_MASS_START,
        &FROM_STAGE_RACE,
        &FROM_TWO_ROUND,
        &FROM_MIKROSPRINT,
        &DATES_ON_ROUNDS,
        &EVERY_EVENT_HAS_A_PRESET,
        &FROM_QUALFINAL,
        &FROM_RELAY,
    ];
    &ALL
}

/// The last round by day, which is the one a chase was ever about.
fn last_round(rounds: &[Value]) -> Option<&Value> {
    rounds
        .iter()
        .max_by_key(|r| r.get("day").and_then(Value::as_i64).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sets there are, standing in for two editions of one: what moves is the same.
    const EDITION: RuleEdition = RuleEdition {
        id: "rules_test",
        label: "Test",
        from_set: "mtfsz_championship_2026",
        to_set: "iof_masters_2026",
        also: &[],
    };

    #[test]
    fn a_newer_edition_moves_what_follows_the_rules_and_nothing_set_by_hand() {
        let mut from = source("individual", json!({ "rules": "mtfsz_championship_2026", "heat_size": "40", "final_size": 24.0,
                                                    "last_final_min": 8, "penalty_seconds": 30 }), vec![]);
        from.readouts.clear();
        let plan = EDITION.plan(&from).unwrap();
        let config = plan.schema.unwrap().config;
        assert_eq!(config["rules"], "iof_masters_2026");
        assert_eq!((&config["heat_size"], &config["final_size"]), (&json!(80), &json!(80)), "text or number, it was the rule's");
        assert_eq!(config["last_final_min"], 8, "set by hand");
        assert_eq!(config["penalty_seconds"], 30, "no rule speaks of it");
        assert!(plan.notes.iter().any(|n| n.contains("was set by hand and stays \"8\"")), "{:?}", plan.notes);
        assert!(plan.writes.is_empty() && plan.readouts.is_empty());
    }

    #[test]
    fn a_race_that_has_been_run_keeps_its_edition() {
        let mut event = crate::event::Event::new("Race");
        let on = |rules: &str| Some(EventSchemaBinding::new("multiday", "individual", json!({ "rules": rules })));
        event.schema = on("mtfsz_championship_2026");
        assert!(EDITION.applies(&event, "2027-01-02"), "no day yet");
        event.days = Some(crate::event::EventDays { first: "2027-03-01".into(), last: "2027-03-02".into() });
        assert!(EDITION.applies(&event, "2027-03-02"));
        assert!(!EDITION.applies(&event, "2027-03-03"));
        event.days = None;
        event.schema = on("club");
        assert!(!EDITION.applies(&event, "2027-01-02"), "it follows no edition");
    }

    #[test]
    fn every_edition_goes_between_sets_there_are() {
        for edition in [&IOF_2026_TO_2027, &IOF_MASTERS_2026_TO_2027] {
            let mut from = source("individual", json!({ "rules": edition.from_set }), vec![]);
            from.readouts.clear();
            let plan = edition.plan(&from).unwrap();
            assert_eq!(plan.schema.unwrap().config["rules"], edition.to_set);
            assert!(plan.notes.len() > edition.also.len(), "{:?}", plan.notes);
        }
    }

    /// Never in the list that runs by itself.
    #[test]
    fn no_edition_is_moved_automatically() {
        assert!(EDITION.version().is_none());
        assert!(all().iter().filter(|m| m.id().starts_with("rules_")).all(|m| m.version().is_none()));
    }
    use crate::migrate::{Migration, ReadoutRef, Source};
    use std::collections::BTreeMap;

    fn source(schema_id: &str, config: Value, rounds: Vec<Value>) -> Source {
        let mut documents = BTreeMap::new();
        documents.insert("stages".to_owned(), rounds);
        documents.insert(
            "categories".to_owned(),
            vec![json!({ "id": "c1", "name": "M21" }), json!({ "id": "c2", "name": "W21" })],
        );
        Source {
            preset: None,
            event_id: "e1".to_owned(),
            event_name: "Spring Cup".to_owned(),
            schema: Some(EventSchemaBinding::new("multiday", schema_id, config)),
            documents,
            readouts: vec![
                ReadoutRef { id: "r1".to_owned(), card_number: Some("1".into()), stage_id: None },
                // Already filed. A migration that stamped this again would move a read
                // somebody had put somewhere on purpose.
                ReadoutRef {
                    id: "r2".to_owned(),
                    card_number: Some("2".into()),
                    stage_id: Some("kept".to_owned()),
                },
            ],
        }
    }

    #[test]
    fn a_single_race_gains_the_round_everything_hangs_off() {
        let plan = FROM_SINGLE_RACE
            .plan(&source("single_race", json!({ "zero_time": "10:00" }), vec![]))
            .unwrap();
        assert_eq!(plan.writes.len(), 1);
        assert_eq!(plan.writes[0].collection, "stages");
        assert_eq!(plan.writes[0].doc["name"], json!("Spring Cup"));
        assert_eq!(plan.schema.as_ref().unwrap().schema_id, "individual");
        // The config is carried verbatim: every key is either still asked for or is now what
        // a round falls back to, and dropping one would change an answer.
        assert_eq!(plan.schema.as_ref().unwrap().config["zero_time"], json!("10:00"));
    }

    #[test]
    fn only_the_reads_that_were_filed_under_nothing_are_filed() {
        let plan = FROM_SINGLE_RACE.plan(&source("single_race", json!({}), vec![])).unwrap();
        assert_eq!(plan.readouts.len(), 1, "the one that had no round");
        assert_eq!(plan.readouts[0].readout_id, "r1");
    }

    /// A mass start was a schema and is now a start line. Without this it would quietly
    /// become an interval start the next time anybody drew the list.
    #[test]
    fn a_mass_start_becomes_a_start_line_everybody_leaves_from() {
        let plan = FROM_MASS_START.plan(&source("mass_start", json!({}), vec![])).unwrap();
        let row = plan
            .writes
            .iter()
            .find(|w| w.collection == "start_rows")
            .expect("the start line");
        assert_eq!(row.doc["interval_minutes"], json!(0));
        assert_eq!(row.doc["category_ids"], json!(["c1", "c2"]));
        assert_eq!(row.doc["stage_id"], json!(plan.writes[0].id));
    }

    #[test]
    fn a_single_race_that_somehow_has_rounds_is_left_alone() {
        let rounds = vec![json!({ "id": "s1", "day": 1, "name": "Race" })];
        let plan = FROM_SINGLE_RACE.plan(&source("single_race", json!({}), rounds)).unwrap();
        assert!(plan.writes.is_empty(), "nothing invented over what is there");
        assert!(plan.readouts.is_empty());
    }

    /// The chase stops being an answer given before the race and becomes the last round's.
    #[test]
    fn a_chasing_stage_race_marks_the_round_that_chases() {
        let rounds = vec![
            json!({ "id": "s1", "day": 1, "name": "Day 1" }),
            json!({ "id": "s2", "day": 2, "name": "Day 2" }),
        ];
        let plan = FROM_STAGE_RACE
            .plan(&source("stage_race", json!({ "final_stage_format": "chase" }), rounds))
            .unwrap();
        assert_eq!(plan.writes.len(), 1);
        assert_eq!(plan.writes[0].id, "s2", "the last day, which is the one it meant");
        assert_eq!(plan.writes[0].doc["starts_from"], json!("chase"));
        // The rest of the round is carried over rather than replaced by two fields.
        assert_eq!(plan.writes[0].doc["name"], json!("Day 2"));
    }

    #[test]
    fn a_stage_race_that_was_not_chasing_changes_nothing_but_the_schema() {
        let rounds = vec![json!({ "id": "s1", "day": 1, "name": "Day 1" })];
        let plan = FROM_STAGE_RACE
            .plan(&source("stage_race", json!({ "final_stage_format": "interval" }), rounds))
            .unwrap();
        assert!(plan.writes.is_empty());
        assert_eq!(plan.schema.unwrap().schema_id, "individual");
    }

    fn old(format: &str, config: Value, documents: Vec<(&str, Vec<Value>)>) -> Source {
        Source {
            preset: None,
            event_id: "e1".to_owned(),
            event_name: "Régi".to_owned(),
            schema: Some(EventSchemaBinding::new(format, format, config)),
            documents: documents.into_iter().map(|(c, d)| (c.to_owned(), d)).collect(),
            readouts: vec![ReadoutRef { id: "r1".to_owned(), card_number: Some("1000".into()), stage_id: None }],
        }
    }

    #[test]
    fn heats_and_finals_come_across_as_splits_and_typed_times_as_results() {
        let person = |id: &str| json!({ "id": id, "name": id, "category_id": "c1", "seed": 3 });
        let plan = FROM_QUALFINAL
            .plan(&old(
                "qualfinal",
                json!({ "race_date": "2025-05-10", "finals_start_time": "14:00", "heat_allocation": "seeded" }),
                vec![
                    ("categories", vec![json!({ "id": "c1", "name": "F21", "heats": 2, "controls": ["31", "32"], "finals": [{ "name": "A", "per_heat": 1 }] })]),
                    ("competitors", vec![person("p1"), person("p2"), person("p3")]),
                    ("heat_allocation", vec![json!({ "competitor_id": "p1", "heat": 1 }), json!({ "competitor_id": "p2", "heat": 2 }), json!({ "competitor_id": "p3", "heat": 2 })]),
                    ("final_entries", vec![json!({ "competitor_id": "p1", "final": "A" }), json!({ "competitor_id": "p2", "final": "B" })]),
                    ("qual_results", vec![json!({ "competitor_id": "p1", "elapsed_seconds": 700 })]),
                ],
            ))
            .unwrap();
        let doc = |collection: &str, id: &str| plan.writes.iter().find(|w| w.collection == collection && w.id == id).map(|w| w.doc.clone()).unwrap_or_default();
        assert_eq!((&doc("stages", "final")["kind"], &doc("stages", "final")["zero_time"]), (&json!("final"), &json!("14:00")));
        assert_eq!(doc("categories", "c1--qualification--draw-2")["name"], "F21-2");
        assert_eq!(doc("competitors", "p2")["round_classes"], json!({ "qualification": "c1--qualification--draw-2", "final": "c1--final--progression-2" }));
        assert_eq!(doc("competitors", "p3")["stage_ids"], json!(["qualification"]), "in no final");
        assert_eq!(doc("competitors", "p1")["ranking"], 3);
        let typed = plan.writes.iter().find(|w| w.collection == "stage_results").unwrap();
        assert_eq!((&typed.doc["elapsed_seconds"], &typed.doc["status"]), (&json!(700), &json!("OK")));
        assert_eq!(plan.readouts[0].stage_id.as_deref(), Some("qualification"));
    }

    #[test]
    fn a_relays_members_become_entries_and_its_forks_variations() {
        let relay = |forks: Value| {
            FROM_RELAY
                .plan(&old(
                    "relay",
                    json!({ "race_date": "2025-05-10", "mass_start_time": "11:00" }),
                    vec![
                        ("categories", vec![json!({ "id": "c1", "name": "F21", "legs": 2, "leg_forks": forks })]),
                        ("teams", vec![json!({ "id": "t1", "name": "DSE 1", "club": "DSE", "category_id": "c1",
                                               "members": [{ "leg": 1, "name": "Kovács Béla", "si_card": "1000" }, { "leg": 2, "name": "Nagy Pál", "si_card": "1001" }] })]),
                    ],
                ))
                .unwrap()
        };
        let same = relay(json!([[["31", "32"], ["41", "32"]], [["31", "32"], ["41", "32"]]]));
        let courses = |plan: &Plan| plan.writes.iter().filter(|w| w.collection == "courses").map(|w| w.doc["notation"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(courses(&same), ["[A: 31 32; B: 41 32]"], "one course both legs share, to be balanced over");
        let entries: Vec<&Value> = same.writes.iter().filter(|w| w.collection == "competitors").map(|w| &w.doc).collect();
        assert_eq!((&entries[0]["last_name"], &entries[0]["first_name"], &entries[1]["team_place"]), (&json!("Kovács"), &json!("Béla"), &json!(2)));
        assert!(same.writes.iter().find(|w| w.collection == "teams").unwrap().doc.get("members").is_none());
        assert_eq!(same.schema.as_ref().unwrap().config["use_teams"], "relay");

        let apart = relay(json!([[["31"]], [["41"], ["42"]]]));
        assert_eq!(courses(&apart), ["31", "[A: 41; B: 42]"]);
        assert_eq!(apart.schema.unwrap().config["team_courses"], "own");
    }

    fn mikrosprint_source() -> Source {
        let mut documents = BTreeMap::new();
        documents.insert(
            "categories".to_owned(),
            vec![
                json!({ "id": "c1", "name": "M21",
                        "controls_qualification": ["31", "32"],
                        "controls_final": ["41", "42"] }),
                // A class that never had per-round lists: the single older one serves both.
                json!({ "id": "c2", "name": "W21", "controls": ["51", "52"] }),
                // And one with no course at all, which is what an imported entry list leaves.
                json!({ "id": "c3", "name": "N" }),
            ],
        );
        documents.insert(
            "competitors".to_owned(),
            vec![json!({ "id": "p1", "name": "Anna", "category_id": "c1", "si_card": "1000" })],
        );
        Source {
            preset: None,
            event_id: "e1".to_owned(),
            event_name: "Mikrosprint".to_owned(),
            schema: Some(EventSchemaBinding::new(
                "mikrosprint",
                "mikrosprint",
                json!({ "punishment_seconds": 45, "race_date": "2026-08-15" }),
            )),
            documents,
            readouts: vec![ReadoutRef {
                id: "r1".to_owned(),
                card_number: Some("1000".into()),
                stage_id: Some("final".to_owned()),
            }],
        }
    }

    /// The property that makes this migration safe: not one card read has to move.
    #[test]
    fn the_rounds_keep_the_names_the_cards_were_stamped_with() {
        let plan = FROM_MIKROSPRINT.plan(&mikrosprint_source()).unwrap();
        assert!(plan.readouts.is_empty(), "no read is refiled");
        let rounds: Vec<&str> = plan
            .writes
            .iter()
            .filter(|w| w.collection == "stages")
            .map(|w| w.id.as_str())
            .collect();
        assert_eq!(rounds, vec!["qualification", "final"]);
    }

    /// The card's first run is the first stage's, so which is first must not hang on a document id —
    /// `final` sorts before `qualification`.
    #[test]
    fn the_final_is_the_second_by_its_own_time() {
        let plan = FROM_MIKROSPRINT.plan(&mikrosprint_source()).unwrap();
        let zero = |id: &str| plan.writes.iter().find(|w| w.collection == "stages" && w.id == id).unwrap().doc["zero_time"].as_str().unwrap().to_owned();
        assert!(zero("qualification") < zero("final"));
    }

    /// What a wrong control cost was the event's, decided per round by the round's *name*.
    #[test]
    fn only_the_final_charges_and_it_charges_what_the_event_did() {
        let plan = FROM_MIKROSPRINT.plan(&mikrosprint_source()).unwrap();
        let round = |id: &str| {
            plan.writes
                .iter()
                .find(|w| w.collection == "stages" && w.id == id)
                .expect("that round")
        };
        assert_eq!(round("final").doc["penalty_seconds"], json!(45));
        assert_eq!(
            round("qualification").doc.get("penalty_seconds"),
            None,
            "an ordinary race, as it always was"
        );
    }

    #[test]
    fn each_class_gets_a_course_per_round_and_the_older_list_serves_both() {
        let plan = FROM_MIKROSPRINT.plan(&mikrosprint_source()).unwrap();
        let courses: Vec<&DocWrite> =
            plan.writes.iter().filter(|w| w.collection == "courses").collect();
        // Two classes with controls, two rounds each. The third class has none and gets none.
        assert_eq!(courses.len(), 4);
        let for_round = |stage: &str, class: &str| {
            courses
                .iter()
                .find(|c| c.doc["stage_id"] == json!(stage) && c.doc["category_ids"] == json!([class]))
                .map(|c| c.doc["controls"].clone())
        };
        assert_eq!(for_round("qualification", "c1"), Some(json!(["31", "32"])));
        assert_eq!(for_round("final", "c1"), Some(json!(["41", "42"])));
        // The single list, used for both rounds.
        assert_eq!(for_round("qualification", "c2"), Some(json!(["51", "52"])));
        assert_eq!(for_round("final", "c2"), Some(json!(["51", "52"])));
    }

    /// An entry names its class by id and a card read names its runner by id, so the copies
    /// keep theirs — a fresh id would detach every entry from its class in one act.
    #[test]
    fn the_classes_and_entries_come_across_keeping_their_ids() {
        let plan = FROM_MIKROSPRINT.plan(&mikrosprint_source()).unwrap();
        let entry = plan
            .writes
            .iter()
            .find(|w| w.collection == "competitors")
            .expect("the entry");
        assert_eq!(entry.id, "p1");
        assert_eq!(entry.doc["category_id"], json!("c1"));
        assert!(plan.writes.iter().any(|w| w.collection == "categories" && w.id == "c1"));
    }

    #[test]
    fn every_migration_has_its_own_id_and_lands_on_the_individual_schema() {
        let mut seen = std::collections::BTreeSet::new();
        for migration in all() {
            assert!(seen.insert(migration.id()), "two migrations called {}", migration.id());
            // Bar the ones that only touch the event itself, whatever format it is on.
            if migration.to().0 != crate::migrate::ANY_FORMAT {
                assert_eq!(migration.to(), INDIVIDUAL);
            }
            assert!(!migration.describe().is_empty());
        }
    }
}
