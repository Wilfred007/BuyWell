//! `PgStellarFundingIntents`: funding intents allocated a Stellar memo.

use async_trait::async_trait;
use kudicall_common::{Money, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::FundingIntent;
use kudicall_domain::wallet::port::{MemoClaim, StellarFundingIntents};
use sqlx::PgPool;

use crate::postgres::map_sqlx;
use crate::postgres::wallet::funding_intent_repository::DbFundingIntentStatus;
use crate::postgres::wallet::parse_currency;

/// The unique constraint on `funding_intents.stellar_memo`.
const MEMO_CONSTRAINT: &str = "funding_intents_stellar_memo_unique";

/// Postgres-backed [`StellarFundingIntents`].
pub struct PgStellarFundingIntents {
    pool: PgPool,
}

impl PgStellarFundingIntents {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StellarFundingIntents for PgStellarFundingIntents {
    async fn create(&self, intent: &FundingIntent, memo: i64) -> Result<MemoClaim, DomainError> {
        let inserted = sqlx::query!(
            r#"
            INSERT INTO funding_intents
                (reference, user_id, amount, currency, status, created_at, expires_at,
                 fulfilled_at, stellar_memo)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            intent.reference(),
            intent.user_id().as_uuid(),
            intent.amount().amount(),
            intent.amount().currency().code(),
            DbFundingIntentStatus::from(intent.status()) as DbFundingIntentStatus,
            intent.created_at(),
            intent.expires_at(),
            intent.fulfilled_at(),
            memo,
        )
        .execute(&self.pool)
        .await;

        match inserted {
            Ok(_) => Ok(MemoClaim::Created),
            // Only a collision on the **memo** is an expected outcome. A collision
            // on the reference — or any other constraint — is a bug of ours and
            // stays an error. Matching on the constraint's name, not on "some unique
            // violation", is what keeps the two apart.
            Err(error)
                if error.as_database_error().and_then(|db| db.constraint())
                    == Some(MEMO_CONSTRAINT) =>
            {
                Ok(MemoClaim::MemoTaken)
            }
            Err(error) => Err(map_sqlx(error)),
        }
    }

    async fn find_by_memo(&self, memo: i64) -> Result<Option<FundingIntent>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT reference, user_id, amount, currency,
                   status AS "status: DbFundingIntentStatus",
                   created_at, expires_at, fulfilled_at
            FROM funding_intents
            WHERE stellar_memo = $1
            "#,
            memo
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
}
