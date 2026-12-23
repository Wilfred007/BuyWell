//! [`AssignConversation`]: manually assign an unassigned conversation to a
//! store team member.

use std::sync::Arc;

use kudicall_common::{ChatAssignmentId, Clock, ConversationId, StoreId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{AssignmentType, ChatAssignment, ChatAssignmentRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for manually assigning a conversation.
#[derive(Debug)]
pub struct AssignConversationCommand {
    /// The conversation to assign.
    pub conversation_id: ConversationId,
    /// The store this conversation belongs to.
    pub store_id: StoreId,
    /// Who to assign it to — must be a member of `store_id`'s team.
    pub assign_to_user_id: UserId,
    /// The acting user — must be `Owner` or `Manager` on `store_id`'s team.
    pub assigned_by: UserId,
}

/// Manually assigns an unassigned conversation to a team member.
pub struct AssignConversation {
    assignments: Arc<dyn ChatAssignmentRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    clock: Arc<dyn Clock>,
}

impl AssignConversation {
    /// Build the use case.
    pub fn new(
        assignments: Arc<dyn ChatAssignmentRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            assignments,
            team_members,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::InsufficientChatManagementRole`] if `cmd.assigned_by`
    ///   is not an `Owner`/`Manager` on `cmd.store_id`'s team.
    /// - [`DomainError::NotAStoreTeamMember`] if `cmd.assign_to_user_id` is
    ///   not a member of `cmd.store_id`'s team.
    /// - [`DomainError::ChatAlreadyAssigned`] if the conversation already
    ///   has an active assignment — use [`crate::messaging::TransferConversation`]
    ///   instead.
    pub async fn execute(
        &self,
        cmd: AssignConversationCommand,
    ) -> Result<ChatAssignment, UseCaseError> {
        let assigner = self
            .team_members
            .find(cmd.store_id, cmd.assigned_by)
            .await?
            .ok_or(DomainError::InsufficientChatManagementRole)?;
        if !assigner.role.can_manage_chats() {
            return Err(DomainError::InsufficientChatManagementRole.into());
        }

        self.team_members
            .find(cmd.store_id, cmd.assign_to_user_id)
            .await?
            .ok_or(DomainError::NotAStoreTeamMember)?;

        if self
            .assignments
            .current(cmd.conversation_id)
            .await?
            .is_some()
        {
            return Err(DomainError::ChatAlreadyAssigned.into());
        }

        let assignment = ChatAssignment::new(
            ChatAssignmentId::generate(),
            cmd.conversation_id,
            cmd.store_id,
            cmd.assign_to_user_id,
            Some(cmd.assigned_by),
            AssignmentType::Manual,
            self.clock.now(),
        );
        self.assignments.create(assignment.clone()).await?;
        Ok(assignment)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::commerce::value_object::TeamRole;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeChatAssignmentRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(members: Vec<(StoreId, UserId, TeamRole)>) -> (AssignConversation, SharedStore) {
        let store: SharedStore = Arc::new(std::sync::Mutex::new(Store::default()));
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
        let uc = AssignConversation::new(assignments, team_members, Arc::new(TestClock::new(t0())));
        (uc, store)
    }

    #[tokio::test]
    async fn a_manager_can_assign_to_a_team_member() {
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        let staff = UserId::generate();
        let (uc, store) = build(vec![
            (store_id, manager, TeamRole::Manager),
            (store_id, staff, TeamRole::Staff),
        ]);
        let conversation_id = ConversationId::generate();

        let assignment = uc
            .execute(AssignConversationCommand {
                conversation_id,
                store_id,
                assign_to_user_id: staff,
                assigned_by: manager,
            })
            .await
            .unwrap();

        assert_eq!(assignment.assigned_to, staff);
        assert_eq!(store.lock().unwrap().assignments.len(), 1);
    }

    #[tokio::test]
    async fn staff_cannot_assign() {
        let store_id = StoreId::generate();
        let staff = UserId::generate();
        let target = UserId::generate();
        let (uc, _store) = build(vec![
            (store_id, staff, TeamRole::Staff),
            (store_id, target, TeamRole::Staff),
        ]);

        let err = uc
            .execute(AssignConversationCommand {
                conversation_id: ConversationId::generate(),
                store_id,
                assign_to_user_id: target,
                assigned_by: staff,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InsufficientChatManagementRole)
        ));
    }

    #[tokio::test]
    async fn cannot_assign_to_a_non_team_member() {
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        let stranger = UserId::generate();
        let (uc, _store) = build(vec![(store_id, manager, TeamRole::Manager)]);

        let err = uc
            .execute(AssignConversationCommand {
                conversation_id: ConversationId::generate(),
                store_id,
                assign_to_user_id: stranger,
                assigned_by: manager,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAStoreTeamMember)
        ));
    }

    #[tokio::test]
    async fn cannot_double_assign_an_already_assigned_conversation() {
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        let a = UserId::generate();
        let b = UserId::generate();
        let (uc, _store) = build(vec![
            (store_id, manager, TeamRole::Manager),
            (store_id, a, TeamRole::Staff),
            (store_id, b, TeamRole::Staff),
        ]);
        let conversation_id = ConversationId::generate();

        uc.execute(AssignConversationCommand {
            conversation_id,
            store_id,
            assign_to_user_id: a,
            assigned_by: manager,
        })
        .await
        .unwrap();

        let err = uc
            .execute(AssignConversationCommand {
                conversation_id,
                store_id,
                assign_to_user_id: b,
                assigned_by: manager,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatAlreadyAssigned)
        ));
    }
}
