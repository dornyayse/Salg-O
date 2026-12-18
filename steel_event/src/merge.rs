//! What to do when two people changed the same competitor.
//!
//! A master applies changes one at a time, so nothing is ever *written* concurrently — which
//! does not make concurrent editing go away: the start tent opened a competitor, registration
//! opened the same one, both pressed save. Without this the second save wins in full and quietly
//! takes the first person's edit with it: no error, no warning, just a start time that was
//! entered and is not there.
//!
//! **Three-way, at field granularity.** A change carries the document *as the submitter last saw
//! it* — the base — so the question stops being "who was last":
//!
//! * a field only the submitter touched → take theirs;
//! * a field only the master's copy moved on in → keep it;
//! * both moved it to the same value → agreement, not a conflict;
//! * both moved it differently → a **conflict**, and a person says which.
//!
//! Fields rather than whole documents because that is the shape of real collisions — one fixes
//! the name, the other assigns a start time — and a rule calling that a conflict would have
//! people clicking through a dialogue all day and not reading it. Not deeper than the top level
//! either: a nested merge has to guess what a list means (are two punches added to an array the
//! same punch?), while a top-level field is something a form has a box for, so "you both changed
//! the finish time" is a sentence an operator can act on.
//!
//! **No base, no merge.** A change submitted without one is applied as it stands — last-write-
//! wins for that change, honestly labelled as such, see [`Merge::Unchecked`].

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The fields that never take part in a merge.
///
/// `id` is assigned by the host and is the same on all three sides by construction;
/// letting it participate would turn a re-sent document into a conflict about its own
/// identity.
const IGNORED: &[&str] = &["id"];

/// What a three-way comparison concluded.
#[derive(Debug, Clone, PartialEq)]
pub enum Merge {
    /// Nothing moved underneath the submitter: apply what they sent.
    Clean(Value),
    /// Both sides moved, on different fields. The result carries both.
    Merged {
        doc: Value,
        /// The fields taken from the master's copy — what the submitter did not know
        /// about and is now getting.
        kept: Vec<String>,
        /// The fields taken from the submission.
        applied: Vec<String>,
    },
    /// Both sides changed the same field differently. Nothing is written.
    Conflict(ConflictReport),
    /// The submission carried no base, so there was nothing to compare against and it is
    /// applied whole. Named rather than folded into [`Clean`] so the difference is
    /// visible on the receipt: this one *may* have overwritten somebody.
    Unchecked(Value),
}

/// Both sides of a disagreement, kept so a person can settle it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConflictReport {
    /// The fields both sides changed differently. What the question is *about*.
    pub fields: Vec<String>,
    /// The document as the submitter last saw it.
    pub base: Value,
    /// The document on the master now.
    pub current: Value,
    /// What the submitter asked for.
    pub proposed: Value,
    /// The merge of everything that was *not* in dispute, with the master's values for
    /// the fields that are. Offering it means resolving usually costs one decision
    /// rather than retyping the document.
    pub merged: Value,
}

impl ConflictReport {
    /// The disagreement as a sentence, for a receipt and a log line.
    pub fn describe(&self) -> String {
        format!(
            "changed at the same time as somebody else: {}",
            self.fields.join(", ")
        )
    }
}

