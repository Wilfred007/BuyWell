//! LiveKit webhook receiver.
//!
//! Shared infrastructure: this receiver serves both the offline-contact-calling
//! feature (id_type: "phone_number") and the existing vendor-unreachable PSTN
//! fallback path (`CallAvailabilityMode::OfflineOnly`). Both dial through
//! `DirectCallService`/`PstnFallbackService`, and both need to know when the
//! dialed phone actually answers or hangs up — something only this webhook
//! can tell us.
//!
//! Registered outside `Authentication::user` (see `routes/call_route.rs`),
//! same pattern as `/webhook/paystack` and `/webhook/monnify`: verified by
//! signature, not JWT.

use crate::config::{Config, TermiiConfig};
use crate::db::DbPool;
use crate::errors::AppError;
use crate::handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage};
use crate::models::auth::otp::{TermiiSmsRequest, TermiiSmsResponse};
use crate::services::call::{BulkDispatchSignalMap, BulkSignal};
use crate::services::direct_call_service::DirectCallService;
use crate::services::pstn_fallback_service::PstnFallbackService;
use actix_web::{web, HttpRequest, HttpResponse, Responder};
use livekit_api::access_token::TokenVerifier;
use livekit_api::webhooks::WebhookReceiver;
use livekit_protocol as proto;
use log::{error, info, warn};
use std::sync::Arc;
use uuid::Uuid;

/// Identity LiveKit assigns the dialed-out phone leg (`DirectCallService::create_sip_participant`).
const SIP_GATEWAY_IDENTITY: &str = "sip_gateway";

/// Placeholder app-download link for the SMS invite (spec §5.4) — owner
/// confirmed 2026-08-24 this is fine to ship with until real App
/// Store/Play Store/smart-link URLs exist.
const APP_DOWNLOAD_LINK: &str = "https://kudicall.com/download";

/// Send the "someone tried to reach you on KudiCall" SMS invite (spec §5.4).
/// Reuses `TermiiSmsRequest` and the `/api/sms/send` call verbatim — the
/// same pattern `team_invitation_service.rs` already uses for team-member
/// SMS invites. No new provider integration.
async fn send_offline_call_invite_sms(
    termii: &TermiiConfig,
    http_client: &reqwest::Client,
    phone_number: &str,
    caller_name: &str,
) -> Result<(), AppError> {
    let message = format!(
        "{} tried to reach you on KudiCall. Download the app to talk for free: {}",
        caller_name, APP_DOWNLOAD_LINK
    );
    let formatted_number = phone_number
        .strip_prefix('+')
        .unwrap_or(phone_number)
        .to_string();

    let request = TermiiSmsRequest {
        api_key: termii.api_key.clone(),
        to: formatted_number,
        from: termii.from.clone(),
        sms: message,
        channel: "dnd".to_string(),
    };

    let url = format!("{}/api/sms/send", termii.base_url);
    let response = http_client
        .post(&url)
        .json(&request)
        .send()
        .await
        .map_err(|e| AppError::ExternalServiceError(format!("Failed to send invite SMS: {}", e)))?;

    if !response.status().is_success() {
        let error_text = response.text().await.unwrap_or_default();
        return Err(AppError::ExternalServiceError(format!(
            "Termii API error: {}",
            error_text
        )));
    }

    // Termii returns 200 with an error code in the body on some failures —
    // parse it so a bad send doesn't look like a silent success in logs.
    let sms_response: TermiiSmsResponse = response.json().await.map_err(|e| {
        AppError::SerializationError(format!("Failed to parse Termii response: {}", e))
    })?;
    info!(
        "Offline-call invite SMS sent: message={}, code={:?}",
        sms_response.message, sms_response.code
    );
    Ok(())
}

