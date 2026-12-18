//! What a person says about themselves: their name, a nickname with a tag, and their SI cards.
//! `docs/ACTING_AS.md`, *People and organisations*.
//!
//! Kept beside the profile rather than in it, as the public profile is: `UserProfile` is
//! rewritten from every sign-in token, and what somebody typed must not be at its mercy.
//!
//! **The nickname** is `LastnameFirstname` (spaces dropped) until they change it, and carries a
//! three-digit **tag** that tells two people of one nickname apart — `#000` for the first to take
//! it, a free random one after. Unique per nickname, case aside (`nickname_tags`), reassigned
//! when the nickname changes. Shown as `KovacsAnna#000`.
//!
//! Routes: `GET`/`PUT {ME_PATH}/details`. Read by `/api/users` for everybody's names.

use std::sync::Arc;

use anyhow::Result;
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::api::ME_PATH;
use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

pub const DETAILS_SUFFIX: &str = "details";
const NAMESPACE: &str = "person_details";
/// `{nickname, lower case}#{tag}` → uid.
const TAGS: &str = "nickname_tags";
const NAME_MAX: usize = 60;
const NICKNAME_MAX: usize = 32;
const CARDS_MAX: usize = 20;

/// One SI card the person owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiCard {
    pub number: String,
    /// What they call it — "SIAC", "the old one".
    #[serde(default)]
    pub label: String,
}

/// What is stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonDetails {
    #[serde(default)]
    pub first_name: String,
    #[serde(default)]
    pub last_name: String,
    /// As they typed it; empty is "made from the name".
    #[serde(default)]
    pub nickname: String,
    /// The nickname the tag was given for, and the tag.
    #[serde(default)]
    pub tagged: Option<(String, u16)>,
    #[serde(default)]
    pub si_cards: Vec<SiCard>,
}

/// What the profile page and everybody else read.
#[derive(Debug, Clone, Serialize)]
pub struct PersonView {
    pub first_name: String,
    pub last_name: String,
    /// The nickname in force: theirs, or made from the name.
    pub nickname: String,
    /// Whether it is made from the name rather than typed.
    pub nickname_from_name: bool,
    pub tag: Option<String>,
    pub si_cards: Vec<SiCard>,
}

/// The change the profile page sends.
#[derive(Debug, Deserialize)]
pub struct PersonChange {
    pub first_name: String,
    pub last_name: String,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub si_cards: Vec<SiCard>,
}

/// `LastnameFirstname`, spaces and punctuation dropped.
pub fn nickname_from(first: &str, last: &str) -> String {
    format!("{last}{first}").chars().filter(|c| c.is_alphanumeric()).take(NICKNAME_MAX).collect()
}

impl PersonDetails {
    /// The nickname in force.
    pub fn nickname(&self) -> String {
        if self.nickname.trim().is_empty() { nickname_from(&self.first_name, &self.last_name) } else { self.nickname.clone() }
    }

    /// "Kovács Anna" — family name first, as Hungarian writes it — or `None` with no name given.
    pub fn full_name(&self) -> Option<String> {
        let name = format!("{} {}", self.last_name.trim(), self.first_name.trim()).trim().to_owned();
        (!name.is_empty()).then_some(name)
    }

    pub fn view(&self) -> PersonView {
        PersonView {
            first_name: self.first_name.clone(),
            last_name: self.last_name.clone(),
            nickname: self.nickname(),
            nickname_from_name: self.nickname.trim().is_empty(),
            tag: self.tagged.as_ref().map(|(_, tag)| format!("{tag:03}")),
            si_cards: self.si_cards.clone(),
        }
    }
}

pub async fn details(core: &Core, uid: &str) -> Result<Option<PersonDetails>> {
    core.get(NAMESPACE, uid).await
}

/// Several people's details at once, for a list of names.
pub async fn details_of(core: &Core, uids: &[&str]) -> Result<Vec<(String, PersonDetails)>> {
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    let found = core.mget::<PersonDetails>(NAMESPACE, uids, "$").await?;
    Ok(uids.iter().zip(found).filter_map(|(uid, d)| d.map(|d| ((*uid).to_owned(), d))).collect())
}

