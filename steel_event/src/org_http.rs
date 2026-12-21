//! HTTP routes for organisations, invitations and join requests.
//!
//! Same rules as the event routes: every request is authenticated, and the caller's
//! role is re-derived from storage before anything happens. A non-member gets 404 for
//! a private org, so its existence is not disclosed; public orgs are listable by
//! design, and are the only ones that accept join requests.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};

use crate::api::{
    CreateOrgRequest, InviteRequest, ListPublicOrgsParams, OrgInvitation, OrgJoinRequest,
    OrgMember, OrgSummary, PublicOrgSummary, PublicOrgsAnswer, PublicOrgsPage, RenameOrgRequest,
    SetOrgMemberRequest, SetVisibilityRequest, ORGS_PATH, ORG_INVITATIONS_PATH,
    ORG_PROFILE_SUFFIX, PUBLIC_ORGS_PATH,
};
use crate::http_error::{ApiError, ApiResult};
use crate::auth::AuthUser;
use crate::org::{normalise_email, OrgRole, Organisation, Visibility};
use crate::services::Services;

/// Adds organisation routes. Like the event routes, mount **before**
/// [`attach_auth`](crate::http::attach_auth) so the verifier layer covers them.
pub fn attach_orgs(router: Router, services: Arc<Services>) -> Router {
    let orgs = Router::new()
        .route(ORGS_PATH, get(list_orgs).post(create_org))
        // Public directory and the caller's pending invitations must be declared before
        // the `{id}` route so they are not captured as an organisation id.
        .route(PUBLIC_ORGS_PATH, get(list_public_orgs))
        .route(SUPER_ADMIN_ORG_TESTERS_PATH, get(testers_mark).put(set_testers_mark))
        .route(ORG_INVITATIONS_PATH, get(list_my_invitations))
        .route(
            &format!("{ORGS_PATH}/{{id}}"),
            get(get_org).patch(rename_org).delete(delete_org),
        )
        .route(&format!("{ORGS_PATH}/{{id}}/{ORG_PROFILE_SUFFIX}"), get(org_profile))
        .route(&format!("{ORGS_PATH}/{{id}}/{}", crate::api::ORG_PUBLIC_SUFFIX), get(org_public_page))
        .route(&format!("{ORGS_PATH}/{{id}}/visibility"), put(set_visibility))
        .route(
            &format!("{ORGS_PATH}/{{id}}/members/{{uid}}"),
            put(set_member).delete(remove_member),
        )
        .route(&format!("{ORGS_PATH}/{{id}}/invitations"), post(invite))
        .route(
            &format!("{ORGS_PATH}/{{id}}/invitations/{{email}}"),
            axum::routing::delete(revoke_invitation),
        )
        .route(&format!("{ORGS_PATH}/{{id}}/invitations/accept"), post(accept_invitation))
        .route(&format!("{ORGS_PATH}/{{id}}/invitations/decline"), post(decline_invitation))
        .route(&format!("{ORGS_PATH}/{{id}}/join"), post(request_join))
        .route(
            &format!("{ORGS_PATH}/{{id}}/join_requests/{{uid}}"),
            post(approve_join).delete(reject_join),
        )
        .with_state(services);

    router.merge(orgs)
}

/// Loads an organisation and the caller's role, failing if they are not a member.
async fn authorize(
    services: &Services,
    id: &str,
    claims: &crate::auth::FirebaseClaims,
) -> ApiResult<(Organisation, OrgRole)> {
    let org = services.orgs.get(id).await?.ok_or(ApiError::NotFound)?;
    // A global administrator acts as an owner everywhere, private organisations
    // included — that is the whole point of the role.
    if services.super_admins.contains(claims) {
        return Ok((org, OrgRole::Owner));
    }
    let role = org.role_of(&claims.sub).ok_or(ApiError::Forbidden)?;
    Ok((org, role))
}

fn summarise(org: Organisation, role: OrgRole) -> OrgSummary {
    // Invitations and join requests are only meaningful to someone who can act on
    // them; ordinary members get empty lists rather than a roster of who is pending.
    let show_pending = role.can_manage_members();
    OrgSummary {
        short_name: org.short(),
        id: org.id,
        name: org.name,
        slug: org.slug,
        description: org.description,
        website: org.website,
        visibility: org.visibility,
        role,
        members: org
            .members
            .into_iter()
            .map(|(uid, role)| OrgMember { uid, role })
            .collect(),
        invitations: if show_pending {
            org.invitations
                .into_values()
                .map(|i| OrgInvitation { email: i.email, role: i.role, created_at: i.created_at })
                .collect()
        } else {
            Vec::new()
        },
        join_requests: if show_pending {
            org.join_requests
                .into_values()
                .map(|r| OrgJoinRequest { uid: r.uid, email: r.email, created_at: r.created_at })
                .collect()
        } else {
            Vec::new()
        },
    }
}

