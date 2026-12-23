//! The [`StoreReview`] entity: one user's rating and optional text review of
//! one store.

use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, StoreReviewId, UserId};

use crate::commerce::value_object::Rating;

/// One user's review of one store. A user may have at most one review per
/// store — creating a second review replaces the first (upsert semantics),
/// mirrored by the repository's `save`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreReview {
    /// This review's identifier.
    pub id: StoreReviewId,
    /// The reviewed store.
    pub store_id: StoreId,
    /// The reviewer.
    pub user_id: UserId,
    /// The star rating.
    pub rating: Rating,
    /// Optional free-text review.
    pub review_text: Option<String>,
    /// When the review was first created.
    pub created_at: DateTime<Utc>,
    /// When the review was last updated.
    pub updated_at: DateTime<Utc>,
}

impl StoreReview {
    /// Build a new review. `now` comes from the caller's injected `Clock`.
    pub fn new(
        id: StoreReviewId,
        store_id: StoreId,
        user_id: UserId,
        rating: Rating,
        review_text: Option<String>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            store_id,
            user_id,
            rating,
            review_text,
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_builds_the_given_fields() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let id = StoreReviewId::generate();
        let store_id = StoreId::generate();
        let user_id = UserId::generate();
        let rating = Rating::new(4).unwrap();
        let review = StoreReview::new(
            id,
            store_id,
            user_id,
            rating,
            Some("Great service".to_string()),
            now,
        );
        assert_eq!(review.id, id);
        assert_eq!(review.store_id, store_id);
        assert_eq!(review.user_id, user_id);
        assert_eq!(review.rating, rating);
        assert_eq!(review.created_at, now);
        assert_eq!(review.updated_at, now);
    }
}
