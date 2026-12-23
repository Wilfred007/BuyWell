//! The [`OrderStatus`] value object: an order's place in its lifecycle.

/// An order's lifecycle state. `Placed` is the only state either terminal
/// transition may start from — an order does not un-cancel or un-complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderStatus {
    /// Paid for, escrow holding the seller's share, awaiting delivery
    /// confirmation.
    Placed,
    /// The buyer confirmed delivery; escrow released to the seller.
    Completed,
    /// Cancelled before delivery; the buyer was refunded in full, including
    /// the platform fee.
    Cancelled,
}

impl OrderStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            OrderStatus::Placed => "placed",
            OrderStatus::Completed => "completed",
            OrderStatus::Cancelled => "cancelled",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "placed" => Some(OrderStatus::Placed),
            "completed" => Some(OrderStatus::Completed),
            "cancelled" => Some(OrderStatus::Cancelled),
            _ => None,
        }
    }

    /// Whether a transition from `self` to `next` is legal. Only `Placed` may
    /// move, and only to a terminal state.
    pub fn can_transition_to(self, next: OrderStatus) -> bool {
        matches!(
            (self, next),
            (
                OrderStatus::Placed,
                OrderStatus::Completed | OrderStatus::Cancelled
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
            OrderStatus::Placed,
            OrderStatus::Completed,
            OrderStatus::Cancelled,
        ] {
            assert_eq!(OrderStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(OrderStatus::parse("???"), None);
    }

    #[test]
    fn only_placed_may_transition_and_only_to_a_terminal_state() {
        let all = [
            OrderStatus::Placed,
            OrderStatus::Completed,
            OrderStatus::Cancelled,
        ];
        for from in all {
            for to in all {
                let allowed = from.can_transition_to(to);
                let expected = from == OrderStatus::Placed
                    && (to == OrderStatus::Completed || to == OrderStatus::Cancelled);
                assert_eq!(allowed, expected, "{from:?} -> {to:?}");
            }
        }
    }
}