/// The caller's verified email, needed to match invitations.
fn caller_email(claims: &crate::auth::FirebaseClaims) -> ApiResult<String> {
    claims
        .email
        .as_deref()
        .map(normalise_email)
        .filter(|e| !e.is_empty())
        .ok_or_else(|| ApiError::BadRequest("your account has no email address".into()))
}

/// `GET /api/organisations` — organisations the caller belongs to.
async fn list_orgs(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<Vec<OrgSummary>>> {
    let mut orgs = services.orgs.list_for_user(&claims.sub).await?;
    orgs.sort_by(|(a, _), (b, _)| a.name.cmp(&b.name));
    Ok(Json(orgs.into_iter().map(|(o, r)| summarise(o, r)).collect()))
}

/// How an organisation looks to someone who may not be in it.
///
/// `role` is filled in whenever the caller is a member, and `invited` when their verified
/// address has an invitation waiting; neither discloses anything about anybody else.
fn outline(org: Organisation, claims: &crate::auth::FirebaseClaims) -> PublicOrgSummary {
    let email = caller_email(claims).ok();
    PublicOrgSummary {
        requested: org.join_requests.contains_key(&claims.sub),
        role: org.role_of(&claims.sub),
        invited: email.is_some_and(|e| org.invitations.contains_key(&e)),
        member_count: org.members.len(),
        short_name: org.short(),
        id: org.id,
        name: org.name,
        slug: org.slug,
        description: org.description,
        website: org.website,
    }
}

/// `GET /api/organisations/public` — the public directory.
///
/// Paged, searched and ordered here when the request asks for a page; a bare request gets
/// the old array of public organisations the caller is not in. See [`PublicOrgsAnswer`].
async fn list_public_orgs(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Query(params): Query<ListPublicOrgsParams>,
) -> ApiResult<Json<PublicOrgsAnswer>> {
    if !params.asks_for_a_page() {
        let mut orgs = services.orgs.list_public_joinable(&claims.sub).await?;
        orgs.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(Json(PublicOrgsAnswer::Everything(
            orgs.into_iter()
                .map(|o| PublicOrgSummary { role: None, ..outline(o, &claims) })
                .collect(),
        )));
    }

    let needle = params
        .q
        .as_deref()
        .map(|q| q.trim().chars().take(100).collect::<String>().to_lowercase())
        .filter(|q| !q.is_empty());
    let mut orgs: Vec<Organisation> = services
        .orgs
        .list_public()
        .await?
        .into_iter()
        .filter(|o| {
            needle.as_deref().is_none_or(|n| {
                o.name.to_lowercase().contains(n) || o.slug.to_lowercase().contains(n)
            })
        })
        .collect();
    // By name as a person reads it, so "alpha" and "Alpha" sit together and "Mátrai"
    // comes before "Miskolci"; the id breaks ties so two clubs of one name keep their
    // places from page to page.
    orgs.sort_by_cached_key(|o| (sort_key(&o.name), o.id.clone()));

    let total = orgs.len();
    let limit = params
        .limit
        .unwrap_or(ListPublicOrgsParams::DEFAULT_LIMIT)
        .clamp(1, ListPublicOrgsParams::MAX_LIMIT);
    let items = orgs
        .into_iter()
        .skip(params.offset.unwrap_or(0))
        .take(limit)
        .map(|o| outline(o, &claims))
        .collect();
    Ok(Json(PublicOrgsAnswer::Page(PublicOrgsPage { items, total })))
}

/// A name folded for ordering: lowercase, and an accented letter beside its plain one.
///
/// Not a collation — Hungarian puts `ö` after `o` as a letter of its own — but it keeps the
/// directory from sending every accented initial past `z`, which is what byte order does.
fn sort_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'å' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'ő' | 'õ' | 'ø' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'ű' => 'u',
            'ç' => 'c',
            'ñ' | 'ń' => 'n',
            'ś' | 'š' => 's',
            'ż' | 'ź' | 'ž' => 'z',
            'ł' => 'l',
            other => other,
        })
        .collect()
}

/// `GET /api/organisations/{id or slug}/profile` — what an organisation's page opens with.
///
/// A public organisation answers anyone signed in; a private one answers its members, an
/// administrator, and somebody holding an invitation to it — everyone else gets the same
/// 404 an unknown handle does, so its existence is not disclosed.
async fn org_profile(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(handle): Path<String>,
) -> ApiResult<Json<PublicOrgSummary>> {
    let org = services.orgs.find(&handle).await?.ok_or(ApiError::NotFound)?;
    let admin = services.super_admins.contains(&claims);
    let mut summary = outline(org.clone(), &claims);
    let visible = org.visibility == Visibility::Public || summary.role.is_some() || summary.invited;
    if !visible && !admin {
        return Err(ApiError::NotFound);
    }
    // An administrator acts as an owner everywhere; `authorize` says the same.
    if admin && summary.role.is_none() {
        summary.role = Some(OrgRole::Owner);
    }
    Ok(Json(summary))
}

