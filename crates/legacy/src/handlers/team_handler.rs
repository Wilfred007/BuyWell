use crate::{
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    services::team_management_service::{
        AddTeamMemberRequest, TeamManagementService, TeamMemberResponse, UpdatePermissionsRequest,
    },
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Result};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct TeamMemberQuery {
    store_id: Uuid,
}

#[derive(Deserialize)]
pub struct RemoveMemberRequest {
    store_id: Uuid,
    user_id: Uuid,
}

/// POST /api/v1/team/members
/// Add a new team member (immediately added, no invitation flow)
pub async fn add_team_member(
    req: HttpRequest,
    request: web::Json<AddTeamMemberRequest>,
    team_service: web::Data<TeamManagementService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let member = team_service
        .add_team_member(request.into_inner(), user_id)
        .await?;

    let member_response: TeamMemberResponse = member.into();

    Ok(HttpResponse::Created().json(serde_json::json!({
        "success": true,
        "data": {
            "member": member_response
        },
        "message": "Team member added successfully"
    })))
}

/// GET /api/v1/team/members?store_id={uuid}
/// Get all team members for a store
pub async fn get_team_members(
    req: HttpRequest,
    query: web::Query<TeamMemberQuery>,
    team_service: web::Data<TeamManagementService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let members = team_service
        .get_team_members(query.store_id, user_id)
        .await?;

    let members_response: Vec<TeamMemberResponse> = members.into_iter().map(|m| m.into()).collect();

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": {
            "members": members_response,
            "total_count": members_response.len()
        }
    })))
}

/// DELETE /api/v1/team/members
/// Remove a team member
pub async fn remove_team_member(
    req: HttpRequest,
    request: web::Json<RemoveMemberRequest>,
    team_service: web::Data<TeamManagementService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    team_service
        .remove_team_member(request.store_id, request.user_id, user_id)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "message": "Team member removed successfully"
    })))
}

/// PUT /api/v1/team/permissions
/// Update team member permissions
pub async fn update_member_permissions(
    req: HttpRequest,
    request: web::Json<UpdatePermissionsRequest>,
    team_service: web::Data<TeamManagementService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let member = team_service
        .update_member_permissions(request.into_inner(), user_id)
        .await?;

    let member_response: TeamMemberResponse = member.into();

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": {
            "member": member_response
        },
        "message": "Permissions updated successfully"
    })))
}
