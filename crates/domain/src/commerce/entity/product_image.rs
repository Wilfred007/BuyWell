//! The [`ProductImage`] entity: a ready media object attached to a product.

use chrono::{DateTime, Utc};
use kudicall_common::{MediaId, ProductId};

/// A ready image media object attached to a product at a display position.
/// Composite key (`product_id` + `media_id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductImage {
    /// The product displaying this image.
    pub product_id: ProductId,
    /// The attached media object.
    pub media_id: MediaId,
    /// The media object's public delivery URL.
    pub url: String,
    /// Display position, from zero through four.
    pub position: u8,
    /// When the attachment was created.
    pub created_at: DateTime<Utc>,
}

impl ProductImage {
    /// Build a new product-image attachment.
    pub fn new(
        product_id: ProductId,
        media_id: MediaId,
        url: String,
        position: u8,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            product_id,
            media_id,
            url,
            position,
            created_at: now,
        }
    }
}
