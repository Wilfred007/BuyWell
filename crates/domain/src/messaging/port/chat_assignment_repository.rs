//! The [`ChatAssignmentRepository`] port: assign/transfer/unassign/resolve a
//! conversation, plus the queue and per-member listings the team dashboards
//! need. Every mutating method is atomic — it reads the current assignment
//! (if any), applies the transition, and persists both the retired and any
//! new row (plus a history entry) in one adapter-side transaction; callers
//! never see a half-applied state.

use kudicall_common::{ChatAssignmentId, ConversationId, StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::entity::ChatAssignment;

/// Chat-assignment persistence and the team-routing queue reads.
#[async_trait::async_trait]
pub trait ChatAssignmentRepository: Send + Sync {
    /// The conversation's current active assignment, if any.
    async fn current(
        &self,
        conversation_id: ConversationId,
    ) -> Result<Option<ChatAssignment>, DomainError>;

    /// Create a fresh active assignment. Fails if the conversation already
    /// has one — callers check `current` first (or, for auto-assignment,
    /// rely on the conversation having just been created unassigned).
    async fn create(&self, assignment: ChatAssignment) -> Result<(), DomainError>;

    /// Atomically retire `current_id` as [`crate::messaging::value_object::AssignmentStatus::Transferred`]
    /// and create a fresh active assignment to `to_user_id` for the same
    /// conversation and store, recording both in assignment history.
    async fn transfer(
        &self,
        current_id: ChatAssignmentId,
        conversation_id: ConversationId,
        store_id: StoreId,
        to_user_id: UserId,
        requested_by: UserId,
        reason: String,
    ) -> Result<ChatAssignment, DomainError>;

    /// Atomically retire `current_id` as `Transferred` (unassign opens no
    /// new row — the conversation returns to the unassigned queue) and
    /// record the change in assignment history.
    async fn unassign(
        &self,
        current_id: ChatAssignmentId,
        conversation_id: ConversationId,
        requested_by: UserId,
    ) -> Result<(), DomainError>;

    /// Atomically retire `current_id` as `Resolved` and record the change
    /// in assignment history.
    async fn resolve(
        &self,
        current_id: ChatAssignmentId,
        requested_by: UserId,
    ) -> Result<(), DomainError>;

    /// Every conversation in `store_id` with no active assignment,
    /// oldest-unassigned-first.
    async fn unassigned_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Vec<ConversationId>, DomainError>;

    /// Every conversation currently assigned to `user_id` within
    /// `store_id`, most-recently-assigned-first.
    async fn assigned_to_user(
        &self,
        user_id: UserId,
        store_id: StoreId,
    ) -> Result<Vec<ConversationId>, DomainError>;
}
