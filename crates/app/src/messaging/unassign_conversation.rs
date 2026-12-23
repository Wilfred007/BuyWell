//! [`UnassignConversation`]: return a conversation to the unassigned queue.

use std::sync::Arc;

use kudicall_common::ConversationId;
use kudicall_common::UserId;
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::ChatAssignmentRepository;
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for unassigning a conversation.
#[derive(Debug)]
pub struct UnassignConversationCommand {
    /// The conversation to unassign. Must already have an active
    /// assignment.
    pub conversation_id: ConversationId,
    /// The acting user — must be an `Owner`/`Manager` on the store's team.
    /// Unlike transfer/resolve, the current assignee alone may not do
    /// this — matches legacy's `unassign_conversation`, which checks only
    /// `chat.can_assign`.
    pub requested_by: UserId,
}

/// Returns a conversation to its store's unassigned queue.
pub struct UnassignConversation {
    assignments: Arc<dyn ChatAssignmentRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl UnassignConversation {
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
    /// - [`DomainError::ChatNotAssigned`] if the conversation has no active
    ///   assignment.
    /// - [`DomainError::InsufficientChatManagementRole`] if
    ///   `cmd.requested_by` is not an `Owner`/`Manager` on the store's team.
    pub async fn execute(&self, cmd: UnassignConversationCommand) -> Result<(), UseCaseError> {
        let current = self
            .assignments
            .current(cmd.conversation_id)
            .await?
            .ok_or(DomainError::ChatNotAssigned)?;

        let requester = self
            .team_members
            .find(current.store_id, cmd.requested_by)
            .await?
            .ok_or(DomainError::InsufficientChatManagementRole)?;
        if !requester.role.can_manage_chats() {
            return Err(DomainError::InsufficientChatManagementRole.into());
        }

        self.assignments
            .unassign(current.id, cmd.conversation_id, cmd.requested_by)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatAssignmentId, StoreId};
    use kudicall_domain::commerce::value_object::TeamRole;
    use kudicall_domain::messaging::{AssignmentStatus, AssignmentType, ChatAssignment};

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeChatAssignmentRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        members: Vec<(StoreId, UserId, TeamRole)>,
        seeded: Vec<ChatAssignment>,
    ) -> (UnassignConversation, SharedStore) {
        let store: SharedStore = Arc::new(std::sync::Mutex::new(Store {
            assignments: seeded,
            ..Default::default()
        }));
        let assignments: Arc<dyn ChatAssignmentRepository> =
            Arc::new(FakeChatAssignmentRepository {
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
        (UnassignConversation::new(assignments, team_members), store)
    }

    fn active(
        store_id: StoreId,
        conversation_id: ConversationId,
        assigned_to: UserId,
    ) -> ChatAssignment {
        ChatAssignment::new(
            ChatAssignmentId::generate(),
            conversation_id,
            store_id,
            assigned_to,
            None,
            AssignmentType::Manual,
            t0(),
        )
    }

    #[tokio::test]
    async fn a_manager_can_unassign() {
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        let assignee = UserId::generate();
        let manager = UserId::generate();
        let seeded = active(store_id, conversation_id, assignee);
        let (uc, store) = build(
            vec![
                (store_id, assignee, TeamRole::Staff),
                (store_id, manager, TeamRole::Manager),
            ],
            vec![seeded],
        );

        uc.execute(UnassignConversationCommand {
            conversation_id,
            requested_by: manager,
        })
        .await
        .unwrap();

        assert_eq!(
            store.lock().unwrap().assignments[0].status,
            AssignmentStatus::Transferred
        );
    }

    #[tokio::test]
    async fn the_assignee_themself_cannot_unassign() {
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        let assignee = UserId::generate();
        let seeded = active(store_id, conversation_id, assignee);
        let (uc, _store) = build(vec![(store_id, assignee, TeamRole::Staff)], vec![seeded]);

        let err = uc
            .execute(UnassignConversationCommand {
                conversation_id,
                requested_by: assignee,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InsufficientChatManagementRole)
        ));
    }

    #[tokio::test]
    async fn unassigning_an_unassigned_conversation_is_an_error() {
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        let (uc, _store) = build(vec![(store_id, manager, TeamRole::Manager)], vec![]);

        let err = uc
            .execute(UnassignConversationCommand {
                conversation_id: ConversationId::generate(),
                requested_by: manager,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatNotAssigned)
        ));
    }
}
