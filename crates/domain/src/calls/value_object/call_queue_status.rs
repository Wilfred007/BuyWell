//! The queued-call lifecycle.

/// A store call's state while it waits for an available recipient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallQueueStatus {
    /// Waiting for a store recipient to become available.
    Queued,
    /// A recipient and signaling channel have been assigned.
    Connecting,
    /// The assigned recipient accepted the call.
    Connected,
    /// The caller left the queue before connection.
    Cancelled,
    /// The queue deadline elapsed before connection began.
    Expired,
}

impl CallQueueStatus {
    /// The stable text form persisted by queue adapters.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }

    /// Parse the stable persisted text form, rejecting unknown states.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "queued" => Some(Self::Queued),
            "connecting" => Some(Self::Connecting),
            "connected" => Some(Self::Connected),
            "cancelled" => Some(Self::Cancelled),
            "expired" => Some(Self::Expired),
            _ => None,
        }
    }

    /// Whether `next` is a legal state change in the legacy queue lifecycle.
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (
                Self::Queued,
                Self::Connecting | Self::Cancelled | Self::Expired
            ) | (Self::Connecting, Self::Connected)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::CallQueueStatus;

    #[test]
    fn queue_status_text_round_trips() {
        for status in [
            CallQueueStatus::Queued,
            CallQueueStatus::Connecting,
            CallQueueStatus::Connected,
            CallQueueStatus::Cancelled,
            CallQueueStatus::Expired,
        ] {
            assert_eq!(CallQueueStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(CallQueueStatus::parse("unknown"), None);
    }

    #[test]
    fn queue_status_only_allows_the_legacy_lifecycle() {
        assert!(CallQueueStatus::Queued.can_transition_to(CallQueueStatus::Connecting));
        assert!(CallQueueStatus::Queued.can_transition_to(CallQueueStatus::Cancelled));
        assert!(CallQueueStatus::Queued.can_transition_to(CallQueueStatus::Expired));
        assert!(CallQueueStatus::Connecting.can_transition_to(CallQueueStatus::Connected));

        for terminal in [
            CallQueueStatus::Connected,
            CallQueueStatus::Cancelled,
            CallQueueStatus::Expired,
        ] {
            assert!(!terminal.can_transition_to(CallQueueStatus::Queued));
        }
    }
}
