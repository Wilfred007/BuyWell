use crate::config::Config;
use crate::errors::AppError;
use crate::models::interaction::*;
use crate::services::label_service::LabelService;
use crate::services::store_hours_service::StoreHoursService;
use crate::services::user_interaction_service::UserInteractionService;
use bigdecimal::BigDecimal as Decimal;
use chrono::{NaiveDate, Utc};
use num_traits::ToPrimitive;
use sqlx::PgPool;
use std::collections::HashMap;
use tracing::{error, info, warn};
use uuid::Uuid;

pub struct AutomaticLabelService {
    pub pool: PgPool,
    pub interaction_service: UserInteractionService,
    pub label_service: LabelService,
}

#[derive(Debug)]
pub struct StoreMetrics {
    pub store_id: Uuid,
    pub total_views: i32,
    pub unique_viewers: i32,
    pub conversion_rate: f64,
    pub avg_response_time_hours: Option<f64>,
    pub avg_rating: Option<f64>,
    pub total_ratings: i32,
    pub view_growth_rate: f64,
    pub order_growth_rate: f64,
    pub days_since_creation: i32,
    pub total_orders: i32,
    pub return_customer_rate: f64,
    pub is_open: bool,
    pub has_hours_configured: bool,
}

pub struct LabelRule {
    pub label: String,
    pub condition: Box<dyn Fn(&StoreMetrics) -> bool + Send + Sync>,
    pub reason: String,
}

impl AutomaticLabelService {
    pub fn new(pool: PgPool, label_service: LabelService) -> Self {
        let interaction_service = UserInteractionService::new(pool.clone());
        Self {
            pool,
            interaction_service,
            label_service,
        }
    }

    /// Get store hours service instance
    fn get_store_hours_service(&self) -> StoreHoursService {
        let config = Config::from_env();
        StoreHoursService::new(self.pool.clone(), config)
    }

    /// Main function to run automatic keyword assignment for all stores
    pub async fn run_automatic_assignment(&self) -> Result<Vec<LabelAssignmentResult>, AppError> {
        let stores = self.interaction_service.get_active_stores().await?;
        let mut results = Vec::new();

        for store_id in stores {
            match self.process_store_labels(store_id).await {
                Ok(result) => results.push(result),
                Err(e) => {
                    error!("Failed to process labels for store {}: {}", store_id, e);
                    continue;
                }
            }
        }

        info!(
            "Completed automatic keyword assignment for {} stores",
            results.len()
        );
        Ok(results)
    }

    /// Process label assignment for a single store
    pub async fn process_store_labels(
        &self,
        store_id: Uuid,
    ) -> Result<LabelAssignmentResult, AppError> {
        // Update store performance metrics first
        let today = chrono::Utc::now().date_naive();
        self.interaction_service
            .update_store_performance_metrics(store_id, today)
            .await?;

        // Calculate store metrics
        let metrics = self.calculate_store_metrics(store_id).await?;

        // Determine labels to assign and remove
        let labels_to_assign = self.determine_labels_for_store(&metrics).await?;
        let labels_to_remove = self.determine_labels_to_remove(store_id, &metrics).await?;

        let mut assigned_labels = Vec::new();
        let mut removed_labels = Vec::new();

        // Assign new labels
        for label in labels_to_assign {
            match self.assign_automatic_label(store_id, &label).await {
                Ok(_) => {
                    assigned_labels.push(label.clone());
                    info!("Assigned label '{}' to store {}", label, store_id);
                }
                Err(e) => {
                    warn!(
                        "Failed to assign label '{}' to store {}: {}",
                        label, store_id, e
                    );
                }
            }
        }

        // Remove underperforming labels
        for label in labels_to_remove {
            match self.remove_automatic_label(store_id, &label).await {
                Ok(_) => {
                    removed_labels.push(label.clone());
                    info!("Removed label '{}' from store {}", label, store_id);
                }
                Err(e) => {
                    warn!(
                        "Failed to remove label '{}' from store {}: {}",
                        label, store_id, e
                    );
                }
            }
        }

        Ok(LabelAssignmentResult {
            store_id,
            labels_assigned: assigned_labels,
            labels_removed: removed_labels,
            assignment_reason: format!("Automatic assignment based on performance metrics"),
        })
    }