/// Verify a LiveKit webhook request and parse its event.
///
/// LiveKit signs webhooks with a short-lived HS256 JWT (same API key/secret
/// used for room tokens) carrying a base64 SHA-256 hash of the raw request
/// body, sent in the `Authorization` header. Verification is delegated
/// entirely to `livekit_api::webhooks::WebhookReceiver` — it exists in the
/// pinned `livekit-api 0.2.0`, so CLAUDE.md's constant-time-comparison rule
/// is satisfied by the crate's own `jsonwebtoken`-based HMAC verification;
/// nothing here does a manual byte comparison.
///
/// [Unverified]: whether LiveKit prefixes the header with `Bearer `. Stripped
/// defensively if present, used raw otherwise — untested against a live
/// LiveKit Cloud webhook because prod credentials are still placeholder.
fn verify_webhook(
    body: &str,
    auth_header: Option<&str>,
    api_key: &str,
    api_secret: &str,
) -> Result<proto::WebhookEvent, AppError> {
    let auth_token = auth_header
        .ok_or_else(|| AppError::AuthenticationError("Missing Authorization header".to_string()))?
        .trim()
        .trim_start_matches("Bearer ")
        .trim();

    let verifier = TokenVerifier::with_api_key(api_key, api_secret);
    let receiver = WebhookReceiver::new(verifier);
    receiver.receive(body, auth_token).map_err(|e| {
        AppError::AuthenticationError(format!("Invalid LiveKit webhook signature: {}", e))
    })
}

/// Send a WS message to every session a user has open, if any.
fn notify_caller(user_map: &UserConnMap, caller_id: &str, msg: WsOutgoingMessage) {
    let Ok(json) = serde_json::to_string(&msg) else {
        return;
    };
    if let Some(sessions) = user_map.get(caller_id) {
        for addr in sessions.iter() {
            addr.do_send(SendText(json.clone()));
        }
    }
}

/// Mark the underlying `calls` row accepted once the phone answers — shared
/// infra for both features this webhook serves (vendor-fallback and
/// offline-contact-calling both dial through a `channel_id` that already has
/// a `calls` row). Mirrors the same query the WebRTC accept path already
/// uses (`services/call/bulk_dispatch.rs`).
async fn mark_call_accepted(db_pool: &DbPool, channel_id: &str) {
    if let Err(e) = sqlx::query(
        "UPDATE calls SET status = 'accepted', accepted_at = NOW() WHERE channel_id = $1 AND status = 'ringing'",
    )
    .bind(channel_id)
    .execute(db_pool)
    .await
    {
        warn!(
            "LiveKit webhook: failed to mark call accepted (channel={}): {}",
            channel_id, e
        );
    }
}

/// Cancel a pending duration-cap timer for `channel_id`, if one is running.
/// Reuses the same signal-channel machinery the bulk-dispatch loop uses
/// (spec §5.3) rather than a second scheduling primitive — any received
/// value (or the channel closing) is treated as "stop waiting" by the timer
/// task below, so the exact `BulkSignal` variant doesn't matter here.
fn cancel_duration_cap_timer(bulk_dispatch_signals: &BulkDispatchSignalMap, channel_id: &str) {
    if let Some(tx) = bulk_dispatch_signals.get(channel_id) {
        let _ = tx.send(BulkSignal::CallerHungUp);
    }
}

/// Spawn the 120s (config-driven) hard cap on an offline call, starting from
/// webhook-confirmed answer (spec §5.3). Registers a signal-channel entry
/// under `channel_id` so an early hangup — from either side — can cancel it
/// instead of racing it: the webhook's own `finalize_call_end` calls
/// `cancel_duration_cap_timer` when it wins that race first.
// Many params: this private fn threads independent collaborators pulled
// from separate actix app_data extractors (services, config slice, signal
// map) — no natural subset groups into a smaller struct without inventing
// one just to satisfy the lint.
#[allow(clippy::too_many_arguments)]
fn spawn_duration_cap_timer(
    room_name: String,
    channel_id: String,
    max_secs: u64,
    bulk_dispatch_signals: BulkDispatchSignalMap,
    pstn_fallback: Arc<PstnFallbackService>,
    direct_call: Arc<DirectCallService>,
    user_map: UserConnMap,
    db_pool: DbPool,
    termii: TermiiConfig,
) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<BulkSignal>();
    bulk_dispatch_signals.insert(channel_id.clone(), tx);

    actix_rt::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(tokio::time::Duration::from_secs(max_secs)) => {
                info!("LiveKit webhook: duration cap reached for room {}", room_name);
                finalize_call_end(
                    &room_name,
                    "time_limit_reached",
                    &pstn_fallback,
                    &direct_call,
                    &user_map,
                    &db_pool,
                    &termii,
                    &bulk_dispatch_signals,
                )
                .await;
            }
            _ = rx.recv() => {
                // Call already finalized elsewhere (webhook hangup or an
                // explicit end) — nothing to do.
            }
        }
        bulk_dispatch_signals.remove(&channel_id);
    });
}

