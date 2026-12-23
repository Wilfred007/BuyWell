//! The [`RoutingSessionStatus`] and [`TerminalReason`] value objects: a
//! routing session's place in its lifecycle, and why it stopped.

/// A routing session's state. Mirrors `routing_sessions.status`'s final
/// `CHECK` constraint
/// (`crates/legacy/migrations/20260716000009_add_batch_dispatch_fields.sql`,
/// which replaced the original 5-value constraint with this 7-value one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutingSessionStatus {
    /// The candidate queue was built and returned to the client
    /// (`POST /v1/calls/batch-candidates`) but ringing has not started.
    Previewed,
    /// The current position is being rung.
    Ringing,
    /// The current vendor opened the incoming-call screen.
    Reviewing,
    /// A vendor accepted; the call connected. Terminal — legacy's own
    /// `is_finished()` (`crates/legacy/src/models/call/routing_session.rs:127-134`)
    /// treats `Connected` as a terminal state alongside `Cancelled` and
    /// `Finished`, and the accept path (`routing_session_service.rs:200-225`'s
    /// `set_accepted_attempt`) writes `status='CONNECTED'` together with
    /// `finished_at` in the same statement — there is no legal transition
    /// out of it.
    Connected,
    /// The customer cancelled before any vendor accepted.
    Cancelled,
    /// A legal value of the `status` column's `CHECK` constraint
    /// (`routing_sessions_status_check` in
    /// `20260716000009_add_batch_dispatch_fields.sql`) that no live legacy
    /// code path durably persists: legacy's two write sites for `FINISHED`
    /// (`sequential_routing_service.rs:90` and `:136`) are both immediately
    /// overwritten to `EXHAUSTED` by `set_terminal_reason` before the
    /// session is ever read back in this state. Kept here so this domain
    /// model matches the DB schema's full legal vocabulary, not because any
    /// exercised path reaches it.
    Finished,
    /// Every vendor in the queue was tried with no acceptance.
    Exhausted,
}

impl RoutingSessionStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            RoutingSessionStatus::Previewed => "PREVIEWED",
            RoutingSessionStatus::Ringing => "RINGING",
            RoutingSessionStatus::Reviewing => "REVIEWING",
            RoutingSessionStatus::Connected => "CONNECTED",
            RoutingSessionStatus::Cancelled => "CANCELLED",
            RoutingSessionStatus::Finished => "FINISHED",
            RoutingSessionStatus::Exhausted => "EXHAUSTED",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "PREVIEWED" => Some(RoutingSessionStatus::Previewed),
            "RINGING" => Some(RoutingSessionStatus::Ringing),
            "REVIEWING" => Some(RoutingSessionStatus::Reviewing),
            "CONNECTED" => Some(RoutingSessionStatus::Connected),
            "CANCELLED" => Some(RoutingSessionStatus::Cancelled),
            "FINISHED" => Some(RoutingSessionStatus::Finished),
            "EXHAUSTED" => Some(RoutingSessionStatus::Exhausted),
            _ => None,
        }
    }

    /// Whether a transition from `self` to `next` is legal.
    /// `Connected`/`Cancelled`/`Finished`/`Exhausted` are terminal — none of
    /// them has a legal outgoing transition.
    pub fn can_transition_to(self, next: RoutingSessionStatus) -> bool {
        use RoutingSessionStatus::*;
        matches!(
            (self, next),
            (Previewed, Ringing | Cancelled)
                | (Ringing, Reviewing | Connected | Cancelled | Exhausted)
                | (Reviewing, Connected | Ringing | Cancelled | Exhausted)
        )
    }
}

/// Why a routing session stopped. Mirrors
/// `routing_sessions_terminal_reason_check`
/// (`20260716000009_add_batch_dispatch_fields.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalReason {
    /// Every vendor tried declined.
    AllDeclined,
    /// Every vendor tried timed out with no response.
    AllTimedOut,
    /// The queue had no candidates to try in the first place.
    NoVendorsAvailable,
    /// A mix of declines and timeouts across the queue.
    Mixed,
    /// The customer cancelled.
    Cancelled,
    /// A vendor accepted.
    Accepted,
}

impl TerminalReason {
    /// The stable text form persisted in the `terminal_reason` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            TerminalReason::AllDeclined => "all_declined",
            TerminalReason::AllTimedOut => "all_timed_out",
            TerminalReason::NoVendorsAvailable => "no_vendors_available",
            TerminalReason::Mixed => "mixed",
            TerminalReason::Cancelled => "cancelled",
            TerminalReason::Accepted => "accepted",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "all_declined" => Some(TerminalReason::AllDeclined),
            "all_timed_out" => Some(TerminalReason::AllTimedOut),
            "no_vendors_available" => Some(TerminalReason::NoVendorsAvailable),
            "mixed" => Some(TerminalReason::Mixed),
            "cancelled" => Some(TerminalReason::Cancelled),
            "accepted" => Some(TerminalReason::Accepted),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_through_text() {
        for s in [
            RoutingSessionStatus::Previewed,
            RoutingSessionStatus::Ringing,
            RoutingSessionStatus::Reviewing,
            RoutingSessionStatus::Connected,
            RoutingSessionStatus::Cancelled,
            RoutingSessionStatus::Finished,
            RoutingSessionStatus::Exhausted,
        ] {
            assert_eq!(RoutingSessionStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(RoutingSessionStatus::parse("???"), None);
    }

    #[test]
    fn transition_matrix_matches_the_dispatch_lifecycle() {
        use RoutingSessionStatus::*;
        let all = [
            Previewed, Ringing, Reviewing, Connected, Cancelled, Finished, Exhausted,
        ];
        for from in all {
            for to in all {
                let allowed = from.can_transition_to(to);
                let expected = match from {
                    Previewed => matches!(to, Ringing | Cancelled),
                    Ringing => matches!(to, Reviewing | Connected | Cancelled | Exhausted),
                    Reviewing => matches!(to, Connected | Ringing | Cancelled | Exhausted),
                    Connected | Cancelled | Finished | Exhausted => false,
                };
                assert_eq!(allowed, expected, "{from:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn terminal_reason_round_trips_through_text() {
        for r in [
            TerminalReason::AllDeclined,
            TerminalReason::AllTimedOut,
            TerminalReason::NoVendorsAvailable,
            TerminalReason::Mixed,
            TerminalReason::Cancelled,
            TerminalReason::Accepted,
        ] {
            assert_eq!(TerminalReason::parse(r.as_str()), Some(r));
        }
        assert_eq!(TerminalReason::parse("???"), None);
    }
}
