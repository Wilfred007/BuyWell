use crate::errors::AppError;
use crate::jobs::paystack_reconciliation::{PaystackReconciliationService, PaystackTransaction};
use crate::jobs::store_sync::sync_all_stores_to_typesense;
use crate::jobs::typesense_sync::{
    sync_all_admin_products_to_typesense, sync_all_products_to_typesense,
};
use crate::services::escrow_service::EscrowService;
use crate::services::{
    automatic_label_service::AutomaticLabelService,
    keyword_management_service::KeywordManagementService,
    user_interaction_service::UserInteractionService, LabelService, QdrantService, StoreService,
    TypesenseService,
};
use chrono::{Duration, Utc};
use sqlx::PgPool;
use std::sync::Arc;
use tokio_cron_scheduler::{Job, JobScheduler, JobSchedulerError};
use tracing::{error, info, warn};

#[derive(Debug)]
pub struct AssignmentStatistics {
    pub total_stores_with_keywords: u32,
    pub total_active_assignments: u32,
    pub automatic_assignments: u32,
    pub manual_assignments: u32,
    pub top_keywords: Vec<(String, u32)>,
}
pub struct SchedulerService {
    scheduler: JobScheduler,
    automatic_label_service: Arc<AutomaticLabelService>,
    interaction_service: Arc<UserInteractionService>,
    typesense_service: Arc<TypesenseService>,
    store_service: Arc<StoreService>,
    label_service: Arc<LabelService>,
    keyword_management_service: Option<Arc<KeywordManagementService>>,
    qdrant_service: Option<Arc<QdrantService>>,
    pool: PgPool,
    wallet_event_service: Option<Arc<crate::services::wallet_event_service::WalletEventService>>,
}

#[derive(Debug)]
pub struct SchedulerStats {
    pub total_jobs: usize,
    pub running_jobs: usize,
    pub last_run_times: Vec<chrono::DateTime<Utc>>,
}

impl SchedulerService {
    pub async fn new(
        pool: PgPool,
        typesense_service: Arc<TypesenseService>,
        store_service: Arc<StoreService>,
        label_service: Arc<LabelService>,
        qdrant_service: Option<Arc<QdrantService>>,
        keyword_management_service: Option<Arc<KeywordManagementService>>,
        wallet_event_service: Option<
            Arc<crate::services::wallet_event_service::WalletEventService>,
        >,
    ) -> Result<Self, JobSchedulerError> {
        let scheduler = JobScheduler::new().await?;
        let automatic_label_service = Arc::new(AutomaticLabelService::new(
            pool.clone(),
            (*label_service).clone(),
        ));
        let interaction_service = Arc::new(UserInteractionService::new(pool.clone()));

        Ok(Self {
            scheduler,
            automatic_label_service,
            interaction_service,
            typesense_service,
            store_service,
            label_service,
            keyword_management_service,
            qdrant_service,
            pool,
            wallet_event_service,
        })
    }

    /// Start all scheduled jobs
    pub async fn start(&self) -> Result<(), JobSchedulerError> {
        info!("Starting scheduler service...");

        // Daily label assignment job (runs every 1 minute)
        self.schedule_daily_label_assignment().await?;

        // Hourly metrics calculation job
        self.schedule_hourly_metrics_calculation().await?;

        // Weekly keyword performance cleanup (runs every Sunday at 3 AM UTC)
        self.schedule_weekly_keyword_cleanup().await?;

        // Daily store performance metrics update (runs at 1 AM UTC)
        self.schedule_daily_store_metrics_update().await?;

        // Hourly store sync to Typesense (runs every hour at minute 0)
        self.schedule_hourly_store_sync().await?;

        // Product sync to Typesense
        self.schedule_product_sync().await?;

        // Admin products sync to Typesense
        self.schedule_admin_products_sync().await?;

        // Auto-link keywords to stores and products (runs every 2 minutes)
        self.schedule_keyword_auto_link().await?;

        // Daily Paystack reconciliation job (runs at 4 AM UTC)
        self.schedule_daily_paystack_reconciliation().await?;

        // Order edit proposal expiration job (runs every hour)
        self.schedule_order_edit_expiration().await?;

        // Escrow release job (runs every 5 minutes to check for custom_date escrows to release)
        self.schedule_escrow_release().await?;

        // Stale call cleanup job (runs every 2 minutes)
        // Ends calls stuck in ringing/accepted for more than 5 minutes
        self.schedule_stale_call_cleanup().await?;

        // Start the scheduler
        self.scheduler.start().await?;
        info!("Scheduler service started successfully");

        Ok(())
    }

