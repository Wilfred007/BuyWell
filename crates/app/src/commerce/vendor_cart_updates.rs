//! Best-effort store-scoped cart invalidations after successful persistence.

use std::collections::BTreeSet;
use std::sync::Arc;

use kudicall_common::{ProductId, StoreId, UserId};
use kudicall_domain::commerce::{ProductRepository, VendorCartRepository};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

/// Resolves affected stores and their authorized vendor recipients without
/// disclosing the buyer's global cart or its line items.
pub struct CartVendorUpdates {
    products: Arc<dyn ProductRepository>,
    vendors: Arc<dyn VendorCartRepository>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl CartVendorUpdates {
    /// Build the notifier using the same authorization port as vendor reads.
    pub fn new(
        products: Arc<dyn ProductRepository>,
        vendors: Arc<dyn VendorCartRepository>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            products,
            vendors,
            realtime,
        }
    }

    /// Publish one invalidation per affected store and authorized recipient.
    /// Call only after persistence commits. Failures are logged because clients
    /// recover by refetching and realtime must not undo a durable cart mutation.
    pub async fn publish(&self, customer: UserId, product_ids: &[ProductId]) {
        let mut stores = BTreeSet::new();
        for product_id in product_ids.iter().copied().collect::<BTreeSet<_>>() {
            match self.products.find_by_id(product_id).await {
                Ok(Some(product)) => {
                    stores.insert(product.store_id);
                }
                Ok(None) => {
                    tracing::warn!(%product_id, "cart invalidation product no longer exists")
                }
                Err(error) => {
                    tracing::warn!(%product_id, %error, "failed to resolve cart invalidation store")
                }
            }
        }
        for store_id in stores {
            self.publish_store(customer, store_id).await;
        }
    }

