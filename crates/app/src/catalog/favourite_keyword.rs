//! [`FavouriteKeyword`]: favourite one of the caller's own catalog keywords.

use std::sync::Arc;

use kudicall_common::{KeywordId, UserId};
use kudicall_domain::catalog::{KeywordFavouriteRepository, KeywordRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Favourite `keyword_id` on behalf of `user_id`.
#[derive(Debug)]
pub struct FavouriteKeywordCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub user_id: UserId,
    /// The keyword to favourite.
    pub keyword_id: KeywordId,
}

/// Favourites a keyword for the caller. Idempotent — favouriting an
/// already-favourited keyword succeeds without changing anything.
pub struct FavouriteKeyword {
    keywords: Arc<dyn KeywordRepository>,
    favourites: Arc<dyn KeywordFavouriteRepository>,
}

impl FavouriteKeyword {
    /// Build the use case over the given repositories.
    pub fn new(
        keywords: Arc<dyn KeywordRepository>,
        favourites: Arc<dyn KeywordFavouriteRepository>,
    ) -> Self {
        Self {
            keywords,
            favourites,
        }
    }

    /// Verify `cmd.keyword_id` exists and is active, then favourite it.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::KeywordNotFound`]`)` if the
    ///   keyword doesn't exist or isn't currently active.
    pub async fn execute(&self, cmd: FavouriteKeywordCommand) -> Result<(), UseCaseError> {
        let keyword = self
            .keywords
            .find_by_id(cmd.keyword_id)
            .await?
            .ok_or(DomainError::KeywordNotFound)?;
        if !keyword.is_active {
            return Err(DomainError::KeywordNotFound.into());
        }

        self.favourites.add(cmd.user_id, cmd.keyword_id).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::DateTime;
    use kudicall_domain::catalog::Keyword;

    use super::*;
    use crate::catalog::testing::{
        FakeKeywordFavouriteRepository, FakeKeywordRepository, SharedStore, Store,
    };

    fn t0() -> DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn build(keywords: Vec<Keyword>) -> (FavouriteKeyword, SharedStore) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            keywords,
            favourites: Vec::new(),
        }));
        let keyword_repo: Arc<dyn KeywordRepository> = Arc::new(FakeKeywordRepository {
            store: store.clone(),
        });
        let favourite_repo: Arc<dyn KeywordFavouriteRepository> =
            Arc::new(FakeKeywordFavouriteRepository {
                store: store.clone(),
            });
        (FavouriteKeyword::new(keyword_repo, favourite_repo), store)
    }

    #[tokio::test]
    async fn favourites_an_active_keyword() {
        let keyword = Keyword::new(
            KeywordId::generate(),
            "Jollof".to_string(),
            None,
            None,
            true,
            t0(),
        );
        let (uc, store) = build(vec![keyword.clone()]);
        let user_id = UserId::generate();

        uc.execute(FavouriteKeywordCommand {
            user_id,
            keyword_id: keyword.id,
        })
        .await
        .unwrap();

        assert_eq!(
            store.lock().unwrap().favourites,
            vec![(user_id, keyword.id)]
        );
    }

    #[tokio::test]
    async fn unknown_keyword_id_is_not_found() {
        let (uc, _store) = build(Vec::new());
        let err = uc
            .execute(FavouriteKeywordCommand {
                user_id: UserId::generate(),
                keyword_id: KeywordId::generate(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::KeywordNotFound)
        ));
    }

    #[tokio::test]
    async fn inactive_keyword_is_not_found() {
        let keyword = Keyword::new(
            KeywordId::generate(),
            "Retired".to_string(),
            None,
            None,
            false,
            t0(),
        );
        let (uc, _store) = build(vec![keyword.clone()]);
        let err = uc
            .execute(FavouriteKeywordCommand {
                user_id: UserId::generate(),
                keyword_id: keyword.id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::KeywordNotFound)
        ));
    }

    #[tokio::test]
    async fn favouriting_twice_is_not_an_error_and_does_not_duplicate() {
        let keyword = Keyword::new(
            KeywordId::generate(),
            "Jollof".to_string(),
            None,
            None,
            true,
            t0(),
        );
        let (uc, store) = build(vec![keyword.clone()]);
        let user_id = UserId::generate();
        let cmd = || FavouriteKeywordCommand {
            user_id,
            keyword_id: keyword.id,
        };

        uc.execute(cmd()).await.unwrap();
        uc.execute(cmd()).await.unwrap();

        assert_eq!(store.lock().unwrap().favourites.len(), 1);
    }
}
