use crate::middleware::auth::{extract_store_id, AuthenticatedUser};
use crate::models::order::order_edit_proposal::{
    ApproveProposalRequest, CreateProposalRequest, RejectProposalRequest,
};
use crate::models::response::ApiResponse;
use crate::services::notification_service::NotificationService;
use crate::services::order_edit_proposal_service::OrderEditProposalService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Responder};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

/// Create an order edit proposal (Store handler)
pub async fn create_order_edit_proposal(
    pool: web::Data<PgPool>,
    order_id: web::Path<Uuid>,
    req: web::Json<CreateProposalRequest>,
    http_req: HttpRequest,
    notification_service: web::Data<Arc<NotificationService>>,
) -> impl Responder {
    // Extract store_id from middleware
    let store_id = match extract_store_id(&http_req, &pool).await {
        Ok(id) => id,
        Err(_) => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Store authentication required"));
        }
    };

    // Extract proposer user_id (store owner/team member)
    let proposer_id = match http_req.extensions().get::<AuthenticatedUser>() {
        Some(user) => user.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };

    // Create proposal
    match OrderEditProposalService::create_proposal(
        &pool,
        *order_id,
        store_id,
        proposer_id,
        req.into_inner(),
    )
    .await
    {
        Ok(proposal) => {
            // Fetch user_id for notification
            if let Ok(Some(user_id)) =
                sqlx::query_scalar::<_, Uuid>("SELECT user_id FROM orders WHERE id = $1")
                    .bind(*order_id)
                    .fetch_optional(pool.as_ref())
                    .await
            {
                let notification_data = serde_json::json!({
                    "proposal_id": proposal.id.to_string(),
                    "order_id": proposal.order_id.to_string(),
                    "store_name": proposal.store_name,
                    "amount_difference": proposal.amount_difference,
                    "expires_at": proposal.expires_at.to_rfc3339(),
                });

                let notification_request = crate::models::store::NotificationCreateRequest {
                    user_id,
                    store_id: Some(proposal.store_id),
                    notification_type: "ORDER_EDIT_PROPOSAL".to_string(),
                    title: "Order Update Request".to_string(),
                    message: format!(
                        "{} has requested changes to your order",
                        proposal.store_name
                    ),
                    metadata: Some(notification_data),
                };

                let _ = notification_service
                    .create_notification(notification_request)
                    .await;
            }

            HttpResponse::Ok().json(ApiResponse::success(
                proposal,
                "Proposal created successfully",
            ))
        }
        Err(e) => {
            log::error!("Failed to create order edit proposal: {}", e);
            HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string()))
        }
    }
}

/// Get proposal details
pub async fn get_proposal_details(
    pool: web::Data<PgPool>,
    proposal_id: web::Path<Uuid>,
    http_req: HttpRequest,
) -> impl Responder {
    // Authenticate user
    let auth_user = match http_req.extensions().get::<AuthenticatedUser>() {
        Some(user) => user.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };

    match OrderEditProposalService::get_proposal(&pool, *proposal_id).await {
        Ok(proposal) => {
            // Verify user has access
            match sqlx::query_scalar::<_, bool>(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM order_edit_proposals oep
                    JOIN orders o ON oep.order_id = o.id
                    JOIN stores s ON oep.store_id = s.id
                    WHERE oep.id = $1 AND (o.user_id = $2 OR s.owner_id = $2)
                )
                "#,
            )
            .bind(*proposal_id)
            .bind(auth_user)
            .fetch_one(pool.as_ref())
            .await
            {
                Ok(true) => HttpResponse::Ok().json(ApiResponse::success(
                    proposal,
                    "Proposal fetched successfully",
                )),
                Ok(false) => {
                    HttpResponse::Forbidden().json(ApiResponse::<()>::error("Access denied"))
                }
                Err(e) => {
                    log::error!("Failed to check access: {}", e);
                    HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Failed to verify access"))
                }
            }
        }
        Err(e) => {
            log::error!("Failed to get proposal: {}", e);
            HttpResponse::NotFound().json(ApiResponse::<()>::error(&e.to_string()))
        }
    }
}

