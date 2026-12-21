//! Filtering, sorting, grouping and paging a collection — on this side of the wire.
//!
//! Every list in the product used to fetch the whole collection and sift it in the
//! browser. For a club event that was merely wasteful; for a race with two thousand
//! entries it means shipping two thousand documents to a phone to show fifty of them, over
//! a venue's wifi, to a device that then holds all of it in memory while somebody scrolls.
//!
//! So the sifting happens here and the browser receives a page. What it costs is stated
//! plainly rather than hidden: **the server reads the collection to answer a query.**
//! Neither backend has secondary indexes — redb stores JSON by key, Redis stores JSON
//! documents — so there is nothing to ask but "give me all of them" followed by work in
//! memory. That is right for a race, whose largest collection is a few thousand entries,
//! and it would be wrong for a million rows. The alternative was RediSearch, which would
//! have made the cloud and the venue laptop two different products.
//!
//! # Everything is checked against the declared columns
//!
//! A query may only sort by a `sortable` column, filter a `filterable` one, group a
//! `groupable` one, and free-text search finds only `searchable` ones. Asking for anything
//! else is a **refusal, not a silent ignore**: a client that believes it sorted and did not
//! shows somebody a list in the wrong order with no way to tell.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::http_error::{ApiError, ApiResult};
use steel_formats::{ColumnKind, ColumnSpec};

/// Rows per page when the caller does not say.
pub const DEFAULT_SIZE: usize = 50;
/// The most rows one request can ask for.
///
/// A cap rather than a suggestion. Without it `size` is a way to ask for the whole
/// collection again through the front door, which is the thing this module exists to stop.
pub const MAX_SIZE: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortBy {
    pub field: String,
    #[serde(default)]
    pub dir: Direction,
}

