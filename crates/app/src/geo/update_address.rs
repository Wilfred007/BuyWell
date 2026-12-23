//! [`UpdateAddress`]: apply a partial update to one of the caller's own
//! saved delivery addresses.

use std::sync::Arc;

use kudicall_common::{AddressId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::geo::{Address, AddressRepository};

use crate::error::UseCaseError;

/// A partial update to one of the caller's addresses. `None` on any field
/// means "leave it unchanged"; `Some(v)` means "set it to `v`". Never
/// touches `is_default` — see [`crate::geo::set_default_address`].
#[derive(Debug)]
pub struct UpdateAddressCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub user_id: UserId,
    /// Which address to update.
    pub id: AddressId,
    /// The delivery recipient's name.
    pub full_name: Option<String>,
    /// The delivery recipient's contact phone number.
    pub phone_number: Option<String>,
    /// The free-text street address.
    pub address_line: Option<String>,
    /// Free-text state/region name.
    pub state: Option<String>,
    /// Free-text city name.
    pub city: Option<String>,
}

/// Merges a partial update onto one of the caller's own addresses and
/// persists it.
pub struct UpdateAddress {
    repo: Arc<dyn AddressRepository>,
}

impl UpdateAddress {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn AddressRepository>) -> Self {
        Self { repo }
    }

    /// Apply `cmd` to the caller's address and return the updated address.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::AddressNotFound`]`)` if
    ///   `cmd.id` doesn't exist or doesn't belong to `cmd.user_id` — the
    ///   repository query is scoped by both, so the two cases are
    ///   indistinguishable to the caller (no ownership oracle).
    pub async fn execute(&self, cmd: UpdateAddressCommand) -> Result<Address, UseCaseError> {
        let mut address = self
            .repo
            .find_by_id(cmd.user_id, cmd.id)
            .await?
            .ok_or(DomainError::AddressNotFound)?;

        if let Some(full_name) = cmd.full_name {
            address.full_name = full_name;
        }
        if let Some(phone_number) = cmd.phone_number {
            address.phone_number = phone_number;
        }
        if let Some(address_line) = cmd.address_line {
            address.address_line = address_line;
        }
        if let Some(state) = cmd.state {
            address.state = state;
        }
        if let Some(city) = cmd.city {
            address.city = city;
        }

        self.repo.save(&address).await?;
        Ok(address)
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

    async fn seed(repo: Arc<dyn AddressRepository>, user_id: UserId) -> Address {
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
    async fn partial_update_leaves_untouched_fields_exactly_as_they_were() {
        let (repo, _store) = repo();
        let user_id = UserId::generate();
        let existing = seed(repo.clone(), user_id).await;

        let uc = UpdateAddress::new(repo);
        let updated = uc
            .execute(UpdateAddressCommand {
                user_id,
                id: existing.id,
                full_name: None,
                phone_number: None,
                address_line: None,
                state: None,
                city: Some("Abuja".to_string()),
            })
            .await
            .unwrap();

        assert_eq!(updated.city, "Abuja");
        assert_eq!(updated.full_name, existing.full_name);
        assert_eq!(updated.phone_number, existing.phone_number);
        assert_eq!(updated.address_line, existing.address_line);
        assert_eq!(updated.state, existing.state);
    }

    #[tokio::test]
    async fn updating_an_unknown_id_returns_not_found() {
        let (repo, _store) = repo();
        let uc = UpdateAddress::new(repo);
        let err = uc
            .execute(UpdateAddressCommand {
                user_id: UserId::generate(),
                id: AddressId::generate(),
                full_name: None,
                phone_number: None,
                address_line: None,
                state: None,
                city: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::AddressNotFound)
        ));
    }

    #[tokio::test]
    async fn updating_another_users_address_returns_not_found() {
        let (repo, _store) = repo();
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let existing = seed(repo.clone(), owner).await;

        let uc = UpdateAddress::new(repo);
        let err = uc
            .execute(UpdateAddressCommand {
                user_id: attacker,
                id: existing.id,
                full_name: Some("Someone Else".to_string()),
                phone_number: None,
                address_line: None,
                state: None,
                city: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::AddressNotFound)
        ));
    }
}
