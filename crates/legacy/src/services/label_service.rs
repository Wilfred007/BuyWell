use crate::errors::AppError;
use crate::services::typesense_service::TypesenseService;
use chrono::{DateTime, Utc};
use num_traits::ToPrimitive;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tracing::{info, warn};
use uuid::Uuid;

#[derive(Clone)]
pub struct LabelService {
    pool: PgPool,
    typesense_service: Option<TypesenseService>,
}

#[derive(Debug, Serialize)]
pub struct LabelUsageStats {
    pub label_id: i32,
    pub label_text: String,
    pub total_assignments: u32,
    pub manual_assignments: u32,
    pub automatic_assignments: u32,
    pub last_assigned_at: Option<DateTime<Utc>>,
}

#[derive(Debug)]
pub struct BulkAssignmentResult {
    pub successful_assignments: Vec<i32>,
    pub failed_assignments: Vec<(i32, String)>,
}

#[derive(Debug, Serialize)]
pub struct LabelPerformanceSummary {
    pub label_id: i32,
    pub label_text: String,
    pub total_stores: u32,
    pub avg_effectiveness_score: Option<f64>,
    pub total_views: u32,
    pub total_conversions: u32,
    pub total_revenue: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Label {
    pub id: i32,
    pub label_text: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoreLabel {
    pub store_id: Uuid,
    pub label_id: i32,
    pub label_text: String,
    pub assignment_type: String,
    pub assigned_by: Option<Uuid>,
    pub assigned_at: DateTime<Utc>,
    pub is_active: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LabelAssignmentRequest {
    pub label_ids: Vec<i32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateLabelRequest {
    pub label_text: String,
}

impl LabelService {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            typesense_service: None,
        }
    }

    pub fn new_with_typesense(pool: PgPool, typesense_service: TypesenseService) -> Self {
        Self {
            pool,
            typesense_service: Some(typesense_service),
        }
    }

    /// Create a new label
    pub async fn create_label(&self, label_text: &str) -> Result<Label, AppError> {
        let label = sqlx::query!(
            r#"
            INSERT INTO labels (label_text)
            VALUES ($1)
            ON CONFLICT (label_text) DO UPDATE SET updated_at = NOW()
            RETURNING id, label_text, created_at, updated_at
            "#,
            label_text
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(Label {
            id: label.id,
            label_text: label.label_text,
            created_at: label.created_at,
            updated_at: label.updated_at,
        })
    }

    /// Get all labels
    pub async fn get_all_labels(&self) -> Result<Vec<Label>, AppError> {
        let labels = sqlx::query!(
            "SELECT id, label_text, created_at, updated_at FROM labels ORDER BY label_text"
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(labels
            .into_iter()
            .map(|l| Label {
                id: l.id,
                label_text: l.label_text,
                created_at: l.created_at,
                updated_at: l.updated_at,
            })
            .collect())
    }

    /// Get label by ID
    pub async fn get_label_by_id(&self, label_id: i32) -> Result<Option<Label>, AppError> {
        let label = sqlx::query!(
            "SELECT id, label_text, created_at, updated_at FROM labels WHERE id = $1",
            label_id
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(label.map(|l| Label {
            id: l.id,
            label_text: l.label_text,
            created_at: l.created_at,
            updated_at: l.updated_at,
        }))
    }

    /// Get label by text
    pub async fn get_label_by_text(&self, label_text: &str) -> Result<Option<Label>, AppError> {
        let label = sqlx::query!(
            "SELECT id, label_text, created_at, updated_at FROM labels WHERE label_text = $1",
            label_text
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(label.map(|l| Label {
            id: l.id,
            label_text: l.label_text,
            created_at: l.created_at,
            updated_at: l.updated_at,
        }))
    }

    /// Assign label to store (manual assignment)
    pub async fn assign_label_to_store(
        &self,
        store_id: Uuid,
        label_id: i32,
        assigned_by: Uuid,
    ) -> Result<(), AppError> {
        self.assign_label_to_store_with_type(store_id, label_id, Some(assigned_by), "manual")
            .await
    }

    /// Assign label to store with specified assignment type
    /// This method prevents automatic assignments from overwriting manual ones
    pub async fn assign_label_to_store_with_type(
        &self,
        store_id: Uuid,
        label_id: i32,
        assigned_by: Option<Uuid>,
        assignment_type: &str,
    ) -> Result<(), AppError> {
        // Validate assignment_type
        if assignment_type != "manual" && assignment_type != "automatic" {
            return Err(AppError::ValidationError(
                "Assignment type must be 'manual' or 'automatic'".to_string(),
            ));
        }

        // Check if label exists
        let label = self.get_label_by_id(label_id).await?;
        if label.is_none() {
            return Err(AppError::NotFoundError("Label not found".to_string()));
        }

        // Check if store exists
        let store_exists = sqlx::query!("SELECT id FROM stores WHERE id = $1", store_id)
            .fetch_optional(&self.pool)
            .await?;

        if store_exists.is_none() {
            return Err(AppError::NotFoundError("Store not found".to_string()));
        }

        // For automatic assignments, don't overwrite existing manual assignments
        // For manual assignments, always update (manual takes precedence)
        if assignment_type == "automatic" {
            sqlx::query!(
                r#"
                INSERT INTO store_labels (store_id, label_id, assignment_type, assigned_by, is_active)
                VALUES ($1, $2, $3, $4, true)
                ON CONFLICT (store_id, label_id) 
                DO UPDATE SET 
                    assignment_type = CASE 
                        WHEN store_labels.assignment_type = 'manual' THEN 'manual'
                        ELSE $3
                    END,
                    assigned_by = CASE 
                        WHEN store_labels.assignment_type = 'manual' THEN store_labels.assigned_by
                        ELSE $4
                    END,
                    is_active = true,
                    assigned_at = COALESCE(store_labels.assigned_at, NOW()),
                    updated_at = NOW()
                "#,
                store_id,
                label_id,
                assignment_type,
                assigned_by
            )
            .execute(&self.pool)
            .await?;
        } else {
            // Manual assignment - always update
            sqlx::query!(
                r#"
                INSERT INTO store_labels (store_id, label_id, assignment_type, assigned_by, is_active)
                VALUES ($1, $2, $3, $4, true)
                ON CONFLICT (store_id, label_id) 
                DO UPDATE SET 
                    assignment_type = $3,
                    assigned_by = $4,
                    is_active = true,
                    assigned_at = NOW(),
                    updated_at = NOW()
                "#,
                store_id,
                label_id,
                assignment_type,
                assigned_by
            )
            .execute(&self.pool)
            .await?;
        }

        info!(
            "Assigned label {} to store {} with type {}",
            label_id, store_id, assignment_type
        );
        Ok(())
    }

    /// Get all labels assigned to a store
    pub async fn get_store_labels(&self, store_id: Uuid) -> Result<Vec<StoreLabel>, AppError> {
        let labels = sqlx::query!(
            r#"
            SELECT 
                sl.store_id,
                sl.label_id,
                l.label_text,
                sl.assignment_type,
                sl.assigned_by,
                sl.assigned_at,
                sl.is_active
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE sl.store_id = $1 AND sl.is_active = true
            ORDER BY sl.assigned_at DESC
            "#,
            store_id
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(labels
            .into_iter()
            .map(|l| StoreLabel {
                store_id: l.store_id,
                label_id: l.label_id,
                label_text: l.label_text,
                assignment_type: l.assignment_type,
                assigned_by: l.assigned_by,
                assigned_at: l.assigned_at.unwrap_or_else(|| Utc::now()),
                is_active: l.is_active.unwrap_or(true),
            })
            .collect())
    }

    /// Remove label from store
    pub async fn remove_store_label(&self, store_id: Uuid, label_id: i32) -> Result<(), AppError> {
        let result = sqlx::query!(
            r#"
            UPDATE store_labels 
            SET is_active = false, updated_at = NOW()
            WHERE store_id = $1 AND label_id = $2 AND is_active = true
            "#,
            store_id,
            label_id
        )
        .execute(&self.pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(
                "Store label assignment not found".to_string(),
            ));
        }

        info!("Removed label {} from store {}", label_id, store_id);
        Ok(())
    }

    /// Get stores by label
    pub async fn get_stores_by_label(&self, label_text: &str) -> Result<Vec<Uuid>, AppError> {
        let stores = sqlx::query!(
            r#"
            SELECT DISTINCT sl.store_id
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE l.label_text = $1 AND sl.is_active = true
            "#,
            label_text
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(stores.into_iter().map(|s| s.store_id).collect())
    }

    /// Get label usage statistics
    pub async fn get_label_usage_stats(&self) -> Result<Vec<LabelUsageStats>, AppError> {
        let stats = sqlx::query!(
            r#"
            SELECT 
                l.id,
                l.label_text,
                COUNT(sl.store_id) as total_assignments,
                COUNT(CASE WHEN sl.assignment_type = 'manual' THEN 1 END) as manual_assignments,
                COUNT(CASE WHEN sl.assignment_type = 'automatic' THEN 1 END) as automatic_assignments,
                MAX(sl.assigned_at) as last_assigned_at
            FROM labels l
            LEFT JOIN store_labels sl ON l.id = sl.label_id AND sl.is_active = true
            GROUP BY l.id, l.label_text
            ORDER BY total_assignments DESC, l.label_text
            "#
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(stats
            .into_iter()
            .map(|s| LabelUsageStats {
                label_id: s.id,
                label_text: s.label_text,
                total_assignments: s.total_assignments.unwrap_or(0) as u32,
                manual_assignments: s.manual_assignments.unwrap_or(0) as u32,
                automatic_assignments: s.automatic_assignments.unwrap_or(0) as u32,
                last_assigned_at: s.last_assigned_at,
            })
            .collect())
    }

    /// Search labels by text
    pub async fn search_labels(
        &self,
        search_term: &str,
        limit: Option<i32>,
    ) -> Result<Vec<Label>, AppError> {
        let limit = limit.unwrap_or(50) as i64;

        let labels = sqlx::query!(
            r#"
            SELECT id, label_text, created_at, updated_at 
            FROM labels 
            WHERE label_text ILIKE $1
            ORDER BY 
                CASE WHEN label_text = $2 THEN 1 ELSE 2 END,
                LENGTH(label_text),
                label_text
            LIMIT $3
            "#,
            format!("%{}%", search_term),
            search_term,
            limit
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(labels
            .into_iter()
            .map(|l| Label {
                id: l.id,
                label_text: l.label_text,
                created_at: l.created_at,
                updated_at: l.updated_at,
            })
            .collect())
    }

    /// Bulk assign labels to store
    pub async fn bulk_assign_labels_to_store(
        &self,
        store_id: Uuid,
        label_ids: Vec<i32>,
        assigned_by: Uuid,
    ) -> Result<BulkAssignmentResult, AppError> {
        let mut successful_assignments = Vec::new();
        let mut failed_assignments = Vec::new();

        for label_id in label_ids {
            match self
                .assign_label_to_store(store_id, label_id, assigned_by)
                .await
            {
                Ok(_) => successful_assignments.push(label_id),
                Err(e) => {
                    warn!(
                        "Failed to assign label {} to store {}: {}",
                        label_id, store_id, e
                    );
                    failed_assignments.push((label_id, e.to_string()));
                }
            }
        }

        Ok(BulkAssignmentResult {
            successful_assignments,
            failed_assignments,
        })
    }

    /// Get label performance summary
    pub async fn get_label_performance_summary(
        &self,
        label_id: i32,
    ) -> Result<Option<LabelPerformanceSummary>, AppError> {
        let summary = sqlx::query!(
            r#"
            SELECT 
                l.label_text,
                COUNT(DISTINCT sl.store_id) as total_stores,
                AVG(lp.label_effectiveness_score) as avg_effectiveness_score,
                SUM(lp.views_since_assignment) as total_views,
                SUM(lp.conversions_since_assignment) as total_conversions,
                SUM(lp.revenue_since_assignment) as total_revenue
            FROM labels l
            LEFT JOIN store_labels sl ON l.id = sl.label_id AND sl.is_active = true
            LEFT JOIN label_performance lp ON l.id = lp.label_id
            WHERE l.id = $1
            GROUP BY l.id, l.label_text
            "#,
            label_id
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(summary.map(|s| LabelPerformanceSummary {
            label_id,
            label_text: s.label_text,
            total_stores: s.total_stores.unwrap_or(0) as u32,
            avg_effectiveness_score: s.avg_effectiveness_score.map(|d| d.to_f64().unwrap_or(0.0)),
            total_views: s.total_views.unwrap_or(0) as u32,
            total_conversions: s.total_conversions.unwrap_or(0) as u32,
            total_revenue: s.total_revenue.map(|d| d.to_f64().unwrap_or(0.0)),
        }))
    }

    /// Delete a label (admin only)
    pub async fn delete_label(&self, label_id: i32) -> Result<(), AppError> {
        // Check if label is in use
        let usage_count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM store_labels WHERE label_id = $1 AND is_active = true",
            label_id
        )
        .fetch_one(&self.pool)
        .await?;

        if usage_count.unwrap_or(0) > 0 {
            return Err(AppError::ValidationError(
                "Cannot delete label that is currently assigned to stores".to_string(),
            ));
        }

        sqlx::query!("DELETE FROM labels WHERE id = $1", label_id)
            .execute(&self.pool)
            .await?;

        info!("Deleted label with ID: {}", label_id);
        Ok(())
    }

    // NEW: Sync store labels to Typesense STORES collection
    pub async fn sync_store_labels_to_typesense(&self, store_id: Uuid) -> Result<(), AppError> {
        // TODO: Implement proper store label sync to Typesense when needed
        // For now, we'll skip this since we're transitioning from keywords to labels
        info!(
            "Label sync for store {} skipped during keyword-to-label transition",
            store_id
        );
        Ok(())
    }

    // NEW: Get store labels as strings (for Typesense sync)
    pub async fn get_store_labels_as_strings(
        &self,
        store_id: Uuid,
    ) -> Result<Vec<String>, AppError> {
        let labels = sqlx::query_scalar!(
            r#"
            SELECT l.label_text
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE sl.store_id = $1 AND sl.is_active = true
            ORDER BY l.label_text
            "#,
            store_id
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(labels)
    }

    // NEW: Enhanced assign label with Typesense sync
    pub async fn assign_label_to_store_with_sync(
        &self,
        store_id: Uuid,
        label_id: i32,
        assigned_by: Uuid,
    ) -> Result<(), AppError> {
        // First do the regular assignment
        self.assign_label_to_store(store_id, label_id, assigned_by)
            .await?;

        // Then sync to Typesense
        self.sync_store_labels_to_typesense(store_id).await?;

        Ok(())
    }

    // NEW: Assign label with type and Typesense sync (for automatic assignments)
    pub async fn assign_label_to_store_with_type_and_sync(
        &self,
        store_id: Uuid,
        label_id: i32,
        assigned_by: Option<Uuid>,
        assignment_type: &str,
    ) -> Result<(), AppError> {
        // First do the assignment with the specified type
        self.assign_label_to_store_with_type(store_id, label_id, assigned_by, assignment_type)
            .await?;

        // Then sync to Typesense
        self.sync_store_labels_to_typesense(store_id).await?;

        Ok(())
    }

    // NEW: Enhanced remove label with Typesense sync
    pub async fn remove_store_label_with_sync(
        &self,
        store_id: Uuid,
        label_id: i32,
    ) -> Result<(), AppError> {
        // First do the regular removal
        self.remove_store_label(store_id, label_id).await?;

        // Then sync to Typesense
        self.sync_store_labels_to_typesense(store_id).await?;

        Ok(())
    }

    // NEW: Bulk sync all store labels to Typesense
    pub async fn bulk_sync_all_stores_to_typesense(&self) -> Result<u32, AppError> {
        if self.typesense_service.is_none() {
            return Err(AppError::ExternalServiceError(
                "TypesenseService not available".to_string(),
            ));
        }

        let store_ids = sqlx::query_scalar!(
            "SELECT DISTINCT store_id FROM store_labels WHERE is_active = true"
        )
        .fetch_all(&self.pool)
        .await?;

        let mut synced_count = 0;
        for store_id in store_ids {
            match self.sync_store_labels_to_typesense(store_id).await {
                Ok(_) => synced_count += 1,
                Err(e) => warn!("Failed to sync labels for store {}: {}", store_id, e),
            }
        }

        info!(
            "Bulk synced labels for {} stores to Typesense",
            synced_count
        );
        Ok(synced_count)
    }
}