/// How a filter compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    #[default]
    Eq,
    Ne,
    Contains,
    Gt,
    Lt,
    /// The field is absent, null, or the empty string — "no card number yet", which is
    /// the filter an organiser actually wants before a race starts.
    Empty,
    NotEmpty,
    /// The value is one of a list — the tick-box filter over a column's own values.
    ///
    /// The one filter that takes an array, and the one an organiser actually reaches for:
    /// "these three classes" is a question about a set, and expressing it as three separate
    /// `eq` filters would mean the filters have to be able to say "or", which nothing else
    /// here needs.
    In,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub field: String,
    #[serde(default)]
    pub op: FilterOp,
    #[serde(default)]
    pub value: Value,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GridQuery {
    #[serde(default)]
    pub page: usize,
    #[serde(default)]
    pub size: Option<usize>,
    #[serde(default)]
    pub sort: Vec<SortBy>,
    /// Free text, matched against `searchable` columns.
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub filters: Vec<Filter>,
    /// A `groupable` field. Rows come back ordered by group, and `groups` says how many
    /// are in each — so one response draws either group headings or several grids.
    #[serde(default)]
    pub group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroupCount {
    /// The raw value rows were grouped by, as a string. `""` for the rows that had none.
    pub key: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GridPage {
    pub rows: Vec<Value>,
    /// How many rows matched **before** paging — what "showing 1–50 of 812" needs.
    pub total: usize,
    pub page: usize,
    pub size: usize,
    /// Counts per group across the whole filtered set, not just this page. A group
    /// heading that said "3" because that is how many fit on the page would be a lie
    /// about the class, not a fact about the page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupCount>,
    /// The columns these rows are made of, echoed back with them.
    ///
    /// So the client has exactly one source for what a column is, and it is the same
    /// source that just enforced it. A grid over a plugin collection could have read them
    /// from the manifest it already holds; a grid over the host's card reads could not,
    /// since those columns are declared in Rust. Returning them here makes the two
    /// identical and removes the possibility of a client rendering by one set of columns
    /// while the server checks another.
    pub columns: Vec<ColumnSpec>,
}

/// Runs one query over documents already read from the store.
///
/// Order is filter → search → sort → group → page, and it has to be: sorting before
/// filtering would sort rows nobody asked for, and paging before grouping would cut a
/// group across two pages.
pub fn run(docs: Vec<Value>, columns: &[ColumnSpec], query: &GridQuery) -> ApiResult<GridPage> {
    run_grouped(docs, columns, query, None)
}

/// As [`run`], told the order the **grouping column's own collection** is in.
///
/// `group_order` is the referenced documents' ids, in that collection's order. Grouping by a
/// reference otherwise orders the groups by the key, which is a uuid — so stages came out in
/// whatever order their ids happened to sort in, differently on every event. The caller
/// supplies it because it is the caller that can read the other collection; which order that
/// collection is in is declared by the format (`CollectionSpec::order`).
pub fn run_grouped(
    docs: Vec<Value>,
    columns: &[ColumnSpec],
    query: &GridQuery,
    group_order: Option<&[String]>,
) -> ApiResult<GridPage> {
    let size = query.size.unwrap_or(DEFAULT_SIZE).clamp(1, MAX_SIZE);

    let mut rows = narrow(docs, columns, query.q.as_deref(), &query.filters)?;

    for sort in query.sort.iter().rev() {
        let column = column(columns, &sort.field)?;
        if !column.sortable {
            return Err(ApiError::BadRequest(format!(
                "{} cannot be sorted",
                column.label
            )));
        }
        // Stable, and applied back to front, so several sorts compose the way a person
        // expects: sort by name, then by class, and the classes are in order with the
        // names still ordered inside each.
        rows.sort_by(|a, b| {
            let ordering = compare(a.get(&column.field), b.get(&column.field), column.kind);
            match sort.dir {
                Direction::Asc => ordering,
                Direction::Desc => ordering.reverse(),
            }
        });
    }

    let mut groups = Vec::new();
    if let Some(group) = query.group.as_deref() {
        // One field, or several joined by commas — "interval, then first start" — grouped
        // as one heading per combination, in the order the fields are named.
        let mut fields: Vec<&ColumnSpec> = Vec::new();
        for field in group.split(',').map(str::trim).filter(|f| !f.is_empty()) {
            let column = column(columns, field)?;
            if !column.groupable {
                return Err(ApiError::BadRequest(format!(
                    "{} cannot be grouped by",
                    column.label
                )));
            }
            fields.push(column);
        }
        let first = fields.first().map(|c| c.field.clone()).unwrap_or_default();
        // A stable sort by group key keeps whatever order the sorts above established
        // inside each group. The first field's *position in the referenced collection* where
        // the caller knew it, and the key itself where it did not — a group whose id is not
        // in that list sorts last rather than first, so a stale reference does not head the
        // page.
        let place = |doc: &Value| -> usize {
            group_order
                .and_then(|order| {
                    let key = text_of(doc.get(&first));
                    order.iter().position(|id| *id == key)
                })
                .unwrap_or(usize::MAX)
        };
        // Then **by each column's own kind**, which is what stops a number being ordered as
        // text: grouping a start list by its minute read 0, 1, 10, 100, 2 — the same
        // comparison the sorting above uses was sitting right there and this was reaching
        // past it to compare strings.
        rows.sort_by(|a, b| {
            fields.iter().fold(place(a).cmp(&place(b)), |ordering, column| {
                ordering.then_with(|| compare(a.get(&column.field), b.get(&column.field), column.kind))
            })
        });

        let mut counts: Vec<GroupCount> = Vec::new();
        for doc in &rows {
            let key = group_key(doc, &fields);
            match counts.last_mut() {
                Some(last) if last.key == key => last.count += 1,
                _ => counts.push(GroupCount { key, count: 1 }),
            }
        }
        groups = counts;
    }

    let total = rows.len();
    let start = query.page.saturating_mul(size);
    // A page past the end is empty, not an error: a list can shrink under somebody who
    // is on page nine, and answering that with a failure turns a stale tab into a broken
    // one.
    let page_rows = if start >= total {
        Vec::new()
    } else {
        rows[start..(start + size).min(total)].to_vec()
    };

    Ok(GridPage {
        rows: page_rows,
        total,
        page: query.page,
        size,
        groups,
        columns: columns.to_vec(),
    })
}

/// The declared column, or a refusal naming the field.
///
/// 400 rather than 404: the collection exists and the caller may read it, so this is a
/// malformed request rather than a missing thing, and saying which field is what lets a
/// developer fix it.
fn column<'a>(columns: &'a [ColumnSpec], field: &str) -> ApiResult<&'a ColumnSpec> {
    columns
        .iter()
        .find(|c| c.field == field)
        .ok_or_else(|| ApiError::BadRequest(format!("there is no column called {field:?}")))
}

