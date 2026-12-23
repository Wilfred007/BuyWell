use crate::{
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    services::chat_assignment_service::{
        ChatAssignmentService, TransferConversationRequest, UpdateAvailabilityRequest,
    },
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct StoreIdQuery {
    store_id: Uuid,
}

#[derive(Deserialize)]
pub struct AssignRequest {
    pub store_id: Uuid,
    pub assign_to_user_id: Uuid,
    pub reason: Option<String>,
}

/// POST /api/v1/chat/conversations/{conversation_id}/assign
/// Manually assign a conversation to a team member
pub async fn assign_conversation(
    req: HttpRequest,
    conversation_id: web::Path<Uuid>,
    request: web::Json<AssignRequest>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let assignment = assignment_service
        .manually_assign_conversation(
            *conversation_id,
            request.store_id,
            request.assign_to_user_id,
            user_id,
            request.reason.clone(),
        )
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": assignment,
        "message": "Conversation assigned successfully"
    })))
}

/// POST /api/v1/chat/conversations/{conversation_id}/transfer
/// Transfer a conversation to another team member
pub async fn transfer_conversation(
    req: HttpRequest,
    conversation_id: web::Path<Uuid>,
    request: web::Json<TransferConversationRequest>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let assignment = assignment_service
        .transfer_conversation(
            *conversation_id,
            request.to_user_id,
            user_id,
            request.reason.clone(),
        )
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": assignment,
        "message": "Conversation transferred successfully"
    })))
}

/// POST /api/v1/chat/conversations/{conversation_id}/unassign
/// Return conversation to unassigned queue
pub async fn unassign_conversation(
    req: HttpRequest,
    conversation_id: web::Path<Uuid>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    assignment_service
        .unassign_conversation(*conversation_id, user_id)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "message": "Conversation unassigned successfully"
    })))
}

/// POST /api/v1/chat/conversations/{conversation_id}/resolve
/// Mark conversation as resolved/closed
pub async fn resolve_conversation(
    req: HttpRequest,
    conversation_id: web::Path<Uuid>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    assignment_service
        .resolve_conversation(*conversation_id, user_id)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "message": "Conversation resolved successfully"
    })))
}

/// GET /api/v1/chat/team/unassigned?store_id={uuid}
/// Get all unassigned chats for a store
pub async fn get_unassigned_chats(
    req: HttpRequest,
    query: web::Query<StoreIdQuery>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let conversation_ids = assignment_service
        .get_unassigned_chats(query.store_id, user_id)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": {
            "conversation_ids": conversation_ids,
            "count": conversation_ids.len()
        }
    })))
}

/// GET /api/v1/chat/team/my-chats?store_id={uuid}
/// Get all chats assigned to authenticated user
pub async fn get_my_chats(
    req: HttpRequest,
    query: web::Query<StoreIdQuery>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let conversation_ids = assignment_service
        .get_my_assigned_chats(user_id, query.store_id)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": {
            "conversation_ids": conversation_ids,
            "count": conversation_ids.len()
        }
    })))
}

/// GET /api/v1/chat/team/workload?store_id={uuid}
/// Get team performance dashboard data
pub async fn get_team_workload(
    req: HttpRequest,
    query: web::Query<StoreIdQuery>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let workload = assignment_service
        .get_team_workload(query.store_id, user_id)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": workload
    })))
}

/// POST /api/v1/chat/team/availability
/// Update team member's availability for auto-assignment
pub async fn update_availability(
    req: HttpRequest,
    request: web::Json<UpdateAvailabilityRequest>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    assignment_service
        .update_team_member_availability(user_id, request.store_id, request.is_available)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "message": "Availability updated successfully"
    })))
}
