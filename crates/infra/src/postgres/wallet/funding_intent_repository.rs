//! `PgFundingIntentRepository`: what a user asked to pay, recorded before they
//! paid it (P7-11).

use async_trait::async_trait;
use kudicall_common::{Money, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{FundingIntent, FundingIntentStatus};
use kudicall_domain::wallet::port::FundingIntentRepository;
use sqlx::PgPool;

use crate::postgres::map_sqlx;
use crate::postgres::wallet::parse_currency;

/// The `funding_intent_status` Postgres enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "funding_intent_status", rename_all = "snake_case")]
pub(super) enum DbFundingIntentStatus {
    Pending,
    Fulfilled,
    Abandoned,
}

impl From<FundingIntentStatus> for DbFundingIntentStatus {
    fn from(status: FundingIntentStatus) -> Self {
        match status {
            FundingIntentStatus::Pending => DbFundingIntentStatus::Pending,
            FundingIntentStatus::Fulfilled => DbFundingIntentStatus::Fulfilled,
            FundingIntentStatus::Abandoned => DbFundingIntentStatus::Abandoned,
        }
    }
}

impl From<DbFundingIntentStatus> for FundingIntentStatus {
    fn from(status: DbFundingIntentStatus) -> Self {
        match status {
            DbFundingIntentStatus::Pending => FundingIntentStatus::Pending,
            DbFundingIntentStatus::Fulfilled => FundingIntentStatus::Fulfilled,
            DbFundingIntentStatus::Abandoned => FundingIntentStatus::Abandoned,
        }
    }
}

/// Postgres-backed [`FundingIntentRepository`].
pub struct PgFundingIntentRepository {
    pool: PgPool,
}

impl PgFundingIntentRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FundingIntentRepository for PgFundingIntentRepository {
    async fn create(&self, intent: &FundingIntent) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO funding_intents
                (reference, user_id, amount, currency, status, created_at, expires_at, fulfilled_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            intent.reference(),
            intent.user_id().as_uuid(),
            intent.amount().amount(),
            intent.amount().currency().code(),
            DbFundingIntentStatus::from(intent.status()) as DbFundingIntentStatus,
            intent.created_at(),
            intent.expires_at(),
            intent.fulfilled_at(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_by_reference(
        &self,
        reference: &str,
    ) -> Result<Option<FundingIntent>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT reference, user_id, amount, currency,
                   status AS "status: DbFundingIntentStatus",
                   created_at, expires_at, fulfilled_at
            FROM funding_intents
            WHERE reference = $1
            "#,
            reference
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            let currency = parse_currency(&row.currency)?;
            FundingIntent::from_stored(
                row.reference,
                UserId::from_uuid(row.user_id),
                Money::new(row.amount, currency)?,
                row.status.into(),
                row.created_at,
                row.expires_at,
                row.fulfilled_at,
            )
        })
        .transpose()
    }

    async fn save(&self, intent: &FundingIntent) -> Result<(), DomainError> {
        // `WHERE status = 'pending'` is the concurrency guard: two deliveries
        // racing to fulfil one intent cannot both win, and the loser finds out
        // rather than quietly overwriting the winner.
        let updated = sqlx::query!(
            r#"
            UPDATE funding_intents
            SET status = $2, fulfilled_at = $3
            WHERE reference = $1 AND status = 'pending'::funding_intent_status
            "#,
            intent.reference(),
            DbFundingIntentStatus::from(intent.status()) as DbFundingIntentStatus,
            intent.fulfilled_at(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::InvalidStatusTransition);
        }
        Ok(())
    }
}
