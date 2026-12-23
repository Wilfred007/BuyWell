//! [`ListAddresses`]: list the caller's own saved delivery addresses.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::geo::{Address, AddressRepository};

use crate::error::UseCaseError;

/// Lists the caller's own saved addresses.
pub struct ListAddresses {
    repo: Arc<dyn AddressRepository>,
}

impl ListAddresses {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn AddressRepository>) -> Self {
        Self { repo }
    }

    /// Return every address belonging to `user_id`.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<Address>, UseCaseError> {
        Ok(self.repo.list_for_user(user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;

    use super::*;
    use crate::geo::create_address::{CreateAddress, CreateAddressCommand};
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

    fn command(user_id: UserId) -> CreateAddressCommand {
        CreateAddressCommand {
            user_id,
            full_name: "Ada Lovelace".to_string(),
            phone_number: "+2348012345678".to_string(),
            address_line: "12 Herbert Macaulay Way".to_string(),
            state: "Lagos".to_string(),
            city: "Ikeja".to_string(),
            is_default: false,
        }
    }

    #[tokio::test]
    async fn returns_only_the_calling_users_addresses() {
        let (repo, _store) = repo();
        let create = CreateAddress::new(repo.clone(), Arc::new(TestClock::new(t0())));
        let user_a = UserId::generate();
        let user_b = UserId::generate();
        create.execute(command(user_a)).await.unwrap();
        create.execute(command(user_b)).await.unwrap();

        let list = ListAddresses::new(repo);
        let addresses = list.execute(user_a).await.unwrap();

        assert_eq!(addresses.len(), 1);
        assert_eq!(addresses[0].user_id, user_a);
    }

    #[tokio::test]
    async fn returns_empty_for_a_user_with_none() {
        let (repo, _store) = repo();
        let list = ListAddresses::new(repo);
        let addresses = list.execute(UserId::generate()).await.unwrap();
        assert!(addresses.is_empty());
    }
}
