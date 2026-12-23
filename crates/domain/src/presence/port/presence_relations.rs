//! The [`PresenceRelations`] port: the three facts presence authorization is
//! made from.

use async_trait::async_trait;
use kudicall_common::UserId;

use crate::error::DomainError;

/// Reads the relationships that decide who may see whose activity.
#[async_trait]
pub trait PresenceRelations: Send + Sync {
    /// Whether the two users take part in a common conversation, direct or a
    /// store chat where both are actual participant accounts. A store id is not
    /// a participant, and neither is store staff who are not in the chat.
    async fn share_conversation(&self, a: UserId, b: UserId) -> Result<bool, DomainError>;

    /// Whether the user shares their last seen and online status. No stored
    /// setting means sharing is on.
    async fn shares_presence(&self, user_id: UserId) -> Result<bool, DomainError>;

    /// Whether either user has blocked the other.
    async fn blocked_either_way(&self, a: UserId, b: UserId) -> Result<bool, DomainError>;
}
