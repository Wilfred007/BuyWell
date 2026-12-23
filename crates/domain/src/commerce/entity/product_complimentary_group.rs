//! The [`ProductComplimentaryGroup`] entity: a required product-group
//! selection attached to a product (e.g. "choose 1-2 sides").

use chrono::{DateTime, Utc};
use kudicall_common::{ProductGroupId, ProductId};

use crate::error::DomainError;

/// A [`ProductGroup`](super::ProductGroup) attached to a product as a
/// required selection, with a minimum and maximum number of picks. Composite
/// key (`product_id` + `group_id`) — a product may attach the same group
/// only once, mirroring [`CategoryFavourite`](super::CategoryFavourite)'s
/// no-synthetic-id shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductComplimentaryGroup {
    /// The product this selection is attached to.
    pub product_id: ProductId,
    /// The group of products the caller picks from.
    pub group_id: ProductGroupId,
    /// The minimum number of picks required.
    pub min_selections: u32,
    /// The maximum number of picks allowed.
    pub max_selections: u32,
    /// When the attachment was created.
    pub created_at: DateTime<Utc>,
}

impl ProductComplimentaryGroup {
    /// Build a new attachment.
    ///
    /// # Errors
    /// [`DomainError::InvalidSelectionRange`] if `max_selections` is zero
    /// (nothing could ever be selected) or `min_selections` exceeds
    /// `max_selections`.
    pub fn new(
        product_id: ProductId,
        group_id: ProductGroupId,
        min_selections: u32,
        max_selections: u32,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if max_selections == 0 || min_selections > max_selections {
            return Err(DomainError::InvalidSelectionRange {
                min: min_selections,
                max: max_selections,
            });
        }
        Ok(Self {
            product_id,
            group_id,
            min_selections,
            max_selections,
            created_at: now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn accepts_a_valid_range() {
        let attachment = ProductComplimentaryGroup::new(
            ProductId::generate(),
            ProductGroupId::generate(),
            1,
            2,
            t0(),
        )
        .unwrap();
        assert_eq!(attachment.min_selections, 1);
        assert_eq!(attachment.max_selections, 2);
    }

    #[test]
    fn rejects_a_zero_maximum() {
        let err = ProductComplimentaryGroup::new(
            ProductId::generate(),
            ProductGroupId::generate(),
            0,
            0,
            t0(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::InvalidSelectionRange { min: 0, max: 0 });
    }

    #[test]
    fn rejects_a_minimum_above_the_maximum() {
        let err = ProductComplimentaryGroup::new(
            ProductId::generate(),
            ProductGroupId::generate(),
            3,
            2,
            t0(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::InvalidSelectionRange { min: 3, max: 2 });
    }
}
