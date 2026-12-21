//! Working out again only what a change touched.
//!
//! A card read changes one runner's result, and with it the places of one class — not the
//! other eleven. A format that can say which part of its answer a document feeds can keep the
//! rest of the previous answer. This module is the part of that which does not depend on what
//! the parts are: comparing two requests and collecting the **groups** the changed documents
//! belong to. What a group is — a class, a team, a leg — is the format's [`Scoping`], so a
//! competition whose results hang together differently (a team's result moving when any of its
//! members' does) is a different rule over the same comparison. `docs/PERFORMANCE.md`.

use std::any::Any;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use serde_json::Value;

use crate::Request;
use crate::helpers::field;

/// What a format kept from working something out, handed back to it next time. Opaque to the
/// host, which only keeps it beside the data it was worked out from.
pub type Memo = Arc<dyn Any + Send + Sync>;

/// Past this many changed documents a comparison costs more than it saves, and the answer is
/// worked out whole.
const MOST_CHANGES: usize = 64;

/// What moved between two requests, as far as a format's answer is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dirty {
    /// Something every part depends on: work it all out again.
    All,
    /// Only these groups; an empty set means nothing the answer reads.
    Groups(BTreeSet<String>),
}

impl Dirty {
    /// Whether `group` has to be worked out again.
    pub fn touches(&self, group: &str) -> bool {
        match self {
            Dirty::All => true,
            Dirty::Groups(groups) => groups.contains(group),
        }
    }
}

/// A format's rule for which groups a document feeds.
///
/// Asked about each changed document twice — as it was, against the previous request, and as
/// it is, against the current one — so a runner moved from one class to another touches both.
pub trait Scoping {
    /// Collections whose documents this rule can place in groups. A change to any other
    /// collection the answer reads (courses, rounds, settings) touches everything.
    fn scoped(&self) -> &[&str];

    /// Collections the answer does not read at all: a change there touches nothing.
    fn unread(&self) -> &[&str] {
        &[]
    }

