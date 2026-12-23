//! [`GetTeamWorkload`]: the team-dashboard read — every member's active
//! chat count, presence, and availability.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{TeamMemberStatusRepository, TeamMemberWorkload};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Reads a store's team workload dashboard. Gated to `Owner`/`Manager` —
/// matches legacy's `chat.can_assign` / `team.can_view_members` gate,
/// adapted onto `TeamRole::can_manage_chats()`.
pub struct GetTeamWorkload {
    team_status: Arc<dyn TeamMemberStatusRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl GetTeamWorkload {
    /// Build the use case.
    pub fn new(
        team_status: Arc<dyn TeamMemberStatusRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
    ) -> Self {
        Self {
            team_status,
            team_members,
        }
    }

    /// # Errors
    /// [`DomainError::InsufficientChatManagementRole`] if `requested_by` is
    /// not an `Owner`/`Manager` on `store_id`'s team.
    pub async fn execute(
        &self,
        store_id: StoreId,
        requested_by: UserId,
    ) -> Result<Vec<TeamMemberWorkload>, UseCaseError> {
        let requester = self
            .team_members
            .find(store_id, requested_by)
            .await?
            .ok_or(DomainError::InsufficientChatManagementRole)?;
        if !requester.role.can_manage_chats() {
            return Err(DomainError::InsufficientChatManagementRole.into());
        }
        Ok(self.team_status.workload_for_store(store_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_domain::commerce::value_object::TeamRole;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeTeamMemberStatusRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(members: Vec<(StoreId, UserId, TeamRole)>) -> (GetTeamWorkload, SharedStore) {
        let store: SharedStore = Arc::new(std::sync::Mutex::new(Store::default()));
        let team_status: Arc<dyn TeamMemberStatusRepository> =
            Arc::new(FakeTeamMemberStatusRepository {
                store: store.clone(),
            });
        let commerce_db = Arc::new(std::sync::Mutex::new(CommerceDb {
            team_members: members
                .into_iter()
                .map(|(store_id, user_id, role)| {
                    kudicall_domain::commerce::StoreTeamMember::new(store_id, user_id, role, t0())
                })
                .collect(),
            ..Default::default()
        }));
        let team_members: Arc<dyn StoreTeamMemberRepository> =
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db });
        (GetTeamWorkload::new(team_status, team_members), store)
    }

    #[tokio::test]
    async fn a_manager_can_view_the_dashboard() {
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        let (uc, _store) = build(vec![(store_id, manager, TeamRole::Manager)]);

        let result = uc.execute(store_id, manager).await.unwrap();

        assert!(result.is_empty());
    }

    #[tokio::test]
    async fn a_staff_member_cannot_view_the_dashboard() {
        let store_id = StoreId::generate();
        let staff = UserId::generate();
        let (uc, _store) = build(vec![(store_id, staff, TeamRole::Staff)]);

        let err = uc.execute(store_id, staff).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InsufficientChatManagementRole)
        ));
    }
}
