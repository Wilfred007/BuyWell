//! The [`Address`] entity: a user's saved delivery address.

use chrono::{DateTime, Utc};
use kudicall_common::{AddressId, UserId};

/// A user's saved delivery address. One row per address; a user may hold
/// several, at most one marked `is_default` (enforced by a DB partial unique
/// index, not here — see [`crate::geo::AddressRepository`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// This address's id.
    pub id: AddressId,
    /// The user this address belongs to.
    pub user_id: UserId,
    /// The delivery recipient's name.
    pub full_name: String,
    /// The delivery recipient's contact phone number.
    pub phone_number: String,
    /// The free-text street address.
    pub address_line: String,
    /// Free-text state/region name.
    pub state: String,
    /// Free-text city name.
    pub city: String,
    /// Whether this is the user's default address.
    pub is_default: bool,
    /// When this row was first created.
    pub created_at: DateTime<Utc>,
    /// When this row was last updated.
    pub updated_at: DateTime<Utc>,
}

impl Address {
    /// Build a freshly created address. `now` is supplied by the caller's
    /// injected `Clock` (never `Utc::now()` here).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: AddressId,
        user_id: UserId,
        full_name: String,
        phone_number: String,
        address_line: String,
        state: String,
        city: String,
        is_default: bool,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            user_id,
            full_name,
            phone_number,
            address_line,
            state,
            city,
            is_default,
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_address_has_matching_created_and_updated_at() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let address = Address::new(
            AddressId::generate(),
            UserId::generate(),
            "Ada Lovelace".to_string(),
            "+2348012345678".to_string(),
            "12 Herbert Macaulay Way".to_string(),
            "Lagos".to_string(),
            "Ikeja".to_string(),
            true,
            now,
        );
        assert_eq!(address.created_at, now);
        assert_eq!(address.updated_at, now);
        assert!(address.is_default);
    }
}
