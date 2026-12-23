//! The [`ChatRequestTargetStatus`] value object: one notified store's
//! response to a chat request.

/// One notified store's response to a chat request it was targeted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRequestTargetStatus {
    /// Notified, not yet responded.
    Pending,
    /// This store accepted (and won the request).
    Accepted,
    /// This store declined, or lost the race to another store's accept.
    Expired,
}

impl ChatRequestTargetStatus {
    /// The stable text form persisted in the `response_status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            ChatRequestTargetStatus::Pending => "pending",
            ChatRequestTargetStatus::Accepted => "accepted",
            ChatRequestTargetStatus::Expired => "expired",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(ChatRequestTargetStatus::Pending),
            "accepted" => Some(ChatRequestTargetStatus::Accepted),
            "expired" => Some(ChatRequestTargetStatus::Expired),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for s in [
            ChatRequestTargetStatus::Pending,
            ChatRequestTargetStatus::Accepted,
            ChatRequestTargetStatus::Expired,
        ] {
            assert_eq!(ChatRequestTargetStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(ChatRequestTargetStatus::parse("???"), None);
    }
}
