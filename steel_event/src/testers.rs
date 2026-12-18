//! **Organisations that test.** An administrator marks one (`Organisation::testers`), and from
//! then every race its members own, and every race it organises or holds a grant on, is left
//! out of whatever lists races for people outside it: the public directory, the signed-in
//! list, an organisation's and a person's public page, the sitemap. Nothing else changes — a
//! race stays public, private or behind its password, and its link opens for whoever it would
//! have opened for.
//!
//! **And what they make deletes itself** ([`sweep`]): a race of theirs made after the
//! organisation was marked goes to the bin [`LIFETIME_DAYS`] days after its last change — the
//! bin, so a mark put on the wrong organisation loses nothing (`crate::bin`, ninety days). A
//! race from before the mark is hidden and never deleted: somebody who joins the testers
//! brings their earlier races under the hiding, and those are not this rule's to remove.
//!
//! Worked out when a list is built, from the organisations as they are: marking one hides what
//! its members made before, and unmarking shows it again. Nobody but an administrator is told
//! an organisation is marked.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;

use crate::event::{Event, OrgGrant};
use crate::org::OrgStore;
use crate::Role;

/// Days a testers' race lives after its last change.
pub const LIFETIME_DAYS: i64 = 7;
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// The marked organisations, each with who is in it.
#[derive(Debug, Default, Clone)]
pub struct Testers {
    members: HashMap<String, HashSet<String>>,
    since: HashMap<String, String>,
}

impl Testers {
    pub async fn load(orgs: &OrgStore) -> Result<Self> {
        Ok(Self::of(&orgs.all().await?))
    }

    pub fn of(orgs: &[crate::org::Organisation]) -> Self {
        let marked = || orgs.iter().filter(|o| o.testers);
        Self {
            members: marked().map(|o| (o.id.clone(), o.members.keys().cloned().collect())).collect(),
            since: marked().filter_map(|o| Some((o.id.clone(), o.testers_since.clone()?))).collect(),
        }
    }

    /// Whether `org` is one of them.
    pub fn is(&self, org: &str) -> bool {
        self.members.contains_key(org)
    }

    /// Whether a race is kept out of a list read by `viewer` — nobody, for a list anybody
    /// reads: it is a marked organisation's, or one of its members owns it, and the viewer is
    /// in none of those.
    pub fn hides_parts(&self, members: &BTreeMap<String, Role>, grants: &[OrgGrant], organisers: &[String], viewer: Option<&str>) -> bool {
        if self.members.is_empty() {
            return false;
        }
        let mut theirs = self.members.iter().filter(|(org, people)| {
            organisers.contains(org)
                || grants.iter().any(|g| &g.org_id == *org)
                || members.iter().any(|(uid, role)| *role == Role::Owner && people.contains(uid))
        });
        let mut any = false;
        let seen = theirs.any(|(_, people)| {
            any = true;
            viewer.is_some_and(|uid| people.contains(uid))
        });
        any && !seen
    }

    pub fn hides(&self, event: &Event, viewer: Option<&str>) -> bool {
        self.hides_parts(&event.members, &event.org_grants, &event.organisers, viewer)
    }

    /// Whether a race was made as a testers' one: it is theirs, and every organisation that
    /// makes it so was marked before it was created.
    fn made_as_theirs(&self, event: &Event) -> bool {
        let mut theirs = self.members.iter().filter(|(org, people)| {
            event.organisers.contains(org)
                || event.org_grants.iter().any(|g| &g.org_id == *org)
                || event.members.iter().any(|(uid, role)| *role == Role::Owner && people.contains(uid))
        });
        let created = parse(&event.created_at);
        let mut any = false;
        let all_before = theirs.all(|(org, _)| {
            any = true;
            matches!((self.since.get(org).and_then(|s| parse(s)), created), (Some(since), Some(created)) if since <= created)
        });
        any && all_before
    }
}

fn parse(ts: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(ts).ok().map(|t| t.with_timezone(&chrono::Utc))
}

/// One pass: every testers' race made since its organisation was marked, and unchanged for
/// [`LIFETIME_DAYS`] days, goes to the bin. Never one a machine is running.
pub async fn sweep(services: &std::sync::Arc<crate::services::Services>) -> Result<usize> {
    sweep_at(services, chrono::Utc::now()).await
}

pub(crate) async fn sweep_at(services: &std::sync::Arc<crate::services::Services>, now: chrono::DateTime<chrono::Utc>) -> Result<usize> {
    let testers = Testers::load(&services.orgs).await?;
    if testers.members.is_empty() {
        return Ok(0);
    }
    let actor = crate::audit::Actor::system();
    let mut deleted = 0;
    for event in services.events.list().await? {
        if !testers.made_as_theirs(&event) {
            continue;
        }
        let newest = crate::audit::event_changes(
            services,
            &event,
            Role::Owner,
            crate::audit::Page { limit: 1, offset: 0 },
            &crate::audit::ChangeFilter::default(),
        )
        .await?
        .entries
        .first()
        .and_then(|change| parse(&change.timestamp));
        let Some(last) = [newest, parse(&event.created_at)].into_iter().flatten().max() else { continue };
        if now < last + chrono::Duration::days(LIFETIME_DAYS) {
            continue;
        }
        if crate::master_http::require_writable(services, &event).await.is_err() {
            continue;
        }
        crate::bin::throw_away(services, &event, "system", &actor).await?;
        tracing::info!(event = %event.id, name = %event.name, "binned a testers' competition untouched for {LIFETIME_DAYS} days");
        deleted += 1;
    }
    Ok(deleted)
}

/// The hourly sweep, for steel_online.
pub fn spawn_sweeper(services: std::sync::Arc<crate::services::Services>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = sweep(&services).await {
                tracing::warn!("the testers' cleanup failed: {e:#}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::org::{Organisation, Visibility};

    #[test]
    fn a_testers_race_is_listed_for_its_organisation_alone() {
        let mut club = Organisation::new("Testers", Visibility::Public, "tina");
        club.members.insert("tom".into(), crate::org::OrgRole::Member);
        let own = |uid: &str| BTreeMap::from([(uid.to_owned(), Role::Owner)]);
        let unmarked = Testers::of(std::slice::from_ref(&club));
        assert!(!unmarked.hides_parts(&own("tina"), &[], &[], None), "nothing is hidden until one is marked");

        club.testers = true;
        let testers = Testers::of(std::slice::from_ref(&club));
        assert!(testers.is(&club.id));
        // A member's own race, with the organisation nowhere on it.
        assert!(testers.hides_parts(&own("tina"), &[], &[], None));
        assert!(testers.hides_parts(&own("tina"), &[], &[], Some("olga")));
        assert!(!testers.hides_parts(&own("tina"), &[], &[], Some("tom")), "another member sees it");
        // The organisation's race, owned by somebody outside it.
        assert!(testers.hides_parts(&own("olga"), &[], std::slice::from_ref(&club.id), Some("olga")));
        // Somebody else's race a tester only helps on stays where it was.
        let helping = BTreeMap::from([("olga".to_owned(), Role::Owner), ("tina".to_owned(), Role::Manager)]);
        assert!(!testers.hides_parts(&helping, &[], &[], None));
    }
}
