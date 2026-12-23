//! [`DeleteAddress`]: remove one of the caller's own saved delivery
//! addresses.

use std::sync::Arc;

use kudicall_common::{AddressId, UserId};
use kudicall_domain::geo::AddressRepository;

use crate::error::UseCaseError;

/// Deletes one of the caller's own addresses.
pub struct DeleteAddress {
    repo: Arc<dyn AddressRepository>,
}

impl DeleteAddress {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn AddressRepository>) -> Self {
        Self { repo }
    }

    /// Delete the address `id` belonging to `user_id`.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`kudicall_domain::error::DomainError::AddressNotFound`]`)`
    ///   if `id` doesn't exist or doesn't belong to `user_id`.
    pub async fn execute(&self, user_id: UserId, id: AddressId) -> Result<(), UseCaseError> {
        Ok(self.repo.delete(user_id, id).await?)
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

    async fn seed(
        repo: Arc<dyn AddressRepository>,
        user_id: UserId,
    ) -> kudicall_domain::geo::Address {
        let create = CreateAddress::new(repo, Arc::new(TestClock::new(t0())));
        create
            .execute(CreateAddressCommand {
                user_id,
                full_name: "Ada Lovelace".to_string(),
                phone_number: "+2348012345678".to_string(),
                address_line: "12 Herbert Macaulay Way".to_string(),
                state: "Lagos".to_string(),
                city: "Ikeja".to_string(),
                is_default: false,
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn deletes_an_existing_owned_address() {
        let (repo, _store) = repo();
        let user_id = UserId::generate();
        let existing = seed(repo.clone(), user_id).await;

        let uc = DeleteAddress::new(repo.clone());
        uc.execute(user_id, existing.id).await.unwrap();

        let remaining = ListAddresses::new(repo).execute(user_id).await.unwrap();
        assert!(remaining.is_empty());
    }

    #[tokio::test]
    async fn deleting_an_unknown_id_returns_not_found() {
        let (repo, _store) = repo();
        let uc = DeleteAddress::new(repo);
        let err = uc
            .execute(UserId::generate(), AddressId::generate())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::AddressNotFound)
        ));
    }

    #[tokio::test]
    async fn deleting_another_users_address_returns_not_found_not_silent_success() {
        let (repo, _store) = repo();
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let existing = seed(repo.clone(), owner).await;

        let uc = DeleteAddress::new(repo.clone());
        let err = uc.execute(attacker, existing.id).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::AddressNotFound)
        ));

        let remaining = ListAddresses::new(repo).execute(owner).await.unwrap();
        assert_eq!(remaining.len(), 1);
    }
}
