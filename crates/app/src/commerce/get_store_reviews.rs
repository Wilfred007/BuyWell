//! Public store-review reads.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{StoreReview, StoreReviewRepository};

use crate::error::UseCaseError;

/// Lists a store's reviews, newest first.
pub struct ListStoreReviews {
    reviews: Arc<dyn StoreReviewRepository>,
}

impl ListStoreReviews {
    /// Build the query use case.
    pub fn new(reviews: Arc<dyn StoreReviewRepository>) -> Self {
        Self { reviews }
    }

    /// Return every review of `store_id`.
    pub async fn execute(&self, store_id: StoreId) -> Result<Vec<StoreReview>, UseCaseError> {
        Ok(self.reviews.list_by_store(store_id).await?)
    }
}

/// Fetches one user's own review of a store, if any — used to render
/// "you already reviewed this store" state.
pub struct GetUserReview {
    reviews: Arc<dyn StoreReviewRepository>,
}

impl GetUserReview {
    /// Build the query use case.
    pub fn new(reviews: Arc<dyn StoreReviewRepository>) -> Self {
        Self { reviews }
    }

    /// Return the caller's review of `store_id`, if they have written one.
    pub async fn execute(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreReview>, UseCaseError> {
        Ok(self
            .reviews
            .find_by_store_and_user(store_id, user_id)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::rate_store::{RateStore, RateStoreCommand};
    use crate::commerce::testing::{Db, InMemoryStoreRepository, InMemoryStoreReviewRepository};
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::TestClock;
    use kudicall_domain::commerce::{DayHours, Store, StoreHours, StoreType};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn list_and_get_user_review_reflect_a_saved_rating() {
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let reviewer = UserId::generate();
        let hours = StoreHours::new(
            [
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ]
            .into_iter()
            .map(|day_of_week| DayHours {
                day_of_week,
                open_time: None,
                close_time: None,
            })
            .collect(),
        )
        .unwrap();
        let store = Store::new(
            store_id,
            owner,
            "Ada's Kitchen".to_string(),
            None,
            StoreType::Product,
            hours,
            now(),
        );
        let db = Arc::new(Mutex::new(Db::default()));
        db.lock().unwrap().stores.push(store);

        RateStore::new(
            Arc::new(InMemoryStoreRepository { db: db.clone() }),
            Arc::new(InMemoryStoreReviewRepository { db: db.clone() }),
            Arc::new(TestClock::new(now())),
        )
        .execute(RateStoreCommand {
            actor_user_id: reviewer,
            store_id,
            rating: 5,
            review_text: None,
        })
        .await
        .unwrap();

        let list =
            ListStoreReviews::new(Arc::new(InMemoryStoreReviewRepository { db: db.clone() }))
                .execute(store_id)
                .await
                .unwrap();
        assert_eq!(list.len(), 1);

        let mine = GetUserReview::new(Arc::new(InMemoryStoreReviewRepository { db }))
            .execute(store_id, reviewer)
            .await
            .unwrap();
        assert!(mine.is_some());
    }
}
