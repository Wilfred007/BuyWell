//! [`GetProfile`]: read the caller's own profile.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::identity::{User, UserRepository};

use crate::error::UseCaseError;

/// Reads a user's profile by id. Thin: one repository call, one error case.
pub struct GetProfile {
    repo: Arc<dyn UserRepository>,
}

impl GetProfile {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn UserRepository>) -> Self {
        Self { repo }
    }

    /// Fetch the user (and its `profile`) by id.
    ///
    /// # Errors
    /// [`UseCaseError::UserNotFound`] if `user_id` does not resolve — should
    /// not happen for an authenticated caller reading their own record; see
    /// the variant's own doc comment for why this is a 500, not a 404.
    pub async fn execute(&self, user_id: UserId) -> Result<User, UseCaseError> {
        self.repo
            .find_by_id(user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::{FakeUserRepository, Store};
    use chrono::{TimeZone, Utc};
    use kudicall_domain::identity::{PhoneNumber, User as DomainUser};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seeded_store_with_one_user() -> (Arc<Mutex<Store>>, UserId) {
        let id = UserId::generate();
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let user = DomainUser::register(id, phone, t0());
        let store = Arc::new(Mutex::new(Store {
            users: vec![user],
            ..Default::default()
        }));
        (store, id)
    }

    #[tokio::test]
    async fn returns_the_user_when_it_exists() {
        let (store, id) = seeded_store_with_one_user();
        let uc = GetProfile::new(Arc::new(FakeUserRepository { store }));
        let user = uc.execute(id).await.unwrap();
        assert_eq!(user.id, id);
    }

    #[tokio::test]
    async fn errors_when_the_user_does_not_exist() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = GetProfile::new(Arc::new(FakeUserRepository { store }));
        let err = uc.execute(UserId::generate()).await.unwrap_err();
        assert!(matches!(err, UseCaseError::UserNotFound));
    }
}
