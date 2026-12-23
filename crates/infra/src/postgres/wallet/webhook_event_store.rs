//! `PgWebhookEventStore`: the audit trail of every webhook that has arrived,
//! and the cheap way to skip a redelivery (P7-11).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{PaymentProvider, WebhookClaim, WebhookEventStore};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`WebhookEventStore`].
pub struct PgWebhookEventStore {
    pool: PgPool,
}

impl PgWebhookEventStore {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl WebhookEventStore for PgWebhookEventStore {
    async fn claim(
        &self,
        provider: PaymentProvider,
        reference: &str,
        event_type: &str,
        payload: &str,
        signature_ok: bool,
        received_at: DateTime<Utc>,
    ) -> Result<WebhookClaim, DomainError> {
        // `ON CONFLICT DO NOTHING` is the claim: the insert either wins or
        // returns nothing, with no read-then-write gap for a simultaneous
        // redelivery to slip through.
        let claimed = sqlx::query_scalar!(
            r#"
            INSERT INTO webhook_events
                (id, provider, reference, event_type, payload, signature_ok, status, received_at)
            VALUES ($1, $2, $3, $4, $5::text::jsonb, $6, 'received'::webhook_status, $7)
            ON CONFLICT (provider, reference) DO NOTHING
            RETURNING id
            "#,
            uuid::Uuid::new_v4(),
            provider.as_str(),
            reference,
            event_type,
            payload,
            signature_ok,
            received_at,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(match claimed {
            Some(_) => WebhookClaim::Claimed,
            // Providers redeliver. This is routine, not a fault.
            None => WebhookClaim::AlreadySeen,
        })
    }

    async fn mark_processed(
        &self,
        provider: PaymentProvider,
        reference: &str,
        at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let updated = sqlx::query!(
            r#"
            UPDATE webhook_events
            SET status = 'processed'::webhook_status, processed_at = $3
            WHERE provider = $1 AND reference = $2
            "#,
            provider.as_str(),
            reference,
            at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::Storage(
                "no webhook event to mark processed".to_string(),
            ));
        }
        Ok(())
    }

    async fn mark_failed(
        &self,
        provider: PaymentProvider,
        reference: &str,
        error: &str,
    ) -> Result<(), DomainError> {
        // The reason is stored so a human can act on it. It is our own message,
        // never the provider's raw body — that would put a payment payload in a
        // column people read casually.
        let updated = sqlx::query!(
            r#"
            UPDATE webhook_events
            SET status = 'failed'::webhook_status, last_error = $3
            WHERE provider = $1 AND reference = $2
            "#,
            provider.as_str(),
            reference,
            error,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::Storage(
                "no webhook event to mark failed".to_string(),
            ));
        }
        Ok(())
    }
}
