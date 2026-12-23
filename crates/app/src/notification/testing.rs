//! In-memory fakes implementing the notification ports, for use-case unit
//! tests.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kudicall_common::{DeviceTokenId, NotificationId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{
    DeviceIdentifier, DeviceToken, DeviceTokenRepository, FeedFilter, FeedPage, FeedPageRequest,
    Notification, NotificationPreferences, NotificationPreferencesRepository,
    NotificationRepository, TokenKind,
};

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Stored device tokens.
    pub device_tokens: Vec<DeviceToken>,
    /// Stored notification preferences.
    pub preferences: Vec<NotificationPreferences>,
    /// Stored notifications, in insertion order.
    pub notifications: Vec<Notification>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`DeviceTokenRepository`].
pub struct FakeDeviceTokenRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl DeviceTokenRepository for FakeDeviceTokenRepository {
    async fn register(&self, token: &DeviceToken) -> Result<DeviceToken, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store.device_tokens.iter_mut().find(|t| {
            t.user_id == token.user_id
                && t.device_identifier == token.device_identifier
                && t.kind == token.kind
        }) {
            slot.platform = token.platform;
            slot.token = token.token.clone();
            slot.updated_at = token.updated_at;
            Ok(slot.clone())
        } else {
            store.device_tokens.push(token.clone());
            Ok(token.clone())
        }
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<DeviceToken>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .device_tokens
            .iter()
            .filter(|t| t.user_id == user_id)
            .cloned()
            .collect())
    }

    async fn revoke(&self, user_id: UserId, id: DeviceTokenId) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let before = store.device_tokens.len();
        store
            .device_tokens
            .retain(|t| !(t.user_id == user_id && t.id == id));
        if store.device_tokens.len() == before {
            return Err(DomainError::DeviceTokenNotFound);
        }
        Ok(())
    }

    async fn revoke_by_device_identifier(
        &self,
        user_id: UserId,
        device_identifier: &DeviceIdentifier,
        kind: Option<TokenKind>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let before = store.device_tokens.len();
        store.device_tokens.retain(|t| {
            !(t.user_id == user_id
                && &t.device_identifier == device_identifier
                && kind.is_none_or(|k| t.kind == k))
        });
        if store.device_tokens.len() == before {
            return Err(DomainError::DeviceTokenNotFound);
        }
        Ok(())
    }
}

/// In-memory [`NotificationPreferencesRepository`].
pub struct FakeNotificationPreferencesRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl NotificationPreferencesRepository for FakeNotificationPreferencesRepository {
    async fn get_or_default(
        &self,
        user_id: UserId,
    ) -> Result<NotificationPreferences, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .preferences
            .iter()
            .find(|p| p.user_id == user_id)
            .cloned()
            .unwrap_or_else(|| NotificationPreferences::default_for(user_id)))
    }

    async fn update(
        &self,
        prefs: &NotificationPreferences,
    ) -> Result<NotificationPreferences, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store
            .preferences
            .iter_mut()
            .find(|p| p.user_id == prefs.user_id)
        {
            *slot = prefs.clone();
        } else {
            store.preferences.push(prefs.clone());
        }
        Ok(prefs.clone())
    }
}

/// In-memory [`NotificationRepository`].
pub struct FakeNotificationRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl NotificationRepository for FakeNotificationRepository {
    async fn create(&self, notification: &Notification) -> Result<Notification, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.notifications.push(notification.clone());
        Ok(notification.clone())
    }

    async fn list_for_user(
        &self,
        user_id: UserId,
        filter: FeedFilter,
        page: FeedPageRequest,
    ) -> Result<FeedPage<Notification>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let mut matching: Vec<Notification> = store
            .notifications
            .iter()
            .filter(|n| n.user_id == user_id)
            .filter(|n| filter.is_read.is_none_or(|want| n.is_read() == want))
            .cloned()
            .collect();
        matching.sort_by_key(|n| std::cmp::Reverse(n.created_at));

        let total = matching.len() as u64;
        let unread_total = store
            .notifications
            .iter()
            .filter(|n| n.user_id == user_id && !n.is_read())
            .count() as u64;

        let start = page.offset() as usize;
        let items = matching
            .into_iter()
            .skip(start)
            .take(page.per_page() as usize)
            .collect();

        Ok(FeedPage {
            items,
            page: page.page(),
            per_page: page.per_page(),
            total,
            unread_total,
        })
    }

    async fn mark_read(
        &self,
        user_id: UserId,
        id: NotificationId,
    ) -> Result<Notification, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let notification = store
            .notifications
            .iter_mut()
            .find(|n| n.id == id && n.user_id == user_id)
            .ok_or(DomainError::NotificationNotFound)?;
        if notification.read_at.is_none() {
            notification.read_at = Some(chrono::Utc::now());
        }
        Ok(notification.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_token_fake_is_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _repo: &dyn DeviceTokenRepository = &FakeDeviceTokenRepository { store };
    }

    #[test]
    fn preferences_fake_is_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _repo: &dyn NotificationPreferencesRepository =
            &FakeNotificationPreferencesRepository { store };
    }

    #[test]
    fn notification_fake_is_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _repo: &dyn NotificationRepository = &FakeNotificationRepository { store };
    }
}
