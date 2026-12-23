//! `PgStellarPayoutEnvelopeStore`: the signed transaction behind each Stellar payout.

use async_trait::async_trait;
use kudicall_common::IdempotencyKey;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    EnvelopeClaim, PayoutEnvelopeStatus, StellarPayoutEnvelopeStore, StoredPayoutEnvelope,
};
use kudicall_domain::wallet::value_object::StellarTxHash;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`StellarPayoutEnvelopeStore`].
pub struct PgStellarPayoutEnvelopeStore {
    pool: PgPool,
}

impl PgStellarPayoutEnvelopeStore {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn parse_status(raw: &str) -> Result<PayoutEnvelopeStatus, DomainError> {
    PayoutEnvelopeStatus::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown stellar payout status `{raw}`")))
}

#[async_trait]
impl StellarPayoutEnvelopeStore for PgStellarPayoutEnvelopeStore {
    async fn find(&self, key: IdempotencyKey) -> Result<Option<StoredPayoutEnvelope>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT tx_hash, envelope_xdr, sequence, max_time, status, failure
            FROM stellar_payouts
            WHERE idempotency_key = $1
            "#,
            key.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            Ok(StoredPayoutEnvelope {
                idempotency_key: key,
                tx_hash: StellarTxHash::parse(&row.tx_hash)?,
                envelope_xdr: row.envelope_xdr,
                sequence: row.sequence,
                max_time: row.max_time,
                status: parse_status(&row.status)?,
                failure: row.failure,
            })
        })
        .transpose()
    }

    async fn insert(&self, envelope: &StoredPayoutEnvelope) -> Result<EnvelopeClaim, DomainError> {
        // `DO NOTHING` + rows_affected, not a SELECT first: two callers racing to
        // build for the same key cannot both be told "inserted".
        let inserted = sqlx::query!(
            r#"
            INSERT INTO stellar_payouts
                (idempotency_key, tx_hash, envelope_xdr, sequence, max_time, status, failure)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (idempotency_key) DO NOTHING
            "#,
            envelope.idempotency_key.as_uuid(),
            envelope.tx_hash.as_str(),
            envelope.envelope_xdr,
            envelope.sequence,
            envelope.max_time,
            envelope.status.as_str(),
            envelope.failure,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(if inserted.rows_affected() == 1 {
            EnvelopeClaim::Inserted
        } else {
            EnvelopeClaim::AlreadyExists
        })
    }

    async fn update(
        &self,
        key: IdempotencyKey,
        status: PayoutEnvelopeStatus,
        failure: Option<&str>,
    ) -> Result<(), DomainError> {
        // A final status is never overwritten by a different one. Settling twice
        // with the same answer is allowed and changes nothing; "settled" turning into
        // "failed", or the reverse, is a bug somewhere and must not be written.
        let updated = sqlx::query!(
            r#"
            UPDATE stellar_payouts
            SET status = $2, failure = $3, updated_at = now()
            WHERE idempotency_key = $1
              AND (status IN ('built', 'submitted') OR status = $2)
            "#,
            key.as_uuid(),
            status.as_str(),
            failure,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if updated.rows_affected() == 1 {
            Ok(())
        } else {
            Err(DomainError::InvalidStatusTransition)
        }
    }

    async fn highest_unresolved_sequence(&self) -> Result<Option<i64>, DomainError> {
        sqlx::query_scalar!(
            "SELECT max(sequence) FROM stellar_payouts WHERE status IN ('built', 'submitted')"
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};

    const HASH_A: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";
    const HASH_B: &str = "aa89e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

    fn at() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).unwrap()
    }

    fn envelope(key: IdempotencyKey, hash: &str, sequence: i64) -> StoredPayoutEnvelope {
        StoredPayoutEnvelope {
            idempotency_key: key,
            tx_hash: StellarTxHash::parse(hash).unwrap(),
            envelope_xdr: "AAAA".to_string(),
            sequence,
            max_time: at(),
            status: PayoutEnvelopeStatus::Built,
            failure: None,
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_stored_envelope_is_read_back_exactly(pool: PgPool) {
        let store = PgStellarPayoutEnvelopeStore::new(pool);
        let key = IdempotencyKey::generate();

        assert_eq!(store.find(key).await.unwrap(), None);
        let claim = store.insert(&envelope(key, HASH_A, 7)).await.unwrap();

        assert_eq!(claim, EnvelopeClaim::Inserted);
        assert_eq!(
            store.find(key).await.unwrap(),
            Some(envelope(key, HASH_A, 7))
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_second_envelope_for_the_same_key_is_refused_and_the_first_is_kept(pool: PgPool) {
        // The whole point of the table: one transaction per withdrawal, ever.
        let store = PgStellarPayoutEnvelopeStore::new(pool);
        let key = IdempotencyKey::generate();
        store.insert(&envelope(key, HASH_A, 7)).await.unwrap();

        let second = store.insert(&envelope(key, HASH_B, 8)).await.unwrap();

        assert_eq!(second, EnvelopeClaim::AlreadyExists);
        assert_eq!(
            store.find(key).await.unwrap().unwrap().tx_hash.as_str(),
            HASH_A,
            "the original transaction is untouched"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn status_moves_forward_and_a_final_answer_never_changes(pool: PgPool) {
        let store = PgStellarPayoutEnvelopeStore::new(pool);
        let key = IdempotencyKey::generate();
        store.insert(&envelope(key, HASH_A, 7)).await.unwrap();

        store
            .update(key, PayoutEnvelopeStatus::Submitted, None)
            .await
            .unwrap();
        store
            .update(key, PayoutEnvelopeStatus::Settled, None)
            .await
            .unwrap();
        // The same answer again is fine.
        store
            .update(key, PayoutEnvelopeStatus::Settled, None)
            .await
            .unwrap();

        // A different final answer is not.
        let flipped = store
            .update(key, PayoutEnvelopeStatus::Failed, Some("nope"))
            .await;
        assert_eq!(flipped, Err(DomainError::InvalidStatusTransition));
        assert_eq!(
            store.find(key).await.unwrap().unwrap().status,
            PayoutEnvelopeStatus::Settled
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_failure_must_say_why_and_only_a_failure_may(pool: PgPool) {
        let store = PgStellarPayoutEnvelopeStore::new(pool);
        let key = IdempotencyKey::generate();
        store.insert(&envelope(key, HASH_A, 7)).await.unwrap();

        assert!(store
            .update(key, PayoutEnvelopeStatus::Failed, None)
            .await
            .is_err());
        assert!(store
            .update(key, PayoutEnvelopeStatus::Submitted, Some("why"))
            .await
            .is_err());
        store
            .update(key, PayoutEnvelopeStatus::Failed, Some("expired"))
            .await
            .unwrap();
        assert_eq!(
            store.find(key).await.unwrap().unwrap().failure.as_deref(),
            Some("expired")
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_next_sequence_follows_only_unresolved_envelopes(pool: PgPool) {
        let store = PgStellarPayoutEnvelopeStore::new(pool);
        assert_eq!(store.highest_unresolved_sequence().await.unwrap(), None);

        let (a, b) = (IdempotencyKey::generate(), IdempotencyKey::generate());
        store.insert(&envelope(a, HASH_A, 7)).await.unwrap();
        store.insert(&envelope(b, HASH_B, 8)).await.unwrap();
        assert_eq!(store.highest_unresolved_sequence().await.unwrap(), Some(8));

        // Resolving the highest hands the position back to the one below.
        store
            .update(b, PayoutEnvelopeStatus::Settled, None)
            .await
            .unwrap();
        assert_eq!(store.highest_unresolved_sequence().await.unwrap(), Some(7));
        store
            .update(a, PayoutEnvelopeStatus::Settled, None)
            .await
            .unwrap();
        assert_eq!(store.highest_unresolved_sequence().await.unwrap(), None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn two_envelopes_cannot_share_a_transaction_hash(pool: PgPool) {
        let store = PgStellarPayoutEnvelopeStore::new(pool);
        store
            .insert(&envelope(IdempotencyKey::generate(), HASH_A, 7))
            .await
            .unwrap();

        let duplicate = store
            .insert(&envelope(IdempotencyKey::generate(), HASH_A, 8))
            .await;

        assert!(
            duplicate.is_err(),
            "one payment under two keys would be two payouts"
        );
    }
}
