//! `/robots.txt` and `/sitemap.xml`, for search engines.
//!
//! Answered by the server rather than shipped as files in the bundle, for two reasons: the
//! sitemap's worth is the **published races**, which only the database knows, and both name
//! the deployment's own address, which is whichever host the request arrived on
//! (`salg-o.hu`, a test system's) — a sitemap may only list URLs on its own host.
//!
//! A race is listed when it is public, not a demo, and has no password: exactly the pages a
//! stranger can read — its own page (`/info`) and its results. Nothing under `/api/` is
//! disallowed, because a crawler that renders a race's results page fetches them from there.
//!
//! **A race's page carries its own head.** Every client-rendered page is served one shell, whose
//! title and description are the home page's — so a link to a race previewed as Salg-O, and a
//! crawler that does not run scripts saw nothing of the race. For a public race without a
//! password, `/events/{handle}/info` and `/results` get the shell with the race's title,
//! description, preview tags, canonical address and a schema.org `SportsEvent` written in
//! ([`race_head`]). A demo gets them too, for link previews, plus `noindex`. Anything else — a
//! private race, a password, no such race — gets the shell untouched: the head must never say
//! more than the page would.
//!
//! **A finished race's results page carries its results**, as HTML for crawlers that do not run
//! scripts, from the midnight after its last day — `seo_results.rs`.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::{HeaderMap, HeaderValue, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use steel_event::Services;
use steel_event::event_handle::HandleCache;

use crate::preview::{Card, Shape};

/// How long a sitemap's list of races is reused: a crawler asks rarely, and the list is a
/// scan of every event.
const FRESH_FOR: Duration = Duration::from_secs(600);

/// The pages that are always there, beside the races.
const STATIC_PATHS: &[&str] = &["/", "/events", "/privacy", "/terms", "/rules", "/about", "/support"];

/// Pages that are somebody's own or a step of signing in: nothing a search should land on.
const PRIVATE_PATHS: &[&str] = &[
    "/super-admin",
    "/profile",
    "/login",
    "/register",
    "/auth/",
    "/desktop-sign-in",
    "/pair",
    "/venue",
    "/local-network",
];

#[derive(Clone)]
struct Seo {
    services: Arc<Services>,
    cached: Arc<Mutex<Option<(Instant, Published)>>>,
    handles: HandleCache,
    /// Rendered pictures, by what is on them: a crawler asks for one again and again.
    pictures: Arc<Mutex<HashMap<u64, Arc<Vec<u8>>>>>,
}

/// What the sitemap lists beside the fixed pages: published races and public organisations,
/// by slug.
#[derive(Debug, Clone, Default)]
struct Published {
    races: Vec<String>,
    orgs: Vec<String>,
    people: Vec<String>,
}

/// How many pictures are kept before the cache starts again.
const PICTURES_KEPT: usize = 256;

/// Mounts both routes on `app`.
pub fn attach(app: Router, services: Arc<Services>) -> Router {
    let seo = Seo {
        services,
        cached: Arc::default(),
        handles: HandleCache::default(),
        pictures: Arc::default(),
    };
    app.merge(
        Router::new()
            .route("/robots.txt", get(robots))
            .route("/sitemap.xml", get(sitemap))
            .route("/events/{handle}/info", get(race_page))
            .route("/events/{handle}/results", get(race_page))
            .route("/events/{handle}/preview.png", get(race_picture))
            .route("/organisations/{handle}", get(org_page))
            .route("/organisations/{handle}/info", get(org_page))
            .route("/organisations/{handle}/preview.png", get(org_picture))
            .route("/users/{handle}", get(person_page))
            .route("/users/{handle}/preview.png", get(person_picture))
            .with_state(seo),
    )
}

async fn robots(headers: HeaderMap) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        robots_txt(&origin(&headers)),
    )
}

