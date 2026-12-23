//! `PgPinUnitOfWork` / `PgPinTx`: the Postgres implementation of the PIN
//! transaction. Every PIN decision starts with `SELECT … FOR UPDATE` on the
//! user's row, so two concurrent guesses serialise and cannot both slip under
//! the lockout threshold. The PIN columns live on `users` (the legacy schema
//! already stores the hash there).

use async_trait::async_trait;
use kudicall_common::{OtpChallengeId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    OtpChallenge, OtpCodeHash, OtpPurpose, PasswordHash, PhoneNumber, PinState, PinTx,
    PinUnitOfWork,
};
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;

/// Postgres-backed [`PinUnitOfWork`].
pub struct PgPinUnitOfWork {
    pool: PgPool,
}

impl PgPinUnitOfWork {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PinUnitOfWork for PgPinUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn PinTx>, DomainError> {
        let tx = self.pool.begin().await.map_err(map_sqlx)?;
        Ok(Box::new(PgPinTx { tx }))
    }
}

/// A live Postgres PIN transaction.
pub struct PgPinTx {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl PinTx for PgPinTx {
    async fn load_for_update(&mut self, user: UserId) -> Result<Option<PinState>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT transaction_pin_hash, pin_failed_attempts,
                   pin_locked_until, pin_reset_authorized_until
            FROM users
            WHERE id = $1
            FOR UPDATE
            "#,
            user.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        Ok(row.map(|r| PinState {
            hash: r.transaction_pin_hash.map(PasswordHash::new),
            failed_attempts: r.pin_failed_attempts,
            locked_until: r.pin_locked_until,
            reset_authorized_until: r.pin_reset_authorized_until,
        }))
    }