    /// Calculate comprehensive store metrics
    async fn calculate_store_metrics(&self, store_id: Uuid) -> Result<StoreMetrics, AppError> {
        let today = chrono::Utc::now().date_naive();

        // Get store creation date
        let store_info = sqlx::query!("SELECT created_at FROM stores WHERE id = $1", store_id)
            .fetch_one(&self.pool)
            .await?;

        let days_since_creation =
            ((chrono::Utc::now() - store_info.created_at).num_seconds() / 86400) as i32;

        // Get performance metrics
        let metrics = self
            .interaction_service
            .get_store_metrics(store_id, today)
            .await?;

        let performance_metrics = match metrics {
            Some(m) => m,
            None => {
                // If no metrics exist for today, calculate them
                self.interaction_service
                    .update_store_performance_metrics(store_id, today)
                    .await?;
                self.interaction_service
                    .get_store_metrics(store_id, today)
                    .await?
                    .unwrap_or_else(|| self.create_default_metrics(store_id, today))
            }
        };

        // Check if store is open based on store hours
        let store_hours_service = self.get_store_hours_service();
        let store_hours = store_hours_service.get_store_hours(store_id).await?;
        let has_hours_configured = store_hours.is_some();

        // Determine if store is open:
        // - If no hours configured: always open (default)
        // - If hours configured but hours_enabled = false: always open
        // - If hours configured and hours_enabled = true: check current time
        let is_open = if let Some(hours) = &store_hours {
            if !hours.hours_enabled {
                // Hours disabled = always open
                true
            } else {
                // Check if currently open based on schedule
                store_hours_service
                    .is_store_open_now(store_id)
                    .await
                    .unwrap_or(true) // Default to open if check fails
            }
        } else {
            // No hours configured = always open (default)
            true
        };

        Ok(StoreMetrics {
            store_id,
            total_views: performance_metrics.total_views,
            unique_viewers: performance_metrics.unique_viewers,
            conversion_rate: performance_metrics.conversion_rate.to_f64().unwrap_or(0.0),
            avg_response_time_hours: performance_metrics
                .avg_response_time_hours
                .map(|d| d.to_f64().unwrap_or(0.0)),
            avg_rating: performance_metrics
                .avg_rating
                .map(|d| d.to_f64().unwrap_or(0.0)),
            total_ratings: performance_metrics.total_ratings,
            view_growth_rate: performance_metrics.view_growth_rate.to_f64().unwrap_or(0.0),
            order_growth_rate: performance_metrics
                .order_growth_rate
                .to_f64()
                .unwrap_or(0.0),
            days_since_creation,
            total_orders: performance_metrics.total_orders,
            return_customer_rate: performance_metrics
                .return_customer_rate
                .to_f64()
                .unwrap_or(0.0),
            is_open,
            has_hours_configured,
        })
    }

