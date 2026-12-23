//! The [`LocationUpdateStore`] port: the live trail of coordinates for a
//! location-sharing session. Redis-backed with a TTL in every real
//! adapter — never Postgres — matching legacy's privacy design of keeping
//! no persistent location history.

use kudicall_common::LocationSharingSessionId;

use crate::error::DomainError;
use crate::messaging::entity::LocationUpdate;

/// Ephemeral, TTL-bound storage for a session's location updates.
#[async_trait::async_trait]
pub trait LocationUpdateStore: Send + Sync {
    /// Append `update` to its session's trail, and (re)set the trail's
    /// expiry to `ttl_secs` from now.
    async fn append(&self, update: &LocationUpdate, ttl_secs: u64) -> Result<(), DomainError>;

    /// Every update recorded for `session_id`, oldest first. Empty if the
    /// trail has expired or nothing was ever posted.
    async fn history(
        &self,
        session_id: LocationSharingSessionId,
    ) -> Result<Vec<LocationUpdate>, DomainError>;

    /// Delete a session's entire trail immediately (called when a session
    /// ends, for privacy — updates should not linger for their full TTL
    /// after sharing stops).
    async fn clear(&self, session_id: LocationSharingSessionId) -> Result<(), DomainError>;
}
