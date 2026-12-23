//! The admin identity unit-of-work: [`AdminUnitOfWork`] begins a transaction
//! yielding an [`AdminTx`], over which `AdminVerifyOtp` runs the atomic
//! verify-challenge + open-session + first-refresh-insert sequence, then
//! commits. Concrete `sqlx::Transaction` lives in infra (Adm-c). The surface
//! now covers verify, rotation, and revocation.

use crate::error::DomainError;
use crate::identity::{
    Admin, AdminOtpChallenge, AdminSession, Email, RefreshTokenHash, RefreshTokenRecord,
    SessionRevocationReason,
};
use chrono::{DateTime, Utc};
use kudicall_common::{AdminId, SessionId};

/// Opens admin identity transactions.
#[async_trait::async_trait]
pub trait AdminUnitOfWork: Send + Sync {
    /// Begin a transaction and return its handle (live until commit or drop).
    async fn begin(&self) -> Result<Box<dyn AdminTx>, DomainError>;
}

/// A live admin identity transaction. `commit` finalises; drop without commit
/// rolls back.
#[async_trait::async_trait]
pub trait AdminTx: Send {
    /// Find an admin by normalised email within this transaction.
    async fn find_admin_by_email(&mut self, email: &Email) -> Result<Option<Admin>, DomainError>;

    /// Load the admin's most recent unconsumed OTP challenge, locking its row
    /// (`SELECT … FOR UPDATE`) so two concurrent verifies cannot both consume it.
    async fn find_latest_admin_challenge_for_update(
        &mut self,
        admin_id: AdminId,
    ) -> Result<Option<AdminOtpChallenge>, DomainError>;

    /// Persist a challenge's mutable state (attempts, `consumed_at`).
    async fn save_admin_challenge(
        &mut self,
        challenge: &AdminOtpChallenge,
    ) -> Result<(), DomainError>;

    /// Insert a new admin session (a refresh-token family) within this tx.
    async fn create_admin_session(&mut self, session: &AdminSession) -> Result<(), DomainError>;

    /// Insert the session's first refresh token within this tx.
    async fn insert_admin_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError>;

    /// Find an admin by id within this transaction. The refresh path needs it
    /// for the access-token claims, so a role change takes effect on the next
    /// rotation rather than only on the next full login.
    async fn find_admin_by_id(&mut self, id: AdminId) -> Result<Option<Admin>, DomainError>;

    /// Load an admin refresh token by its stored hash, locking its row for the
    /// duration of the transaction (`SELECT … FOR UPDATE`) so a rotation and a
    /// concurrent replay serialise. Implementations that omit the lock make
    /// reuse detection racy — a stolen token could rotate twice.
    async fn find_admin_refresh_token_by_hash_for_update(
        &mut self,
        hash: &RefreshTokenHash,
    ) -> Result<Option<RefreshTokenRecord>, DomainError>;

    /// Load an admin session by id, locking its row (`FOR UPDATE`).
    async fn find_admin_session_for_update(
        &mut self,
        id: SessionId,
    ) -> Result<Option<AdminSession>, DomainError>;

    /// Persist an admin refresh token's consumption (its `consumed_at` and
    /// `replaced_by`). The replacement row must already exist — `replaced_by` is
    /// a foreign key back into the same table.
    async fn consume_admin_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError>;

    /// Bump an admin session's `last_used_at` to `now`. Does **not** extend the
    /// absolute cap — the cap is what forces periodic re-authentication.
    async fn touch_admin_session(
        &mut self,
        id: SessionId,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Revoke a single admin session with `reason` at `now`. Only an
    /// as-yet-unrevoked session is affected, so the first revocation's reason and
    /// time are kept.
    async fn revoke_admin_session(
        &mut self,
        id: SessionId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Revoke every as-yet-unrevoked session belonging to `admin_id` with
    /// `reason` at `now` (admin logout-all, and the family kill on reuse
    /// detection).
    async fn revoke_all_admin_sessions_for_admin(
        &mut self,
        admin_id: AdminId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Commit the transaction, consuming the handle.
    async fn commit(self: Box<Self>) -> Result<(), DomainError>;
}
