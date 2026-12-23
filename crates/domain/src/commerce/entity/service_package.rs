//! The [`ServicePackage`] entity: one of a service's alternate pricing
//! tiers (e.g. "Basic wash — 5,000", "Full detail — 15,000").

use chrono::{DateTime, Utc};
use kudicall_common::{MediaId, ServiceId, ServicePackageId};

use crate::commerce::value_object::Price;

/// One priced package a service offers. A service with `pricing_type =
/// fixed_price` or `hourly` (legacy) may have several; the new stack does
/// not carry `pricing_type` forward as its own field — a service's price
/// list is just however many active packages it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServicePackage {
    /// This package's identifier.
    pub id: ServicePackageId,
    /// The service this package belongs to.
    pub service_id: ServiceId,
    /// Display name, e.g. "Basic wash".
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// The package's price.
    pub price: Price,
    /// Whether the package is currently offered. Deactivation is soft, like
    /// [`Product::is_active`](super::Product::is_active).
    pub is_active: bool,
    /// Optional package-specific image, distinct from the service's own
    /// images.
    pub image_media_id: Option<MediaId>,
    /// When the package was created.
    pub created_at: DateTime<Utc>,
    /// When the package was last updated.
    pub updated_at: DateTime<Utc>,
}

impl ServicePackage {
    /// Build a new active package. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(
        id: ServicePackageId,
        service_id: ServiceId,
        name: String,
        description: Option<String>,
        price: Price,
        image_media_id: Option<MediaId>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            service_id,
            name,
            description,
            price,
            is_active: true,
            image_media_id,
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use kudicall_common::{Currency, Money};
    use rust_decimal::dec;

    #[test]
    fn new_package_is_active_by_default() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let price = Price::new(Money::new(dec!(5000.00), Currency::Ngn).unwrap()).unwrap();
        let package = ServicePackage::new(
            ServicePackageId::generate(),
            ServiceId::generate(),
            "Basic wash".to_string(),
            None,
            price,
            None,
            now,
        );
        assert!(package.is_active);
        assert_eq!(package.created_at, now);
        assert_eq!(package.updated_at, now);
    }
}
