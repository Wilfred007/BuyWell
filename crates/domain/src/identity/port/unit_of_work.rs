//! The identity unit-of-work: [`IdentityUnitOfWork`] begins a transaction that
//! yields an [`IdentityTx`] handle, over which the app runs the atomic
//! consume-challenge + upsert-user sequence and then commits. The concrete
//! `sqlx::Transaction` lives entirely in infra; the app sees only these
//! domain-typed methods. Dropping an `IdentityTx` without `commit` rolls back.

use crate::error::DomainError;
use crate::identity::{
    OtpChallenge, PhoneNumber, RefreshTokenHash, RefreshTokenRecord, Session,
    SessionRevocationReason, User,
};
use chrono::{DateTime, Utc};
use kudicall_common::{OtpChallengeId, SessionId, UserId};

/// Opens identity transactions.
#[async_trait::async_trait]
pub trait IdentityUnitOfWork: Send + Sync {
    /// Begin a transaction and return its handle. The transaction is live until
    /// the handle is committed or dropped.
    async fn begin(&self) -> Result<Box<dyn IdentityTx>, DomainError>;
}

/// A live identity transaction. All operations run inside one database
/// transaction; `commit` finalises it, dropping without commit rolls back.
#[async_trait::async_trait]
pub trait IdentityTx: Send {
    /// Load a challenge by id, locking its row for the duration of the
    /// transaction (`SELECT … FOR UPDATE`) so two concurrent verifies cannot
    /// both consume it.
    async fn find_challenge_for_update(
        &mut self,
        id: OtpChallengeId,
    ) -> Result<Option<OtpChallenge>, DomainError>;

    /// Persist a challenge's mutable state (attempts, `consumed_at`).
    async fn save_challenge(&mut self, challenge: &OtpChallenge) -> Result<(), DomainError>;

    /// Find a user by phone within this transaction.
    async fn find_user_by_phone(
        &mut self,
        phone: &PhoneNumber,
    ) -> Result<Option<User>, DomainError>;

    /// Insert a new user within this transaction.
    async fn create_user(&mut self, user: &User) -> Result<(), DomainError>;

    /// Find a user by id within this transaction (for the refresh path, which
    /// needs the user's role for the access-token claims).
    async fn find_user_by_id(&mut self, id: UserId) -> Result<Option<User>, DomainError>;

    /// Insert a new session (a refresh-token family) within this transaction.
    async fn create_session(&mut self, session: &Session) -> Result<(), DomainError>;

    /// Insert a new refresh token within this transaction.
    async fn insert_refresh_token(&mut self, token: &RefreshTokenRecord)
        -> Result<(), DomainError>;

    /// Load a refresh token by its stored hash, locking its row for the duration
    /// of the transaction (`SELECT … FOR UPDATE`) so a rotation and a concurrent
    /// replay serialise.
    async fn find_refresh_token_by_hash_for_update(
        &mut self,
        hash: &RefreshTokenHash,
    ) -> Result<Option<RefreshTokenRecord>, DomainError>;

    /// Load a session by id, locking its row (`FOR UPDATE`).
    async fn find_session_for_update(
        &mut self,
        id: SessionId,
    ) -> Result<Option<Session>, DomainError>;

    /// Persist a refresh token's consumption (its `consumed_at` and `replaced_by`).
    async fn consume_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError>;

    /// Bump a session's `last_used_at` to `now` (does not extend the absolute cap).
    async fn touch_session(&mut self, id: SessionId, now: DateTime<Utc>)
        -> Result<(), DomainError>;

    /// Revoke a single session with `reason` at `now`. Only an as-yet-unrevoked
    /// session is affected, so the first revocation's reason and time are kept.
    async fn revoke_session(
        &mut self,
        id: SessionId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Revoke every as-yet-unrevoked session belonging to `user_id` with `reason`
    /// at `now` (logout-all).
    async fn revoke_all_sessions_for_user(
        &mut self,
        user_id: UserId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Commit the transaction, consuming the handle.
    async fn commit(self: Box<Self>) -> Result<(), DomainError>;
}
