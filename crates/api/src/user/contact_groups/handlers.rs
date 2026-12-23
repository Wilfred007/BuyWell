//! Contact-group handlers: `/v1/contact-groups/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::contacts::add_circle_member::{AddCircleMember, AddCircleMemberCommand};
use kudicall_app::contacts::create_circle::CreateCircle;
use kudicall_app::contacts::get_circle_with_members::GetCircleWithMembers;
use kudicall_app::contacts::list_user_circles::ListUserCircles;
use kudicall_common::CircleId;

use crate::authz::{Authorized, ManageContactCircles};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::contact_groups::dto::{
    parse_target_user_id, to_create_circle_command, AddGroupMemberRequest, AddGroupMemberResponse,
    CreateGroupRequest, GroupResponse, GroupWithMembersResponse, ListGroupsResponse,
};

/// Create a contact group.
///
/// The caller becomes the group's `admin` member. Requires
/// `manage_contact_circles`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/contact-groups",
    tag = tags::CONTACTS,
    request_body = CreateGroupRequest,
    responses(
        (status = 201, description = "The created group", body = GroupResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Invalid name or group_type", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_group_handler(
    actor: Authorized<ManageContactCircles>,
    body: ValidatedJson<CreateGroupRequest>,
    uc: web::Data<Arc<CreateCircle>>,
) -> Result<GroupResponse, ApiError> {
    let cmd = to_create_circle_command(body.into_inner(), actor.user_id())?;
    let circle = uc.execute(cmd).await?;
    Ok(circle.into())
}

/// List the caller's contact groups.
///
/// Requires `manage_contact_circles`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/contact-groups",
    tag = tags::CONTACTS,
    responses(
        (status = 200, description = "The caller's groups", body = ListGroupsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_groups_handler(
    actor: Authorized<ManageContactCircles>,
    uc: web::Data<Arc<ListUserCircles>>,
) -> Result<web::Json<ListGroupsResponse>, ApiError> {
    let circles = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ListGroupsResponse {
        groups: circles.into_iter().map(Into::into).collect(),
    }))
}

/// Get one contact group and its members.
///
/// Only a member of the group may read it. Requires
/// `manage_contact_circles`, held by every role (the circle-membership
/// check itself happens inside the use case, not this coarse gate).
#[utoipa::path(
    get,
    path = "/v1/contact-groups/{id}",
    tag = tags::CONTACTS,
    params(("id" = String, Path, description = "The group's id")),
    responses(
        (status = 200, description = "The group and its members", body = GroupWithMembersResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller is not a member of this group", body = ApiError),
        (status = 404, description = "No such group", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_group_handler(
    actor: Authorized<ManageContactCircles>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetCircleWithMembers>>,
) -> Result<web::Json<GroupWithMembersResponse>, ApiError> {
    let circle_id = CircleId::from_uuid(path.into_inner());
    let result = uc.execute(circle_id, actor.user_id()).await?;
    Ok(web::Json(result.into()))
}

/// Add a registered user to a contact group.
///
/// Only an `admin` or `moderator` member may add someone. Requires
/// `manage_contact_circles`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/contact-groups/{id}/members",
    tag = tags::CONTACTS,
    params(("id" = String, Path, description = "The group's id")),
    request_body = AddGroupMemberRequest,
    responses(
        (status = 200, description = "The member was added", body = AddGroupMemberResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not a member, or a plain member lacking add rights", body = ApiError),
        (status = 404, description = "No such group or no such target user", body = ApiError),
        (status = 422, description = "The group is already at capacity", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_group_member_handler(
    actor: Authorized<ManageContactCircles>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<AddGroupMemberRequest>,
    uc: web::Data<Arc<AddCircleMember>>,
) -> Result<web::Json<AddGroupMemberResponse>, ApiError> {
    let circle_id = CircleId::from_uuid(path.into_inner());
    let target_user_id = parse_target_user_id(&body.into_inner().user_id)?;
    uc.execute(AddCircleMemberCommand {
        circle_id,
        actor_id: actor.user_id(),
        target_user_id,
    })
    .await?;
    Ok(web::Json(AddGroupMemberResponse { added: true }))
}
