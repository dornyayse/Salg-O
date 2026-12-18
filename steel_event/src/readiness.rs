//! Whether an event is ready to be run, as its own plugins define "ready".
//!
//! The host draws the event overview but has no idea what a format needs — that an
//! orienteering race cannot hold entries before it has classes is the plugin's
//! knowledge, not ours. So a plugin declares its conditions in the manifest as
//! [`ReadinessCheck`]s, and this module evaluates them against the documents the plugin
//! actually stored and hands the result to the overview.
//!
//! The alternative — each plugin rendering its own warnings on its own screen — puts the
//! warning where the organiser only looks *after* they already knew to go there. The
//! point of a readiness check is to be visible on the page you land on.
//!
//! Checks are skipped, not refused, when the caller may not read the collection
//! involved: a viewer who cannot see the class list should not learn how many classes
//! there are from a warning about them.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::event::Event;
use steel_formats::{CheckCondition, CheckSeverity};
use crate::format_host::data_namespace;
use crate::rbac::Role;
use crate::services::Services;

/// One condition that fired, ready to render.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessItem {
    /// The plugin that declared the check — also where the fix-it link goes.
    pub plugin_id: String,
    pub plugin_name: String,
    /// The check's id within that plugin, so a client can key on it.
    pub check_id: String,
    pub severity: CheckSeverity,
    /// The sentence to show. Translated client-side against the plugin's catalogue,
    /// which is why this is the plugin's source text rather than a rendered string.
    pub message: String,
    /// Label for the link into the plugin's screens, when the plugin offered one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_label: Option<String>,
    /// The collection inspected, and how many documents it holds — so a client can say
    /// "no classes yet" without asking again.
    pub collection: String,
    pub count: usize,
}

/// Whether a field counts as not filled in.
///
/// Absent, null, an empty string and an empty array are one answer, because they are one
/// situation to the person looking at the screen: nothing has been entered. A course
/// imported from an entry list arrives as `[]` and a course never touched is absent, and a
/// check that told those apart would fire on half the events it should.
fn is_blank(value: Option<&serde_json::Value>) -> bool {
    match value {
        None | Some(serde_json::Value::Null) => true,
        Some(serde_json::Value::String(s)) => s.trim().is_empty(),
        Some(serde_json::Value::Array(items)) => items.is_empty(),
        _ => false,
    }
}

