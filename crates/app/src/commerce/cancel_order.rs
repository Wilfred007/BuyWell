//! [`CancelOrder`]: cancel an order before delivery, refunding the buyer in
//! full (owner decision, 2026-08-17: including the platform fee).

use std::sync::Arc;

use kudicall_common::{Clock, IdempotencyKey, LedgerTransactionId, Money, OrderId, UserId};
use kudicall_domain::commerce::{OrderStatus, OrderUnitOfWork, StoreRepository, TeamRole};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::port::{IdempotencyOutcome, RequestFingerprint};
use kudicall_domain::wallet::service::escrow;
use kudicall_domain::wallet::value_object::{InitiatedVia, LedgerAccountKind};
use serde::{Deserialize, Serialize};

use crate::commerce::shared::{apply_to_snapshots, decode_receipt, encode_receipt, snapshot_for};
use crate::error::UseCaseError;

/// The endpoint a cancel key is scoped to.
const ENDPOINT: &str = "POST /v1/orders/{id}/cancel";

/// A request to cancel an order.
pub struct CancelOrderCommand {
    /// Who is cancelling — the order's buyer, or an `Owner`/`Manager` of its
    /// store.
    pub actor: UserId,
    /// The order being cancelled.
    pub order_id: OrderId,
    /// The client's key for this attempt.
    pub idempotency_key: IdempotencyKey,
    /// A fingerprint of the request.
    pub fingerprint: RequestFingerprint,
}

/// What cancelling produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelOrderReceipt {
    /// The order that was cancelled.
    pub order_id: OrderId,
    /// The `Reversal` ledger transaction that refunded the buyer.
    pub ledger_transaction_id: LedgerTransactionId,
    /// What the buyer got back — the full `gross`, fee included.
    pub refunded: Money,
}

/// Whether this call refunded the order or replayed an earlier answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CancelOrderOutcome {
    /// The order was cancelled and refunded in this call.
    Cancelled(CancelOrderReceipt),
    /// This key had already completed; no second refund happened.
    Replayed(CancelOrderReceipt),
}

