//! A finished race's results, written into its results page's HTML for search engines.
//!
//! The results page is drawn in the browser, so a crawler that does not run scripts saw the
//! head `seo.rs` writes and an empty body. Once a race is over — from the midnight after its
//! last day, Budapest time, so nobody indexes a board halfway through the morning — the page
//! is served with the results as plain HTML after the application: the standings and each
//! round, class by class, as `public_view` answers them for anybody. An inline script takes
//! the block away before the application starts, so a browser shows the page as ever; a
//! crawler reading the HTML reads the results.
//!
//! What it says is what the public board says, from the same function with the same input,
//! and only for a race `seo.rs` already writes a head for: public, no password.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use steel_event::Services;
use steel_event::Event;

/// Results are reused this long: a crawler comes back rarely, and a correction after the
/// race reaches the page within this.
const FRESH_FOR: Duration = Duration::from_secs(600);

/// Rendered blocks, by event id.
pub static CACHE: std::sync::LazyLock<Mutex<HashMap<String, (Instant, String)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Today in Budapest, `YYYY-MM-DD`.
pub fn budapest_today() -> String {
    let now = chrono::Utc::now();
    let utc_day = now.format("%Y-%m-%d").to_string();
    let hours: i64 = if steel_formats::multiday::exchange::budapest_offset(&utc_day) == "+02:00" { 2 } else { 1 };
    (now + chrono::Duration::hours(hours)).format("%Y-%m-%d").to_string()
}

/// Whether a race whose last day is `last` is over by `today` — from the midnight after it.
pub fn is_over(last: Option<&str>, today: &str) -> bool {
    last.is_some_and(|last| last.len() == 10 && last < today)
}

/// The block for `event`, from the cache or computed. `None` when its format publishes no
/// board this can read.
pub async fn block(services: &Services, event: &Event) -> Option<String> {
    if let Some((at, held)) = CACHE.lock().unwrap().get(&event.id)
        && at.elapsed() < FRESH_FOR
    {
        return Some(held.clone());
    }
    let html = render(services, event).await?;
    let mut cache = CACHE.lock().unwrap();
    if cache.len() > 512 {
        cache.clear();
    }
    cache.insert(event.id.clone(), (Instant::now(), html.clone()));
    Some(html)
}

/// The page with the block written in before `</body>`, and the script that removes it.
pub fn write_into(page: &str, block: &str) -> String {
    let with = format!(
        "<section id=\"seo-results\">{block}</section>\
         <script>document.getElementById(\"seo-results\").remove()</script></body>"
    );
    match page.rfind("</body>") {
        Some(at) => format!("{}{}{}", &page[..at], with, &page[at + "</body>".len()..]),
        None => format!("{page}{with}"),
    }
}

async fn render(services: &Services, event: &Event) -> Option<String> {
    let pid = event.schema.as_ref()?.plugin_id.clone();
    let format = steel_event::format_host::native(&pid)?;
    let view = |input: Value| async move { steel_event::format_host::invoke(services, format, event, "public_view", input).await.ok() };

    // A series names its rounds; a format that does not answers with an error, and its one
    // board is the default view.
    let rounds: Vec<(String, String)> = view(json!({ "stage": "rounds" }))
        .await
        .and_then(|v| v.get("rounds").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .map(|r| (text(r, "id"), text(r, "name")))
        .collect();
    let mut boards: Vec<(String, Value)> = Vec::new();
    if rounds.len() > 1 {
        if let Some(v) = view(json!({ "stage": "overall" })).await {
            boards.push(("Összetett".to_owned(), v));
        }
        for (id, name) in &rounds {
            if let Some(v) = view(json!({ "stage": "stage_results", "stage_id": id })).await {
                boards.push((name.clone(), v));
            }
        }
    } else if !rounds.is_empty() {
        if let Some(v) = view(json!({ "stage": "stage_results" })).await {
            boards.push(("Eredmények".to_owned(), v));
        }
    } else if let Some(v) = view(json!({})).await {
        boards.push(("Eredmények".to_owned(), v));
    }
    if boards.is_empty() {
        return None;
    }

    let mut html = format!("<h1>{} – eredmények</h1>", escape(&event.name));
    for (title, board) in &boards {
        html.push_str(&format!("<h2>{}</h2>", escape(title)));
        let rows = board.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
        let classes = board.get("classes").and_then(Value::as_array).cloned().unwrap_or_default();
        for class in &classes {
            let id = text(class, "id");
            let mine: Vec<&Value> = rows
                .iter()
                .filter(|r| text(r, "class_id") == id && !text(r, "name").is_empty() && text(r, "status") != "RUNNING")
                .collect();
            if mine.is_empty() {
                continue;
            }
            html.push_str(&format!(
                "<h3>{}</h3><table><thead><tr><th>Helyezés</th><th>Név</th><th>Egyesület</th><th>Idő</th></tr></thead><tbody>",
                escape(&text(class, "name"))
            ));
            for row in mine {
                let status = text(row, "status");
                let place = match row.get("place").and_then(Value::as_i64) {
                    Some(p) => format!("{p}."),
                    None if status == "OOC" => "VK".to_owned(),
                    None => String::new(),
                };
                let time = match (status.as_str(), row.get("time_seconds").and_then(Value::as_i64)) {
                    ("OK" | "OOC", Some(s)) => duration(s),
                    _ => word(&status).to_owned(),
                };
                html.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    escape(&place),
                    escape(&text(row, "name")),
                    escape(&text(row, "club")),
                    escape(&time)
                ));
            }
            html.push_str("</tbody></table>");
        }
    }
    Some(html)
}

/// A verdict as the board says it in Hungarian.
fn word(status: &str) -> &'static str {
    match status {
        "MP" => "Hiba",
        "DNF" => "Feladta",
        "DNS" => "Nem indult",
        "DSQ" => "Kizárva",
        "OOC" => "Versenyen kívül",
        "NOTIME" => "Nincs idő",
        "NOT_TAKING_PART" => "Nem minden fordulóban indul",
        _ => "",
    }
}

/// `h:mm:ss` from an hour, `m:ss` below it — as the board writes a time.
fn duration(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_race_is_over_from_the_midnight_after_its_last_day() {
        assert!(!is_over(Some("2026-12-20"), "2026-12-20"), "not on its last day");
        assert!(is_over(Some("2026-12-20"), "2026-12-21"));
        assert!(!is_over(None, "2026-12-21"), "a race with no date is never said to be over");
    }

    #[test]
    fn the_block_goes_before_the_body_ends_and_takes_itself_away() {
        let page = write_into("<html><body><div id=app></div></body></html>", "<h1>X</h1>");
        assert!(page.ends_with("<script>document.getElementById(\"seo-results\").remove()</script></body></html>"));
        assert!(page.contains("<section id=\"seo-results\"><h1>X</h1></section>"));
    }

    #[test]
    fn a_time_reads_as_the_board_writes_it() {
        assert_eq!(duration(1935), "32:15");
        assert_eq!(duration(4802), "1:20:02");
    }
}
