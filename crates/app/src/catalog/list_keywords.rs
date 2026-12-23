//! [`ListKeywords`]: read every active catalog keyword.

use std::sync::Arc;

use kudicall_domain::catalog::{Keyword, KeywordRepository};

use crate::error::UseCaseError;

/// Lists every active keyword.
pub struct ListKeywords {
    repo: Arc<dyn KeywordRepository>,
}

impl ListKeywords {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn KeywordRepository>) -> Self {
        Self { repo }
    }

    /// Every keyword with `is_active`.
    pub async fn execute(&self) -> Result<Vec<Keyword>, UseCaseError> {
        Ok(self.repo.list_active().await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::DateTime;
    use kudicall_common::KeywordId;

    use super::*;
    use crate::catalog::testing::{FakeKeywordRepository, SharedStore, Store};

    fn t0() -> DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn keyword(is_active: bool) -> Keyword {
        Keyword::new(
            KeywordId::generate(),
            "Jollof Rice".to_string(),
            None,
            None,
            is_active,
            t0(),
        )
    }

    #[tokio::test]
    async fn returns_only_active_keywords() {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            keywords: vec![keyword(true), keyword(false)],
            favourites: Vec::new(),
        }));
        let repo: Arc<dyn KeywordRepository> = Arc::new(FakeKeywordRepository { store });

        let uc = ListKeywords::new(repo);
        let keywords = uc.execute().await.unwrap();

        assert_eq!(keywords.len(), 1);
        assert!(keywords[0].is_active);
    }
}
