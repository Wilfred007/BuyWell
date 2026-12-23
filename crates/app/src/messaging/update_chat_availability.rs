//! [`UpdateChatAvailability`]: opt in or out of receiving new chat
//! assignments.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::TeamMemberStatusRepository;
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Sets whether the caller is available for new chat assignments in one
/// store.
pub struct UpdateChatAvailability {
    team_status: Arc<dyn TeamMemberStatusRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl UpdateChatAvailability {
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
    /// [`DomainError::NotAStoreTeamMember`] if `user_id` is not a member of
    /// `store_id`'s team.
    pub async fn execute(
        &self,
        store_id: StoreId,
        user_id: UserId,
        is_available: bool,
    ) -> Result<(), UseCaseError> {
        self.team_members
            .find(store_id, user_id)
            .await?
            .ok_or(DomainError::NotAStoreTeamMember)?;
        self.team_status
            .set_available_for_chats(store_id, user_id, is_available)
            .await?;
        Ok(())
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

    fn build(members: Vec<(StoreId, UserId, TeamRole)>) -> (UpdateChatAvailability, SharedStore) {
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
        (
            UpdateChatAvailability::new(team_status, team_members),
            store,
        )
    }

    #[tokio::test]
    async fn a_team_member_can_set_their_own_availability() {
        let store_id = StoreId::generate();
        let staff = UserId::generate();
        let (uc, store) = build(vec![(store_id, staff, TeamRole::Staff)]);

        uc.execute(store_id, staff, false).await.unwrap();

        assert_eq!(
            store.lock().unwrap().availability,
            vec![(store_id, staff, false)]
        );
    }

    #[tokio::test]
    async fn a_non_member_is_rejected() {
        let store_id = StoreId::generate();
        let stranger = UserId::generate();
        let (uc, _store) = build(vec![]);

        let err = uc.execute(store_id, stranger, true).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAStoreTeamMember)
        ));
    }
}
