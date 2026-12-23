//! [`UnfavouriteKeyword`]: unfavourite one of the caller's own catalog
//! keywords.

use std::sync::Arc;

use kudicall_common::{KeywordId, UserId};
use kudicall_domain::catalog::KeywordFavouriteRepository;

use crate::error::UseCaseError;

/// Unfavourite `keyword_id` on behalf of `user_id`.
#[derive(Debug)]
pub struct UnfavouriteKeywordCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub user_id: UserId,
    /// The keyword to unfavourite.
    pub keyword_id: KeywordId,
}

/// Unfavourites a keyword for the caller. No existence check on
/// `keyword_id` — `remove` is idempotent by design (spec §3): a favourite is
/// a boolean relationship-edge, and unfavouriting something never (or no
/// longer) favourited already reflects the caller's desired end state.
pub struct UnfavouriteKeyword {
    favourites: Arc<dyn KeywordFavouriteRepository>,
}

impl UnfavouriteKeyword {
    /// Build the use case over the given repository.
    pub fn new(favourites: Arc<dyn KeywordFavouriteRepository>) -> Self {
        Self { favourites }
    }

    /// Unfavourite `cmd.keyword_id` for `cmd.user_id`. Always succeeds.
    pub async fn execute(&self, cmd: UnfavouriteKeywordCommand) -> Result<(), UseCaseError> {
        self.favourites.remove(cmd.user_id, cmd.keyword_id).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::DateTime;
    use kudicall_domain::catalog::Keyword;

    use super::*;
    use crate::catalog::testing::{FakeKeywordFavouriteRepository, SharedStore, Store};

    fn t0() -> DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn removes_an_existing_favourite() {
        let keyword = Keyword::new(
            KeywordId::generate(),
            "Jollof".to_string(),
            None,
            None,
            true,
            t0(),
        );
        let user_id = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            keywords: vec![keyword.clone()],
            favourites: vec![(user_id, keyword.id)],
        }));
        let repo: Arc<dyn KeywordFavouriteRepository> = Arc::new(FakeKeywordFavouriteRepository {
            store: store.clone(),
        });

        let uc = UnfavouriteKeyword::new(repo);
        uc.execute(UnfavouriteKeywordCommand {
            user_id,
            keyword_id: keyword.id,
        })
        .await
        .unwrap();

        assert!(store.lock().unwrap().favourites.is_empty());
    }

    #[tokio::test]
    async fn unfavouriting_an_unknown_keyword_is_not_an_error() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let repo: Arc<dyn KeywordFavouriteRepository> =
            Arc::new(FakeKeywordFavouriteRepository { store });

        let uc = UnfavouriteKeyword::new(repo);
        uc.execute(UnfavouriteKeywordCommand {
            user_id: UserId::generate(),
            keyword_id: KeywordId::generate(),
        })
        .await
        .unwrap();
    }
}
