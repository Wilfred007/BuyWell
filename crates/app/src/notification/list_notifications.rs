//! [`ListNotifications`]: read one page of the caller's own notification
//! feed.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::notification::{
    FeedFilter, FeedPage, FeedPageRequest, Notification, NotificationRepository,
};

use crate::error::UseCaseError;

/// Reads one page of `user_id`'s own notifications, newest first.
pub struct ListNotifications {
    repo: Arc<dyn NotificationRepository>,
}

impl ListNotifications {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn NotificationRepository>) -> Self {
        Self { repo }
    }

    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`kudicall_domain::error::DomainError::InvalidNotificationPagination`]`)`
    ///   if `page`/`per_page` are out of range.
    pub async fn execute(
        &self,
        user_id: UserId,
        filter: FeedFilter,
        page: FeedPageRequest,
    ) -> Result<FeedPage<Notification>, UseCaseError> {
        Ok(self.repo.list_for_user(user_id, filter, page).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::NotificationId;
    use kudicall_domain::notification::NotificationCategory;

    use super::*;
    use crate::notification::testing::{FakeNotificationRepository, SharedStore, Store};

    fn notification(user_id: UserId, created_at: chrono::DateTime<chrono::Utc>) -> Notification {
        Notification::new(
            NotificationId::generate(),
            user_id,
            NotificationCategory::SystemAlert,
            "title".to_string(),
            "message".to_string(),
            Default::default(),
            created_at,
        )
    }

    fn t(offset_secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000 + offset_secs, 0).unwrap()
    }

    #[tokio::test]
    async fn returns_only_the_calling_users_notifications() {
        let user_id = UserId::generate();
        let other_user = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            notifications: vec![notification(user_id, t(0)), notification(other_user, t(1))],
            ..Default::default()
        }));
        let uc = ListNotifications::new(Arc::new(FakeNotificationRepository { store }));

        let page = uc
            .execute(
                user_id,
                FeedFilter::default(),
                FeedPageRequest::new(1, 10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].user_id, user_id);
        assert_eq!(page.total, 1);
    }

    #[tokio::test]
    async fn newest_notifications_come_first() {
        let user_id = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            notifications: vec![notification(user_id, t(0)), notification(user_id, t(10))],
            ..Default::default()
        }));
        let uc = ListNotifications::new(Arc::new(FakeNotificationRepository { store }));

        let page = uc
            .execute(
                user_id,
                FeedFilter::default(),
                FeedPageRequest::new(1, 10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.items[0].created_at, t(10));
        assert_eq!(page.items[1].created_at, t(0));
    }

    #[tokio::test]
    async fn unread_total_ignores_the_is_read_filter() {
        let user_id = UserId::generate();
        let mut read_one = notification(user_id, t(0));
        read_one.read_at = Some(t(1));
        let store: SharedStore = Arc::new(Mutex::new(Store {
            notifications: vec![read_one, notification(user_id, t(2))],
            ..Default::default()
        }));
        let uc = ListNotifications::new(Arc::new(FakeNotificationRepository { store }));

        let page = uc
            .execute(
                user_id,
                FeedFilter {
                    is_read: Some(true),
                },
                FeedPageRequest::new(1, 10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.unread_total, 1);
    }
}
