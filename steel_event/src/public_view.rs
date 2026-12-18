//! What leaves the server for somebody who is not signed in.
//!
//! An event made public is readable by anyone with the link, and the thing being read is
//! a list of named people. A results row is a name, a club and a time — which is what a
//! race has always pinned to a board — but the document that row is computed from also
//! holds the card number, whatever the entry system sent, and whatever a plugin decided
//! to keep beside it. So the public read routes never return documents; they return
//! documents put through here first.
//!
//! **A whitelist, never a blacklist.** The bundle names the keys that may be published
//! and everything else is dropped, so a field added to a collection next season cannot
//! publish itself by nobody having remembered to exclude it. That is the whole reason
//! this is a module and not three lines in a handler: the failure mode of the other
//! direction is silent, and it is somebody's home address on a results page.

use serde_json::{Map, Value};

/// One document reduced to the keys its collection publishes.
///
/// `id` survives whether or not it was listed: a row nothing can be keyed by is a row
/// nothing can render, and an id is what the plugin's own screens join on. It is not
/// personal data — it is the name of a slot in a namespace this caller already knows,
/// since they asked for the collection by name.
pub fn public_document(doc: &Value, fields: &[String]) -> Value {
    match doc {
        Value::Object(map) => {
            let mut out = Map::new();
            if let Some(id) = map.get("id") {
                out.insert("id".to_owned(), id.clone());
            }
            for key in fields {
                if let Some(value) = map.get(key) {
                    out.insert(key.clone(), value.clone());
                }
            }
            Value::Object(out)
        }
        // A collection whose documents are not objects has nothing to filter and no way
        // to say what part of it was meant to be public, so it publishes nothing.
        _ => Value::Null,
    }
}

/// Every object in `value`, at any depth, reduced to `fields`.
///
/// For what a plugin *function* returns, which is a shape of its own choosing: a results
/// function returns classes containing rows containing splits, and a filter that looked
/// only at the outermost object would hand back whole competitor documents one level
/// down. Arrays are walked; scalars pass through, since a string is already the value of
/// a key that survived the check above it.
///
/// `id` is **not** granted the exemption it gets in [`public_document`]: the ids in a
/// computed result are whatever the plugin put there, and this filter has no collection
/// to say they name a document the caller may already ask for. A function that wants
/// them lists them.
pub fn public_json(value: &Value, fields: &[String]) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                if fields.iter().any(|f| f == key) {
                    out.insert(key.clone(), public_json(child, fields));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| public_json(item, fields)).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_document_keeps_only_what_was_published() {
        let doc = json!({
            "id": "c1",
            "name": "Anna Kovács",
            "club": "DSE",
            "si_card": "8012345",
            "phone": "+36 30 000 0000",
        });
        let out = public_document(&doc, &fields(&["name", "club"]));
        assert_eq!(out, json!({ "id": "c1", "name": "Anna Kovács", "club": "DSE" }));
    }

    #[test]
    fn a_key_nobody_listed_does_not_survive_being_added_later() {
        // The point of the whitelist: next season's field is absent from the published
        // document without anybody having to notice it was added.
        let doc = json!({ "id": "c1", "name": "Anna", "date_of_birth": "1975-04-02" });
        let out = public_document(&doc, &fields(&["name"]));
        assert_eq!(out, json!({ "id": "c1", "name": "Anna" }));
    }

    #[test]
    fn an_id_survives_without_being_listed() {
        let doc = json!({ "id": "c1", "name": "Anna" });
        assert_eq!(public_document(&doc, &fields(&[])), json!({ "id": "c1" }));
    }

    #[test]
    fn a_document_that_is_not_an_object_publishes_nothing() {
        assert_eq!(public_document(&json!("just a string"), &fields(&["name"])), Value::Null);
        assert_eq!(public_document(&json!([1, 2, 3]), &fields(&["name"])), Value::Null);
    }

    #[test]
    fn a_function_result_is_filtered_at_every_depth() {
        let result = json!({
            "classes": [{ "name": "M60", "secret": "no" }],
            "rows": [{
                "name": "Anna",
                "place": 1,
                "si_card": "8012345",
                "splits": [{ "control": "31", "seconds": 62, "si_card": "8012345" }],
            }],
            "internal_notes": "not for the public",
        });
        let out = public_json(
            &result,
            &fields(&["classes", "rows", "name", "place", "splits", "control", "seconds"]),
        );
        assert_eq!(
            out,
            json!({
                "classes": [{ "name": "M60" }],
                "rows": [{
                    "name": "Anna",
                    "place": 1,
                    "splits": [{ "control": "31", "seconds": 62 }],
                }],
            })
        );
    }

    #[test]
    fn nesting_cannot_smuggle_a_field_past_the_filter() {
        // A plugin returning a whole competitor document under a published key still
        // publishes only the published keys of it.
        let result = json!({ "rows": [{ "competitor": { "name": "Anna", "phone": "+36" } }] });
        let out = public_json(&result, &fields(&["rows", "competitor", "name"]));
        assert_eq!(out, json!({ "rows": [{ "competitor": { "name": "Anna" } }] }));
    }

    #[test]
    fn scalars_and_empty_lists_pass_through_untouched() {
        let result = json!({ "rows": [], "generated_at": "2026-08-11T10:00:00Z" });
        let out = public_json(&result, &fields(&["rows", "generated_at"]));
        assert_eq!(out, result);
    }
}
