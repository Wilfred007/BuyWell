//! The [`NotificationPreferences`] entity: per-category push toggles.

use kudicall_common::UserId;

/// Per-category push toggles. Every user effectively has one, defaulting to
/// all-enabled — no row need exist until the user changes something (see
/// [`NotificationPreferencesRepository::get_or_default`](
/// super::super::port::NotificationPreferencesRepository::get_or_default)
/// for why reading this never writes one). No timestamps: a default value
/// has never been persisted, so a `created_at`/`updated_at` on it would have
/// to be fabricated at read time — dishonest data for a field nothing in
/// scope actually needs surfaced. The table keeps the columns for
/// ops/debugging; this entity simply doesn't carry them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPreferences {
    /// The user these preferences belong to.
    pub user_id: UserId,
    /// Order status change notifications.
    pub order_status_updates: bool,
    /// Promotional/marketing notifications.
    pub promotional_offers: bool,
    /// Product/catalog alert notifications.
    pub product_alerts: bool,
    /// Marketplace post-activity notifications.
    pub post_activities: bool,
    /// New chat message notifications.
    pub chat_messages: bool,
    /// Wallet transaction notifications.
    pub wallet_transactions: bool,
}

impl NotificationPreferences {
    /// The not-yet-persisted default: every category enabled. A pure value
    /// construction — no `Clock`, no I/O.
    pub fn default_for(user_id: UserId) -> Self {
        Self {
            user_id,
            order_status_updates: true,
            promotional_offers: true,
            product_alerts: true,
            post_activities: true,
            chat_messages: true,
            wallet_transactions: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_for_enables_every_category() {
        let prefs = NotificationPreferences::default_for(UserId::generate());
        assert!(prefs.order_status_updates);
        assert!(prefs.promotional_offers);
        assert!(prefs.product_alerts);
        assert!(prefs.post_activities);
        assert!(prefs.chat_messages);
        assert!(prefs.wallet_transactions);
    }
}
