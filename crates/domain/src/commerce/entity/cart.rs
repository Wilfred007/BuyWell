//! The [`Cart`] entity: a buyer's in-progress selection, across any number of
//! stores, before checkout splits it into per-store [`super::Order`]s.

use std::collections::HashMap;

use kudicall_common::{CartId, ProductId, StoreId, UserId};

use crate::error::DomainError;

/// One product and how many the buyer wants. Carries no price — a cart is a
/// wish list; only a placed [`super::Order`] snapshots a price (spec §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CartItem {
    /// The selected product.
    pub product_id: ProductId,
    /// How many. Always strictly positive — a zero-quantity line is removed,
    /// not stored (see [`Cart::set_quantity`]).
    pub quantity: u32,
}

/// A buyer's cart: one per buyer, items spanning any number of stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cart {
    /// This cart's identifier.
    pub id: CartId,
    /// The buyer this cart belongs to.
    pub buyer_user_id: UserId,
    /// The selected items.
    pub items: Vec<CartItem>,
}

impl Cart {
    /// Build a new, empty cart for `buyer_user_id`.
    pub fn new(id: CartId, buyer_user_id: UserId) -> Self {
        Self {
            id,
            buyer_user_id,
            items: Vec::new(),
        }
    }

    /// Add `quantity` of `product_id`. If the product is already in the cart,
    /// the quantities are summed rather than duplicated.
    ///
    /// # Errors
    /// [`DomainError::NonPositiveQuantity`] if `quantity` is zero.
    pub fn add_item(&mut self, product_id: ProductId, quantity: u32) -> Result<(), DomainError> {
        if quantity == 0 {
            return Err(DomainError::NonPositiveQuantity);
        }
        if let Some(existing) = self.items.iter_mut().find(|i| i.product_id == product_id) {
            existing.quantity = existing.quantity.saturating_add(quantity);
        } else {
            self.items.push(CartItem {
                product_id,
                quantity,
            });
        }
        Ok(())
    }

    /// Set `product_id`'s quantity exactly. A quantity of `0` removes the
    /// line (a `PATCH` to zero reads as "take it out," not an error).
    ///
    /// # Errors
    /// [`DomainError::CartItemNotFound`] if `product_id` is not in the cart.
    pub fn set_quantity(
        &mut self,
        product_id: ProductId,
        quantity: u32,
    ) -> Result<(), DomainError> {
        let position = self
            .items
            .iter()
            .position(|i| i.product_id == product_id)
            .ok_or(DomainError::CartItemNotFound)?;
        if quantity == 0 {
            self.items.remove(position);
        } else {
            self.items[position].quantity = quantity;
        }
        Ok(())
    }

    /// Remove `product_id` from the cart entirely. Removing an item that
    /// isn't present is not an error — the end state either way is "not in
    /// the cart," which mirrors `KeywordFavourite::remove`'s idempotent-by-
    /// design shape.
    pub fn remove_item(&mut self, product_id: ProductId) {
        self.items.retain(|i| i.product_id != product_id);
    }

    /// Empty the cart, e.g. after a successful checkout.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Group this cart's items by the store each product belongs to.
    /// `product_stores` must contain an entry for every item's `product_id` —
    /// items with no entry are silently omitted (the caller is expected to
    /// have already resolved every id, e.g. via a repository lookup, and a
    /// missing entry there is that caller's `ProductNotFound` to raise, not
    /// this grouping's problem to guess at).
    pub fn items_by_store(
        &self,
        product_stores: &HashMap<ProductId, StoreId>,
    ) -> HashMap<StoreId, Vec<CartItem>> {
        let mut grouped: HashMap<StoreId, Vec<CartItem>> = HashMap::new();
        for item in &self.items {
            if let Some(store_id) = product_stores.get(&item.product_id) {
                grouped.entry(*store_id).or_default().push(*item);
            }
        }
        grouped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cart() -> Cart {
        Cart::new(CartId::generate(), UserId::generate())
    }

    #[test]
    fn add_item_rejects_zero_quantity() {
        let mut cart = cart();
        assert_eq!(
            cart.add_item(ProductId::generate(), 0),
            Err(DomainError::NonPositiveQuantity)
        );
    }

    #[test]
    fn add_item_sums_quantities_for_the_same_product() {
        let mut cart = cart();
        let product = ProductId::generate();
        cart.add_item(product, 2).unwrap();
        cart.add_item(product, 3).unwrap();
        assert_eq!(cart.items.len(), 1);
        assert_eq!(cart.items[0].quantity, 5);
    }

    #[test]
    fn set_quantity_updates_an_existing_item() {
        let mut cart = cart();
        let product = ProductId::generate();
        cart.add_item(product, 2).unwrap();
        cart.set_quantity(product, 7).unwrap();
        assert_eq!(cart.items[0].quantity, 7);
    }

    #[test]
    fn set_quantity_to_zero_removes_the_item() {
        let mut cart = cart();
        let product = ProductId::generate();
        cart.add_item(product, 2).unwrap();
        cart.set_quantity(product, 0).unwrap();
        assert!(cart.items.is_empty());
    }

    #[test]
    fn set_quantity_on_a_missing_item_is_refused() {
        let mut cart = cart();
        assert_eq!(
            cart.set_quantity(ProductId::generate(), 1),
            Err(DomainError::CartItemNotFound)
        );
    }

    #[test]
    fn remove_item_on_a_missing_item_is_a_no_op() {
        let mut cart = cart();
        cart.remove_item(ProductId::generate());
        assert!(cart.items.is_empty());
    }

    #[test]
    fn clear_empties_every_item() {
        let mut cart = cart();
        cart.add_item(ProductId::generate(), 1).unwrap();
        cart.add_item(ProductId::generate(), 1).unwrap();
        cart.clear();
        assert!(cart.items.is_empty());
    }

    #[test]
    fn items_by_store_groups_across_stores() {
        let mut cart = cart();
        let (p1, p2, p3) = (
            ProductId::generate(),
            ProductId::generate(),
            ProductId::generate(),
        );
        let (s1, s2) = (StoreId::generate(), StoreId::generate());
        cart.add_item(p1, 1).unwrap();
        cart.add_item(p2, 2).unwrap();
        cart.add_item(p3, 3).unwrap();

        let mut lookup = HashMap::new();
        lookup.insert(p1, s1);
        lookup.insert(p2, s1);
        lookup.insert(p3, s2);

        let grouped = cart.items_by_store(&lookup);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[&s1].len(), 2);
        assert_eq!(grouped[&s2].len(), 1);
    }

    #[test]
    fn items_by_store_omits_unresolved_products() {
        let mut cart = cart();
        cart.add_item(ProductId::generate(), 1).unwrap();
        let grouped = cart.items_by_store(&HashMap::new());
        assert!(grouped.is_empty());
    }
}