    async fn save(&mut self, user: UserId, state: &PinState) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE users
            SET transaction_pin_hash       = $2,
                pin_failed_attempts        = $3,
                pin_locked_until           = $4,
                pin_reset_authorized_until = $5,
                updated_at                 = now()
            WHERE id = $1
            "#,
            user.as_uuid(),
            state.hash.as_ref().map(PasswordHash::as_str),
            state.failed_attempts,
            state.locked_until,
            state.reset_authorized_until,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_challenge_for_update(
        &mut self,
        id: OtpChallengeId,
    ) -> Result<Option<OtpChallenge>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, phone_number, code_hash, purpose, expires_at,
                   attempts, max_attempts, consumed_at, created_at
            FROM otp_challenges
            WHERE id = $1
            FOR UPDATE
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let purpose = OtpPurpose::parse(&row.purpose)
            .ok_or_else(|| DomainError::Storage(format!("unknown otp purpose: {}", row.purpose)))?;
        let phone = PhoneNumber::parse(&row.phone_number)
            .map_err(|_| DomainError::Storage("invalid phone in otp_challenges".to_string()))?;
        Ok(Some(OtpChallenge {
            id: OtpChallengeId::from_uuid(row.id),
            phone,
            code_hash: OtpCodeHash::new(row.code_hash),
            purpose,
            expires_at: row.expires_at,
            attempts: row.attempts,
            max_attempts: row.max_attempts,
            consumed_at: row.consumed_at,
            created_at: row.created_at,
        }))
    }

    async fn save_challenge(&mut self, challenge: &OtpChallenge) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE otp_challenges
            SET attempts = $2, consumed_at = $3
            WHERE id = $1
            "#,
            challenge.id.as_uuid(),
            challenge.attempts,
            challenge.consumed_at,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        self.tx.commit().await.map_err(map_sqlx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use kudicall_domain::identity::User;

    async fn seed_user(pool: &PgPool) -> UserId {
        let user = User::register(
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            Utc::now(),
        );
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            user.id.as_uuid(),
            user.phone.as_str(),
        )
        .execute(pool)
        .await
        .unwrap();
        user.id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_user_with_no_pin_loads_as_unset(pool: PgPool) {
        let user = seed_user(&pool).await;
        let mut tx = PgPinUnitOfWork::new(pool).begin().await.unwrap();
        let state = tx.load_for_update(user).await.unwrap().unwrap();
        assert!(!state.is_set());
        assert_eq!(state.failed_attempts, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_unknown_user_is_none(pool: PgPool) {
        let mut tx = PgPinUnitOfWork::new(pool).begin().await.unwrap();
        assert!(tx
            .load_for_update(UserId::generate())
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn saved_state_round_trips_after_commit(pool: PgPool) {
        let user = seed_user(&pool).await;
        let uow = PgPinUnitOfWork::new(pool);
        let now = Utc::now();
        let mut want = PinState::default();
        want.set_hash(PasswordHash::new("$argon2id$v=19$abc".to_string()));
        want.register_failure(now, 5, Duration::minutes(15));
        want.authorize_reset(now, Duration::minutes(5));

        let mut tx = uow.begin().await.unwrap();
        tx.load_for_update(user).await.unwrap();
        tx.save(user, &want).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        let got = tx.load_for_update(user).await.unwrap().unwrap();
        // Postgres stores microseconds; compare at that precision.
        assert_eq!(got.hash, want.hash);
        assert_eq!(got.failed_attempts, want.failed_attempts);
        assert_eq!(
            got.reset_authorized_until.map(|t| t.timestamp_micros()),
            want.reset_authorized_until.map(|t| t.timestamp_micros())
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_dropped_transaction_rolls_back(pool: PgPool) {
        let user = seed_user(&pool).await;
        let uow = PgPinUnitOfWork::new(pool);
        let mut state = PinState::default();
        state.set_hash(PasswordHash::new("$argon2id$v=19$abc".to_string()));

        let mut tx = uow.begin().await.unwrap();
        tx.load_for_update(user).await.unwrap();
        tx.save(user, &state).await.unwrap();
        drop(tx); // never committed

        let mut tx = uow.begin().await.unwrap();
        assert!(!tx.load_for_update(user).await.unwrap().unwrap().is_set());
    }

    /// The lock is real: while one transaction holds the user row, a second
    /// `load_for_update` waits instead of reading the stale counter. Without
    /// it, N parallel guesses could all read "0 failures" and dodge the lockout.
    #[sqlx::test(migrations = "../../migrations")]
    async fn concurrent_loads_serialise_on_the_user_row(pool: PgPool) {
        let user = seed_user(&pool).await;
        let uow = std::sync::Arc::new(PgPinUnitOfWork::new(pool));

        let mut first = uow.begin().await.unwrap();
        first.load_for_update(user).await.unwrap();

        let second_uow = uow.clone();
        let second = tokio::spawn(async move {
            let mut tx = second_uow.begin().await.unwrap();
            tx.load_for_update(user).await.unwrap()
        });

        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!second.is_finished(), "second load must block on the lock");

        let mut state = PinState::default();
        state.register_failure(Utc::now(), 5, Duration::minutes(15));
        first.save(user, &state).await.unwrap();
        first.commit().await.unwrap();

        // once released, the second sees the committed counter, not the stale one
        let seen = second.await.unwrap().unwrap();
        assert_eq!(seen.failed_attempts, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_pin_reset_challenge_round_trips_with_its_purpose(pool: PgPool) {
        let repo = crate::postgres::identity::PgOtpChallengeRepository::new(pool.clone());
        let mut challenge = OtpChallenge::new(
            OtpChallengeId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            OtpCodeHash::new(vec![7; 32]),
            OtpPurpose::PinReset,
            Utc::now(),
            Duration::minutes(5),
            5,
        );
        kudicall_domain::identity::OtpChallengeRepository::insert(&repo, &challenge)
            .await
            .unwrap();

        let uow = PgPinUnitOfWork::new(pool);
        let mut tx = uow.begin().await.unwrap();
        let loaded = tx
            .find_challenge_for_update(challenge.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.purpose, OtpPurpose::PinReset);

        challenge.consume(Utc::now());
        tx.save_challenge(&challenge).await.unwrap();
        tx.commit().await.unwrap();
    }
}
