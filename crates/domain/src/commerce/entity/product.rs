//! The [`Product`] entity: an item a store sells.

use chrono::{DateTime, Utc};
use kudicall_common::{ProductId, StoreId};

use crate::commerce::value_object::Price;

/// A product listed by a store. Simple by design this slice — no variants,
/// no options, no search indexing (spec §2 non-goals).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    /// This product's identifier.
    pub id: ProductId,
    /// The store this product belongs to.
    pub store_id: StoreId,
    /// The product's display name.
    pub name: String,
    /// An optional longer description.
    pub description: Option<String>,
    /// The listing price.
    pub price: Price,
    /// Whether the product is currently listed. Deactivation is soft —
    /// `false` never deletes the row (order history, once slice 2 exists,
    /// must still be able to name the product it was ordered from).
    pub is_active: bool,
    /// When the product was created.
    pub created_at: DateTime<Utc>,
    /// When the product was last updated.
    pub updated_at: DateTime<Utc>,
}

impl Product {
    /// Build a new, active product. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(
        id: ProductId,
        store_id: StoreId,
        name: String,
        description: Option<String>,
        price: Price,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            store_id,
            name,
            description,
            price,
            is_active: true,
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use kudicall_common::{Currency, Money};
    use rust_decimal::dec;

    #[test]
    fn new_builds_an_active_product() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let id = ProductId::generate();
        let store_id = StoreId::generate();
        let price = Price::new(Money::new(dec!(2500.00), Currency::Ngn).unwrap()).unwrap();
        let product = Product::new(
            id,
            store_id,
            "Ankara fabric, 6 yards".to_string(),
            None,
            price,
            now,
        );
        assert_eq!(product.id, id);
        assert_eq!(product.store_id, store_id);
        assert!(product.is_active);
        assert_eq!(product.price, price);
        assert_eq!(product.created_at, now);
    }
}
