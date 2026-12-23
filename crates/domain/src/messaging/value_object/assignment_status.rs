//! The [`AssignmentStatus`] value object: a chat assignment's place in its
//! lifecycle. Mirrors `crates/legacy/src/services/chat_assignment_service.rs`'s
//! `chat_assignments.status` column vocabulary (`active`/`transferred`/
//! `resolved`).

/// A chat assignment's lifecycle state. `Active` is the sole non-terminal
/// state — a transfer or unassign both retire the current row as
/// `Transferred` (a new row is opened for a transfer; unassign opens none),
/// and a resolve retires it as `Resolved`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentStatus {
    /// This is the conversation's current assignment.
    Active,
    /// Superseded — either transferred to someone else, or unassigned back
    /// to the queue. Terminal.
    Transferred,
    /// The conversation was resolved while assigned to this member.
    /// Terminal.
    Resolved,
}

impl AssignmentStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            AssignmentStatus::Active => "active",
            AssignmentStatus::Transferred => "transferred",
            AssignmentStatus::Resolved => "resolved",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(AssignmentStatus::Active),
            "transferred" => Some(AssignmentStatus::Transferred),
            "resolved" => Some(AssignmentStatus::Resolved),
            _ => None,
        }
    }

    /// Whether a transition from `self` to `next` is legal. Only `Active`
    /// may move, and only to a terminal state — matches legacy: neither a
    /// transferred nor a resolved assignment row is ever revived.
    pub fn can_transition_to(self, next: AssignmentStatus) -> bool {
        matches!(
            (self, next),
            (
                AssignmentStatus::Active,
                AssignmentStatus::Transferred | AssignmentStatus::Resolved
            )
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for s in [
            AssignmentStatus::Active,
            AssignmentStatus::Transferred,
            AssignmentStatus::Resolved,
        ] {
            assert_eq!(AssignmentStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(AssignmentStatus::parse("???"), None);
    }

    #[test]
    fn only_active_can_transition_and_only_to_a_terminal_state() {
        assert!(AssignmentStatus::Active.can_transition_to(AssignmentStatus::Transferred));
        assert!(AssignmentStatus::Active.can_transition_to(AssignmentStatus::Resolved));
        assert!(!AssignmentStatus::Active.can_transition_to(AssignmentStatus::Active));
        assert!(!AssignmentStatus::Transferred.can_transition_to(AssignmentStatus::Active));
        assert!(!AssignmentStatus::Transferred.can_transition_to(AssignmentStatus::Resolved));
        assert!(!AssignmentStatus::Resolved.can_transition_to(AssignmentStatus::Active));
        assert!(!AssignmentStatus::Resolved.can_transition_to(AssignmentStatus::Transferred));
    }
}
