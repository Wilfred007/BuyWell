//! The [`Order`] and [`OrderItem`] entities: a paid-for, store-scoped
//! purchase, from checkout through delivery confirmation or cancellation.

use chrono::{DateTime, Utc};
use kudicall_common::{
    LedgerTransactionId, Money, OrderId, OrderItemId, ProductId, StoreId, UserId,
};

use crate::commerce::value_object::{OrderStatus, Price};
use crate::error::DomainError;

/// One transition an order went through: the status it reached and when.
/// An order's history always starts with [`OrderStatus::Placed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderStatusEntry {
    /// The status the order reached.
    pub status: OrderStatus,
    /// When it reached that status.
    pub occurred_at: DateTime<Utc>,
}

/// One line item within an order. `product_name` and `unit_price` are
/// **snapshots** taken at placement — never re-read from the live `Product`
/// afterwards. A seller renaming or repricing a product must not change the
/// total of an order already placed against the old values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderItem {
    /// This line item's identifier.
    pub id: OrderItemId,
    /// The order this line belongs to.
    pub order_id: OrderId,
    /// The product purchased. Kept for reference/analytics; not re-read for
    /// pricing.
    pub product_id: ProductId,
    /// The product's name at the moment of purchase.
    pub product_name: String,
    /// The product's price at the moment of purchase.
    pub unit_price: Price,
    /// How many units were purchased. Always strictly positive.
    pub quantity: u32,
}

/// A store-scoped, paid-for order. Checkout splits a multi-store cart into
/// one `Order` per store — this entity never spans more than one store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// This order's identifier.
    pub id: OrderId,
    /// The buyer who placed this order.
    pub buyer_user_id: UserId,
    /// The store this order was placed against.
    pub store_id: StoreId,
    /// The order's current lifecycle state.
    pub status: OrderStatus,
    /// The line items purchased, each a price/name snapshot.
    pub items: Vec<OrderItem>,
    /// The platform fee charged on this order, snapshotted at placement —
    /// same reasoning as `OrderItem`'s snapshots. `Money`, not `Price`: a fee
    /// rate of `0` is a legitimate configuration (`CommerceFeeRate` allows
    /// it), and `Price`'s whole invariant is that a listing price is never
    /// zero — reusing it here would make a zero-fee deployment
    /// unrepresentable.
    pub fee: Money,
    /// The `Purchase`-kind ledger transaction that paid for this order.
    pub ledger_transaction_id: LedgerTransactionId,
    /// When the order was placed.
    pub created_at: DateTime<Utc>,
    /// When the order was last updated (a status transition).
    pub updated_at: DateTime<Utc>,
}