/// A tag for `nickname` held by nobody else: `000` if free, else a free random one.
async fn free_tag(core: &Core, nickname: &str, uid: &str) -> Result<u16> {
    let lower = nickname.to_lowercase();
    let holder = |tag: u16| {
        let key = format!("{lower}#{tag:03}");
        async move { core.get::<String>(TAGS, &key).await }
    };
    match holder(0).await? {
        None => return Ok(0),
        Some(held) if held == uid => return Ok(0),
        Some(_) => {}
    }
    use rand::RngExt;
    for _ in 0..64 {
        let tag = rand::rng().random_range(1..=999u16);
        match holder(tag).await? {
            None => return Ok(tag),
            Some(held) if held == uid => return Ok(tag),
            Some(_) => {}
        }
    }
    for tag in 1..=999u16 {
        if holder(tag).await?.is_none() {
            return Ok(tag);
        }
    }
    anyhow::bail!("every tag of this nickname is taken")
}

/// Saves `change` as `uid`'s details, giving their nickname a tag if it changed.
pub async fn save(core: &Core, uid: &str, change: PersonChange) -> ApiResult<PersonDetails> {
    let first = change.first_name.trim().to_owned();
    let last = change.last_name.trim().to_owned();
    let nickname: String = change.nickname.trim().to_owned();
    if first.chars().count() > NAME_MAX || last.chars().count() > NAME_MAX {
        return Err(ApiError::BadRequest(format!("a name is at most {NAME_MAX} characters")));
    }
    if nickname.chars().count() > NICKNAME_MAX || nickname.contains('#') || nickname.contains(char::is_whitespace) {
        return Err(ApiError::BadRequest(format!("a nickname is one word of at most {NICKNAME_MAX} characters, without #")));
    }
    if change.si_cards.len() > CARDS_MAX {
        return Err(ApiError::BadRequest(format!("at most {CARDS_MAX} cards")));
    }
    let mut cards: Vec<SiCard> = Vec::new();
    for card in change.si_cards {
        let number = card.number.trim().to_owned();
        if number.is_empty() || number.len() > 9 || !number.chars().all(|c| c.is_ascii_digit()) {
            return Err(ApiError::BadRequest(format!("{number:?} is not an SI card number")));
        }
        if !cards.iter().any(|c| c.number == number) {
            cards.push(SiCard { number, label: card.label.trim().chars().take(40).collect() });
        }
    }

    let held = details(core, uid).await?.unwrap_or_default();
    let mut next = PersonDetails { first_name: first, last_name: last, nickname, tagged: held.tagged.clone(), si_cards: cards };
    let wanted = next.nickname();
    if wanted.is_empty() {
        // No name and no nickname: nothing to tag; give back what was held.
        if let Some((old, tag)) = held.tagged.as_ref() {
            core.delete_untracked(TAGS, &format!("{}#{tag:03}", old.to_lowercase())).await?;
        }
        next.tagged = None;
    } else if held.tagged.as_ref().is_none_or(|(old, _)| old.to_lowercase() != wanted.to_lowercase()) {
        let tag = free_tag(core, &wanted, uid).await?;
        if let Some((old, old_tag)) = held.tagged.as_ref() {
            core.delete_untracked(TAGS, &format!("{}#{old_tag:03}", old.to_lowercase())).await?;
        }
        core.set_untracked(TAGS, &format!("{}#{tag:03}", wanted.to_lowercase()), &uid.to_owned()).await?;
        next.tagged = Some((wanted, tag));
    } else if let Some((_, tag)) = held.tagged {
        // The same nickname, perhaps in other capitals: same tag, the new spelling.
        next.tagged = Some((wanted, tag));
    }
    core.set_untracked(NAMESPACE, uid, &next).await?;
    Ok(next)
}

