//! [`ConfirmDelivery`]: the buyer confirms delivery, releasing escrow to the
//! seller.

use std::sync::Arc;

use kudicall_common::{Clock, IdempotencyKey, LedgerTransactionId, Money, OrderId, UserId};
use kudicall_domain::commerce::{OrderStatus, OrderUnitOfWork, StoreRepository};
use kudicall_domain::error::DomainError;
use kudicall_domain::promotion::ActivityActionType;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::port::{IdempotencyOutcome, RequestFingerprint};
use kudicall_domain::wallet::service::escrow;
use kudicall_domain::wallet::value_object::{InitiatedVia, LedgerAccountKind};
use serde::{Deserialize, Serialize};

use crate::commerce::shared::{apply_to_snapshots, decode_receipt, encode_receipt, snapshot_for};
use crate::error::UseCaseError;
use crate::promotion::RecordActivityEvent;

/// The endpoint a confirm-delivery key is scoped to.
const ENDPOINT: &str = "POST /v1/orders/{id}/confirm-delivery";

/// A request to confirm an order's delivery.
pub struct ConfirmDeliveryCommand {
    /// The buyer confirming — must be the order's own buyer.
    pub actor: UserId,
    /// The order being confirmed.
    pub order_id: OrderId,
    /// The client's key for this attempt.
    pub idempotency_key: IdempotencyKey,
    /// A fingerprint of the request.
    pub fingerprint: RequestFingerprint,
}

/// What confirming delivery produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmDeliveryReceipt {
    /// The order that was completed.
    pub order_id: OrderId,
    /// The `EscrowRelease` ledger transaction that paid the seller.
    pub ledger_transaction_id: LedgerTransactionId,
    /// What the seller received.
    pub released: Money,
}

/// Whether this call released the escrow or replayed an earlier answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmDeliveryOutcome {
    /// Escrow was released in this call.
    Confirmed(ConfirmDeliveryReceipt),
    /// This key had already completed; no second release happened.
    Replayed(ConfirmDeliveryReceipt),
}

/// The buyer confirms delivery: `Placed -> Completed`, escrow releases to the
/// seller.
pub struct ConfirmDelivery {
    unit_of_work: Arc<dyn OrderUnitOfWork>,
    stores: Arc<dyn StoreRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
    activity: Option<Arc<RecordActivityEvent>>,
}

