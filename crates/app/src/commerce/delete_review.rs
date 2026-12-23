//! [`DeleteReview`]: remove a user's own review of a store.

use std::sync::Arc;

use kudicall_common::{StoreReviewId, UserId};
use kudicall_domain::commerce::StoreReviewRepository;
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for deleting a review.
#[derive(Debug)]
pub struct DeleteReviewCommand {
    /// Authenticated caller — must be the review's own author.
    pub actor_user_id: UserId,
    /// Review to delete.
    pub review_id: StoreReviewId,
}

/// Deletes a review after checking the caller wrote it.
pub struct DeleteReview {
    reviews: Arc<dyn StoreReviewRepository>,
}

impl DeleteReview {
    /// Build the use case over its port.
    pub fn new(reviews: Arc<dyn StoreReviewRepository>) -> Self {
        Self { reviews }
    }

    /// Authorize and delete.
    pub async fn execute(&self, cmd: DeleteReviewCommand) -> Result<(), UseCaseError> {
        let review = self
            .reviews
            .find_by_id(cmd.review_id)
            .await?
            .ok_or(DomainError::StoreReviewNotFound)?;
        if review.user_id != cmd.actor_user_id {
            return Err(DomainError::NotAuthorizedForReview.into());
        }
        self.reviews.delete(cmd.review_id).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::rate_store::{RateStore, RateStoreCommand};
    use crate::commerce::testing::{Db, InMemoryStoreRepository, InMemoryStoreReviewRepository};
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::{StoreId, TestClock};
    use kudicall_domain::commerce::{DayHours, Store, StoreHours, StoreType};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    async fn seed_review(db: Arc<Mutex<Db>>, store_id: StoreId, reviewer: UserId) -> StoreReviewId {
        let rate = RateStore::new(
            Arc::new(InMemoryStoreRepository { db: db.clone() }),
            Arc::new(InMemoryStoreReviewRepository { db }),
            Arc::new(TestClock::new(now())),
        );
        rate.execute(RateStoreCommand {
            actor_user_id: reviewer,
            store_id,
            rating: 3,
            review_text: None,
        })
        .await
        .unwrap()
        .id
    }

    fn setup() -> (Arc<Mutex<Db>>, StoreId) {
        let owner = UserId::generate();
        let store_id = StoreId::generate();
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
        (db, store_id)
    }

    #[tokio::test]
    async fn the_author_can_delete_their_own_review() {
        let (db, store_id) = setup();
        let reviewer = UserId::generate();
        let review_id = seed_review(db.clone(), store_id, reviewer).await;
        let delete = DeleteReview::new(Arc::new(InMemoryStoreReviewRepository { db: db.clone() }));
        delete
            .execute(DeleteReviewCommand {
                actor_user_id: reviewer,
                review_id,
            })
            .await
            .unwrap();
        assert!(db.lock().unwrap().store_reviews.is_empty());
    }

    #[tokio::test]
    async fn a_stranger_cannot_delete_someone_elses_review() {
        let (db, store_id) = setup();
        let reviewer = UserId::generate();
        let stranger = UserId::generate();
        let review_id = seed_review(db.clone(), store_id, reviewer).await;
        let delete = DeleteReview::new(Arc::new(InMemoryStoreReviewRepository { db: db.clone() }));
        let err = delete
            .execute(DeleteReviewCommand {
                actor_user_id: stranger,
                review_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForReview)
        ));
        assert_eq!(db.lock().unwrap().store_reviews.len(), 1);
    }
}
