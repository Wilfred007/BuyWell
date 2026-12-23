//! [`GetUnassignedChats`]: a store's conversations with no active
//! assignment.

use std::sync::Arc;

use kudicall_common::{ConversationId, StoreId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::ChatAssignmentRepository;
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Lists a store's unassigned conversations. Any team member may view the
/// queue — matches legacy's `chat.can_view`, which every accepted member
/// effectively holds.
pub struct GetUnassignedChats {
    assignments: Arc<dyn ChatAssignmentRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl GetUnassignedChats {
    /// Build the use case.
    pub fn new(
        assignments: Arc<dyn ChatAssignmentRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
    ) -> Self {
        Self {
            assignments,
            team_members,
        }
    }

    /// # Errors
    /// [`DomainError::NotAStoreTeamMember`] if `requested_by` is not a
    /// member of `store_id`'s team.
    pub async fn execute(
        &self,
        store_id: StoreId,
        requested_by: UserId,
    ) -> Result<Vec<ConversationId>, UseCaseError> {
        self.team_members
            .find(store_id, requested_by)
            .await?
            .ok_or(DomainError::NotAStoreTeamMember)?;
        Ok(self.assignments.unassigned_for_store(store_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_domain::commerce::value_object::TeamRole;
    use kudicall_domain::messaging::{Conversation, ConversationKind};

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeChatAssignmentRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn conversation(store_id: StoreId) -> Conversation {
        let id = ConversationId::generate();
        Conversation {
            id,
            kind: ConversationKind::Direct,
            name: None,
            creator_id: UserId::generate(),
            store_id: Some(store_id),
            created_at: t0(),
            updated_at: t0(),
        }
    }

    fn build(
        members: Vec<(StoreId, UserId, TeamRole)>,
        conversations: Vec<Conversation>,
    ) -> GetUnassignedChats {
        let store: SharedStore = Arc::new(std::sync::Mutex::new(Store {
            conversations,
            ..Default::default()
        }));
        let assignments: Arc<dyn ChatAssignmentRepository> =
            Arc::new(FakeChatAssignmentRepository { store });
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
        GetUnassignedChats::new(assignments, team_members)
    }

    #[tokio::test]
    async fn a_staff_member_can_view_the_unassigned_queue() {
        let store_id = StoreId::generate();
        let staff = UserId::generate();
        let conv = conversation(store_id);
        let uc = build(vec![(store_id, staff, TeamRole::Staff)], vec![conv.clone()]);

        let result = uc.execute(store_id, staff).await.unwrap();

        assert_eq!(result, vec![conv.id]);
    }

    #[tokio::test]
    async fn a_non_member_is_rejected() {
        let store_id = StoreId::generate();
        let stranger = UserId::generate();
        let uc = build(vec![], vec![]);

        let err = uc.execute(store_id, stranger).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAStoreTeamMember)
        ));
    }
}
