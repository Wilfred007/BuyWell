use crate::config::Config;
use crate::db::DbPool;
use crate::errors::AppError;
use crate::middleware::AuthenticatedUser;
use crate::models::auth::User;
use crate::models::call::call_settings::CallAvailabilityMode;
use crate::models::call::{CallNotificationData, CreateCallSession, JoinCallRequest};
use crate::models::response::ApiResponse;
use crate::services::call::CallNotificationService;
use crate::services::call_service::CallService;
use crate::services::call_settings_service::CallSettingsService;
use crate::utils::livekit::LiveKitTokenService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use chrono::{naive::NaiveTime, Datelike};
use log::info;
use redis::Client as RedisClient;
use serde::Serialize;
use std::env;
use std::sync::Arc;
use uuid::Uuid;

fn extract_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    info!("extract_user_id: called");
    let binding = req.extensions();
    let authenticated_user = binding
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?;
    info!(
        "extract_user_id: found AuthenticatedUser for user_id: {}",
        authenticated_user.user_id
    );
    Ok(authenticated_user.user_id)
}

pub async fn create_call(
    req: HttpRequest,
    create_call: web::Json<CreateCallSession>,
    call_service: web::Data<Arc<CallService>>,
    call_settings_service: web::Data<CallSettingsService>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Get call settings - ignore error if user doesn't have settings (e.g. regular user)
    let call_settings = match call_settings_service.get_call_settings(user_id).await {
        Ok(settings) => settings,
        Err(_) => None,
    };

    if let Some(settings) = call_settings {
        // Check mute status first - this overrides all other settings
        if settings.calls_muted {
            return Ok(HttpResponse::Forbidden()
                .json(ApiResponse::<()>::error("Calls are currently muted")));
        }

        if settings.availability_mode == CallAvailabilityMode::OfflineOnly {
            return Ok(HttpResponse::Forbidden().json(ApiResponse::<()>::error(
                "Calls are not allowed for this user",
            )));
        }

        let now = chrono::Utc::now().naive_utc();
        let today = now.date().weekday().num_days_from_monday() as i32; // 0=Monday, 1=Tuesday, etc.
        let mut allowed = true;
        if !settings.schedule_slots.is_empty() {
            allowed = false;
            for slot in &settings.schedule_slots {
                let day_of_week: i32 = slot.day_of_week.parse().map_err(|e| {
                    AppError::ValidationError(format!("Invalid day_of_week: {}", e))
                })?;

                let start_time = NaiveTime::parse_from_str(&slot.start_time, "%H:%M")
                    .map_err(|e| AppError::ValidationError(format!("Invalid start time: {}", e)))?;
                let end_time = NaiveTime::parse_from_str(&slot.end_time, "%H:%M")
                    .map_err(|e| AppError::ValidationError(format!("Invalid end time: {}", e)))?;

                if day_of_week == today && start_time <= now.time() && now.time() <= end_time {
                    allowed = true;
                    break;
                }
            }
        }
        if !allowed {
            return Ok(HttpResponse::Forbidden().json(ApiResponse::<()>::error(
                "Calls are not allowed at this time according to your schedule.",
            )));
        }

        if !settings.queue_enabled {
            return Ok(HttpResponse::Forbidden().json(ApiResponse::<()>::error(
                "Call queue is disabled for this user.",
            )));
        }
    }

    let call_session = call_service
        .create_call_session(create_call.into_inner(), user_id)
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse {
        success: true,
        message: "Call session created successfully".to_string(),
        data: Some(call_session),
    }))
}