/// The most competitions an organisation's public page lists.
const PUBLIC_PAGE_COMPETITIONS: usize = 200;

/// `GET /api/organisations/{id or slug}/public` — an organisation's public page.
///
/// Whether an organisation is marked as testers (`crate::testers`), and marking it: global
/// administrators only, and a 404 for anybody else — the mark is not something to learn of.
pub const SUPER_ADMIN_ORG_TESTERS_PATH: &str = "/api/super-admin/organisations/{id}/testers";

#[derive(serde::Serialize, serde::Deserialize)]
struct TestersMark {
    testers: bool,
}

async fn testers_mark(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<TestersMark>> {
    if !services.is_super_admin(&claims, crate::auth::bearer(&headers)).await {
        return Err(ApiError::NotFound);
    }
    let org = services.orgs.find(&id).await?.ok_or(ApiError::NotFound)?;
    Ok(Json(TestersMark { testers: org.testers }))
}

async fn set_testers_mark(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<TestersMark>,
) -> ApiResult<Json<TestersMark>> {
    if !services.is_super_admin(&claims, crate::auth::bearer(&headers)).await {
        return Err(ApiError::NotFound);
    }
    let org = services.orgs.find(&id).await?.ok_or(ApiError::NotFound)?;
    let org = services.orgs.set_testers(&org.id, body.testers).await?;
    tracing::info!(org = %org.id, testers = org.testers, "an organisation's testers mark was changed");
    Ok(Json(TestersMark { testers: org.testers }))
}

/// A public organisation answers anybody, signed in or not; a private one only its members and
/// an administrator, and everybody else the 404 an unknown handle gets. The competitions are
/// the ones anybody may read — public, not a demo, no password — whoever is asking: this is
/// the page the organisation shows the world, and its members manage the rest elsewhere.
async fn org_public_page(
    State(services): State<Arc<Services>>,
    crate::auth::MaybeAuthUser(claims): crate::auth::MaybeAuthUser,
    Path(handle): Path<String>,
) -> ApiResult<Json<crate::api::OrgPublicPage>> {
    let org = services.orgs.find(&handle).await?.ok_or(ApiError::NotFound)?;
    let admin = claims.as_ref().is_some_and(|c| services.super_admins.contains(c));
    let role = claims
        .as_ref()
        .and_then(|c| org.role_of(&c.sub))
        .or(admin.then_some(OrgRole::Owner));
    if org.visibility != Visibility::Public && role.is_none() {
        return Err(ApiError::NotFound);
    }
    // A testers' race is on no page the world reads; on their own, for themselves.
    let testers = crate::testers::Testers::load(&services.orgs).await?;
    let viewer = claims.as_ref().map(|c| c.sub.as_str());
    let mut competitions: Vec<crate::api::PublicEvent> = services
        .events
        .list_public()
        .await?
        .into_iter()
        .filter(|e| !e.demo && e.passwords().is_empty() && e.organiser_ids().contains(&org.id) && !testers.hides(e, viewer))
        .map(|e| crate::api::PublicEvent::of(&e))
        .collect();
    // Newest day first; a race with no day yet after every dated one.
    competitions.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.created_at.cmp(&a.created_at)));
    competitions.truncate(PUBLIC_PAGE_COMPETITIONS);
    Ok(Json(crate::api::OrgPublicPage {
        member_count: org.members.len(),
        short_name: org.short(),
        id: org.id,
        name: org.name,
        slug: org.slug,
        description: org.description,
        website: org.website,
        visibility: org.visibility,
        role,
        competitions,
    }))
}

/// `GET /api/organisations/invitations` — invitations addressed to the caller's email.
async fn list_my_invitations(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
) -> ApiResult<Json<Vec<PublicOrgSummary>>> {
    let email = caller_email(&claims)?;
    let orgs = services.orgs.list_invitations_for(&email).await?;
    Ok(Json(
        orgs.into_iter()
            .map(|o| PublicOrgSummary { requested: false, ..outline(o, &claims) })
            .collect(),
    ))
}

/// `POST /api/organisations` — any signed-in user may create one, and owns it.
async fn create_org(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Json(body): Json<CreateOrgRequest>,
) -> ApiResult<(StatusCode, Json<OrgSummary>)> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("organisation name must not be empty".into()));
    }
    crate::rate_limit::ORGANISATIONS_MADE.spend(&claims.sub)?;
    let short = match body.short_name.as_deref() {
        Some(raw) => Some(free_short_name(&services, raw, None).await?),
        None => None,
    };
    let org = services.orgs.create_with_short(name, short.as_deref(), body.visibility, &claims.sub).await?;
    Ok((StatusCode::CREATED, Json(summarise(org, OrgRole::Owner))))
}