impl ConfirmDelivery {
    /// Build the use case.
    pub fn new(
        unit_of_work: Arc<dyn OrderUnitOfWork>,
        stores: Arc<dyn StoreRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            unit_of_work,
            stores,
            clock,
            realtime,
            activity: None,
        }
    }

    /// Also record `OrderCompletedAsBuyer`/`OrderFulfilledAsVendor`
    /// activity events on every fresh completion (never on an idempotent
    /// replay). Additive and optional so existing callers/tests are
    /// unaffected until a composition root opts in.
    pub fn with_activity_tracking(mut self, activity: Arc<RecordActivityEvent>) -> Self {
        self.activity = Some(activity);
        self
    }

    /// Confirm `cmd.order_id`'s delivery.
    ///
    /// # Transaction boundary
    ///
    /// One transaction: the idempotency claim, the row-locked order read,
    /// the escrow/seller account locks, the `EscrowRelease` ledger write,
    /// and the order's `Completed` transition.
    ///
    /// # Errors
    ///
    /// - [`DomainError::OrderNotFound`] if the order does not exist.
    /// - [`DomainError::OrderNotAuthorized`] if `cmd.actor` is not the
    ///   order's buyer.
    /// - [`DomainError::InvalidOrderTransition`] if the order is not
    ///   `Placed`.
    pub async fn execute(
        &self,
        cmd: ConfirmDeliveryCommand,
    ) -> Result<ConfirmDeliveryOutcome, UseCaseError> {
        let now = self.clock.now();
        let mut tx = self.unit_of_work.begin().await?;

        match tx
            .claim_idempotency(cmd.actor, cmd.idempotency_key, ENDPOINT, &cmd.fingerprint)
            .await?
        {
            IdempotencyOutcome::Started => {}
            IdempotencyOutcome::Succeeded(response) => {
                return Ok(ConfirmDeliveryOutcome::Replayed(decode_receipt(&response)?));
            }
            IdempotencyOutcome::InProgress => return Err(UseCaseError::IdempotencyInFlight),
            IdempotencyOutcome::Conflict => return Err(UseCaseError::IdempotencyConflict),
            IdempotencyOutcome::Failed => {
                return Err(DomainError::Storage(
                    "confirm-delivery claim is in the failed state on a transactional path"
                        .to_string(),
                )
                .into());
            }
        }

        let mut order = tx
            .find_order_for_update(cmd.order_id)
            .await?
            .ok_or(DomainError::OrderNotFound)?;
        if order.buyer_user_id != cmd.actor {
            return Err(DomainError::OrderNotAuthorized.into());
        }
        order.transition_to(OrderStatus::Completed, now)?;

        let currency = order.fee.currency();
        let store = self
            .stores
            .find_by_id(order.store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;

        let escrow_account = tx
            .find_platform_account(LedgerAccountKind::Escrow, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;
        let seller_account = tx
            .find_wallet_account(store.owner_user_id, currency)
            .await?
            .ok_or(UseCaseError::WalletNotFound {
                user_id: store.owner_user_id,
                currency,
            })?;

        let held = order.escrow_held()?;
        let transaction =
            escrow::build_release(&escrow_account, &seller_account, held, InitiatedVia::Api)?
                .initiated_by(cmd.actor)
                .idempotency_key(cmd.idempotency_key)
                .post(LedgerTransactionId::generate(), now)?;

        let sequences = tx.append(&transaction).await?;
        let accounts = [&escrow_account, &seller_account];
        let snapshots =
            apply_to_snapshots(&mut tx, &transaction, sequences, &accounts, now).await?;
        let seller_balance = snapshot_for(&snapshots, seller_account.id())?.balance();

        tx.update_order_status(order.id, order.status).await?;

        let receipt = ConfirmDeliveryReceipt {
            order_id: order.id,
            ledger_transaction_id: transaction.id(),
            released: held,
        };
        tx.complete_idempotency(cmd.actor, cmd.idempotency_key, encode_receipt(&receipt)?)
            .await?;
        tx.commit().await?;

        if let Some(activity) = &self.activity {
            activity
                .record(
                    order.buyer_user_id,
                    ActivityActionType::OrderCompletedAsBuyer,
                )
                .await;
            activity
                .record(
                    store.owner_user_id,
                    ActivityActionType::OrderFulfilledAsVendor,
                )
                .await;
        }

        // Best-effort, after commit — a missed event self-heals on the
        // next order/balance fetch.
        if let Err(e) = self
            .realtime
            .publish(
                store.owner_user_id,
                RealtimeEvent::EscrowReleased {
                    order_id: order.id,
                    new_balance: seller_balance,
                    amount: held,
                },
            )
            .await
        {
            tracing::warn!("failed to publish EscrowReleased event: {e}");
        }
        for recipient in [order.buyer_user_id, store.owner_user_id] {
            if let Err(e) = self
                .realtime
                .publish(
                    recipient,
                    RealtimeEvent::OrderStatusUpdated {
                        order_id: order.id,
                        new_status: order.status,
                    },
                )
                .await
            {
                tracing::warn!("failed to publish OrderStatusUpdated event: {e}");
            }
        }

        Ok(ConfirmDeliveryOutcome::Confirmed(receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, FakeOrderUnitOfWork, FakeRealtimePublisher, InMemoryStoreRepository,
    };
    use chrono::TimeZone;
    use kudicall_common::{Currency, LedgerAccountId, OrderItemId, ProductId, StoreId, TestClock};
    use kudicall_domain::commerce::{
        DayHours, Order, OrderItem, Price, Store, StoreHours, StoreType,
    };
    use kudicall_domain::wallet::entity::LedgerAccount;
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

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

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(now()))
    }

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within scale")
    }

    fn fingerprint() -> RequestFingerprint {
        RequestFingerprint::new("test-fingerprint")
    }

    fn price(amount: rust_decimal::Decimal) -> Price {
        Price::new(naira(amount)).unwrap()
    }

    struct Fixture {
        db: Arc<Mutex<Db>>,
        buyer: UserId,
        seller: UserId,
        order: Order,
        escrow: LedgerAccountId,
        seller_account: LedgerAccountId,
    }

    /// `gross`/`fee` produce an order whose `escrow_held() == gross - fee`,
    /// already seeded into escrow so a release has something to move.
    fn setup(gross: rust_decimal::Decimal, fee: rust_decimal::Decimal) -> Fixture {
        let db = Arc::new(Mutex::new(Db::default()));
        let (buyer, seller, store_id) =
            (UserId::generate(), UserId::generate(), StoreId::generate());

        let escrow_account = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::Escrow,
            Currency::Ngn,
        )
        .unwrap();
        let seller_ledger_account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), seller, Currency::Ngn);
        let (escrow_id, seller_id) = (escrow_account.id(), seller_ledger_account.id());
        let held = naira(gross) - naira(fee);
        let held = held.expect("gross >= fee in test fixtures");

        let order = Order::new(
            OrderId::generate(),
            buyer,
            store_id,
            vec![OrderItem {
                id: OrderItemId::generate(),
                order_id: OrderId::generate(),
                product_id: ProductId::generate(),
                product_name: "Widget".to_string(),
                unit_price: price(gross),
                quantity: 1,
            }],
            naira(fee),
            LedgerTransactionId::generate(),
            now(),
        );

        {
            let mut db = db.lock().unwrap();
            db.with_account(escrow_account, held);
            db.with_account(seller_ledger_account, Money::zero(Currency::Ngn));
            db.stores.push(Store::new(
                store_id,
                seller,
                "Ada's Fabrics".to_string(),
                None,
                StoreType::Product,
                closed_week(),
                now(),
            ));
            db.orders.push(order.clone());
        }

        Fixture {
            db,
            buyer,
            seller,
            order,
            escrow: escrow_id,
            seller_account: seller_id,
        }
    }

    fn uc(db: Arc<Mutex<Db>>, stores: Arc<dyn StoreRepository>) -> ConfirmDelivery {
        ConfirmDelivery::new(
            Arc::new(FakeOrderUnitOfWork { db }),
            stores,
            clock(),
            Arc::new(FakeRealtimePublisher::default()),
        )
    }

    #[tokio::test]
    async fn the_buyer_confirming_releases_escrow_to_the_seller() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let stores: Arc<dyn StoreRepository> =
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() });
        let outcome = uc(fx.db.clone(), stores)
            .execute(ConfirmDeliveryCommand {
                actor: fx.buyer,
                order_id: fx.order.id,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let ConfirmDeliveryOutcome::Confirmed(receipt) = outcome else {
            panic!("expected Confirmed");
        };
        assert_eq!(receipt.released, naira(dec!(950.0000)));

        let db = fx.db.lock().unwrap();
        assert_eq!(
            db.snapshots[&fx.escrow].balance(),
            Money::zero(Currency::Ngn)
        );
        assert_eq!(
            db.snapshots[&fx.seller_account].balance(),
            naira(dec!(950.0000))
        );
        assert_eq!(
            db.orders
                .iter()
                .find(|o| o.id == fx.order.id)
                .unwrap()
                .status,
            OrderStatus::Completed
        );
    }

    #[tokio::test]
    async fn a_non_buyer_cannot_confirm() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let stores: Arc<dyn StoreRepository> =
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() });
        let err = uc(fx.db.clone(), stores)
            .execute(ConfirmDeliveryCommand {
                actor: fx.seller, // not the buyer
                order_id: fx.order.id,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::OrderNotAuthorized)
        ));
    }

    #[tokio::test]
    async fn a_completed_order_cannot_be_confirmed_again() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let stores: Arc<dyn StoreRepository> =
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() });
        let use_case = uc(fx.db.clone(), stores);
        use_case
            .execute(ConfirmDeliveryCommand {
                actor: fx.buyer,
                order_id: fx.order.id,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let err = use_case
            .execute(ConfirmDeliveryCommand {
                actor: fx.buyer,
                order_id: fx.order.id,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidOrderTransition { .. })
        ));
    }

    #[tokio::test]
    async fn an_unknown_order_is_not_found() {
        let db = Arc::new(Mutex::new(Db::default()));
        let stores: Arc<dyn StoreRepository> = Arc::new(InMemoryStoreRepository { db: db.clone() });
        let err = uc(db, stores)
            .execute(ConfirmDeliveryCommand {
                actor: UserId::generate(),
                order_id: OrderId::generate(),
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::OrderNotFound)
        ));
    }

    #[tokio::test]
    async fn replaying_the_same_key_does_not_release_twice() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let stores: Arc<dyn StoreRepository> =
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() });
        let use_case = uc(fx.db.clone(), stores);
        let key = IdempotencyKey::generate();

        let first = use_case
            .execute(ConfirmDeliveryCommand {
                actor: fx.buyer,
                order_id: fx.order.id,
                idempotency_key: key,
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();
        let second = use_case
            .execute(ConfirmDeliveryCommand {
                actor: fx.buyer,
                order_id: fx.order.id,
                idempotency_key: key,
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let (
            ConfirmDeliveryOutcome::Confirmed(first_receipt),
            ConfirmDeliveryOutcome::Replayed(second_receipt),
        ) = (first, second)
        else {
            panic!("expected Confirmed then Replayed");
        };
        assert_eq!(first_receipt, second_receipt);
        assert_eq!(
            fx.db.lock().unwrap().snapshots[&fx.seller_account].balance(),
            naira(dec!(950.0000)),
            "only the first confirmation should have moved money"
        );
    }

    #[tokio::test]
    async fn confirming_publishes_escrow_released_and_order_status_updated() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let stores: Arc<dyn StoreRepository> =
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() });
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let outcome = ConfirmDelivery::new(
            Arc::new(FakeOrderUnitOfWork { db: fx.db.clone() }),
            stores,
            clock(),
            realtime.clone(),
        )
        .execute(ConfirmDeliveryCommand {
            actor: fx.buyer,
            order_id: fx.order.id,
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: fingerprint(),
        })
        .await
        .unwrap();
        assert!(matches!(outcome, ConfirmDeliveryOutcome::Confirmed(_)));

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 3);
        assert_eq!(
            published[0],
            (
                fx.seller,
                RealtimeEvent::EscrowReleased {
                    order_id: fx.order.id,
                    new_balance: naira(dec!(950.0000)),
                    amount: naira(dec!(950.0000)),
                }
            )
        );
        assert_eq!(
            published[1],
            (
                fx.buyer,
                RealtimeEvent::OrderStatusUpdated {
                    order_id: fx.order.id,
                    new_status: OrderStatus::Completed,
                }
            )
        );
        assert_eq!(
            published[2],
            (
                fx.seller,
                RealtimeEvent::OrderStatusUpdated {
                    order_id: fx.order.id,
                    new_status: OrderStatus::Completed,
                }
            )
        );
    }
}