/// Compares base, current and proposed and says what should happen.
///
/// `base` is `None` when the submitter did not say what they were working from.
pub fn three_way(base: Option<&Value>, current: Option<&Value>, proposed: &Value) -> Merge {
    let Some(base) = base else {
        return Merge::Unchecked(proposed.clone());
    };
    let Some(current) = current else {
        // The document was deleted while this change was in flight. Recreating it from a
        // submission that was an edit is the honest reading — the submitter wanted this
        // competitor to exist with these values — and the alternative, silently doing
        // nothing, loses the change with nothing to show for it.
        return Merge::Clean(proposed.clone());
    };
    if current == base {
        return Merge::Clean(proposed.clone());
    }

    let (Some(base_obj), Some(current_obj), Some(proposed_obj)) =
        (base.as_object(), current.as_object(), proposed.as_object())
    else {
        // Not all objects: there are no fields to reason about, so the only honest
        // answers are "they agree" or "a person decides".
        return if current == proposed {
            Merge::Clean(proposed.clone())
        } else {
            Merge::Conflict(ConflictReport {
                fields: Vec::new(),
                base: base.clone(),
                current: current.clone(),
                proposed: proposed.clone(),
                merged: current.clone(),
            })
        };
    };

    let mut merged = Map::new();
    let mut kept = Vec::new();
    let mut applied = Vec::new();
    let mut fields = Vec::new();

    let mut keys: Vec<&String> = base_obj
        .keys()
        .chain(current_obj.keys())
        .chain(proposed_obj.keys())
        .collect();
    keys.sort_unstable();
    keys.dedup();

    for key in keys {
        if IGNORED.contains(&key.as_str()) {
            if let Some(value) = current_obj.get(key).or_else(|| proposed_obj.get(key)) {
                merged.insert(key.clone(), value.clone());
            }
            continue;
        }

        let was = base_obj.get(key);
        let theirs = current_obj.get(key);
        let mine = proposed_obj.get(key);

        let they_moved = theirs != was;
        let i_moved = mine != was;

        let take = match (they_moved, i_moved) {
            // Nobody touched it, or only the master's copy did: its value stands.
            (_, false) => theirs,
            // Only the submitter touched it.
            (false, true) => {
                applied.push(key.clone());
                mine
            }
            // Both did. Agreeing is not a conflict — two people typing the same
            // correction is the commonest way this happens at a registration desk.
            (true, true) if theirs == mine => mine,
            (true, true) => {
                fields.push(key.clone());
                // The master's value goes into the offered merge, so accepting it is
                // "keep what is there" and needs no retyping.
                theirs
            }
        };
        if they_moved && !i_moved {
            kept.push(key.clone());
        }
        if let Some(value) = take {
            merged.insert(key.clone(), value.clone());
        }
    }

    let merged = Value::Object(merged);
    if !fields.is_empty() {
        return Merge::Conflict(ConflictReport {
            fields,
            base: base.clone(),
            current: current.clone(),
            proposed: proposed.clone(),
            merged,
        });
    }
    Merge::Merged { doc: merged, kept, applied }
}

