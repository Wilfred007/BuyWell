//! [`ClearCart`]: empty the buyer's cart, without checking out.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::commerce::CartRepository;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::commerce::CartVendorUpdates;
use crate::error::UseCaseError;

/// Empties the buyer's cart. A no-op if they have none yet — same reasoning
/// as `RemoveFromCart`'s idempotent-by-design shape, but for the whole cart:
/// "no items" is the end state either way.
pub struct ClearCart {
    carts: Arc<dyn CartRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    vendor_updates: Option<Arc<CartVendorUpdates>>,
}

impl ClearCart {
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

    /// Clear `buyer_user_id`'s cart.
    pub async fn execute(&self, buyer_user_id: UserId) -> Result<(), UseCaseError> {
        let Some(mut cart) = self.carts.find_by_buyer(buyer_user_id).await? else {
            return Ok(());
        };
        let affected_products: Vec<_> = cart.items.iter().map(|item| item.product_id).collect();
        cart.clear();
        self.carts.save(&cart).await?;

        if let Some(vendor_updates) = &self.vendor_updates {
            vendor_updates
                .publish(buyer_user_id, &affected_products)
                .await;
        }

        if let Err(e) = self
            .realtime
            .publish(
                buyer_user_id,
                RealtimeEvent::CartUpdated { cart_id: cart.id },
            )
            .await
        {
            tracing::warn!("failed to publish CartUpdated event: {e}");
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryCartRepository};
    use kudicall_common::{CartId, ProductId};
    use kudicall_domain::commerce::Cart;
    use std::sync::Mutex;

    fn uc(db: Arc<Mutex<Db>>) -> ClearCart {
        ClearCart::new(
            Arc::new(InMemoryCartRepository { db }),
            Arc::new(crate::commerce::testing::FakeRealtimePublisher::default()),
        )
    }

    #[tokio::test]
    async fn empties_an_existing_cart() {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(ProductId::generate(), 1).unwrap();
        db.lock().unwrap().carts.push(cart);

        uc(db.clone()).execute(buyer).await.unwrap();
        let stored = db.lock().unwrap().carts.clone();
        assert!(stored[0].items.is_empty());
    }

    #[tokio::test]
    async fn a_buyer_with_no_cart_is_not_an_error() {
        let db = Arc::new(Mutex::new(Db::default()));
        uc(db).execute(UserId::generate()).await.unwrap();
    }

    #[tokio::test]
    async fn publishes_cart_updated_on_success() {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let cart_id = CartId::generate();
        let mut cart = Cart::new(cart_id, buyer);
        cart.add_item(ProductId::generate(), 1).unwrap();
        db.lock().unwrap().carts.push(cart);
        let realtime = Arc::new(crate::commerce::testing::FakeRealtimePublisher::default());

        ClearCart::new(Arc::new(InMemoryCartRepository { db }), realtime.clone())
            .execute(buyer)
            .await
            .unwrap();

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].0, buyer);
        assert_eq!(
            published[0].1,
            kudicall_domain::realtime::RealtimeEvent::CartUpdated { cart_id }
        );
    }
}
