//! [`PlaceOrder`]: check out the buyer's cart.

use std::collections::HashMap;
use std::sync::Arc;

use kudicall_common::{
    Clock, Currency, IdempotencyKey, LedgerTransactionId, Money, OrderId, OrderItemId, ProductId,
    StoreId, UserId,
};
use kudicall_domain::commerce::{
    self, CartRepository, Order, OrderItem, OrderUnitOfWork, StoreRepository,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::port::{IdempotencyOutcome, RequestFingerprint};
use kudicall_domain::wallet::service::escrow;
use kudicall_domain::wallet::value_object::{InitiatedVia, LedgerAccountKind};
use serde::{Deserialize, Serialize};

use crate::commerce::fee_rate::CommerceFeeRate;
use crate::commerce::shared::{apply_to_snapshots, decode_receipt, encode_receipt, snapshot_for};
use crate::error::UseCaseError;

/// The endpoint a checkout key is scoped to.
const ENDPOINT: &str = "POST /v1/orders";

/// A request to check out the buyer's current cart.
///
/// No line items here — like [`PayFromWallet`](crate::wallet::pay_from_wallet::PayFromWallet)
/// takes no "which wallet," this checks out whatever the buyer's cart holds
/// right now.
pub struct PlaceOrderCommand {
    /// The buyer checking out.
    pub buyer: UserId,
    /// The client's key for this attempt.
    pub idempotency_key: IdempotencyKey,
    /// A fingerprint of the request (derived from the cart's content, since
    /// there is no other client-supplied body) so a key reused for a
    /// different cart is refused rather than answered with the first one's
    /// result.
    pub fingerprint: RequestFingerprint,
}

/// One store's order, as placed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedOrder {
    /// The order's identifier.
    pub order_id: OrderId,
    /// The store the order was placed against.
    pub store_id: StoreId,
    /// The ledger transaction that paid for it.
    pub ledger_transaction_id: LedgerTransactionId,
    /// What the buyer was charged for this store's items.
    pub gross: Money,
    /// The platform's cut of `gross`.
    pub fee: Money,
}

/// What checkout produced: one order per store the cart's items span.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceOrderReceipt {
    /// Every order placed, one per store.
    pub orders: Vec<PlacedOrder>,
    /// Sum of every order's `gross` — the total that left the buyer's
    /// wallet.
    pub total_charged: Money,
    /// The buyer's wallet balance after every store's charge posted.
    pub buyer_balance: Money,
}

/// Whether this call placed the orders or replayed an earlier answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceOrderOutcome {
    /// The orders were placed in this call.
    Placed(PlaceOrderReceipt),
    /// This key had already completed; **no** money moved and **no** second
    /// set of orders was created.
    Replayed(PlaceOrderReceipt),
}

/// Checks out a buyer's cart: one `Purchase` ledger transaction and one
/// `Order` per store the cart's items belong to.
pub struct PlaceOrder {
    unit_of_work: Arc<dyn OrderUnitOfWork>,
    carts: Arc<dyn CartRepository>,
    stores: Arc<dyn StoreRepository>,
    fee_rate: CommerceFeeRate,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
    vendor_updates: Option<Arc<crate::commerce::vendor_cart_updates::CartVendorUpdates>>,
}

