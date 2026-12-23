//! [`CreateMedia`]: issue an upload ticket and register a `Pending` media
//! object for the caller.

use std::sync::Arc;

use kudicall_common::{Clock, MediaId, UserId};
use kudicall_domain::media::{ContentType, Media, MediaKind, MediaRepository, MediaStorage};

use crate::error::UseCaseError;

/// A new media object to register for `owner_id`.
#[derive(Debug)]
pub struct CreateMediaCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub owner_id: UserId,
    /// Which provider this object will be stored with.
    pub kind: MediaKind,
    /// The MIME type of the object the caller intends to upload.
    pub content_type: String,
}

/// The result of issuing an upload: the caller uploads directly to
/// `upload_url`, then calls `ConfirmMedia` with `media_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateMediaReceipt {
    /// The newly created media object's id.
    pub media_id: MediaId,
    /// The one-time URL to upload directly to.
    pub upload_url: String,
}

/// Issues an upload ticket at the provider and persists the resulting
/// `Pending` media row.
pub struct CreateMedia {
    storage: Arc<dyn MediaStorage>,
    repo: Arc<dyn MediaRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateMedia {
    /// Build the use case over the given storage provider, repository, and
    /// clock.
    pub fn new(
        storage: Arc<dyn MediaStorage>,
        repo: Arc<dyn MediaRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            storage,
            repo,
            clock,
        }
    }

    /// Validate `cmd.content_type` for `cmd.kind`, request an upload ticket,
    /// and persist a new `Pending` media row.
    ///
    /// # Transaction boundary
    ///
    /// None — `MediaRepository` is plain, non-transactional, like
    /// `AddressRepository`. There is no multi-step invariant here that a
    /// concurrent writer could violate: each call creates its own new row.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::UnsupportedContentType`]`)`
    ///   if `cmd.content_type` is not accepted for `cmd.kind`.
    /// - [`UseCaseError::Domain`]`(`[`DomainError::Storage`]`)` if the
    ///   provider could not be reached.
    pub async fn execute(
        &self,
        cmd: CreateMediaCommand,
    ) -> Result<CreateMediaReceipt, UseCaseError> {
        let content_type = ContentType::parse(cmd.kind, &cmd.content_type)?;
        let ticket = self
            .storage
            .issue_upload(cmd.kind, &cmd.content_type)
            .await?;
        let media = Media::new_pending(
            MediaId::generate(),
            cmd.owner_id,
            cmd.kind,
            content_type,
            ticket.provider_ref,
            self.clock.now(),
        );
        self.repo.create(&media).await?;
        Ok(CreateMediaReceipt {
            media_id: media.id,
            upload_url: ticket.upload_url,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;
    use kudicall_domain::error::DomainError;

    use super::*;
    use crate::media::testing::{FakeMediaRepository, FakeMediaStorage, SharedStore, Store};

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn build() -> (CreateMedia, SharedStore) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let storage = Arc::new(FakeMediaStorage {
            store: store.clone(),
        });
        let repo = Arc::new(FakeMediaRepository {
            store: store.clone(),
        });
        (
            CreateMedia::new(storage, repo, Arc::new(TestClock::new(t0()))),
            store,
        )
    }

    #[tokio::test]
    async fn issues_an_upload_and_persists_a_pending_row() {
        let (uc, store) = build();
        let owner_id = UserId::generate();

        let receipt = uc
            .execute(CreateMediaCommand {
                owner_id,
                kind: MediaKind::Image,
                content_type: "image/png".to_string(),
            })
            .await
            .unwrap();

        assert!(!receipt.upload_url.is_empty());
        let stored = store.lock().unwrap();
        assert_eq!(stored.media.len(), 1);
        assert_eq!(stored.media[0].id, receipt.media_id);
        assert_eq!(stored.media[0].owner_id, owner_id);
    }

    #[tokio::test]
    async fn rejects_an_unsupported_content_type_for_image() {
        let (uc, store) = build();

        let err = uc
            .execute(CreateMediaCommand {
                owner_id: UserId::generate(),
                kind: MediaKind::Image,
                content_type: "text/plain".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::UnsupportedContentType)
        ));
        assert!(store.lock().unwrap().media.is_empty());
    }

    #[tokio::test]
    async fn accepts_any_content_type_for_file() {
        let (uc, _store) = build();

        let receipt = uc
            .execute(CreateMediaCommand {
                owner_id: UserId::generate(),
                kind: MediaKind::File,
                content_type: "application/pdf".to_string(),
            })
            .await
            .unwrap();

        assert!(!receipt.upload_url.is_empty());
    }
}