/// The SIP leg joined the room: the dialed phone answered. Look the room up
/// in the reverse index, mark the call accepted, tell the caller, and start
/// the duration-cap timer.
// Many params: same reason as spawn_duration_cap_timer above.
#[allow(clippy::too_many_arguments)]
async fn handle_participant_joined(
    event: &proto::WebhookEvent,
    pstn_fallback: &Arc<PstnFallbackService>,
    direct_call: &Arc<DirectCallService>,
    user_map: &UserConnMap,
    db_pool: &DbPool,
    bulk_dispatch_signals: &BulkDispatchSignalMap,
    offline_call_max_secs: u64,
    termii: &TermiiConfig,
) {
    let Some(participant) = event.participant.as_ref() else {
        return;
    };
    if participant.identity != SIP_GATEWAY_IDENTITY {
        return;
    }
    let Some(room) = event.room.as_ref() else {
        return;
    };

    match pstn_fallback.get_room_reverse_index(&room.name) {
        Ok(Some(idx)) => {
            mark_call_accepted(db_pool, &idx.channel_id).await;
            notify_caller(
                user_map,
                &idx.caller_id,
                WsOutgoingMessage::CallStarted {
                    channel_id: idx.channel_id.clone(),
                    status: "accepted".to_string(),
                    callee_profiles: vec![],
                    call_request: None,
                    token: None,
                    id_type: None,
                },
            );
            info!(
                "LiveKit webhook: SIP leg answered, notified caller {} (room={})",
                idx.caller_id, room.name
            );
            spawn_duration_cap_timer(
                room.name.clone(),
                idx.channel_id,
                offline_call_max_secs,
                bulk_dispatch_signals.clone(),
                pstn_fallback.clone(),
                direct_call.clone(),
                user_map.clone(),
                db_pool.clone(),
                termii.clone(),
            );
        }
        Ok(None) => {
            warn!(
                "LiveKit webhook: participant_joined for untracked room {}",
                room.name
            );
        }
        Err(e) => {
            warn!(
                "LiveKit webhook: reverse index lookup failed for room {}: {}",
                room.name, e
            );
        }
    }
}

/// Finalize a call's end exactly once, however it happened (webhook hangup,
/// duration cap, or an explicit app-side `/v1/calls/{id}/end` — see
/// `handlers/call_handler.rs::end_call`): claim the idempotency flag, cancel
/// any still-pending duration-cap timer, notify the caller, tear down the
/// room, and fire the SMS invite (spec §5.4) if this was an
/// offline-contact-calling call.
///
/// `pub(crate)`: called from outside this module by `end_call`, the only
/// other place a call can terminate from.
// Many params: same reason as spawn_duration_cap_timer above.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn finalize_call_end(
    room_name: &str,
    reason: &str,
    pstn_fallback: &PstnFallbackService,
    direct_call: &DirectCallService,
    user_map: &UserConnMap,
    db_pool: &DbPool,
    termii: &TermiiConfig,
    bulk_dispatch_signals: &BulkDispatchSignalMap,
) {
    match pstn_fallback.try_mark_call_ended(room_name) {
        Ok(true) => {}
        Ok(false) => {
            info!(
                "LiveKit webhook: call end for room {} already handled, skipping",
                room_name
            );
            return;
        }
        Err(e) => {
            warn!(
                "LiveKit webhook: idempotency check failed for room {}: {} — proceeding anyway",
                room_name, e
            );
        }
    }

    let reverse_index = pstn_fallback
        .get_room_reverse_index(room_name)
        .ok()
        .flatten();

    if let Some(ref idx) = reverse_index {
        cancel_duration_cap_timer(bulk_dispatch_signals, &idx.channel_id);
        notify_caller(
            user_map,
            &idx.caller_id,
            WsOutgoingMessage::CallEnded {
                channel_id: idx.channel_id.clone(),
                ended_by: "system".to_string(),
                reason: Some(reason.to_string()),
            },
        );
    }

    if let Err(e) = direct_call.end_room(room_name).await {
        warn!(
            "LiveKit webhook: failed to end room {} on finalize: {}",
            room_name, e
        );
    }

    // §5.4: fires exactly once per call attempt (guarded by the idempotency
    // flag above), on every terminal outcome — answered-and-capped,
    // no-answer, or hung up early. Only for offline-contact-calling calls
    // (id_type "phone_number"); the vendor-fallback path's target is
    // already a registered user, not someone to invite.
    let Some(idx) = reverse_index else {
        warn!(
            "LiveKit webhook: no reverse index for room {} — skipping SMS invite (can't determine target number)",
            room_name
        );
        return;
    };

    let target = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT callee_id, id_type FROM calls WHERE channel_id = $1",
    )
    .bind(&idx.channel_id)
    .fetch_optional(db_pool)
    .await
    .ok()
    .flatten();

    let Some((phone_number, Some(id_type))) = target else {
        return;
    };
    if id_type != "phone_number" {
        return;
    }

    let caller_name = if let Ok(caller_uuid) = Uuid::parse_str(&idx.caller_id) {
        sqlx::query_scalar::<_, Option<String>>("SELECT first_name FROM users WHERE id = $1")
            .bind(caller_uuid)
            .fetch_optional(db_pool)
            .await
            .ok()
            .flatten()
            .flatten()
            .unwrap_or_else(|| "Someone".to_string())
    } else {
        "Someone".to_string()
    };

    if let Err(e) =
        send_offline_call_invite_sms(termii, &reqwest::Client::new(), &phone_number, &caller_name)
            .await
    {
        error!(
            "LiveKit webhook: failed to send offline-call invite SMS to {}: {}",
            phone_number, e
        );
    }
}