/// A JSON value as the text a person would read, for comparing and searching.
///
/// A string keeps its own characters rather than gaining quotes, which is what makes
/// `contains` behave the way somebody typing into a search box expects.
/// A row's group, as the client builds it too: each field's value as text, joined by the
/// unit separator (U+001F) when there are several.
fn group_key(doc: &Value, fields: &[&ColumnSpec]) -> String {
    fields.iter().map(|c| text_of(doc.get(&c.field))).collect::<Vec<_>>().join("\u{1f}")
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// Whether a cell **is** `wanted`, or — where the cell holds a set — **contains** it.
///
/// The second half is what a [`ColumnKind::References`] column needs: the classes on a
/// course are an array, and "show me the courses F12B runs" is a question about membership.
/// Compared as text against the whole array it matched nothing, and the honest reading of
/// `=` on a set is the one somebody means when they tick a name in a filter list.
///
/// Scalars are unaffected, so this cannot change what any existing column does.
fn holds(value: Option<&Value>, wanted: &Value) -> bool {
    let wanted = text_of(Some(wanted));
    match value {
        Some(Value::Array(held)) => held.iter().any(|one| text_of(Some(one)) == wanted),
        other => text_of(other) == wanted,
    }
}

fn number_of(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Orders two values of one column.
///
/// Numbers compare as numbers — `9` before `10`, which a string sort gets wrong and which
/// matters on every start-minute and place column there is. Missing values sort last in
/// ascending order, because a runner with no time yet belongs after the ones with times
/// rather than at the top of the results.
fn compare(a: Option<&Value>, b: Option<&Value>, kind: ColumnKind) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let numeric = matches!(
        kind,
        ColumnKind::Number | ColumnKind::Duration | ColumnKind::Clock
    );
    let (a_empty, b_empty) = (is_empty(a), is_empty(b));
    match (a_empty, b_empty) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    if numeric {
        if let (Some(x), Some(y)) = (number_of(a), number_of(b)) {
            return x.partial_cmp(&y).unwrap_or(Ordering::Equal);
        }
    }
    if kind == ColumnKind::Boolean {
        return a.and_then(Value::as_bool).cmp(&b.and_then(Value::as_bool));
    }
    // Case-insensitive, because a list of names where "Ádám" and "ádám" sit apart looks
    // like a bug to everybody but a computer.
    text_of(a).to_lowercase().cmp(&text_of(b).to_lowercase())
}

fn is_empty(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        _ => false,
    }
}

/// Nothing, or a list of nothing.
fn is_empty_set(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Array(items)) => items.is_empty(),
        other => is_empty(other),
    }
}

fn matches(doc: &Value, filter: &Filter) -> bool {
    let value = doc.get(&filter.field);
    match filter.op {
        FilterOp::In => match filter.value.as_array() {
            // Every value ticked off is not "match nothing" but "no filter": a tick-box
            // list with none ticked is what somebody sees before they choose, and hiding
            // the whole table at that moment looks like the list broke.
            Some(wanted) if wanted.is_empty() => true,
            Some(wanted) => wanted.iter().any(|w| holds(value, w)),
            None => holds(value, &filter.value),
        },
        FilterOp::Empty => is_empty(value),
        FilterOp::NotEmpty => !is_empty(value),
        FilterOp::Eq => holds(value, &filter.value),
        FilterOp::Ne => !holds(value, &filter.value),
        FilterOp::Contains => text_of(value)
            .to_lowercase()
            .contains(&text_of(Some(&filter.value)).to_lowercase()),
        FilterOp::Gt | FilterOp::Lt => {
            match (number_of(value), number_of(Some(&filter.value))) {
                (Some(x), Some(y)) => {
                    if filter.op == FilterOp::Gt {
                        x > y
                    } else {
                        x < y
                    }
                }
                // Not numbers on both sides: fall back to text, so a date column stored
                // as `2026-08-11` still orders sensibly rather than matching nothing.
                _ => {
                    let (x, y) = (text_of(value), text_of(Some(&filter.value)));
                    if filter.op == FilterOp::Gt {
                        x > y
                    } else {
                        x < y
                    }
                }
            }
        }
    }
}

/// What a column holds, and how many rows hold it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValueCount {
    /// The value as text. `""` is "not set", which is a thing to filter on like any other.
    pub value: String,
    pub count: usize,
}