impl Order {
    /// Build a newly placed order. `now` comes from the caller's injected
    /// `Clock` (never `Utc::now()` in `domain`/`app`).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: OrderId,
        buyer_user_id: UserId,
        store_id: StoreId,
        items: Vec<OrderItem>,
        fee: Money,
        ledger_transaction_id: LedgerTransactionId,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            buyer_user_id,
            store_id,
            status: OrderStatus::Placed,
            items,
            fee,
            ledger_transaction_id,
            created_at: now,
            updated_at: now,
        }
    }

    /// Sum of `unit_price * quantity` across every line item — the buyer's
    /// `gross`, exactly what left their wallet at placement
    /// (`escrow::build_purchase`'s `gross` parameter). This is **not** the
    /// seller's share; the platform's `fee` was carved *out of* this amount,
    /// not added on top — see [`Self::escrow_held`] for what actually sits
    /// in escrow.
    ///
    /// # Errors
    /// A [`DomainError`] lifted from [`kudicall_common::MoneyError`] if a
    /// line's `unit_price * quantity` exceeds `Money`'s representable scale,
    /// or if items ever mixed currencies (not possible in this codebase
    /// today — NGN only — but the arithmetic is not allowed to assume it).
    pub fn items_total(&self) -> Result<Money, DomainError> {
        let currency = self.fee.currency();
        let mut total = Money::zero(currency);
        for item in &self.items {
            let line_total = item
                .unit_price
                .money()
                .multiply_by_quantity(item.quantity)?;
            total = (total + line_total)?;
        }
        Ok(total)
    }

    /// What is actually sitting in escrow for this order right now:
    /// `items_total() - fee`. This is the amount `ConfirmDelivery` releases
    /// to the seller (via `escrow::build_release`) and the amount
    /// `CancelOrder` debits from escrow when it refunds (via
    /// `escrow::build_cancellation`'s `held` parameter) — releasing or
    /// refunding `items_total()` itself would try to move more than escrow
    /// ever received, since the fee leg went straight to platform revenue at
    /// placement and never touched escrow.
    ///
    /// # Errors
    /// Same as [`Self::items_total`], plus a [`DomainError`] if `fee`
    /// exceeds the items total (not possible through `PlaceOrder`'s own
    /// `compute_fee`, which takes its input from this same total, but not
    /// re-derivable as an invariant here without re-running that
    /// computation).
    pub fn escrow_held(&self) -> Result<Money, DomainError> {
        let total = self.items_total()?;
        Ok((total - self.fee)?)
    }

    /// Move to `next`. Only `Placed -> Completed` or `Placed -> Cancelled` is
    /// legal; every other pair is refused rather than silently ignored — a
    /// terminal order is terminal.
    ///
    /// # Errors
    /// [`DomainError::InvalidOrderTransition`] if `self.status` does not
    /// permit moving to `next`.
    pub fn transition_to(
        &mut self,
        next: OrderStatus,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if !self.status.can_transition_to(next) {
            return Err(DomainError::InvalidOrderTransition {
                from: self.status,
                to: next,
            });
        }
        self.status = next;
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn price(amount: rust_decimal::Decimal) -> Price {
        Price::new(Money::new(amount, Currency::Ngn).unwrap()).unwrap()
    }

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn item(unit_price: rust_decimal::Decimal, quantity: u32) -> OrderItem {
        OrderItem {
            id: OrderItemId::generate(),
            order_id: OrderId::generate(),
            product_id: ProductId::generate(),
            product_name: "widget".to_string(),
            unit_price: price(unit_price),
            quantity,
        }
    }

    fn order(items: Vec<OrderItem>) -> Order {
        Order::new(
            OrderId::generate(),
            UserId::generate(),
            StoreId::generate(),
            items,
            Money::new(dec!(250.00), Currency::Ngn).unwrap(),
            LedgerTransactionId::generate(),
            now(),
        )
    }

    #[test]
    fn new_orders_are_placed() {
        let order = order(vec![item(dec!(100.00), 1)]);
        assert_eq!(order.status, OrderStatus::Placed);
        assert_eq!(order.created_at, now());
        assert_eq!(order.updated_at, now());
    }

    #[test]
    fn items_total_sums_price_times_quantity_across_lines() {
        let order = order(vec![item(dec!(100.00), 2), item(dec!(50.00), 3)]);
        // 100*2 + 50*3 = 350
        assert_eq!(
            order.items_total().unwrap(),
            Money::new(dec!(350.00), Currency::Ngn).unwrap()
        );
    }

    #[test]
    fn items_total_does_not_include_the_fee() {
        let order = order(vec![item(dec!(100.00), 1)]);
        assert_eq!(
            order.items_total().unwrap(),
            Money::new(dec!(100.00), Currency::Ngn).unwrap()
        );
    }

    #[test]
    fn escrow_held_is_items_total_minus_the_fee() {
        let mut order = order(vec![item(dec!(1000.00), 1)]);
        order.fee = Money::new(dec!(50.00), Currency::Ngn).unwrap();
        assert_eq!(
            order.escrow_held().unwrap(),
            Money::new(dec!(950.00), Currency::Ngn).unwrap()
        );
    }

    #[test]
    fn escrow_held_leaves_nothing_when_the_fee_equals_the_total() {
        let mut order = order(vec![item(dec!(100.00), 1)]);
        order.fee = Money::new(dec!(100.00), Currency::Ngn).unwrap();
        assert!(order.escrow_held().unwrap().is_zero());
    }

    #[test]
    fn escrow_held_supports_a_zero_fee() {
        let mut order = order(vec![item(dec!(100.00), 1)]);
        order.fee = Money::zero(Currency::Ngn);
        assert_eq!(
            order.escrow_held().unwrap(),
            Money::new(dec!(100.00), Currency::Ngn).unwrap()
        );
    }

    #[test]
    fn placed_may_move_to_completed() {
        let mut order = order(vec![item(dec!(100.00), 1)]);
        let later = Utc.timestamp_opt(1_700_000_100, 0).unwrap();
        order.transition_to(OrderStatus::Completed, later).unwrap();
        assert_eq!(order.status, OrderStatus::Completed);
        assert_eq!(order.updated_at, later);
    }

    #[test]
    fn placed_may_move_to_cancelled() {
        let mut order = order(vec![item(dec!(100.00), 1)]);
        order.transition_to(OrderStatus::Cancelled, now()).unwrap();
        assert_eq!(order.status, OrderStatus::Cancelled);
    }

    #[test]
    fn a_terminal_order_cannot_transition_again() {
        let mut order = order(vec![item(dec!(100.00), 1)]);
        order.transition_to(OrderStatus::Completed, now()).unwrap();
        assert_eq!(
            order.transition_to(OrderStatus::Cancelled, now()),
            Err(DomainError::InvalidOrderTransition {
                from: OrderStatus::Completed,
                to: OrderStatus::Cancelled,
            })
        );
    }
}