pub async fn start_call(
    req: HttpRequest,
    path: web::Path<String>,
    call_service: web::Data<Arc<CallService>>,
    pool: web::Data<DbPool>,
    redis: web::Data<Arc<RedisClient>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let call_id = path.into_inner();

    info!("🎯 REST API: start_call invoked - call_id: {}, caller: {} [BUILD: 2026-06-07-v2]", call_id, user_id);

    let _ = call_service.join_call(&call_id, user_id).await?;

    let call_session = call_service.get_call_session_by_id(&call_id).await?;

    // Fetch call details to send VoIP push notification
    // Query calls table for the channel_id, caller_id, callee_id, and call_type
    let call_record: Option<crate::models::call::call::Call> = sqlx::query_as(
        r#"
        SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id,
               intent_type, request_description, urgency_level,
               is_one_time, location_type, frequency_type,
               questionnaire_confirmed, created_at
        FROM calls
        WHERE id = $1
        LIMIT 1
        "#
    )
    .bind(call_session.id)
    .fetch_optional(pool.get_ref())
    .await?;

    if let Some(call) = call_record {
        info!("🚀 REST API: Sending VoIP push for call - channel: {}, caller: {}, callee: {}", 
            call.channel_id, call.caller_id, call.callee_id);

        // Fetch caller info for notification
        let caller_uuid = Uuid::parse_str(&call.caller_id)
            .map_err(|_| AppError::BadRequestError("Invalid caller_id".to_string()))?;

        let caller_user: Option<User> = sqlx::query_as::<_, User>(
            "SELECT * FROM users WHERE id = $1 AND status = 'active' LIMIT 1",
        )
        .bind(caller_uuid)
        .fetch_optional(pool.get_ref())
        .await?;

        let (caller_name, caller_full_name, caller_profile_image_url) = if let Some(user) = caller_user {
            let full_name = match (&user.first_name, &user.last_name) {
                (Some(first), Some(last)) => format!("{} {}", first, last),
                (Some(first), None) => first.clone(),
                (None, Some(last)) => last.clone(),
                (None, None) => "Unknown".to_string(),
            };
            let name = user.first_name.clone().unwrap_or_else(|| {
                user.last_name
                    .clone()
                    .unwrap_or_else(|| "Unknown".to_string())
            });
            let profile_image_url = user
                .profile_image_id
                .as_ref()
                .map(|image_id| format!("{}/{}/public", config.cloudflare.delivery_url, image_id));
            (Some(name), Some(full_name), profile_image_url)
        } else {
            (None, None, None)
        };

        // Build questionnaire if available
        let questionnaire = if call.intent_type.is_some() {
            Some(crate::models::call::QuestionnaireData {
                intent_type: format!("{:?}", call.intent_type.unwrap()),
                request_description: call.request_description.clone().unwrap_or_default(),
                urgency_level: format!("{:?}", call.urgency_level.unwrap()),
                is_one_time: call.is_one_time.unwrap_or(false),
                location_type: call.location_type.map(|l| format!("{:?}", l)),
                frequency_type: format!("{:?}", call.frequency_type.unwrap()),
                call_request_images: None,
                confirmed: call.questionnaire_confirmed,
            })
        } else {
            None
        };

        // Send VoIP push notification
        let notification_service = CallNotificationService::new(
            pool.get_ref().clone(),
            redis.get_ref().clone(),
            Arc::new(config.get_ref().clone()),
        );

        let store_name: Option<String> = if let Some(ref sid) = call.store_id {
            match Uuid::parse_str(sid) {
                Ok(store_uuid) => sqlx::query_scalar::<_, String>(
                    "SELECT name FROM stores WHERE id = $1 AND status = 'active'",
                )
                .bind(store_uuid)
                .fetch_optional(pool.get_ref())
                .await
                .unwrap_or(None),
                Err(_) => None,
            }
        } else {
            None
        };

        let notification_data = CallNotificationData {
            callee_id: call.callee_id.clone(),
            caller_id: call.caller_id.clone(),
            caller_name,
            caller_full_name,
            caller_profile_image_url,
            call_type: call.call_type.clone(),
            channel_id: call.channel_id.clone(),
            call_request: None,
            store_id: call.store_id.clone(),
            store_name,
            // Read directly from the DB record so direct calls (no questionnaire)
            // are also covered, and the enum is converted to the snake_case string
            // the client expects rather than the Rust Debug representation.
            intent_type: call.intent_type.as_ref().map(|it| {
                use crate::models::call::call::CallIntentType;
                match it {
                    CallIntentType::BrowsingInquiry => "browsing_inquiry",
                    CallIntentType::ReadyToBuy => "ready_to_buy",
                    CallIntentType::Enquiry => "enquiry",
                }
                .to_string()
            }),
            request_description: call.request_description.clone(),
            questionnaire,
            call_ui_type: Some(if call.store_id.is_some() {
                "store".to_string()
            } else {
                "direct".to_string()
            }),
            call_uuid: Some(call.id.to_string()),
            token: None,
        };

        info!("🔥 REST API: Spawning async task to send VoIP notification");
        actix_rt::spawn(async move {
            info!("📲 REST API: Calling send_firebase_call_notification for callee: {}", notification_data.callee_id);
            notification_service
                .send_firebase_call_notification(&notification_data)
                .await;
            info!("✅ REST API: Finished send_firebase_call_notification");
        });
    } else {
        info!("⚠️  REST API: Call record not found for call_session.id: {}", call_session.id);
    }

    Ok(HttpResponse::Ok().json(ApiResponse {
        success: true,
        message: "Call started successfully".to_string(),
        data: Some(call_session),
    }))
}

