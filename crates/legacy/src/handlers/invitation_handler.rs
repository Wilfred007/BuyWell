use crate::{
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    services::team_invitation_service::{InvitationRequest, TeamInvitationService},
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use std::sync::Arc;

/// POST /api/v1/invitations
/// Add a new team member (immediately added if user exists)
pub async fn create_invitation(
    req: HttpRequest,
    request: web::Json<InvitationRequest>,
    invitation_service: web::Data<Arc<TeamInvitationService>>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let response = invitation_service
        .create_invitation(request.into_inner(), user_id)
        .await?;

    Ok(HttpResponse::Created().json(serde_json::json!({
        "success": true,
        "data": response,
        "message": "Team member added successfully"
    })))
}