/// Every distinct value of one column, with counts, most common first.
///
/// This is what the tick-box filter lists and what a `suggest` column offers as it is
/// typed into. Counted rather than merely listed because the count is what makes the list
/// usable: an organiser looking at forty clubs wants the eight that are actually running.
///
/// Capped, because a column of names has as many values as it has rows and a list of three
/// thousand tick boxes is not a filter — the tail is dropped rather than the request
/// refused, so the search box still finds what the head does not show.
pub fn distinct_values(docs: &[Value], field: &str, limit: usize) -> Vec<ValueCount> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for doc in docs {
        *counts.entry(text_of(doc.get(field))).or_insert(0) += 1;
    }
    let mut values: Vec<ValueCount> = counts
        .into_iter()
        .map(|(value, count)| ValueCount { value, count })
        .collect();
    // Commonest first, then alphabetically so the order does not shuffle between two
    // values that happen to tie.
    values.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
    values.truncate(limit);
    values
}

/// The most tick boxes one filter list offers.
pub const MAX_VALUES: usize = 300;

/// The field a recent page carries its own ordering in.
///
/// Underscored because it is **not** a declared column and must never be mistaken for one:
/// nothing sorts, filters or edits by it, and the client shows it as the row's timestamp
/// rather than as data. It cannot collide with a real field either — `check_columns`
/// requires an ident, and an ident cannot start with an underscore here.
pub const MODIFIED_AT: &str = "_modified_at";

/// When each document was last changed, from the keys of its change entries.
///
/// The entries are keyed `_change:{document}:{timestamp}:{seq}`, so *the key alone* says
/// which document and when — which is why the caller reads them with a scalar path instead
/// of whole entries. A trail is one entry per write ever made; deserializing all of them
/// (each carrying a `prev_value` copy of the document) to learn a timestamp would cost
/// more than reading the collection twice.
pub fn newest_by_document(change_keys: impl IntoIterator<Item = String>) -> HashMap<String, String> {
    let mut newest: HashMap<String, String> = HashMap::new();
    for key in change_keys {
        let Some(rest) = key.strip_prefix("_change:") else {
            continue;
        };
        // The document key first — it is charset-checked on the way in and holds no
        // colon — then `{timestamp}:{seq}`, of which the *last* colon is the one before
        // `seq`, because an RFC3339 timestamp has colons of its own.
        let Some((document, tail)) = rest.split_once(':') else {
            continue;
        };
        let Some((timestamp, _seq)) = tail.rsplit_once(':') else {
            continue;
        };
        newest
            .entry(document.to_owned())
            .and_modify(|held| {
                // Fixed-width RFC3339-nanos, so the newest is the lexicographic maximum.
                if timestamp > held.as_str() {
                    *held = timestamp.to_owned();
                }
            })
            .or_insert_with(|| timestamp.to_owned());
    }
    newest
}

/// Filtering and free-text search, without the sorting, grouping or paging.
///
/// Shared by [`run`] and the recent route, so "narrowed to what somebody asked for" means
/// the same thing on both — and so a column that never said it could be filtered is refused
/// on both.
pub fn narrow(
    docs: Vec<Value>,
    columns: &[ColumnSpec],
    q: Option<&str>,
    filters: &[Filter],
) -> ApiResult<Vec<Value>> {
    // Which of them pass, by their place in the list, before the list is taken apart.
    let mut passes = vec![false; docs.len()];
    for doc in narrow_borrowed(docs.iter(), columns, q, filters)? {
        let at = (std::ptr::from_ref(doc) as usize - docs.as_ptr() as usize) / std::mem::size_of::<Value>();
        passes[at] = true;
    }
    Ok(docs.into_iter().zip(passes).filter(|(_, pass)| *pass).map(|(doc, _)| doc).collect())
}

/// [`narrow`] over rows somebody else holds — a list kept with its snapshot and asked for by
/// every desk — handing back which of them pass, so that nobody copies three thousand rows to
/// show fifty.
pub fn narrow_borrowed<'a>(
    docs: impl Iterator<Item = &'a Value>,
    columns: &[ColumnSpec],
    q: Option<&str>,
    filters: &[Filter],
) -> ApiResult<Vec<&'a Value>> {
    let mut rows: Vec<&'a Value> = docs.collect();
    for filter in filters {
        let column = column(columns, &filter.field)?;
        if !column.filterable {
            return Err(ApiError::BadRequest(format!("{} cannot be filtered", column.label)));
        }
        // **An empty set that means "all of them"** (`empty_label`) holds whatever is asked
        // for: an entry with no rounds runs every round, so "who runs day two" includes it.
        let empty_is_all = column.empty_label.is_some() && column.kind == ColumnKind::References;
        rows.retain(|doc| {
            matches(doc, filter)
                || (empty_is_all
                    && matches!(filter.op, FilterOp::In | FilterOp::Eq)
                    && is_empty_set(doc.get(&filter.field)))
        });
    }
    if let Some(text) = q.map(str::trim).filter(|t| !t.is_empty()) {
        let needle = text.to_lowercase();
        let searchable: Vec<&str> = columns
            .iter()
            .filter(|c| c.searchable)
            .map(|c| c.field.as_str())
            .collect();
        rows.retain(|doc| {
            searchable
                .iter()
                .any(|field| text_of(doc.get(*field)).to_lowercase().contains(&needle))
        });
    }
    Ok(rows)
}

