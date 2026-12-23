use crate::errors::AppError;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

pub struct EscrowService;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EscrowHolding {
    pub id: Uuid,
    pub order_id: Uuid,
    pub buyer_id: Uuid,
    pub seller_id: Uuid,
    pub amount: f64,
    pub release_type: String,
    pub release_date: Option<DateTime<Utc>>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub released_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct CreateEscrowData {
    pub order_id: Uuid,
    pub buyer_id: Uuid,
    pub seller_id: Uuid,
    pub amount: f64,
    pub release_type: String, // "instant", "on_delivery", "custom_date"
    pub release_date: Option<DateTime<Utc>>,
}

impl EscrowService {
    /// Create an escrow holding
    pub async fn create_escrow(
        tx: &mut Transaction<'_, Postgres>,
        data: CreateEscrowData,
    ) -> Result<EscrowHolding, AppError> {
        // Validate release_type
        if data.release_type != "instant"
            && data.release_type != "on_delivery"
            && data.release_type != "custom_date"
        {
            return Err(AppError::BadRequestError(
                "Invalid escrow_release_type. Must be 'instant', 'on_delivery', or 'custom_date'"
                    .to_string(),
            ));
        }

        // Validate release_date is provided for custom_date
        if data.release_type == "custom_date" && data.release_date.is_none() {
            return Err(AppError::BadRequestError(
                "escrow_release_date is required when escrow_release_type is 'custom_date'"
                    .to_string(),
            ));
        }

        // Validate release_date is in the future for custom_date
        if let Some(release_date) = data.release_date {
            if release_date <= Utc::now() {
                return Err(AppError::BadRequestError(
                    "escrow_release_date must be in the future".to_string(),
                ));
            }
        }

        let escrow_id = Uuid::new_v4();
        let status = if data.release_type == "instant" {
            "released" // Instant releases are marked as released immediately
        } else {
            "pending"
        };

        let released_at = if data.release_type == "instant" {
            Some(Utc::now())
        } else {
            None
        };

        let escrow = sqlx::query_as::<_, EscrowHolding>(
            r#"
            INSERT INTO escrow_holdings (
                id,
                order_id,
                buyer_id,
                seller_id,
                amount,
                release_type,
                release_date,
                status,
                released_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING id, order_id, buyer_id, seller_id, amount, release_type,
                      release_date, status, created_at, updated_at, released_at
            "#,
        )
        .bind(escrow_id)
        .bind(data.order_id)
        .bind(data.buyer_id)
        .bind(data.seller_id)
        .bind(data.amount)
        .bind(&data.release_type)
        .bind(data.release_date)
        .bind(&status)
        .bind(released_at)
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| AppError::InternalServerError(format!("Failed to create escrow: {}", e)))?;

        Ok(escrow)
    }

