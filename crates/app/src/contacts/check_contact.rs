//! [`CheckContact`]: check whether a single phone number belongs to a
//! discoverable registered user.

use std::sync::Arc;

use kudicall_domain::contacts::{ContactDiscoveryRepository, MatchedUser, PhoneHash};
use kudicall_domain::identity::PhoneNumber;

use crate::error::UseCaseError;

/// A discoverable user found for a checked number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedContact {
    /// The matched registered user.
    pub user: MatchedUser,
    /// The normalized (E.164) form of the number that was checked, the same
    /// correlation key `SyncContacts` reports for each match.
    pub matched_phone_number: String,
}

/// Checks a single phone number against discoverable registered users.
pub struct CheckContact {
    repo: Arc<dyn ContactDiscoveryRepository>,
}

impl CheckContact {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn ContactDiscoveryRepository>) -> Self {
        Self { repo }
    }

    /// Returns `None` if `phone_number` is not a valid E.164 number, or is
    /// valid but not a discoverable registered user.
    pub async fn execute(
        &self,
        phone_number: &str,
    ) -> Result<Option<CheckedContact>, UseCaseError> {
        let Ok(phone) = PhoneNumber::parse(phone_number) else {
            return Ok(None);
        };
        let hash = PhoneHash::from_phone_number(&phone);
        let matches = self
            .repo
            .find_discoverable_by_hashes(std::slice::from_ref(&hash))
            .await?;
        Ok(matches.into_iter().next().map(|user| CheckedContact {
            user,
            matched_phone_number: phone.into_string(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactDiscoveryRepository, Store};
    use kudicall_common::UserId;
    use kudicall_domain::contacts::ContactDiscoveryProfile;
    use std::sync::Mutex;

    #[tokio::test]
    async fn invalid_number_returns_none() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = CheckContact::new(Arc::new(FakeContactDiscoveryRepository { store }));
        assert_eq!(uc.execute("not-a-number").await.unwrap(), None);
    }

    #[tokio::test]
    async fn unregistered_number_returns_none() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = CheckContact::new(Arc::new(FakeContactDiscoveryRepository { store }));
        assert_eq!(uc.execute("+2348012345678").await.unwrap(), None);
    }

    #[tokio::test]
    async fn registered_discoverable_number_returns_the_match() {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        let user_id = UserId::generate();
        let profile = ContactDiscoveryProfile::new(user_id, hash);
        let store = Arc::new(Mutex::new(Store {
            discovery_profiles: vec![profile],
            ..Default::default()
        }));
        let uc = CheckContact::new(Arc::new(FakeContactDiscoveryRepository { store }));
        let found = uc.execute("+2348012345678").await.unwrap().unwrap();
        assert_eq!(found.user.user_id, user_id);
        assert_eq!(found.matched_phone_number, "+2348012345678");
    }
}
