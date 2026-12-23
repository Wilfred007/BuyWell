//! `PgAdvisoryLock`: let one replica at a time run a background pass.
//!
//! # Why this exists
//!
//! Workers here run in-process on **every replica**. That is fine when each unit of
//! work is claimed individually (`FOR UPDATE SKIP LOCKED` hands each outbox message
//! to one worker), but some work has state shared across items:
//!
//! - A Stellar payout takes the account's next **sequence number**. Two replicas that
//!   both read "highest unresolved sequence" before either writes will hand the same
//!   number to two different payouts; one of them can never apply and is refunded
//!   after it expires. Nobody loses money, but it is a defect waiting for a busy day.
//! - The deposit watcher shares one **cursor**. A slow replica can move it backwards
//!   past what a faster one already handled. Replays are idempotent, so the result is
//!   wasted work and not a wrong credit.
//!
//! Making the pass exclusive removes both. It is a transaction-scoped Postgres
//! advisory lock held for the length of the pass.
//!
//! # Why transaction-scoped, not session-scoped
//!
//! A session lock belongs to a connection, and a pooled connection that is returned
//! without unlocking carries the lock to whoever borrows it next — a lock nobody can
//! release, held by a connection that looks idle. A transaction lock cannot outlive
//! its transaction: drop the guard, early return or panic included, and Postgres
//! releases it. If the process dies, so does the connection, and so does the lock.
//!
//! The price is one pooled connection held, idle in transaction, for as long as the
//! pass runs. That is one connection per worker kind, and a pass is bounded by the
//! HTTP client's timeouts.

use kudicall_domain::error::DomainError;
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;

/// A named lock, identified by a number.
#[derive(Clone)]
pub struct PgAdvisoryLock {
    pool: PgPool,
    key: i64,
}

/// Proof the lock is held. The lock is released when this is dropped.
#[must_use = "the lock is released as soon as the guard is dropped"]
pub struct AdvisoryLockGuard {
    // Never read: the lock lives exactly as long as this transaction does. Dropping a
    // sqlx transaction without committing rolls it back, which releases the lock.
    _tx: Transaction<'static, Postgres>,
}

impl PgAdvisoryLock {
    /// A lock on `key` in `pool`'s database.
    ///
    /// Keys are process-wide numbers shared by every user of the database, so each
    /// distinct piece of exclusive work needs its own constant — see
    /// [`keys`](crate::postgres::advisory_lock::keys).
    pub fn new(pool: PgPool, key: i64) -> Self {
        Self { pool, key }
    }

    /// Take the lock if nobody else holds it, **without waiting**.
    ///
    /// `None` means another holder has it and the caller should skip this pass; the
    /// next interval tries again. Waiting would stack every replica up behind the
    /// holder and turn "one at a time" into "all of them, in a queue".
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] if the database cannot be reached.
    pub async fn try_acquire(&self) -> Result<Option<AdvisoryLockGuard>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
            .bind(self.key)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_sqlx)?;

        // Not acquired: dropping `tx` rolls it back and returns the connection.
        Ok(acquired.then_some(AdvisoryLockGuard { _tx: tx }))
    }
}

/// The lock keys in use. One constant per piece of exclusive work, in one place, so
/// two never collide by accident.
///
/// The high bytes spell "KCST" (KudiCall Stellar) so these are unlikely to clash with a
/// number another tool picked for itself.
pub mod keys {
    /// Reading the Stellar deposit stream and crediting what it finds.
    pub const STELLAR_DEPOSIT_WATCHER: i64 = 0x4B43_5354_0000_0001;
    /// Sending Stellar payouts. Exclusive because every payout takes the next sequence
    /// number on one account.
    pub const STELLAR_PAYOUT_DISPATCHER: i64 = 0x4B43_5354_0000_0002;
    /// Diffing Stellar payments against the ledger and recording what disagrees.
    pub const STELLAR_RECONCILIATION: i64 = 0x4B43_5354_0000_0003;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[sqlx::test(migrations = "../../migrations")]
    async fn only_one_holder_at_a_time_and_the_loser_does_not_wait(pool: PgPool) {
        let first = PgAdvisoryLock::new(pool.clone(), keys::STELLAR_PAYOUT_DISPATCHER);
        let second = PgAdvisoryLock::new(pool, keys::STELLAR_PAYOUT_DISPATCHER);

        let held = first
            .try_acquire()
            .await
            .unwrap()
            .expect("free, so acquired");
        let contended = second.try_acquire().await.unwrap();

        assert!(contended.is_none(), "a second replica must skip, not queue");
        drop(held);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn dropping_the_guard_releases_the_lock(pool: PgPool) {
        let lock = PgAdvisoryLock::new(pool, keys::STELLAR_DEPOSIT_WATCHER);

        drop(lock.try_acquire().await.unwrap().expect("first"));

        assert!(
            lock.try_acquire().await.unwrap().is_some(),
            "released on drop, so the next pass can take it"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn different_keys_do_not_block_each_other(pool: PgPool) {
        let watcher = PgAdvisoryLock::new(pool.clone(), keys::STELLAR_DEPOSIT_WATCHER);
        let dispatcher = PgAdvisoryLock::new(pool, keys::STELLAR_PAYOUT_DISPATCHER);

        let _w = watcher.try_acquire().await.unwrap().expect("watcher");
        let d = dispatcher.try_acquire().await.unwrap();

        assert!(d.is_some(), "deposits and payouts are independent work");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_lock_is_released_even_if_the_holder_never_finishes_cleanly(pool: PgPool) {
        // A pass that errors or panics drops its guard mid-flight. Stand in for that
        // with a scope that ends without any explicit release.
        let lock = PgAdvisoryLock::new(pool, keys::STELLAR_RECONCILIATION);
        {
            let _guard = lock.try_acquire().await.unwrap().expect("held");
        }
        assert!(lock.try_acquire().await.unwrap().is_some());
    }

    #[test]
    fn every_lock_key_is_distinct() {
        let all = [
            keys::STELLAR_DEPOSIT_WATCHER,
            keys::STELLAR_PAYOUT_DISPATCHER,
            keys::STELLAR_RECONCILIATION,
        ];
        let unique: std::collections::HashSet<_> = all.iter().collect();
        assert_eq!(
            unique.len(),
            all.len(),
            "two jobs sharing a key would exclude each other"
        );
    }
}
