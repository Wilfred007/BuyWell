//! [`DeleteMedia`]: remove one of the caller's own media objects, at both
//! the provider and the repository.

use std::sync::Arc;

use kudicall_common::{MediaId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{MediaRepository, MediaStorage};

use crate::error::UseCaseError;

/// Delete one of the caller's own media objects.
#[derive(Debug)]
pub struct DeleteMediaCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub owner_id: UserId,
    /// The media object to delete.
    pub media_id: MediaId,
}

/// Deletes one of the caller's own media objects.
pub struct DeleteMedia {
    storage: Arc<dyn MediaStorage>,
    repo: Arc<dyn MediaRepository>,
}

impl DeleteMedia {
    /// Build the use case over the given storage provider and repository.
    pub fn new(storage: Arc<dyn MediaStorage>, repo: Arc<dyn MediaRepository>) -> Self {
        Self { storage, repo }
    }

    /// Delete `cmd.media_id`, scoped to `cmd.owner_id`, at the provider and
    /// then the repository.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::MediaNotFound`]`)` if it
    ///   doesn't exist or doesn't belong to `cmd.owner_id`.
    pub async fn execute(&self, cmd: DeleteMediaCommand) -> Result<(), UseCaseError> {
        let media = self
            .repo
            .find_by_id(cmd.owner_id, cmd.media_id)
            .await?
            .ok_or(DomainError::MediaNotFound)?;

        self.storage.delete(media.kind, &media.provider_ref).await?;
        self.repo.delete(cmd.owner_id, cmd.media_id).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;
    use kudicall_domain::media::MediaKind;

    use super::*;
    use crate::media::create_media::{CreateMedia, CreateMediaCommand};
    use crate::media::get_media::{GetMedia, GetMediaQuery};
    use crate::media::testing::{FakeMediaRepository, FakeMediaStorage, SharedStore, Store};

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn deletes_an_existing_owned_media_object() {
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

        let delete = DeleteMedia::new(storage, repo.clone());
        delete
            .execute(DeleteMediaCommand {
                owner_id,
                media_id: receipt.media_id,
            })
            .await
            .unwrap();

        let get = GetMedia::new(repo);
        let err = get
            .execute(GetMediaQuery {
                owner_id,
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
    async fn owner_mismatch_returns_not_found_and_leaves_the_row_intact() {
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

        let delete = DeleteMedia::new(storage, repo.clone());
        let err = delete
            .execute(DeleteMediaCommand {
                owner_id: attacker,
                media_id: receipt.media_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::MediaNotFound)
        ));

        let get = GetMedia::new(repo);
        assert!(get
            .execute(GetMediaQuery {
                owner_id,
                media_id: receipt.media_id,
            })
            .await
            .is_ok());
    }
}
