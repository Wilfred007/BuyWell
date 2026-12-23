//! The [`OfferStatus`] value object: shared lifecycle for instant-product
//! and instant-service offers sent in chat.

/// An instant-product or instant-service offer's response lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferStatus {
    /// Sent, awaiting the recipient's response.
    Pending,
    /// The recipient accepted.
    Accepted,
    /// The recipient declined.
    Declined,
    /// Never responded to before `expires_at`.
    Expired,
}

impl OfferStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            OfferStatus::Pending => "pending",
            OfferStatus::Accepted => "accepted",
            OfferStatus::Declined => "declined",
            OfferStatus::Expired => "expired",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(OfferStatus::Pending),
            "accepted" => Some(OfferStatus::Accepted),
            "declined" => Some(OfferStatus::Declined),
            "expired" => Some(OfferStatus::Expired),
            _ => None,
        }
    }

    /// Whether this status may transition to `next`. Only `Pending` may
    /// move, and only forward — once responded to (or expired), an offer is
    /// terminal.
    pub fn can_transition_to(&self, next: Self) -> bool {
        matches!(
            (self, next),
            (OfferStatus::Pending, OfferStatus::Accepted)
                | (OfferStatus::Pending, OfferStatus::Declined)
                | (OfferStatus::Pending, OfferStatus::Expired)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for s in [
            OfferStatus::Pending,
            OfferStatus::Accepted,
            OfferStatus::Declined,
            OfferStatus::Expired,
        ] {
            assert_eq!(OfferStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(OfferStatus::parse("???"), None);
    }

    #[test]
    fn only_pending_may_transition() {
        assert!(OfferStatus::Pending.can_transition_to(OfferStatus::Accepted));
        assert!(OfferStatus::Pending.can_transition_to(OfferStatus::Declined));
        assert!(!OfferStatus::Accepted.can_transition_to(OfferStatus::Declined));
        assert!(!OfferStatus::Declined.can_transition_to(OfferStatus::Accepted));
        assert!(!OfferStatus::Expired.can_transition_to(OfferStatus::Accepted));
    }
}