/// `POST /v1/calls/{id}/end` is shared by two unrelated concerns that happen
/// to share a URL: the multi-party call-session room bookkeeping
/// (`call_participants`, via `leave_call`) and the `calls.status` ringing/
/// accepted/declined/ended/missed state machine added for the call-control
/// API. We run the new state-machine termination first (caller OR callee,
/// gated on `calls.status`), then fall back to the older room-leave
/// behavior, which is harmless to run unconditionally since it operates on
/// an entirely separate table.
// Many params: one per actix extractor (services + request parts) — this
// crossed clippy's default threshold when the PSTN-teardown params were
// added; splitting them into a struct just for this lint isn't worth it for
// a handler whose whole body already reads as "gather deps, do the thing".
#[allow(clippy::too_many_arguments)]
pub async fn end_call(
    req: HttpRequest,
    path: web::Path<String>,
    call_service: web::Data<Arc<CallService>>,
    pool: web::Data<DbPool>,
    config: web::Data<Config>,
    user_map: web::Data<crate::handlers::ws_handler::UserConnMap>,
    bulk_signals: web::Data<crate::services::call::BulkDispatchSignalMap>,
    pstn_fallback_service: web::Data<
        Arc<crate::services::pstn_fallback_service::PstnFallbackService>,
    >,
    direct_call_service: web::Data<Arc<crate::services::direct_call_service::DirectCallService>>,
) -> Result<HttpResponse, AppError> {
    use crate::handlers::ws_handler::{broadcast_to_user, WsOutgoingMessage};
    use crate::models::response::ApiResponse as Api;
    use crate::services::call::{BulkSignal, current_ringing_user_ids};
    use crate::services::call::control::{self, ParticipantRole};
    use crate::services::call::CallTerminationService;

    let user_id = extract_user_id(&req)?;
    let user_id_str = user_id.to_string();
    let id = path.into_inner();

    if let Ok(channel_id) = control::resolve_channel_id(&pool, &id).await {
        // For bulk dispatch calls where the caller hangs up mid-queue, signal the loop.
        if current_ringing_user_ids(&pool, &channel_id).await.is_some() {
            if let Some(tx) = bulk_signals.get(&channel_id) {
                let _ = tx.send(BulkSignal::CallerHungUp);
            }
        }

        let calls = control::fetch_channel_calls(&pool, &channel_id).await?;
        let role = control::require_participant(
            &calls,
            &user_id_str,
            &[ParticipantRole::Caller, ParticipantRole::Callee],
        )?;

        let any_accepted = calls.iter().any(|c| c.status == "accepted");
        let any_ringing = calls.iter().any(|c| c.status == "ringing");

        if any_accepted || any_ringing {
            if any_ringing && !any_accepted && role == ParticipantRole::Callee {
                return Err(AppError::BadRequestError(
                    "call is still ringing; use /decline instead".to_string(),
                ));
            }

            let accepted_at = if any_accepted {
                control::accepted_at_for_channel(&pool, &channel_id).await?
            } else {
                None
            };

            let outcome = control::mark_terminated(
                &pool,
                &channel_id,
                user_id,
                any_accepted,
                accepted_at,
            )
            .await?;

            // Offline-contact-calling (id_type "phone_number") calls have a
            // live LiveKit/PSTN room behind them that this DB-only
            // termination doesn't know about. Tear it down here instead of
            // leaving it for the 120s duration cap to catch (spec §7).
            if let Ok(Some(phone_number)) = sqlx::query_scalar::<_, String>(
                "SELECT callee_id FROM calls WHERE channel_id = $1 AND id_type = 'phone_number' LIMIT 1",
            )
            .bind(&channel_id)
            .fetch_optional(pool.get_ref())
            .await
            {
                if let Ok(Some(room_name)) =
                    pstn_fallback_service.get_fallback_room(&channel_id, &phone_number)
                {
                    crate::handlers::livekit_webhook_handler::finalize_call_end(
                        &room_name,
                        "ended_by_caller",
                        pstn_fallback_service.get_ref(),
                        direct_call_service.get_ref(),
                        &user_map,
                        pool.get_ref(),
                        &config.termii,
                        &bulk_signals,
                    )
                    .await;
                }
            }

            let caller_id = calls[0].caller_id.clone();
            let other_participants: Vec<&str> = if any_accepted {
                if let Some(accepted_callee) =
                    calls.iter().find(|c| c.status == "accepted")
                {
                    if user_id_str == caller_id {
                        vec![accepted_callee.callee_id.as_str()]
                    } else {
                        vec![caller_id.as_str()]
                    }
                } else {
                    vec![]
                }
            } else {
                // Never accepted: notify every still/was-ringing callee.
                calls.iter().map(|c| c.callee_id.as_str()).collect()
            };

            for participant_id in other_participants {
                broadcast_to_user(
                    &user_map,
                    participant_id,
                    serde_json::to_string(&WsOutgoingMessage::CallEnded {
                        channel_id: channel_id.clone(),
                        ended_by: user_id_str.clone(),
                        reason: None,
                    })
                    .unwrap_or_default(),
                );
            }

            // Best-effort: also tear down any multi-party room bookkeeping
            // for this channel (`call_participants`), if one exists. Most
            // ringing/accepted 1:1 or fan-out calls never created one, so a
            // not-found here is expected and not an error for this request.
            if let Err(e) = call_service.leave_call(&channel_id, user_id).await {
                info!(
                    "end_call: no call_session room to leave for channel {} ({})",
                    channel_id, e
                );
            }

            // A call that was actually connected may belong to a store with
            // call-waiting enabled — re-run the queue dequeue step that
            // `CallTerminationService::end_call` already implements, so the
            // next queued caller gets connected. (Status was already set by
            // `mark_terminated` above; this re-applies the same "ended"
            // status, which is a harmless no-op.)
            if any_accepted {
                let termination_service = CallTerminationService::new(
                    pool.get_ref().clone(),
                    Arc::new(config.get_ref().clone()),
                    call_service.get_ref().clone(),
                );
                if let Err(e) = termination_service.end_call(&channel_id, &user_id_str).await {
                    log::warn!(
                        "end_call: queue dequeue step failed for channel {}: {}",
                        channel_id, e
                    );
                }
            }

            return Ok(HttpResponse::Ok().json(Api::success(
                serde_json::json!({
                    "status": outcome.status,
                    "channel_id": channel_id,
                    "ended_at": outcome.ended_at,
                    "duration_seconds": outcome.duration_seconds,
                }),
                "Call ended",
            )));
        }

        // Already terminal (declined/ended/missed) for everyone on this channel.
        return Ok(HttpResponse::Conflict().json(Api::message_and_data(
            serde_json::json!({
                "status": calls[0].status,
                "channel_id": channel_id,
            }),
            &format!("call already {}", calls[0].status),
        )));
    }

    // Not a `calls` row at all (or already gone) — fall back to the
    // pre-existing room-participant cleanup for multi-party sessions.
    let _ = call_service.leave_call(&id, user_id).await?;
    let call_session = call_service.get_call_session_by_id(&id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse {
        success: true,
        message: "Left call successfully".to_string(),
        data: Some(call_session),
    }))
}