    /// Release escrow funds to seller
    /// Returns the released escrow and the seller's new balance
    pub async fn release_escrow(
        tx: &mut Transaction<'_, Postgres>,
        escrow_id: Uuid,
    ) -> Result<(EscrowHolding, f64), AppError> {
        // Check escrow exists and is pending
        let escrow = sqlx::query_as::<_, EscrowHolding>(
            r#"
            SELECT id, order_id, buyer_id, seller_id, amount, release_type,
                   release_date, status, created_at, updated_at, released_at
            FROM escrow_holdings
            WHERE id = $1 AND status = 'pending'
            FOR UPDATE
            "#,
        )
        .bind(escrow_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|e| AppError::InternalServerError(format!("Failed to fetch escrow: {}", e)))?;

        let escrow = match escrow {
            Some(e) => e,
            None => {
                return Err(AppError::NotFoundError(
                    "Escrow not found or already released".to_string(),
                ));
            }
        };

        // Update escrow status to released
        let released_escrow = sqlx::query_as::<_, EscrowHolding>(
            r#"
            UPDATE escrow_holdings
            SET status = 'released', released_at = NOW(), updated_at = NOW()
            WHERE id = $1
            RETURNING id, order_id, buyer_id, seller_id, amount, release_type,
                      release_date, status, created_at, updated_at, released_at
            "#,
        )
        .bind(escrow_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| AppError::InternalServerError(format!("Failed to release escrow: {}", e)))?;

        // Credit seller wallet and get new balance
        let new_balance_result = sqlx::query_scalar::<_, f64>(
            r#"
            UPDATE wallets
            SET balance = balance + $1, updated_at = NOW()
            WHERE user_id = $2
            RETURNING balance
            "#,
        )
        .bind(escrow.amount)
        .bind(escrow.seller_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| {
            AppError::InternalServerError(format!("Failed to credit seller wallet: {}", e))
        })?;

        let new_balance = new_balance_result;

        // Record seller transaction (credit)
        sqlx::query!(
            r#"
            INSERT INTO wallet_transactions (
                user_id, type, amount, status, reference, metadata, source
            )
            VALUES ($1, 'credit', $2, 'success', $3, $4, 'escrow_release')
            "#,
            escrow.seller_id,
            escrow.amount,
            escrow_id.to_string(),
            serde_json::json!({
                "escrow_id": escrow_id.to_string(),
                "order_id": escrow.order_id.to_string(),
                "buyer_id": escrow.buyer_id.to_string(),
                "transaction_type": "escrow_release"
            })
        )
        .execute(&mut **tx)
        .await
        .map_err(|e| {
            AppError::InternalServerError(format!("Failed to record transaction: {}", e))
        })?;

        // Return released escrow with new balance
        Ok((released_escrow, new_balance))
    }

    /// Get escrow by order_id
    pub async fn get_escrow_by_order_id(
        pool: &PgPool,
        order_id: Uuid,
    ) -> Result<Option<EscrowHolding>, AppError> {
        let escrow = sqlx::query_as::<_, EscrowHolding>(
            r#"
            SELECT id, order_id, buyer_id, seller_id, amount, release_type,
                   release_date, status, created_at, updated_at, released_at
            FROM escrow_holdings
            WHERE order_id = $1
            "#,
        )
        .bind(order_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| AppError::InternalServerError(format!("Failed to fetch escrow: {}", e)))?;

        Ok(escrow)
    }

    /// Get pending escrows that need to be released (for custom_date releases)
    pub async fn get_pending_custom_date_escrows(
        pool: &PgPool,
    ) -> Result<Vec<EscrowHolding>, AppError> {
        let escrows = sqlx::query_as::<_, EscrowHolding>(
            r#"
            SELECT id, order_id, buyer_id, seller_id, amount, release_type,
                   release_date, status, created_at, updated_at, released_at
            FROM escrow_holdings
            WHERE release_type = 'custom_date'
              AND status = 'pending'
              AND release_date <= NOW()
            ORDER BY release_date ASC
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(|e| {
            AppError::InternalServerError(format!("Failed to fetch pending escrows: {}", e))
        })?;

        Ok(escrows)
    }

    /// Get pending escrows for on_delivery release
    pub async fn get_pending_on_delivery_escrows_by_order(
        pool: &PgPool,
        order_id: Uuid,
    ) -> Result<Option<EscrowHolding>, AppError> {
        let escrow = sqlx::query_as::<_, EscrowHolding>(
            r#"
            SELECT id, order_id, buyer_id, seller_id, amount, release_type,
                   release_date, status, created_at, updated_at, released_at
            FROM escrow_holdings
            WHERE order_id = $1
              AND release_type = 'on_delivery'
              AND status = 'pending'
            "#,
        )
        .bind(order_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| AppError::InternalServerError(format!("Failed to fetch escrow: {}", e)))?;

        Ok(escrow)
    }

    /// Mark escrow as disputed
    pub async fn dispute_escrow(pool: &PgPool, escrow_id: Uuid) -> Result<(), AppError> {
        sqlx::query!(
            r#"
            UPDATE escrow_holdings
            SET status = 'disputed', updated_at = NOW()
            WHERE id = $1 AND status = 'pending'
            "#,
            escrow_id
        )
        .execute(pool)
        .await
        .map_err(|e| AppError::InternalServerError(format!("Failed to dispute escrow: {}", e)))?;

        Ok(())
    }
}
