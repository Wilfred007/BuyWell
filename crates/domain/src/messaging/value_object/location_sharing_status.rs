//! The [`LocationSharingStatus`] value object: a location-sharing session's
//! place in its lifecycle. Mirrors legacy's
//! `location_sharing_sessions.status` column vocabulary (`active`/`paused`/
//! `ended`).

/// A location-sharing session's lifecycle state. `Ended` is the sole
/// terminal state — legacy never revives an ended session, and this rebuild
/// keeps that rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationSharingStatus {
    /// Live: the sharer may post updates, the recipient may read them.
    Active,
    /// Temporarily suspended by the sharer. No updates accepted; can resume
    /// or end.
    Paused,
    /// Terminal — stopped by the sharer, or (future work) expired.
    Ended,
}

impl LocationSharingStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            LocationSharingStatus::Active => "active",
            LocationSharingStatus::Paused => "paused",
            LocationSharingStatus::Ended => "ended",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(LocationSharingStatus::Active),
            "paused" => Some(LocationSharingStatus::Paused),
            "ended" => Some(LocationSharingStatus::Ended),
            _ => None,
        }
    }

    /// Whether a transition from `self` to `next` is legal: `Active` may
    /// pause or end; `Paused` may resume (back to `Active`) or end; `Ended`
    /// is terminal.
    pub fn can_transition_to(self, next: LocationSharingStatus) -> bool {
        matches!(
            (self, next),
            (
                LocationSharingStatus::Active,
                LocationSharingStatus::Paused | LocationSharingStatus::Ended
            ) | (
                LocationSharingStatus::Paused,
                LocationSharingStatus::Active | LocationSharingStatus::Ended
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
            LocationSharingStatus::Active,
            LocationSharingStatus::Paused,
            LocationSharingStatus::Ended,
        ] {
            assert_eq!(LocationSharingStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(LocationSharingStatus::parse("???"), None);
    }

    #[test]
    fn active_can_pause_or_end() {
        assert!(LocationSharingStatus::Active.can_transition_to(LocationSharingStatus::Paused));
        assert!(LocationSharingStatus::Active.can_transition_to(LocationSharingStatus::Ended));
        assert!(!LocationSharingStatus::Active.can_transition_to(LocationSharingStatus::Active));
    }

    #[test]
    fn paused_can_resume_or_end() {
        assert!(LocationSharingStatus::Paused.can_transition_to(LocationSharingStatus::Active));
        assert!(LocationSharingStatus::Paused.can_transition_to(LocationSharingStatus::Ended));
        assert!(!LocationSharingStatus::Paused.can_transition_to(LocationSharingStatus::Paused));
    }

    #[test]
    fn ended_is_terminal() {
        assert!(!LocationSharingStatus::Ended.can_transition_to(LocationSharingStatus::Active));
        assert!(!LocationSharingStatus::Ended.can_transition_to(LocationSharingStatus::Paused));
        assert!(!LocationSharingStatus::Ended.can_transition_to(LocationSharingStatus::Ended));
    }
}
