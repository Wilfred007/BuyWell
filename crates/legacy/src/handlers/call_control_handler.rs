use crate::db::DbPool;
use crate::errors::AppError;
use crate::handlers::ws_handler::{broadcast_to_user, UserConnMap, WsOutgoingMessage};
use crate::middleware::AuthenticatedUser;
use crate::models::response::ApiResponse;
use crate::services::call::control::{self, AcceptOutcome, ParticipantRole};
use crate::services::call::{BulkDispatchSignalMap, BulkSignal, current_ringing_user_ids};
use crate::utils::livekit::LiveKitTokenService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use chrono::Utc;
use log::{error, info};
use serde::{Deserialize, Serialize};
use std::env;
use std::sync::Arc;
use uuid::Uuid;

fn extract_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    req.extensions()
        .get::<AuthenticatedUser>()
        .map(|u| u.user_id)
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))
}

/// Mints a LiveKit token for a call-control response (accept/decline/end).
///
/// Reads LIVEKIT_API_KEY/SECRET directly rather than through
/// `Config::direct_call` (every accept_call branch below already
/// constructs its own `Config::from_env()` for the sequential-routing
/// path, but decline/end/status don't) — kept as env reads for that
/// reason, but this must fail closed like `optional_livekit_secret` in
/// config.rs, not default to a placeholder. A silent "devkey"/"devsecret"
/// default here is exactly the pattern CLAUDE.md section 2.3 forbids, and it
/// would mint a token LiveKit accepts syntactically but rejects on join
/// with no error surfaced until the client tries to connect.
fn mint_livekit_token(identity: &str, room: &str) -> Result<String, AppError> {
    let api_key = env::var("LIVEKIT_API_KEY").map_err(|_| {
        AppError::InternalServerError("LIVEKIT_API_KEY is not configured".to_string())
    })?;
    let api_secret = env::var("LIVEKIT_API_SECRET").map_err(|_| {
        AppError::InternalServerError("LIVEKIT_API_SECRET is not configured".to_string())
    })?;
    let ttl_secs: Option<u64> = env::var("LIVEKIT_ROOM_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok());

    LiveKitTokenService::create_token(&api_key, &api_secret, identity, room, ttl_secs)
}

#[derive(Serialize)]
struct TerminalStateData {
    status: String,
    channel_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ended_at: Option<chrono::DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accepted_by: Option<String>,
}

/// POST /v1/calls/{id}/accept — callee-only.
pub async fn accept_call(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    bulk_signals: web::Data<BulkDispatchSignalMap>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let user_id_str = user_id.to_string();
    let id = path.into_inner();

    let channel_id = control::resolve_channel_id(&pool, &id).await?;

    // ========================================================================
    // SEQUENTIAL ROUTING: Check if this is a sequential routing session
    // ========================================================================
    use crate::services::call::RoutingSessionService;
    let routing_session_service = RoutingSessionService::new(
        pool.get_ref().clone(),
        crate::config::Config::from_env(),
    );
    
    if let Ok(Some(session)) = routing_session_service.get_session_by_channel(&channel_id).await {
        info!("Sequential routing: Accept call for session {}", session.id);
        
        // Parse store_id from the accepting user's team membership
        let store_id: Option<uuid::Uuid> = sqlx::query_scalar(
            "SELECT store_id FROM store_team_members WHERE user_id = $1 AND status = 'active' LIMIT 1"
        )
        .bind(user_id)
        .fetch_optional(pool.get_ref())
        .await
        .ok()
        .flatten();
        
        if let Some(sid) = store_id {
            use crate::services::call::SequentialRoutingService;
            use crate::services::call_service::CallService;
            use redis::Client as RedisClient;
            
            let redis_client = Arc::new(RedisClient::open(
                std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string())
            ).unwrap());
            let call_service = Arc::new(CallService::new(
                Arc::new(pool.get_ref().clone()),
                redis_client.clone(),
            ));
            let config = Arc::new(crate::config::Config::from_env());
            
            let sequential_service = SequentialRoutingService::new(
                pool.get_ref().clone(),
                redis_client,
                config.clone(),
                call_service,
            );
            
            // Handle vendor accept
            if let Err(e) = sequential_service.handle_vendor_accept(session.id, sid, user_id).await {
                error!("Failed to handle sequential routing accept: {}", e);
            }
            
            // Generate LiveKit token for accepting vendor
            let callee_token = mint_livekit_token(&user_id_str, &channel_id)?;
            let caller_token = mint_livekit_token(&session.customer_id.to_string(), &channel_id)?;
            let server_url = control::livekit_server_url();
            
            // Notify customer that vendor accepted
            broadcast_to_user(
                &user_map,
                &session.customer_id.to_string(),
                serde_json::to_string(&WsOutgoingMessage::CallAccepted {
                    channel_id: channel_id.clone(),
                    token: caller_token,
                    participants: vec![session.customer_id.to_string(), user_id_str.clone()],
                    participant_profiles: vec![],
                    call_request: Some(session.request_description.clone()),
                    server_url: Some(server_url.clone()),
                })
                .unwrap_or_default(),
            );
            
            // Dismiss other team members of this store who are ringing
            let other_team_members: Vec<uuid::Uuid> = sqlx::query_scalar(
                "SELECT user_id FROM store_team_members 
                 WHERE store_id = $1 AND user_id != $2 AND status = 'active'"
            )
            .bind(sid)
            .bind(user_id)
            .fetch_all(pool.get_ref())
            .await
            .unwrap_or_default();
            
            for member_id in other_team_members {
                broadcast_to_user(
                    &user_map,
                    &member_id.to_string(),
                    serde_json::to_string(&WsOutgoingMessage::CallEnded {
                        channel_id: channel_id.clone(),
                        ended_by: user_id_str.clone(),
                        reason: Some("answered_elsewhere".to_string()),
                    })
                    .unwrap_or_default(),
                );
            }
            
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "status": "accepted",
                    "channel_id": channel_id,
                    "livekit_token": callee_token,
                    "server_url": server_url,
                }),
                "Call accepted (sequential routing)",
            )));
        }
    }
    // ========================================================================
    // END SEQUENTIAL ROUTING
    // ========================================================================

    // For bulk dispatch calls, validate the accepting user is the CURRENT ringing vendor
    // (stale /accept check — spec §4).
    if let Some(valid_ids) = current_ringing_user_ids(&pool, &channel_id).await {
        if !valid_ids.iter().any(|uid| uid.eq_ignore_ascii_case(&user_id_str)) {
            return Ok(HttpResponse::Conflict().json(ApiResponse::message_and_data(
                serde_json::json!({ "channel_id": channel_id, "reason": "expired_attempt" }),
                "Your ring window has already expired",
            )));
        }
        // Valid bulk accept — signal the dispatch loop and return the token.
        let callee_token = mint_livekit_token(&user_id_str, &channel_id)?;
        let server_url = control::livekit_server_url();
        if let Some(tx) = bulk_signals.get(&channel_id) {
            let _ = tx.send(BulkSignal::Accepted { vendor_user_id: user_id_str.clone() });
        }
        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            serde_json::json!({
                "status": "accepted",
                "channel_id": channel_id,
                "livekit_token": callee_token,
                "server_url": server_url,
            }),
            "Call accepted",
        )));
    }

    let calls = control::fetch_channel_calls(&pool, &channel_id).await?;
    control::require_participant(&calls, &user_id_str, &[ParticipantRole::Callee])?;

    let caller_id = calls[0].caller_id.clone();
    let call_uuid = calls
        .iter()
        .find(|c| c.callee_id == user_id_str)
        .map(|c| c.id)
        .unwrap_or(calls[0].id);

    let outcome = control::mark_accepted(&pool, &channel_id, &user_id_str).await?;

    let accepted_at = match &outcome {
        AcceptOutcome::Won { accepted_at } => *accepted_at,
        AcceptOutcome::AlreadyAcceptedBySelf { accepted_at } => {
            // Idempotency safety net: return current state without re-broadcasting.
            let server_url = control::livekit_server_url();
            let token = mint_livekit_token(&user_id_str, &channel_id)?;
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "status": "accepted",
                    "channel_id": channel_id,
                    "call_uuid": call_uuid,
                    "livekit_token": token,
                    "server_url": server_url,
                    "accepted_at": accepted_at,
                }),
                "Call already accepted",
            )));
        }
        AcceptOutcome::LostRace { accepted_by } => {
            return Ok(HttpResponse::Conflict().json(ApiResponse::message_and_data(
                serde_json::json!({
                    "status": "accepted",
                    "channel_id": channel_id,
                    "accepted_by": accepted_by,
                }),
                "call already accepted on another device",
            )));
        }
        AcceptOutcome::Terminal { status, ended_at } => {
            return Ok(HttpResponse::Conflict().json(ApiResponse::message_and_data(
                TerminalStateData {
                    status: status.clone(),
                    channel_id: channel_id.clone(),
                    ended_at: *ended_at,
                    accepted_by: None,
                },
                &format!("call already {}", status),
            )));
        }
    };

    let server_url = control::livekit_server_url();
    let callee_token = mint_livekit_token(&user_id_str, &channel_id)?;
    let caller_token = mint_livekit_token(&caller_id, &channel_id)?;

    broadcast_to_user(
        &user_map,
        &caller_id,
        serde_json::to_string(&WsOutgoingMessage::CallAccepted {
            channel_id: channel_id.clone(),
            token: caller_token,
            participants: vec![caller_id.clone(), user_id_str.clone()],
            participant_profiles: vec![],
            call_request: None,
            server_url: Some(server_url.clone()),
        })
        .unwrap_or_default(),
    );

    // Dismiss any other fanned-out callees who lost the race.
    for losing_call in calls.iter().filter(|c| c.callee_id != user_id_str) {
        broadcast_to_user(
            &user_map,
            &losing_call.callee_id,
            serde_json::to_string(&WsOutgoingMessage::CallEnded {
                channel_id: channel_id.clone(),
                ended_by: user_id_str.clone(),
                reason: Some("answered_elsewhere".to_string()),
            })
            .unwrap_or_default(),
        );
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "status": "accepted",
            "channel_id": channel_id,
            "call_uuid": call_uuid,
            "livekit_token": callee_token,
            "server_url": server_url,
            "accepted_at": accepted_at,
        }),
        "Call accepted",
    )))
}

