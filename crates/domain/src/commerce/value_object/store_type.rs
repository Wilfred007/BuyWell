//! The [`StoreType`] value object: whether a store sells goods or services.

/// What kind of store this is. `Service` covers voice/video-call-booking
/// sellers — a store type, not a product type, because a store's whole
/// catalog is one kind or the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreType {
    /// Sells physical or digital goods.
    Product,
    /// Sells bookable services (e.g. paid calls).
    Service,
}

impl StoreType {
    /// The stable text form persisted in the `store_type` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            StoreType::Product => "product",
            StoreType::Service => "service",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "product" => Some(StoreType::Product),
            "service" => Some(StoreType::Service),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for t in [StoreType::Product, StoreType::Service] {
            assert_eq!(StoreType::parse(t.as_str()), Some(t));
        }
        assert_eq!(StoreType::parse("???"), None);
    }
}
