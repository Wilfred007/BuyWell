//! [`ResolveConversation`]: mark an assigned conversation as resolved.

use std::sync::Arc;

use kudicall_common::{ConversationId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::ChatAssignmentRepository;
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for resolving a conversation.
#[derive(Debug)]
pub struct ResolveConversationCommand {
    /// The conversation to resolve. Must already have an active
    /// assignment.
    pub conversation_id: ConversationId,
    /// The acting user — either the current assignee, or an `Owner`/
    /// `Manager` on the store's team.
    pub requested_by: UserId,
}

/// Marks a conversation's active assignment as resolved.
pub struct ResolveConversation {
    assignments: Arc<dyn ChatAssignmentRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl ResolveConversation {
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
    ///   `cmd.requested_by` is neither the current assignee nor an
    ///   `Owner`/`Manager` on the store's team.
    pub async fn execute(&self, cmd: ResolveConversationCommand) -> Result<(), UseCaseError> {
        let current = self
            .assignments
            .current(cmd.conversation_id)
            .await?
            .ok_or(DomainError::ChatNotAssigned)?;

        if !current.is_assigned_to(cmd.requested_by) {
            let requester = self
                .team_members
                .find(current.store_id, cmd.requested_by)
                .await?
                .ok_or(DomainError::InsufficientChatManagementRole)?;
            if !requester.role.can_manage_chats() {
                return Err(DomainError::InsufficientChatManagementRole.into());
            }
        }

        self.assignments
            .resolve(current.id, cmd.requested_by)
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
    ) -> (ResolveConversation, SharedStore) {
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
        (ResolveConversation::new(assignments, team_members), store)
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
    async fn the_assignee_can_resolve_their_own_chat() {
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        let assignee = UserId::generate();
        let seeded = active(store_id, conversation_id, assignee);
        let (uc, store) = build(vec![(store_id, assignee, TeamRole::Staff)], vec![seeded]);

        uc.execute(ResolveConversationCommand {
            conversation_id,
            requested_by: assignee,
        })
        .await
        .unwrap();

        assert_eq!(
            store.lock().unwrap().assignments[0].status,
            AssignmentStatus::Resolved
        );
    }

    #[tokio::test]
    async fn an_unrelated_staff_member_cannot_resolve() {
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        let assignee = UserId::generate();
        let stranger = UserId::generate();
        let seeded = active(store_id, conversation_id, assignee);
        let (uc, _store) = build(
            vec![
                (store_id, assignee, TeamRole::Staff),
                (store_id, stranger, TeamRole::Staff),
            ],
            vec![seeded],
        );

        let err = uc
            .execute(ResolveConversationCommand {
                conversation_id,
                requested_by: stranger,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InsufficientChatManagementRole)
        ));
    }
}
