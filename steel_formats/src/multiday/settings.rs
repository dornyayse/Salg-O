//! What changing an individual competition's settings would do to what it already holds.
//!
//! The settings page asks the host, the host asks this, and the answer is listed for the
//! organiser to confirm before anything is saved. A change never deletes anything: these are
//! the things that would *work differently* afterwards.

use serde_json::{Map, Value, json};

use crate::helpers::{text, trimmed};
use crate::{Request, SettingConsequence};

pub fn consequences(
    request: &Request<'_>,
    proposed: &Map<String, Value>,
    rounds: &Map<String, Value>,
) -> Vec<SettingConsequence> {
    let mut out = Vec::new();
    registers(request, proposed, &mut out);
    untying(request, proposed, rounds, &mut out);
    moved_or_gone(request, rounds, &mut out);
    out
}

/// A stage taken away (`null`), or put on another day or zero time, with cards already read in it.
fn moved_or_gone(request: &Request<'_>, rounds: &Map<String, Value>, out: &mut Vec<SettingConsequence>) {
    for stage in super::stage::in_run_order(request.data.get("stages")) {
        let id = crate::helpers::field(stage, "id");
        let Some(patch) = rounds.get(&id) else { continue };
        let moved = ["date", "zero_time"].iter().any(|key| patch.get(key).is_some_and(|to| text(to).trim() != trimmed(stage, key)));
        if !patch.is_null() && !moved {
            continue;
        }
        let count = request.readouts.iter().filter(|r| crate::helpers::field(r, "stage_id") == id).count();
        if count == 0 && !patch.is_null() {
            continue;
        }
        let message = if count == 0 {
            "{stage} is removed. Nobody's card has been read in it."
        } else if patch.is_null() {
            "{stage} goes, and its results with it. The {count} cards read in it are kept, but nothing scores them until \
             they are filed under another stage."
        } else {
            "{stage} is on another day or zero time: the results of the {count} cards read in it are worked out again."
        };
        out.push(SettingConsequence {
            key: "stages".into(),
            message: message.into(),
            values: [("stage".to_owned(), json!(trimmed(stage, "name"))), ("count".to_owned(), json!(count))].into_iter().collect(),
        });
    }
}

/// Cards no longer tied to runners: the reads only the card number gave a runner lose them,
/// and with them their results, until somebody says whose they are.
fn untying(
    request: &Request<'_>,
    proposed: &Map<String, Value>,
    rounds: &Map<String, Value>,
    out: &mut Vec<SettingConsequence>,
) {
    let off = |v: Option<&Value>| matches!(v, Some(Value::Bool(false))) || v.map(text).as_deref() == Some("false");
    let blank = |v: &&Value| !v.is_null() && !text(v).trim().is_empty();
    let after_for_all = proposed.get("cards_tied").or_else(|| request.config.get("cards_tied"));
    let stages = request.data.get("stages");
    // A round's answer as it would be: its own if it is to have one, else the competition's.
    let untied_after = |stage_id: &str| {
        let own = match rounds.get(stage_id).and_then(|patch| patch.get("cards_tied")) {
            Some(given) => Some(given),
            None => stages.iter().find(|s| crate::helpers::field(s, "id") == stage_id).and_then(|s| s.get("cards_tied")),
        };
        off(own.filter(blank).or(after_for_all))
    };
    let unties = |stage_id: &str| crate::helpers::cards_tied_in(request, stage_id) && untied_after(stage_id);
    let held: std::collections::HashSet<String> = request
        .data
        .get("competitors")
        .iter()
        .map(|c| trimmed(c, "si_card"))
        .filter(|card| !card.is_empty())
        .collect();
    let by_number = request
        .readouts
        .iter()
        .filter(|r| matches!(crate::helpers::whose(r), crate::helpers::Whose::ByCard))
        .filter(|r| held.contains(trimmed(r, "card_number").as_str()))
        .filter(|r| unties(&crate::helpers::field(r, "stage_id")))
        .count();
    if by_number == 0 {
        return;
    }
    out.push(SettingConsequence {
        key: "cards_tied".into(),
        message: "{count} card reads have their runner only from the card number. They will wait \
                  for somebody to say whose run they were, and have no result until then; tying \
                  cards again gives them back."
            .into(),
        values: [("count".to_owned(), json!(by_number))].into_iter().collect(),
    });
}

/// The register names in a `registers` answer; `None` when it is absent, which is every one.
/// The host writes the event's current answer out in full before asking.
fn chosen(config: &Map<String, Value>) -> Option<Vec<String>> {
    Some(config.get("registers")?.as_array()?.iter().map(text).collect())
}

