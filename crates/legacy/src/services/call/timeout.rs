use crate::db::DbPool;
use crate::models::call::CallTerminationContext;
use crate::services::call_service::CallService;
use crate::services::pstn_fallback_service::{PstnFallbackJob, PstnFallbackService};
use log::{error, info, warn};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::time::{sleep, Duration};

/// Timeout duration in seconds (30 seconds)
pub const CALL_TIMEOUT_SECONDS: u64 = 30;

/// Phase 1 timeout: PSTN fallback check if still ringing (15-20 seconds)
pub const CALL_TIMEOUT_PHASE1_SECS: u64 = 18;

/// Service for handling call timeouts
pub struct CallTimeoutService {
    db_pool: DbPool,
    call_service: Arc<CallService>,
    pstn_fallback_service: Option<Arc<PstnFallbackService>>,
}

impl CallTimeoutService {
    pub fn new(db_pool: DbPool, call_service: Arc<CallService>) -> Self {
        Self {
            db_pool,
            call_service,
            pstn_fallback_service: None,
        }
    }

    pub fn with_pstn_fallback(mut self, pstn_service: Arc<PstnFallbackService>) -> Self {
        self.pstn_fallback_service = Some(pstn_service);
        self
    }

    /// Schedule a timeout for a call
    /// Returns immediately, spawns async task to check timeout after delay
    /// Phase 4: Adds phase 1 (18s) PSTN fallback check before final timeout (30s)
    pub fn schedule_timeout(
        &self,
        channel_id: String,
        caller_id: String,
        all_callees: Vec<String>,
        timeout_seconds: u64,
    ) {
        let db_pool = self.db_pool.clone();
        let call_service = self.call_service.clone();
        let pstn_service = self.pstn_fallback_service.clone();

        // Phase 1: Check at 18 seconds - if still ringing and no PSTN attempt, enqueue PSTN fallback
        if let Some(ref pstn) = pstn_service {
            let pstn_clone = pstn.clone();
            let channel_id_p1 = channel_id.clone();
            let caller_id_p1 = caller_id.clone();
            let all_callees_p1 = all_callees.clone();
            let db_pool_p1 = db_pool.clone();
            actix_rt::spawn(async move {
                sleep(Duration::from_secs(CALL_TIMEOUT_PHASE1_SECS)).await;
                // Check if call is still ringing
                let still_ringing: bool = sqlx::query_scalar::<_, bool>(
                    r#"
                    SELECT EXISTS(
                        SELECT 1 FROM calls
                        WHERE channel_id = $1 AND status = 'ringing'
                    )
                    "#,
                )
                .bind(&channel_id_p1)
                .fetch_optional(&db_pool_p1)
                .await
                .unwrap_or(Some(false))
                .unwrap_or(false);

                if still_ringing {
                    info!(
                        "Call timeout phase 1: channel {} still ringing after {}s - checking PSTN fallback",
                        channel_id_p1, CALL_TIMEOUT_PHASE1_SECS
                    );
                    // Check if PSTN fallback already attempted by checking if room exists for any callee
                    let mut attempted = false;
                    for callee_id in &all_callees {
                        if let Ok(Some(_)) = pstn_clone.get_fallback_room(&channel_id_p1, callee_id)
                        {
                            attempted = true;
                            break;
                        }
                    }
                    if !attempted {
                        info!(
                            "No PSTN fallback attempted yet for channel {} - enqueueing for all callees",
                            channel_id_p1
                        );
                        for callee_id in &all_callees_p1 {
                            let job = PstnFallbackJob {
                                channel_id: channel_id_p1.clone(),
                                callee_id: callee_id.clone(),
                                caller_id: caller_id_p1.clone(),
                                call_uuid: None,
                                store_id: None,
                                preferred_sim: None,
                            };
                            if let Err(e) = pstn_clone.enqueue(job) {
                                warn!("Failed to enqueue PSTN fallback in phase 1: {}", e);
                            }
                        }
                    } else {
                        info!(
                            "PSTN fallback already attempted for channel {}",
                            channel_id_p1
                        );
                    }
                }
            });
        }

        // Phase 2: Final timeout at 30 seconds (or configured timeout_seconds)
        let db_pool_p2 = db_pool.clone();
        let call_service_p2 = call_service.clone();
        actix_rt::spawn(async move {
            // Wait for the configured timeout duration
            sleep(Duration::from_secs(timeout_seconds)).await;

            info!(
                "Call timeout check for channel {} after {} seconds",
                channel_id, timeout_seconds
            );

            // Check if call is still in "ringing" state
            let current_calls_result: Result<Vec<_>, _> = sqlx::query_as!(
                crate::models::call::call::Call,
                r#"
                SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id,
                       intent_type as "intent_type: _", request_description, urgency_level as "urgency_level: _",
                       is_one_time, location_type as "location_type: _", frequency_type as "frequency_type: _",
                       questionnaire_confirmed, created_at
                FROM calls
                WHERE channel_id = $1
                "#,
                channel_id
            )
            .fetch_all(&db_pool)
            .await;

            let current_calls = match current_calls_result {
                Ok(c) => c,
                Err(e) => {
                    error!(
                        "Failed to check call status for timeout on channel {}: {}",
                        channel_id, e
                    );
                    return;
                }
            };

            if current_calls.is_empty() {
                info!(
                    "Call for channel {} no longer exists - skipping timeout",
                    channel_id
                );
                return;
            }

            // Check if any call is still ringing (if all are accepted/ended, skip)
            let still_ringing = current_calls.iter().any(|c| c.status == "ringing");

            if !still_ringing {
                info!(
                    "Call for channel {} is no longer ringing (status: {:?}) - skipping timeout",
                    channel_id,
                    current_calls.iter().map(|c| &c.status).collect::<Vec<_>>()
                );
                return;
            }

            // Call is still ringing after timeout duration - automatically end it
            warn!(
                "Call timeout: Channel {} still ringing after {} seconds - automatically ending call",
                channel_id, timeout_seconds
            );

            // Update call status to "ended" in database
            if let Err(e) = call_service.update_call_status(&channel_id, "ended").await {
                error!("Failed to update call status to ended after timeout: {}", e);
                return;
            }

            info!(
                "Call timeout processing complete for channel {}",
                channel_id
            );
        });
    }

    /// Get termination context for a timed out call
    pub async fn get_timeout_context(
        &self,
        channel_id: &str,
    ) -> Result<CallTerminationContext, Box<dyn std::error::Error + Send + Sync>> {
        let calls = sqlx::query_as!(
            crate::models::call::call::Call,
            r#"
            SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id,
                   intent_type as "intent_type: _", request_description, urgency_level as "urgency_level: _",
                   is_one_time, location_type as "location_type: _", frequency_type as "frequency_type: _",
                   questionnaire_confirmed, created_at
            FROM calls
            WHERE channel_id = $1
            "#,
            channel_id
        )
        .fetch_all(&self.db_pool)
        .await?;

        if calls.is_empty() {
            return Err("No calls found for channel_id".into());
        }

        // Collect all unique participant IDs (caller + all callees)
        let mut participant_ids: HashSet<String> = HashSet::new();
        let caller_id = &calls[0].caller_id;
        participant_ids.insert(caller_id.clone());

        for call in &calls {
            participant_ids.insert(call.callee_id.clone());
        }

        let participants: Vec<String> = participant_ids.into_iter().collect();

        Ok(CallTerminationContext {
            channel_id: channel_id.to_string(),
            ended_by: "system".to_string(), // System timeout
            participants,
        })
    }
}
