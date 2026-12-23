//! [`ListFavouriteKeywords`]: read the caller's own favourited keywords.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::catalog::{Keyword, KeywordFavouriteRepository};

use crate::error::UseCaseError;

/// Lists the caller's own favourited keywords.
pub struct ListFavouriteKeywords {
    repo: Arc<dyn KeywordFavouriteRepository>,
}

impl ListFavouriteKeywords {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn KeywordFavouriteRepository>) -> Self {
        Self { repo }
    }

    /// Every keyword `user_id` has favourited.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<Keyword>, UseCaseError> {
        Ok(self.repo.list_for_user(user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::DateTime;
    use kudicall_common::KeywordId;

    use super::*;
    use crate::catalog::testing::{FakeKeywordFavouriteRepository, SharedStore, Store};

    fn t0() -> DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn scoped_to_the_requesting_user() {
        let keyword = Keyword::new(
            KeywordId::generate(),
            "Jollof Rice".to_string(),
            None,
            None,
            true,
            t0(),
        );
        let user_a = UserId::generate();
        let user_b = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            keywords: vec![keyword.clone()],
            favourites: vec![(user_a, keyword.id)],
        }));
        let repo: Arc<dyn KeywordFavouriteRepository> =
            Arc::new(FakeKeywordFavouriteRepository { store });

        let uc = ListFavouriteKeywords::new(repo);
        assert_eq!(uc.execute(user_a).await.unwrap().len(), 1);
        assert_eq!(uc.execute(user_b).await.unwrap().len(), 0);
    }
}
