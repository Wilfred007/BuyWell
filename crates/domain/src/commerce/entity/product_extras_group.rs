//! The [`ProductExtrasGroup`] entity: an optional product-group add-on
//! attached to a product (e.g. "add extra toppings").

use chrono::{DateTime, Utc};
use kudicall_common::{ProductGroupId, ProductId};

/// A [`ProductGroup`](super::ProductGroup) attached to a product as an
/// optional add-on selection — no minimum or maximum, unlike
/// [`ProductComplimentaryGroup`](super::ProductComplimentaryGroup). Composite
/// key (`product_id` + `group_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductExtrasGroup {
    /// The product this add-on is attached to.
    pub product_id: ProductId,
    /// The group of products the caller may add from.
    pub group_id: ProductGroupId,
    /// When the attachment was created.
    pub created_at: DateTime<Utc>,
}

impl ProductExtrasGroup {
    /// Build a new attachment. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(product_id: ProductId, group_id: ProductGroupId, now: DateTime<Utc>) -> Self {
        Self {
            product_id,
            group_id,
            created_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_sets_every_field() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let product_id = ProductId::generate();
        let group_id = ProductGroupId::generate();
        let attachment = ProductExtrasGroup::new(product_id, group_id, now);
        assert_eq!(attachment.product_id, product_id);
        assert_eq!(attachment.group_id, group_id);
        assert_eq!(attachment.created_at, now);
    }
}
