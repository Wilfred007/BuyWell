use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoreRating {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub rating: f64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct StoreRatingRequest {
    pub store_id: Uuid,
    pub rating: f64,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoreReview {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub rating: f64,
    pub review_text: Option<String>,
    pub review_type: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreReviewDto {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub rating: f64,
    pub review_text: Option<String>,
    pub review_type: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub user_name: Option<String>,
    pub user_profile_image_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StoreReviewRequest {
    pub store_id: Uuid,
    pub rating: f64,
    pub review_text: Option<String>,
    /// Optional; defaults to \"order\" if not provided
    pub review_type: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StoreReviewsResponse {
    pub reviews: Vec<StoreReviewDto>,
    pub total_count: i64,
    pub average_rating: f64,
    pub rating_distribution: RatingDistribution,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RatingDistribution {
    pub five_star: i64,
    pub four_star: i64,
    pub three_star: i64,
    pub two_star: i64,
    pub one_star: i64,
}

impl RatingDistribution {
    pub fn total_ratings(&self) -> i64 {
        self.five_star + self.four_star + self.three_star + self.two_star + self.one_star
    }
}

impl From<StoreReview> for StoreReviewDto {
    fn from(review: StoreReview) -> Self {
        Self {
            id: review.id,
            user_id: review.user_id,
            store_id: review.store_id,
            rating: review.rating,
            review_text: review.review_text,
            review_type: review.review_type,
            created_at: review.created_at,
            updated_at: review.updated_at,
            user_name: None,
            user_profile_image_url: None,
        }
    }
}
