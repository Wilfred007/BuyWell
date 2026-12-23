//! [`ListStoreServices`]: owner/team-scoped service management listing.

use std::sync::Arc;

use kudicall_common::{CatalogCategoryId, StoreId, UserId};
use kudicall_domain::commerce::{ServicePage, ServiceRepository, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Filters for a store's service-management listing.
#[derive(Debug)]
pub struct ListStoreServicesCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Store to list.
    pub store_id: StoreId,
    /// Optional category filter.
    pub category_id: Option<CatalogCategoryId>,
    /// One-based page.
    pub page: i64,
    /// Rows per page, from 1 through 100.
    pub per_page: i64,
}

/// Lists services only for members of that store, preventing cross-store reads.
pub struct ListStoreServices {
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
}

impl ListStoreServices {
    /// Build the query use case.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        services: Arc<dyn ServiceRepository>,
    ) -> Self {
        Self { members, services }
    }

    /// Authorize and return the requested page.
    pub async fn execute(
        &self,
        cmd: ListStoreServicesCommand,
    ) -> Result<ServicePage, UseCaseError> {
        if cmd.page < 1 || !(1..=100).contains(&cmd.per_page) {
            return Err(DomainError::InvalidServicePagination.into());
        }
        if self
            .members
            .find(cmd.store_id, cmd.actor_user_id)
            .await?
            .is_none()
        {
            return Err(DomainError::NotAuthorizedForStore.into());
        }
        Ok(self
            .services
            .list_by_store(cmd.store_id, cmd.category_id, cmd.page, cmd.per_page)
            .await?)
    }
}
