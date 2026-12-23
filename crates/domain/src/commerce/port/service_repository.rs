//! Persistence port for service listings and their category read model.

use kudicall_common::{CatalogCategoryId, ServiceId, StoreId};

use crate::commerce::entity::{CatalogCategory, Service};
use crate::error::DomainError;

/// A bounded page of service listings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServicePage {
    /// Listings in deterministic newest-first order.
    pub services: Vec<Service>,
    /// Total listings matching the filter before pagination.
    pub total: i64,
    /// One-based requested page.
    pub page: i64,
    /// Maximum rows requested for the page.
    pub per_page: i64,
}

/// Service-listing persistence and the minimal shared category reads needed
/// to validate and filter listings.
#[async_trait::async_trait]
pub trait ServiceRepository: Send + Sync {
    /// Find a listing by id, including its ordered media references.
    async fn find_by_id(&self, id: ServiceId) -> Result<Option<Service>, DomainError>;

    /// List a store's listings, optionally restricted to one category.
    async fn list_by_store(
        &self,
        store_id: StoreId,
        category_id: Option<CatalogCategoryId>,
        page: i64,
        per_page: i64,
    ) -> Result<ServicePage, DomainError>;

    /// Search active listings in one category by optional name/description text.
    async fn search_by_category(
        &self,
        category_id: CatalogCategoryId,
        query: Option<&str>,
        page: i64,
        per_page: i64,
    ) -> Result<ServicePage, DomainError>;

    /// Insert or update a listing and replace its ordered media attachments.
    async fn save(&self, service: &Service) -> Result<(), DomainError>;

    /// Find one shared catalog category.
    async fn find_category(
        &self,
        id: CatalogCategoryId,
    ) -> Result<Option<CatalogCategory>, DomainError>;

    /// List active shared catalog categories in name order.
    async fn list_categories(&self) -> Result<Vec<CatalogCategory>, DomainError>;
}