#[derive(Debug, Default, Deserialize)]
pub struct DeclineRequest {
    pub decline_reason: Option<String>,
    pub other_reason: Option<String>,
}

/// POST /v1/calls/{id}/decline — callee-only.
pub async fn decline_call(
    req: HttpRequest,
    path: web::Path<String>,
    body: web::Bytes,
    pool: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    bulk_signals: web::Data<BulkDispatchSignalMap>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let user_id_str = user_id.to_string();
    let id = path.into_inner();

    let decline_req: DeclineRequest = if body.is_empty() {
        DeclineRequest::default()
    } else {
        serde_json::from_slice(&body).unwrap_or_default()
    };

    let channel_id = control::resolve_channel_id(&pool, &id).await?;

    // ========================================================================
    // SEQUENTIAL ROUTING: Check if this is a sequential routing session
    // ========================================================================
    use crate::services::call::RoutingSessionService;
    let routing_session_service = RoutingSessionService::new(
        pool.get_ref().clone(),
        crate::config::Config::from_env(),
    );
    
    if let Ok(Some(session)) = routing_session_service.get_session_by_channel(&channel_id).await {
        info!("Sequential routing: Decline call for session {}", session.id);
        
        // Parse store_id from the declining user's team membership
        let store_id: Option<uuid::Uuid> = sqlx::query_scalar(
            "SELECT store_id FROM store_team_members WHERE user_id = $1 AND status = 'active' LIMIT 1"
        )
        .bind(user_id)
        .fetch_optional(pool.get_ref())
        .await
        .ok()
        .flatten();
        
        if let Some(sid) = store_id {
            use crate::services::call::SequentialRoutingService;
            use crate::services::call_service::CallService;
            use redis::Client as RedisClient;
            
            let redis_client = Arc::new(RedisClient::open(
                std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string())
            ).unwrap());
            let call_service = Arc::new(CallService::new(
                Arc::new(pool.get_ref().clone()),
                redis_client.clone(),
            ));
            let config = Arc::new(crate::config::Config::from_env());
            
            let sequential_service = SequentialRoutingService::new(
                pool.get_ref().clone(),
                redis_client,
                config.clone(),
                call_service,
            );
            
            // Handle vendor reject
            if let Err(e) = sequential_service.handle_vendor_reject(session.id, sid).await {
                error!("Failed to handle sequential routing reject: {}", e);
            }
            
            // Ring next vendor
            if let Err(e) = sequential_service
                .ring_next_vendor(session.id, &channel_id, user_map.get_ref().clone())
                .await
            {
                error!("Failed to ring next vendor: {}", e);
            }
            
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({ "status": "declined", "channel_id": channel_id }),
                "Call declined (sequential routing)",
            )));
        }
    }
    // ========================================================================
    // END SEQUENTIAL ROUTING
    // ========================================================================

    // Bulk dispatch: if this user is the current ringing vendor, signal the loop.
    if let Some(valid_ids) = current_ringing_user_ids(&pool, &channel_id).await {
        if valid_ids.iter().any(|uid| uid.eq_ignore_ascii_case(&user_id_str)) {
            if let Some(tx) = bulk_signals.get(&channel_id) {
                let _ = tx.send(BulkSignal::Declined);
            }
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({ "status": "declined", "channel_id": channel_id }),
                "Call declined",
            )));
        }
        // User is not the current ringing vendor — stale decline, ignore.
        return Ok(HttpResponse::Conflict().json(ApiResponse::message_and_data(
            serde_json::json!({ "channel_id": channel_id, "reason": "expired_attempt" }),
            "Your ring window has already expired",
        )));
    }

    let calls = control::fetch_channel_calls(&pool, &channel_id).await?;
    control::require_participant(&calls, &user_id_str, &[ParticipantRole::Callee])?;

    let my_call = calls
        .iter()
        .find(|c| c.callee_id == user_id_str)
        .expect("require_participant already confirmed this user is a callee");

    if my_call.status != "ringing" {
        if my_call.status == "declined" {
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({"status": "declined", "channel_id": channel_id}),
                "Call already declined",
            )));
        }
        return Ok(HttpResponse::Conflict().json(ApiResponse::message_and_data(
            TerminalStateData {
                status: my_call.status.clone(),
                channel_id: channel_id.clone(),
                ended_at: None,
                accepted_by: None,
            },
            &format!("call already {}", my_call.status),
        )));
    }

    let other_reason_sanitized = decline_req
        .other_reason
        .as_deref()
        .map(control::sanitize_other_reason);

    let all_declined = control::mark_declined(
        &pool,
        &channel_id,
        &user_id_str,
        decline_req.decline_reason.as_deref(),
        other_reason_sanitized.as_deref(),
    )
    .await?;

    let declined_at = Utc::now();

    if all_declined {
        broadcast_to_user(
            &user_map,
            &my_call.caller_id,
            serde_json::to_string(&WsOutgoingMessage::CallDeclined {
                channel_id: channel_id.clone(),
                callee_id: user_id_str.clone(),
                decline_reason: decline_req.decline_reason.clone(),
                declined_at: declined_at.to_rfc3339(),
            })
            .unwrap_or_default(),
        );
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "status": "declined",
            "channel_id": channel_id,
            "declined_at": declined_at,
        }),
        "Call declined",
    )))
}

