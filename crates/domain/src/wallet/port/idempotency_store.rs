//! The [`IdempotencyStore`] port: make a retried money request harmless.

use async_trait::async_trait;
use kudicall_common::{IdempotencyKey, UserId};

use crate::error::DomainError;

/// A fingerprint of the request a key was first used with.
///
/// Clients retry on timeouts, and a mobile network guarantees they will. What
/// must never happen is a client reusing a key for a *different* request and
/// receiving the first one's answer — so the store compares fingerprints and
/// refuses the mismatch rather than replaying the wrong result.
///
/// The fingerprint is opaque here: how it is computed (a hash of the canonical
/// body, typically) belongs to the layer that can see the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestFingerprint(String);

impl RequestFingerprint {
    /// Wrap a precomputed fingerprint.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The fingerprint's string form.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The cached response of a completed idempotent request.
///
/// Opaque to the domain: the app layer encodes it, and the api layer renders it
/// back to the client. The domain only needs to know it exists and must be
/// returned verbatim on a retry — a re-executed money movement is the failure
/// this whole mechanism prevents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedResponse(String);

impl CachedResponse {
    /// Wrap an encoded response.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The encoded response.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What the store knew about a key when the request arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdempotencyOutcome {
    /// Unseen. This caller now holds the claim and must proceed, then report
    /// [`succeed`](IdempotencyStore::succeed) or
    /// [`fail`](IdempotencyStore::fail).
    Started,
    /// Claimed by another in-flight attempt. The caller must not proceed: it
    /// would be a second movement. Maps to 409.
    InProgress,
    /// Already completed. Return this response verbatim; do nothing else.
    Succeeded(CachedResponse),
    /// Already attempted and failed. Safe to retry — no money moved.
    Failed,
    /// The key was reused with a *different* request. Neither replaying the
    /// first response nor executing the second is right, so the caller is
    /// refused (`UseCaseError::IdempotencyConflict`).
    Conflict,
}

/// Storage for idempotency claims.
///
/// **Postgres, not Redis.** The point of the pattern is that a `UNIQUE`
/// constraint decides the race: exactly one concurrent caller gets
/// [`Started`](IdempotencyOutcome::Started) and every other gets
/// [`InProgress`](IdempotencyOutcome::InProgress). A cache with no
/// transactional guarantee cannot make that promise, and this is the promise
/// that stops a double payout.
#[async_trait]
pub trait IdempotencyStore: Send + Sync {
    /// Claim `key` for this user and endpoint, reporting what was already known.
    ///
    /// Implementations must make the claim atomic — insert-or-conflict, in the
    /// caller's transaction — so two concurrent requests cannot both be told
    /// [`Started`](IdempotencyOutcome::Started).
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn begin(
        &self,
        user_id: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError>;

    /// Record success and the response to replay to later retries.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn succeed(
        &self,
        user_id: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError>;

    /// Record failure, releasing the claim so the client may retry.
    ///
    /// Only call this when **no money moved**. Marking a partially applied
    /// attempt as failed invites the retry that applies it twice.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn fail(&self, user_id: UserId, key: IdempotencyKey) -> Result<(), DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_and_responses_are_transparent_wrappers() {
        assert_eq!(RequestFingerprint::new("abc123").as_str(), "abc123");
        assert_eq!(
            CachedResponse::new("{\"ok\":true}").as_str(),
            "{\"ok\":true}"
        );
    }

    #[test]
    fn outcomes_are_comparable_so_callers_can_match_and_act() {
        assert_eq!(IdempotencyOutcome::Started, IdempotencyOutcome::Started);
        assert_ne!(IdempotencyOutcome::Started, IdempotencyOutcome::InProgress);
        assert_ne!(IdempotencyOutcome::Failed, IdempotencyOutcome::Conflict);
        assert_eq!(
            IdempotencyOutcome::Succeeded(CachedResponse::new("x")),
            IdempotencyOutcome::Succeeded(CachedResponse::new("x"))
        );
    }
}
