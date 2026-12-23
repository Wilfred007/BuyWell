//! The [`Rating`] value object: a whole-number 1-5 star rating.

use crate::error::DomainError;

/// A 1-5 star rating. Whole numbers only — legacy stored this as `FLOAT`,
/// which is the wrong type for a value with no fractional meaning; there is
/// no half-star concept in this product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rating(u8);

impl Rating {
    /// Validate and wrap a star rating.
    ///
    /// # Errors
    /// [`DomainError::InvalidRating`] if `value` is not between 1 and 5.
    pub fn new(value: u8) -> Result<Self, DomainError> {
        if !(1..=5).contains(&value) {
            return Err(DomainError::InvalidRating);
        }
        Ok(Self(value))
    }

    /// The underlying 1-5 value.
    pub fn value(&self) -> u8 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_one_through_five() {
        for value in 1..=5 {
            assert_eq!(Rating::new(value).unwrap().value(), value);
        }
    }

    #[test]
    fn rejects_zero() {
        assert_eq!(Rating::new(0), Err(DomainError::InvalidRating));
    }

    #[test]
    fn rejects_above_five() {
        assert_eq!(Rating::new(6), Err(DomainError::InvalidRating));
    }
}
