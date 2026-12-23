//! Offline-contact-calling dial path: `id_type: "phone_number"`.
//!
//! Lets an app user call a phone-book contact who isn't on KudiCall — the
//! call goes out over PSTN via `DirectCallService`, the same way the
//! WhatsApp-analogy the owner described. Not folded into `handle_bulk_dispatch`
//! (start_call_handler.rs): the target is fixed, there is no candidate
//! ranking. See `artifacts/specs/2026-08-24-offline-contact-calling-design.md`
//! §4.
//!
//! Depends on the LiveKit webhook receiver (`handlers/livekit_webhook_handler.rs`)
//! for answer/hangup detection — that receiver reads the room reverse index
//! this handler writes below.
//!
//! §6 daily rate limiting (per-caller, per-target) is enforced below. Not
//! yet included: the 120s duration cap and the SMS invite on call end (see
//! `handlers/livekit_webhook_handler.rs`, which owns call-end since only the
//! webhook knows when a call actually ends).

use crate::db::DbPool;
use crate::handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage};
use crate::handlers::ws_message_handlers::start_call_handler::send_terminal_error;
use crate::models::direct_call::CreateDirectCallRequest;
use crate::services::auth_service::AuthService;
use crate::services::direct_call_service::DirectCallService;
use crate::services::pstn_fallback_service::PstnFallbackService;
use log::error;
use std::sync::Arc;
use uuid::Uuid;

/// True if `phone_number` belongs to a currently-active registered user.
///
/// PSTN fallback is only for people who are *not* on the platform — the
/// WhatsApp-analogy boundary the owner described (spec §4.1, rule 2). This
/// must never silently PSTN-dial a real app user.
async fn phone_belongs_to_active_user(pool: &DbPool, phone_number: &str) -> bool {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM users WHERE phone_number = $1 AND status = 'active'",
    )
    .bind(phone_number)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .is_some()
}

