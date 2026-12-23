//! The canonical [`Service`] listing and its shared catalog category.

use chrono::{DateTime, Utc};
use kudicall_common::{CatalogCategoryId, MediaId, ServiceId, StoreId};

use crate::commerce::value_object::Price;

/// A service offered by a store.
///
/// Images are references to ready objects owned by the media context. Removing
/// an image from a listing detaches the reference; it does not delete the
/// reusable media object or call its storage provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// This listing's identifier.
    pub id: ServiceId,
    /// The store that offers the service.
    pub store_id: StoreId,
    /// The shared catalog category used for filtering.
    pub category_id: CatalogCategoryId,
    /// The service's display name.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// The current authoritative listing price.
    pub price: Price,
    /// Whether buyers may currently discover the listing.
    pub is_active: bool,
    /// Ready media objects displayed in stable order, capped at five.
    pub images: Vec<ServiceImage>,
    /// When the listing was created.
    pub created_at: DateTime<Utc>,
    /// When the listing or its image attachments last changed.
    pub updated_at: DateTime<Utc>,
}

impl Service {
    /// Build a new active service listing after validating its attachments.
    pub fn new(input: NewService) -> Result<Self, crate::error::DomainError> {
        validate_images(&input.images)?;
        Ok(Self {
            id: input.id,
            store_id: input.store_id,
            category_id: input.category_id,
            name: input.name,
            description: input.description,
            price: input.price,
            is_active: true,
            images: input.images,
            created_at: input.now,
            updated_at: input.now,
        })
    }

    /// Replace the listing's image references after enforcing the five-image
    /// cap and rejecting duplicate media ids.
    pub fn replace_images(
        &mut self,
        images: Vec<ServiceImage>,
    ) -> Result<(), crate::error::DomainError> {
        validate_images(&images)?;
        self.images = images;
        Ok(())
    }
}

/// Validated construction fields for a new service listing.
#[derive(Debug)]
pub struct NewService {
    /// Fresh listing identifier.
    pub id: ServiceId,
    /// Store offering the service.
    pub store_id: StoreId,
    /// Shared catalog category.
    pub category_id: CatalogCategoryId,
    /// Display name.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Strictly-positive authoritative price.
    pub price: Price,
    /// Confirmed ordered image projections.
    pub images: Vec<ServiceImage>,
    /// Injected creation time.
    pub now: DateTime<Utc>,
}

fn validate_images(images: &[ServiceImage]) -> Result<(), crate::error::DomainError> {
    if images.len() > 5 {
        return Err(crate::error::DomainError::TooManyServiceImages);
    }
    let unique = images
        .iter()
        .map(|image| image.media_id)
        .collect::<std::collections::HashSet<_>>();
    if unique.len() != images.len() {
        return Err(crate::error::DomainError::DuplicateServiceImage);
    }
    Ok(())
}

/// A ready media object projected into a service listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceImage {
    /// The media-context identifier used to detach this image.
    pub media_id: MediaId,
    /// Public delivery URL recorded when the media upload was confirmed.
    pub url: String,
}

/// A shared, platform-managed catalog category used by products and services.
///
/// D13 exposes this read model but deliberately does not own category CRUD;
/// later taxonomy work must extend this same concept rather than introducing
/// another service-only category table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogCategory {
    /// This category's identifier.
    pub id: CatalogCategoryId,
    /// Human-readable category name.
    pub name: String,
    /// Optional explanatory text.
    pub description: Option<String>,
    /// Optional icon managed by the media context.
    pub icon_media_id: Option<MediaId>,
    /// Whether the category may be used for public discovery.
    pub is_active: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use kudicall_common::{Currency, Money};
    use rust_decimal::dec;

    fn image(id: MediaId) -> ServiceImage {
        ServiceImage {
            media_id: id,
            url: "https://example.com/image".to_string(),
        }
    }

    fn service(
        price: rust_decimal::Decimal,
        images: Vec<ServiceImage>,
    ) -> Result<Service, crate::error::DomainError> {
        Service::new(NewService {
            id: ServiceId::generate(),
            store_id: StoreId::generate(),
            category_id: CatalogCategoryId::generate(),
            name: "Hair styling".to_string(),
            description: None,
            price: Price::new(Money::new(price, Currency::Ngn).unwrap())?,
            images,
            now: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        })
    }

    #[test]
    fn positive_price_builds_an_active_listing() {
        let listing = service(dec!(2500.00), vec![image(MediaId::generate())]).unwrap();
        assert!(listing.is_active);
        assert_eq!(listing.price.money().amount(), dec!(2500.00));
    }

    #[test]
    fn zero_and_negative_prices_are_rejected() {
        assert_eq!(
            service(dec!(0), vec![]),
            Err(crate::error::DomainError::NonPositivePrice)
        );
        assert_eq!(
            service(dec!(-1), vec![]),
            Err(crate::error::DomainError::NonPositivePrice)
        );
    }

    #[test]
    fn more_than_five_images_are_rejected() {
        let images = (0..6).map(|_| image(MediaId::generate())).collect();
        assert_eq!(
            service(dec!(1), images),
            Err(crate::error::DomainError::TooManyServiceImages)
        );
    }

    #[test]
    fn duplicate_images_are_rejected() {
        let image = MediaId::generate();
        assert_eq!(
            service(dec!(1), vec![self::image(image), self::image(image)]),
            Err(crate::error::DomainError::DuplicateServiceImage)
        );
    }
}
