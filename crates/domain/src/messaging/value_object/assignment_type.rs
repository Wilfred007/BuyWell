//! The [`AssignmentType`] value object: how a chat assignment came to be.

/// How a [`super::super::entity::ChatAssignment`] was created. Informational
/// only — carries no behavior of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentType {
    /// Assigned automatically to the best available team member.
    Auto,
    /// Assigned manually by someone with `chat.can_assign`.
    Manual,
    /// Created by transferring an existing assignment to a new assignee.
    Transfer,
}

impl AssignmentType {
    /// The stable text form persisted in the `assignment_type` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            AssignmentType::Auto => "auto",
            AssignmentType::Manual => "manual",
            AssignmentType::Transfer => "transfer",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "auto" => Some(AssignmentType::Auto),
            "manual" => Some(AssignmentType::Manual),
            "transfer" => Some(AssignmentType::Transfer),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for t in [
            AssignmentType::Auto,
            AssignmentType::Manual,
            AssignmentType::Transfer,
        ] {
            assert_eq!(AssignmentType::parse(t.as_str()), Some(t));
        }
        assert_eq!(AssignmentType::parse("???"), None);
    }
}