    /// Invalidate an already known store after a durable selection or quote
    /// change. Audience and delivery failures cannot undo the persisted change.
    pub async fn publish_store(&self, customer: UserId, store: StoreId) {
        let recipients = match self.vendors.audience(store, customer).await {
            Ok(recipients) => recipients,
            Err(error) => {
                tracing::warn!(store_id = %store, %error, "failed to resolve vendor cart audience");
                return;
            }
        };
        for recipient in recipients.into_iter().collect::<BTreeSet<_>>() {
            // Keep vendor metadata separate from buyer events even if a port
            // implementation accidentally includes the customer in its audience.
            if recipient == customer {
                continue;
            }
            if let Err(error) = self
                .realtime
                .publish(
                    recipient,
                    RealtimeEvent::VendorCartUpdated {
                        store_id: store,
                        customer_user_id: customer,
                    },
                )
                .await
            {
                tracing::warn!(store_id = %store, %recipient, %error, "failed to publish vendor cart invalidation");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, FakeRealtimePublisher, InMemoryCartRepository, InMemoryProductRepository,
    };
    use crate::commerce::{
        AddToCart, AddToCartCommand, ClearCart, RemoveFromCart, RemoveFromCartCommand,
        SetCartItemQuantity, SetCartItemQuantityCommand,
    };
    use kudicall_common::{CartId, Currency, Money, StoreId};
    use kudicall_domain::commerce::{Cart, CartRepository, Price, Product};
    use kudicall_domain::error::DomainError;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    struct Vendors {
        audience: BTreeMap<StoreId, Vec<UserId>>,
        calls: Mutex<Vec<(StoreId, UserId)>>,
    }

    #[async_trait::async_trait]
    impl VendorCartRepository for Vendors {
        async fn read(
            &self,
            _: UserId,
            _: StoreId,
            _: UserId,
            _: chrono::DateTime<chrono::Utc>,
        ) -> Result<kudicall_domain::commerce::VendorCartView, DomainError> {
            Err(DomainError::NotAuthorizedForStore)
        }
        async fn audience(
            &self,
            store: StoreId,
            customer: UserId,
        ) -> Result<Vec<UserId>, DomainError> {
            self.calls.lock().unwrap().push((store, customer));
            Ok(self.audience.get(&store).cloned().unwrap_or_default())
        }
    }

    struct FailingCart {
        cart: Cart,
    }

    #[async_trait::async_trait]
    impl CartRepository for FailingCart {
        async fn find_by_buyer(&self, _: UserId) -> Result<Option<Cart>, DomainError> {
            Ok(Some(self.cart.clone()))
        }
        async fn save(&self, _: &Cart) -> Result<(), DomainError> {
            Err(DomainError::Storage("save failed".to_owned()))
        }
    }

    fn product(store_id: StoreId) -> Product {
        Product::new(
            ProductId::generate(),
            store_id,
            "Widget".to_owned(),
            None,
            Price::new(Money::new(rust_decimal::Decimal::new(100, 0), Currency::Ngn).unwrap())
                .unwrap(),
            chrono::DateTime::UNIX_EPOCH,
        )
    }

    struct Fixture {
        db: Arc<Mutex<Db>>,
        customer: UserId,
        vendor: UserId,
        products: Arc<InMemoryProductRepository>,
        vendors: Arc<Vendors>,
        realtime: Arc<FakeRealtimePublisher>,
        notifier: Arc<CartVendorUpdates>,
    }

    fn fixture() -> Fixture {
        let customer = UserId::generate();
        let vendor = UserId::generate();
        let store = StoreId::generate();
        let products_data = vec![product(store), product(store), product(StoreId::generate())];
        let mut cart = Cart::new(CartId::generate(), customer);
        for product in &products_data {
            cart.add_item(product.id, 1).unwrap();
        }
        let db = Arc::new(Mutex::new(Db {
            products: products_data,
            carts: vec![cart],
            ..Db::default()
        }));
        let products = Arc::new(InMemoryProductRepository { db: db.clone() });
        let vendors = Arc::new(Vendors {
            audience: BTreeMap::from([
                (store, vec![vendor, vendor, customer]),
                (StoreId::generate(), vec![UserId::generate()]),
            ]),
            calls: Mutex::new(Vec::new()),
        });
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let notifier = Arc::new(CartVendorUpdates::new(
            products.clone(),
            vendors.clone(),
            realtime.clone(),
        ));
        Fixture {
            db,
            customer,
            vendor,
            products,
            vendors,
            realtime,
            notifier,
        }
    }

    #[tokio::test]
    async fn deduplicates_stores_and_recipients_and_excludes_unrelated_audiences() {
        let f = fixture();
        let ids: Vec<_> = f.db.lock().unwrap().products.iter().map(|p| p.id).collect();
        f.notifier
            .publish(f.customer, &[ids[0], ids[1], ids[0], ids[2]])
            .await;
        let events = f.realtime.published.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, f.vendor);
        let store = f.db.lock().unwrap().products[0].store_id;
        assert_eq!(
            events[0].1,
            RealtimeEvent::VendorCartUpdated {
                store_id: store,
                customer_user_id: f.customer
            }
        );
        assert_eq!(f.vendors.calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn remove_last_item_and_clear_notify_using_pre_mutation_products() {
        for clear in [false, true] {
            let f = fixture();
            let id = f.db.lock().unwrap().products[0].id;
            f.db.lock().unwrap().carts[0]
                .items
                .retain(|item| item.product_id == id);
            let carts = Arc::new(InMemoryCartRepository { db: f.db.clone() });
            if clear {
                ClearCart::new(carts, f.realtime.clone())
                    .with_vendor_updates(f.notifier.clone())
                    .execute(f.customer)
                    .await
                    .unwrap();
            } else {
                RemoveFromCart::new(carts, f.realtime.clone())
                    .with_vendor_updates(f.notifier.clone())
                    .execute(RemoveFromCartCommand {
                        buyer_user_id: f.customer,
                        product_id: id,
                    })
                    .await
                    .unwrap();
            }
            assert!(f.db.lock().unwrap().carts[0].items.is_empty());
            assert_eq!(
                f.realtime
                    .published
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(_, event)| matches!(event, RealtimeEvent::VendorCartUpdated { .. }))
                    .count(),
                1
            );
        }
    }

    #[tokio::test]
    async fn all_mutations_leave_notifications_silent_when_save_fails() {
        let f = fixture();
        let cart = f.db.lock().unwrap().carts[0].clone();
        let id = cart.items[0].product_id;
        let carts = Arc::new(FailingCart { cart });
        assert!(
            AddToCart::new(carts.clone(), f.products.clone(), f.realtime.clone())
                .with_vendor_updates(f.notifier.clone())
                .execute(AddToCartCommand {
                    buyer_user_id: f.customer,
                    product_id: id,
                    quantity: 1
                })
                .await
                .is_err()
        );
        assert!(SetCartItemQuantity::new(carts.clone(), f.realtime.clone())
            .with_vendor_updates(f.notifier.clone())
            .execute(SetCartItemQuantityCommand {
                buyer_user_id: f.customer,
                product_id: id,
                quantity: 0
            })
            .await
            .is_err());
        assert!(RemoveFromCart::new(carts.clone(), f.realtime.clone())
            .with_vendor_updates(f.notifier.clone())
            .execute(RemoveFromCartCommand {
                buyer_user_id: f.customer,
                product_id: id
            })
            .await
            .is_err());
        assert!(ClearCart::new(carts, f.realtime.clone())
            .with_vendor_updates(f.notifier.clone())
            .execute(f.customer)
            .await
            .is_err());
        assert!(f.realtime.published.lock().unwrap().is_empty());
        assert!(f.vendors.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn add_and_set_zero_invalidate_only_affected_store() {
        for add in [false, true] {
            let f = fixture();
            let id = f.db.lock().unwrap().products[0].id;
            let carts = Arc::new(InMemoryCartRepository { db: f.db.clone() });
            if add {
                AddToCart::new(carts, f.products.clone(), f.realtime.clone())
                    .with_vendor_updates(f.notifier.clone())
                    .execute(AddToCartCommand {
                        buyer_user_id: f.customer,
                        product_id: id,
                        quantity: 1,
                    })
                    .await
                    .unwrap();
            } else {
                SetCartItemQuantity::new(carts, f.realtime.clone())
                    .with_vendor_updates(f.notifier.clone())
                    .execute(SetCartItemQuantityCommand {
                        buyer_user_id: f.customer,
                        product_id: id,
                        quantity: 0,
                    })
                    .await
                    .unwrap();
            }
            assert_eq!(f.vendors.calls.lock().unwrap().len(), 1);
            assert_eq!(f.realtime.published.lock().unwrap().len(), 2);
        }
    }
    struct FailingRealtime;

    #[async_trait::async_trait]
    impl RealtimePublisher for FailingRealtime {
        async fn publish(&self, _: UserId, _: RealtimeEvent) -> Result<(), DomainError> {
            Err(DomainError::Storage("publisher unavailable".to_owned()))
        }
    }

    #[tokio::test]
    async fn delivery_failure_does_not_undo_successful_persistence() {
        let f = fixture();
        let id = f.db.lock().unwrap().products[0].id;
        let failing = Arc::new(FailingRealtime);
        let notifier = Arc::new(CartVendorUpdates::new(
            f.products.clone(),
            f.vendors.clone(),
            failing.clone(),
        ));
        let updated = SetCartItemQuantity::new(
            Arc::new(InMemoryCartRepository { db: f.db.clone() }),
            failing,
        )
        .with_vendor_updates(notifier)
        .execute(SetCartItemQuantityCommand {
            buyer_user_id: f.customer,
            product_id: id,
            quantity: 3,
        })
        .await
        .unwrap();
        assert_eq!(updated.items[0].quantity, 3);
        assert_eq!(f.db.lock().unwrap().carts[0].items[0].quantity, 3);
        assert_eq!(f.vendors.calls.lock().unwrap().len(), 1);
    }
    #[tokio::test]
    async fn clear_deduplicates_all_pre_clear_stores() {
        let f = fixture();
        let unrelated_store = f.db.lock().unwrap().products[2].store_id;
        ClearCart::new(
            Arc::new(InMemoryCartRepository { db: f.db.clone() }),
            f.realtime.clone(),
        )
        .with_vendor_updates(f.notifier.clone())
        .execute(f.customer)
        .await
        .unwrap();
        assert!(f.db.lock().unwrap().carts[0].items.is_empty());
        let calls = f.vendors.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls.contains(&(unrelated_store, f.customer)));
        assert_eq!(f.realtime.published.lock().unwrap().len(), 2);
    }
}
