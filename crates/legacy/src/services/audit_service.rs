use crate::{
    config::Config,
    errors::AppError,
    models::store::{
        AuditAction, AuditLogCreateRequest, AuditLogDto, AuditLogListResponse, AuditLogQuery,
        StoreAuditLog,
    },
};
use sqlx::{Pool, Postgres, Row, Transaction};
use uuid::Uuid;

pub struct AuditService {
    db: Pool<Postgres>,
    config: Config,
}

impl AuditService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    /// Create audit log entry
    pub async fn create_audit_log(
        &self,
        request: AuditLogCreateRequest,
    ) -> Result<StoreAuditLog, AppError> {
        let audit_log = sqlx::query_as::<_, StoreAuditLog>(
            r#"
            INSERT INTO store_audit_logs (
                id, store_id, user_id, action, entity_type, entity_id,
                old_values, new_values, ip_address, user_agent, metadata, created_at
            ) VALUES (
                gen_random_uuid(), $1, $2, $3, $4, $5, $6, $7, $8::inet, $9, $10, NOW()
            ) RETURNING *
            "#,
        )
        .bind(request.store_id)
        .bind(request.user_id)
        .bind(request.action)
        .bind(&request.entity_type)
        .bind(request.entity_id)
        .bind(&request.old_values)
        .bind(&request.new_values)
        .bind(&request.ip_address)
        .bind(&request.user_agent)
        .bind(&request.metadata)
        .fetch_one(&self.db)
        .await?;

        Ok(audit_log)
    }

    /// Create audit log entry within transaction
    pub async fn create_audit_log_tx(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        request: AuditLogCreateRequest,
    ) -> Result<StoreAuditLog, AppError> {
        let audit_log = sqlx::query_as::<_, StoreAuditLog>(
            r#"
            INSERT INTO store_audit_logs (
                id, store_id, user_id, action, entity_type, entity_id,
                old_values, new_values, ip_address, user_agent, metadata, created_at
            ) VALUES (
                gen_random_uuid(), $1, $2, $3, $4, $5, $6, $7, $8::inet, $9, $10, NOW()
            ) RETURNING *
            "#,
        )
        .bind(request.store_id)
        .bind(request.user_id)
        .bind(request.action)
        .bind(&request.entity_type)
        .bind(request.entity_id)
        .bind(&request.old_values)
        .bind(&request.new_values)
        .bind(&request.ip_address)
        .bind(&request.user_agent)
        .bind(&request.metadata)
        .fetch_one(&mut **tx)
        .await?;

        Ok(audit_log)
    }

    /// Get audit logs with filtering
    pub async fn get_audit_logs(
        &self,
        user_id: Uuid,
        query: AuditLogQuery,
    ) -> Result<AuditLogListResponse, AppError> {
        // Verify user has permission to view logs
        self.verify_audit_log_permission(user_id, query.store_id)
            .await?;

        let limit = query.limit.unwrap_or(50).min(100);
        let offset = query.offset.unwrap_or(0);

        // Use manual row mapping instead of query_as with tuple
        let rows = sqlx::query(
            r#"
            SELECT 
                sal.id, sal.store_id, sal.user_id, sal.action, sal.entity_type, 
                sal.entity_id, sal.old_values, sal.new_values, sal.ip_address, 
                sal.user_agent, sal.metadata, sal.created_at,
                s.name as store_name, u.first_name, u.last_name, u.phone_number
            FROM store_audit_logs sal
            JOIN stores s ON sal.store_id = s.id
            JOIN users u ON sal.user_id = u.id
            ORDER BY sal.created_at DESC
            LIMIT $1 OFFSET $2
            "#,
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.db)
        .await?;

        // Get total count
        let total_count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM store_audit_logs")
            .fetch_one(&self.db)
            .await?;

        // Convert to DTOs with manual row mapping
        let log_dtos: Vec<AuditLogDto> = rows
            .into_iter()
            .map(|row| AuditLogDto {
                id: row.get("id"),
                store_id: row.get("store_id"),
                store_name: row.get("store_name"),
                user_id: row.get("user_id"),
                user_name: format!(
                    "{} {}",
                    row.get::<String, _>("first_name"),
                    row.get::<String, _>("last_name")
                ),
                user_phone: row.get("phone_number"),
                action: {
                    let action: AuditAction = row.get("action");
                    action.as_str().to_string()
                },
                entity_type: row.get("entity_type"),
                entity_id: row.get("entity_id"),
                old_values: row.get("old_values"),
                new_values: row.get("new_values"),
                ip_address: row.get("ip_address"),
                user_agent: row.get("user_agent"),
                metadata: row.get("metadata"),
                created_at: row.get("created_at"),
            })
            .collect();

        // Record audit log access
        let log_ids: Vec<Uuid> = log_dtos.iter().map(|log| log.id).collect();
        if !log_ids.is_empty() {
            self.record_audit_log_access(user_id, query.store_id, log_ids)
                .await?;
        }

        Ok(AuditLogListResponse {
            logs: log_dtos,
            total_count,
            has_more: (offset + limit) < total_count,
        })
    }

    /// Record audit log access
    async fn record_audit_log_access(
        &self,
        user_id: Uuid,
        store_id: Option<Uuid>,
        log_ids: Vec<Uuid>,
    ) -> Result<(), AppError> {
        if let Some(store_id) = store_id {
            sqlx::query(
                r#"
                INSERT INTO audit_log_access (
                    id, user_id, store_id, log_ids, access_type, accessed_at
                ) VALUES (
                    gen_random_uuid(), $1, $2, $3, $4, NOW()
                )
                "#,
            )
            .bind(user_id)
            .bind(store_id)
            .bind(&log_ids)
            .bind("view")
            .execute(&self.db)
            .await?;
        }
        Ok(())
    }

    async fn verify_audit_log_permission(
        &self,
        user_id: Uuid,
        store_id: Option<Uuid>,
    ) -> Result<(), AppError> {
        if let Some(store_id) = store_id {
            let has_permission = sqlx::query_scalar::<_, bool>(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2
                    UNION
                    SELECT 1 FROM store_team_members stm 
                    WHERE stm.store_id = $1 AND stm.user_id = $2 AND stm.status = 'active'
                    AND (
                        (stm.permissions->>'can_view_store_logs')::boolean = true OR
                        (stm.permissions->>'can_view_product_logs')::boolean = true OR
                        (stm.permissions->>'can_view_team_logs')::boolean = true OR
                        (stm.permissions->>'can_view_system_logs')::boolean = true
                    )
                )
                "#,
            )
            .bind(store_id)
            .bind(user_id)
            .fetch_one(&self.db)
            .await?;

            if !has_permission {
                return Err(AppError::AuthorizationError(
                    "No permission to view audit logs".to_string(),
                ));
            }
        }
        Ok(())
    }
}
