//! Domain service: compute an order's gross total before it exists as an
//! `Order`.
//!
//! `Order::items_total` (`crates/domain/src/commerce/entity/order.rs`) does
//! the same sum once an `Order` is already built; this function does it one
//! step earlier, from raw `(Price, quantity)` pairs — what `PlaceOrder` has
//! in hand while it is still deciding whether a store's slice of the cart can
//! be afforded, before any `Order`, fee, or ledger transaction is built.
//!
//! No `fee` parameter: the platform's fee is carved **out of** this total,
//! not added on top — `PlaceOrder` computes the fee from this result
//! (`app`'s `CommerceFeeRate::for_purchase`), it does not add it here. See
//! `Order::items_total`'s doc comment for the same point made on the built
//! entity.

use kudicall_common::Money;

use crate::commerce::value_object::Price;
use crate::error::DomainError;

/// Sum of `price * quantity` across `lines`. `lines` must be non-empty and
/// share a currency — both are guaranteed by this codebase's NGN-only scope,
/// not re-validated here (see `Order::items_total` for the equivalent note).
///
/// # Errors
/// [`DomainError::EmptyCart`] if `lines` is empty. Otherwise a
/// [`DomainError`] lifted from [`kudicall_common::MoneyError`] on overflow or
/// scale failure.
pub fn compute_total(lines: &[(Price, u32)]) -> Result<Money, DomainError> {
    let Some((first_price, first_quantity)) = lines.first() else {
        return Err(DomainError::EmptyCart);
    };
    let mut total = first_price.money().multiply_by_quantity(*first_quantity)?;
    for (price, quantity) in &lines[1..] {
        let line_total = price.money().multiply_by_quantity(*quantity)?;
        total = (total + line_total)?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::{dec, Decimal};

    fn price(amount: Decimal) -> Price {
        Price::new(Money::new(amount, Currency::Ngn).unwrap()).unwrap()
    }

    #[test]
    fn sums_line_totals() {
        let lines = [(price(dec!(100.00)), 2), (price(dec!(50.00)), 3)];
        // 100*2 + 50*3 = 350
        assert_eq!(
            compute_total(&lines).unwrap(),
            Money::new(dec!(350.00), Currency::Ngn).unwrap()
        );
    }

    #[test]
    fn refuses_an_empty_line_list() {
        assert_eq!(compute_total(&[]), Err(DomainError::EmptyCart));
    }
}
