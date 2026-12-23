//! The [`ServiceExtrasGroup`] entity: an optional product-group add-on
//! attached to a service.

use chrono::{DateTime, Utc};
use kudicall_common::{ProductGroupId, ServiceId};

/// A [`ProductGroup`](super::ProductGroup) attached to a service as an
/// optional add-on selection — no minimum or maximum, unlike
/// [`ServiceComplimentaryGroup`](super::ServiceComplimentaryGroup).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceExtrasGroup {
    /// The service this add-on is attached to.
    pub service_id: ServiceId,
    /// The group of products the caller may add from.
    pub group_id: ProductGroupId,
    /// When the attachment was created.
    pub created_at: DateTime<Utc>,
}

impl ServiceExtrasGroup {
    /// Build a new attachment. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(service_id: ServiceId, group_id: ProductGroupId, now: DateTime<Utc>) -> Self {
        Self {
            service_id,
            group_id,
            created_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_sets_every_field() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let service_id = ServiceId::generate();
        let group_id = ProductGroupId::generate();
        let attachment = ServiceExtrasGroup::new(service_id, group_id, now);
        assert_eq!(attachment.service_id, service_id);
        assert_eq!(attachment.group_id, group_id);
        assert_eq!(attachment.created_at, now);
    }
}