    /// Schedule daily Paystack reconciliation job.
    ///
    /// Note: This job expects an external integration to fetch Paystack transactions
    /// and pass them into the reconciliation service. For now, it runs with an
    /// empty set (no-op) but establishes the structure and logging.
    async fn schedule_daily_paystack_reconciliation(&self) -> Result<(), JobSchedulerError> {
        let pool = self.pool.clone();

        let job = Job::new_async("0 0 4 * * *", move |_uuid, _l| {
            let pool = pool.clone();
            Box::pin(async move {
                info!("Starting daily Paystack reconciliation job...");

                let service = PaystackReconciliationService::new(pool.clone());

                // TODO: integrate with a Paystack client to fetch real transactions.
                // For now, run reconciliation with an empty list so the job is safe
                // in environments without network access.
                let external_transactions: Vec<PaystackTransaction> = Vec::new();

                match service
                    .reconcile_transactions(external_transactions, 1)
                    .await
                {
                    Ok(issues) => {
                        info!(
                            "Paystack reconciliation completed successfully. Issues created: {}",
                            issues
                        );
                    }
                    Err(e) => {
                        error!("Paystack reconciliation job failed: {}", e);
                    }
                }
            })
        })?;

        self.scheduler.add(job).await?;
        info!("Scheduled daily Paystack reconciliation job (4 AM UTC)");
        Ok(())
    }

    /// Schedule order edit proposal expiration job (runs every hour)
    /// Checks for pending proposals past their expiration time
    async fn schedule_order_edit_expiration(&self) -> Result<(), JobSchedulerError> {
        let pool = self.pool.clone();

        let job = Job::new_async("0 0 * * * *", move |_uuid, _l| {
            let pool = pool.clone();
            Box::pin(async move {
                info!("Starting order edit proposal expiration job...");

                use crate::services::order_edit_proposal_service::OrderEditProposalService;

                match OrderEditProposalService::expire_old_proposals(&pool).await {
                    Ok(expired_proposals) => {
                        if expired_proposals.is_empty() {
                            info!("No proposals to expire");
                            return;
                        }

                        info!("Expired {} order edit proposals", expired_proposals.len());

                        // Send notifications to stores about expired proposals
                        for proposal in expired_proposals {
                            // Get store owner ID
                            if let Ok(Some(store_owner_id)) = sqlx::query_scalar::<_, uuid::Uuid>(
                                "SELECT owner_id FROM stores WHERE id = $1",
                            )
                            .bind(proposal.store_id)
                            .fetch_optional(&pool)
                            .await
                            {
                                // Create notification using NotificationService
                                use crate::config::Config;
                                use crate::services::NotificationService;

                                let config = Config::from_env();
                                let redis_client =
                                    match redis::Client::open(config.redis.url.as_str()) {
                                        Ok(client) => std::sync::Arc::new(client),
                                        Err(e) => {
                                            error!(
                                            "Failed to create Redis client for notification: {}",
                                            e
                                        );
                                            continue;
                                        }
                                    };

                                let notification_service =
                                    NotificationService::new(pool.clone(), redis_client, config);

                                let notification_request =
                                    crate::models::store::NotificationCreateRequest {
                                        user_id: store_owner_id,
                                        store_id: Some(proposal.store_id),
                                        notification_type: "ORDER_EDIT_EXPIRED".to_string(),
                                        title: "Order Edit Proposal Expired".to_string(),
                                        message: "Your order edit proposal has expired".to_string(),
                                        metadata: Some(serde_json::json!({
                                            "proposal_id": proposal.id.to_string(),
                                            "order_id": proposal.order_id.to_string(),
                                        })),
                                    };

                                if let Err(e) = notification_service
                                    .create_notification(notification_request)
                                    .await
                                {
                                    error!("Failed to send expiration notification: {}", e);
                                }

                                info!(
                                    "Expired proposal {} for order {}",
                                    proposal.id, proposal.order_id
                                );
                            }
                        }
                    }
                    Err(e) => {
                        error!("Failed to expire proposals: {}", e);
                    }
                }
            })
        })?;

        self.scheduler.add(job).await?;
        info!("Scheduled order edit proposal expiration job (every hour)");
        Ok(())
    }

