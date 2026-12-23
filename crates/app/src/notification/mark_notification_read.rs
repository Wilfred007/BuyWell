//! [`MarkNotificationRead`]: mark one of the caller's own notifications read.

use std::sync::Arc;

use kudicall_common::{NotificationId, UserId};
use kudicall_domain::notification::{Notification, NotificationRepository};

use crate::error::UseCaseError;

/// Marks one of `user_id`'s own notifications read. Idempotent.
pub struct MarkNotificationRead {
    repo: Arc<dyn NotificationRepository>,
}

impl MarkNotificationRead {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn NotificationRepository>) -> Self {
        Self { repo }
    }

    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`kudicall_domain::error::DomainError::NotificationNotFound`]`)`
    ///   if `id` doesn't exist or doesn't belong to `user_id`.
    pub async fn execute(
        &self,
        user_id: UserId,
        id: NotificationId,
    ) -> Result<Notification, UseCaseError> {
        Ok(self.repo.mark_read(user_id, id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_domain::error::DomainError;
    use kudicall_domain::notification::NotificationCategory;

    use super::*;
    use crate::notification::testing::{FakeNotificationRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn seeded(user_id: UserId) -> (SharedStore, NotificationId) {
        let id = NotificationId::generate();
        let notification = Notification::new(
            id,
            user_id,
            NotificationCategory::SystemAlert,
            "title".to_string(),
            "message".to_string(),
            Default::default(),
            t0(),
        );
        let store: SharedStore = Arc::new(Mutex::new(Store {
            notifications: vec![notification],
            ..Default::default()
        }));
        (store, id)
    }

    #[tokio::test]
    async fn marks_an_owned_notification_read() {
        let user_id = UserId::generate();
        let (store, id) = seeded(user_id);
        let uc = MarkNotificationRead::new(Arc::new(FakeNotificationRepository { store }));

        let marked = uc.execute(user_id, id).await.unwrap();
        assert!(marked.is_read());
    }

    #[tokio::test]
    async fn marking_an_already_read_notification_is_idempotent() {
        let user_id = UserId::generate();
        let (store, id) = seeded(user_id);
        let uc = MarkNotificationRead::new(Arc::new(FakeNotificationRepository {
            store: store.clone(),
        }));

        let first = uc.execute(user_id, id).await.unwrap();
        let second = uc.execute(user_id, id).await.unwrap();
        assert_eq!(first.read_at, second.read_at);
    }

    #[tokio::test]
    async fn marking_an_unknown_id_returns_not_found() {
        let user_id = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let uc = MarkNotificationRead::new(Arc::new(FakeNotificationRepository { store }));

        let err = uc
            .execute(user_id, NotificationId::generate())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotificationNotFound)
        ));
    }

    #[tokio::test]
    async fn marking_another_users_notification_returns_not_found_not_silent_success() {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let (store, id) = seeded(owner);
        let uc = MarkNotificationRead::new(Arc::new(FakeNotificationRepository { store }));

        let err = uc.execute(attacker, id).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotificationNotFound)
        ));
    }
}
