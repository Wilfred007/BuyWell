//! [`TransferConversation`]: hand an already-assigned conversation to a
//! different team member.

use std::sync::Arc;

use kudicall_common::{ConversationId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{ChatAssignment, ChatAssignmentRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for transferring a conversation.
#[derive(Debug)]
pub struct TransferConversationCommand {
    /// The conversation to transfer. Must already have an active
    /// assignment.
    pub conversation_id: ConversationId,
    /// Who to transfer it to — must be a member of the conversation's
    /// store's team.
    pub to_user_id: UserId,
    /// The acting user — either the current assignee, or an `Owner`/
    /// `Manager` on the store's team.
    pub requested_by: UserId,
    /// Why, for the assignment-history record.
    pub reason: String,
}

/// Transfers a conversation's active assignment to a different team member.
pub struct TransferConversation {
    assignments: Arc<dyn ChatAssignmentRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl TransferConversation {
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
    /// - [`DomainError::NotAStoreTeamMember`] if `cmd.to_user_id` is not a
    ///   member of the store's team.
    pub async fn execute(
        &self,
        cmd: TransferConversationCommand,
    ) -> Result<ChatAssignment, UseCaseError> {
        let current = self
            .assignments
            .current(cmd.conversation_id)
            .await?
            .ok_or(DomainError::ChatNotAssigned)?;

        let is_current_assignee = current.is_assigned_to(cmd.requested_by);
        if !is_current_assignee {
            let requester = self
                .team_members
                .find(current.store_id, cmd.requested_by)
                .await?
                .ok_or(DomainError::InsufficientChatManagementRole)?;
            if !requester.role.can_manage_chats() {
                return Err(DomainError::InsufficientChatManagementRole.into());
            }
        }

        self.team_members
            .find(current.store_id, cmd.to_user_id)
            .await?
            .ok_or(DomainError::NotAStoreTeamMember)?;

        Ok(self
            .assignments
            .transfer(
                current.id,
                cmd.conversation_id,
                current.store_id,
                cmd.to_user_id,
                cmd.requested_by,
                cmd.reason,
            )
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatAssignmentId, StoreId};
    use kudicall_domain::commerce::value_object::TeamRole;
    use kudicall_domain::messaging::AssignmentType;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeChatAssignmentRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        members: Vec<(StoreId, UserId, TeamRole)>,
        seeded: Vec<ChatAssignment>,
    ) -> (TransferConversation, SharedStore) {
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
        (TransferConversation::new(assignments, team_members), store)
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
    async fn the_current_assignee_can_transfer_without_a_management_role() {
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        let current_owner = UserId::generate();
        let next = UserId::generate();
        let seeded = active(store_id, conversation_id, current_owner);
        let (uc, store) = build(
            vec![
                (store_id, current_owner, TeamRole::Staff),
                (store_id, next, TeamRole::Staff),
            ],
            vec![seeded.clone()],
        );

        let result = uc
            .execute(TransferConversationCommand {
                conversation_id,
                to_user_id: next,
                requested_by: current_owner,
                reason: "handoff".to_string(),
            })
            .await
            .unwrap();

        assert_eq!(result.assigned_to, next);
        let s = store.lock().unwrap();
        assert_eq!(s.assignments.len(), 2);
        assert_eq!(
            s.assignments[0].status,
            kudicall_domain::messaging::AssignmentStatus::Transferred
        );
    }

    #[tokio::test]
    async fn a_manager_can_transfer_someone_elses_chat() {
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        let assignee = UserId::generate();
        let manager = UserId::generate();
        let next = UserId::generate();
        let seeded = active(store_id, conversation_id, assignee);
        let (uc, _store) = build(
            vec![
                (store_id, assignee, TeamRole::Staff),
                (store_id, manager, TeamRole::Manager),
                (store_id, next, TeamRole::Staff),
            ],
            vec![seeded],
        );

        let result = uc
            .execute(TransferConversationCommand {
                conversation_id,
                to_user_id: next,
                requested_by: manager,
                reason: "rebalance".to_string(),
            })
            .await
            .unwrap();

        assert_eq!(result.assigned_to, next);
    }

    #[tokio::test]
    async fn an_unrelated_staff_member_cannot_transfer() {
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        let assignee = UserId::generate();
        let stranger = UserId::generate();
        let next = UserId::generate();
        let seeded = active(store_id, conversation_id, assignee);
        let (uc, _store) = build(
            vec![
                (store_id, assignee, TeamRole::Staff),
                (store_id, stranger, TeamRole::Staff),
                (store_id, next, TeamRole::Staff),
            ],
            vec![seeded],
        );

        let err = uc
            .execute(TransferConversationCommand {
                conversation_id,
                to_user_id: next,
                requested_by: stranger,
                reason: "nope".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InsufficientChatManagementRole)
        ));
    }

    #[tokio::test]
    async fn transferring_an_unassigned_conversation_is_an_error() {
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        let next = UserId::generate();
        let (uc, _store) = build(
            vec![
                (store_id, manager, TeamRole::Manager),
                (store_id, next, TeamRole::Staff),
            ],
            vec![],
        );

        let err = uc
            .execute(TransferConversationCommand {
                conversation_id: ConversationId::generate(),
                to_user_id: next,
                requested_by: manager,
                reason: "n/a".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatNotAssigned)
        ));
    }
}