    /// Create default metrics for stores with no data
    fn create_default_metrics(
        &self,
        store_id: Uuid,
        metric_date: NaiveDate,
    ) -> StorePerformanceMetrics {
        StorePerformanceMetrics {
            id: Uuid::new_v4(),
            store_id,
            metric_date,
            total_views: 0,
            unique_viewers: 0,
            total_searches: 0,
            conversion_rate: Decimal::from(0),
            avg_response_time_hours: None,
            total_orders: 0,
            total_revenue: Decimal::from(0),
            avg_order_value: Decimal::from(0),
            avg_rating: None,
            total_ratings: 0,
            return_customer_rate: Decimal::from(0),
            view_growth_rate: Decimal::from(0),
            order_growth_rate: Decimal::from(0),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    /// Determine which labels to assign based on store metrics
    async fn determine_labels_for_store(
        &self,
        metrics: &StoreMetrics,
    ) -> Result<Vec<String>, AppError> {
        let mut labels = Vec::new();

        // Define label assignment rules
        let rules = self.get_label_assignment_rules();

        for rule in rules {
            if (rule.condition)(metrics) {
                // Check if label is not already assigned
                if !self
                    .has_label_assigned(metrics.store_id, &rule.label)
                    .await?
                {
                    labels.push(rule.label);
                }
            }
        }

        Ok(labels)
    }

    /// Get label assignment rules
    fn get_label_assignment_rules(&self) -> Vec<LabelRule> {
        vec![
            LabelRule {
                label: "new_vendor".to_string(),
                condition: Box::new(|metrics| metrics.days_since_creation <= 30),
                reason: "Store is less than 30 days old".to_string(),
            },
            LabelRule {
                label: "top_rated".to_string(),
                condition: Box::new(|metrics| {
                    metrics.avg_rating.unwrap_or(0.0) >= 4.5 && metrics.total_ratings >= 10
                }),
                reason: "Store has rating >= 4.5 with at least 10 reviews".to_string(),
            },
            LabelRule {
                label: "fast_response".to_string(),
                condition: Box::new(|metrics| {
                    metrics.avg_response_time_hours.unwrap_or(24.0) <= 2.0
                }),
                reason: "Store has average response time <= 2 hours".to_string(),
            },
            LabelRule {
                label: "trending".to_string(),
                condition: Box::new(|metrics| {
                    metrics.view_growth_rate > 0.2 || metrics.order_growth_rate > 0.15
                }),
                reason: "Store has high growth rates (>20% views or >15% orders)".to_string(),
            },
            LabelRule {
                label: "high_conversion".to_string(),
                condition: Box::new(|metrics| metrics.conversion_rate > 0.05),
                reason: "Store has conversion rate > 5%".to_string(),
            },
            LabelRule {
                label: "popular".to_string(),
                condition: Box::new(|metrics| {
                    let min_views_for_age = if metrics.days_since_creation <= 7 {
                        50
                    } else if metrics.days_since_creation <= 30 {
                        200
                    } else {
                        500
                    };
                    metrics.total_views >= min_views_for_age
                }),
                reason: "Store has high view count relative to age".to_string(),
            },
            LabelRule {
                label: "loyal_customers".to_string(),
                condition: Box::new(|metrics| {
                    metrics.return_customer_rate > 0.3 && metrics.total_orders >= 20
                }),
                reason: "Store has return customer rate > 30% with at least 20 orders".to_string(),
            },
            LabelRule {
                label: "verified".to_string(),
                condition: Box::new(|metrics| {
                    metrics.total_orders >= 50
                        && metrics.avg_rating.unwrap_or(0.0) >= 4.0
                        && metrics.days_since_creation >= 30
                }),
                reason: "Store meets verification criteria (50+ orders, 4.0+ rating, 30+ days)"
                    .to_string(),
            },
            LabelRule {
                label: "open".to_string(),
                condition: Box::new(|metrics| metrics.is_open),
                reason: "Store is currently open based on store hours settings".to_string(),
            },
        ]
    }

    /// Check if a label is already assigned to a store
    async fn has_label_assigned(&self, store_id: Uuid, label: &str) -> Result<bool, AppError> {
        let result = sqlx::query!(
            r#"
            SELECT COUNT(*) as count
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE sl.store_id = $1 AND l.label_text = $2 AND sl.is_active = true
            "#,
            store_id,
            label
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(result.count.unwrap_or(0) > 0)
    }

    /// Determine which labels to remove based on performance
    async fn determine_labels_to_remove(
        &self,
        store_id: Uuid,
        metrics: &StoreMetrics,
    ) -> Result<Vec<String>, AppError> {
        let mut labels_to_remove = Vec::new();

        // Get all currently assigned automatic labels
        let assigned_labels = sqlx::query!(
            r#"
            SELECT l.label_text, sl.assigned_at
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE sl.store_id = $1 AND sl.assignment_type = 'automatic' AND sl.is_active = true
            "#,
            store_id
        )
        .fetch_all(&self.pool)
        .await?;

        for label_row in assigned_labels {
            let label = label_row.label_text;
            let assigned_at = label_row.assigned_at;

            // Check if label should be removed based on current metrics
            let should_remove = match label.as_str() {
                "new_vendor" => metrics.days_since_creation > 30,
                "top_rated" => {
                    metrics.avg_rating.unwrap_or(0.0) < 4.5 || metrics.total_ratings < 10
                }
                "fast_response" => metrics.avg_response_time_hours.unwrap_or(0.0) > 2.0,
                "trending" => metrics.view_growth_rate <= 0.2 && metrics.order_growth_rate <= 0.15,
                "high_conversion" => metrics.conversion_rate <= 0.05,
                "popular" => {
                    let min_views_for_age = if metrics.days_since_creation <= 7 {
                        50
                    } else if metrics.days_since_creation <= 30 {
                        200
                    } else {
                        500
                    };
                    metrics.total_views < min_views_for_age
                }
                "loyal_customers" => {
                    metrics.return_customer_rate <= 0.3 || metrics.total_orders < 20
                }
                "verified" => metrics.total_orders < 50 || metrics.avg_rating.unwrap_or(0.0) < 4.0,
                "open" => !metrics.is_open, // Remove "open" label when store is closed
                _ => false,
            };

            // Also check label performance if it's been assigned for more than 14 days
            let days_since_assignment = assigned_at
                .map(|at| (Utc::now() - at).num_seconds() / 86400)
                .unwrap_or(0);
            if days_since_assignment >= 14 {
                let is_underperforming = self.is_label_underperforming(store_id, &label).await?;
                if should_remove || is_underperforming {
                    labels_to_remove.push(label);
                }
            } else if should_remove {
                labels_to_remove.push(label);
            }
        }

        Ok(labels_to_remove)
    }

    /// Check if a label is underperforming
    async fn is_label_underperforming(
        &self,
        store_id: Uuid,
        label: &str,
    ) -> Result<bool, AppError> {
        let performance = sqlx::query!(
            r#"
            SELECT lp.label_effectiveness_score
            FROM label_performance lp
            JOIN labels l ON lp.label_id = l.id
            WHERE lp.store_id = $1 AND l.label_text = $2
            "#,
            store_id,
            label
        )
        .fetch_optional(&self.pool)
        .await?;

        match performance {
            Some(perf) => {
                let effectiveness_score = perf
                    .label_effectiveness_score
                    .and_then(|score| score.to_f64())
                    .unwrap_or(0.0);
                Ok(effectiveness_score < 0.3) // Threshold for underperformance
            }
            None => Ok(false), // No performance data available
        }
    }

    /// Assign an automatic label to a store
    async fn assign_automatic_label(&self, store_id: Uuid, label: &str) -> Result<(), AppError> {
        // Get label ID
        let label_id = self.get_label_id(label).await?;

        // Use LabelService to assign with 'automatic' type directly
        // This prevents the bug where automatic labels were set to 'manual' first
        self.label_service
            .assign_label_to_store_with_type_and_sync(
                store_id,
                label_id,
                None, // NULL for automatic assignments
                "automatic",
            )
            .await?;

        // Initialize label performance tracking
        self.interaction_service
            .update_label_performance(store_id, label_id)
            .await?;

        Ok(())
    }

    /// Remove an automatic label from a store
    async fn remove_automatic_label(&self, store_id: Uuid, label: &str) -> Result<(), AppError> {
        let label_id = self.get_label_id(label).await?;

        // Only remove if it's an automatic assignment
        let is_automatic = sqlx::query_scalar!(
            "SELECT assignment_type = 'automatic' FROM store_labels WHERE store_id = $1 AND label_id = $2 AND is_active = true",
            store_id,
            label_id
        )
        .fetch_optional(&self.pool)
        .await?;

        if let Some(Some(true)) = is_automatic {
            // Use LabelService for removal with Typesense sync
            self.label_service
                .remove_store_label_with_sync(store_id, label_id)
                .await?;
        }

        Ok(())
    }

    /// Get label ID by label text
    async fn get_label_id(&self, label: &str) -> Result<i32, AppError> {
        // Try to get existing label first
        if let Some(existing_label) = self.label_service.get_label_by_text(label).await? {
            return Ok(existing_label.id);
        }

        // Create label if it doesn't exist
        let new_label = self.label_service.create_label(label).await?;
        Ok(new_label.id)
    }

    /// Get all active stores
    pub async fn get_active_stores(&self) -> Result<Vec<Uuid>, AppError> {
        self.interaction_service.get_active_stores().await
    }

    /// Update store performance metrics
    pub async fn update_store_performance_metrics(&self, store_id: Uuid) -> Result<(), AppError> {
        let today = chrono::Utc::now().date_naive();
        self.interaction_service
            .update_store_performance_metrics(store_id, today)
            .await
    }

    /// Get keyword assignment statistics
    pub async fn get_keyword_assignment_stats(&self) -> Result<HashMap<String, i32>, AppError> {
        let stats = sqlx::query!(
            r#"
            SELECT l.label_text, COUNT(*) as assignment_count
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE sl.is_active = true AND sl.assignment_type = 'automatic'
            GROUP BY l.label_text
            ORDER BY assignment_count DESC
            "#
        )
        .fetch_all(&self.pool)
        .await?;

        let mut result = HashMap::new();
        for stat in stats {
            result.insert(stat.label_text, stat.assignment_count.unwrap_or(0) as i32);
        }

        Ok(result)
    }
}
