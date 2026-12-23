//! The activity types tracked for the promotion leaderboard, and the point
//! weight / per-day cap each carries.
//!
//! Weights and caps live here, as one method per concern, rather than
//! scattered through every use case that records an event — retuning a
//! weight later means editing one match arm, not hunting call sites.

/// One kind of qualifying action for the promotion leaderboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivityActionType {
    /// A message sent into any conversation.
    MessageSent,
    /// A call that was actually accepted and connected, not merely dialed.
    CallConnected,
    /// An order the actor completed as its buyer (`ConfirmDelivery`).
    OrderCompletedAsBuyer,
    /// An order the actor fulfilled as the selling store's owner.
    OrderFulfilledAsVendor,
    /// A store the actor created.
    StoreCreated,
    /// A product or service the actor listed in their store.
    ItemListed,
    /// A store review the actor wrote.
    StoreReviewWritten,
}

impl ActivityActionType {
    /// Points awarded for one occurrence of this action.
    pub fn points(self) -> i32 {
        match self {
            Self::MessageSent => 1,
            Self::CallConnected => 5,
            Self::OrderCompletedAsBuyer => 15,
            Self::OrderFulfilledAsVendor => 15,
            Self::StoreCreated => 25,
            Self::ItemListed => 5,
            Self::StoreReviewWritten => 3,
        }
    }

    /// The most occurrences of this action that count toward the
    /// leaderboard for one user on one UTC calendar day — an anti-farming
    /// guard for actions cheap to repeat. `None` means uncapped, reserved
    /// for actions already rate-limited by a real transaction (an order
    /// cannot be completed twice).
    pub fn daily_cap(self) -> Option<u32> {
        match self {
            Self::MessageSent => Some(20),
            Self::CallConnected => Some(10),
            Self::OrderCompletedAsBuyer => None,
            Self::OrderFulfilledAsVendor => None,
            Self::StoreCreated => Some(1),
            Self::ItemListed => Some(10),
            Self::StoreReviewWritten => Some(5),
        }
    }

    /// The stable text form persisted in the `action_type` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MessageSent => "message_sent",
            Self::CallConnected => "call_connected",
            Self::OrderCompletedAsBuyer => "order_completed_as_buyer",
            Self::OrderFulfilledAsVendor => "order_fulfilled_as_vendor",
            Self::StoreCreated => "store_created",
            Self::ItemListed => "item_listed",
            Self::StoreReviewWritten => "store_review_written",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`; the repository
    /// adapter maps that to a storage error rather than silently dropping
    /// the row.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "message_sent" => Some(Self::MessageSent),
            "call_connected" => Some(Self::CallConnected),
            "order_completed_as_buyer" => Some(Self::OrderCompletedAsBuyer),
            "order_fulfilled_as_vendor" => Some(Self::OrderFulfilledAsVendor),
            "store_created" => Some(Self::StoreCreated),
            "item_listed" => Some(Self::ItemListed),
            "store_review_written" => Some(Self::StoreReviewWritten),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_round_trips_through_its_text_form() {
        let all = [
            ActivityActionType::MessageSent,
            ActivityActionType::CallConnected,
            ActivityActionType::OrderCompletedAsBuyer,
            ActivityActionType::OrderFulfilledAsVendor,
            ActivityActionType::StoreCreated,
            ActivityActionType::ItemListed,
            ActivityActionType::StoreReviewWritten,
        ];
        for action in all {
            assert_eq!(ActivityActionType::parse(action.as_str()), Some(action));
        }
    }

    #[test]
    fn unknown_text_does_not_parse() {
        assert_eq!(ActivityActionType::parse("not_a_real_action"), None);
    }
}
