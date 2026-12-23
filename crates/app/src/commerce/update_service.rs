//! [`UpdateService`]: change an active service listing.

use std::sync::Arc;

use kudicall_common::{CatalogCategoryId, Clock, MediaId, Money, ServiceId, UserId};
use kudicall_domain::commerce::{
    Price, Service, ServiceRepository, StoreRepository, StoreStatus, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::MediaRepository;

use crate::commerce::service_support::{load_images, require_manager};
use crate::error::UseCaseError;

/// Partial service-listing update; outer `None` leaves a field unchanged.
#[derive(Debug)]
pub struct UpdateServiceCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Listing to update.
    pub service_id: ServiceId,
    /// Replacement category.
    pub category_id: Option<CatalogCategoryId>,
    /// Replacement name.
    pub name: Option<String>,
    /// Replacement description; `Some(None)` clears it.
    pub description: Option<Option<String>>,
    /// Replacement authoritative price.
    pub price: Option<Money>,
    /// Replacement complete image list.
    pub image_ids: Option<Vec<MediaId>>,
}

/// Updates an active listing after enforcing store ownership and media state.
///
/// # Transaction boundary
///
/// The repository atomically updates the listing and replaces attachments.
/// Confirmed media is read before that transaction; no provider call occurs.
pub struct UpdateService {
    stores: Arc<dyn StoreRepository>,
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
    media: Arc<dyn MediaRepository>,
    clock: Arc<dyn Clock>,
}

impl UpdateService {
    /// Build the use case over its domain ports.
    pub fn new(
        stores: Arc<dyn StoreRepository>,
        members: Arc<dyn StoreTeamMemberRepository>,
        services: Arc<dyn ServiceRepository>,
        media: Arc<dyn MediaRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            stores,
            members,
            services,
            media,
            clock,
        }
    }

    /// Apply and persist the requested changes.
    pub async fn execute(&self, cmd: UpdateServiceCommand) -> Result<Service, UseCaseError> {
        let mut listing = self
            .services
            .find_by_id(cmd.service_id)
            .await?
            .ok_or(DomainError::ServiceNotFound)?;
        if !listing.is_active {
            return Err(DomainError::ServiceInactive.into());
        }
        let store = self
            .stores
            .find_by_id(listing.store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;
        if store.status != StoreStatus::Active {
            return Err(DomainError::StoreInactive.into());
        }
        require_manager(&self.members, listing.store_id, cmd.actor_user_id).await?;
        if let Some(category_id) = cmd.category_id {
            let category = self
                .services
                .find_category(category_id)
                .await?
                .filter(|category| category.is_active)
                .ok_or(DomainError::CatalogCategoryNotFound)?;
            listing.category_id = category.id;
        }
        if let Some(name) = cmd.name {
            listing.name = name;
        }
        if let Some(description) = cmd.description {
            listing.description = description;
        }
        if let Some(price) = cmd.price {
            listing.price = Price::new(price)?;
        }
        if let Some(image_ids) = cmd.image_ids {
            listing
                .replace_images(load_images(&self.media, cmd.actor_user_id, image_ids).await?)?;
        }
        listing.updated_at = self.clock.now();
        self.services.save(&listing).await?;
        Ok(listing)
    }
}
