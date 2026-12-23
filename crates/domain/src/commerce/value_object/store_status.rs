//! The [`StoreStatus`] value object: whether a store may currently sell.

/// A store's operating status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoreStatus {
    /// Open for business — products may be created/updated, orders accepted.
    #[default]
    Active,
    /// Suspended — read-only. New products, product updates, and (in a later
    /// slice) new orders are all rejected while suspended.
    Suspended,
}

impl StoreStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            StoreStatus::Active => "active",
            StoreStatus::Suspended => "suspended",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(StoreStatus::Active),
            "suspended" => Some(StoreStatus::Suspended),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for s in [StoreStatus::Active, StoreStatus::Suspended] {
            assert_eq!(StoreStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(StoreStatus::parse("???"), None);
    }

    #[test]
    fn default_is_active() {
        assert_eq!(StoreStatus::default(), StoreStatus::Active);
    }
}