    /// The groups a document of `collection` feeds, as `request` has it; `None` when it
    /// cannot be placed, which touches everything.
    fn groups_of(&self, collection: &str, doc: &Value, request: &Request<'_>) -> Option<Vec<String>>;

    /// The groups a card read feeds, likewise.
    fn groups_of_read(&self, read: &Value, request: &Request<'_>) -> Option<Vec<String>>;

    /// Whether a change to a document of `collection` — as it was and as it is, either absent
    /// where it was made or deleted — is one the answer cannot tell from no change at all, so
    /// it touches nothing. For a collection whose documents say more than the answer reads.
    fn unmoved(&self, _collection: &str, _before: Option<&Value>, _after: Option<&Value>) -> bool {
        false
    }
}

/// What moved from `previous` to `current`, by `scoping`'s groups.
///
/// The host hands a format the same shared collection when nothing in it was written, so an
/// unchanged collection costs a pointer comparison; a changed one is compared document by
/// document, by `id`. The caller has already established that the event and its settings are
/// the same — they are compared here as well, because getting that wrong is a wrong result.
pub fn dirty(previous: &Request<'_>, current: &Request<'_>, scoping: &dyn Scoping) -> Dirty {
    if previous.event != current.event || previous.config != current.config || previous.input != current.input {
        return Dirty::All;
    }
    let mut groups = BTreeSet::new();
    let mut changes = 0usize;
    let mut names: BTreeSet<&str> = previous.data.names().collect();
    names.extend(current.data.names());
    for name in names {
        if same_docs(previous.data.shared(name), current.data.shared(name)) || scoping.unread().contains(&name) {
            continue;
        }
        if !scoping.scoped().contains(&name) {
            return Dirty::All;
        }
        let Some(changed) = changed_docs(previous.data.get(name), current.data.get(name)) else {
            return Dirty::All;
        };
        changes += changed.len();
        if changes > MOST_CHANGES {
            return Dirty::All;
        }
        for (before, after) in changed {
            if scoping.unmoved(name, before, after) {
                continue;
            }
            for (doc, request) in [(before, previous), (after, current)] {
                let Some(doc) = doc else { continue };
                match scoping.groups_of(name, doc, request) {
                    Some(found) => groups.extend(found),
                    None => return Dirty::All,
                }
            }
        }
    }
    let reads_same = std::ptr::eq(previous.readouts.as_ptr(), current.readouts.as_ptr())
        && previous.readouts.len() == current.readouts.len();
    if !reads_same {
        let Some(changed) = changed_docs(previous.readouts, current.readouts) else {
            return Dirty::All;
        };
        if changes + changed.len() > MOST_CHANGES {
            return Dirty::All;
        }
        for (before, after) in changed {
            for (read, request) in [(before, previous), (after, current)] {
                let Some(read) = read else { continue };
                match scoping.groups_of_read(read, request) {
                    Some(found) => groups.extend(found),
                    None => return Dirty::All,
                }
            }
        }
    }
    Dirty::Groups(groups)
}

fn same_docs(a: Option<&Arc<Vec<Value>>>, b: Option<&Arc<Vec<Value>>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Each document that differs, as it was and as it is; `None` when one carries no `id`.
fn changed_docs<'a>(before: &'a [Value], after: &'a [Value]) -> Option<Vec<(Option<&'a Value>, Option<&'a Value>)>> {
    let mut was: HashMap<String, &Value> = HashMap::with_capacity(before.len());
    for doc in before {
        let id = field(doc, "id");
        if id.is_empty() {
            return None;
        }
        was.insert(id, doc);
    }
    let mut changed = Vec::new();
    for doc in after {
        let id = field(doc, "id");
        if id.is_empty() {
            return None;
        }
        match was.remove(&id) {
            Some(old) if old == doc => {}
            old => changed.push((old, Some(doc))),
        }
    }
    changed.extend(was.into_values().map(|old| (Some(old), None)));
    Some(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Collections, EventRef};
    use serde_json::json;

    struct ByClass;
    impl Scoping for ByClass {
        fn scoped(&self) -> &[&str] {
            &["competitors"]
        }
        fn unread(&self) -> &[&str] {
            &["notes"]
        }
        fn groups_of(&self, _: &str, doc: &Value, _: &Request<'_>) -> Option<Vec<String>> {
            Some(vec![field(doc, "class")])
        }
        fn groups_of_read(&self, read: &Value, _: &Request<'_>) -> Option<Vec<String>> {
            Some(vec![field(read, "class")])
        }
    }

    fn with<'a>(event: &'a EventRef, config: &'a serde_json::Map<String, Value>, data: &'a Collections, reads: &'a [Value]) -> Request<'a> {
        Request { event, config, input: &Value::Null, data, readouts: reads }
    }

    #[test]
    fn a_moved_runner_touches_both_classes_and_nothing_else_does() {
        let event = EventRef::default();
        let config = serde_json::Map::new();
        let mut before = Collections::new();
        before.insert("competitors", vec![json!({"id": "a", "class": "M21"}), json!({"id": "b", "class": "W21"})]);
        before.insert("notes", vec![]);
        let mut after = Collections::new();
        after.insert("competitors", vec![json!({"id": "a", "class": "M35"}), json!({"id": "b", "class": "W21"})]);
        after.insert("notes", vec![json!({"id": "n"})]);
        let reads: Vec<Value> = vec![];
        let got = dirty(&with(&event, &config, &before, &reads), &with(&event, &config, &after, &reads), &ByClass);
        assert_eq!(got, Dirty::Groups(["M21".to_owned(), "M35".to_owned()].into()));
    }

    #[test]
    fn a_collection_it_cannot_place_touches_everything() {
        let event = EventRef::default();
        let config = serde_json::Map::new();
        let mut before = Collections::new();
        before.insert("courses", vec![]);
        let mut after = Collections::new();
        after.insert("courses", vec![json!({"id": "c"})]);
        let reads: Vec<Value> = vec![];
        let got = dirty(&with(&event, &config, &before, &reads), &with(&event, &config, &after, &reads), &ByClass);
        assert_eq!(got, Dirty::All);
    }

    #[test]
    fn a_new_read_touches_its_class() {
        let event = EventRef::default();
        let config = serde_json::Map::new();
        let data = Collections::new();
        let old: Vec<Value> = vec![json!({"id": "r1", "class": "M21"})];
        let new: Vec<Value> = vec![json!({"id": "r1", "class": "M21"}), json!({"id": "r2", "class": "W21"})];
        let got = dirty(&with(&event, &config, &data, &old), &with(&event, &config, &data, &new), &ByClass);
        assert_eq!(got, Dirty::Groups(["W21".to_owned()].into()));
    }
}
