//! [`SetCartItemQuantity`]: set an existing cart item's quantity exactly.

use std::sync::Arc;

use kudicall_common::{ProductId, UserId};
use kudicall_domain::commerce::{Cart, CartRepository};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::commerce::CartVendorUpdates;
use crate::error::UseCaseError;

/// Input for setting a cart item's quantity.
#[derive(Debug)]
pub struct SetCartItemQuantityCommand {
    /// The cart's owner.
    pub buyer_user_id: UserId,
    /// The item to update.
    pub product_id: ProductId,
    /// The new quantity. `0` removes the item.
    pub quantity: u32,
}

/// Sets a cart item's quantity, removing it if set to `0`.
pub struct SetCartItemQuantity {
    carts: Arc<dyn CartRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    vendor_updates: Option<Arc<CartVendorUpdates>>,
}

impl SetCartItemQuantity {
    /// Build the use case.
    pub fn new(carts: Arc<dyn CartRepository>, realtime: Arc<dyn RealtimePublisher>) -> Self {
        Self {
            carts,
            realtime,
            vendor_updates: None,
        }
    }

    /// Enable store-scoped vendor invalidations after durable cart changes.
    pub fn with_vendor_updates(mut self, vendor_updates: Arc<CartVendorUpdates>) -> Self {
        self.vendor_updates = Some(vendor_updates);
        self
    }

    /// Apply `cmd` to the buyer's cart.
    ///
    /// # Errors
    /// [`DomainError::CartItemNotFound`] if the buyer has no cart, or the
    /// cart doesn't have this product in it.
    pub async fn execute(&self, cmd: SetCartItemQuantityCommand) -> Result<Cart, UseCaseError> {
        let mut cart = self
            .carts
            .find_by_buyer(cmd.buyer_user_id)
            .await?
            .ok_or(DomainError::CartItemNotFound)?;
        cart.set_quantity(cmd.product_id, cmd.quantity)?;
        self.carts.save(&cart).await?;

        if let Some(vendor_updates) = &self.vendor_updates {
            vendor_updates
                .publish(cmd.buyer_user_id, &[cmd.product_id])
                .await;
        }

        if let Err(e) = self
            .realtime
            .publish(
                cmd.buyer_user_id,
                RealtimeEvent::CartUpdated { cart_id: cart.id },
            )
            .await
        {
            tracing::warn!("failed to publish CartUpdated event: {e}");
        }

        Ok(cart)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryCartRepository};
    use kudicall_common::CartId;
    use std::sync::Mutex;

    fn uc(db: Arc<Mutex<Db>>) -> SetCartItemQuantity {
        SetCartItemQuantity::new(
            Arc::new(InMemoryCartRepository { db }),
            Arc::new(crate::commerce::testing::FakeRealtimePublisher::default()),
        )
    }

    #[tokio::test]
    async fn updates_an_existing_item() {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let product = ProductId::generate();
        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(product, 1).unwrap();
        db.lock().unwrap().carts.push(cart);

        let updated = uc(db)
            .execute(SetCartItemQuantityCommand {
                buyer_user_id: buyer,
                product_id: product,
                quantity: 5,
            })
            .await
            .unwrap();
        assert_eq!(updated.items[0].quantity, 5);
    }

    #[tokio::test]
    async fn zero_removes_the_item() {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let product = ProductId::generate();
        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(product, 1).unwrap();
        db.lock().unwrap().carts.push(cart);

        let updated = uc(db)
            .execute(SetCartItemQuantityCommand {
                buyer_user_id: buyer,
                product_id: product,
                quantity: 0,
            })
            .await
            .unwrap();
        assert!(updated.items.is_empty());
    }

    #[tokio::test]
    async fn refuses_when_the_buyer_has_no_cart_yet() {
        let db = Arc::new(Mutex::new(Db::default()));
        let err = uc(db)
            .execute(SetCartItemQuantityCommand {
                buyer_user_id: UserId::generate(),
                product_id: ProductId::generate(),
                quantity: 1,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::CartItemNotFound)
        ));
    }

    #[tokio::test]
    async fn publishes_cart_updated_on_success() {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let product = ProductId::generate();
        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(product, 1).unwrap();
        db.lock().unwrap().carts.push(cart.clone());
        let realtime = Arc::new(crate::commerce::testing::FakeRealtimePublisher::default());

        SetCartItemQuantity::new(Arc::new(InMemoryCartRepository { db }), realtime.clone())
            .execute(SetCartItemQuantityCommand {
                buyer_user_id: buyer,
                product_id: product,
                quantity: 3,
            })
            .await
            .unwrap();

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].0, buyer);
        assert_eq!(
            published[0].1,
            kudicall_domain::realtime::RealtimeEvent::CartUpdated { cart_id: cart.id }
        );
    }
}
