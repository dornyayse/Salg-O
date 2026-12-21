//! **A large board, a class at a time.**
//!
//! A function that answers with a board — `{ classes: [{ id, slug }], rows: [{ class_id,
//! competitor_id }] }` — says so (`FunctionSpec::by_class`), and whoever calls it for somebody
//! may then hand a large answer out one class at a time: the table is worked out once per
//! change, whole, and what each spectator is sent is the class on their screen. Ten thousand
//! rows to every phone on every card read is what a results page of a large race was.
//!
//! Pure, and used by both callers of a format — the server (`steel_event::format_host`) and
//! the page (`steel_formats_wasm`) — so a board narrows the same way wherever it is worked out.

use serde_json::{Map, Value};

/// The largest board handed out whole: a spectator of a race this size reads all of it, and a
/// class at a time would be a request for every class they look at.
pub const WHOLE_UP_TO: usize = 600;

/// What a caller says to choose the class: its id or its name for links, or a runner of it.
pub const CHOOSING: [&str; 2] = ["class", "competitor"];

/// `input` without what only chooses the class — the question whose answer is the whole board,
/// which is the one worked out and kept.
pub fn whole_input(input: &Value) -> Value {
    match input {
        Value::Object(map) => Value::Object(map.iter().filter(|(k, _)| !CHOOSING.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()),
        other => other.clone(),
    }
}

/// Whether `token`, from a slip's link, names the runner `id` — `runnerMatches` in the page's
/// `lib/runnerLink.ts`, which makes the tokens: the whole id, the head of a long one (eight
/// characters at least), or `~` and its FNV-1a hash.
fn names_runner(token: &str, id: &str) -> bool {
    if let Some(hash) = token.strip_prefix('~') {
        let mut h: u32 = 0x811c_9dc5;
        for unit in id.encode_utf16() {
            h ^= u32::from(unit);
            h = h.wrapping_mul(0x0100_0193);
        }
        return format!("{h:08x}") == hash;
    }
    id == token || (token.len() >= 8 && id.starts_with(token))
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// `whole` as `input` asked for it: all of it where the caller did not say it reads a class at
/// a time (no `class` in the question — a printed sheet, a hall's screen, which are of
/// everybody), while it is small, or for a competition between
/// teams (whose table is made of every class's rows); else one class's rows, with
/// `only_class` saying which — the class asked for, the class of the runner asked for, or
/// the first there is anything of.
pub fn narrow(input: &Value, whole: &Value) -> Value {
    let Some(rows) = whole.get("rows").and_then(Value::as_array) else { return whole.clone() };
    let teams = whole.get("teams").and_then(Value::as_array).is_some_and(|t| !t.is_empty());
    let by_class = input.as_object().is_some_and(|o| o.contains_key("class"));
    if !by_class || rows.len() <= WHOLE_UP_TO || teams {
        return whole.clone();
    }
    let class_of = |row: &Value| text(row.get("class_id"));
    let classes = whole.get("classes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let asked = text(input.get("class"));
    let runner = text(input.get("competitor"));
    let named = (!asked.is_empty())
        .then(|| {
            classes
                .iter()
                .find(|c| text(c.get("id")) == asked || text(c.get("slug")).eq_ignore_ascii_case(&asked))
                .map(|c| text(c.get("id")))
        })
        .flatten();
    let theirs = || {
        (!runner.is_empty())
            .then(|| rows.iter().find(|r| names_runner(&runner, &text(r.get("competitor_id")))).map(class_of))
            .flatten()
    };
    let first = || {
        classes.iter().map(|c| text(c.get("id"))).find(|id| rows.iter().any(|r| class_of(r) == *id)).or_else(|| rows.first().map(class_of))
    };
    let Some(only) = named.or_else(theirs).or_else(first) else { return whole.clone() };
    let mut out = Map::new();
    for (key, value) in whole.as_object().into_iter().flatten() {
        match key.as_str() {
            "rows" => {
                // Compared as it is held: making a string of every row's class to compare it
                // was most of what cutting a class out cost.
                let theirs = |row: &&Value| match row.get("class_id") {
                    Some(Value::String(class)) => class.trim() == only,
                    other => text(other) == only,
                };
                out.insert(key.clone(), Value::Array(rows.iter().filter(theirs).cloned().collect()));
            }
            _ => {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out.insert("only_class".into(), Value::String(only));
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn board(per_class: usize) -> Value {
        let classes = ["a", "b", "c"];
        let rows: Vec<Value> = classes
            .iter()
            .flat_map(|c| (0..per_class).map(move |n| json!({ "class_id": c, "competitor_id": format!("{c}{n:04}-rest"), "place": n + 1 })))
            .collect();
        json!({
            "stage": "stage_results",
            "classes": [{ "id": "a", "slug": "F21" }, { "id": "b", "slug": "N21" }, { "id": "c", "slug": "F40" }],
            "rows": rows,
        })
    }

    #[test]
    fn a_small_board_is_handed_out_whole() {
        let whole = board(100);
        assert_eq!(narrow(&json!({ "stage": "stage_results", "class": "b" }), &whole), whole);
    }

    #[test]
    fn a_large_board_is_one_class_and_says_which() {
        let whole = board(300);
        let of = |input: Value| {
            let out = narrow(&input, &whole);
            let rows = out["rows"].as_array().unwrap();
            assert!(rows.iter().all(|r| r["class_id"] == out["only_class"]), "one class's rows only");
            assert_eq!(out["classes"], whole["classes"], "every class is still offered");
            (out["only_class"].as_str().unwrap().to_owned(), rows.len())
        };
        assert_eq!(narrow(&json!({ "stage": "stage_results" }), &whole), whole, "a sheet of everybody is of everybody");
        assert_eq!(of(json!({ "class": "" })), ("a".into(), 300), "no class chosen yet: the first");
        assert_eq!(of(json!({ "class": "b" })), ("b".into(), 300), "by id");
        assert_eq!(of(json!({ "class": "f40" })), ("c".into(), 300), "by its name for links, whatever the case");
        assert_eq!(of(json!({ "class": "", "competitor": "c0007-re" })), ("c".into(), 300), "the class of the runner a slip links to");
        assert_eq!(of(json!({ "class": "", "competitor": "c0007" })), ("a".into(), 300), "too short a head names nobody");
        assert_eq!(of(json!({ "class": "b", "competitor": "c0007-re" })), ("b".into(), 300), "a class chosen by hand wins");
        assert_eq!(of(json!({ "class": "gone" })), ("a".into(), 300), "a class there is none of: the first");
    }

    /// The page's own hash of an id (`fnv1a` in `lib/runnerLink.ts`), value for value.
    #[test]
    fn a_hashed_link_names_its_runner() {
        assert!(names_runner("~e40c292c", "a"));
        assert!(!names_runner("~e40c292c", "b"));
    }

    #[test]
    fn a_team_competition_is_never_narrowed() {
        let mut whole = board(300);
        whole["teams"] = json!([{ "class_id": "a", "name": "Team" }]);
        assert_eq!(narrow(&json!({ "class": "b" }), &whole), whole);
    }

    #[test]
    fn choosing_a_class_is_not_part_of_the_question_kept() {
        assert_eq!(
            whole_input(&json!({ "stage": "stage_results", "stage_id": "s1", "class": "b", "competitor": "x" })),
            json!({ "stage": "stage_results", "stage_id": "s1" })
        );
    }
}