/// Route a verified LiveKit webhook event to its handler. Unrecognized event
/// types (track_*, egress_*, ingress_*, room_started, ...) are logged and
/// ignored — this receiver only cares about answer/hangup detection.
// Many params: same reason as spawn_duration_cap_timer above — it just
// passes these through to handle_participant_joined/finalize_call_end.
#[allow(clippy::too_many_arguments)]
async fn handle_webhook_event(
    event: proto::WebhookEvent,
    pstn_fallback: &Arc<PstnFallbackService>,
    direct_call: &Arc<DirectCallService>,
    user_map: &UserConnMap,
    db_pool: &DbPool,
    bulk_dispatch_signals: &BulkDispatchSignalMap,
    offline_call_max_secs: u64,
    termii: &TermiiConfig,
) {
    match event.event.as_str() {
        "participant_joined" => {
            handle_participant_joined(
                &event,
                pstn_fallback,
                direct_call,
                user_map,
                db_pool,
                bulk_dispatch_signals,
                offline_call_max_secs,
                termii,
            )
            .await
        }
        "participant_left" => {
            let is_sip_leg = event
                .participant
                .as_ref()
                .map(|p| p.identity == SIP_GATEWAY_IDENTITY)
                .unwrap_or(false);
            if let (true, Some(room)) = (is_sip_leg, event.room.as_ref()) {
                finalize_call_end(
                    &room.name,
                    "remote_hangup",
                    pstn_fallback,
                    direct_call,
                    user_map,
                    db_pool,
                    termii,
                    bulk_dispatch_signals,
                )
                .await;
            }
        }
        "room_finished" => {
            if let Some(room) = event.room.as_ref() {
                finalize_call_end(
                    &room.name,
                    "room_finished",
                    pstn_fallback,
                    direct_call,
                    user_map,
                    db_pool,
                    termii,
                    bulk_dispatch_signals,
                )
                .await;
            }
        }
        other => {
            info!("LiveKit webhook: ignoring unhandled event type '{}'", other);
        }
    }
}