/// One page of a collection, newest change first.
///
/// Deliberately *not* a mode of [`run`]. A recent list has no sort to choose, nothing to
/// group by and nothing to search: it answers "what has just happened here", which is the
/// question somebody has after making a change — especially when the change moved the row
/// out of the sorted or grouped view they were looking at. Expressing it as a query option
/// would mean every option had to say what it means when combined with it.
///
/// Documents the trail has nothing for sort last rather than being dropped: a collection
/// restored from a file has documents and no history, and a list that hid them would look
/// empty for no stated reason.
pub fn recent(
    docs: Vec<Value>,
    columns: &[ColumnSpec],
    newest: &HashMap<String, String>,
    page: usize,
    size: usize,
) -> GridPage {
    recent_borrowed(docs.iter().collect(), columns, newest, page, size)
}

/// [`recent`] over borrowed rows: only the page's are copied.
pub fn recent_borrowed(
    docs: Vec<&Value>,
    columns: &[ColumnSpec],
    newest: &HashMap<String, String>,
    page: usize,
    size: usize,
) -> GridPage {
    let size = size.clamp(1, MAX_SIZE);
    let total = docs.len();

    let mut rows: Vec<(Option<&String>, &Value)> = docs
        .into_iter()
        .map(|doc| {
            let stamp = doc
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| newest.get(id));
            (stamp, doc)
        })
        .collect();

    // Newest first; the ones with no entry after them, in a stable order by id so the
    // page does not shuffle between requests.
    //
    // **Only as far as the page asked for.** A finish desk asks for the newest fifty after
    // every card, and putting seven thousand reads in order to hand back fifty was a tenth
    // of a busy server's work: the page's worth is picked out first, then put in order.
    let id_of = |doc: &Value| doc.get("id").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| text_of(doc.get("id")));
    let order = |(a, a_doc): &(Option<&String>, &Value), (b, b_doc): &(Option<&String>, &Value)| match (a, b) {
        (Some(x), Some(y)) => y.cmp(x).then_with(|| id_of(a_doc).cmp(&id_of(b_doc))),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => id_of(a_doc).cmp(&id_of(b_doc)),
    };
    let wanted = page.saturating_add(1).saturating_mul(size);
    if wanted < rows.len() {
        rows.select_nth_unstable_by(wanted, order);
        rows.truncate(wanted);
    }
    rows.sort_by(order);

    let rows = rows
        .into_iter()
        .skip(page * size)
        .take(size)
        .map(|(stamp, doc)| {
            let mut doc = doc.clone();
            if let (Some(stamp), Some(object)) = (stamp, doc.as_object_mut()) {
                object.insert(MODIFIED_AT.to_owned(), Value::String(stamp.clone()));
            }
            doc
        })
        .collect();

    GridPage { rows, total, page, size, groups: Vec::new(), columns: columns.to_vec() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn columns() -> Vec<ColumnSpec> {
        serde_json::from_value(json!([
            { "field": "name", "label": "Name", "sortable": true, "searchable": true,
              "filterable": true },
            { "field": "club", "label": "Club", "searchable": true, "groupable": true },
            { "field": "start_minute", "label": "Start", "kind": "number",
              "sortable": true, "filterable": true },
            { "field": "si_card", "label": "Card", "kind": "number", "filterable": true },
            // Declared but nothing is allowed on it, which is what the refusals below
            // are checked against.
            { "field": "note", "label": "Note" }
        ]))
        .unwrap()
    }

    fn docs() -> Vec<Value> {
        vec![
            json!({ "id": "1", "name": "Béla", "club": "DSE", "start_minute": 10, "si_card": 1 }),
            json!({ "id": "2", "name": "anna", "club": "TE", "start_minute": 9 }),
            json!({ "id": "3", "name": "Cili", "club": "DSE", "start_minute": 100, "si_card": 3 }),
        ]
    }

    fn query() -> GridQuery {
        GridQuery::default()
    }

    fn names(page: &GridPage) -> Vec<String> {
        page.rows
            .iter()
            .map(|r| r["name"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// `in` with an empty string among its values reaches the rows that have no value.
    ///
    /// This is what lets one filter say "this round, or no round at all" — the question a
    /// card-read screen has to ask, because a read nobody claims is filed under no round,
    /// and filtering on the round alone hides the one row that needs a person. The filters
    /// deliberately cannot say "or", so the empty string standing for "not set" is what
    /// makes it expressible at all. Worth pinning rather than inferred from `text_of`,
    /// since a screen depends on it now.
    #[test]
    fn an_in_filter_can_include_the_rows_with_nothing_in_that_column() {
        let mut q = query();
        q.filters = vec![Filter {
            field: "si_card".into(),
            op: FilterOp::In,
            value: json!(["3", ""]),
        }];
        let page = run(docs(), &columns(), &q).unwrap();
        assert_eq!(
            names(&page),
            vec!["anna", "Cili"],
            "the card asked for, and the row that has no card at all",
        );
    }

    /// An empty set that the column says means "all" (`empty_label`) is in every round asked
    /// for: an entry with no rounds runs them all.
    #[test]
    fn an_empty_set_meaning_all_holds_whatever_is_asked_for() {
        let columns: Vec<ColumnSpec> = serde_json::from_value(json!([
            { "field": "name", "label": "Name" },
            { "field": "stage_ids", "label": "Rounds", "kind": "references", "filterable": true,
              "empty_label": "Every round",
              "reference": { "collection": "stages", "label_field": "name" } }
        ]))
        .unwrap();
        let docs = vec![
            json!({ "id": "1", "name": "both", "stage_ids": [] }),
            json!({ "id": "2", "name": "first", "stage_ids": ["d1"] }),
            json!({ "id": "3", "name": "second", "stage_ids": ["d2"] }),
            json!({ "id": "4", "name": "unsaid" }),
        ];
        let mut q = query();
        q.filters = vec![Filter { field: "stage_ids".into(), op: FilterOp::In, value: json!(["d2"]) }];
        let page = run(docs, &columns, &q).unwrap();
        assert_eq!(names(&page), vec!["both", "second", "unsaid"]);
    }

    #[test]
    fn a_number_column_sorts_as_numbers() {
        let mut q = query();
        q.sort = vec![SortBy { field: "start_minute".into(), dir: Direction::Asc }];
        let page = run(docs(), &columns(), &q).unwrap();
        // 9, 10, 100 — a string sort would put 10 and 100 before 9, which is what every
        // start-list and place column would have shown.
        assert_eq!(
            page.rows.iter().map(|r| r["start_minute"].as_i64().unwrap()).collect::<Vec<_>>(),
            vec![9, 10, 100]
        );
    }

    #[test]
    fn sorting_names_ignores_case() {
        let mut q = query();
        q.sort = vec![SortBy { field: "name".into(), dir: Direction::Asc }];
        let page = run(docs(), &columns(), &q).unwrap();
        assert_eq!(names(&page), vec!["anna", "Béla", "Cili"]);
    }

    #[test]
    fn a_missing_value_sorts_last_not_first() {
        // Somebody with no card yet belongs after the ones who have one, in both
        // directions of the columns that *do* have values.
        let mut q = query();
        q.sort = vec![SortBy { field: "start_minute".into(), dir: Direction::Asc }];
        let mut with_gap = docs();
        with_gap.push(json!({ "id": "4", "name": "Dani" }));
        let page = run(with_gap, &columns(), &q).unwrap();
        assert_eq!(names(&page).last().unwrap(), "Dani");
    }

    #[test]
    fn search_only_looks_at_searchable_columns() {
        let mut q = query();
        // "DSE" is in `club`, which is searchable.
        q.q = Some("dse".into());
        assert_eq!(run(docs(), &columns(), &q).unwrap().total, 2);

        // A card number is not searchable, so typing one finds nothing rather than
        // returning a row whose reason for matching is invisible.
        q.q = Some("3".into());
        assert_eq!(run(docs(), &columns(), &q).unwrap().total, 0);
    }

    #[test]
    fn filters_compare_numbers_as_numbers() {
        let mut q = query();
        q.filters = vec![Filter {
            field: "start_minute".into(),
            op: FilterOp::Gt,
            value: json!(9),
        }];
        let page = run(docs(), &columns(), &q).unwrap();
        assert_eq!(page.total, 2, "10 and 100, not the string comparison");
    }

    #[test]
    fn empty_finds_what_has_not_been_filled_in() {
        let mut q = query();
        q.filters = vec![Filter {
            field: "si_card".into(),
            op: FilterOp::Empty,
            value: Value::Null,
        }];
        let page = run(docs(), &columns(), &q).unwrap();
        assert_eq!(names(&page), vec!["anna"]);
    }

    #[test]
    fn a_query_may_not_touch_a_column_that_did_not_say_it_could() {
        // Silently ignoring any of these would show somebody a list they believe is
        // sorted, filtered or grouped and is not.
        let mut sorting = query();
        sorting.sort = vec![SortBy { field: "note".into(), dir: Direction::Asc }];
        assert!(run(docs(), &columns(), &sorting).is_err());

        let mut filtering = query();
        filtering.filters = vec![Filter { field: "note".into(), op: FilterOp::Eq, value: json!("x") }];
        assert!(run(docs(), &columns(), &filtering).is_err());

        let mut grouping = query();
        grouping.group = Some("note".into());
        assert!(run(docs(), &columns(), &grouping).is_err());

        let mut unknown = query();
        unknown.sort = vec![SortBy { field: "nonsense".into(), dir: Direction::Asc }];
        assert!(run(docs(), &columns(), &unknown).is_err());
    }

    #[test]
    fn grouping_counts_the_whole_set_not_the_page() {
        let mut q = query();
        q.group = Some("club".into());
        q.size = Some(1);
        let page = run(docs(), &columns(), &q).unwrap();
        assert_eq!(page.rows.len(), 1, "one row on this page");
        // The heading says how big the class is, not how much of it fitted.
        assert_eq!(
            page.groups,
            vec![
                GroupCount { key: "DSE".into(), count: 2 },
                GroupCount { key: "TE".into(), count: 1 },
            ]
        );
    }

    #[test]
    fn grouping_by_two_columns_heads_each_combination_in_order() {
        let mut cols = columns();
        cols[2].groupable = true;
        let mut rows = docs();
        rows.push(json!({ "id": "4", "name": "Dóra", "club": "DSE", "start_minute": 10 }));
        let mut q = query();
        q.group = Some("club,start_minute".into());
        let page = run(rows, &cols, &q).unwrap();
        // Club first, then the minute as a number: 10 before 100.
        assert_eq!(
            page.groups,
            vec![
                GroupCount { key: "DSE\u{1f}10".into(), count: 2 },
                GroupCount { key: "DSE\u{1f}100".into(), count: 1 },
                GroupCount { key: "TE\u{1f}9".into(), count: 1 },
            ]
        );
        // Every field named must have said it can be grouped by.
        q.group = Some("club,note".into());
        assert!(run(docs(), &cols, &q).is_err());
    }

    #[test]
    fn paging_reports_the_total_before_the_page_was_cut() {
        let mut q = query();
        q.size = Some(2);
        let first = run(docs(), &columns(), &q).unwrap();
        assert_eq!((first.rows.len(), first.total), (2, 3));

        q.page = 1;
        let second = run(docs(), &columns(), &q).unwrap();
        assert_eq!((second.rows.len(), second.total), (1, 3));
    }

    #[test]
    fn a_page_past_the_end_is_empty_rather_than_an_error() {
        // A list can shrink under somebody sitting on page nine; answering with a failure
        // turns a stale tab into a broken one.
        let mut q = query();
        q.page = 99;
        let page = run(docs(), &columns(), &q).unwrap();
        assert!(page.rows.is_empty());
        assert_eq!(page.total, 3);
    }

    #[test]
    fn size_is_clamped_so_it_cannot_ask_for_everything() {
        let mut q = query();
        q.size = Some(100_000);
        assert_eq!(run(docs(), &columns(), &q).unwrap().size, MAX_SIZE);
        q.size = Some(0);
        assert_eq!(run(docs(), &columns(), &q).unwrap().size, 1);
    }

    #[test]
    fn several_sorts_compose_with_the_first_as_the_primary() {
        // Two people of one name, so the secondary sort has something to decide.
        let rows = vec![
            json!({ "id": "1", "name": "Anna", "start_minute": 20 }),
            json!({ "id": "2", "name": "Béla", "start_minute": 5 }),
            json!({ "id": "3", "name": "Anna", "start_minute": 10 }),
        ];
        let mut q = query();
        q.sort = vec![
            SortBy { field: "name".into(), dir: Direction::Asc },
            SortBy { field: "start_minute".into(), dir: Direction::Desc },
        ];
        let page = run(rows, &columns(), &q).unwrap();
        // Both Annas first, and within them the later start first.
        assert_eq!(names(&page), vec!["Anna", "Anna", "Béla"]);
        assert_eq!(
            page.rows.iter().map(|r| r["start_minute"].as_i64().unwrap()).collect::<Vec<_>>(),
            vec![20, 10, 5]
        );
    }

    /// The change trail's keys are the whole answer: which document, and when.
    #[test]
    fn the_newest_entry_per_document_comes_from_the_keys() {
        let newest = newest_by_document(vec![
            "_change:1:2026-08-11T10:00:00.000000000Z:1".to_owned(),
            "_change:1:2026-08-11T12:00:00.000000000Z:2".to_owned(),
            "_change:2:2026-08-11T11:00:00.000000000Z:3".to_owned(),
            // Not an entry at all — a document key that happens to sit in the same scan.
            "3".to_owned(),
        ]);
        assert_eq!(newest.get("1").unwrap(), "2026-08-11T12:00:00.000000000Z");
        assert_eq!(newest.get("2").unwrap(), "2026-08-11T11:00:00.000000000Z");
        assert_eq!(newest.get("3"), None);
    }

    #[test]
    fn recent_is_newest_first_and_carries_the_timestamp() {
        let mut newest = HashMap::new();
        newest.insert("1".to_owned(), "2026-08-11T10:00:00.000000000Z".to_owned());
        newest.insert("3".to_owned(), "2026-08-11T12:00:00.000000000Z".to_owned());

        let page = recent(docs(), &columns(), &newest, 0, 50);
        assert_eq!(
            page.rows.iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(),
            // 3 changed last, then 1; 2 has nothing in the trail and sorts last rather
            // than disappearing.
            vec!["3", "1", "2"]
        );
        assert_eq!(page.rows[0][MODIFIED_AT], json!("2026-08-11T12:00:00.000000000Z"));
        assert!(page.rows[2].get(MODIFIED_AT).is_none());
        assert_eq!(page.total, 3, "the count is documents, not entries");
    }

    #[test]
    fn recent_pages_and_never_returns_more_than_the_cap() {
        let newest = HashMap::new();
        let page = recent(docs(), &columns(), &newest, 1, 2);
        assert_eq!(page.rows.len(), 1, "the second page of three, two at a time");
        assert_eq!(page.page, 1);

        let page = recent(docs(), &columns(), &newest, 0, MAX_SIZE * 10);
        assert_eq!(page.size, MAX_SIZE, "asking for more is clamped, as a query is");
    }

    #[test]
    fn in_matches_any_of_the_ticked_values() {
        let mut q = query();
        q.filters = vec![Filter {
            field: "club".into(),
            op: FilterOp::In,
            value: json!(["DSE", "nothing"]),
        }];
        // `club` is groupable but not filterable in the test columns, so this also proves
        // the refusal still applies to the new operator.
        assert!(run(docs(), &columns(), &q).is_err());

        q.filters[0].field = "name".into();
        q.filters[0].value = json!(["anna", "Cili"]);
        let page = run(docs(), &columns(), &q).unwrap();
        assert_eq!(names(&page), vec!["anna", "Cili"]);
    }

    /// Nothing ticked is the state of a filter list before somebody chooses, and it has to
    /// mean "no filter" rather than "match nothing".
    #[test]
    fn an_empty_tick_list_hides_nothing() {
        let mut q = query();
        q.filters = vec![Filter { field: "name".into(), op: FilterOp::In, value: json!([]) }];
        assert_eq!(run(docs(), &columns(), &q).unwrap().total, 3);
    }

    #[test]
    fn distinct_values_are_counted_commonest_first() {
        let values = distinct_values(&docs(), "club", MAX_VALUES);
        assert_eq!(values[0].value, "DSE");
        assert_eq!(values[0].count, 2);
        assert_eq!(values[1].value, "TE");

        // A row with nothing in the column is its own value, because "not set" is a thing
        // to tick as much as any club is.
        let values = distinct_values(&docs(), "si_card", MAX_VALUES);
        assert!(values.iter().any(|v| v.value.is_empty() && v.count == 1));

        // And the list is capped rather than the request refused.
        assert_eq!(distinct_values(&docs(), "name", 2).len(), 2);
    }
}
