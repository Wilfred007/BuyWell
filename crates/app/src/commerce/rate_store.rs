//! [`RateStore`]: create or replace a user's review of a store.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, StoreReviewId, UserId};
use kudicall_domain::commerce::{Rating, StoreRepository, StoreReview, StoreReviewRepository};
use kudicall_domain::error::DomainError;
use kudicall_domain::promotion::ActivityActionType;

use crate::error::UseCaseError;
use crate::promotion::RecordActivityEvent;

/// Input for rating a store. A user has at most one review per store —
/// rating again replaces the previous rating and text.
#[derive(Debug)]
pub struct RateStoreCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Store being reviewed.
    pub store_id: StoreId,
    /// Star rating, 1 through 5.
    pub rating: u8,
    /// Optional free-text review.
    pub review_text: Option<String>,
}

/// Upserts one user's review of one store. Any authenticated user may
/// review any active store — this is not a store-team action, so it does
/// not go through `StoreTeamMemberRepository`.
pub struct RateStore {
    stores: Arc<dyn StoreRepository>,
    reviews: Arc<dyn StoreReviewRepository>,
    clock: Arc<dyn Clock>,
    activity: Option<Arc<RecordActivityEvent>>,
}

impl RateStore {
    /// Build the use case over its domain ports.
    pub fn new(
        stores: Arc<dyn StoreRepository>,
        reviews: Arc<dyn StoreReviewRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            stores,
            reviews,
            clock,
            activity: None,
        }
    }

    /// Also record a `StoreReviewWritten` activity event for the reviewer.
    /// Additive and optional so existing callers/tests are unaffected
    /// until a composition root opts in.
    pub fn with_activity_tracking(mut self, activity: Arc<RecordActivityEvent>) -> Self {
        self.activity = Some(activity);
        self
    }

    /// Validate and persist the review.
    pub async fn execute(&self, cmd: RateStoreCommand) -> Result<StoreReview, UseCaseError> {
        self.stores
            .find_by_id(cmd.store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;
        let rating = Rating::new(cmd.rating)?;
        let now = self.clock.now();
        let existing = self
            .reviews
            .find_by_store_and_user(cmd.store_id, cmd.actor_user_id)
            .await?;
        let review = match existing {
            Some(mut review) => {
                review.rating = rating;
                review.review_text = cmd.review_text;
                review.updated_at = now;
                review
            }
            None => StoreReview::new(
                StoreReviewId::generate(),
                cmd.store_id,
                cmd.actor_user_id,
                rating,
                cmd.review_text,
                now,
            ),
        };
        self.reviews.save(&review).await?;

        if let Some(activity) = &self.activity {
            activity
                .record(cmd.actor_user_id, ActivityActionType::StoreReviewWritten)
                .await;
        }

        Ok(review)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryStoreRepository, InMemoryStoreReviewRepository};
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::TestClock;
    use kudicall_domain::commerce::{DayHours, Store, StoreHours, StoreType};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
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

    fn use_case(db: Arc<Mutex<Db>>) -> RateStore {
        RateStore::new(
            Arc::new(InMemoryStoreRepository { db: db.clone() }),
            Arc::new(InMemoryStoreReviewRepository { db }),
            Arc::new(TestClock::new(now())),
        )
    }

    #[tokio::test]
    async fn first_rating_creates_a_review() {
        let (db, store_id) = setup();
        let reviewer = UserId::generate();
        let review = use_case(db)
            .execute(RateStoreCommand {
                actor_user_id: reviewer,
                store_id,
                rating: 4,
                review_text: Some("Good food".to_string()),
            })
            .await
            .unwrap();
        assert_eq!(review.rating.value(), 4);
        assert_eq!(review.user_id, reviewer);
    }

    #[tokio::test]
    async fn a_second_rating_replaces_the_first_rather_than_duplicating() {
        let (db, store_id) = setup();
        let reviewer = UserId::generate();
        let uc = use_case(db.clone());
        uc.execute(RateStoreCommand {
            actor_user_id: reviewer,
            store_id,
            rating: 2,
            review_text: None,
        })
        .await
        .unwrap();
        uc.execute(RateStoreCommand {
            actor_user_id: reviewer,
            store_id,
            rating: 5,
            review_text: Some("Changed my mind".to_string()),
        })
        .await
        .unwrap();
        assert_eq!(db.lock().unwrap().store_reviews.len(), 1);
        assert_eq!(db.lock().unwrap().store_reviews[0].rating.value(), 5);
    }

    #[tokio::test]
    async fn an_out_of_range_rating_is_rejected() {
        let (db, store_id) = setup();
        let err = use_case(db)
            .execute(RateStoreCommand {
                actor_user_id: UserId::generate(),
                store_id,
                rating: 0,
                review_text: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidRating)
        ));
    }

    #[tokio::test]
    async fn rating_an_unknown_store_is_rejected() {
        let db = Arc::new(Mutex::new(Db::default()));
        let err = use_case(db)
            .execute(RateStoreCommand {
                actor_user_id: UserId::generate(),
                store_id: StoreId::generate(),
                rating: 3,
                review_text: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::StoreNotFound)
        ));
    }
}
