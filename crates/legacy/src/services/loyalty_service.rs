use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;
use anyhow::Result;

pub struct LoyaltyService {
    pool: PgPool,
}

impl LoyaltyService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn get_user_points(&self, user_id: Uuid) -> Result<i64> {
        let points = sqlx::query_scalar::<_, i64>(
            "SELECT loyalty_points FROM users WHERE id = $1"
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;
        
        Ok(points)
    }

    pub async fn use_points(&self, user_id: Uuid, points_to_use: i64) -> Result<Decimal> {
        // Simple conversion: 1 point = 1 Naira, exactly (as seen in UI: 50 points = -N50).
        // No fractional rate exists today, so this is a plain integer-to-Decimal cast,
        // not a float multiplication — money math never touches f64.
        let discount = Decimal::from(points_to_use);

        let result = sqlx::query(
            "UPDATE users SET loyalty_points = loyalty_points - $1 WHERE id = $2 AND loyalty_points >= $1"
        )
        .bind(points_to_use)
        .bind(user_id)
        .execute(&self.pool)
        .await?;

        // The WHERE clause silently matches zero rows if a concurrent request already
        // spent the points between the caller's balance read and this deduction — a
        // successful `execute()` does not mean the deduction happened.
        if result.rows_affected() == 0 {
            anyhow::bail!(
                "insufficient loyalty points for user {user_id}: requested to deduct {points_to_use}"
            );
        }

        Ok(discount)
    }
    
    pub async fn add_points(&self, user_id: Uuid, points_to_add: i64) -> Result<()> {
        sqlx::query(
            "UPDATE users SET loyalty_points = loyalty_points + $1 WHERE id = $2"
        )
        .bind(points_to_add)
        .bind(user_id)
        .execute(&self.pool)
        .await?;

        Ok(())
    }
}
