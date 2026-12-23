//! [`DeleteService`]: soft-delist a service while preserving order history.

use std::sync::Arc;

use kudicall_common::{Clock, ServiceId, UserId};
use kudicall_domain::commerce::{Service, ServiceRepository, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;

/// Input for delisting a service.
#[derive(Debug)]
pub struct DeleteServiceCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Listing to delist.
    pub service_id: ServiceId,
}

/// Soft-deletes a listing so durable commerce references remain valid.
pub struct DeleteService {
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
    clock: Arc<dyn Clock>,
}

impl DeleteService {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        services: Arc<dyn ServiceRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            services,
            clock,
        }
    }

    /// Authorize the caller and deactivate the listing.
    pub async fn execute(&self, cmd: DeleteServiceCommand) -> Result<Service, UseCaseError> {
        let mut listing = self
            .services
            .find_by_id(cmd.service_id)
            .await?
            .ok_or(DomainError::ServiceNotFound)?;
        require_manager(&self.members, listing.store_id, cmd.actor_user_id).await?;
        listing.is_active = false;
        listing.updated_at = self.clock.now();
        self.services.save(&listing).await?;
        Ok(listing)
    }
}
