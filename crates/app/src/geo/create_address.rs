//! [`CreateAddress`]: add a new saved delivery address for the caller.

use std::sync::Arc;

use kudicall_common::{AddressId, Clock, UserId};
use kudicall_domain::geo::{Address, AddressRepository};

use crate::error::UseCaseError;

/// A new address to save for `user_id`.
#[derive(Debug)]
pub struct CreateAddressCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub user_id: UserId,
    /// The delivery recipient's name.
    pub full_name: String,
    /// The delivery recipient's contact phone number.
    pub phone_number: String,
    /// The free-text street address.
    pub address_line: String,
    /// Free-text state/region name.
    pub state: String,
    /// Free-text city name.
    pub city: String,
    /// Whether to mark this address as the user's default. Not implied by
    /// being the first address created — the caller decides explicitly.
    pub is_default: bool,
}

/// Creates a new address for the caller.
pub struct CreateAddress {
    repo: Arc<dyn AddressRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateAddress {
    /// Build the use case over the given repository and clock.
    pub fn new(repo: Arc<dyn AddressRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repo, clock }
    }

    /// Persist `cmd` as a new address and return it.
    pub async fn execute(&self, cmd: CreateAddressCommand) -> Result<Address, UseCaseError> {
        let now = self.clock.now();
        let address = Address::new(
            AddressId::generate(),
            cmd.user_id,
            cmd.full_name,
            cmd.phone_number,
            cmd.address_line,
            cmd.state,
            cmd.city,
            cmd.is_default,
            now,
        );
        Ok(self.repo.create(&address).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;

    use super::*;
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
            is_default: true,
        }
    }

    #[tokio::test]
    async fn creates_and_returns_an_address_with_a_fresh_id() {
        let (repo, store) = repo();
        let uc = CreateAddress::new(repo, Arc::new(TestClock::new(t0())));
        let user_id = UserId::generate();

        let created = uc.execute(command(user_id)).await.unwrap();

        assert_eq!(created.user_id, user_id);
        assert!(created.is_default);
        assert_eq!(created.created_at, t0());
        assert_eq!(store.lock().unwrap().addresses.len(), 1);
    }
}