/// POST /v1/calls/{id}/reviewing — callee-only.
/// Vendor signals they've opened the IncomingCall screen.
/// This is a UI-only notification that doesn't affect the timeout or routing logic.
pub async fn mark_reviewing(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<DbPool>,
    bulk_signals: web::Data<BulkDispatchSignalMap>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let user_id_str = user_id.to_string();
    let id = path.into_inner();

    let channel_id = control::resolve_channel_id(&pool, &id).await?;

    // Bulk dispatch: if this user is the current ringing vendor, signal the loop
    if let Some(valid_ids) = current_ringing_user_ids(&pool, &channel_id).await {
        if valid_ids.iter().any(|uid| uid.eq_ignore_ascii_case(&user_id_str)) {
            // Send "Reviewing" signal to dispatch loop
            if let Some(tx) = bulk_signals.get(&channel_id) {
                let _ = tx.send(BulkSignal::Reviewing);
            }
            
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({ "status": "reviewing" }),
                "Reviewing status recorded",
            )));
        }
    }

    // Not the current vendor or not a bulk call, acknowledge silently
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({ "status": "ok" }),
        "Acknowledged",
    )))
}

/// GET /v1/calls/{id}/status — participant-only, read-only, no-store.
pub async fn get_call_status(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<DbPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let user_id_str = user_id.to_string();
    let id = path.into_inner();

    let channel_id = control::resolve_channel_id(&pool, &id).await?;
    let calls = control::fetch_channel_calls(&pool, &channel_id).await?;
    let role = control::require_participant(&calls, &user_id_str, &[
        ParticipantRole::Caller,
        ParticipantRole::Callee,
    ])?;

    let my_row = if role == ParticipantRole::Callee {
        calls.iter().find(|c| c.callee_id == user_id_str)
    } else {
        Some(&calls[0])
    }
    .unwrap_or(&calls[0]);

    let meta = control::fetch_control_meta(
        &pool,
        &channel_id,
        if role == ParticipantRole::Callee {
            Some(user_id_str.as_str())
        } else {
            None
        },
    )
    .await?;

    let mut data = serde_json::json!({
        "status": my_row.status,
        "channel_id": channel_id,
        "call_uuid": my_row.id,
        "accepted_at": meta.accepted_at,
        "ended_at": meta.ended_at,
        "duration_seconds": meta.duration_seconds,
    });

    if my_row.status == "accepted" && role == ParticipantRole::Callee {
        let server_url = control::livekit_server_url();
        let token = mint_livekit_token(&user_id_str, &channel_id)?;
        data["livekit_token"] = serde_json::Value::String(token);
        data["server_url"] = serde_json::Value::String(server_url);
    }

    Ok(HttpResponse::Ok()
        .insert_header(("Cache-Control", "no-store"))
        .json(ApiResponse::success(data, "Call status retrieved")))
}
