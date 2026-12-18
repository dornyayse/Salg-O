//! The days an event is run on, kept on the event from its format's rounds.
//!
//! "When is this race" is asked by lists that cannot read every event's rounds, so the first and
//! last date among them (`Format::event_days`) is copied onto the event document whenever a
//! round is written, deleted or arrives from the machine running the race. A format that
//! declares none leaves the event's date to its config (`api::event_date`).

use serde_json::Value;

use crate::audit::Actor;
use crate::event::{Event, EventDays};
use crate::services::Services;

/// Refreshes `event`'s days after a write to `collection` of format `pid`, when that is where
/// its days come from. Logged and swallowed: the write it follows has happened either way.
pub async fn touched(services: &Services, event: &Event, pid: &str, collection: &str) {
    let Some(from) = crate::format_host::native(pid).and_then(|f| f.event_days()) else { return };
    if from.collection != collection || event.schema.as_ref().is_none_or(|s| s.plugin_id != pid) {
        return;
    }
    if let Err(e) = refresh(services, event, pid, from).await {
        tracing::warn!(event = %event.id, "the event's days were not updated: {e:#}");
    }
}

async fn refresh(
    services: &Services,
    event: &Event,
    pid: &str,
    from: steel_formats::EventDaysFrom,
) -> anyhow::Result<()> {
    let ns = crate::format_host::data_namespace(&event.slug, pid, from.collection);
    let docs = services.events.core().get_by_prefix::<Value>(&ns, "", "$").await?;
    let days = days_of(docs.iter().map(|(_, doc)| doc), from.field);
    services.events.set_days(&event.id, days, &Actor::system()).await?;
    Ok(())
}

/// The first and last `YYYY-MM-DD` among the documents' `field`, ignoring anything else.
pub fn days_of<'a>(docs: impl Iterator<Item = &'a Value>, field: &str) -> Option<EventDays> {
    let mut dates: Vec<&str> = docs
        .filter_map(|doc| doc.get(field)?.as_str())
        .map(str::trim)
        .filter(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok())
        .collect();
    dates.sort_unstable();
    Some(EventDays { first: (*dates.first()?).to_owned(), last: (*dates.last()?).to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_first_and_last_valid_date() {
        let docs = [json!({ "date": "2026-11-23" }), json!({ "date": "" }), json!({}), json!({ "date": "2026-11-21" })];
        let days = days_of(docs.iter(), "date").unwrap();
        assert_eq!((days.first.as_str(), days.last.as_str()), ("2026-11-21", "2026-11-23"));
        assert!(days_of([json!({ "date": "soon" })].iter(), "date").is_none());
    }
}
