//! The [`VendorQueueStatus`] value object: one vendor's place in a routing
//! session's dispatch queue.

/// A vendor queue attempt's state. Mirrors `vendor_queue.status`'s `CHECK`
/// constraint exactly (`crates/legacy/migrations/20260715000002_create_vendor_queue.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VendorQueueStatus {
    /// Not yet reached in the queue.
    Pending,
    /// Currently being rung.
    Ringing,
    /// The vendor opened the incoming-call screen but has not yet responded.
    Reviewing,
    /// The vendor declined.
    Rejected,
    /// The vendor accepted — this is the terminal state for the whole
    /// routing session, not just this attempt.
    Accepted,
    /// No response within the ring window.
    Timeout,
    /// Never rung — the session reached a terminal state (accepted
    /// elsewhere, or cancelled) before this position was tried.
    Skipped,
}

impl VendorQueueStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            VendorQueueStatus::Pending => "PENDING",
            VendorQueueStatus::Ringing => "RINGING",
            VendorQueueStatus::Reviewing => "REVIEWING",
            VendorQueueStatus::Rejected => "REJECTED",
            VendorQueueStatus::Accepted => "ACCEPTED",
            VendorQueueStatus::Timeout => "TIMEOUT",
            VendorQueueStatus::Skipped => "SKIPPED",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "PENDING" => Some(VendorQueueStatus::Pending),
            "RINGING" => Some(VendorQueueStatus::Ringing),
            "REVIEWING" => Some(VendorQueueStatus::Reviewing),
            "REJECTED" => Some(VendorQueueStatus::Rejected),
            "ACCEPTED" => Some(VendorQueueStatus::Accepted),
            "TIMEOUT" => Some(VendorQueueStatus::Timeout),
            "SKIPPED" => Some(VendorQueueStatus::Skipped),
            _ => None,
        }
    }

    /// Whether a transition from `self` to `next` is legal. `Pending` may
    /// move to `Ringing` or `Skipped`; `Ringing` may move to `Reviewing`,
    /// `Rejected`, `Accepted`, or `Timeout`; `Reviewing` may move to
    /// `Rejected`, `Accepted`, or `Timeout` — a vendor who opened the
    /// incoming-call screen and simply doesn't answer hits the same timeout
    /// path as one still `Ringing`
    /// (`crates/legacy/src/services/call/sequential_routing_service.rs:439-466`'s
    /// `handle_vendor_timeout` only guards against `Accepted`, not
    /// `Reviewing`). Every other state is terminal for this attempt.
    pub fn can_transition_to(self, next: VendorQueueStatus) -> bool {
        use VendorQueueStatus::*;
        matches!(
            (self, next),
            (Pending, Ringing | Skipped)
                | (Ringing, Reviewing | Rejected | Accepted | Timeout)
                | (Reviewing, Rejected | Accepted | Timeout)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for s in [
            VendorQueueStatus::Pending,
            VendorQueueStatus::Ringing,
            VendorQueueStatus::Reviewing,
            VendorQueueStatus::Rejected,
            VendorQueueStatus::Accepted,
            VendorQueueStatus::Timeout,
            VendorQueueStatus::Skipped,
        ] {
            assert_eq!(VendorQueueStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(VendorQueueStatus::parse("???"), None);
    }

    #[test]
    fn transition_matrix_matches_the_dispatch_lifecycle() {
        use VendorQueueStatus::*;
        let all = [
            Pending, Ringing, Reviewing, Rejected, Accepted, Timeout, Skipped,
        ];
        for from in all {
            for to in all {
                let allowed = from.can_transition_to(to);
                let expected = match from {
                    Pending => matches!(to, Ringing | Skipped),
                    Ringing => matches!(to, Reviewing | Rejected | Accepted | Timeout),
                    Reviewing => matches!(to, Rejected | Accepted | Timeout),
                    Rejected | Accepted | Timeout | Skipped => false,
                };
                assert_eq!(allowed, expected, "{from:?} -> {to:?}");
            }
        }
    }
}
