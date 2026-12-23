//! The [`ServiceComplimentaryGroup`] entity: a required product-group
//! selection attached to a service (e.g. "choose 1 shampoo").

use chrono::{DateTime, Utc};
use kudicall_common::{ProductGroupId, ServiceId};

use crate::error::DomainError;

/// A [`ProductGroup`](super::ProductGroup) attached to a service as a
/// required selection, with a minimum and maximum number of picks. Mirrors
/// [`ProductComplimentaryGroup`](super::ProductComplimentaryGroup) — a
/// service's complimentary selection still picks from a group of products,
/// matching legacy's `service_complimentary_groups` (which also joins
/// `groups`/`group_products`, not a service-only concept).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceComplimentaryGroup {
    /// The service this selection is attached to.
    pub service_id: ServiceId,
    /// The group of products the caller picks from.
    pub group_id: ProductGroupId,
    /// The minimum number of picks required.
    pub min_selections: u32,
    /// The maximum number of picks allowed.
    pub max_selections: u32,
    /// When the attachment was created.
    pub created_at: DateTime<Utc>,
}

impl ServiceComplimentaryGroup {
    /// Build a new attachment.
    ///
    /// # Errors
    /// [`DomainError::InvalidSelectionRange`] if `max_selections` is zero or
    /// `min_selections` exceeds `max_selections`.
    pub fn new(
        service_id: ServiceId,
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
            service_id,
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
        let attachment = ServiceComplimentaryGroup::new(
            ServiceId::generate(),
            ProductGroupId::generate(),
            1,
            1,
            t0(),
        )
        .unwrap();
        assert_eq!(attachment.min_selections, 1);
        assert_eq!(attachment.max_selections, 1);
    }

    #[test]
    fn rejects_a_zero_maximum() {
        let err = ServiceComplimentaryGroup::new(
            ServiceId::generate(),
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
        let err = ServiceComplimentaryGroup::new(
            ServiceId::generate(),
            ProductGroupId::generate(),
            2,
            1,
            t0(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::InvalidSelectionRange { min: 2, max: 1 });
    }
}
