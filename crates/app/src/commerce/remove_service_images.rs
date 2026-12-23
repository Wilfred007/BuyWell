//! [`RemoveServiceImages`]: detach media from an owned service listing.

use std::collections::HashSet;
use std::sync::Arc;

use kudicall_common::{Clock, MediaId, ServiceId, UserId};
use kudicall_domain::commerce::{Service, ServiceRepository, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;

/// Image references to detach from a service listing.
#[derive(Debug)]
pub struct RemoveServiceImagesCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Listing to modify.
    pub service_id: ServiceId,
    /// Media ids to detach.
    pub image_ids: Vec<MediaId>,
}

/// Detaches listing references without deleting reusable media/provider objects.
pub struct RemoveServiceImages {
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
    clock: Arc<dyn Clock>,
}

impl RemoveServiceImages {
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

    /// Authorize and persist the reduced attachment list.
    pub async fn execute(&self, cmd: RemoveServiceImagesCommand) -> Result<Service, UseCaseError> {
        let mut listing = self
            .services
            .find_by_id(cmd.service_id)
            .await?
            .ok_or(DomainError::ServiceNotFound)?;
        require_manager(&self.members, listing.store_id, cmd.actor_user_id).await?;
        let removed: HashSet<_> = cmd.image_ids.into_iter().collect();
        listing
            .images
            .retain(|image| !removed.contains(&image.media_id));
        listing.updated_at = self.clock.now();
        self.services.save(&listing).await?;
        Ok(listing)
    }
}