/// Whether a delete may go ahead: the document has to be the one the submitter saw.
///
/// Deleting is not mergeable — half a deletion is not a thing — so the only question is
/// whether anybody has touched the document since. If they have, somebody has to decide
/// whether the edit or the deletion was the right call.
pub fn delete_is_safe(base: Option<&Value>, current: Option<&Value>) -> Result<(), ConflictReport> {
    let (Some(base), Some(current)) = (base, current) else {
        // No base to check against, or nothing left to delete: either way there is
        // nothing here to disagree about.
        return Ok(());
    };
    if base == current {
        return Ok(());
    }
    let fields = match (base.as_object(), current.as_object()) {
        (Some(b), Some(c)) => {
            let mut keys: Vec<String> = b
                .keys()
                .chain(c.keys())
                .filter(|k| !IGNORED.contains(&k.as_str()))
                .filter(|k| b.get(*k) != c.get(*k))
                .cloned()
                .collect();
            keys.sort_unstable();
            keys.dedup();
            keys
        }
        _ => Vec::new(),
    };
    Err(ConflictReport {
        fields,
        base: base.clone(),
        current: current.clone(),
        proposed: Value::Null,
        // Keeping the document is the outcome that loses no data, so it is what a
        // conflicted deletion offers.
        merged: current.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn competitor(name: &str, start: Option<&str>, club: &str) -> Value {
        let mut doc = json!({ "id": "c-1", "name": name, "club": club });
        if let Some(start) = start {
            doc["start_time"] = json!(start);
        }
        doc
    }

    #[test]
    fn an_untouched_document_takes_the_change_as_it_stands() {
        let base = competitor("Anna", None, "TTE");
        let proposed = competitor("Anna Kovács", None, "TTE");
        assert_eq!(
            three_way(Some(&base), Some(&base), &proposed),
            Merge::Clean(proposed)
        );
    }

    #[test]
    fn two_people_editing_different_things_both_get_their_edit() {
        let base = competitor("Anna", None, "TTE");
        // Registration fixed the name...
        let current = competitor("Anna Kovács", None, "TTE");
        // ...while the start tent, looking at the old copy, set a start time.
        let mut proposed = base.clone();
        proposed["start_time"] = json!("10:04");

        let Merge::Merged { doc, kept, applied } = three_way(Some(&base), Some(&current), &proposed)
        else {
            panic!("editing different fields is not a conflict");
        };
        assert_eq!(doc["name"], "Anna Kovács", "the name correction survived");
        assert_eq!(doc["start_time"], "10:04", "and so did the start time");
        assert_eq!(kept, ["name"]);
        assert_eq!(applied, ["start_time"]);
    }

    #[test]
    fn the_same_field_changed_differently_is_a_conflict_nobody_writes() {
        let base = competitor("Anna", Some("10:00"), "TTE");
        let current = competitor("Anna", Some("10:04"), "TTE");
        let proposed = competitor("Anna", Some("10:06"), "TTE");

        let Merge::Conflict(report) = three_way(Some(&base), Some(&current), &proposed) else {
            panic!("two different start times is exactly the case a person must settle");
        };
        assert_eq!(report.fields, ["start_time"]);
        // What is offered keeps the master's value, so accepting costs one click.
        assert_eq!(report.merged["start_time"], "10:04");
        assert_eq!(report.proposed["start_time"], "10:06");
        assert!(report.describe().contains("start_time"));
    }

    #[test]
    fn two_people_making_the_same_correction_agree_rather_than_conflict() {
        let base = competitor("Ana", None, "TTE");
        let current = competitor("Anna", None, "TTE");
        let proposed = competitor("Anna", None, "TTE");
        // The commonest thing that happens at a registration desk with two queues.
        assert!(matches!(
            three_way(Some(&base), Some(&current), &proposed),
            Merge::Merged { .. } | Merge::Clean(_)
        ));
    }

    #[test]
    fn a_field_one_side_removed_is_treated_like_any_other_change() {
        let base = competitor("Anna", Some("10:00"), "TTE");
        let mut current = base.clone();
        current.as_object_mut().unwrap().remove("start_time");
        let proposed = competitor("Anna", Some("10:06"), "TTE");

        let Merge::Conflict(report) = three_way(Some(&base), Some(&current), &proposed) else {
            panic!("one side withdrew the start time while the other moved it");
        };
        assert_eq!(report.fields, ["start_time"]);
        assert!(report.merged.get("start_time").is_none());
    }

    #[test]
    fn a_change_with_no_base_is_applied_and_says_it_was_unchecked() {
        let proposed = competitor("Anna", None, "TTE");
        // Every client wrote this way before bases existed, so it must still work — but
        // the receipt says it was not checked, because it may have overwritten somebody.
        assert_eq!(three_way(None, Some(&competitor("Béla", None, "X")), &proposed), Merge::Unchecked(proposed));
    }

    #[test]
    fn an_edit_to_a_document_that_was_deleted_recreates_it() {
        let base = competitor("Anna", None, "TTE");
        let proposed = competitor("Anna", Some("10:04"), "TTE");
        // Doing nothing would lose the change with nothing to show for it.
        assert_eq!(three_way(Some(&base), None, &proposed), Merge::Clean(proposed));
    }

    #[test]
    fn the_id_never_takes_part() {
        let base = json!({ "id": "c-1", "name": "Anna" });
        let current = json!({ "id": "c-1", "name": "Anna Kovács" });
        // A client that echoed a different id back must not turn that into a question
        // about which document this is.
        let proposed = json!({ "id": "something-else", "name": "Anna" });
        let merged = three_way(Some(&base), Some(&current), &proposed);
        let Merge::Merged { doc, .. } = merged else {
            panic!("the id is not a field people edit");
        };
        assert_eq!(doc["id"], "c-1");
    }

    #[test]
    fn deleting_something_that_has_been_edited_since_needs_a_decision() {
        let base = competitor("Anna", None, "TTE");
        let current = competitor("Anna", Some("10:04"), "TTE");

        assert!(delete_is_safe(Some(&base), Some(&base)).is_ok());
        // Nothing to argue about once it is already gone.
        assert!(delete_is_safe(Some(&base), None).is_ok());

        let report = delete_is_safe(Some(&base), Some(&current)).expect_err("somebody edited it");
        assert_eq!(report.fields, ["start_time"]);
        // Keeping the competitor is the outcome that loses nothing.
        assert_eq!(report.merged, current);
    }
}
