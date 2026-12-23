//! The PIN unit-of-work: [`PinUnitOfWork`] opens a transaction yielding a
//! [`PinTx`], over which the app runs each PIN operation atomically. Every PIN
//! decision (verify, set, reset) reads the user's row `FOR UPDATE` first, so two
//! concurrent guesses serialise and cannot both slip under the lockout
//! threshold. Dropping a `PinTx` without `commit` rolls back.

use crate::error::DomainError;
use crate::identity::{OtpChallenge, PinState};
use kudicall_common::{OtpChallengeId, UserId};

/// Opens PIN transactions.
#[async_trait::async_trait]
pub trait PinUnitOfWork: Send + Sync {
    /// Begin a transaction and return its handle.
    async fn begin(&self) -> Result<Box<dyn PinTx>, DomainError>;
}

/// A live PIN transaction.
#[async_trait::async_trait]
pub trait PinTx: Send {
    /// Load a user's PIN state, locking their row (`SELECT … FOR UPDATE`) for
    /// the rest of the transaction. `None` means the user does not exist; a user
    /// with no PIN yields a default (unset) [`PinState`].
    async fn load_for_update(&mut self, user: UserId) -> Result<Option<PinState>, DomainError>;

    /// Persist a user's PIN state (digest, counter, lock, reset window).
    async fn save(&mut self, user: UserId, state: &PinState) -> Result<(), DomainError>;

    /// Load an OTP challenge by id, locking its row, for the reset-verify path.
    async fn find_challenge_for_update(
        &mut self,
        id: OtpChallengeId,
    ) -> Result<Option<OtpChallenge>, DomainError>;

    /// Persist a challenge's mutable state (attempts, `consumed_at`).
    async fn save_challenge(&mut self, challenge: &OtpChallenge) -> Result<(), DomainError>;

    /// Commit, consuming the handle.
    async fn commit(self: Box<Self>) -> Result<(), DomainError>;
}