async fn sitemap(State(seo): State<Seo>, headers: HeaderMap) -> impl IntoResponse {
    let published = seo.published().await;
    (
        [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
        sitemap_xml(&origin(&headers), &published.races, &published.orgs, &published.people),
    )
}

/// A race's page: the shell with the race's head written in, when it is one anybody may read.
async fn race_page(State(seo): State<Seo>, Path(handle): Path<String>, headers: HeaderMap, uri: Uri) -> Response {
    let results = uri.path().ends_with("/results");
    let Some(race) = seo.public_race(&handle).await else {
        return crate::frontend::serve(uri).await;
    };
    let Some(shell) = crate::frontend::shell() else {
        return crate::frontend::serve(uri).await;
    };
    let page = race_head(&shell, &race, &origin(&headers), results);
    // A finished race's results page carries the results as HTML, for crawlers that do not
    // run scripts (`seo_results`). Not a demo: those are not indexed anyway.
    if results
        && !race.demo
        && !race.unlisted
        && crate::seo_results::is_over(race.last.as_deref(), &crate::seo_results::budapest_today())
        && let Ok(Some(event)) = seo.services.events.get(&race.id).await
        && let Some(block) = crate::seo_results::block(&seo.services, &event).await
    {
        return html(crate::seo_results::write_into(&page, &block));
    }
    html(page)
}

fn html(page: String) -> Response {
    let mut response = Response::new(Body::from(page));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

/// `?size=og|square|story`, and `?download=1` to be handed it as a file.
#[derive(Debug, serde::Deserialize)]
struct PictureQuery {
    size: Option<String>,
    download: Option<String>,
}

/// A public race's picture — 404 for anything its page would not show.
async fn race_picture(
    State(seo): State<Seo>,
    Path(handle): Path<String>,
    Query(query): Query<PictureQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(race) = seo.public_race(&handle).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let card = race_card(&race, &origin(&headers));
    seo.picture(card, &race.slug, query).await
}

/// A public organisation's page: the shell with its own head.
async fn org_page(State(seo): State<Seo>, Path(handle): Path<String>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(org) = seo.public_org(&handle).await else {
        return crate::frontend::serve(uri).await;
    };
    let Some(shell) = crate::frontend::shell() else {
        return crate::frontend::serve(uri).await;
    };
    html(org_head(&shell, &org, &origin(&headers)))
}

async fn org_picture(
    State(seo): State<Seo>,
    Path(handle): Path<String>,
    Query(query): Query<PictureQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(org) = seo.public_org(&handle).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let card = org_card(&org, &origin(&headers));
    seo.picture(card, &org.slug, query).await
}

/// A switched-on public profile's page: the shell with the person's own head.
async fn person_page(State(seo): State<Seo>, Path(handle): Path<String>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(person) = seo.public_person(&handle).await else {
        return crate::frontend::serve(uri).await;
    };
    let Some(shell) = crate::frontend::shell() else {
        return crate::frontend::serve(uri).await;
    };
    html(person_head(&shell, &person, &origin(&headers)))
}

async fn person_picture(
    State(seo): State<Seo>,
    Path(handle): Path<String>,
    Query(query): Query<PictureQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(person) = seo.public_person(&handle).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let card = person_card(&person, &origin(&headers));
    seo.picture(card, &person.handle, query).await
}

/// What an organisation's head says about it.
#[derive(Debug, Clone, Default)]
struct Org {
    name: String,
    slug: String,
    description: String,
    website: String,
}

/// What a race's head says about it.
#[derive(Debug, Clone, Default)]
struct Race {
    id: String,
    name: String,
    slug: String,
    demo: bool,
    /// A testers' race (`steel_event::testers`): its page says `noindex`.
    unlisted: bool,
    first: Option<String>,
    last: Option<String>,
    /// Public organisations: name and slug.
    organisers: Vec<(String, String)>,
}

impl Seo {
    /// A picture, from the cache or drawn — on a blocking thread, since drawing is a few
    /// hundred milliseconds of arithmetic.
    async fn picture(&self, card: Card, slug: &str, query: PictureQuery) -> Response {
        let shape = Shape::parse(query.size.as_deref());
        let mut hasher = DefaultHasher::new();
        (&card, shape).hash(&mut hasher);
        let key = hasher.finish();
        let held = self.pictures.lock().unwrap().get(&key).cloned();
        let bytes = match held {
            Some(bytes) => bytes,
            None => match tokio::task::spawn_blocking(move || crate::preview::png(&card, shape)).await {
                Ok(Ok(bytes)) => {
                    let bytes = Arc::new(bytes);
                    let mut pictures = self.pictures.lock().unwrap();
                    if pictures.len() >= PICTURES_KEPT {
                        pictures.clear();
                    }
                    pictures.insert(key, bytes.clone());
                    bytes
                }
                Ok(Err(e)) => {
                    tracing::warn!("could not draw a preview picture: {e:#}");
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
                Err(e) => {
                    tracing::warn!("the preview picture's thread failed: {e}");
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
            },
        };
        let mut response = Response::new(Body::from(bytes.as_ref().clone()));
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
        // An hour: the address carries a version of what is on it (`picture_url`), so a
        // renamed race is a new address rather than a stale picture.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600"));
        if query.download.is_some()
            && let Ok(value) = HeaderValue::from_str(&format!(
                "attachment; filename=\"{slug}-{}.png\"",
                shape.name()
            ))
        {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        response
    }

    /// The profile behind `handle`, when its owner switched it on — as nobody in particular
    /// sees it.
    async fn public_person(&self, handle: &str) -> Option<steel_event::public_profile::ProfilePage> {
        steel_event::public_profile::page(&self.services, handle, None).await.ok()?
    }

    /// The organisation behind `handle`, when it is public.
    async fn public_org(&self, handle: &str) -> Option<Org> {
        let org = self.services.orgs.find(handle).await.ok()??;
        if org.visibility != steel_event::Visibility::Public {
            return None;
        }
        Some(Org { name: org.name, slug: org.slug, description: org.description, website: org.website })
    }

    /// The race behind `handle`, when anybody may read it without a password.
    async fn public_race(&self, handle: &str) -> Option<Race> {
        let id = steel_event::event_handle::resolve(&self.services, &self.handles, handle).await?;
        let event = self.services.events.get(&id).await.ok()??;
        if event.visibility != steel_event::Visibility::Public || !event.passwords().is_empty() {
            return None;
        }
        let public = steel_event::api::PublicEvent::of(&event);
        let first = public.days.as_ref().map(|d| d.first.clone()).or(public.date.clone());
        let last = public.days.as_ref().map(|d| d.last.clone()).or(first.clone());
        let mut organisers: Vec<(String, String)> = Vec::new();
        for org_id in event.organiser_ids() {
            if let Ok(Some(org)) = self.services.orgs.get(&org_id).await
                && org.visibility == steel_event::Visibility::Public
                && !organisers.iter().any(|(_, slug)| *slug == org.slug)
            {
                organisers.push((org.name, org.slug));
            }
        }
        // A testers' race is kept out of search engines as a demo is.
        let unlisted = steel_event::testers::Testers::load(&self.services.orgs).await.map(|t| t.hides(&event, None)).unwrap_or(false);
        Some(Race { id: event.id, name: event.name, slug: event.slug, demo: event.demo, unlisted, first, last, organisers })
    }
}

const MONTHS: [&str; 12] = [
    "január", "február", "március", "április", "május", "június", "július", "augusztus",
    "szeptember", "október", "november", "december",
];

/// `2026-08-19` as Hungarian writes it, `2026. augusztus 19.`; anything else as it came.
fn hungarian_day(iso: &str) -> String {
    let parts: Vec<&str> = iso.splitn(3, '-').collect();
    match parts.as_slice() {
        [y, m, d] => match (m.parse::<usize>(), d.parse::<u32>()) {
            (Ok(m @ 1..=12), Ok(d)) => format!("{y}. {} {d}.", MONTHS[m - 1]),
            _ => iso.to_owned(),
        },
        _ => iso.to_owned(),
    }
}

fn when(race: &Race) -> Option<String> {
    let first = race.first.as_deref()?;
    Some(match race.last.as_deref() {
        Some(last) if last != first => format!("{} – {}", hungarian_day(first), hungarian_day(last)),
        _ => hungarian_day(first),
    })
}

/// Everything a page's head says about what is on it.
struct Head {
    title: String,
    description: String,
    /// The page's own address, by slug.
    url: String,
    image: String,
    image_alt: String,
    noindex: bool,
    json_ld: serde_json::Value,
}

/// The shell with `head` written in: title, description, the preview tags (`og:*`,
/// `twitter:*`) with the page's own picture, a canonical address and its structured data.
/// The shell's own tags are rewritten in place rather than added beside, since a crawler takes
/// the first `<title>` and a preview the first `og:title`.
fn write_head(shell: &str, head: &Head) -> String {
    let (width, height) = Shape::Og.size();
    let mut html = replace_between(shell, "<title>", "</title>", &escape(&head.title));
    for (attribute, value) in [
        ("name=\"description\"", head.description.clone()),
        ("property=\"og:title\"", head.title.clone()),
        ("property=\"og:description\"", head.description.clone()),
        ("property=\"og:image\"", head.image.clone()),
        ("property=\"og:image:secure_url\"", head.image.clone()),
        ("property=\"og:image:width\"", width.to_string()),
        ("property=\"og:image:height\"", height.to_string()),
        ("property=\"og:image:alt\"", head.image_alt.clone()),
        ("name=\"twitter:title\"", head.title.clone()),
        ("name=\"twitter:description\"", head.description.clone()),
        ("name=\"twitter:image\"", head.image.clone()),
        ("name=\"twitter:image:alt\"", head.image_alt.clone()),
    ] {
        html = replace_content(&html, attribute, &escape(&value));
    }
    // `</` would end the script element early, whatever the JSON around it says.
    let json_ld = head.json_ld.to_string().replace("</", "<\\/");
    let mut extra = format!(
        "<link rel=\"canonical\" href=\"{0}\"/><meta property=\"og:url\" content=\"{0}\"/>",
        escape(&head.url)
    );
    if head.noindex {
        extra.push_str("<meta name=\"robots\" content=\"noindex\"/>");
    }
    extra.push_str(&format!("<script type=\"application/ld+json\">{json_ld}</script>"));
    match html.find("</head>") {
        Some(at) => html.insert_str(at, &extra),
        None => html.push_str(&extra),
    }
    html
}

/// A picture's address, with a version of what is on it: Facebook and the rest keep a
/// picture by its address for weeks, so a renamed race needs a new one.
fn picture_url(origin: &str, path: &str, card: &Card) -> String {
    let mut hasher = DefaultHasher::new();
    card.hash(&mut hasher);
    format!("{origin}{path}/preview.png?v={:x}", hasher.finish() & 0xffff_ffff)
}

fn host_of(origin: &str) -> String {
    origin.trim_start_matches("https://").to_owned()
}

fn race_card(race: &Race, origin: &str) -> Card {
    let organisers = race.organisers.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
    Card {
        title: race.name.clone(),
        line: when(race),
        note: (!organisers.is_empty()).then(|| format!("Rendező: {organisers}")),
        demo: race.demo,
        host: host_of(origin),
    }
}

/// The shell with `race`'s head, its structured data a schema.org `SportsEvent`.
fn race_head(shell: &str, race: &Race, origin: &str, results: bool) -> String {
    let date = when(race);
    let organisers = race.organisers.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
    let title = match (results, &date) {
        (true, _) => format!("{} – eredmények · Salg-O", race.name),
        (false, Some(date)) => format!("{} · {date} · Salg-O", race.name),
        (false, None) => format!("{} · Salg-O", race.name),
    };
    let mut description = if results {
        format!("{} eredményei, rajtlistái és részidői", race.name)
    } else {
        format!("{}: tájfutóverseny", race.name)
    };
    if let Some(date) = &date {
        description.push_str(&format!(", {date}"));
    }
    // A Hungarian date ends in its own full stop.
    if !description.ends_with('.') {
        description.push('.');
    }
    if !organisers.is_empty() {
        description.push_str(&format!(" Rendező: {organisers}."));
    }
    if !results {
        description.push_str(" Eredmények, rajtlisták és részidők a Salg-O-n.");
    }
    let page = if results { "results" } else { "info" };
    let path = format!("/events/{}", race.slug);
    let image = picture_url(origin, &path, &race_card(race, origin));

    let mut event = serde_json::json!({
        "@context": "https://schema.org",
        "@type": "SportsEvent",
        "name": race.name,
        "url": format!("{origin}{path}/info"),
        "sport": "Orienteering",
        "description": description,
        "eventAttendanceMode": "https://schema.org/OfflineEventAttendanceMode",
        "eventStatus": "https://schema.org/EventScheduled",
        "image": image,
    });
    if let Some(first) = &race.first {
        event["startDate"] = first.clone().into();
        event["endDate"] = race.last.clone().unwrap_or_else(|| first.clone()).into();
    }
    if !race.organisers.is_empty() {
        event["organizer"] = race
            .organisers
            .iter()
            .map(|(name, slug)| {
                serde_json::json!({ "@type": "SportsOrganization", "name": name, "url": format!("{origin}/organisations/{slug}/info") })
            })
            .collect::<Vec<_>>()
            .into();
    }
    let image_alt = match &date {
        Some(date) => format!("{} – {date}", race.name),
        None => race.name.clone(),
    };
    write_head(
        shell,
        &Head {
            title,
            description,
            url: format!("{origin}{path}/{page}"),
            image,
            image_alt,
            noindex: race.demo || race.unlisted,
            json_ld: event,
        },
    )
}

fn person_card(person: &steel_event::public_profile::ProfilePage, origin: &str) -> Card {
    let clubs = person.organisations.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(", ");
    Card {
        title: person.name.clone(),
        line: Some(if person.competitions.is_empty() { "Salg-O profil".into() } else { "Versenyszervező".into() }),
        note: first_sentence(&person.bio).or_else(|| (!clubs.is_empty()).then_some(clubs)),
        demo: false,
        host: host_of(origin),
    }
}

/// The shell with a person's head, its structured data a schema.org `Person`.
fn person_head(shell: &str, person: &steel_event::public_profile::ProfilePage, origin: &str) -> String {
    let path = format!("/users/{}", person.handle);
    let description = match person.bio.trim() {
        "" => format!("{} profilja a Salg-O-n: az általa szervezett versenyek és egyesületei.", person.name),
        own => own.chars().take(240).collect(),
    };
    let mut ld = serde_json::json!({
        "@context": "https://schema.org",
        "@type": "Person",
        "name": person.name,
        "url": format!("{origin}{path}"),
    });
    if !person.organisations.is_empty() {
        ld["memberOf"] = person
            .organisations
            .iter()
            .map(|o| serde_json::json!({ "@type": "SportsOrganization", "name": o.name, "url": format!("{origin}/organisations/{}/info", o.slug) }))
            .collect::<Vec<_>>()
            .into();
    }
    write_head(
        shell,
        &Head {
            title: format!("{} · Salg-O", person.name),
            description,
            url: format!("{origin}{path}"),
            image: picture_url(origin, &path, &person_card(person, origin)),
            image_alt: person.name.clone(),
            noindex: false,
            json_ld: ld,
        },
    )
}

/// What an organisation's picture says: its name, and its own first sentence or what it is.
fn org_card(org: &Org, origin: &str) -> Card {
    Card {
        title: org.name.clone(),
        line: Some("Versenyek, eredmények, rajtlisták".into()),
        note: first_sentence(&org.description),
        demo: false,
        host: host_of(origin),
    }
}

fn first_sentence(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let end = text.find(['.', '!', '?', '\n']).map_or(text.len(), |at| at + 1);
    Some(text[..end].trim().to_owned())
}

/// The shell with an organisation's head, its structured data a `SportsOrganization`.
fn org_head(shell: &str, org: &Org, origin: &str) -> String {
    let path = format!("/organisations/{}", org.slug);
    let description = match org.description.trim() {
        "" => format!("{} versenyei, eredményei és rajtlistái a Salg-O-n.", org.name),
        own => {
            let own: String = own.chars().take(240).collect();
            format!("{own} — versenyek, eredmények és rajtlisták a Salg-O-n.")
        }
    };
    let mut ld = serde_json::json!({
        "@context": "https://schema.org",
        "@type": "SportsOrganization",
        "name": org.name,
        "url": format!("{origin}{path}/info"),
        "sport": "Orienteering",
    });
    if org.website.starts_with("https://") || org.website.starts_with("http://") {
        ld["sameAs"] = org.website.clone().into();
    }
    write_head(
        shell,
        &Head {
            title: format!("{} · Salg-O", org.name),
            description,
            url: format!("{origin}{path}/info"),
            image: picture_url(origin, &path, &org_card(org, origin)),
            image_alt: org.name.clone(),
            noindex: false,
            json_ld: ld,
        },
    )
}

/// `html` with the text between the first `open` and the `close` after it replaced.
fn replace_between(html: &str, open: &str, close: &str, with: &str) -> String {
    let Some(start) = html.find(open).map(|at| at + open.len()) else { return html.to_owned() };
    let Some(end) = html[start..].find(close).map(|at| start + at) else { return html.to_owned() };
    format!("{}{with}{}", &html[..start], &html[end..])
}

/// `html` with the `content` of the first `<meta …>` carrying `attribute` replaced.
fn replace_content(html: &str, attribute: &str, with: &str) -> String {
    let Some(tag) = html.find(&format!("<meta {attribute}")) else { return html.to_owned() };
    let Some(open) = html[tag..].find("content=\"").map(|at| tag + at + "content=\"".len()) else {
        return html.to_owned();
    };
    let Some(close) = html[open..].find('"').map(|at| open + at) else { return html.to_owned() };
    format!("{}{with}{}", &html[..open], &html[close..])
}

impl Seo {
    async fn published(&self) -> Published {
        if let Some((at, published)) = self.cached.lock().unwrap().as_ref()
            && at.elapsed() < FRESH_FOR
        {
            return published.clone();
        }
        // A testers' race is in no list (`steel_event::testers`); with none known, none is.
        let testers = steel_event::testers::Testers::load(&self.services.orgs).await.unwrap_or_default();
        let races: Vec<String> = match self.services.events.list_public().await {
            Ok(events) => events
                .into_iter()
                .filter(|e| !e.demo && e.passwords().is_empty() && !testers.hides(e, None))
                .map(|e| e.slug)
                .collect(),
            Err(e) => {
                // A sitemap with only the fixed pages beats an error a crawler remembers.
                tracing::warn!("sitemap: could not list public events: {e:#}");
                return Published::default();
            }
        };
        let orgs = match self.services.orgs.list_public().await {
            Ok(orgs) => orgs.into_iter().map(|o| o.slug).collect(),
            Err(e) => {
                tracing::warn!("sitemap: could not list public organisations: {e:#}");
                Vec::new()
            }
        };
        let people = match steel_event::public_profile::published_handles(&self.services.core).await {
            Ok(handles) => handles,
            Err(e) => {
                tracing::warn!("sitemap: could not list public profiles: {e:#}");
                Vec::new()
            }
        };
        let published = Published { races, orgs, people };
        *self.cached.lock().unwrap() = Some((Instant::now(), published.clone()));
        published
    }
}

/// `https://` plus the request's host, when it is a plain host name; the production
/// address otherwise, so a forged `Host` cannot write itself into the answer.
fn origin(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .filter(|h| {
            !h.is_empty()
                && h.len() <= 253
                && h.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        })
        .unwrap_or("salg-o.hu");
    format!("https://{host}")
}

fn robots_txt(origin: &str) -> String {
    let mut out = String::from("User-agent: *\nAllow: /\n");
    for path in PRIVATE_PATHS {
        out.push_str(&format!("Disallow: {path}\n"));
    }
    out.push_str(&format!("\nSitemap: {origin}/sitemap.xml\n"));
    out
}

fn sitemap_xml(origin: &str, slugs: &[String], orgs: &[String], people: &[String]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    let races = slugs
        .iter()
        .flat_map(|slug| [format!("/events/{slug}/info"), format!("/events/{slug}/results")]);
    let orgs = orgs.iter().map(|slug| format!("/organisations/{slug}/info"));
    let people = people.iter().map(|handle| format!("/users/{handle}"));
    for path in STATIC_PATHS.iter().map(|p| p.to_string()).chain(races).chain(orgs).chain(people) {
        out.push_str(&format!(
            "  <url><loc>{}</loc></url>\n",
            escape(&format!("{origin}{path}"))
        ));
    }
    out.push_str("</urlset>\n");
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn host(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn the_origin_is_the_requests_host_unless_it_is_not_a_host() {
        assert_eq!(
            origin(&host("steel.meshons.hu")),
            "https://steel.meshons.hu"
        );
        assert_eq!(origin(&host("localhost:8080")), "https://localhost:8080");
        assert_eq!(origin(&host("evil.com/<x>")), "https://salg-o.hu");
        assert_eq!(origin(&HeaderMap::new()), "https://salg-o.hu");
    }

    #[test]
    fn the_sitemap_lists_the_fixed_pages_then_each_race() {
        let xml = sitemap_xml("https://salg-o.hu", &["salgo-kupa-2026-1a2b3c4d".into()], &["dornyay-668c174e".into()], &["kovacs-anna-1a2b3c4d".into()]);
        assert!(xml.contains("<loc>https://salg-o.hu/users/kovacs-anna-1a2b3c4d</loc>"));
        assert!(xml.contains("<loc>https://salg-o.hu/organisations/dornyay-668c174e/info</loc>"));
        assert!(xml.contains("<loc>https://salg-o.hu/</loc>"));
        assert!(xml.contains("<loc>https://salg-o.hu/events</loc>"));
        assert!(
            xml.contains("<loc>https://salg-o.hu/events/salgo-kupa-2026-1a2b3c4d/results</loc>")
        );
        assert!(xml.contains("<loc>https://salg-o.hu/events/salgo-kupa-2026-1a2b3c4d/info</loc>"));
        assert_eq!(escape("a&b"), "a&amp;b");
    }

    const SHELL: &str = "<html><head><title>Salg-O – home</title><meta name=\"description\" content=\"home\"/><meta property=\"og:title\" content=\"home\"/><meta property=\"og:description\" content=\"home\"/><meta name=\"twitter:title\" content=\"home\"/><meta name=\"twitter:description\" content=\"home\"/></head><body></body></html>";

    fn race() -> Race {
        Race {
            id: "bdfa2658".into(),
            name: "Salgó Kupa <2026>".into(),
            slug: "salgo-kupa-2026-bdfa2658".into(),
            demo: false,
            unlisted: false,
            first: Some("2026-08-19".into()),
            last: Some("2026-08-21".into()),
            organisers: vec![("Salgótarjáni Dornyay SE".into(), "dornyay".into())],
        }
    }

    #[test]
    fn a_races_page_carries_its_own_head() {
        let html = race_head(SHELL, &race(), "https://salg-o.hu", false);
        assert!(html.contains("<title>Salgó Kupa &lt;2026&gt; · 2026. augusztus 19. – 2026. augusztus 21. · Salg-O</title>"), "{html}");
        assert!(!html.contains("home"), "every home tag rewritten: {html}");
        assert!(html.contains("augusztus 21. Rendező: Salgótarjáni Dornyay SE."), "one full stop after the date: {html}");
        assert!(html.contains("<link rel=\"canonical\" href=\"https://salg-o.hu/events/salgo-kupa-2026-bdfa2658/info\"/>"));
        assert!(!html.contains("noindex"));
        let start = html.find("application/ld+json\">").unwrap() + "application/ld+json\">".len();
        let end = start + html[start..].find("</script>").unwrap();
        let ld: serde_json::Value = serde_json::from_str(&html[start..end]).unwrap();
        assert_eq!(ld["@type"], "SportsEvent");
        assert_eq!(ld["startDate"], "2026-08-19");
        assert_eq!(ld["endDate"], "2026-08-21");
        assert_eq!(ld["organizer"][0]["url"], "https://salg-o.hu/organisations/dornyay/info");
    }

    #[test]
    fn a_demo_previews_but_is_not_indexed_and_results_name_themselves() {
        let demo = Race { demo: true, ..race() };
        let html = race_head(SHELL, &demo, "https://salg-o.hu", true);
        assert!(html.contains("<meta name=\"robots\" content=\"noindex\"/>"));
        assert!(html.contains("<title>Salgó Kupa &lt;2026&gt; – eredmények · Salg-O</title>"));
        assert!(html.contains("/events/salgo-kupa-2026-bdfa2658/results\"/>"));
    }

    #[test]
    fn a_script_end_in_a_name_cannot_close_the_structured_data() {
        let sneaky = Race { name: "x</script><script>alert(1)</script>".into(), ..race() };
        let html = race_head(SHELL, &sneaky, "https://salg-o.hu", false);
        assert!(!html.contains("</script><script>alert(1)"), "{html}");
    }

    const SHELL_WITH_PICTURE: &str = "<html><head><title>home</title><meta property=\"og:image\" content=\"https://salg-o.hu/og-image.png\"/><meta property=\"og:image:width\" content=\"2048\"/><meta property=\"og:image:height\" content=\"1000\"/><meta name=\"twitter:image\" content=\"https://salg-o.hu/og-image.png\"/></head><body></body></html>";

    #[test]
    fn a_race_shows_its_own_picture_whose_address_changes_with_it() {
        let html = race_head(SHELL_WITH_PICTURE, &race(), "https://salg-o.hu", false);
        assert!(!html.contains("og-image.png"), "{html}");
        assert!(html.contains("<meta property=\"og:image\" content=\"https://salg-o.hu/events/salgo-kupa-2026-bdfa2658/preview.png?v="));
        assert!(html.contains("<meta property=\"og:image:width\" content=\"1200\"/>"));
        assert!(html.contains("<meta property=\"og:image:height\" content=\"630\"/>"));
        let renamed = Race { name: "Salgó Kupa 2027".into(), ..race() };
        assert_ne!(
            picture_url("https://salg-o.hu", "/events/x", &race_card(&race(), "https://salg-o.hu")),
            picture_url("https://salg-o.hu", "/events/x", &race_card(&renamed, "https://salg-o.hu")),
        );
    }

    #[test]
    fn an_organisation_page_names_the_organisation() {
        let org = Org {
            name: "Salgótarjáni Dornyay SE".into(),
            slug: "dornyay-668c174e".into(),
            description: "Tájfutó egyesület Salgótarjánban. Alapítva 1950.".into(),
            website: "https://dornyayse.hu".into(),
        };
        let html = org_head(SHELL, &org, "https://salg-o.hu");
        assert!(html.contains("<title>Salgótarjáni Dornyay SE · Salg-O</title>"));
        assert!(html.contains("Tájfutó egyesület Salgótarjánban. Alapítva 1950. — versenyek"));
        assert!(html.contains("\"@type\":\"SportsOrganization\""));
        assert!(html.contains("\"sameAs\":\"https://dornyayse.hu\""));
        assert_eq!(org_card(&org, "https://salg-o.hu").note.as_deref(), Some("Tájfutó egyesület Salgótarjánban."));
    }

    #[test]
    fn robots_points_at_the_sitemap_and_leaves_the_api_open() {
        let txt = robots_txt("https://salg-o.hu");
        assert!(txt.ends_with("Sitemap: https://salg-o.hu/sitemap.xml\n"));
        assert!(!txt.contains("/api"));
        assert!(txt.contains("Disallow: /super-admin\n"));
    }
}