/// A short name as typed, checked and not another organisation's — or the answer saying why.
async fn free_short_name(services: &Services, raw: &str, except: Option<&str>) -> ApiResult<String> {
    let short = crate::org::checked_short_name(raw).map_err(ApiError::BadRequest)?;
    if services.orgs.short_name_taken(&short, except).await? {
        return Err(ApiError::Conflict(serde_json::json!({
            "error": format!("another organisation is {short}"),
            "short_name_taken": true,
        })));
    }
    Ok(short)
}

async fn get_org(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<OrgSummary>> {
    let (org, role) = authorize(&services, &id, &claims).await?;
    Ok(Json(summarise(org, role)))
}

async fn rename_org(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<RenameOrgRequest>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    let mut org = None;
    if let Some(name) = body.name.as_deref() {
        let name = name.trim();
        if name.is_empty() {
            return Err(ApiError::BadRequest("organisation name must not be empty".into()));
        }
        org = Some(services.orgs.rename(&id, name).await?);
    }
    if let Some(raw) = body.short_name.as_deref() {
        let short = free_short_name(&services, raw, Some(&id)).await?;
        org = Some(services.orgs.set_short_name(&id, &short).await?);
    }
    if body.description.is_some() || body.website.is_some() {
        let current = match &org {
            Some(o) => o.clone(),
            None => services.orgs.get(&id).await?.ok_or(ApiError::NotFound)?,
        };
        let description = body.description.as_deref().map(str::trim).unwrap_or(&current.description).to_owned();
        let website = body.website.as_deref().map(str::trim).unwrap_or(&current.website).to_owned();
        if description.len() > 4000 {
            return Err(ApiError::BadRequest("the description is too long".into()));
        }
        if !website.is_empty() && !(website.starts_with("https://") || website.starts_with("http://")) {
            return Err(ApiError::BadRequest("a website starts with https://".into()));
        }
        org = Some(services.orgs.set_details(&id, &description, &website).await?);
    }
    let org = match org {
        Some(o) => o,
        None => services.orgs.get(&id).await?.ok_or(ApiError::NotFound)?,
    };
    crate::org_activity::record_admin(&services, &org.id, &claims, "details_changed", serde_json::Value::Null).await;
    Ok(Json(summarise(org, role)))
}

async fn set_visibility(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<SetVisibilityRequest>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let org = services.orgs.set_visibility(&id, body.visibility).await?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "visibility_changed", serde_json::json!({ "visibility": body.visibility })).await;
    Ok(Json(summarise(org, role)))
}

async fn delete_org(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    services.orgs.delete(&id).await?;
    let _ = crate::org_activity::forget_org(&services.core, &id).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_member(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, uid)): Path<(String, String)>,
    Json(body): Json<SetOrgMemberRequest>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    // Only an owner may mint another owner; otherwise an admin could promote
    // themselves past the ceiling their own role sets.
    if body.role == OrgRole::Owner && !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let org = services
        .orgs
        .set_member(&id, &uid, body.role)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "member_role_changed", serde_json::json!({ "uid": uid, "role": body.role })).await;
    let caller_role = org.role_of(&claims.sub).unwrap_or(role);
    Ok(Json(summarise(org, caller_role)))
}

async fn remove_member(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, uid)): Path<(String, String)>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    // Anyone may remove themselves — that is how you leave an organisation.
    if uid != claims.sub && !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    let org = services
        .orgs
        .remove_member(&id, &uid)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "member_removed", serde_json::json!({ "uid": uid })).await;
    let caller_role = org.role_of(&claims.sub).unwrap_or(role);
    Ok(Json(summarise(org, caller_role)))
}

async fn invite(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
    Json(body): Json<InviteRequest>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    if body.role == OrgRole::Owner && !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let org = services
        .orgs
        .invite(&id, &body.email, body.role, &claims.sub)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "invited", serde_json::json!({ "role": body.role })).await;
    Ok(Json(summarise(org, role)))
}

async fn revoke_invitation(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, email)): Path<(String, String)>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(summarise(
        services.orgs.revoke_invitation(&id, &email).await?,
        role,
    )))
}

/// `POST /api/organisations/{id}/invitations/accept` — redeem an invitation.
///
/// Not guarded by membership (the caller is not a member yet). The invitation is
/// matched against the email on the *verified token*, so only someone who controls
/// that address can redeem it.
async fn accept_invitation(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<OrgSummary>> {
    let email = caller_email(&claims)?;
    let org = services
        .orgs
        .accept_invitation(&id, &claims.sub, &email)
        .await
        .map_err(|_| ApiError::NotFound)?;
    let role = org.role_of(&claims.sub).ok_or(ApiError::Internal(anyhow::anyhow!(
        "accepted invitation left no membership"
    )))?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "joined_by_invitation", serde_json::Value::Null).await;
    Ok(Json(summarise(org, role)))
}

