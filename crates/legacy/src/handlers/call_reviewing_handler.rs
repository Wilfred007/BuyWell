use actix_web::{web, HttpRequest, HttpResponse, HttpMessage};
use redis::Client as RedisClient;
use sqlx::PgPool;
use std::sync::Arc;

use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;
use crate::models::response::ApiResponse;
use crate::handlers::ws_handler::UserConnMap;
use crate::services::call::{BatchDispatchService, CandidateStatus};

/// POST /v1/calls/:channelId/reviewing
/// Vendor marks call as "reviewing" (opened the IncomingCall screen)
pub async fn mark_call_reviewing(
    req: HttpRequest,
    pool: web::Data<PgPool>,
    redis: web::Data<Arc<RedisClient>>,
    user_conn_map: web::Data<UserConnMap>,
    channel_id: web::Path<String>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let vendor_id = authenticated_user.user_id;

    let channel_id = channel_id.into_inner();

    // Initialize batch dispatch service
    let batch_service = BatchDispatchService::new(pool.get_ref().clone(), redis.get_ref().clone());

    // Get batch call state
    if let Some(mut state) = batch_service.get_state(&channel_id).await? {
        // Check if this vendor is the current candidate
        if let Some(current_candidate) = state.current_candidate() {
            if current_candidate.id == vendor_id.to_string() {
                // Update status to Reviewing
                let reviewing_status = CandidateStatus::Reviewing {
                    started_at: chrono::Utc::now(),
                };
                state.update_status(&vendor_id.to_string(), reviewing_status);

                // Save updated state
                batch_service.save_state(&state).await?;

                // Update dispatch log
                batch_service
                    .update_dispatch_log(&channel_id, &vendor_id.to_string(), "reviewing", None)
                    .await?;

                // Broadcast update to caller
                batch_service
                    .broadcast_candidate_update(
                        &user_conn_map,
                        &state,
                        &vendor_id.to_string(),
                        "reviewing",
                        None,
                    )
                    .await;

                return Ok(HttpResponse::Ok().json(ApiResponse::success(
                    serde_json::json!({ "status": "reviewing" }),
                    "Call marked as reviewing",
                )));
            }
        }
    }

    // If not in batch call state, just return success (direct call, not batch)
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({ "status": "ok" }),
        "Review status recorded",
    )))
}