/// A register no longer used: the entries linked to it keep the link and their details, but
/// nobody can search it, fill from it, or have exports name clubs from it.
fn registers(request: &Request<'_>, proposed: &Map<String, Value>, out: &mut Vec<SettingConsequence>) {
    let (Some(before), Some(after)) = (chosen(request.config), chosen(proposed)) else { return };
    let dropped: Vec<&String> = before.iter().filter(|s| !after.contains(s)).collect();
    if dropped.is_empty() {
        return;
    }
    let linked = request
        .data
        .get("competitors")
        .iter()
        .filter(|c| !trimmed(c, "register_id").is_empty() || !trimmed(c, "club_id").is_empty())
        .count();
    let names = dropped.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
    out.push(SettingConsequence {
        key: "registers".into(),
        message: "{sources} will no longer be used: entries cannot be searched in it or filled from \
                  it, and the IOF exports name clubs as the entries do. {count} entries linked to a \
                  register keep their link and details."
            .into(),
        values: [("sources".to_owned(), json!(names)), ("count".to_owned(), json!(linked))]
            .into_iter()
            .collect(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(now: Option<Value>, then: Value, competitors: Vec<Value>) -> Vec<SettingConsequence> {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let mut config = Map::new();
        if let Some(now) = now {
            config.insert("registers".into(), now);
        }
        let proposed: Map<String, Value> = [("registers".to_owned(), then)].into_iter().collect();
        let input = Value::Null;
        let mut data = crate::Collections::new();
        data.insert("competitors", competitors);
        let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &[] };
        consequences(&request, &proposed, &Map::new())
    }

    #[test]
    fn dropping_a_register_says_how_many_entries_are_linked() {
        let found = run(
            Some(json!(["MTFSZ"])),
            json!([]),
            vec![json!({ "register_id": "10254" }), json!({ "club_id": "77" }), json!({ "name": "x" })],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].values["sources"], json!("MTFSZ"));
        assert_eq!(found[0].values["count"], json!(2));
    }

    #[test]
    fn untying_cards_counts_the_reads_only_their_number_placed() {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let config = Map::new();
        let proposed: Map<String, Value> = [("cards_tied".to_owned(), json!(false))].into_iter().collect();
        let input = Value::Null;
        let mut data = crate::Collections::new();
        data.insert("competitors", vec![json!({ "id": "p1", "si_card": "1000" })]);
        let readouts = vec![
            json!({ "card_number": "1000" }),
            json!({ "card_number": "1000", "competitor_id": "p1" }),
            json!({ "card_number": "2000" }),
        ];
        let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &readouts };
        let found = consequences(&request, &proposed, &Map::new());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].values["count"], json!(1), "only the one its number placed");
    }

    #[test]
    fn a_stage_moved_or_removed_says_how_many_cards_were_read_in_it() {
        let event = crate::EventRef { id: "e".into(), name: "e".into(), slug: "e".into(), schema: None };
        let (config, input) = (Map::new(), Value::Null);
        let mut data = crate::Collections::new();
        data.insert("stages", vec![json!({ "id": "a", "name": "1. nap", "zero_time": "10:00" }), json!({ "id": "b", "name": "2. nap", "zero_time": "10:00" })]);
        let readouts = vec![json!({ "stage_id": "a", "card_number": "1" })];
        let request = Request { event: &event, config: &config, input: &input, data: &data, readouts: &readouts };
        let said = |rounds: Value| consequences(&request, &Map::new(), rounds.as_object().unwrap());
        assert!(said(json!({ "a": { "zero_time": "10:00", "name": "x" } })).is_empty(), "nothing moved");
        assert!(said(json!({ "b": { "zero_time": "11:00" } })).is_empty(), "nobody has run it");
        assert!(said(json!({ "b": null }))[0].message.contains("Nobody"));
        let moved = said(json!({ "a": { "zero_time": "11:00" } }));
        assert_eq!((moved.len(), &moved[0].values["count"], &moved[0].values["stage"]), (1, &json!(1), &json!("1. nap")));
        assert!(said(json!({ "a": null }))[0].message.contains("goes"));
    }

    #[test]
    fn keeping_or_adding_registers_has_no_consequence() {
        assert!(run(Some(json!(["MTFSZ"])), json!(["MTFSZ"]), vec![]).is_empty());
        assert!(run(Some(json!([])), json!(["MTFSZ"]), vec![]).is_empty());
    }
}