pub async fn join_call(
    req: HttpRequest,
    join_request: web::Json<JoinCallRequest>,
    call_service: web::Data<Arc<CallService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    let _ = call_service
        .join_call(&join_request.call_id, user_id)
        .await?;

    let participants = call_service
        .get_active_participants(&join_request.call_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse {
        success: true,
        message: "Joined call successfully".to_string(),
        data: Some(participants),
    }))
}

pub async fn leave_call(
    req: HttpRequest,
    path: web::Path<String>,
    call_service: web::Data<Arc<CallService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let call_id = path.into_inner();

    let _ = call_service.leave_call(&call_id, user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse {
        success: true,
        message: "Left call successfully".to_string(),
        data: None::<()>,
    }))
}

pub async fn get_call_participants(
    path: web::Path<String>,
    call_service: web::Data<Arc<CallService>>,
) -> Result<HttpResponse, AppError> {
    let call_id = path.into_inner();

    let participants = call_service.get_active_participants(&call_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse {
        success: true,
        message: "Call participants retrieved successfully".to_string(),
        data: Some(participants),
    }))
}

pub async fn get_call_history(
    req: HttpRequest,
    call_service: web::Data<Arc<CallService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    let call_history = call_service.get_user_call_history(user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse {
        success: true,
        message: "Call history retrieved successfully".to_string(),
        data: Some(call_history),
    }))
}