impl PlaceOrder {
    /// Build the use case.
    pub fn new(
        unit_of_work: Arc<dyn OrderUnitOfWork>,
        carts: Arc<dyn CartRepository>,
        stores: Arc<dyn StoreRepository>,
        fee_rate: CommerceFeeRate,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            unit_of_work,
            carts,
            stores,
            fee_rate,
            clock,
            realtime,
            vendor_updates: None,
        }
    }

    /// Add best-effort store-scoped cart invalidations after successful checkout.
    pub fn with_vendor_updates(
        mut self,
        updates: Arc<crate::commerce::vendor_cart_updates::CartVendorUpdates>,
    ) -> Self {
        self.vendor_updates = Some(updates);
        self
    }

    /// Check out `cmd.buyer`'s cart.
    ///
    /// # Transaction boundary
    ///
    /// One transaction covers: the idempotency claim, every product-price
    /// lookup, the buyer/escrow/revenue account locks, every store's
    /// `Purchase` ledger transaction and `Order` write, and the cart clear.
    /// Nothing external is inside it.
    ///
    /// A buyer whose cart spans three stores either pays for all three or
    /// none — the sufficiency check is against the grand total across every
    /// store before any account is locked or any entry written, so a
    /// shortfall on the third store's slice refuses the whole checkout
    /// rather than leaving two orders placed and a third missing.
    ///
    /// # Errors
    ///
    /// - [`DomainError::EmptyCart`] if the buyer's cart has no items.
    /// - [`DomainError::ProductNotFound`] if a cart item's product no longer
    ///   resolves (deleted, or never existed).
    /// - [`UseCaseError::WalletNotFound`] if the buyer has no wallet in NGN.
    /// - [`DomainError::InsufficientFunds`] if the buyer's available balance
    ///   is short of the grand total.
    pub async fn execute(&self, cmd: PlaceOrderCommand) -> Result<PlaceOrderOutcome, UseCaseError> {
        let now = self.clock.now();
        let currency = Currency::Ngn;

        let cart = self
            .carts
            .find_by_buyer(cmd.buyer)
            .await?
            .ok_or(DomainError::EmptyCart)?;
        if cart.items.is_empty() {
            return Err(DomainError::EmptyCart.into());
        }

        let mut tx = self.unit_of_work.begin().await?;

        match tx
            .claim_idempotency(cmd.buyer, cmd.idempotency_key, ENDPOINT, &cmd.fingerprint)
            .await?
        {
            IdempotencyOutcome::Started => {}
            IdempotencyOutcome::Succeeded(response) => {
                return Ok(PlaceOrderOutcome::Replayed(decode_receipt(&response)?));
            }
            IdempotencyOutcome::InProgress => return Err(UseCaseError::IdempotencyInFlight),
            IdempotencyOutcome::Conflict => return Err(UseCaseError::IdempotencyConflict),
            IdempotencyOutcome::Failed => {
                return Err(DomainError::Storage(
                    "checkout claim is in the failed state on a transactional path".to_string(),
                )
                .into());
            }
        }

        let product_ids: Vec<ProductId> = cart.items.iter().map(|item| item.product_id).collect();
        let prices = tx.find_product_prices(&product_ids).await?;
        for item in &cart.items {
            if !prices.contains_key(&item.product_id) {
                return Err(DomainError::ProductNotFound.into());
            }
        }

        let store_lookup: HashMap<ProductId, StoreId> = prices
            .iter()
            .map(|(product_id, (_, _, store_id))| (*product_id, *store_id))
            .collect();
        let grouped = cart.items_by_store(&store_lookup);

        // Pass 1: resolve gross/fee per store and the grand total, before
        // touching a single account — a shortfall discovered mid-write would
        // leave some stores' orders placed and others not.
        struct PendingStore {
            store_id: StoreId,
            items: Vec<OrderItem>,
            gross: Money,
            fee: Money,
        }
        let mut pending = Vec::with_capacity(grouped.len());
        let mut grand_total = Money::zero(currency);
        for (store_id, items) in &grouped {
            let lines: Vec<(commerce::Price, u32)> = items
                .iter()
                .map(|item| {
                    let (_, price, _) = &prices[&item.product_id];
                    (*price, item.quantity)
                })
                .collect();
            let gross = commerce::compute_total(&lines)?;
            let fee = self.fee_rate.for_purchase(gross)?;

            let order_items = items
                .iter()
                .map(|item| {
                    let (name, price, _) = &prices[&item.product_id];
                    OrderItem {
                        id: OrderItemId::generate(),
                        order_id: OrderId::generate(), // placeholder, overwritten once the Order's real id exists
                        product_id: item.product_id,
                        product_name: name.clone(),
                        unit_price: *price,
                        quantity: item.quantity,
                    }
                })
                .collect();

            grand_total = (grand_total + gross).map_err(DomainError::from)?;
            pending.push(PendingStore {
                store_id: *store_id,
                items: order_items,
                gross,
                fee,
            });
        }

        let buyer_account = tx.find_wallet_account(cmd.buyer, currency).await?.ok_or(
            UseCaseError::WalletNotFound {
                user_id: cmd.buyer,
                currency,
            },
        )?;
        let escrow_account = tx
            .find_platform_account(LedgerAccountKind::Escrow, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;
        let revenue_account = tx
            .find_platform_account(LedgerAccountKind::PlatformRevenue, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;

        let snapshots = tx
            .lock_snapshots(&[
                buyer_account.id(),
                escrow_account.id(),
                revenue_account.id(),
            ])
            .await?;
        let pending_debits = tx.pending_debits(buyer_account.id()).await?;
        let posted = snapshots
            .iter()
            .find(|snapshot| snapshot.account_id() == buyer_account.id())
            .ok_or(DomainError::AccountNotFound)?
            .balance();
        // `available_balance` needs a `Wallet`, which this port does not
        // model separately from its ledger account (unlike `WalletTx`) --
        // the same check, done directly against the posted balance and
        // pending debits.
        let available = (posted - pending_debits).map_err(DomainError::from)?;
        if (available - grand_total)
            .map_err(DomainError::from)?
            .is_negative()
        {
            return Err(DomainError::InsufficientFunds {
                balance: available,
                required: grand_total,
            }
            .into());
        }

        let mut placed = Vec::with_capacity(pending.len());
        let mut buyer_balance = available;
        // Collected while the transaction is open, published only after it
        // commits — publishing is best-effort and must never influence
        // whether the checkout itself succeeds.
        let mut escrow_creations: Vec<(UserId, OrderId, Money)> = Vec::with_capacity(pending.len());
        for store in pending {
            let order_id = OrderId::generate();
            let items: Vec<OrderItem> = store
                .items
                .into_iter()
                .map(|mut item| {
                    item.order_id = order_id;
                    item
                })
                .collect();

            let transaction = escrow::build_purchase(
                &buyer_account,
                &escrow_account,
                &revenue_account,
                store.gross,
                store.fee,
                InitiatedVia::Api,
            )?
            .initiated_by(cmd.buyer)
            .idempotency_key(cmd.idempotency_key)
            .post(LedgerTransactionId::generate(), now)?;

            let sequences = tx.append(&transaction).await?;
            let accounts = [&buyer_account, &escrow_account, &revenue_account];
            let snapshots =
                apply_to_snapshots(&mut tx, &transaction, sequences, &accounts, now).await?;
            buyer_balance = snapshot_for(&snapshots, buyer_account.id())?.balance();

            let order = Order::new(
                order_id,
                cmd.buyer,
                store.store_id,
                items,
                store.fee,
                transaction.id(),
                now,
            );
            tx.create_order(&order).await?;

            let seller = self
                .stores
                .find_by_id(store.store_id)
                .await?
                .ok_or(DomainError::StoreNotFound)?;
            let held = (store.gross - store.fee).map_err(DomainError::from)?;
            escrow_creations.push((seller.owner_user_id, order_id, held));

            placed.push(PlacedOrder {
                order_id,
                store_id: store.store_id,
                ledger_transaction_id: transaction.id(),
                gross: store.gross,
                fee: store.fee,
            });
        }

        tx.clear_cart(cmd.buyer).await?;

        let receipt = PlaceOrderReceipt {
            orders: placed,
            total_charged: grand_total,
            buyer_balance,
        };
        tx.complete_idempotency(cmd.buyer, cmd.idempotency_key, encode_receipt(&receipt)?)
            .await?;
        tx.commit().await?;

        if let Some(updates) = &self.vendor_updates {
            updates.publish(cmd.buyer, &product_ids).await;
        }

        // Best-effort, after commit — a missed event self-heals on the
        // seller's next order-list fetch.
        for (seller_id, order_id, amount) in escrow_creations {
            if let Err(e) = self
                .realtime
                .publish(
                    seller_id,
                    RealtimeEvent::EscrowCreated {
                        order_id,
                        seller_id,
                        amount,
                    },
                )
                .await
            {
                tracing::warn!("failed to publish EscrowCreated event: {e}");
            }
        }

        Ok(PlaceOrderOutcome::Placed(receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, FakeOrderUnitOfWork, FakeRealtimePublisher, InMemoryCartRepository,
        InMemoryStoreRepository,
    };
    use chrono::TimeZone;
    use kudicall_common::{CartId, Currency, LedgerAccountId, TestClock};
    use kudicall_domain::commerce::{Cart, DayHours, Price, Product, Store, StoreHours, StoreType};
    use kudicall_domain::wallet::entity::LedgerAccount;
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    /// A store never open, so no test accidentally depends on hours logic.
    fn closed_week() -> StoreHours {
        StoreHours::new(
            [
                chrono::Weekday::Mon,
                chrono::Weekday::Tue,
                chrono::Weekday::Wed,
                chrono::Weekday::Thu,
                chrono::Weekday::Fri,
                chrono::Weekday::Sat,
                chrono::Weekday::Sun,
            ]
            .into_iter()
            .map(|day_of_week| DayHours {
                day_of_week,
                open_time: None,
                close_time: None,
            })
            .collect(),
        )
        .unwrap()
    }

    /// Register a store `PlaceOrder`'s `StoreRepository` lookup can resolve,
    /// returning its freshly generated owner — the seller `EscrowCreated`
    /// addresses.
    fn add_store(db: &Arc<Mutex<Db>>, store_id: StoreId) -> UserId {
        let owner = UserId::generate();
        let store = Store::new(
            store_id,
            owner,
            "Test Store".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            now(),
        );
        db.lock().unwrap().stores.push(store);
        owner
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(now()))
    }

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within scale")
    }

    fn fingerprint() -> RequestFingerprint {
        RequestFingerprint::new("test-fingerprint")
    }

    struct Fixture {
        db: Arc<Mutex<Db>>,
        buyer: UserId,
        escrow: LedgerAccountId,
        revenue: LedgerAccountId,
        buyer_account: LedgerAccountId,
    }

    fn setup(opening_balance: Money) -> Fixture {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let buyer_ledger_account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), buyer, Currency::Ngn);
        let escrow_account = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::Escrow,
            Currency::Ngn,
        )
        .unwrap();
        let revenue_account = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PlatformRevenue,
            Currency::Ngn,
        )
        .unwrap();

        let (buyer_id, escrow_id, revenue_id) = (
            buyer_ledger_account.id(),
            escrow_account.id(),
            revenue_account.id(),
        );

        {
            let mut db = db.lock().unwrap();
            db.with_account(buyer_ledger_account, opening_balance);
            db.with_account(escrow_account, Money::zero(Currency::Ngn));
            db.with_account(revenue_account, Money::zero(Currency::Ngn));
        }

        Fixture {
            db,
            buyer,
            escrow: escrow_id,
            revenue: revenue_id,
            buyer_account: buyer_id,
        }
    }

    fn add_product(db: &Arc<Mutex<Db>>, store: StoreId, price: rust_decimal::Decimal) -> ProductId {
        let product = Product::new(
            ProductId::generate(),
            store,
            "Widget".to_string(),
            None,
            Price::new(naira(price)).unwrap(),
            now(),
        );
        let id = product.id;
        db.lock().unwrap().products.push(product);
        id
    }

    fn put_in_cart(db: &Arc<Mutex<Db>>, buyer: UserId, product: ProductId, quantity: u32) {
        let mut db = db.lock().unwrap();
        let cart = match db.carts.iter_mut().find(|c| c.buyer_user_id == buyer) {
            Some(cart) => cart,
            None => {
                db.carts.push(Cart::new(CartId::generate(), buyer));
                db.carts.last_mut().unwrap()
            }
        };
        cart.add_item(product, quantity).unwrap();
    }

    fn uc(db: Arc<Mutex<Db>>, rate: rust_decimal::Decimal) -> PlaceOrder {
        PlaceOrder::new(
            Arc::new(FakeOrderUnitOfWork { db: db.clone() }),
            Arc::new(InMemoryCartRepository { db: db.clone() }),
            Arc::new(InMemoryStoreRepository { db }),
            CommerceFeeRate::new(rate).unwrap(),
            clock(),
            Arc::new(FakeRealtimePublisher::default()),
        )
    }

    #[tokio::test]
    async fn a_single_store_checkout_charges_gross_and_splits_escrow_and_fee() {
        let fx = setup(naira(dec!(10_000.00)));
        let store = StoreId::generate();
        add_store(&fx.db, store);
        let product = add_product(&fx.db, store, dec!(1000.00));
        put_in_cart(&fx.db, fx.buyer, product, 2);

        let outcome = uc(fx.db.clone(), dec!(0.05))
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let PlaceOrderOutcome::Placed(receipt) = outcome else {
            panic!("expected Placed");
        };
        assert_eq!(receipt.orders.len(), 1);
        assert_eq!(receipt.total_charged, naira(dec!(2000.00)));
        assert_eq!(receipt.orders[0].gross, naira(dec!(2000.00)));
        assert_eq!(receipt.orders[0].fee, naira(dec!(100.0000)));
        assert_eq!(receipt.buyer_balance, naira(dec!(8000.00)));

        let db = fx.db.lock().unwrap();
        assert_eq!(
            db.snapshots[&fx.buyer_account].balance(),
            naira(dec!(8000.00))
        );
        assert_eq!(db.snapshots[&fx.escrow].balance(), naira(dec!(1900.0000)));
        assert_eq!(db.snapshots[&fx.revenue].balance(), naira(dec!(100.0000)));
        assert_eq!(db.orders.len(), 1);
        assert!(db.carts[0].items.is_empty());
    }

    #[tokio::test]
    async fn a_multi_store_cart_splits_into_one_order_per_store() {
        let fx = setup(naira(dec!(10_000.00)));
        let (store_a, store_b) = (StoreId::generate(), StoreId::generate());
        add_store(&fx.db, store_a);
        add_store(&fx.db, store_b);
        let product_a = add_product(&fx.db, store_a, dec!(500.00));
        let product_b = add_product(&fx.db, store_b, dec!(300.00));
        put_in_cart(&fx.db, fx.buyer, product_a, 1);
        put_in_cart(&fx.db, fx.buyer, product_b, 1);

        let outcome = uc(fx.db.clone(), dec!(0.0))
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let PlaceOrderOutcome::Placed(receipt) = outcome else {
            panic!("expected Placed");
        };
        assert_eq!(receipt.orders.len(), 2);
        assert_eq!(receipt.total_charged, naira(dec!(800.00)));
        assert_eq!(receipt.buyer_balance, naira(dec!(9200.00)));

        let db = fx.db.lock().unwrap();
        assert_eq!(db.orders.len(), 2);
        let store_ids: std::collections::HashSet<_> =
            db.orders.iter().map(|o| o.store_id).collect();
        assert!(store_ids.contains(&store_a));
        assert!(store_ids.contains(&store_b));
    }

    #[tokio::test]
    async fn insufficient_funds_for_the_grand_total_refuses_everything() {
        let fx = setup(naira(dec!(100.00)));
        let (store_a, store_b) = (StoreId::generate(), StoreId::generate());
        add_store(&fx.db, store_a);
        add_store(&fx.db, store_b);
        let product_a = add_product(&fx.db, store_a, dec!(80.00));
        let product_b = add_product(&fx.db, store_b, dec!(80.00));
        put_in_cart(&fx.db, fx.buyer, product_a, 1);
        put_in_cart(&fx.db, fx.buyer, product_b, 1);

        let err = uc(fx.db.clone(), dec!(0.0))
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InsufficientFunds { .. })
        ));

        // Nothing was written -- not even the affordable-looking first store.
        let db = fx.db.lock().unwrap();
        assert!(db.orders.is_empty());
        assert_eq!(
            db.snapshots[&fx.buyer_account].balance(),
            naira(dec!(100.00))
        );
    }

    #[tokio::test]
    async fn an_empty_cart_is_refused() {
        let fx = setup(naira(dec!(1000.00)));
        let err = uc(fx.db.clone(), dec!(0.0))
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::Domain(DomainError::EmptyCart)));
    }

    #[tokio::test]
    async fn a_product_that_no_longer_resolves_is_refused() {
        let fx = setup(naira(dec!(1000.00)));
        put_in_cart(&fx.db, fx.buyer, ProductId::generate(), 1);
        let err = uc(fx.db.clone(), dec!(0.0))
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductNotFound)
        ));
    }

    #[tokio::test]
    async fn replaying_the_same_key_does_not_charge_twice() {
        let fx = setup(naira(dec!(10_000.00)));
        let store = StoreId::generate();
        add_store(&fx.db, store);
        let product = add_product(&fx.db, store, dec!(1000.00));
        put_in_cart(&fx.db, fx.buyer, product, 1);
        let key = IdempotencyKey::generate();

        let uc = uc(fx.db.clone(), dec!(0.05));
        let first = uc
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: key,
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();
        // Re-add to cart so a second (buggy) execution would have something
        // to charge for -- proving the replay short-circuits before any of
        // that matters.
        put_in_cart(&fx.db, fx.buyer, product, 1);
        let second = uc
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: key,
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let (PlaceOrderOutcome::Placed(first_receipt), PlaceOrderOutcome::Replayed(second_receipt)) =
            (first, second)
        else {
            panic!("expected Placed then Replayed");
        };
        assert_eq!(first_receipt, second_receipt);

        let db = fx.db.lock().unwrap();
        assert_eq!(db.orders.len(), 1, "no second order should exist");
        assert_eq!(
            db.snapshots[&fx.buyer_account].balance(),
            naira(dec!(9000.00)),
            "only the first checkout's charge should have moved money"
        );
    }

    #[tokio::test]
    async fn checkout_publishes_escrow_created_to_each_orders_seller() {
        let fx = setup(naira(dec!(10_000.00)));
        let (store_a, store_b) = (StoreId::generate(), StoreId::generate());
        let seller_a = add_store(&fx.db, store_a);
        let seller_b = add_store(&fx.db, store_b);
        let product_a = add_product(&fx.db, store_a, dec!(500.00));
        let product_b = add_product(&fx.db, store_b, dec!(300.00));
        put_in_cart(&fx.db, fx.buyer, product_a, 1);
        put_in_cart(&fx.db, fx.buyer, product_b, 1);

        let realtime = Arc::new(FakeRealtimePublisher::default());
        let outcome = PlaceOrder::new(
            Arc::new(FakeOrderUnitOfWork { db: fx.db.clone() }),
            Arc::new(InMemoryCartRepository { db: fx.db.clone() }),
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() }),
            CommerceFeeRate::new(dec!(0.05)).unwrap(),
            clock(),
            realtime.clone(),
        )
        .execute(PlaceOrderCommand {
            buyer: fx.buyer,
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: fingerprint(),
        })
        .await
        .unwrap();

        let PlaceOrderOutcome::Placed(receipt) = outcome else {
            panic!("expected Placed");
        };
        assert_eq!(receipt.buyer_balance, naira(dec!(9200.00)));

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 2, "one EscrowCreated per store");
        for order in &receipt.orders {
            let expected_seller = if order.store_id == store_a {
                seller_a
            } else {
                seller_b
            };
            let expected_held = (order.gross - order.fee).unwrap();
            assert!(published.iter().any(|(user_id, event)| {
                *user_id == expected_seller
                    && *event
                        == RealtimeEvent::EscrowCreated {
                            order_id: order.order_id,
                            seller_id: expected_seller,
                            amount: expected_held,
                        }
            }));
        }
    }

    #[tokio::test]
    async fn a_replayed_checkout_publishes_nothing() {
        let fx = setup(naira(dec!(10_000.00)));
        let store = StoreId::generate();
        add_store(&fx.db, store);
        let product = add_product(&fx.db, store, dec!(1000.00));
        put_in_cart(&fx.db, fx.buyer, product, 1);
        let key = IdempotencyKey::generate();

        let realtime = Arc::new(FakeRealtimePublisher::default());
        let use_case = PlaceOrder::new(
            Arc::new(FakeOrderUnitOfWork { db: fx.db.clone() }),
            Arc::new(InMemoryCartRepository { db: fx.db.clone() }),
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() }),
            CommerceFeeRate::new(dec!(0.05)).unwrap(),
            clock(),
            realtime.clone(),
        );

        use_case
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: key,
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();
        realtime.published.lock().unwrap().clear();

        // Re-add to cart so a second (buggy) execution would have something
        // to charge for -- proving the replay short-circuits before any of
        // that matters.
        put_in_cart(&fx.db, fx.buyer, product, 1);
        use_case
            .execute(PlaceOrderCommand {
                buyer: fx.buyer,
                idempotency_key: key,
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        assert!(
            realtime.published.lock().unwrap().is_empty(),
            "a replay must not publish a second time"
        );
    }
    struct CheckoutVendorAudience {
        db: Arc<Mutex<Db>>,
        calls: Mutex<Vec<(StoreId, UserId)>>,
    }

    #[async_trait::async_trait]
    impl kudicall_domain::commerce::VendorCartRepository for CheckoutVendorAudience {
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
            let db = self.db.lock().unwrap();
            // FakeOrderUnitOfWork publishes its snapshot only at commit.
            // Reading the shared Db here proves invalidation follows commit.
            assert!(!db.orders.is_empty());
            assert!(db
                .carts
                .iter()
                .find(|cart| cart.buyer_user_id == customer)
                .unwrap()
                .items
                .is_empty());
            let owner = db
                .stores
                .iter()
                .find(|entry| entry.id == store)
                .unwrap()
                .owner_user_id;
            self.calls.lock().unwrap().push((store, customer));
            Ok(vec![owner])
        }
    }

    #[tokio::test]
    async fn vendor_cart_invalidation_follows_checkout_commit_and_skips_replay_or_failure() {
        for succeeds in [false, true] {
            let fx = setup(naira(if succeeds {
                dec!(10_000.00)
            } else {
                dec!(100.00)
            }));
            let store = StoreId::generate();
            let owner = add_store(&fx.db, store);
            let product = add_product(&fx.db, store, dec!(1000.00));
            put_in_cart(&fx.db, fx.buyer, product, 1);
            let key = IdempotencyKey::generate();
            let realtime = Arc::new(FakeRealtimePublisher::default());
            let audience = Arc::new(CheckoutVendorAudience {
                db: fx.db.clone(),
                calls: Mutex::new(Vec::new()),
            });
            let updates = Arc::new(crate::commerce::CartVendorUpdates::new(
                Arc::new(crate::commerce::testing::InMemoryProductRepository { db: fx.db.clone() }),
                audience.clone(),
                realtime.clone(),
            ));
            let use_case = PlaceOrder::new(
                Arc::new(FakeOrderUnitOfWork { db: fx.db.clone() }),
                Arc::new(InMemoryCartRepository { db: fx.db.clone() }),
                Arc::new(InMemoryStoreRepository { db: fx.db.clone() }),
                CommerceFeeRate::new(dec!(0.05)).unwrap(),
                clock(),
                realtime.clone(),
            )
            .with_vendor_updates(updates);
            let outcome = use_case
                .execute(PlaceOrderCommand {
                    buyer: fx.buyer,
                    idempotency_key: key,
                    fingerprint: fingerprint(),
                })
                .await;
            if !succeeds {
                assert!(matches!(
                    outcome,
                    Err(UseCaseError::Domain(DomainError::InsufficientFunds { .. }))
                ));
                assert!(realtime.published.lock().unwrap().is_empty());
                assert!(audience.calls.lock().unwrap().is_empty());
                continue;
            }
            assert!(matches!(outcome.unwrap(), PlaceOrderOutcome::Placed(_)));
            let vendor_events: Vec<_> = realtime
                .published
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, event)| matches!(event, RealtimeEvent::VendorCartUpdated { .. }))
                .cloned()
                .collect();
            assert_eq!(
                vendor_events,
                vec![(
                    owner,
                    RealtimeEvent::VendorCartUpdated {
                        store_id: store,
                        customer_user_id: fx.buyer
                    }
                )]
            );
            assert_eq!(*audience.calls.lock().unwrap(), vec![(store, fx.buyer)]);
            realtime.published.lock().unwrap().clear();
            put_in_cart(&fx.db, fx.buyer, product, 1);
            let replay = use_case
                .execute(PlaceOrderCommand {
                    buyer: fx.buyer,
                    idempotency_key: key,
                    fingerprint: fingerprint(),
                })
                .await
                .unwrap();
            assert!(matches!(replay, PlaceOrderOutcome::Replayed(_)));
            assert!(realtime.published.lock().unwrap().is_empty());
            assert_eq!(audience.calls.lock().unwrap().len(), 1);
        }
    }
}