/// List pending proposals for user
pub async fn list_user_proposals(pool: web::Data<PgPool>, http_req: HttpRequest) -> impl Responder {
    let user_id = match http_req.extensions().get::<AuthenticatedUser>() {
        Some(user) => user.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };

    match OrderEditProposalService::list_user_proposals(&pool, user_id).await {
        Ok(proposals) => HttpResponse::Ok().json(ApiResponse::success(
            proposals,
            "Proposals fetched successfully",
        )),
        Err(e) => {
            log::error!("Failed to list proposals: {}", e);
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string()))
        }
    }
}

/// Approve an order edit proposal (User handler)
pub async fn approve_proposal(
    pool: web::Data<PgPool>,
    proposal_id: web::Path<Uuid>,
    req: web::Json<ApproveProposalRequest>,
    http_req: HttpRequest,
    notification_service: web::Data<Arc<NotificationService>>,
) -> impl Responder {
    let user_id = match http_req.extensions().get::<AuthenticatedUser>() {
        Some(user) => user.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };

    match OrderEditProposalService::approve_proposal(&pool, *proposal_id, user_id, req.into_inner())
        .await
    {
        Ok(updated_order) => {
            // Send notification to store
            if let Ok(proposal) = OrderEditProposalService::get_proposal(&pool, *proposal_id).await
            {
                if let Ok(Some(store_owner_id)) =
                    sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM stores WHERE id = $1")
                        .bind(proposal.store_id)
                        .fetch_optional(pool.as_ref())
                        .await
                {
                    let notification_request = crate::models::store::NotificationCreateRequest {
                        user_id: store_owner_id,
                        store_id: Some(proposal.store_id),
                        notification_type: "ORDER_EDIT_APPROVED".to_string(),
                        title: "Order Edit Approved".to_string(),
                        message: "Customer approved your order changes".to_string(),
                        metadata: Some(serde_json::json!({
                            "proposal_id": proposal.id.to_string(),
                            "order_id": proposal.order_id.to_string(),
                        })),
                    };

                    let _ = notification_service
                        .create_notification(notification_request)
                        .await;
                }
            }

            HttpResponse::Ok().json(ApiResponse::success(
                updated_order,
                "Proposal approved successfully",
            ))
        }
        Err(e) => {
            log::error!("Failed to approve proposal: {}", e);
            HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string()))
        }
    }
}

/// Reject an order edit proposal (User handler)
pub async fn reject_proposal(
    pool: web::Data<PgPool>,
    proposal_id: web::Path<Uuid>,
    req: web::Json<RejectProposalRequest>,
    http_req: HttpRequest,
    notification_service: web::Data<Arc<NotificationService>>,
) -> impl Responder {
    let user_id = match http_req.extensions().get::<AuthenticatedUser>() {
        Some(user) => user.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };

    match OrderEditProposalService::reject_proposal(&pool, *proposal_id, user_id, req.into_inner())
        .await
    {
        Ok(()) => {
            // Send notification to store
            if let Ok(proposal) = OrderEditProposalService::get_proposal(&pool, *proposal_id).await
            {
                if let Ok(Some(store_owner_id)) =
                    sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM stores WHERE id = $1")
                        .bind(proposal.store_id)
                        .fetch_optional(pool.as_ref())
                        .await
                {
                    let notification_request = crate::models::store::NotificationCreateRequest {
                        user_id: store_owner_id,
                        store_id: Some(proposal.store_id),
                        notification_type: "ORDER_EDIT_REJECTED".to_string(),
                        title: "Order Edit Rejected".to_string(),
                        message: "Customer rejected your order changes".to_string(),
                        metadata: Some(serde_json::json!({
                            "proposal_id": proposal.id.to_string(),
                            "order_id": proposal.order_id.to_string(),
                            "rejection_reason": proposal.rejection_reason,
                        })),
                    };

                    let _ = notification_service
                        .create_notification(notification_request)
                        .await;
                }
            }

            HttpResponse::Ok().json(ApiResponse::success(
                "Success".to_string(),
                "Proposal rejected successfully",
            ))
        }
        Err(e) => {
            log::error!("Failed to reject proposal: {}", e);
            HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string()))
        }
    }
}
