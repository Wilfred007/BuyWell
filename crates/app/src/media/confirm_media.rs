//! [`ConfirmMedia`]: verify a direct upload succeeded and flip the media
//! object to `Ready`.

use std::sync::Arc;

use kudicall_common::{MediaId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{Media, MediaRepository, MediaStatus, MediaStorage};

use crate::error::UseCaseError;

/// Confirm the caller's own upload of `media_id` succeeded.
#[derive(Debug)]
pub struct ConfirmMediaCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub owner_id: UserId,
    /// The media object to confirm.
    pub media_id: MediaId,
}

/// Verifies a direct upload exists at the provider and flips the media
/// object to `Ready`.
pub struct ConfirmMedia {
    storage: Arc<dyn MediaStorage>,
    repo: Arc<dyn MediaRepository>,
}

impl ConfirmMedia {
    /// Build the use case over the given storage provider and repository.
    pub fn new(storage: Arc<dyn MediaStorage>, repo: Arc<dyn MediaRepository>) -> Self {
        Self { storage, repo }
    }

    /// Load the caller's own `cmd.media_id`, verify the upload exists at the
    /// provider, and persist the `Ready` transition. Idempotent: confirming an
    /// already-`Ready` object returns it as is, without calling the provider.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::MediaNotFound`]`)` if
    ///   `cmd.media_id` doesn't exist or doesn't belong to `cmd.owner_id`.
    /// - [`UseCaseError::Domain`]`(`[`DomainError::UploadNotFound`]`)` if the
    ///   provider has not seen the upload yet.
    pub async fn execute(&self, cmd: ConfirmMediaCommand) -> Result<Media, UseCaseError> {
        let mut media: Media = self
            .repo
            .find_by_id(cmd.owner_id, cmd.media_id)
            .await?
            .ok_or(DomainError::MediaNotFound)?;

        // A retry after a lost response (or a double tap) must see success, not
        // a 409: the object is already confirmed, so hand it back untouched.
        if media.status == MediaStatus::Ready {
            return Ok(media);
        }

        let found = self.storage.verify(media.kind, &media.provider_ref).await?;
        if !found {
            return Err(DomainError::UploadNotFound.into());
        }

        let url = self.storage.public_url(media.kind, &media.provider_ref);
        media.mark_ready(url)?;
        self.repo.save(&media).await?;

        Ok(media)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;
    use kudicall_domain::media::{MediaKind, MediaStatus};

    use super::*;
    use crate::media::create_media::{CreateMedia, CreateMediaCommand};
    use crate::media::testing::{FakeMediaRepository, FakeMediaStorage, SharedStore, Store};

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn build() -> (
        ConfirmMedia,
        Arc<FakeMediaStorage>,
        Arc<dyn MediaRepository>,
        SharedStore,
    ) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let storage = Arc::new(FakeMediaStorage {
            store: store.clone(),
        });
        let repo: Arc<dyn MediaRepository> = Arc::new(FakeMediaRepository {
            store: store.clone(),
        });
        (
            ConfirmMedia::new(storage.clone(), repo.clone()),
            storage,
            repo,
            store,
        )
    }

    #[tokio::test]
    async fn confirms_a_pending_upload_and_returns_ready() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let storage = Arc::new(FakeMediaStorage {
            store: store.clone(),
        });
        let repo: Arc<dyn MediaRepository> = Arc::new(FakeMediaRepository {
            store: store.clone(),
        });
        let owner_id = UserId::generate();

        let create = CreateMedia::new(
            storage.clone(),
            repo.clone(),
            Arc::new(TestClock::new(t0())),
        );
        let receipt = create
            .execute(CreateMediaCommand {
                owner_id,
                kind: MediaKind::Image,
                content_type: "image/png".to_string(),
            })
            .await
            .unwrap();

        let confirm = ConfirmMedia::new(storage, repo);
        let confirmed = confirm
            .execute(ConfirmMediaCommand {
                owner_id,
                media_id: receipt.media_id,
            })
            .await
            .unwrap();

        assert_eq!(confirmed.status, MediaStatus::Ready);
        assert!(confirmed.url.is_some());
    }

    #[tokio::test]
    async fn owner_mismatch_returns_not_found() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let storage = Arc::new(FakeMediaStorage {
            store: store.clone(),
        });
        let repo: Arc<dyn MediaRepository> = Arc::new(FakeMediaRepository {
            store: store.clone(),
        });
        let owner_id = UserId::generate();
        let attacker = UserId::generate();

        let create = CreateMedia::new(
            storage.clone(),
            repo.clone(),
            Arc::new(TestClock::new(t0())),
        );
        let receipt = create
            .execute(CreateMediaCommand {
                owner_id,
                kind: MediaKind::Image,
                content_type: "image/png".to_string(),
            })
            .await
            .unwrap();

        let confirm = ConfirmMedia::new(storage, repo);
        let err = confirm
            .execute(ConfirmMediaCommand {
                owner_id: attacker,
                media_id: receipt.media_id,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::MediaNotFound)
        ));
    }

    #[tokio::test]
    async fn missing_id_returns_not_found() {
        let (confirm, _storage, _repo, _store) = build();
        let err = confirm
            .execute(ConfirmMediaCommand {
                owner_id: UserId::generate(),
                media_id: MediaId::generate(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::MediaNotFound)
        ));
    }

    #[tokio::test]
    async fn confirming_twice_returns_the_ready_object_both_times() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let storage = Arc::new(FakeMediaStorage {
            store: store.clone(),
        });
        let repo: Arc<dyn MediaRepository> = Arc::new(FakeMediaRepository {
            store: store.clone(),
        });
        let owner_id = UserId::generate();

        let create = CreateMedia::new(
            storage.clone(),
            repo.clone(),
            Arc::new(TestClock::new(t0())),
        );
        let receipt = create
            .execute(CreateMediaCommand {
                owner_id,
                kind: MediaKind::Image,
                content_type: "image/png".to_string(),
            })
            .await
            .unwrap();

        let confirm = ConfirmMedia::new(storage, repo);
        confirm
            .execute(ConfirmMediaCommand {
                owner_id,
                media_id: receipt.media_id,
            })
            .await
            .unwrap();
        let again = confirm
            .execute(ConfirmMediaCommand {
                owner_id,
                media_id: receipt.media_id,
            })
            .await
            .unwrap();

        assert_eq!(again.status, MediaStatus::Ready);
        assert_eq!(again.id, receipt.media_id);
    }

    #[tokio::test]
    async fn provider_not_yet_confirming_the_upload_fails() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let storage = Arc::new(FakeMediaStorage {
            store: store.clone(),
        });
        let repo: Arc<dyn MediaRepository> = Arc::new(FakeMediaRepository {
            store: store.clone(),
        });
        let owner_id = UserId::generate();

        let create = CreateMedia::new(
            storage.clone(),
            repo.clone(),
            Arc::new(TestClock::new(t0())),
        );
        let receipt = create
            .execute(CreateMediaCommand {
                owner_id,
                kind: MediaKind::Image,
                content_type: "image/png".to_string(),
            })
            .await
            .unwrap();
        let provider_ref = store.lock().unwrap().media[0].provider_ref.clone();
        storage.set_verify_result(&provider_ref, false);

        let confirm = ConfirmMedia::new(storage, repo);
        let err = confirm
            .execute(ConfirmMediaCommand {
                owner_id,
                media_id: receipt.media_id,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::UploadNotFound)
        ));
    }
}
