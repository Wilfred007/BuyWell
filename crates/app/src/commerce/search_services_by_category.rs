//! [`SearchServicesByCategory`]: public active service discovery.

use std::sync::Arc;

use kudicall_common::CatalogCategoryId;
use kudicall_domain::commerce::{ServicePage, ServiceRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Category and text filters for service discovery.
#[derive(Debug)]
pub struct SearchServicesByCategoryQuery {
    /// Category to search.
    pub category_id: CatalogCategoryId,
    /// Optional case-insensitive name/description fragment.
    pub query: Option<String>,
    /// One-based page.
    pub page: i64,
    /// Rows per page, from 1 through 100.
    pub per_page: i64,
}

/// Searches active listings without introducing the D16 external search index.
pub struct SearchServicesByCategory {
    services: Arc<dyn ServiceRepository>,
}

impl SearchServicesByCategory {
    /// Build the query use case.
    pub fn new(services: Arc<dyn ServiceRepository>) -> Self {
        Self { services }
    }

    /// Return matching active listings at current authoritative prices.
    pub async fn execute(
        &self,
        query: SearchServicesByCategoryQuery,
    ) -> Result<ServicePage, UseCaseError> {
        if query.page < 1 || !(1..=100).contains(&query.per_page) {
            return Err(DomainError::InvalidServicePagination.into());
        }
        Ok(self
            .services
            .search_by_category(
                query.category_id,
                query.query.as_deref(),
                query.page,
                query.per_page,
            )
            .await?)
    }
}
