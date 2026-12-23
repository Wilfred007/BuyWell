//! Application orchestration for client catalog discovery.

use std::sync::Arc;

use kudicall_common::{KeywordId, UserId};
use kudicall_domain::catalog::{
    CatalogDiscoveryPort, FavouriteCategory, ImageSearchQuery, KeywordDetail, KeywordDetailQuery,
    KeywordGroup, KeywordListQuery, KeywordPageQuery, KeywordSearchQuery, KeywordSuggestion,
    KeywordSummary, OffsetPage, ProductDiscoveryItem, ProductSearchQuery, RecommendationKind,
    RecommendationQuery, ReviewDiscoveryItem, ServiceDiscoveryItem, StoreDiscoveryItem,
};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Read-only keyword browse and discovery operations.
pub struct BrowseCatalog {
    port: Arc<dyn CatalogDiscoveryPort>,
}

impl BrowseCatalog {
    /// Build the use case over the catalog discovery seam.
    pub fn new(port: Arc<dyn CatalogDiscoveryPort>) -> Self {
        Self { port }
    }

    /// Browse grouped active keywords.
    ///
    /// # Transaction boundary
    ///
    /// Read-only; the adapter executes each projection consistently without an
    /// application-owned transaction.
    pub async fn list_keywords(
        &self,
        query: KeywordListQuery,
    ) -> Result<Vec<KeywordGroup>, UseCaseError> {
        Ok(self.port.list_keywords(&query).await?)
    }

    /// Load a keyword's combined discovery screen.
    ///
    /// # Transaction boundary
    ///
    /// Read-only. A missing keyword is converted into a stable domain error.
    pub async fn keyword_detail(
        &self,
        keyword_id: KeywordId,
        query: KeywordDetailQuery,
    ) -> Result<KeywordDetail, UseCaseError> {
        self.port
            .keyword_detail(keyword_id, &query)
            .await?
            .ok_or_else(|| DomainError::KeywordNotFound.into())
    }

    /// Load a keyword's product tab.
    pub async fn keyword_products(
        &self,
        keyword_id: KeywordId,
        query: KeywordPageQuery,
    ) -> Result<OffsetPage<ProductDiscoveryItem>, UseCaseError> {
        Ok(self.port.keyword_products(keyword_id, &query).await?)
    }

    /// Load a keyword's service tab.
    pub async fn keyword_services(
        &self,
        keyword_id: KeywordId,
        query: KeywordPageQuery,
    ) -> Result<OffsetPage<ServiceDiscoveryItem>, UseCaseError> {
        Ok(self.port.keyword_services(keyword_id, &query).await?)
    }

    /// Load reviews for stores assigned to a keyword.
    pub async fn keyword_reviews(
        &self,
        keyword_id: KeywordId,
        query: KeywordPageQuery,
    ) -> Result<OffsetPage<ReviewDiscoveryItem>, UseCaseError> {
        Ok(self.port.keyword_reviews(keyword_id, &query).await?)
    }

    /// Search active stores by keyword text.
    pub async fn search_stores(
        &self,
        query: KeywordSearchQuery,
    ) -> Result<Vec<StoreDiscoveryItem>, UseCaseError> {
        Ok(self.port.search_stores(&query).await?)
    }

    /// Search active products by keyword text.
    pub async fn search_keyword_products(
        &self,
        query: KeywordSearchQuery,
    ) -> Result<Vec<ProductDiscoveryItem>, UseCaseError> {
        Ok(self.port.search_keyword_products(&query).await?)
    }

    /// Rank keywords by recent client interactions.
    pub async fn popular_keywords(&self, limit: u32) -> Result<Vec<KeywordSummary>, UseCaseError> {
        Ok(self.port.popular_keywords(limit.clamp(1, 50)).await?)
    }
}

/// Records non-financial keyword analytics.
pub struct RecordKeywordClick {
    port: Arc<dyn CatalogDiscoveryPort>,
}

impl RecordKeywordClick {
    /// Build the use case over the catalog discovery port.
    pub fn new(port: Arc<dyn CatalogDiscoveryPort>) -> Self {
        Self { port }
    }

    /// Atomically increment today's click counter.
    ///
    /// # Transaction boundary
    ///
    /// The adapter performs one atomic upsert; no wider transaction is needed.
    pub async fn execute(&self, keyword_id: KeywordId) -> Result<(), UseCaseError> {
        Ok(self.port.track_keyword_click(keyword_id).await?)
    }
}

/// Queues a caller's keyword suggestion for later curation.
pub struct SuggestKeyword {
    port: Arc<dyn CatalogDiscoveryPort>,
}

impl SuggestKeyword {
    /// Build the use case over the catalog discovery port.
    pub fn new(port: Arc<dyn CatalogDiscoveryPort>) -> Self {
        Self { port }
    }