/// LiveKit webhook receiver. See module docs for scope.
// Many params: one per actix extractor (app_data services + request parts).
// Standard shape for a handler with several collaborators in this codebase.
#[allow(clippy::too_many_arguments)]
pub async fn livekit_webhook_handler(
    req: HttpRequest,
    body: web::Bytes,
    config: web::Data<Config>,
    pstn_fallback: web::Data<Arc<PstnFallbackService>>,
    direct_call: web::Data<Arc<DirectCallService>>,
    user_map: web::Data<UserConnMap>,
    db_pool: web::Data<DbPool>,
    bulk_dispatch_signals: web::Data<BulkDispatchSignalMap>,
) -> impl Responder {
    let body_str = match std::str::from_utf8(&body) {
        Ok(s) => s,
        Err(_) => return HttpResponse::BadRequest().finish(),
    };
    let auth_header = req
        .headers()
        .get("Authorization")
        .and_then(|h| h.to_str().ok());

    let event = match verify_webhook(
        body_str,
        auth_header,
        &config.direct_call.livekit_api_key,
        &config.direct_call.livekit_api_secret,
    ) {
        Ok(e) => e,
        Err(e) => {
            warn!("LiveKit webhook rejected: {}", e);
            return HttpResponse::Unauthorized().finish();
        }
    };

    handle_webhook_event(
        event,
        &pstn_fallback,
        &direct_call,
        &user_map,
        &db_pool,
        &bulk_dispatch_signals,
        config.direct_call.offline_call_max_secs,
        &config.termii,
    )
    .await;
    HttpResponse::Ok().finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use livekit_api::access_token::AccessToken;
    use sha2::{Digest, Sha256};

    const API_KEY: &str = "test_api_key";
    const API_SECRET: &str = "test_api_secret_at_least_32_bytes_long";
    const BODY: &str = r#"{"event":"room_finished","id":"evt_1","createdAt":0,"numDropped":0}"#;

    fn sign_with(body: &str, api_key: &str, api_secret: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(body.as_bytes());
        let hash = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
        AccessToken::with_api_key(api_key, api_secret)
            .with_sha256(&hash)
            .to_jwt()
            .expect("mint test webhook token")
    }

    fn sign(body: &str) -> String {
        sign_with(body, API_KEY, API_SECRET)
    }

    #[test]
    fn accepts_a_correctly_signed_webhook() {
        let token = sign(BODY);

        let result = verify_webhook(BODY, Some(&token), API_KEY, API_SECRET);

        assert!(
            result.is_ok(),
            "expected valid signature to be accepted: {:?}",
            result.err()
        );
        assert_eq!(result.unwrap().event, "room_finished");
    }

    #[test]
    fn strips_optional_bearer_prefix() {
        let token = format!("Bearer {}", sign(BODY));

        let result = verify_webhook(BODY, Some(&token), API_KEY, API_SECRET);

        assert!(result.is_ok());
    }

    #[test]
    fn rejects_a_tampered_body() {
        let token = sign(BODY);
        let tampered_body =
            r#"{"event":"participant_joined","id":"evt_1","createdAt":0,"numDropped":0}"#;

        let result = verify_webhook(tampered_body, Some(&token), API_KEY, API_SECRET);

        assert!(result.is_err());
    }

    #[test]
    fn rejects_a_token_signed_with_the_wrong_secret() {
        let token = sign_with(BODY, API_KEY, "a_completely_different_secret");

        let result = verify_webhook(BODY, Some(&token), API_KEY, API_SECRET);

        assert!(result.is_err());
    }

    #[test]
    fn rejects_missing_authorization_header() {
        let result = verify_webhook(BODY, None, API_KEY, API_SECRET);

        assert!(result.is_err());
    }

    #[test]
    fn rejects_garbage_authorization_header() {
        let result = verify_webhook(BODY, Some("not-a-jwt"), API_KEY, API_SECRET);

        assert!(result.is_err());
    }

    fn test_termii_config(base_url: String) -> TermiiConfig {
        TermiiConfig {
            api_key: "test_termii_key".to_string(),
            base_url,
            message_type: "NDPIN".to_string(),
            from: "KudiCall".to_string(),
            channel: "dnd".to_string(),
            pin_attempts: 3,
            pin_length: 6,
            pin_placeholder: "< 1234 >".to_string(),
            pin_type: "NUMERIC".to_string(),
            email_configuration_id: "test_email_config".to_string(),
        }
    }

    #[tokio::test]
    async fn send_offline_call_invite_sms_posts_to_termii_sms_send() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/sms/send"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message_id": "1",
                "message": "Successfully Sent",
                "balance": 100.0,
                "user": "KudiCall",
                "code": "ok",
            })))
            .expect(1)
            .mount(&mock_server)
            .await;

        let termii = test_termii_config(mock_server.uri());
        let result =
            send_offline_call_invite_sms(&termii, &reqwest::Client::new(), "+2348012345678", "Ada")
                .await;

        assert!(
            result.is_ok(),
            "expected SMS send to succeed: {:?}",
            result.err()
        );
    }

    #[tokio::test]
    async fn send_offline_call_invite_sms_surfaces_a_termii_error_response() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/sms/send"))
            .respond_with(ResponseTemplate::new(500).set_body_string("internal error"))
            .mount(&mock_server)
            .await;

        let termii = test_termii_config(mock_server.uri());
        let result =
            send_offline_call_invite_sms(&termii, &reqwest::Client::new(), "+2348012345678", "Ada")
                .await;

        assert!(result.is_err());
    }
}