/// Handle `StartCall` with `id_type: "phone_number"`.
pub(crate) async fn handle_offline_contact_call(
    caller_id: String,
    callee_id: Option<String>,
    db_pool: DbPool,
    user_map: UserConnMap,
    pstn_fallback_service: Arc<PstnFallbackService>,
    direct_call_service: Arc<DirectCallService>,
) {
    let Some(raw_phone) = callee_id else {
        send_terminal_error(
            &user_map,
            &caller_id,
            None,
            "callee_id (the phone number) is required for id_type \"phone_number\".",
        );
        return;
    };

    // §4.1 rule 1: Nigerian MSISDN shape, same validator the registration
    // path already applies — don't write a second regex.
    if let Err(e) = AuthService::validate_phone_number(&raw_phone) {
        send_terminal_error(&user_map, &caller_id, None, &e.to_string());
        return;
    }

    // §4.1 rule 2: never PSTN-dial a real app user.
    if phone_belongs_to_active_user(&db_pool, &raw_phone).await {
        send_terminal_error(
            &user_map,
            &caller_id,
            Some("contact_is_on_app"),
            "This contact is already on KudiCall — call them directly instead.",
        );
        return;
    }

    // §4.1 rule 3 / §6: daily rate limits (10/day per caller, 3/day per
    // target — owner-confirmed final 2026-08-24). Both counters are
    // incremented regardless of which one trips, since each independently
    // bounds a real cost (SIM minutes / harassment of one number).
    match pstn_fallback_service.check_and_inc_offline_call_caller_limit(&caller_id) {
        Ok(true) => {}
        Ok(false) => {
            send_terminal_error(
                &user_map,
                &caller_id,
                Some("offline_call_rate_limited"),
                "You've reached today's limit for offline calls.",
            );
            return;
        }
        Err(e) => {
            error!("offline call: caller rate limit check failed: {}", e);
            send_terminal_error(
                &user_map,
                &caller_id,
                None,
                "Failed to start call. Please try again.",
            );
            return;
        }
    }
    match pstn_fallback_service.check_and_inc_offline_call_target_limit(&raw_phone) {
        Ok(true) => {}
        Ok(false) => {
            send_terminal_error(
                &user_map,
                &caller_id,
                Some("offline_call_rate_limited"),
                "This number has received too many calls today. Please try again tomorrow.",
            );
            return;
        }
        Err(e) => {
            error!("offline call: target rate limit check failed: {}", e);
            send_terminal_error(
                &user_map,
                &caller_id,
                None,
                "Failed to start call. Please try again.",
            );
            return;
        }
    }

    // §4.2: pick a SIM the same way PstnFallbackService::pick_sim does. Must
    // share its Redis counters (see pick_sim's doc comment) or the two dial
    // paths race two independent allocators against one set of 8 SIMs.
    let sim_key = match pstn_fallback_service.pick_sim() {
        Ok(s) => s,
        Err(e) => {
            error!("offline call: failed to pick SIM: {}", e);
            send_terminal_error(
                &user_map,
                &caller_id,
                None,
                "Failed to start call. Please try again.",
            );
            return;
        }
    };
    match pstn_fallback_service.check_and_inc_sim_usage(&sim_key) {
        Ok(true) => {}
        Ok(false) => {
            send_terminal_error(
                &user_map,
                &caller_id,
                Some("offline_call_rate_limited"),
                "All lines are busy right now. Please try again shortly.",
            );
            return;
        }
        Err(e) => {
            error!("offline call: SIM usage check failed: {}", e);
            send_terminal_error(
                &user_map,
                &caller_id,
                None,
                "Failed to start call. Please try again.",
            );
            return;
        }
    }

    let dial = match direct_call_service
        .create_outbound_call(CreateDirectCallRequest {
            client_id: caller_id.clone(),
            client_name: None,
            target_number: Some(raw_phone.clone()),
            preferred_sim: Some(sim_key),
        })
        .await
    {
        Ok(r) => r,
        Err(e) => {
            // §7: create_outbound_call swallows a missing-trunk failure into a
            // warning with no caller signal today. Surface it here instead of
            // leaving the caller on a silent "Calling..." forever.
            error!("offline call: create_outbound_call failed: {}", e);
            send_terminal_error(
                &user_map,
                &caller_id,
                Some("no_trunk_available"),
                "Could not start the call. Please try again.",
            );
            return;
        }
    };

    let channel_id = Uuid::new_v4().to_string();

    let token = match direct_call_service.generate_client_token(&dial.room_name, &caller_id, None) {
        Ok(t) => t,
        Err(e) => {
            error!("offline call: failed to mint caller token: {}", e);
            send_terminal_error(
                &user_map,
                &caller_id,
                None,
                "Failed to start call. Please try again.",
            );
            return;
        }
    };

    if let Err(e) = sqlx::query(
        r#"INSERT INTO calls (caller_id, callee_id, call_type, channel_id, token, status, id_type)
           VALUES ($1, $2, 'audio', $3, $4, 'ringing', 'phone_number')"#,
    )
    .bind(&caller_id)
    .bind(&raw_phone)
    .bind(&channel_id)
    .bind(&token)
    .execute(&db_pool)
    .await
    {
        error!("offline call: failed to insert calls row: {}", e);
        send_terminal_error(&user_map, &caller_id, None, "Failed to create call record.");
        return;
    }

    // So the LiveKit webhook (only knows the room name) can find this caller
    // when the phone answers or hangs up.
    if let Err(e) =
        pstn_fallback_service.write_room_reverse_index(&dial.room_name, &channel_id, &caller_id)
    {
        // Non-fatal: the call still rings. Only the webhook-driven
        // answer/hangup notification to the caller would be degraded.
        error!(
            "offline call: failed to write room reverse index (room={}): {}",
            dial.room_name, e
        );
    }

    // So `/v1/calls/{id}/end` can find this room by channel_id when the
    // caller hangs up first and tear it down (spec §7).
    if let Err(e) = pstn_fallback_service.write_channel_room_mapping(
        &channel_id,
        &raw_phone,
        &dial.room_name,
    ) {
        error!(
            "offline call: failed to write channel room mapping (room={}): {}",
            dial.room_name, e
        );
    }

    if let Some(sessions) = user_map.get(&caller_id) {
        let started = WsOutgoingMessage::CallStarted {
            channel_id,
            status: "ringing".to_string(),
            callee_profiles: vec![],
            call_request: None,
            token: Some(token),
            id_type: Some("phone_number".to_string()),
        };
        if let Ok(json) = serde_json::to_string(&started) {
            for session in sessions.iter() {
                session.do_send(SendText(json.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_pool() -> DbPool {
        let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        sqlx::PgPool::connect(&db_url)
            .await
            .expect("connect to test database")
    }

    #[tokio::test]
    async fn returns_false_for_a_number_nobody_is_registered_with() {
        let pool = test_pool().await;
        let phone = format!("+234TEST{}", Uuid::new_v4().simple());

        assert!(!phone_belongs_to_active_user(&pool, &phone).await);
    }

    #[tokio::test]
    async fn returns_true_for_an_active_users_phone_number() {
        let pool = test_pool().await;
        let phone = format!("+234TEST{}", Uuid::new_v4().simple());
        let user_id = Uuid::new_v4();

        sqlx::query("INSERT INTO users (id, phone_number, status) VALUES ($1, $2, 'active')")
            .bind(user_id)
            .bind(&phone)
            .execute(&pool)
            .await
            .expect("insert test user");

        assert!(phone_belongs_to_active_user(&pool, &phone).await);

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .expect("clean up test user");
    }

    #[tokio::test]
    async fn returns_false_for_a_suspended_users_phone_number() {
        let pool = test_pool().await;
        let phone = format!("+234TEST{}", Uuid::new_v4().simple());
        let user_id = Uuid::new_v4();

        sqlx::query("INSERT INTO users (id, phone_number, status) VALUES ($1, $2, 'suspended')")
            .bind(user_id)
            .bind(&phone)
            .execute(&pool)
            .await
            .expect("insert test user");

        assert!(!phone_belongs_to_active_user(&pool, &phone).await);

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .expect("clean up test user");
    }
}