/// Forgets `uid`'s details and frees their tag — part of deleting the account.
pub async fn forget(core: &Core, uid: &str) -> Result<()> {
    if let Some(held) = details(core, uid).await?
        && let Some((nick, tag)) = held.tagged
    {
        core.delete_untracked(TAGS, &format!("{}#{tag:03}", nick.to_lowercase())).await?;
    }
    core.delete_untracked(NAMESPACE, uid).await
}

pub fn attach_person(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{ME_PATH}/{DETAILS_SUFFIX}"), get(read).put(write))
            .with_state(services),
    )
}

async fn read(State(services): State<Arc<Services>>, AuthUser(claims): AuthUser) -> ApiResult<Json<PersonView>> {
    let mut held = details(&services.core, &claims.sub).await?.unwrap_or_default();
    // Nothing typed yet: start from the name the sign-in carried, family name last as Google
    // gives it — a suggestion in the form, saved only when they save.
    if held.first_name.is_empty()
        && held.last_name.is_empty()
        && let Some(name) = claims.name.as_deref()
    {
        let mut parts = name.split_whitespace();
        held.first_name = parts.next().unwrap_or_default().to_owned();
        held.last_name = parts.collect::<Vec<_>>().join(" ");
    }
    Ok(Json(held.view()))
}

async fn write(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(change): Json<PersonChange>,
) -> ApiResult<Json<PersonView>> {
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(save(&services.core, &claims.sub, change).await?.view()))
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    fn change(first: &str, last: &str, nickname: &str) -> PersonChange {
        PersonChange { first_name: first.into(), last_name: last.into(), nickname: nickname.into(), si_cards: vec![] }
    }

    #[tokio::test]
    async fn the_first_of_a_nickname_is_000_and_the_next_gets_another_tag() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let anna = save(&core, "anna", change("Anna", "Kovács", "")).await.unwrap();
        assert_eq!(anna.nickname(), "KovácsAnna");
        assert_eq!(anna.view().tag.as_deref(), Some("000"));
        assert!(anna.view().nickname_from_name);

        // Another Kovács Anna: the same nickname, another tag.
        let other = save(&core, "anna2", change("Anna", "Kovács", "")).await.unwrap();
        let tag = other.view().tag.unwrap();
        assert_ne!(tag, "000");
        assert_eq!(tag.len(), 3);

        // Saving again keeps the tag; changing only capitals keeps it too.
        assert_eq!(save(&core, "anna", change("Anna", "Kovács", "")).await.unwrap().view().tag.as_deref(), Some("000"));
        assert_eq!(save(&core, "anna", change("Anna", "Kovács", "kovácsanna")).await.unwrap().view().tag.as_deref(), Some("000"));

        // A new nickname frees the old tag for somebody else.
        let renamed = save(&core, "anna", change("Anna", "Kovács", "Futó")).await.unwrap();
        assert_eq!(renamed.view().nickname, "Futó");
        assert_eq!(renamed.view().tag.as_deref(), Some("000"));
        let third = save(&core, "anna3", change("Anna", "Kovács", "")).await.unwrap();
        assert_eq!(third.view().tag.as_deref(), Some("000"), "the freed #000");
    }

    #[tokio::test]
    async fn cards_are_numbers_and_nicknames_are_one_word() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let mut c = change("Anna", "Kovács", "");
        c.si_cards = vec![
            SiCard { number: " 8012345 ".into(), label: "SIAC".into() },
            SiCard { number: "8012345".into(), label: "again".into() },
        ];
        let saved = save(&core, "anna", c).await.unwrap();
        assert_eq!(saved.si_cards, vec![SiCard { number: "8012345".into(), label: "SIAC".into() }]);
        let mut bad = change("Anna", "Kovács", "");
        bad.si_cards = vec![SiCard { number: "80a".into(), label: String::new() }];
        assert!(save(&core, "anna", bad).await.is_err());
        assert!(save(&core, "anna", change("Anna", "Kovács", "two words")).await.is_err());
        assert!(save(&core, "anna", change("Anna", "Kovács", "x#1")).await.is_err());
        forget(&core, "anna").await.unwrap();
        assert!(details(&core, "anna").await.unwrap().is_none());
    }
}
