//! The [`Notification`] entity: one in-app feed entry.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use kudicall_common::{NotificationId, UserId};

/// The event category a notification belongs to. Mirrors the legacy
/// `NotificationType` enum's *effective* set (the categories legacy actually
/// still creates notifications for) rather than its full historical list —
/// team/permission/store-clone categories belong to features this plan's
/// dead/orphan and D05/D14 units decide the fate of separately, and are not
/// reintroduced here speculatively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationCategory {
    /// An order's status changed.
    OrderStatusUpdate,
    /// A promotional/marketing message.
    PromotionalOffer,
    /// Someone liked or updated a product the user can act on.
    ProductAlert,
    /// Marketplace post activity (likes, comments, etc).
    PostActivity,
    /// A new chat message arrived.
    ChatMessage,
    /// A wallet deposit landed.
    WalletDeposit,
    /// A wallet withdrawal was processed.
    WalletWithdrawal,
    /// A wallet transfer was sent.
    WalletTransferSent,
    /// A wallet transfer was received.
    WalletTransferReceived,
    /// The wallet balance dropped below a low-balance threshold.
    WalletLowBalance,
    /// An incoming call.
    IncomingCall,
    /// A system-level alert with no finer category.
    SystemAlert,
}

impl NotificationCategory {
    /// The stable wire/storage string for this category.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OrderStatusUpdate => "ORDER_STATUS_UPDATE",
            Self::PromotionalOffer => "PROMOTIONAL_OFFER",
            Self::ProductAlert => "PRODUCT_ALERT",
            Self::PostActivity => "POST_ACTIVITY",
            Self::ChatMessage => "CHAT_MESSAGE",
            Self::WalletDeposit => "WALLET_DEPOSIT",
            Self::WalletWithdrawal => "WALLET_WITHDRAWAL",
            Self::WalletTransferSent => "WALLET_TRANSFER_SENT",
            Self::WalletTransferReceived => "WALLET_TRANSFER_RECEIVED",
            Self::WalletLowBalance => "WALLET_LOW_BALANCE",
            Self::IncomingCall => "INCOMING_CALL",
            Self::SystemAlert => "SYSTEM_ALERT",
        }
    }

    /// Parse the stable wire/storage string back into a category.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "ORDER_STATUS_UPDATE" => Some(Self::OrderStatusUpdate),
            "PROMOTIONAL_OFFER" => Some(Self::PromotionalOffer),
            "PRODUCT_ALERT" => Some(Self::ProductAlert),
            "POST_ACTIVITY" => Some(Self::PostActivity),
            "CHAT_MESSAGE" => Some(Self::ChatMessage),
            "WALLET_DEPOSIT" => Some(Self::WalletDeposit),
            "WALLET_WITHDRAWAL" => Some(Self::WalletWithdrawal),
            "WALLET_TRANSFER_SENT" => Some(Self::WalletTransferSent),
            "WALLET_TRANSFER_RECEIVED" => Some(Self::WalletTransferReceived),
            "WALLET_LOW_BALANCE" => Some(Self::WalletLowBalance),
            "INCOMING_CALL" => Some(Self::IncomingCall),
            "SYSTEM_ALERT" => Some(Self::SystemAlert),
            _ => None,
        }
    }

    /// The [`NotificationPreferences`](super::super::NotificationPreferences)
    /// column this category is gated by, mirroring legacy's
    /// `create_notification` mapping exactly. `None` means the category is
    /// never suppressed — legacy's `_ => ""` fallthrough, which in practice
    /// covers wallet-movement and call alerts a user should never silently
    /// miss.
    pub const fn preference_gate(self) -> Option<PreferenceGate> {
        match self {
            Self::ProductAlert => Some(PreferenceGate::ProductAlerts),
            Self::WalletTransferSent | Self::WalletTransferReceived => {
                Some(PreferenceGate::WalletTransactions)
            }
            Self::ChatMessage => Some(PreferenceGate::ChatMessages),
            Self::OrderStatusUpdate
            | Self::PromotionalOffer
            | Self::PostActivity
            | Self::WalletDeposit
            | Self::WalletWithdrawal
            | Self::WalletLowBalance
            | Self::IncomingCall
            | Self::SystemAlert => None,
        }
    }
}

