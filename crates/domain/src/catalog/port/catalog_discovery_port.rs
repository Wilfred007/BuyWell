//! The client-facing catalog discovery seam.

use kudicall_common::{KeywordId, UserId};

use crate::catalog::discovery::{
    FavouriteCategory, ImageSearchQuery, KeywordDetail, KeywordDetailQuery, KeywordGroup,
    KeywordListQuery, KeywordPageQuery, KeywordSearchQuery, KeywordSuggestion, KeywordSummary,
    OffsetPage, ProductDiscoveryItem, ProductSearchQuery, RecommendationQuery, ReviewDiscoveryItem,
    ServiceDiscoveryItem, StoreDiscoveryItem,
};
use crate::error::DomainError;

/// Reads catalog projections and records non-financial discovery interactions.
#[async_trait::async_trait]
pub trait CatalogDiscoveryPort: Send + Sync {
    /// Browse grouped active keywords.
    async fn list_keywords(
        &self,
        query: &KeywordListQuery,
    ) -> Result<Vec<KeywordGroup>, DomainError>;

    /// Load the combined keyword discovery screen.
    async fn keyword_detail(
        &self,
        keyword_id: KeywordId,
        query: &KeywordDetailQuery,
    ) -> Result<Option<KeywordDetail>, DomainError>;

    /// Load one keyword's product tab.
    async fn keyword_products(
        &self,
        keyword_id: KeywordId,
        query: &KeywordPageQuery,
    ) -> Result<OffsetPage<ProductDiscoveryItem>, DomainError>;

    /// Load one keyword's service tab.
    async fn keyword_services(
        &self,
        keyword_id: KeywordId,
        query: &KeywordPageQuery,
    ) -> Result<OffsetPage<ServiceDiscoveryItem>, DomainError>;

    /// Load reviews of stores assigned to one keyword.
    async fn keyword_reviews(
        &self,
        keyword_id: KeywordId,
        query: &KeywordPageQuery,
    ) -> Result<OffsetPage<ReviewDiscoveryItem>, DomainError>;

    /// Search active stores by keyword text.
    async fn search_stores(
        &self,
        query: &KeywordSearchQuery,
    ) -> Result<Vec<StoreDiscoveryItem>, DomainError>;

    /// Search active products by keyword text.
    async fn search_keyword_products(
        &self,
        query: &KeywordSearchQuery,
    ) -> Result<Vec<ProductDiscoveryItem>, DomainError>;

    /// Return keywords ranked by thirty-day interactions.
    async fn popular_keywords(&self, limit: u32) -> Result<Vec<KeywordSummary>, DomainError>;

    /// Record one click for an existing active keyword.
    async fn track_keyword_click(&self, keyword_id: KeywordId) -> Result<(), DomainError>;

    /// Store a user-submitted keyword suggestion after validating its category.
    async fn suggest_keyword(&self, suggestion: &KeywordSuggestion) -> Result<(), DomainError>;

    /// Test whether the caller currently favourites a keyword.
    async fn favourite_status(
        &self,
        user_id: UserId,
        keyword_id: KeywordId,
    ) -> Result<bool, DomainError>;

    /// Atomically toggle a keyword favourite and return its new state.
    async fn toggle_keyword_favourite(
        &self,
        user_id: UserId,
        keyword_id: KeywordId,
    ) -> Result<bool, DomainError>;

    /// List the caller's favourite store categories.
    async fn favourite_categories(
        &self,
        user_id: UserId,
    ) -> Result<Vec<FavouriteCategory>, DomainError>;

    /// Search products with text, price, store, category, and location filters.
    async fn search_products(
        &self,
        query: &ProductSearchQuery,
    ) -> Result<OffsetPage<ProductDiscoveryItem>, DomainError>;

    /// Search products by visual similarity to supplied image bytes.
    async fn search_products_by_image(
        &self,
        query: &ImageSearchQuery,
    ) -> Result<Vec<ProductDiscoveryItem>, DomainError>;

    /// Select stores using one recommendation algorithm.
    async fn recommend_stores(
        &self,
        query: &RecommendationQuery,
    ) -> Result<OffsetPage<StoreDiscoveryItem>, DomainError>;
}
