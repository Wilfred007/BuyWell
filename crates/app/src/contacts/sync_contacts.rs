//! [`SyncContacts`]: upload a batch of phone numbers, get back which belong
//! to discoverable registered users.

use std::collections::HashMap;
use std::sync::Arc;

use kudicall_domain::contacts::{ContactDiscoveryRepository, MatchedUser, PhoneHash};
use kudicall_domain::identity::PhoneNumber;

use crate::error::UseCaseError;

/// One uploaded contact: a raw phone number plus an optional device-local
/// name.
#[derive(Debug, Clone)]
pub struct UploadedContact {
    /// The raw phone number as it appears in the device address book.
    pub phone_number: String,
    /// The device-local contact name, if any.
    pub name: Option<String>,
}

/// A contact that matched a discoverable registered user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncedMatch {
    /// The matched registered user.
    pub user: MatchedUser,
    /// The device-local name supplied for this contact.
    pub display_name: Option<String>,
    /// The normalized (E.164) number from the uploaded batch that produced
    /// this match. Lets a client tie the match to the exact device contact:
    /// names are not identifiers, and one person can have several numbers.
    pub matched_phone_number: String,
}

/// Uploads a batch of phone numbers and returns which are registered,
/// discoverable users. Invalid phone numbers in the batch are skipped, not
/// rejected — mirrors legacy's tolerant handling of a device address book
/// that may contain landlines, garbage, or partial numbers.
pub struct SyncContacts {
    repo: Arc<dyn ContactDiscoveryRepository>,
}

impl SyncContacts {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn ContactDiscoveryRepository>) -> Self {
        Self { repo }
    }

    /// Match `contacts` against discoverable registered users.
    pub async fn execute(
        &self,
        contacts: Vec<UploadedContact>,
    ) -> Result<Vec<SyncedMatch>, UseCaseError> {
        let mut by_hash: HashMap<String, (UploadedContact, String)> = HashMap::new();
        let mut hashes = Vec::new();
        for contact in contacts {
            if let Ok(phone) = PhoneNumber::parse(&contact.phone_number) {
                let hash = PhoneHash::from_phone_number(&phone);
                by_hash.insert(hash.as_str().to_string(), (contact, phone.into_string()));
                hashes.push(hash);
            }
        }
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let matches = self.repo.find_discoverable_by_hashes(&hashes).await?;
        Ok(matches
            .into_iter()
            .filter_map(|m| {
                // A match whose hash is not in the batch we sent would mean the
                // repository returned a row we did not ask for; drop it rather
                // than report a number we cannot vouch for.
                let (contact, phone) = by_hash.get(m.matched_hash.as_str())?;
                Some(SyncedMatch {
                    display_name: contact.name.clone(),
                    matched_phone_number: phone.clone(),
                    user: m,
                })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactDiscoveryRepository, Store};
    use kudicall_common::UserId;
    use kudicall_domain::contacts::ContactDiscoveryProfile;
    use std::sync::Mutex;

    fn seeded(discoverable: bool) -> (Arc<Mutex<Store>>, UserId, PhoneHash) {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        let user_id = UserId::generate();
        let mut profile = ContactDiscoveryProfile::new(user_id, hash.clone());
        profile.discoverable_by_phone = discoverable;
        let store = Arc::new(Mutex::new(Store {
            discovery_profiles: vec![profile],
            ..Default::default()
        }));
        (store, user_id, hash)
    }

    #[tokio::test]
    async fn empty_input_returns_empty_without_a_repo_call() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = SyncContacts::new(Arc::new(FakeContactDiscoveryRepository { store }));
        let out = uc.execute(vec![]).await.unwrap();
        assert!(out.is_empty());
    }

    #[tokio::test]
    async fn skips_invalid_numbers_and_matches_valid_discoverable_ones() {
        let (store, user_id, _hash) = seeded(true);
        let uc = SyncContacts::new(Arc::new(FakeContactDiscoveryRepository { store }));
        let out = uc
            .execute(vec![
                UploadedContact {
                    phone_number: "not-a-number".to_string(),
                    name: None,
                },
                UploadedContact {
                    phone_number: "+2348012345678".to_string(),
                    name: Some("Ada".to_string()),
                },
            ])
            .await
            .unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].user.user_id, user_id);
        assert_eq!(out[0].display_name, Some("Ada".to_string()));
        assert_eq!(out[0].matched_phone_number, "+2348012345678");
    }

    #[tokio::test]
    async fn the_reported_number_is_the_trimmed_e164_form_not_the_raw_upload() {
        let (store, _user_id, _hash) = seeded(true);
        let uc = SyncContacts::new(Arc::new(FakeContactDiscoveryRepository { store }));
        // Padded upload of the same number the profile was hashed from.
        let out = uc
            .execute(vec![UploadedContact {
                phone_number: " +2348012345678 ".to_string(),
                name: None,
            }])
            .await
            .unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].matched_phone_number, "+2348012345678");
    }

    #[tokio::test]
    async fn a_non_discoverable_user_never_matches() {
        let (store, _user_id, _hash) = seeded(false);
        let uc = SyncContacts::new(Arc::new(FakeContactDiscoveryRepository { store }));
        let out = uc
            .execute(vec![UploadedContact {
                phone_number: "+2348012345678".to_string(),
                name: None,
            }])
            .await
            .unwrap();
        assert!(out.is_empty());
    }
}