/// Cancels an order before delivery: `Placed -> Cancelled`, full refund
/// (escrow's remainder plus the platform fee) back to the buyer.
pub struct CancelOrder {
    unit_of_work: Arc<dyn OrderUnitOfWork>,
    stores: Arc<dyn StoreRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl CancelOrder {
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
        }
    }

    /// Cancel `cmd.order_id`.
    ///
    /// # Transaction boundary
    ///
    /// One transaction: the idempotency claim, the row-locked order read,
    /// the resource-scoped authorization check, the escrow/revenue/buyer
    /// account locks, the `Reversal` ledger write, and the order's
    /// `Cancelled` transition.
    ///
    /// # Errors
    ///
    /// - [`DomainError::OrderNotFound`] if the order does not exist.
    /// - [`DomainError::OrderNotAuthorized`] if `cmd.actor` is neither the
    ///   buyer nor an `Owner`/`Manager` of the order's store.
    /// - [`DomainError::InvalidOrderTransition`] if the order is not
    ///   `Placed`.
    pub async fn execute(
        &self,
        cmd: CancelOrderCommand,
    ) -> Result<CancelOrderOutcome, UseCaseError> {
        let now = self.clock.now();
        let mut tx = self.unit_of_work.begin().await?;

        match tx
            .claim_idempotency(cmd.actor, cmd.idempotency_key, ENDPOINT, &cmd.fingerprint)
            .await?
        {
            IdempotencyOutcome::Started => {}
            IdempotencyOutcome::Succeeded(response) => {
                return Ok(CancelOrderOutcome::Replayed(decode_receipt(&response)?));
            }
            IdempotencyOutcome::InProgress => return Err(UseCaseError::IdempotencyInFlight),
            IdempotencyOutcome::Conflict => return Err(UseCaseError::IdempotencyConflict),
            IdempotencyOutcome::Failed => {
                return Err(DomainError::Storage(
                    "cancel claim is in the failed state on a transactional path".to_string(),
                )
                .into());
            }
        }

        let mut order = tx
            .find_order_for_update(cmd.order_id)
            .await?
            .ok_or(DomainError::OrderNotFound)?;

        if order.buyer_user_id != cmd.actor {
            let membership = tx.find_store_membership(order.store_id, cmd.actor).await?;
            let authorized = matches!(membership, Some(TeamRole::Owner) | Some(TeamRole::Manager));
            if !authorized {
                return Err(DomainError::OrderNotAuthorized.into());
            }
        }
        order.transition_to(OrderStatus::Cancelled, now)?;

        let store = self
            .stores
            .find_by_id(order.store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;

        let currency = order.fee.currency();
        let escrow_account = tx
            .find_platform_account(LedgerAccountKind::Escrow, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;
        let revenue_account = tx
            .find_platform_account(LedgerAccountKind::PlatformRevenue, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;
        let buyer_account = tx
            .find_wallet_account(order.buyer_user_id, currency)
            .await?
            .ok_or(UseCaseError::WalletNotFound {
                user_id: order.buyer_user_id,
                currency,
            })?;

        let held = order.escrow_held()?;
        let transaction = escrow::build_cancellation(
            &escrow_account,
            &revenue_account,
            &buyer_account,
            held,
            order.fee,
            InitiatedVia::Api,
        )?
        .initiated_by(cmd.actor)
        .idempotency_key(cmd.idempotency_key)
        .post(LedgerTransactionId::generate(), now)?;

        let sequences = tx.append(&transaction).await?;
        let accounts = [&escrow_account, &revenue_account, &buyer_account];
        let snapshots =
            apply_to_snapshots(&mut tx, &transaction, sequences, &accounts, now).await?;
        let buyer_balance = snapshot_for(&snapshots, buyer_account.id())?.balance();

        tx.update_order_status(order.id, order.status).await?;

        let refunded = (held + order.fee).map_err(DomainError::from)?;
        let receipt = CancelOrderReceipt {
            order_id: order.id,
            ledger_transaction_id: transaction.id(),
            refunded,
        };
        tx.complete_idempotency(cmd.actor, cmd.idempotency_key, encode_receipt(&receipt)?)
            .await?;
        tx.commit().await?;

        // Best-effort, after commit — a missed event self-heals on the
        // next order/balance fetch.
        if let Err(e) = self
            .realtime
            .publish(
                order.buyer_user_id,
                RealtimeEvent::EscrowReleased {
                    order_id: order.id,
                    new_balance: buyer_balance,
                    amount: refunded,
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

        Ok(CancelOrderOutcome::Cancelled(receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, FakeOrderUnitOfWork, FakeRealtimePublisher, InMemoryStoreRepository,
    };
    use chrono::TimeZone;
    use kudicall_common::{Currency, LedgerAccountId, OrderItemId, ProductId, StoreId};
    use kudicall_domain::commerce::{
        DayHours, Order, OrderItem, Price, Store, StoreHours, StoreTeamMember, StoreType,
    };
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

    fn clock() -> Arc<kudicall_common::TestClock> {
        Arc::new(kudicall_common::TestClock::new(now()))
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
        store_id: StoreId,
        order: Order,
        escrow: LedgerAccountId,
        revenue: LedgerAccountId,
        buyer_account: LedgerAccountId,
    }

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
        let revenue_account = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PlatformRevenue,
            Currency::Ngn,
        )
        .unwrap();
        let buyer_ledger_account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), buyer, Currency::Ngn);
        let (escrow_id, revenue_id, buyer_id) = (
            escrow_account.id(),
            revenue_account.id(),
            buyer_ledger_account.id(),
        );

        let held = (naira(gross) - naira(fee)).expect("gross >= fee in test fixtures");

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
            db.with_account(revenue_account, naira(fee));
            db.with_account(buyer_ledger_account, Money::zero(Currency::Ngn));
            db.orders.push(order.clone());
            db.stores.push(Store::new(
                store_id,
                seller,
                "Ada's Fabrics".to_string(),
                None,
                StoreType::Product,
                closed_week(),
                now(),
            ));
        }

        Fixture {
            db,
            buyer,
            seller,
            store_id,
            order,
            escrow: escrow_id,
            revenue: revenue_id,
            buyer_account: buyer_id,
        }
    }

    fn uc(db: Arc<Mutex<Db>>) -> CancelOrder {
        CancelOrder::new(
            Arc::new(FakeOrderUnitOfWork { db: db.clone() }),
            Arc::new(InMemoryStoreRepository { db }),
            clock(),
            Arc::new(FakeRealtimePublisher::default()),
        )
    }

    #[tokio::test]
    async fn cancelling_refunds_the_buyer_in_full_including_the_fee() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let outcome = uc(fx.db.clone())
            .execute(CancelOrderCommand {
                actor: fx.buyer,
                order_id: fx.order.id,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let CancelOrderOutcome::Cancelled(receipt) = outcome else {
            panic!("expected Cancelled");
        };
        assert_eq!(receipt.refunded, naira(dec!(1000.0000)));

        let db = fx.db.lock().unwrap();
        assert_eq!(
            db.snapshots[&fx.escrow].balance(),
            Money::zero(Currency::Ngn)
        );
        assert_eq!(
            db.snapshots[&fx.revenue].balance(),
            Money::zero(Currency::Ngn),
            "the fee is refunded too, not kept"
        );
        assert_eq!(
            db.snapshots[&fx.buyer_account].balance(),
            naira(dec!(1000.0000))
        );
        assert_eq!(
            db.orders
                .iter()
                .find(|o| o.id == fx.order.id)
                .unwrap()
                .status,
            OrderStatus::Cancelled
        );
    }

    #[tokio::test]
    async fn a_store_manager_may_cancel_on_the_sellers_behalf() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let manager = UserId::generate();
        fx.db.lock().unwrap().team_members.push(StoreTeamMember {
            store_id: fx.store_id,
            user_id: manager,
            role: TeamRole::Manager,
            created_at: now(),
        });

        let outcome = uc(fx.db.clone())
            .execute(CancelOrderCommand {
                actor: manager,
                order_id: fx.order.id,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();
        assert!(matches!(outcome, CancelOrderOutcome::Cancelled(_)));
    }

    #[tokio::test]
    async fn store_staff_may_not_cancel() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let staff = UserId::generate();
        fx.db.lock().unwrap().team_members.push(StoreTeamMember {
            store_id: fx.store_id,
            user_id: staff,
            role: TeamRole::Staff,
            created_at: now(),
        });

        let err = uc(fx.db.clone())
            .execute(CancelOrderCommand {
                actor: staff,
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
    async fn a_stranger_may_not_cancel() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let err = uc(fx.db.clone())
            .execute(CancelOrderCommand {
                actor: UserId::generate(),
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
    async fn a_cancelled_order_cannot_be_cancelled_again() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let use_case = uc(fx.db.clone());
        use_case
            .execute(CancelOrderCommand {
                actor: fx.buyer,
                order_id: fx.order.id,
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: fingerprint(),
            })
            .await
            .unwrap();

        let err = use_case
            .execute(CancelOrderCommand {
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
    async fn cancelling_publishes_escrow_released_and_order_status_updated() {
        let fx = setup(dec!(1000.00), dec!(50.0000));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let outcome = CancelOrder::new(
            Arc::new(FakeOrderUnitOfWork { db: fx.db.clone() }),
            Arc::new(InMemoryStoreRepository { db: fx.db.clone() }),
            clock(),
            realtime.clone(),
        )
        .execute(CancelOrderCommand {
            actor: fx.buyer,
            order_id: fx.order.id,
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: fingerprint(),
        })
        .await
        .unwrap();
        assert!(matches!(outcome, CancelOrderOutcome::Cancelled(_)));

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 3);
        assert_eq!(
            published[0],
            (
                fx.buyer,
                RealtimeEvent::EscrowReleased {
                    order_id: fx.order.id,
                    new_balance: naira(dec!(1000.0000)),
                    amount: naira(dec!(1000.0000)),
                }
            )
        );
        assert_eq!(
            published[1],
            (
                fx.buyer,
                RealtimeEvent::OrderStatusUpdated {
                    order_id: fx.order.id,
                    new_status: OrderStatus::Cancelled,
                }
            )
        );
        assert_eq!(
            published[2],
            (
                fx.seller,
                RealtimeEvent::OrderStatusUpdated {
                    order_id: fx.order.id,
                    new_status: OrderStatus::Cancelled,
                }
            )
        );
    }
}
