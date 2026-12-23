use crate::config::Config;
use crate::errors::AppError;
use crate::models::call::routing_session::{VendorCandidate, VendorQueueEntry, VendorStatus};
use crate::services::call::sequential_routing_service::SEQUENTIAL_TIMEOUT_SECONDS;
use log::{error, info, warn};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Clone)]
pub struct VendorQueueService {
    db: Pool<Postgres>,
    config: Config,
}

impl VendorQueueService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    /// Build and insert vendor queue for a routing session
    pub async fn build_vendor_queue(
        &self,
        routing_session_id: Uuid,
        keyword_id: Option<i32>,
        customer_location: Option<(f64, f64)>, // (lat, lon)
    ) -> Result<Vec<VendorQueueEntry>, AppError> {
        info!(
            "Building vendor queue for routing session {}, keyword_id: {:?}",
            routing_session_id, keyword_id
        );

        // Get candidate vendors from keyword
        let mut candidates = if let Some(kw_id) = keyword_id {
            self.get_keyword_vendors(kw_id).await?
        } else {
            // TODO: Handle category-based routing when needed
            return Err(AppError::ValidationError(
                "Either keyword_id or category_id is required".to_string(),
            ));
        };

        if candidates.is_empty() {
            warn!("No vendors found for keyword_id {:?}", keyword_id);
            return Ok(Vec::new());
        }

        info!("Found {} candidate vendors", candidates.len());

        // Sort candidates by score
        candidates = self.sort_vendors(candidates, customer_location);

        // Limit to max vendors (from config or default to 10)
        let max_vendors = 10; // TODO: Make this configurable
        if candidates.len() > max_vendors {
            info!("Limiting vendors from {} to {}", candidates.len(), max_vendors);
            candidates.truncate(max_vendors);
        }

        // Insert into vendor_queue table
        let mut queue_entries = Vec::new();
        for (position, candidate) in candidates.iter().enumerate() {
            let entry = sqlx::query_as::<_, VendorQueueEntry>(
                r#"
                INSERT INTO vendor_queue (
                    routing_session_id,
                    store_id,
                    position,
                    status,
                    rating_score,
                    distance_km,
                    response_rate
                ) VALUES ($1, $2, $3, $4, $5, $6, $7)
                RETURNING *
                "#,
            )
            .bind(routing_session_id)
            .bind(candidate.store_id)
            .bind(position as i32)
            .bind(VendorStatus::Pending.to_string())
            .bind(candidate.rating_score)
            .bind(candidate.distance_km)
            .bind(candidate.response_rate)
            .fetch_one(&self.db)
            .await
            .map_err(|e| {
                error!("Failed to insert vendor queue entry: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            queue_entries.push(entry);
        }

        info!(
            "Created vendor queue with {} entries for session {}",
            queue_entries.len(),
            routing_session_id
        );

        Ok(queue_entries)
    }

    /// Get candidate vendors for a keyword
    async fn get_keyword_vendors(&self, keyword_id: i32) -> Result<Vec<VendorCandidate>, AppError> {
        // Get all stores associated with this keyword
        let store_ids: Vec<Uuid> = sqlx::query_scalar(
            r#"
            SELECT DISTINCT s.id
            FROM stores s
            INNER JOIN store_keywords sk ON s.id = sk.store_id
            WHERE sk.keyword_id = $1
            AND s.status = 'active'
            "#,
        )
        .bind(keyword_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get keyword vendors: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Build candidates with scoring metrics
        let mut candidates = Vec::new();
        for store_id in store_ids {
            // Get store rating (mock for now - TODO: implement real rating system)
            let rating_score: Option<f64> = None; // TODO: Get from store_ratings table

            // Get store distance (mock for now - TODO: calculate from customer location)
            let distance_km: Option<f64> = None; // TODO: Calculate distance

            // Get response rate (mock for now - TODO: calculate from call history)
            let response_rate: Option<f64> = None; // TODO: Get from call analytics

            candidates.push(VendorCandidate {
                store_id,
                rating_score,
                distance_km,
                response_rate,
            });
        }

        Ok(candidates)
    }

    /// Sort vendors by priority score
    fn sort_vendors(
        &self,
        vendors: Vec<VendorCandidate>,
        customer_location: Option<(f64, f64)>,
    ) -> Vec<VendorCandidate> {
        let mut scored_vendors: Vec<(VendorCandidate, f64)> = vendors
            .into_iter()
            .map(|vendor| {
                // Normalize rating to 0-1 (default 3.0 if missing)
                let rating_score = vendor.rating_score.unwrap_or(3.0) / 5.0;

                // Normalize response rate to 0-1 (default 50% if missing)
                let response_score = vendor.response_rate.unwrap_or(50.0) / 100.0;

                // Distance score (inverse: closer is better)
                let distance_score = if customer_location.is_some() && vendor.distance_km.is_some()
                {
                    let dist = vendor.distance_km.unwrap();
                    // Cap at 50km, inverse scoring
                    1.0 - (dist.min(50.0) / 50.0)
                } else {
                    0.5 // Neutral score if no distance data
                };

                // Weighted sum: rating 40%, response 30%, distance 30%
                let total_score =
                    (rating_score * 0.4) + (response_score * 0.3) + (distance_score * 0.3);

                (vendor, total_score)
            })
            .collect();

        // Sort descending by score (highest score first)
        scored_vendors.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        scored_vendors.into_iter().map(|(v, _)| v).collect()
    }

    /// Get next vendor to ring
    pub async fn get_next_vendor(
        &self,
        routing_session_id: Uuid,
    ) -> Result<Option<VendorQueueEntry>, AppError> {
        let entry = sqlx::query_as::<_, VendorQueueEntry>(
            r#"
            SELECT * FROM vendor_queue
            WHERE routing_session_id = $1
            AND status = $2
            ORDER BY position ASC
            LIMIT 1
            "#,
        )
        .bind(routing_session_id)
        .bind(VendorStatus::Pending.to_string())
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get next vendor: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(entry)
    }

    /// Get vendor entry by store_id
    pub async fn get_vendor_entry(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<VendorQueueEntry>, AppError> {
        let entry = sqlx::query_as::<_, VendorQueueEntry>(
            r#"
            SELECT * FROM vendor_queue
            WHERE routing_session_id = $1
            AND store_id = $2
            "#,
        )
        .bind(routing_session_id)
        .bind(store_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get vendor entry: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(entry)
    }

    /// Get vendor entry by attempt_id
    pub async fn get_vendor_by_attempt(
        &self,
        attempt_id: Uuid,
    ) -> Result<Option<VendorQueueEntry>, AppError> {
        let entry = sqlx::query_as::<_, VendorQueueEntry>(
            r#"
            SELECT * FROM vendor_queue
            WHERE attempt_id = $1
            "#,
        )
        .bind(attempt_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get vendor entry by attempt_id: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(entry)
    }

    /// Update vendor status with attempt_id and user_id (for atomic acceptance)
    pub async fn accept_attempt(
        &self,
        attempt_id: Uuid,
        user_id: Uuid,
    ) -> Result<bool, AppError> {
        info!("Attempting to accept attempt {} by user {}", attempt_id, user_id);

        let result = sqlx::query(
            r#"
            UPDATE vendor_queue 
            SET status = 'ACCEPTED',
                accepted_by_user_id = $1,
                ring_ended_at = NOW(),
                timeout_expires_at = NULL,
                updated_at = NOW()
            WHERE attempt_id = $2
              AND status IN ('RINGING', 'REVIEWING')
            "#,
        )
        .bind(user_id)
        .bind(attempt_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to accept attempt: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let accepted = result.rows_affected() > 0;
        if accepted {
            info!("Attempt {} accepted by user {}", attempt_id, user_id);
        } else {
            warn!("Attempt {} already resolved, cannot accept", attempt_id);
        }

        Ok(accepted)
    }

    /// Decline an attempt by attempt_id
    pub async fn decline_attempt(
        &self,
        attempt_id: Uuid,
        reason: Option<String>,
    ) -> Result<bool, AppError> {
        info!("Declining attempt {}", attempt_id);

        let result = sqlx::query(
            r#"
            UPDATE vendor_queue 
            SET status = 'REJECTED',
                reason = COALESCE($1, reason),
                ring_ended_at = NOW(),
                timeout_expires_at = NULL,
                updated_at = NOW()
            WHERE attempt_id = $2
              AND status IN ('RINGING', 'REVIEWING')
            "#,
        )
        .bind(reason)
        .bind(attempt_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to decline attempt: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(result.rows_affected() > 0)
    }

    /// Set vendor to reviewing by attempt_id
    pub async fn set_reviewing_by_attempt(
        &self,
        attempt_id: Uuid,
    ) -> Result<bool, AppError> {
        let result = sqlx::query(
            r#"
            UPDATE vendor_queue 
            SET status = 'REVIEWING',
                updated_at = NOW()
            WHERE attempt_id = $1
              AND status = 'RINGING'
            "#,
        )
        .bind(attempt_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to set reviewing: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(result.rows_affected() > 0)
    }

    /// Calculate terminal reason based on all candidate statuses
    pub async fn calculate_terminal_reason(
        &self,
        routing_session_id: Uuid,
    ) -> Result<String, AppError> {
        let statuses: Vec<String> = sqlx::query_scalar(
            "SELECT status FROM vendor_queue WHERE routing_session_id = $1"
        )
        .bind(routing_session_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get vendor statuses: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if statuses.is_empty() {
            return Ok("no_vendors_available".to_string());
        }

        let all_declined = statuses.iter().all(|s| s == "REJECTED");
        let all_timed_out = statuses.iter().all(|s| s == "TIMEOUT");
        let all_skipped = statuses.iter().all(|s| s == "SKIPPED");

        let reason = if all_declined {
            "all_declined"
        } else if all_timed_out {
            "all_timed_out"
        } else if all_skipped {
            "no_vendors_available"
        } else {
            "mixed"
        };

        Ok(reason.to_string())
    }

    /// Update vendor status
    pub async fn update_vendor_status(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
        new_status: VendorStatus,
    ) -> Result<(), AppError> {
        info!(
            "Updating vendor status for session {} store {} to {}",
            routing_session_id, store_id, new_status
        );

        let now = chrono::Utc::now();
        let ring_ended_at = if matches!(
            new_status,
            VendorStatus::Accepted
                | VendorStatus::Rejected
                | VendorStatus::Timeout
                | VendorStatus::Skipped
        ) {
            Some(now)
        } else {
            None
        };

        // Clear timeout_expires_at when vendor accepts, rejects, or times out
        let clear_timeout = matches!(
            new_status,
            VendorStatus::Accepted | VendorStatus::Rejected | VendorStatus::Timeout
        );

        sqlx::query(
            r#"
            UPDATE vendor_queue 
            SET status = $1,
                ring_ended_at = COALESCE($2, ring_ended_at),
                timeout_expires_at = CASE WHEN $5 THEN NULL ELSE timeout_expires_at END,
                updated_at = NOW()
            WHERE routing_session_id = $3
            AND store_id = $4
            "#,
        )
        .bind(new_status.to_string())
        .bind(ring_ended_at)
        .bind(routing_session_id)
        .bind(store_id)
        .bind(clear_timeout)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to update vendor status: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Mark vendor as ringing (start timer)
    pub async fn mark_vendor_ringing(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
    ) -> Result<(), AppError> {
        info!(
            "Marking vendor as ringing for session {} store {}",
            routing_session_id, store_id
        );

        // Must match SequentialRoutingService's own ring-timeout sleep so the
        // DB deadline and the in-process timeout check agree.
        let timeout_expires_at =
            chrono::Utc::now() + chrono::Duration::seconds(SEQUENTIAL_TIMEOUT_SECONDS as i64);

        sqlx::query(
            r#"
            UPDATE vendor_queue 
            SET status = $1,
                ring_started_at = NOW(),
                timeout_expires_at = $2,
                updated_at = NOW()
            WHERE routing_session_id = $3
            AND store_id = $4
            "#,
        )
        .bind(VendorStatus::Ringing.to_string())
        .bind(timeout_expires_at)
        .bind(routing_session_id)
        .bind(store_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to mark vendor as ringing: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Clear timeout expiration (vendor accepted/rejected)
    pub async fn clear_timeout_expiration(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
    ) -> Result<(), AppError> {
        sqlx::query(
            r#"
            UPDATE vendor_queue 
            SET timeout_expires_at = NULL,
                updated_at = NOW()
            WHERE routing_session_id = $1
            AND store_id = $2
            "#,
        )
        .bind(routing_session_id)
        .bind(store_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to clear timeout expiration: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Get all overdue timeouts (for recovery worker)
    pub async fn get_overdue_timeouts(&self) -> Result<Vec<VendorQueueEntry>, AppError> {
        let entries = sqlx::query_as::<_, VendorQueueEntry>(
            r#"
            SELECT vq.* 
            FROM vendor_queue vq
            INNER JOIN routing_sessions rs ON vq.routing_session_id = rs.id
            WHERE vq.status IN ('RINGING', 'REVIEWING')
            AND vq.timeout_expires_at IS NOT NULL
            AND vq.timeout_expires_at <= NOW()
            AND rs.status IN ('RINGING', 'REVIEWING')
            ORDER BY vq.timeout_expires_at ASC
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get overdue timeouts: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(entries)
    }

    /// Set timeout job ID for vendor
    pub async fn set_timeout_job(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
        job_id: String,
    ) -> Result<(), AppError> {
        sqlx::query(
            r#"
            UPDATE vendor_queue 
            SET timeout_job_id = $1,
                updated_at = NOW()
            WHERE routing_session_id = $2
            AND store_id = $3
            "#,
        )
        .bind(job_id)
        .bind(routing_session_id)
        .bind(store_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to set timeout job: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Get timeout job ID for vendor
    pub async fn get_timeout_job(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<String>, AppError> {
        let job_id: Option<String> = sqlx::query_scalar(
            r#"
            SELECT timeout_job_id FROM vendor_queue
            WHERE routing_session_id = $1
            AND store_id = $2
            "#,
        )
        .bind(routing_session_id)
        .bind(store_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get timeout job: {}", e);
            AppError::DatabaseError(e.to_string())
        })?
        .flatten();

        Ok(job_id)
    }

    /// Get all vendors in queue for a session
    pub async fn get_queue_entries(
        &self,
        routing_session_id: Uuid,
    ) -> Result<Vec<VendorQueueEntry>, AppError> {
        let entries = sqlx::query_as::<_, VendorQueueEntry>(
            r#"
            SELECT * FROM vendor_queue
            WHERE routing_session_id = $1
            ORDER BY position ASC
            "#,
        )
        .bind(routing_session_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get queue entries: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(entries)
    }
}
