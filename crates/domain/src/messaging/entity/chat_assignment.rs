//! The [`ChatAssignment`] entity: one conversation's current or historical
//! assignment to a store team member. Mirrors legacy's `chat_assignments`
//! table (`crates/legacy/src/services/chat_assignment_service.rs`).

use chrono::{DateTime, Utc};
use kudicall_common::{ChatAssignmentId, ConversationId, StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::value_object::{AssignmentStatus, AssignmentType};

/// A conversation's assignment to a team member, active or retired.
/// Immutable identity fields (`conversation_id`, `store_id`, `assigned_to`,
/// `assigned_by`, `assignment_type`) never change after creation — a
/// transfer opens a *new* row rather than mutating `assigned_to` on this
/// one, matching legacy (`transfer_conversation` inserts a fresh
/// `chat_assignments` row and marks the old one `transferred`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAssignment {
    /// This assignment's identifier.
    pub id: ChatAssignmentId,
    /// The conversation this assignment governs.
    pub conversation_id: ConversationId,
    /// The store whose team this assignment belongs to.
    pub store_id: StoreId,
    /// Who the conversation is assigned to.
    pub assigned_to: UserId,
    /// Who created this assignment. `None` for an auto-assignment.
    pub assigned_by: Option<UserId>,
    /// How this assignment came to be.
    pub assignment_type: AssignmentType,
    /// This assignment's current lifecycle state.
    pub status: AssignmentStatus,
    /// When this assignment was created.
    pub assigned_at: DateTime<Utc>,
    /// When this assignment was resolved, if it was.
    pub resolved_at: Option<DateTime<Utc>>,
}

impl ChatAssignment {
    /// Build a fresh, active assignment.
    pub fn new(
        id: ChatAssignmentId,
        conversation_id: ConversationId,
        store_id: StoreId,
        assigned_to: UserId,
        assigned_by: Option<UserId>,
        assignment_type: AssignmentType,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            conversation_id,
            store_id,
            assigned_to,
            assigned_by,
            assignment_type,
            status: AssignmentStatus::Active,
            assigned_at: now,
            resolved_at: None,
        }
    }

    /// Whether `user_id` is this assignment's current assignee.
    pub fn is_assigned_to(&self, user_id: UserId) -> bool {
        self.assigned_to == user_id
    }

    /// Retire this assignment as superseded (by a transfer or an unassign).
    ///
    /// # Errors
    /// [`DomainError::InvalidChatAssignmentTransition`] if not currently
    /// `Active`.
    pub fn mark_transferred(&mut self) -> Result<(), DomainError> {
        self.transition(AssignmentStatus::Transferred)
    }

    /// Retire this assignment as resolved.
    ///
    /// # Errors
    /// [`DomainError::InvalidChatAssignmentTransition`] if not currently
    /// `Active`.
    pub fn mark_resolved(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.transition(AssignmentStatus::Resolved)?;
        self.resolved_at = Some(now);
        Ok(())
    }

    fn transition(&mut self, next: AssignmentStatus) -> Result<(), DomainError> {
        if !self.status.can_transition_to(next) {
            return Err(DomainError::InvalidChatAssignmentTransition {
                from: self.status,
                to: next,
            });
        }
        self.status = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn assignment() -> ChatAssignment {
        ChatAssignment::new(
            ChatAssignmentId::generate(),
            ConversationId::generate(),
            StoreId::generate(),
            UserId::generate(),
            Some(UserId::generate()),
            AssignmentType::Manual,
            now(),
        )
    }

    #[test]
    fn new_builds_an_active_assignment_with_no_resolved_at() {
        let a = assignment();
        assert_eq!(a.status, AssignmentStatus::Active);
        assert!(a.resolved_at.is_none());
    }

    #[test]
    fn is_assigned_to_checks_the_assignee() {
        let a = assignment();
        assert!(a.is_assigned_to(a.assigned_to));
        assert!(!a.is_assigned_to(UserId::generate()));
    }

    #[test]
    fn mark_transferred_moves_active_to_transferred() {
        let mut a = assignment();
        a.mark_transferred().unwrap();
        assert_eq!(a.status, AssignmentStatus::Transferred);
    }

    #[test]
    fn mark_resolved_moves_active_to_resolved_and_stamps_resolved_at() {
        let mut a = assignment();
        let t = now();
        a.mark_resolved(t).unwrap();
        assert_eq!(a.status, AssignmentStatus::Resolved);
        assert_eq!(a.resolved_at, Some(t));
    }

    #[test]
    fn mark_transferred_on_an_already_terminal_assignment_is_an_error() {
        let mut a = assignment();
        a.mark_resolved(now()).unwrap();
        let err = a.mark_transferred().unwrap_err();
        assert_eq!(
            err,
            DomainError::InvalidChatAssignmentTransition {
                from: AssignmentStatus::Resolved,
                to: AssignmentStatus::Transferred,
            }
        );
    }

    #[test]
    fn mark_resolved_on_an_already_terminal_assignment_is_an_error() {
        let mut a = assignment();
        a.mark_transferred().unwrap();
        let err = a.mark_resolved(now()).unwrap_err();
        assert_eq!(
            err,
            DomainError::InvalidChatAssignmentTransition {
                from: AssignmentStatus::Transferred,
                to: AssignmentStatus::Resolved,
            }
        );
    }
}
