//! The [`CallStatus`] value object: a call's place in its lifecycle.

use std::fmt;

/// A call's lifecycle state. Sub-step A modeled this as
/// `Pending, Accepted, Declined, Ended`, grounded in the *original*
/// `20250515120000_create_calls_table.sql` column comment rather than the
/// literal strings the live code actually writes. Sub-step B1's grounding
/// pass found the real vocabulary differs — see
/// `artifacts/plans/2026-08-19-phase14-b1-app-calls.md` "Finding 3" for the
/// full citation trail (every `UPDATE calls SET status = ...` site read in
/// full across `control.rs`/`call_service.rs`/`bulk_dispatch.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallStatus {
    /// Ringing, awaiting the callee's response — the sole non-terminal
    /// state. Legacy's transient `'pending'` (a race window between two
    /// non-atomic `INSERT`/`UPDATE` statements) is not modeled: this new
    /// stack's `InitiateCall` writes the row already-`Ringing` in one call,
    /// closing the gap that produced `'pending'` in the first place.
    Ringing,
    /// The callee answered.
    Accepted,
    /// The callee declined before answering.
    Declined,
    /// Nobody accepted: a lost accept-race sibling row on a fan-out call, a
    /// hang-up/cancel while still `Ringing`, or (bulk dispatch only) a
    /// ranked queue exhausted with no acceptance. `Call::terminal_reason`
    /// records why, when known (bulk exhaustion only — a lost race or a bare
    /// hang-up has no reason string in legacy either).
    Missed,
    /// The call was accepted, then concluded normally.
    Ended,
}

impl CallStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            CallStatus::Ringing => "ringing",
            CallStatus::Accepted => "accepted",
            CallStatus::Declined => "declined",
            CallStatus::Missed => "missed",
            CallStatus::Ended => "ended",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`. Note this
    /// deliberately does **not** accept legacy's transient `"pending"` or
    /// the bulk-dispatch failure-reason strings (`"all_declined"` etc.) —
    /// those never reach this type; the repository adapter (sub-step C)
    /// maps the latter onto `Missed` + a `TerminalReason` before a `Call`
    /// is ever constructed.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ringing" => Some(CallStatus::Ringing),
            "accepted" => Some(CallStatus::Accepted),
            "declined" => Some(CallStatus::Declined),
            "missed" => Some(CallStatus::Missed),
            "ended" => Some(CallStatus::Ended),
            _ => None,
        }
    }

    /// Whether a transition from `self` to `next` is legal. `Ringing` may
    /// move to `Accepted`, `Declined`, or `Missed`; `Accepted` may only end.
    /// Every other state is terminal.
    pub fn can_transition_to(self, next: CallStatus) -> bool {
        matches!(
            (self, next),
            (
                CallStatus::Ringing,
                CallStatus::Accepted | CallStatus::Declined | CallStatus::Missed
            ) | (CallStatus::Accepted, CallStatus::Ended)
        )
    }
}

impl fmt::Display for CallStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for s in [
            CallStatus::Ringing,
            CallStatus::Accepted,
            CallStatus::Declined,
            CallStatus::Missed,
            CallStatus::Ended,
        ] {
            assert_eq!(CallStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(CallStatus::parse("pending"), None);
        assert_eq!(CallStatus::parse("???"), None);
    }

    #[test]
    fn transition_matrix_matches_the_dispatch_lifecycle() {
        let all = [
            CallStatus::Ringing,
            CallStatus::Accepted,
            CallStatus::Declined,
            CallStatus::Missed,
            CallStatus::Ended,
        ];
        for from in all {
            for to in all {
                let allowed = from.can_transition_to(to);
                let expected = match from {
                    CallStatus::Ringing => matches!(
                        to,
                        CallStatus::Accepted | CallStatus::Declined | CallStatus::Missed
                    ),
                    CallStatus::Accepted => to == CallStatus::Ended,
                    CallStatus::Declined | CallStatus::Missed | CallStatus::Ended => false,
                };
                assert_eq!(allowed, expected, "{from:?} -> {to:?}");
            }
        }
    }
}
