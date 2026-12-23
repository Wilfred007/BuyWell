//! [`AddToCart`]: add a product to the buyer's cart.

use std::sync::Arc;

use kudicall_common::{CartId, ProductId, UserId};
use kudicall_domain::commerce::{Cart, CartRepository, ProductRepository};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::commerce::CartVendorUpdates;
use crate::error::UseCaseError;

/// Input for adding an item to a cart.
#[derive(Debug)]
pub struct AddToCartCommand {
    /// The cart's owner.
    pub buyer_user_id: UserId,
    /// The product to add.
    pub product_id: ProductId,
    /// How many.
    pub quantity: u32,
}

/// Adds a product to the buyer's cart, creating the cart if this is its
/// first item. Nothing is charged here — a cart is a wish list.
pub struct AddToCart {
    carts: Arc<dyn CartRepository>,
    products: Arc<dyn ProductRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    vendor_updates: Option<Arc<CartVendorUpdates>>,
}

impl AddToCart {
    /// Build the use case.
    pub fn new(
        carts: Arc<dyn CartRepository>,
        products: Arc<dyn ProductRepository>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            carts,
            products,
            realtime,
            vendor_updates: None,
        }
    }

    /// Enable store-scoped vendor invalidations after durable cart changes.
    pub fn with_vendor_updates(mut self, vendor_updates: Arc<CartVendorUpdates>) -> Self {
        self.vendor_updates = Some(vendor_updates);
        self
    }

    /// Add `cmd`'s product/quantity to the buyer's cart.
    ///
    /// # Errors
    /// [`DomainError::ProductNotFound`] if the product does not exist or is
    /// deactivated — a cart should never hold something that can no longer
    /// be bought. [`DomainError::NonPositiveQuantity`] if `quantity` is zero.
    pub async fn execute(&self, cmd: AddToCartCommand) -> Result<Cart, UseCaseError> {
        let product = self
            .products
            .find_by_id(cmd.product_id)
            .await?
            .ok_or(DomainError::ProductNotFound)?;
        if !product.is_active {
            return Err(DomainError::ProductNotFound.into());
        }

        let mut cart = self
            .carts
            .find_by_buyer(cmd.buyer_user_id)
            .await?
            .unwrap_or_else(|| Cart::new(CartId::generate(), cmd.buyer_user_id));

        cart.add_item(cmd.product_id, cmd.quantity)?;
        self.carts.save(&cart).await?;

        if let Some(vendor_updates) = &self.vendor_updates {
            vendor_updates
                .publish(cmd.buyer_user_id, &[cmd.product_id])
                .await;
        }

        // Best-effort: realtime delivery is not on the cart-mutation critical
        // path. A missed event self-heals the next time the client re-fetches
        // the cart (same reasoning as VerifyOtp's PhoneHashRegistrar call,
        // crates/app/src/identity/verify_otp.rs:164-171).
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
    use crate::commerce::testing::{Db, InMemoryCartRepository, InMemoryProductRepository};
    use chrono::TimeZone;
    use kudicall_common::{Currency, Money, StoreId};
    use kudicall_domain::commerce::{Price, Product};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn uc(db: Arc<Mutex<Db>>) -> AddToCart {
        AddToCart::new(
            Arc::new(InMemoryCartRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db }),
            Arc::new(crate::commerce::testing::FakeRealtimePublisher::default()),
        )
    }

    fn active_product(db: &Arc<Mutex<Db>>) -> ProductId {
        let product = Product::new(
            ProductId::generate(),
            StoreId::generate(),
            "Widget".to_string(),
            None,
            Price::new(Money::new(rust_decimal::Decimal::new(100000, 2), Currency::Ngn).unwrap())
                .unwrap(),
            now(),
        );
        let id = product.id;
        db.lock().unwrap().products.push(product);
        id
    }

    #[tokio::test]
    async fn adds_a_new_item_to_a_fresh_cart() {
        let db = Arc::new(Mutex::new(Db::default()));
        let product_id = active_product(&db);
        let buyer = UserId::generate();
        let cart = uc(db)
            .execute(AddToCartCommand {
                buyer_user_id: buyer,
                product_id,
                quantity: 2,
            })
            .await
            .unwrap();
        assert_eq!(cart.buyer_user_id, buyer);
        assert_eq!(cart.items.len(), 1);
        assert_eq!(cart.items[0].quantity, 2);
    }

    #[tokio::test]
    async fn refuses_an_unknown_product() {
        let db = Arc::new(Mutex::new(Db::default()));
        let err = uc(db)
            .execute(AddToCartCommand {
                buyer_user_id: UserId::generate(),
                product_id: ProductId::generate(),
                quantity: 1,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductNotFound)
        ));
    }

    #[tokio::test]
    async fn refuses_a_deactivated_product() {
        let db = Arc::new(Mutex::new(Db::default()));
        let product_id = active_product(&db);
        db.lock().unwrap().products[0].is_active = false;
        let err = uc(db)
            .execute(AddToCartCommand {
                buyer_user_id: UserId::generate(),
                product_id,
                quantity: 1,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductNotFound)
        ));
    }

    #[tokio::test]
    async fn publishes_cart_updated_on_success() {
        let db = Arc::new(Mutex::new(Db::default()));
        let product_id = active_product(&db);
        let buyer = UserId::generate();
        let realtime = Arc::new(crate::commerce::testing::FakeRealtimePublisher::default());

        let cart = AddToCart::new(
            Arc::new(InMemoryCartRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db }),
            realtime.clone(),
        )
        .execute(AddToCartCommand {
            buyer_user_id: buyer,
            product_id,
            quantity: 1,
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