/// Evaluates every check the event's format declares.
///
/// Ordered blocking-first, so the overview shows what stops the event before what merely
/// bothers it, and within a severity in the order the format declares its checks (the sort is
/// stable) — which is how a format says which of two blocking problems to fix first.
pub async fn evaluate(
    services: &Services,
    event: &Event,
    role: Role,
) -> Result<Vec<ReadinessItem>> {
    let mut items = Vec::new();

    let Some(format) = crate::format_host::of_event(event) else {
        return Ok(items);
    };
    {
        let plugin_id = format.id();
        let config = event.schema.as_ref().map(|s| &s.config);
        let rounds = match format.rounds_collection() {
            Some(collection) => {
                let ns = data_namespace(&event.slug, plugin_id, collection);
                crate::snapshot::collection(services, &ns).await?.1
            }
            None => Default::default(),
        };
        for check in format.checks() {
            // Switched off by the event's own settings: not asked at all.
            if let Some((key, value)) = &check.hidden_when_setting
                && crate::format_host::answers_everywhere(format, config, &rounds, key, value)
            {
                continue;
            }
            // Answered by the event's own settings: not asked while they hold a value.
            if let Some(key) = &check.hidden_when_setting_filled
                && config.and_then(|c| c.get(key)).is_some_and(|held| !is_blank(Some(held)))
            {
                continue;
            }
            // A check reads a collection, so it is bound by that collection's own read
            // policy. The format's own tests guarantee the collection is declared.
            let Some(spec) = format.collection(&check.collection) else {
                continue;
            };
            if !spec.read.satisfied_by(role) {
                continue;
            }

            // Counted, not listed. A check only ever asks whether the collection is empty,
            // and reading every competitor to find that out cost 545 KB of JSON for a
            // two-byte answer on the page an organiser lands on first.
            let ns = data_namespace(&event.slug, plugin_id, &check.collection);
            let count = services.events.core().count(&ns, "").await?;

            let fired = match check.condition {
                CheckCondition::Empty => count == 0,
                CheckCondition::NonEmpty => count > 0,
                // The one condition that reads the documents — see `CheckCondition`, which
                // says why that is affordable here and would not be on every check. Skipped
                // outright when the collection is empty, so an event with no classes at all
                // says *that* (the blocking check above) rather than also complaining that
                // none of them has a course.
                CheckCondition::NothingFilledIn => {
                    count > 0 && !check.fields.is_empty() && {
                        let (_, docs) = crate::snapshot::collection(services, &ns).await?;
                        docs.iter().any(|doc| {
                            check.fields.iter().all(|field| is_blank(doc.get(field)))
                        })
                    }
                }
            };
            if !fired {
                continue;
            }

            items.push(ReadinessItem {
                plugin_id: plugin_id.to_owned(),
                plugin_name: format.name().to_owned(),
                check_id: check.id.clone(),
                severity: check.severity,
                message: check.message.clone(),
                action_label: check.action_label.clone(),
                collection: check.collection.clone(),
                count,
            });
        }
    }

    items.sort_by_key(|item| {
        (
            match item.severity {
                CheckSeverity::Blocking => 0,
                CheckSeverity::Warning => 1,
                CheckSeverity::Info => 2,
            },
            item.plugin_id.clone(),
        )
    });
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Actor;
    use crate::event::EventSchemaBinding;
    use crate::{Services, SuperAdmins};
    use serde_json::json;
    use std::sync::Arc;
    use steel_core::Core;

    const OWNER: &str = "owner-uid";

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (Arc::new(Services::with_super_admins(core, SuperAdmins::new([OWNER.to_owned()], []))), dir)
    }

    async fn race(services: &Arc<Services>, config: serde_json::Value) -> Event {
        services
            .events
            .create_owned_by_with_schema("Spring Cup", OWNER, Some(EventSchemaBinding::new("multiday", "individual", config)), &Actor::system())
            .await
            .unwrap()
    }

    async fn round(services: &Arc<Services>, event: &Event, doc: serde_json::Value) {
        crate::plugin_http::write_doc(services, event, "multiday", "stages", Some("r1".to_owned()), doc, None, &Actor::system())
            .await
            .unwrap();
    }

    async fn ids(services: &Arc<Services>, event: &Event) -> Vec<String> {
        evaluate(services, event, Role::Owner).await.unwrap().into_iter().map(|i| i.check_id).collect()
    }

    /// A round with no zero time, and no event-wide one to fall back to, is said first — ahead
    /// of the missing classes; either zero time silences it.
    #[tokio::test]
    async fn a_round_without_a_zero_time_is_said_before_the_classes() {
        let (services, _dir) = services();

        let event = race(&services, json!({})).await;
        round(&services, &event, json!({ "date": "2027-01-28", "name": "Day 1" })).await;
        let said = ids(&services, &event).await;
        let zero = said.iter().position(|i| i == "stages_without_zero_time").expect("fires");
        let classes = said.iter().position(|i| i == "no_categories").expect("classes too");
        assert!(zero < classes, "{said:?}");

        // The round's own zero time answers it.
        round(&services, &event, json!({ "date": "2027-01-28", "name": "Day 1", "zero_time": "10:00" })).await;
        assert!(!ids(&services, &event).await.contains(&"stages_without_zero_time".to_owned()));

        // So does the event's, which a round without one runs to.
        let event = race(&services, json!({ "zero_time": "10:00" })).await;
        round(&services, &event, json!({ "date": "2027-01-28", "name": "Day 1" })).await;
        assert!(!ids(&services, &event).await.contains(&"stages_without_zero_time".to_owned()));
    }
}
