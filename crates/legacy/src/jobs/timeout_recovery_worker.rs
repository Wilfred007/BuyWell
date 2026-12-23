use crate::handlers::ws_handler::UserConnMap;
use crate::services::call::sequential_routing_service::SequentialRoutingService;
use log::{error, info, warn};
use std::sync::Arc;
use tokio::time::{sleep, Duration};

/// Timeout Recovery Worker
/// 
/// This worker runs continuously in the background and checks for overdue timeouts
/// that may have been missed due to server crashes or restarts.
/// 
/// It queries the database every 30 seconds for vendor_queue entries that:
/// - Have status RINGING or REVIEWING
/// - Have timeout_expires_at set and it's in the past
/// - Belong to active routing sessions
/// 
/// When found, it executes the timeout handler to move to the next vendor.
pub struct TimeoutRecoveryWorker {
    routing_service: Arc<SequentialRoutingService>,
    user_map: UserConnMap,
    check_interval_secs: u64,
}

impl TimeoutRecoveryWorker {
    pub fn new(
        routing_service: Arc<SequentialRoutingService>,
        user_map: UserConnMap,
    ) -> Self {
        Self {
            routing_service,
            user_map,
            check_interval_secs: 30, // Check every 30 seconds
        }
    }

    /// Start the worker loop
    pub async fn start(self: Arc<Self>) {
        info!("Starting timeout recovery worker (checking every {} seconds)", self.check_interval_secs);

        loop {
            if let Err(e) = self.check_and_recover_timeouts().await {
                error!("Error in timeout recovery worker: {}", e);
            }

            sleep(Duration::from_secs(self.check_interval_secs)).await;
        }
    }

    /// Check for overdue timeouts and recover them
    async fn check_and_recover_timeouts(&self) -> Result<(), String> {
        // Get all overdue timeouts from database
        let overdue_entries = self
            .routing_service
            .queue_service
            .get_overdue_timeouts()
            .await
            .map_err(|e| format!("Failed to get overdue timeouts: {}", e))?;

        if overdue_entries.is_empty() {
            return Ok(());
        }

        info!("Found {} overdue timeouts to recover", overdue_entries.len());

        for entry in overdue_entries {
            info!(
                "Recovering timeout for session {} vendor {} (expired at {:?})",
                entry.routing_session_id,
                entry.store_id,
                entry.timeout_expires_at
            );

            // Get the session to get channel_id
            let session = match self
                .routing_service
                .session_service
                .get_session_by_id(entry.routing_session_id)
                .await
            {
                Ok(s) => s,
                Err(e) => {
                    error!(
                        "Failed to get session {} for timeout recovery: {}",
                        entry.routing_session_id, e
                    );
                    continue;
                }
            };

            // Check if session is still active
            if session.is_finished() {
                warn!(
                    "Session {} is already finished, skipping timeout recovery",
                    entry.routing_session_id
                );
                continue;
            }

            // Execute timeout handler
            if let Err(e) = self
                .routing_service
                .handle_vendor_timeout(
                    entry.routing_session_id,
                    entry.store_id,
                    session.channel_id.clone().unwrap_or_default(),
                    self.user_map.clone(),
                )
                .await
            {
                error!(
                    "Failed to handle recovered timeout for session {} vendor {}: {}",
                    entry.routing_session_id, entry.store_id, e
                );
            } else {
                info!(
                    "Successfully recovered timeout for session {} vendor {}",
                    entry.routing_session_id, entry.store_id
                );
            }
        }

        Ok(())
    }
}
