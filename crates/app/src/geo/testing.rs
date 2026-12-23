//! In-memory fakes implementing the geo ports, for use-case unit tests.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kudicall_common::{AddressId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::geo::{Address, AddressRepository};

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Stored addresses.
    pub addresses: Vec<Address>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`AddressRepository`].
pub struct FakeAddressRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl AddressRepository for FakeAddressRepository {
    async fn create(&self, address: &Address) -> Result<Address, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.addresses.push(address.clone());
        Ok(address.clone())
    }

    async fn find_by_id(
        &self,
        user_id: UserId,
        id: AddressId,
    ) -> Result<Option<Address>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .addresses
            .iter()
            .find(|a| a.user_id == user_id && a.id == id)
            .cloned())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Address>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .addresses
            .iter()
            .filter(|a| a.user_id == user_id)
            .cloned()
            .collect())
    }

    async fn save(&self, address: &Address) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let slot = store
            .addresses
            .iter_mut()
            .find(|a| a.user_id == address.user_id && a.id == address.id)
            .expect("save called on an address not previously created");
        *slot = address.clone();
        Ok(())
    }

    async fn delete(&self, user_id: UserId, id: AddressId) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let before = store.addresses.len();
        store
            .addresses
            .retain(|a| !(a.user_id == user_id && a.id == id));
        if store.addresses.len() == before {
            return Err(DomainError::AddressNotFound);
        }
        Ok(())
    }

    async fn set_default(&self, user_id: UserId, id: AddressId) -> Result<Address, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let target_exists = store
            .addresses
            .iter()
            .any(|a| a.user_id == user_id && a.id == id);
        if !target_exists {
            return Err(DomainError::AddressNotFound);
        }
        for address in store.addresses.iter_mut().filter(|a| a.user_id == user_id) {
            address.is_default = address.id == id;
        }
        Ok(store
            .addresses
            .iter()
            .find(|a| a.user_id == user_id && a.id == id)
            .cloned()
            .expect("just verified to exist"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_is_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _repo: &dyn AddressRepository = &FakeAddressRepository { store };
    }
}
