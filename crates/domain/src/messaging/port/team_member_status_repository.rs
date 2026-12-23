//! The [`TeamMemberStatusRepository`] port: a team member's online/available
//! presence, and the store's workload dashboard read.

use kudicall_common::{StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::entity::TeamMemberWorkload;

/// Team-member chat presence: online status, chat-assignment availability,
/// and the workload dashboard.
#[async_trait::async_trait]
pub trait TeamMemberStatusRepository: Send + Sync {
    /// Set whether a team member is opted in to receiving new chat
    /// assignments. Upserts — a member with no prior status row starts
    /// available by default (matches legacy's `COALESCE(..., true)`).
    async fn set_available_for_chats(
        &self,
        store_id: StoreId,
        user_id: UserId,
        is_available: bool,
    ) -> Result<(), DomainError>;

    /// Every team member's workload for the store's dashboard, highest
    /// active-chat-count first.
    async fn workload_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Vec<TeamMemberWorkload>, DomainError>;
}
