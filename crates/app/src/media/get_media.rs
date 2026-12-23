//! [`GetMedia`]: read one of the caller's own media objects.

use std::sync::Arc;

use kudicall_common::{MediaId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{Media, MediaRepository};

use crate::error::UseCaseError;

/// Look up one of the caller's own media objects.
#[derive(Debug)]
pub struct GetMediaQuery {
    /// The acting user's id — always the authenticated caller's own id.
    pub owner_id: UserId,
    /// The media object to read.
    pub media_id: MediaId,
}

/// Reads one of the caller's own media objects.
pub struct GetMedia {
    repo: Arc<dyn MediaRepository>,
}

impl GetMedia {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn MediaRepository>) -> Self {
        Self { repo }
    }

    /// Fetch `query.media_id`, scoped to `query.owner_id`.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::MediaNotFound`]`)` if it
    ///   doesn't exist or doesn't belong to `query.owner_id`.
    pub async fn execute(&self, query: GetMediaQuery) -> Result<Media, UseCaseError> {
        Ok(self
            .repo
            .find_by_id(query.owner_id, query.media_id)
            .await?
            .ok_or(DomainError::MediaNotFound)?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;
    use kudicall_domain::media::MediaKind;

    use super::*;
    use crate::media::create_media::{CreateMedia, CreateMediaCommand};
    use crate::media::testing::{FakeMediaRepository, FakeMediaStorage, SharedStore, Store};

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn returns_the_callers_own_media() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let storage = Arc::new(FakeMediaStorage {
            store: store.clone(),
        });
        let repo: Arc<dyn MediaRepository> = Arc::new(FakeMediaRepository {
            store: store.clone(),
        });
        let owner_id = UserId::generate();

        let create = CreateMedia::new(storage, repo.clone(), Arc::new(TestClock::new(t0())));
        let receipt = create
            .execute(CreateMediaCommand {
                owner_id,
                kind: MediaKind::Image,
                content_type: "image/png".to_string(),
            })
            .await
            .unwrap();

        let get = GetMedia::new(repo);
        let media = get
            .execute(GetMediaQuery {
                owner_id,
                media_id: receipt.media_id,
            })
            .await
            .unwrap();

        assert_eq!(media.id, receipt.media_id);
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

        let create = CreateMedia::new(storage, repo.clone(), Arc::new(TestClock::new(t0())));
        let receipt = create
            .execute(CreateMediaCommand {
                owner_id,
                kind: MediaKind::Image,
                content_type: "image/png".to_string(),
            })
            .await
            .unwrap();

        let get = GetMedia::new(repo);
        let err = get
            .execute(GetMediaQuery {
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
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let repo: Arc<dyn MediaRepository> = Arc::new(FakeMediaRepository { store });
        let get = GetMedia::new(repo);
        let err = get
            .execute(GetMediaQuery {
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
}