async fn decline_invitation(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let email = caller_email(&claims)?;
    services
        .orgs
        .decline_invitation(&id, &email)
        .await
        .map_err(|_| ApiError::NotFound)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/organisations/{id}/join` — ask to join a public organisation.
async fn request_join(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let org = services.orgs.get(&id).await?.ok_or(ApiError::NotFound)?;
    // Private organisations are not discoverable and do not take requests; answering
    // "not found" keeps them that way.
    if org.visibility != Visibility::Public {
        return Err(ApiError::NotFound);
    }
    services
        .orgs
        .request_join(&id, &claims.sub, claims.email.as_deref())
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(StatusCode::ACCEPTED)
}

async fn approve_join(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, uid)): Path<(String, String)>,
    Json(body): Json<SetOrgMemberRequest>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    if body.role == OrgRole::Owner && !role.can_administer() {
        return Err(ApiError::Forbidden);
    }
    let org = services
        .orgs
        .approve_join(&id, &uid, body.role)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    crate::org_activity::record_admin(&services, &org.id, &claims, "join_approved", serde_json::json!({ "uid": uid })).await;
    Ok(Json(summarise(org, role)))
}

async fn reject_join(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path((id, uid)): Path<(String, String)>,
) -> ApiResult<Json<OrgSummary>> {
    let (_, role) = authorize(&services, &id, &claims).await?;
    if !role.can_manage_members() {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(summarise(services.orgs.reject_join(&id, &uid).await?, role)))
}

#[cfg(test)]
mod tests {

    /// A create-event body, carrying the schema every event must name.
    ///
    /// An event cannot exist without a format, and with the formats compiled in there is
    /// always one on offer — so choosing one is no longer optional. These tests are about
    /// membership, visibility and roles rather than about racing, so the choice is the same
    /// one every time and is made here.
    fn new_event(name: &str) -> serde_json::Value {
        let mut body = serde_json::json!({ "name": name });
        body["schema"] = serde_json::json!({
            "plugin_id": "multiday",
            "schema_id": "individual",
            "config": { "start_date": "2026-08-15", "zero_time": "10:00" },
        });
        body
    }

    use super::*;
    use crate::auth::tests::{mint, verifier_with_test_key};
    use crate::{attach_events, http, Role};
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::json;
    use steel_core::Core;
    use tower::ServiceExt;

    const PROJECT: &str = "steel-test-project";

    fn app(services: Arc<Services>) -> Router {
        let router = attach_orgs(http::router(), services.clone());
        let router = attach_events(router, services);
        http::attach_auth(
            router,
            Arc::new(verifier_with_test_key()),
            crate::SuperAdmins::default(),
            None,
        )
    }

    /// A token for `uid`, optionally carrying an email — invitations are matched on the
    /// email claim, so tests must be able to control it.
    fn token_for(uid: &str, email: Option<&str>) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        let mut claims = json!({
            "sub": uid,
            "aud": PROJECT,
            "iss": format!("https://securetoken.google.com/{PROJECT}"),
            "iat": now - 10,
            "exp": now + 3600,
            "auth_time": now - 10,
        });
        if let Some(email) = email {
            claims["email"] = json!(email);
        }
        mint(&claims)
    }

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (Services::shared(core), dir)
    }

    async fn call(
        services: &Arc<Services>,
        method: &str,
        uri: &str,
        who: Option<(&str, Option<&str>)>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some((uid, email)) = who {
            req = req.header("authorization", format!("Bearer {}", token_for(uid, email)));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = app(services.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    async fn make_org(services: &Arc<Services>, uid: &str, name: &str, public: bool) -> String {
        let (status, org) = call(
            services,
            "POST",
            ORGS_PATH,
            Some((uid, Some("owner@example.com"))),
            Some(json!({ "name": name, "visibility": if public { "public" } else { "private" } })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        org["id"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn requires_authentication() {
        let (services, _dir) = services();
        let (status, _) = call(&services, "GET", ORGS_PATH, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn creator_owns_the_organisation() {
        let (services, _dir) = services();
        let id = make_org(&services, "alice", "Northern OC", false).await;

        let (status, listed) =
            call(&services, "GET", ORGS_PATH, Some(("alice", None)), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["role"], "owner");
        assert_eq!(listed[0]["id"], id);
    }

    #[tokio::test]
    async fn private_orgs_are_invisible_to_outsiders() {
        let (services, _dir) = services();
        let id = make_org(&services, "alice", "Secret Club", false).await;

        let (_, listed) = call(&services, "GET", PUBLIC_ORGS_PATH, Some(("bob", None)), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);

        let (status, _) =
            call(&services, "GET", &format!("{ORGS_PATH}/{id}"), Some(("bob", None)), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // ...and cannot be joined on request.
        let (status, _) =
            call(&services, "POST", &format!("{ORGS_PATH}/{id}/join"), Some(("bob", None)), None)
                .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn public_orgs_are_listed_and_joinable_on_approval() {
        let (services, _dir) = services();
        let id = make_org(&services, "alice", "Open Club", true).await;

        // Bob finds it in the directory and asks to join.
        let (_, listed) = call(&services, "GET", PUBLIC_ORGS_PATH, Some(("bob", None)), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["requested"], false);

        let (status, _) =
            call(&services, "POST", &format!("{ORGS_PATH}/{id}/join"), Some(("bob", None)), None)
                .await;
        assert_eq!(status, StatusCode::ACCEPTED);

        // The request is now visible to the owner, and flagged back to Bob.
        let (_, mine) = call(&services, "GET", ORGS_PATH, Some(("alice", None)), None).await;
        assert_eq!(mine[0]["join_requests"].as_array().unwrap().len(), 1);
        let (_, listed) = call(&services, "GET", PUBLIC_ORGS_PATH, Some(("bob", None)), None).await;
        assert_eq!(listed[0]["requested"], true);

        // Alice approves; Bob is a member and the request is cleared.
        let (status, org) = call(
            &services,
            "POST",
            &format!("{ORGS_PATH}/{id}/join_requests/bob"),
            Some(("alice", None)),
            Some(json!({ "role": "member" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(org["join_requests"].as_array().unwrap().len(), 0);
        assert_eq!(org["members"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn members_cannot_approve_join_requests() {
        let (services, _dir) = services();
        let id = make_org(&services, "alice", "Open Club", true).await;
        call(&services, "POST", &format!("{ORGS_PATH}/{id}/join"), Some(("bob", None)), None).await;
        call(
            &services,
            "POST",
            &format!("{ORGS_PATH}/{id}/join_requests/bob"),
            Some(("alice", None)),
            Some(json!({ "role": "member" })),
        )
        .await;
        call(&services, "POST", &format!("{ORGS_PATH}/{id}/join"), Some(("carol", None)), None)
            .await;

        // Bob is only a Member, so approving Carol is refused.
        let (status, _) = call(
            &services,
            "POST",
            &format!("{ORGS_PATH}/{id}/join_requests/carol"),
            Some(("bob", None)),
            Some(json!({ "role": "member" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // A plain member also does not get to see who is pending.
        let (_, mine) = call(&services, "GET", ORGS_PATH, Some(("bob", None)), None).await;
        assert_eq!(mine[0]["join_requests"].as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn invitation_is_redeemable_only_by_the_invited_address() {
        let (services, _dir) = services();
        let id = make_org(&services, "alice", "Northern OC", false).await;

        let (status, _) = call(
            &services,
            "POST",
            &format!("{ORGS_PATH}/{id}/invitations"),
            Some(("alice", Some("owner@example.com"))),
            Some(json!({ "email": "Bob@Example.com", "role": "staff" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Someone with a different address cannot redeem it.
        let (status, _) = call(
            &services,
            "POST",
            &format!("{ORGS_PATH}/{id}/invitations/accept"),
            Some(("mallory", Some("mallory@example.com"))),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Bob can, and the match is case-insensitive.
        let (_, invites) = call(
            &services,
            "GET",
            ORG_INVITATIONS_PATH,
            Some(("bob", Some("bob@example.com"))),
            None,
        )
        .await;
        assert_eq!(invites.as_array().unwrap().len(), 1);

        let (status, org) = call(
            &services,
            "POST",
            &format!("{ORGS_PATH}/{id}/invitations/accept"),
            Some(("bob", Some("BOB@example.com"))),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(org["role"], "staff");

        // The invitation is consumed.
        let (_, invites) = call(
            &services,
            "GET",
            ORG_INVITATIONS_PATH,
            Some(("bob", Some("bob@example.com"))),
            None,
        )
        .await;
        assert_eq!(invites.as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn admins_cannot_mint_owners() {
        let (services, _dir) = services();
        let id = make_org(&services, "alice", "Northern OC", false).await;
        call(
            &services,
            "PUT",
            &format!("{ORGS_PATH}/{id}/members/bob"),
            Some(("alice", None)),
            Some(json!({ "role": "admin" })),
        )
        .await;

        // Bob may manage members...
        let (status, _) = call(
            &services,
            "PUT",
            &format!("{ORGS_PATH}/{id}/members/carol"),
            Some(("bob", None)),
            Some(json!({ "role": "staff" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // ...but not promote anyone (including himself) to owner.
        let (status, _) = call(
            &services,
            "PUT",
            &format!("{ORGS_PATH}/{id}/members/bob"),
            Some(("bob", None)),
            Some(json!({ "role": "owner" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn org_grant_confers_event_access() {
        let (services, _dir) = services();
        let org_id = make_org(&services, "alice", "Northern OC", false).await;
        call(
            &services,
            "PUT",
            &format!("{ORGS_PATH}/{org_id}/members/bob"),
            Some(("alice", None)),
            Some(json!({ "role": "staff" })),
        )
        .await;

        let (_, event) = call(
            &services,
            "POST",
            crate::api::EVENTS_PATH,
            Some(("alice", None)),
            Some(new_event("Spring Cup")),
        )
        .await;
        let event_id = event["id"].as_str().unwrap().to_owned();

        // Bob has no direct role, so the event is invisible to him.
        let (_, listed) =
            call(&services, "GET", crate::api::EVENTS_PATH, Some(("bob", None)), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);

        // Alice grants Timekeeper to the org's staff.
        let (status, _) = call(
            &services,
            "PUT",
            &format!("{}/{event_id}/org_grants", crate::api::EVENTS_PATH),
            Some(("alice", None)),
            Some(json!({
                "org_id": org_id,
                "min_org_role": "staff",
                "event_role": "timekeeper"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Now Bob sees it, as a Timekeeper, without ever being named on the event.
        let (_, listed) =
            call(&services, "GET", crate::api::EVENTS_PATH, Some(("bob", None)), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["role"], "timekeeper");

        // A timekeeper still cannot rename the event.
        let (status, _) = call(
            &services,
            "PATCH",
            &format!("{}/{event_id}", crate::api::EVENTS_PATH),
            Some(("bob", None)),
            Some(new_event("Hijacked")),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Carol, who is not in the org, is unaffected.
        let (_, listed) =
            call(&services, "GET", crate::api::EVENTS_PATH, Some(("carol", None)), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);

        // Withdrawing the grant removes Bob's access again.
        let (status, _) = call(
            &services,
            "DELETE",
            &format!("{}/{event_id}/org_grants", crate::api::EVENTS_PATH),
            Some(("alice", None)),
            Some(json!({ "org_id": org_id })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, listed) =
            call(&services, "GET", crate::api::EVENTS_PATH, Some(("bob", None)), None).await;
        assert_eq!(listed.as_array().unwrap().len(), 0);
        let _ = Role::Viewer;
    }

    #[tokio::test]
    async fn cannot_grant_from_an_organisation_you_are_not_in() {
        let (services, _dir) = services();
        let org_id = make_org(&services, "alice", "Northern OC", false).await;
        let (_, event) = call(
            &services,
            "POST",
            crate::api::EVENTS_PATH,
            Some(("mallory", None)),
            Some(new_event("Mine")),
        )
        .await;
        let event_id = event["id"].as_str().unwrap().to_owned();

        let (status, _) = call(
            &services,
            "PUT",
            &format!("{}/{event_id}/org_grants", crate::api::EVENTS_PATH),
            Some(("mallory", None)),
            Some(json!({ "org_id": org_id, "min_org_role": "member", "event_role": "owner" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn members_can_leave_but_the_last_owner_cannot() {
        let (services, _dir) = services();
        let id = make_org(&services, "alice", "Northern OC", true).await;
        call(
            &services,
            "PUT",
            &format!("{ORGS_PATH}/{id}/members/bob"),
            Some(("alice", None)),
            Some(json!({ "role": "member" })),
        )
        .await;

        // Bob removes himself — that is how leaving works.
        let (status, _) = call(
            &services,
            "DELETE",
            &format!("{ORGS_PATH}/{id}/members/bob"),
            Some(("bob", None)),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Alice is the only owner and cannot leave, or the org becomes unadministrable.
        let (status, _) = call(
            &services,
            "DELETE",
            &format!("{ORGS_PATH}/{id}/members/alice"),
            Some(("alice", None)),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    #[tokio::test]
    async fn the_paged_directory_lists_every_public_org_and_marks_your_own() {
        let (services, _dir) = services();
        for name in ["Charlie OC", "alpha OC", "Bravo OC"] {
            make_org(&services, "alice", name, true).await;
        }
        make_org(&services, "alice", "Hidden OC", false).await;

        // A bare request is the old answer: public orgs the caller is not in, as an array.
        let (_, bare) = call(&services, "GET", PUBLIC_ORGS_PATH, Some(("alice", None)), None).await;
        assert_eq!(bare.as_array().unwrap().len(), 0);

        // A page carries all three, ordered as a person reads them, and says who is in.
        let (status, page) = call(
            &services,
            "GET",
            &format!("{PUBLIC_ORGS_PATH}?limit=2"),
            Some(("alice", None)),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 3);
        let names: Vec<_> = page["items"].as_array().unwrap().iter().map(|o| o["name"].clone()).collect();
        assert_eq!(names, vec![json!("alpha OC"), json!("Bravo OC")]);
        assert_eq!(sort_key("Mátrai") < sort_key("Miskolci"), true, "an accent is not past z");
        assert_eq!(page["items"][0]["role"], "owner");

        let (_, rest) = call(
            &services,
            "GET",
            &format!("{PUBLIC_ORGS_PATH}?limit=2&offset=2"),
            Some(("bob", None)),
            None,
        )
        .await;
        assert_eq!(rest["items"].as_array().unwrap().len(), 1);
        assert_eq!(rest["items"][0]["name"], "Charlie OC");
        assert!(rest["items"][0].get("role").is_none(), "bob is in none of them");

        let (_, found) = call(
            &services,
            "GET",
            &format!("{PUBLIC_ORGS_PATH}?q=BRAV"),
            Some(("bob", None)),
            None,
        )
        .await;
        assert_eq!(found["total"], 1);
        let (_, hidden) = call(
            &services,
            "GET",
            &format!("{PUBLIC_ORGS_PATH}?q=hidden"),
            Some(("bob", None)),
            None,
        )
        .await;
        assert_eq!(hidden["total"], 0, "a private org is not found by searching for it");
    }

    #[tokio::test]
    async fn a_public_page_answers_anybody_and_lists_only_races_anybody_may_read() {
        use crate::audit::Actor;
        use crate::org::Visibility as V;
        let (services, _dir) = services();
        let open = make_org(&services, "alice", "Open Club", true).await;
        let secret = make_org(&services, "alice", "Secret Club", false).await;
        let actor = Actor::user("alice");
        let race = |name: &'static str, public: bool, demo: bool| {
            let services = services.clone();
            let open = open.clone();
            let actor = actor.clone();
            async move {
                let e = services.events.create_owned_by(name, "alice", &actor).await.unwrap();
                services
                    .events
                    .set_org_grant(&e.id, &open, OrgRole::Member, crate::rbac::Role::Viewer, &actor)
                    .await
                    .unwrap();
                if public {
                    services.events.set_visibility(&e.id, V::Public, &actor).await.unwrap();
                }
                if demo {
                    services
                        .events
                        .core_handle_ref()
                        .set_path(crate::event::EVENTS_NAMESPACE, &e.id, "$.demo", &true, actor.context("t"))
                        .await
                        .unwrap();
                }
            }
        };
        race("Shown", true, false).await;
        race("Private race", false, false).await;
        race("Demo race", true, true).await;

        let page = format!("{ORGS_PATH}/{open}/{}", crate::api::ORG_PUBLIC_SUFFIX);
        let (status, body) = call(&services, "GET", &page, None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let names: Vec<&str> = body["competitions"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Shown"]);
        assert!(body.get("role").is_none());
        let (_, mine) = call(&services, "GET", &page, Some(("alice", None)), None).await;
        assert_eq!(mine["role"], "owner");

        let hidden = format!("{ORGS_PATH}/{secret}/{}", crate::api::ORG_PUBLIC_SUFFIX);
        assert_eq!(call(&services, "GET", &hidden, None, None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&services, "GET", &hidden, Some(("bob", None)), None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&services, "GET", &hidden, Some(("alice", None)), None).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_profile_answers_by_slug_and_keeps_private_orgs_private() {
        let (services, _dir) = services();
        let open = make_org(&services, "alice", "Open Club", true).await;
        let secret = make_org(&services, "alice", "Secret Club", false).await;

        let (_, org) =
            call(&services, "GET", &format!("{ORGS_PATH}/{open}"), Some(("alice", None)), None).await;
        let slug = org["slug"].as_str().unwrap().to_owned();

        let (status, profile) = call(
            &services,
            "GET",
            &format!("{ORGS_PATH}/{slug}/{ORG_PROFILE_SUFFIX}"),
            Some(("bob", None)),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(profile["id"], open);
        assert_eq!(profile["member_count"], 1);
        assert!(profile.get("role").is_none());

        // An outsider cannot tell a private org from one that does not exist...
        let (status, _) = call(
            &services,
            "GET",
            &format!("{ORGS_PATH}/{secret}/{ORG_PROFILE_SUFFIX}"),
            Some(("bob", Some("bob@example.com"))),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // ...until they are invited to it, when the page is how they accept.
        call(
            &services,
            "POST",
            &format!("{ORGS_PATH}/{secret}/invitations"),
            Some(("alice", None)),
            Some(json!({ "email": "bob@example.com", "role": "member" })),
        )
        .await;
        let (status, profile) = call(
            &services,
            "GET",
            &format!("{ORGS_PATH}/{secret}/{ORG_PROFILE_SUFFIX}"),
            Some(("bob", Some("bob@example.com"))),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(profile["invited"], true);

        let (_, own) = call(
            &services,
            "GET",
            &format!("{ORGS_PATH}/{secret}/{ORG_PROFILE_SUFFIX}"),
            Some(("alice", None)),
            None,
        )
        .await;
        assert_eq!(own["role"], "owner");
    }
}
