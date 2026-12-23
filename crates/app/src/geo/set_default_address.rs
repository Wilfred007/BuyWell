//! [`SetDefaultAddress`]: mark one of the caller's own saved delivery
//! addresses as the default.

use std::sync::Arc;

use kudicall_common::{AddressId, UserId};
use kudicall_domain::geo::{Address, AddressRepository};

use crate::error::UseCaseError;

/// Marks one of the caller's own addresses as the default, unsetting any
/// previous one.
pub struct SetDefaultAddress {
    repo: Arc<dyn AddressRepository>,
}

impl SetDefaultAddress {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn AddressRepository>) -> Self {
        Self { repo }
    }

    /// Make the address `id` belonging to `user_id` the default, unsetting
    /// the previous one. Thin delegation to the repository's transactional
    /// `set_default` — see its doc comment for the atomicity guarantee.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`kudicall_domain::error::DomainError::AddressNotFound`]`)`
    ///   if `id` doesn't exist or doesn't belong to `user_id`. The existing
    ///   default, if any, is left untouched.
    pub async fn execute(&self, user_id: UserId, id: AddressId) -> Result<Address, UseCaseError> {
        Ok(self.repo.set_default(user_id, id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;
    use kudicall_domain::error::DomainError;

    use super::*;
    use crate::geo::create_address::{CreateAddress, CreateAddressCommand};
    use crate::geo::list_addresses::ListAddresses;
    use crate::geo::testing::{FakeAddressRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn repo() -> (Arc<dyn AddressRepository>, SharedStore) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let repo: Arc<dyn AddressRepository> = Arc::new(FakeAddressRepository {
            store: store.clone(),
        });
        (repo, store)
    }

    async fn seed(repo: Arc<dyn AddressRepository>, user_id: UserId, is_default: bool) -> Address {
        let create = CreateAddress::new(repo, Arc::new(TestClock::new(t0())));
        create
            .execute(CreateAddressCommand {
                user_id,
                full_name: "Ada Lovelace".to_string(),
                phone_number: "+2348012345678".to_string(),
                address_line: "12 Herbert Macaulay Way".to_string(),
                state: "Lagos".to_string(),
                city: "Ikeja".to_string(),
                is_default,
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn setting_a_second_address_default_flips_the_first_off() {
        let (repo, _store) = repo();
        let user_id = UserId::generate();
        let _first = seed(repo.clone(), user_id, true).await;
        let second = seed(repo.clone(), user_id, false).await;

        let uc = SetDefaultAddress::new(repo.clone());
        let updated = uc.execute(user_id, second.id).await.unwrap();
        assert!(updated.is_default);

        let all = ListAddresses::new(repo).execute(user_id).await.unwrap();
        let defaults: Vec<_> = all.iter().filter(|a| a.is_default).collect();
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0].id, second.id);
    }

    #[tokio::test]
    async fn setting_default_on_an_unknown_id_returns_not_found_and_leaves_existing_default() {
        let (repo, _store) = repo();
        let user_id = UserId::generate();
        let existing = seed(repo.clone(), user_id, true).await;

        let uc = SetDefaultAddress::new(repo.clone());
        let err = uc
            .execute(user_id, AddressId::generate())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::AddressNotFound)
        ));

        let all = ListAddresses::new(repo).execute(user_id).await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].is_default);
        assert_eq!(all[0].id, existing.id);
    }

    #[tokio::test]
    async fn setting_default_on_another_users_address_returns_not_found() {
        let (repo, _store) = repo();
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let existing = seed(repo.clone(), owner, false).await;

        let uc = SetDefaultAddress::new(repo);
        let err = uc.execute(attacker, existing.id).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::AddressNotFound)
        ));
    }
}
