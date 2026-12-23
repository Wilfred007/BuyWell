//! The [`BlockRepository`] port.

use async_trait::async_trait;
use kudicall_common::UserId;

use crate::error::DomainError;
use crate::privacy::entity::UserBlock;

/// Persistence for user blocks.
#[async_trait]
pub trait BlockRepository: Send + Sync {
    /// Records a block. Idempotent: if the block already exists it is left
    /// alone and the existing row, with its original `created_at`, is returned.
    async fn block(&self, block: &UserBlock) -> Result<UserBlock, DomainError>;

    /// Removes a block. Idempotent: removing one that does not exist succeeds.
    /// Only the `blocker_id -> blocked_id` direction is touched.
    async fn unblock(&self, blocker_id: UserId, blocked_id: UserId) -> Result<(), DomainError>;

    /// The blocks `blocker_id` has created, newest first. Never the reverse
    /// direction: a user must not be able to discover who blocked them.
    async fn list_for_blocker(&self, blocker_id: UserId) -> Result<Vec<UserBlock>, DomainError>;
}
