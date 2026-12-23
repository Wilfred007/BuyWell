//! The [`ChatRequestStatus`] value object: a chat request's lifecycle.

/// A chat request's lifecycle. Unlike legacy's four-variant status (which
/// also had a `Cancelled` value never set anywhere in the codebase), this
/// only models the two states legacy actually produces — time-based expiry
/// is a query-time condition (`expires_at` in the past) on a still-`Pending`
/// row, not a stored transition, matching legacy's own behavior exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRequestStatus {
    /// Broadcast to candidate vendors, awaiting one of them to accept.
    Pending,
    /// A vendor accepted; `assigned_store_id`/`conversation_id` are set.
    Assigned,
}

impl ChatRequestStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            ChatRequestStatus::Pending => "pending",
            ChatRequestStatus::Assigned => "assigned",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(ChatRequestStatus::Pending),
            "assigned" => Some(ChatRequestStatus::Assigned),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for s in [ChatRequestStatus::Pending, ChatRequestStatus::Assigned] {
            assert_eq!(ChatRequestStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(ChatRequestStatus::parse("???"), None);
    }
}
