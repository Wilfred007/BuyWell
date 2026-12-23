use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Store statistics response model
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreStatistics {
    /// Total number of products created by the store
    pub total_products: i64,
    /// Average rating of the store (0-5 scale)
    pub average_rating: f64,
    /// Total number of distinct categories used by the store
    pub total_categories: i64,
    /// Store ID
    pub store_id: Uuid,
}

impl Default for StoreStatistics {
    fn default() -> Self {
        Self {
            total_products: 0,
            average_rating: 0.0,
            total_categories: 0,
            store_id: Uuid::nil(),
        }
    }
}
