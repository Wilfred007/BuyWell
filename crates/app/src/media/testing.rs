//! In-memory fakes implementing the media ports, for use-case unit tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kudicall_common::{MediaId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{Media, MediaKind, MediaRepository, MediaStorage, UploadTicket};

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Stored media rows.
    pub media: Vec<Media>,
    /// Per-`provider_ref` override for what `verify` returns. Absent means
    /// "found" (`true`) — the happy-path default, since a test only needs
    /// to reach for this when exercising the not-yet-uploaded case.
    pub verify_overrides: HashMap<String, bool>,
    /// How many upload tickets have been issued — used to generate a unique
    /// `provider_ref` per call.
    pub issued: u32,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`MediaStorage`]. `issue_upload` never fails; `public_url` is
/// deterministic from `provider_ref`.
pub struct FakeMediaStorage {
    /// The shared store.
    pub store: SharedStore,
}

impl FakeMediaStorage {
    /// Force the next `verify` call for `provider_ref` to return `found`.
    pub fn set_verify_result(&self, provider_ref: &str, found: bool) {
        let mut store = self.store.lock().expect("store mutex");
        store
            .verify_overrides
            .insert(provider_ref.to_string(), found);
    }
}

#[async_trait]
impl MediaStorage for FakeMediaStorage {
    async fn issue_upload(
        &self,
        _kind: MediaKind,
        _content_type: &str,
    ) -> Result<UploadTicket, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.issued += 1;
        let provider_ref = format!("fake-ref-{}", store.issued);
        let upload_url = format!("https://fake-provider.test/upload/{provider_ref}");
        Ok(UploadTicket {
            provider_ref,
            upload_url,
        })
    }

    async fn verify(&self, _kind: MediaKind, provider_ref: &str) -> Result<bool, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(*store.verify_overrides.get(provider_ref).unwrap_or(&true))
    }

    fn public_url(&self, _kind: MediaKind, provider_ref: &str) -> String {
        format!("https://fake-provider.test/public/{provider_ref}")
    }

    async fn delete(&self, _kind: MediaKind, provider_ref: &str) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.verify_overrides.remove(provider_ref);
        Ok(())
    }
}

/// In-memory [`MediaRepository`].
pub struct FakeMediaRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl MediaRepository for FakeMediaRepository {
    async fn create(&self, media: &Media) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.media.push(media.clone());
        Ok(())
    }

    async fn find_by_id(
        &self,
        owner_id: UserId,
        id: MediaId,
    ) -> Result<Option<Media>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .media
            .iter()
            .find(|m| m.owner_id == owner_id && m.id == id)
            .cloned())
    }

    async fn save(&self, media: &Media) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let slot = store
            .media
            .iter_mut()
            .find(|m| m.owner_id == media.owner_id && m.id == media.id)
            .expect("save called on media not previously created");
        *slot = media.clone();
        Ok(())
    }

    async fn delete(&self, owner_id: UserId, id: MediaId) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let before = store.media.len();
        store
            .media
            .retain(|m| !(m.owner_id == owner_id && m.id == id));
        if store.media.len() == before {
            return Err(DomainError::MediaNotFound);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fakes_are_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _storage: &dyn MediaStorage = &FakeMediaStorage {
            store: store.clone(),
        };
        let _repo: &dyn MediaRepository = &FakeMediaRepository { store };
    }
}
