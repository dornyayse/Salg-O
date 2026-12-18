//! The members of a race's organisations who may do something on it, kept by the machine hosting
//! the race. `docs/ACTING_AS.md`, *Offline, and the machine that hosts a race*.
//!
//! A helper at the venue acts as their club; deciding their role needs their role in the club,
//! which the cloud keeps — and the venue's internet is what goes first. So the host keeps, for
//! the race it holds the lease of, every member of a granting organisation **whose role reaches
//! that grant's minimum**, refreshed with the race's members and dropped when it stops hosting.
//!
//! **The cloud sends nobody else** ([`qualifying`]): a club's ordinary members on a race granted
//! to its staff can do nothing there, and a list of them on a laptop in a field is data held for
//! no purpose. Only to a manager of the race — whoever may host it.
//!
//! Route: `GET {EVENTS_PATH}/{id}/org-roles`. Store: `hosted_roles`, one document per race.

use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::auth::AuthUser;
use crate::event::Event;
use crate::http_error::{ApiError, ApiResult};
use crate::org::OrgRole;
use crate::services::Services;

pub const ORG_ROLES_SUFFIX: &str = "org-roles";
const NAMESPACE: &str = "hosted_roles";

/// One qualifying member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedRole {
    pub uid: String,
    pub org_id: String,
    pub role: OrgRole,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Hosted {
    fetched_at: String,
    roles: Vec<HostedRole>,
}

/// The members of `event`'s granting organisations whose role reaches a grant's minimum.
pub async fn qualifying(services: &Services, event: &Event) -> Result<Vec<HostedRole>> {
    let mut out: Vec<HostedRole> = Vec::new();
    for grant in &event.org_grants {
        let Some(org) = services.orgs.get(&grant.org_id).await? else { continue };
        for (uid, role) in &org.members {
            if *role >= grant.min_org_role
                && !out.iter().any(|h| h.uid == *uid && h.org_id == org.id)
            {
                out.push(HostedRole { uid: uid.clone(), org_id: org.id.clone(), role: *role });
            }
        }
    }
    Ok(out)
}

/// Keeps `roles` as the hosted race's.
pub async fn keep(core: &Core, event_id: &str, roles: Vec<HostedRole>) -> Result<()> {
    let hosted = Hosted { fetched_at: chrono::Utc::now().to_rfc3339(), roles };
    core.set_untracked(NAMESPACE, event_id, &hosted).await
}

/// Drops what was kept for `event_id` — this machine no longer hosts it.
pub async fn forget(core: &Core, event_id: &str) -> Result<()> {
    if core.get::<Hosted>(NAMESPACE, event_id).await?.is_some() {
        core.delete_untracked(NAMESPACE, event_id).await?;
    }
    Ok(())
}

/// `uid`'s role in `org_id` as any hosted race's list has it.
pub async fn role_of(core: &Core, uid: &str, org_id: &str) -> Result<Option<OrgRole>> {
    let all = core.get_by_prefix::<Hosted>(NAMESPACE, "", "$").await?;
    Ok(all
        .into_iter()
        .flat_map(|(_, h)| h.roles)
        .filter(|h| h.uid == uid && h.org_id == org_id)
        .map(|h| h.role)
        .max())
}

/// `uid`'s roles in `event_id`'s organisations, as the host keeps them.
pub async fn roles_for(core: &Core, event_id: &str, uid: &str) -> Result<Vec<(String, OrgRole)>> {
    Ok(core
        .get::<Hosted>(NAMESPACE, event_id)
        .await?
        .map(|h| h.roles.into_iter().filter(|r| r.uid == uid).map(|r| (r.org_id, r.role)).collect())
        .unwrap_or_default())
}

pub fn attach_hosted_roles(router: Router, services: Arc<Services>) -> Router {
    router.merge(
        Router::new()
            .route(&format!("{}/{{id}}/{ORG_ROLES_SUFFIX}", crate::api::EVENTS_PATH), get(read))
            .with_state(services),
    )
}

async fn read(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<HostedRole>>> {
    let (event, role) = crate::events_http::authorize(&services, &id, &claims).await?;
    if !role.can_manage() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(qualifying(&services, &event).await?))
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::audit::Actor;
    use crate::rbac::Role;

    #[tokio::test]
    async fn only_members_who_qualify_are_handed_out_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(Core::open(dir.path().join("db.redb")).unwrap());
        let club = services.orgs.create("Club", crate::org::Visibility::Public, "olga").await.unwrap();
        services.orgs.set_member(&club.id, "sam", OrgRole::Staff).await.unwrap();
        services.orgs.set_member(&club.id, "mia", OrgRole::Member).await.unwrap();
        let actor = Actor::user("olga");
        let race = services.events.create_owned_by("Cup", "olga", &actor).await.unwrap();
        services.events.set_org_grant(&race.id, &club.id, OrgRole::Staff, Role::Timekeeper, &actor).await.unwrap();
        let race = services.events.get(&race.id).await.unwrap().unwrap();

        let got = qualifying(&services, &race).await.unwrap();
        let uids: Vec<&str> = got.iter().map(|h| h.uid.as_str()).collect();
        assert!(uids.contains(&"sam") && uids.contains(&"olga"), "{uids:?}");
        assert!(!uids.contains(&"mia"), "a member below the grant's minimum is nobody's business");

        keep(&services.core, &race.id, got).await.unwrap();
        assert_eq!(role_of(&services.core, "sam", &club.id).await.unwrap(), Some(OrgRole::Staff));
        assert_eq!(roles_for(&services.core, &race.id, "sam").await.unwrap(), vec![(club.id.clone(), OrgRole::Staff)]);
        forget(&services.core, &race.id).await.unwrap();
        assert_eq!(role_of(&services.core, "sam", &club.id).await.unwrap(), None);
    }
}
