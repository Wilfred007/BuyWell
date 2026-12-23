//! The [`ProductLike`] entity: one user's like of one product.

use chrono::{DateTime, Utc};
use kudicall_common::{ProductId, UserId};

use super::Product;

/// One user's like of one product. Natural composite key `(product_id,
/// user_id)` — no synthetic id, mirrors [`StoreTeamMember`](super::StoreTeamMember).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductLike {
    /// The liked product.
    pub product_id: ProductId,
    /// The user who liked it.
    pub user_id: UserId,
    /// When the like was recorded.
    pub created_at: DateTime<Utc>,
}

impl ProductLike {
    /// Build a like record. `now` comes from the caller's injected `Clock`.
    pub fn new(product_id: ProductId, user_id: UserId, now: DateTime<Utc>) -> Self {
        Self {
            product_id,
            user_id,
            created_at: now,
        }
    }
}

/// A liked product with the display fields its list card needs, read in one
/// query so the client never resolves a store or image per card.
#[derive(Debug, Clone, PartialEq)]
pub struct LikedProduct {
    /// The liked product.
    pub product: Product,
    /// When the caller liked it; the primary sort key of the liked list.
    pub liked_at: DateTime<Utc>,
    /// The owning store's display name.
    pub store_name: String,
    /// The owning store's image. Stores have no image column yet, so this is
    /// `None` until one exists.
    pub store_image_url: Option<String>,
    /// The product's first image (lowest position), if it has any.
    pub image_url: Option<String>,
}

/// Keyset position in the liked list, ordered `liked_at DESC, product_id
/// DESC`. Both fields are needed: two likes can share a `liked_at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LikedProductCursor {
    /// The last row's `liked_at`.
    pub liked_at: DateTime<Utc>,
    /// The last row's product id, breaking ties on `liked_at`.
    pub product_id: ProductId,
}

impl LikedProduct {
    /// The cursor that continues the list after this row.
    pub fn cursor(&self) -> LikedProductCursor {
        LikedProductCursor {
            liked_at: self.liked_at,
            product_id: self.product.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_builds_the_given_fields() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let product_id = ProductId::generate();
        let user_id = UserId::generate();
        let like = ProductLike::new(product_id, user_id, now);
        assert_eq!(like.product_id, product_id);
        assert_eq!(like.user_id, user_id);
        assert_eq!(like.created_at, now);
    }
}