    /// Schedule escrow release job (runs every 5 minutes)
    /// Checks for pending custom_date escrows that need to be released
    async fn schedule_escrow_release(&self) -> Result<(), JobSchedulerError> {
        let pool = self.pool.clone();
        let wallet_event_service = self.wallet_event_service.clone();

        let job = Job::new_async("0 */5 * * * *", move |_uuid, _l| {
            let pool = pool.clone();
            let wallet_event_service = wallet_event_service.clone();
            Box::pin(async move {
                info!("Starting escrow release job...");

                // Get pending custom_date escrows that need to be released
                match EscrowService::get_pending_custom_date_escrows(&pool).await {
                    Ok(escrows) => {
                        if escrows.is_empty() {
                            info!("No pending escrows to release");
                            return;
                        }

                        info!("Found {} pending escrows to release", escrows.len());

                        for escrow in escrows {
                            // Start transaction for each escrow release
                            let mut tx = match pool.begin().await {
                                Ok(tx) => tx,
                                Err(e) => {
                                    error!(
                                        "Failed to start transaction for escrow {}: {}",
                                        escrow.id, e
                                    );
                                    continue;
                                }
                            };

                            match EscrowService::release_escrow(&mut tx, escrow.id).await {
                                Ok((released_escrow, new_balance)) => {
                                    if let Err(e) = tx.commit().await {
                                        error!(
                                            "Failed to commit escrow release for {}: {}",
                                            escrow.id, e
                                        );
                                    } else {
                                        info!(
                                            "Successfully released escrow {} (order: {})",
                                            escrow.id, escrow.order_id
                                        );

                                        // Send WebSocket notification to seller about escrow release
                                        if let Some(wes) = &wallet_event_service {
                                            wes.broadcast_escrow_released(
                                                &escrow.seller_id.to_string(),
                                                &escrow.order_id.to_string(),
                                                &escrow.id.to_string(),
                                                escrow.amount,
                                                new_balance,
                                            )
                                            .await;
                                        }
                                    }
                                }
                                Err(e) => {
                                    error!("Failed to release escrow {}: {}", escrow.id, e);
                                    let _ = tx.rollback().await;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        error!("Failed to fetch pending escrows: {}", e);
                    }
                }
            })
        })?;

        self.scheduler.add(job).await?;
        info!("Scheduled escrow release job (every 5 minutes)");
        Ok(())
    }

    /// Stop the scheduler
    pub async fn stop(&mut self) -> Result<(), JobSchedulerError> {
        info!("Stopping scheduler service...");
        self.scheduler.shutdown().await?;
        info!("Scheduler service stopped");
        Ok(())
    }

    /// Schedule stale call cleanup job (runs every 2 minutes)
    /// Ends any call stuck in ringing/accepted for longer than 5 minutes.
    /// This handles crashes, network loss, or any scenario where the normal
    /// call timeout didn't fire (server restart, etc.).
    async fn schedule_stale_call_cleanup(&self) -> Result<(), JobSchedulerError> {
        let pool = self.pool.clone();

        let job =
            Job::new_repeated_async(std::time::Duration::from_secs(120), move |_uuid, _l| {
                let pool = pool.clone();
                Box::pin(async move {
                    info!("Running stale call cleanup job...");

                    let result: Result<_, sqlx::Error> = sqlx::query(
                        "UPDATE calls \
                         SET status = 'ended' \
                         WHERE status IN ('ringing', 'accepted') \
                         AND created_at < NOW() - INTERVAL '5 minutes'",
                    )
                    .execute(&pool)
                    .await;

                    match result {
                        Ok(pg_result) if pg_result.rows_affected() > 0 => {
                            info!(
                                "Stale call cleanup: ended {} stuck call(s)",
                                pg_result.rows_affected()
                            );
                        }
                        Ok(_) => {
                            info!("Stale call cleanup: no stale calls found");
                        }
                        Err(e) => {
                            tracing::error!("Stale call cleanup failed: {}", e);
                        }
                    }
                })
            })?;

        self.scheduler.add(job).await?;
        info!("Scheduled stale call cleanup job (every 2 minutes)");
        Ok(())
    }

    /// Schedule daily label assignment job
    async fn schedule_daily_label_assignment(&self) -> Result<(), JobSchedulerError> {
        let automatic_label_service = self.automatic_label_service.clone();

        let job = Job::new_async("0 * * * * *", move |_uuid, _l| {
            let service = automatic_label_service.clone();
            Box::pin(async move {
                info!("Starting automatic label assignment...");

                match service.run_automatic_assignment().await {
                    Ok(results) => {
                        let total_stores = results.len();
                        let total_assigned: usize =
                            results.iter().map(|r| r.labels_assigned.len()).sum();
                        let total_removed: usize =
                            results.iter().map(|r| r.labels_removed.len()).sum();

                        info!(
                            "Automatic label assignment completed: {} stores processed, {} labels assigned, {} labels removed",
                            total_stores, total_assigned, total_removed
                        );

                        // Log detailed results for monitoring
                        for result in results {
                            if !result.labels_assigned.is_empty()
                                || !result.labels_removed.is_empty()
                            {
                                info!(
                                    "Store {}: assigned {:?}, removed {:?}",
                                    result.store_id, result.labels_assigned, result.labels_removed
                                );
                            }
                        }
                    }
                    Err(e) => {
                        error!("Automatic label assignment failed: {}", e);
                    }
                }
            })
        })?;

        self.scheduler.add(job).await?;
        info!("Scheduled automatic label assignment job (every 1 minute)");
        Ok(())
    }

    /// Schedule hourly metrics calculation job
    async fn schedule_hourly_metrics_calculation(&self) -> Result<(), JobSchedulerError> {
        let interaction_service = self.interaction_service.clone();

        let job = Job::new_async("0 0 * * * *", move |_uuid, _l| {
            let service = interaction_service.clone();
            Box::pin(async move {
                info!("Starting hourly metrics calculation...");

                match service.get_active_stores().await {
                    Ok(stores) => {
                        let today = Utc::now().date_naive();
                        let mut successful_updates = 0;
                        let mut failed_updates = 0;

                        for store_id in stores {
                            match service
                                .update_store_performance_metrics(store_id, today)
                                .await
                            {
                                Ok(_) => {
                                    successful_updates += 1;
                                }
                                Err(e) => {
                                    failed_updates += 1;
                                    warn!("Failed to update metrics for store {}: {}", store_id, e);
                                }
                            }
                        }

                        info!(
                            "Hourly metrics calculation completed: {} successful, {} failed",
                            successful_updates, failed_updates
                        );
                    }
                    Err(e) => {
                        error!("Failed to get active stores for metrics calculation: {}", e);
                    }
                }
            })
        })?;

        self.scheduler.add(job).await?;
        info!("Scheduled hourly metrics calculation job");
        Ok(())
    }

    /// Schedule weekly keyword performance cleanup
    async fn schedule_weekly_keyword_cleanup(&self) -> Result<(), JobSchedulerError> {
        let automatic_label_service = self.automatic_label_service.clone();

        let job = Job::new_async("0 0 3 * * 0", move |_uuid, _l| {
            let service = automatic_label_service.clone();
            Box::pin(async move {
                info!("Starting weekly keyword performance cleanup...");

                match service.cleanup_old_keyword_performance().await {
                    Ok(cleaned_count) => {
                        info!(
                            "Weekly keyword cleanup completed: {} old records cleaned",
                            cleaned_count
                        );
                    }
                    Err(e) => {
                        error!("Weekly keyword cleanup failed: {}", e);
                    }
                }
            })
        })?;

        self.scheduler.add(job).await?;
        info!("Scheduled weekly keyword cleanup job (Sunday 3 AM UTC)");
        Ok(())
    }

    /// Schedule daily store performance metrics update
    async fn schedule_daily_store_metrics_update(&self) -> Result<(), JobSchedulerError> {
        let interaction_service = self.interaction_service.clone();

        let job = Job::new_async("0 0 1 * * *", move |_uuid, _l| {
            let service = interaction_service.clone();
            Box::pin(async move {
                info!("Starting daily store performance metrics update...");

                match service.get_active_stores().await {
                    Ok(stores) => {
                        let yesterday = (Utc::now() - Duration::days(1)).date_naive();
                        let mut successful_updates = 0;
                        let mut failed_updates = 0;

                        for store_id in stores {
                            match service
                                .update_store_performance_metrics(store_id, yesterday)
                                .await
                            {
                                Ok(_) => {
                                    successful_updates += 1;
                                }
                                Err(e) => {
                                    failed_updates += 1;
                                    warn!(
                                        "Failed to update daily metrics for store {}: {}",
                                        store_id, e
                                    );
                                }
                            }
                        }

                        info!(
                            "Daily store metrics update completed: {} successful, {} failed",
                            successful_updates, failed_updates
                        );
                    }
                    Err(e) => {
                        error!(
                            "Failed to get active stores for daily metrics update: {}",
                            e
                        );
                    }
                }
            })
        })?;

        self.scheduler.add(job).await?;
        info!("Scheduled daily store metrics update job (1 AM UTC)");
        Ok(())
    }

    /// Schedule hourly store sync to Typesense
    async fn schedule_hourly_store_sync(&self) -> Result<(), JobSchedulerError> {
        let pool = self.pool.clone();
        let typesense_service = self.typesense_service.clone();
        let store_service = self.store_service.clone();
        let label_service = self.label_service.clone();

        // Use Job::new_repeated_async for more reliable 6-second intervals
        let job =
            Job::new_repeated_async(std::time::Duration::from_secs(300), move |_uuid, _l| {
                let pool = pool.clone();
                let typesense_service = typesense_service.clone();
                let store_service = store_service.clone();
                let label_service = label_service.clone();

                Box::pin(async move {
                    info!("Starting store sync to Typesense...");

                    match sync_all_stores_to_typesense(
                        &pool,
                        &typesense_service,
                        &store_service,
                        &label_service,
                    )
                    .await
                    {
                        Ok(synced_count) => {
                            info!(
                                "Store sync completed successfully: {} stores synced",
                                synced_count
                            );
                        }
                        Err(e) => {
                            error!("Store sync failed: {}", e);
                        }
                    }
                })
            })?;

        self.scheduler.add(job).await?;
        info!("Scheduled store sync job to run every 6 seconds");
        Ok(())
    }

    /// Schedule product sync to Typesense
    async fn schedule_product_sync(&self) -> Result<(), JobSchedulerError> {
        let pool = self.pool.clone();
        let typesense_service = self.typesense_service.clone();
        let store_service = self.store_service.clone();
        let qdrant_service = self.qdrant_service.clone();

        // Run product sync every 6 seconds
        let job =
            Job::new_repeated_async(std::time::Duration::from_secs(300), move |_uuid, _l| {
                let pool = pool.clone();
                let typesense_service = typesense_service.clone();
                let store_service = store_service.clone();
                let qdrant_service = qdrant_service.clone();

                Box::pin(async move {
                    info!("Starting product sync to Typesense...");

                    match sync_all_products_to_typesense(
                        &pool,
                        &typesense_service,
                        &store_service,
                        qdrant_service.as_ref().map(|v| &**v),
                    )
                    .await
                    {
                        Ok(_) => {
                            info!("Product sync completed successfully");
                        }
                        Err(e) => {
                            error!("Product sync failed: {}", e);
                        }
                    }
                })
            })?;

        self.scheduler.add(job).await?;
        info!("Scheduled product sync job to run every 6 seconds");
        Ok(())
    }

    /// Schedule admin products sync to Typesense (runs every hour)
    async fn schedule_admin_products_sync(&self) -> Result<(), JobSchedulerError> {
        let pool = self.pool.clone();
        let typesense_service = self.typesense_service.clone();
        let store_service = self.store_service.clone();

        // Run admin products sync every hour at minute 30
        // Cron format: "second minute hour day_of_month month day_of_week"
        let job =
            Job::new_repeated_async(std::time::Duration::from_secs(1000), move |_uuid, _l| {
                let pool = pool.clone();
                let typesense_service = typesense_service.clone();
                let store_service = store_service.clone();

                Box::pin(async move {
                    info!("Starting admin products sync to Typesense...");

                    match sync_all_admin_products_to_typesense(
                        &pool,
                        &typesense_service,
                        &store_service,
                    )
                    .await
                    {
                        Ok(_) => {
                            info!("Admin products sync completed successfully");
                        }
                        Err(e) => {
                            error!("Admin products sync failed: {}", e);
                        }
                    }
                })
            })?;

        self.scheduler.add(job).await?;
        info!("Scheduled admin products sync job to run every hour at minute 30");
        Ok(())
    }

    /// Schedule keyword auto-link job (runs every 2 minutes)
    async fn schedule_keyword_auto_link(&self) -> Result<(), JobSchedulerError> {
        let keyword_service = match &self.keyword_management_service {
            Some(service) => service.clone(),
            None => {
                warn!("KeywordManagementService not available, skipping keyword auto-link job");
                return Ok(());
            }
        };

        // Run every 2 minutes (120 seconds)
        let job = Job::new_repeated_async(
            std::time::Duration::from_secs(100),
            move |_uuid, _l| {
                let service = keyword_service.clone();
                Box::pin(async move {
                    info!("Starting automatic keyword assignment (auto-link)...");

                    match service.auto_link_all_keywords().await {
                        Ok(result) => {
                            info!(
                            "Keyword auto-link completed: {} keywords processed ({} successful, {} failed). {} stores assigned, {} stores updated, {} products assigned, {} products updated",
                            result.keywords_processed,
                            result.successful,
                            result.failed,
                            result.total_stores_assigned,
                            result.total_stores_updated,
                            result.total_products_assigned,
                            result.total_products_updated
                        );
                        }
                        Err(e) => {
                            error!("Keyword auto-link failed: {}", e);
                        }
                    }
                })
            },
        )?;

        self.scheduler.add(job).await?;
        info!("Scheduled keyword auto-link job to run every 2 minutes");
        Ok(())
    }

    /// Get scheduler statistics
    pub async fn get_scheduler_stats(&self) -> Result<SchedulerStats, JobSchedulerError> {
        // Note: JobScheduler doesn't provide direct access to job statistics
        // This is a simplified implementation
        Ok(SchedulerStats {
            total_jobs: 7,   // We now have 7 scheduled jobs (including admin products sync)
            running_jobs: 0, // Would need to track this separately
            last_run_times: Vec::new(), // Would need to track this separately
        })
    }
}

// Extension methods for AutomaticLabelService
impl AutomaticLabelService {
    /// Cleanup old keyword performance records (older than 90 days)
    pub async fn cleanup_old_keyword_performance(&self) -> Result<u64, AppError> {
        let cutoff_date = Utc::now() - Duration::days(90);

        let result = sqlx::query!(
            r#"
            DELETE FROM label_performance 
            WHERE assignment_date < $1
            "#,
            cutoff_date
        )
        .execute(&self.pool)
        .await?;

        Ok(result.rows_affected())
    }

    /// Get keyword assignment statistics for monitoring
    pub async fn get_assignment_statistics(&self) -> Result<AssignmentStatistics, AppError> {
        let stats = sqlx::query!(
            r#"
            SELECT 
                COUNT(DISTINCT store_id) as total_stores_with_keywords,
                COUNT(*) as total_active_assignments,
                COUNT(CASE WHEN assignment_type = 'automatic' THEN 1 END) as automatic_assignments,
                COUNT(CASE WHEN assignment_type = 'manual' THEN 1 END) as manual_assignments
            FROM store_labels 
            WHERE is_active = true
            "#
        )
        .fetch_one(&self.pool)
        .await?;

        let keyword_distribution = sqlx::query!(
            r#"
            SELECT l.label_text, COUNT(*) as assignment_count
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE sl.is_active = true
            GROUP BY l.label_text
            ORDER BY assignment_count DESC
            LIMIT 10
            "#
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(AssignmentStatistics {
            total_stores_with_keywords: stats.total_stores_with_keywords.unwrap_or(0) as u32,
            total_active_assignments: stats.total_active_assignments.unwrap_or(0) as u32,
            automatic_assignments: stats.automatic_assignments.unwrap_or(0) as u32,
            manual_assignments: stats.manual_assignments.unwrap_or(0) as u32,
            top_keywords: keyword_distribution
                .into_iter()
                .map(|row| (row.label_text, row.assignment_count.unwrap_or(0) as u32))
                .collect(),
        })
    }
}
