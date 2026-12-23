//! The [`StoreTeamMemberRepository`] port: read-only team-membership lookups.
//!
//! Adding/removing a team member goes through
//! [`crate::commerce::port::CommerceTx`], not this trait — removal must
//! atomically re-check the store's last-owner invariant under lock.

use kudicall_common::{StoreId, UserId};

use crate::commerce::entity::StoreTeamMember;
use crate::error::DomainError;

/// Read-only store team-membership lookups.
#[async_trait::async_trait]
pub trait StoreTeamMemberRepository: Send + Sync {
    /// Find one user's membership on one store, if any.
    async fn find(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreTeamMember>, DomainError>;

    /// List every member of a store's team.
    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreTeamMember>, DomainError>;
}
