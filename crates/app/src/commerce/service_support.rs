//! Shared authorization and media validation for service-listing mutations.

use std::sync::Arc;

use kudicall_common::{MediaId, StoreId, UserId};
use kudicall_domain::commerce::{ServiceImage, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{MediaKind, MediaRepository, MediaStatus};

use crate::error::UseCaseError;

pub(crate) async fn require_manager(
    members: &Arc<dyn StoreTeamMemberRepository>,
    store_id: StoreId,
    actor_user_id: UserId,
) -> Result<(), UseCaseError> {
    let allowed = members
        .find(store_id, actor_user_id)
        .await?
        .map(|member| member.role.can_manage_products())
        .unwrap_or(false);
    if !allowed {
        return Err(DomainError::NotAuthorizedForStore.into());
    }
    Ok(())
}

pub(crate) async fn load_images(
    media: &Arc<dyn MediaRepository>,
    actor_user_id: UserId,
    image_ids: Vec<MediaId>,
) -> Result<Vec<ServiceImage>, UseCaseError> {
    let mut images = Vec::with_capacity(image_ids.len());
    for media_id in image_ids {
        let object = media
            .find_by_id(actor_user_id, media_id)
            .await?
            .ok_or(DomainError::InvalidServiceImage)?;
        if object.kind != MediaKind::Image || object.status != MediaStatus::Ready {
            return Err(DomainError::InvalidServiceImage.into());
        }
        let url = object.url.ok_or(DomainError::InvalidServiceImage)?;
        images.push(ServiceImage { media_id, url });
    }
    Ok(images)
}