    /// Persist a pending suggestion after the adapter verifies its category.
    ///
    /// # Transaction boundary
    ///
    /// Category validation and insertion execute in one adapter transaction so
    /// a category cannot disappear between the check and write.
    pub async fn execute(&self, suggestion: KeywordSuggestion) -> Result<(), UseCaseError> {
        Ok(self.port.suggest_keyword(&suggestion).await?)
    }
}

/// Caller-specific keyword preference operations.
pub struct KeywordPreferences {
    port: Arc<dyn CatalogDiscoveryPort>,
}

impl KeywordPreferences {
    /// Build the use case over the catalog discovery port.
    pub fn new(port: Arc<dyn CatalogDiscoveryPort>) -> Self {
        Self { port }
    }

    /// Return whether one keyword is favourited by the caller.
    pub async fn status(
        &self,
        user_id: UserId,
        keyword_id: KeywordId,
    ) -> Result<bool, UseCaseError> {
        Ok(self.port.favourite_status(user_id, keyword_id).await?)
    }

    /// Toggle one favourite atomically and return the new state.
    ///
    /// # Transaction boundary
    ///
    /// The adapter serializes concurrent toggles in one database transaction.
    pub async fn toggle(
        &self,
        user_id: UserId,
        keyword_id: KeywordId,
    ) -> Result<bool, UseCaseError> {
        Ok(self
            .port
            .toggle_keyword_favourite(user_id, keyword_id)
            .await?)
    }

    /// List the caller's favourite store categories.
    pub async fn categories(
        &self,
        user_id: UserId,
    ) -> Result<Vec<FavouriteCategory>, UseCaseError> {
        Ok(self.port.favourite_categories(user_id).await?)
    }
}

/// Searches products through the canonical catalog projection.
pub struct SearchProducts {
    port: Arc<dyn CatalogDiscoveryPort>,
}

impl SearchProducts {
    /// Build the use case over the catalog discovery port.
    pub fn new(port: Arc<dyn CatalogDiscoveryPort>) -> Self {
        Self { port }
    }

    /// Run text/category/store/price/location product discovery.
    ///
    /// # Transaction boundary
    ///
    /// Read-only; no application transaction is opened.
    pub async fn execute(
        &self,
        query: ProductSearchQuery,
    ) -> Result<OffsetPage<ProductDiscoveryItem>, UseCaseError> {
        Ok(self.port.search_products(&query).await?)
    }

    /// Run image-similarity search when its adapter is configured.
    pub async fn by_image(
        &self,
        query: ImageSearchQuery,
    ) -> Result<Vec<ProductDiscoveryItem>, UseCaseError> {
        Ok(self.port.search_products_by_image(&query).await?)
    }
}

/// Selects store recommendations while enforcing caller ownership.
pub struct RecommendStores {
    port: Arc<dyn CatalogDiscoveryPort>,
}

impl RecommendStores {
    /// Build the use case over the catalog discovery port.
    pub fn new(port: Arc<dyn CatalogDiscoveryPort>) -> Self {
        Self { port }
    }

    /// Execute one recommendation algorithm.
    ///
    /// `actor` and the query user must match for personalized or buy-again
    /// algorithms. Public algorithms pass `None` for both.
    ///
    /// # Transaction boundary
    ///
    /// Read-only; no application transaction is opened.
    pub async fn execute(
        &self,
        actor: Option<UserId>,
        query: RecommendationQuery,
    ) -> Result<OffsetPage<StoreDiscoveryItem>, UseCaseError> {
        validate_recommendation_owner(actor, &query)?;
        Ok(self.port.recommend_stores(&query).await?)
    }
}

fn validate_recommendation_owner(
    actor: Option<UserId>,
    query: &RecommendationQuery,
) -> Result<(), UseCaseError> {
    let caller_specific = matches!(
        query.kind,
        RecommendationKind::Personalized | RecommendationKind::BuyAgain
    );
    if caller_specific && (actor.is_none() || actor != query.user_id) {
        return Err(UseCaseError::RecommendationOwnerMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::catalog::OffsetPageRequest;

    fn query(kind: RecommendationKind, user_id: Option<UserId>) -> RecommendationQuery {
        RecommendationQuery {
            kind,
            user_id,
            location: None,
            max_price: None,
            page: OffsetPageRequest::bounded(None, None, 20),
            offset: 0,
        }
    }

    #[test]
    fn personalized_queries_require_the_authenticated_path_owner() {
        let owner = UserId::generate();
        let other = UserId::generate();
        let personalized = query(RecommendationKind::Personalized, Some(owner));

        assert!(validate_recommendation_owner(Some(owner), &personalized).is_ok());
        assert!(matches!(
            validate_recommendation_owner(Some(other), &personalized),
            Err(UseCaseError::RecommendationOwnerMismatch)
        ));
        assert!(matches!(
            validate_recommendation_owner(None, &personalized),
            Err(UseCaseError::RecommendationOwnerMismatch)
        ));
    }

    #[test]
    fn public_recommendations_do_not_require_an_actor() {
        let nearby = query(RecommendationKind::Nearby, None);
        assert!(validate_recommendation_owner(None, &nearby).is_ok());
    }
}