pub async fn get_call_session(
    path: web::Path<String>,
    call_service: web::Data<Arc<CallService>>,
) -> Result<HttpResponse, AppError> {
    let call_id = path.into_inner();

    let call_session = call_service.get_call_session_by_id(&call_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse {
        success: true,
        message: "Call session retrieved successfully".to_string(),
        data: Some(call_session),
    }))
}

/// Handler to generate a LiveKit token for a user to join a room
pub async fn get_livekit_token(
    req: HttpRequest,
    path: web::Path<String>, // room name (call_id)
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let room = path.into_inner();

    // Load from env (or config)
    let api_key = env::var("LIVEKIT_API_KEY").unwrap_or_else(|_| "devkey".to_string());
    let api_secret = env::var("LIVEKIT_API_SECRET").unwrap_or_else(|_| "devsecret".to_string());
    let ttl_secs: Option<u64> = env::var("LIVEKIT_ROOM_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok());

    let token = LiveKitTokenService::create_token(
        &api_key,
        &api_secret,
        &user_id.to_string(),
        &room,
        ttl_secs,
    )?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(token, "LiveKit token generated")))
}

/// Response DTO for call notification details
#[derive(Debug, Serialize)]
pub struct CallNotificationDetails {
    pub call_id: Uuid,
    pub caller_id: String,
    pub caller_name: Option<String>,
    pub caller_full_name: Option<String>,
    pub caller_profile_image_url: Option<String>,
    pub call_type: String,
    pub channel_id: String,
    pub status: String,
    pub store_id: Option<String>,
    pub call_request: Option<String>,
    pub has_video: bool,
    pub native_call_ui: bool,
}

/// Get call details from notification (for native call UI)
/// This endpoint is called when user clicks on a call notification
pub async fn get_call_from_notification(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<DbPool>,
    config: web::Data<Config>,
    call_service: web::Data<Arc<CallService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let channel_id = path.into_inner();

    info!(
        "Getting call details from notification for user {} and channel_id {}",
        user_id, channel_id
    );

    // Get call by channel_id
    let call = call_service.get_call_by_channel_id(&channel_id).await?;

    // Verify that the authenticated user is the callee
    let callee_uuid = Uuid::parse_str(&call.callee_id)
        .map_err(|_| AppError::BadRequestError("Invalid callee_id in call record".to_string()))?;

    if callee_uuid != user_id {
        return Err(AppError::ForbiddenError(
            "You are not authorized to view this call".to_string(),
        ));
    }

    // Fetch caller information
    let caller_uuid = Uuid::parse_str(&call.caller_id)
        .map_err(|_| AppError::BadRequestError("Invalid caller_id in call record".to_string()))?;

    let caller_user: Option<User> = sqlx::query_as::<_, User>(
        "SELECT * FROM users WHERE id = $1 AND status = 'active' LIMIT 1",
    )
    .bind(caller_uuid)
    .fetch_optional(pool.get_ref())
    .await?;

    let (caller_name, caller_full_name, caller_profile_image_url) = if let Some(user) = caller_user
    {
        let full_name = match (&user.first_name, &user.last_name) {
            (Some(first), Some(last)) => format!("{} {}", first, last),
            (Some(first), None) => first.clone(),
            (None, Some(last)) => last.clone(),
            (None, None) => "Unknown".to_string(),
        };
        let name = user.first_name.clone().unwrap_or_else(|| {
            user.last_name
                .clone()
                .unwrap_or_else(|| "Unknown".to_string())
        });
        let profile_image_url = user
            .profile_image_id
            .as_ref()
            .map(|image_id| format!("{}/{}/public", config.cloudflare.delivery_url, image_id));
        (Some(name), Some(full_name), profile_image_url)
    } else {
        (None, None, None)
    };

    // Determine if this is a video call
    let has_video = call.call_type.to_lowercase() == "video";

    let details = CallNotificationDetails {
        call_id: call.id,
        caller_id: call.caller_id,
        caller_name,
        caller_full_name,
        caller_profile_image_url,
        call_type: call.call_type,
        channel_id: call.channel_id,
        status: call.status,
        store_id: call.store_id,
        call_request: None, // Would need to be stored separately or retrieved from notifications
        has_video,
        native_call_ui: true,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        details,
        "Call details retrieved successfully",
    )))
}