/// Which [`NotificationPreferences`](super::super::NotificationPreferences)
/// boolean gates a category's creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferenceGate {
    /// Gated by `NotificationPreferences::product_alerts`.
    ProductAlerts,
    /// Gated by `NotificationPreferences::wallet_transactions`.
    WalletTransactions,
    /// Gated by `NotificationPreferences::chat_messages`.
    ChatMessages,
}

/// One in-app notification feed entry, owned by exactly one user.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    /// This notification's identifier.
    pub id: NotificationId,
    /// The user this notification belongs to. Every read/mutation is scoped
    /// to this field — no notification is ever visible cross-user.
    pub user_id: UserId,
    /// The event category, used for client-side iconography and the
    /// preference gate at creation time.
    pub category: NotificationCategory,
    /// Short, user-facing title.
    pub title: String,
    /// User-facing body text.
    pub message: String,
    /// Opaque key/value payload (e.g. an order id to deep-link to).
    /// Producer-defined; the feed itself does not interpret it. A flat map,
    /// not `serde_json::Value` — keeps this entity's signature domain-only,
    /// matching `PushPayload::data`'s same reasoning.
    pub metadata: BTreeMap<String, String>,
    /// When the user marked this read, if they have.
    pub read_at: Option<DateTime<Utc>>,
    /// When this notification was created.
    pub created_at: DateTime<Utc>,
}

impl Notification {
    /// Construct a freshly-created, unread notification. `id` and
    /// `created_at` are supplied by the caller (an app-layer use case with
    /// an injected id generator and [`Clock`](kudicall_common::Clock)),
    /// matching `Address::new`'s same shape.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        id: NotificationId,
        user_id: UserId,
        category: NotificationCategory,
        title: String,
        message: String,
        metadata: BTreeMap<String, String>,
        created_at: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            user_id,
            category,
            title,
            message,
            metadata,
            read_at: None,
            created_at,
        }
    }

    /// Whether the user has read this notification.
    pub const fn is_read(&self) -> bool {
        self.read_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_round_trips_through_its_wire_string() {
        let categories = [
            NotificationCategory::OrderStatusUpdate,
            NotificationCategory::PromotionalOffer,
            NotificationCategory::ProductAlert,
            NotificationCategory::PostActivity,
            NotificationCategory::ChatMessage,
            NotificationCategory::WalletDeposit,
            NotificationCategory::WalletWithdrawal,
            NotificationCategory::WalletTransferSent,
            NotificationCategory::WalletTransferReceived,
            NotificationCategory::WalletLowBalance,
            NotificationCategory::IncomingCall,
            NotificationCategory::SystemAlert,
        ];
        for category in categories {
            assert_eq!(
                NotificationCategory::parse(category.as_str()),
                Some(category)
            );
        }
    }

    #[test]
    fn an_unknown_wire_string_does_not_parse() {
        assert_eq!(NotificationCategory::parse("NOT_A_REAL_CATEGORY"), None);
    }

    #[test]
    fn preference_gate_matches_legacy_create_notification_mapping() {
        assert_eq!(
            NotificationCategory::ProductAlert.preference_gate(),
            Some(PreferenceGate::ProductAlerts)
        );
        assert_eq!(
            NotificationCategory::WalletTransferSent.preference_gate(),
            Some(PreferenceGate::WalletTransactions)
        );
        assert_eq!(
            NotificationCategory::WalletTransferReceived.preference_gate(),
            Some(PreferenceGate::WalletTransactions)
        );
        assert_eq!(
            NotificationCategory::ChatMessage.preference_gate(),
            Some(PreferenceGate::ChatMessages)
        );
    }

    #[test]
    fn wallet_deposit_and_withdrawal_and_incoming_call_are_never_gated() {
        assert_eq!(NotificationCategory::WalletDeposit.preference_gate(), None);
        assert_eq!(
            NotificationCategory::WalletWithdrawal.preference_gate(),
            None
        );
        assert_eq!(NotificationCategory::IncomingCall.preference_gate(), None);
        assert_eq!(NotificationCategory::SystemAlert.preference_gate(), None);
    }

    #[test]
    fn is_read_reflects_read_at() {
        let mut n = Notification {
            id: NotificationId::generate(),
            user_id: UserId::generate(),
            category: NotificationCategory::SystemAlert,
            title: "t".to_string(),
            message: "m".to_string(),
            metadata: BTreeMap::new(),
            read_at: None,
            created_at: Utc::now(),
        };
        assert!(!n.is_read());
        n.read_at = Some(Utc::now());
        assert!(n.is_read());
    }
}
