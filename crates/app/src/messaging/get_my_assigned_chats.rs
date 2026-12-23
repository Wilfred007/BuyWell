//! [`GetMyAssignedChats`]: the caller's own active chat assignments within
//! one store.

use std::sync::Arc;

use kudicall_common::{ConversationId, StoreId, UserId};
use kudicall_domain::messaging::ChatAssignmentRepository;

use crate::error::UseCaseError;

/// Lists conversations currently assigned to the caller within one store.
/// Self-scoped by construction — no separate authorization check, matching
/// legacy's `get_my_assigned_chats`.
pub struct GetMyAssignedChats {
    assignments: Arc<dyn ChatAssignmentRepository>,
}

impl GetMyAssignedChats {
    /// Build the use case.
    pub fn new(assignments: Arc<dyn ChatAssignmentRepository>) -> Self {
        Self { assignments }
    }

    /// List `user_id`'s currently-assigned conversations in `store_id`.
    pub async fn execute(
        &self,
        user_id: UserId,
        store_id: StoreId,
    ) -> Result<Vec<ConversationId>, UseCaseError> {
        Ok(self.assignments.assigned_to_user(user_id, store_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_common::ChatAssignmentId;
    use kudicall_domain::messaging::{AssignmentType, ChatAssignment};

    use super::*;
    use crate::messaging::testing::{FakeChatAssignmentRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn returns_only_the_callers_own_active_assignments_in_the_store() {
        let store_id = StoreId::generate();
        let other_store = StoreId::generate();
        let me = UserId::generate();
        let mine = ChatAssignment::new(
            ChatAssignmentId::generate(),
            ConversationId::generate(),
            store_id,
            me,
            None,
            AssignmentType::Manual,
            t0(),
        );
        let elsewhere = ChatAssignment::new(
            ChatAssignmentId::generate(),
            ConversationId::generate(),
            other_store,
            me,
            None,
            AssignmentType::Manual,
            t0(),
        );
        let someone_elses = ChatAssignment::new(
            ChatAssignmentId::generate(),
            ConversationId::generate(),
            store_id,
            UserId::generate(),
            None,
            AssignmentType::Manual,
            t0(),
        );
        let store: SharedStore = Arc::new(std::sync::Mutex::new(Store {
            assignments: vec![mine.clone(), elsewhere, someone_elses],
            ..Default::default()
        }));
        let assignments: Arc<dyn ChatAssignmentRepository> =
            Arc::new(FakeChatAssignmentRepository { store });
        let uc = GetMyAssignedChats::new(assignments);

        let result = uc.execute(me, store_id).await.unwrap();

        assert_eq!(result, vec![mine.conversation_id]);
    }
}