/// GET /v1/calls/batches/{batch_id}
/// Retrieve current state of a batch dispatch for recovery after disconnect/reconnect
pub async fn get_batch_state(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let batch_id = path.into_inner();
    let user_id = extract_user_id(&req)?;

    info!("Getting batch state for batch_id={}, user={}", batch_id, user_id);

    // Get routing session
    let session = sqlx::query_as::<_, crate::models::call::routing_session::RoutingSession>(
        "SELECT * FROM routing_sessions WHERE batch_id = $1 AND customer_id = $2"
    )
    .bind(batch_id)
    .bind(user_id)
    .fetch_optional(db.get_ref())
    .await
    .map_err(|e| {
        log::error!("Failed to get routing session: {}", e);
        AppError::DatabaseError(e.to_string())
    })?
    .ok_or_else(|| AppError::NotFoundError("Batch not found".to_string()))?;

    // Get all candidates in order
    let candidates = sqlx::query_as::<_, crate::models::call::routing_session::VendorQueueEntry>(
        "SELECT * FROM vendor_queue WHERE routing_session_id = $1 ORDER BY position ASC"
    )
    .bind(session.id)
    .fetch_all(db.get_ref())
    .await
    .map_err(|e| {
        log::error!("Failed to get vendor queue: {}", e);
        AppError::DatabaseError(e.to_string())
    })?;

    // Build candidate DTOs
    let candidate_dtos: Vec<serde_json::Value> = candidates
        .iter()
        .map(|c| {
            serde_json::json!({
                "attempt_id": c.attempt_id,
                "store_id": c.store_id,
                "position": c.position + 1, // 1-indexed for display
                "name": c.snapshot_name,
                "image_url": c.snapshot_image_url,
                "status": c.status.to_lowercase(),
                "ring_started_at": c.ring_started_at,
                "ring_expires_at": c.timeout_expires_at,
                "accepted_by_user_id": c.accepted_by_user_id,
                "reason": c.reason,
            })
        })
        .collect();

    // Find active attempt
    let active_attempt = candidates
        .iter()
        .find(|c| c.status == "RINGING" || c.status == "REVIEWING")
        .map(|c| c.attempt_id);

    let response = serde_json::json!({
        "batch_id": batch_id,
        "channel_id": session.channel_id,
        "status": session.status.to_lowercase(),
        "revision": session.revision,
        "questionnaire_revision": session.questionnaire_revision,
        "active_attempt_id": active_attempt,
        "accepted_attempt_id": session.accepted_attempt_id,
        "terminal_reason": session.terminal_reason,
        "expires_at": session.expires_at,
        "call_type": session.call_type,
        "candidates": candidate_dtos,
        "created_at": session.created_at,
        "finished_at": session.finished_at,
    });

    info!(
        "Batch state retrieved: batch_id={}, status={}, revision={}",
        batch_id, session.status, session.revision
    );

    Ok(HttpResponse::Ok().json(ApiResponse::success(response, "Batch state retrieved")))
}
