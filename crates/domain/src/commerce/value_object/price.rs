//! The [`Price`] value object: a product's strictly-positive listing price.

use kudicall_common::Money;

use crate::error::DomainError;

/// A product's price. Wraps [`Money`] and enforces strictly positive — a
/// free listing is not representable through this type (a promotional price
/// of zero is a pricing-policy feature this slice does not build). Lives in
/// `domain`, not `common`: this is a commerce business rule, not a
/// cross-cutting primitive the way `Money` itself is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price(Money);

impl Price {
    /// Validate and wrap a price amount.
    ///
    /// # Errors
    /// [`DomainError::NonPositivePrice`] if `money`'s amount is zero or
    /// negative.
    pub fn new(money: Money) -> Result<Self, DomainError> {
        if money.is_zero() || money.is_negative() {
            return Err(DomainError::NonPositivePrice);
        }
        Ok(Self(money))
    }

    /// The underlying money amount.
    pub fn money(&self) -> Money {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    #[test]
    fn accepts_a_positive_amount() {
        let money = Money::new(dec!(500.00), Currency::Ngn).unwrap();
        assert!(Price::new(money).is_ok());
    }

    #[test]
    fn rejects_zero() {
        let money = Money::new(dec!(0.00), Currency::Ngn).unwrap();
        assert_eq!(Price::new(money), Err(DomainError::NonPositivePrice));
    }

    #[test]
    fn rejects_negative() {
        let money = Money::new(dec!(-1.00), Currency::Ngn).unwrap();
        assert_eq!(Price::new(money), Err(DomainError::NonPositivePrice));
    }

    #[test]
    fn money_returns_the_wrapped_amount() {
        let money = Money::new(dec!(1250.50), Currency::Ngn).unwrap();
        let price = Price::new(money).unwrap();
        assert_eq!(price.money(), money);
    }
}
